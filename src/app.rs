//! The app shows itself one of two ways: a menu bar item with a panel that drops
//! out of it, or a floating widget. There is no main window and no Dock icon.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSMenu, NSScreen, NSSound, NSWindow, NSWindowButton, NSWindowCollectionBehavior,
};
use objc2_foundation::{NSActivityOptions, NSPoint, NSProcessInfo, NSRect, NSString};
use serde_json::{json, Value};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::{
    ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS, WindowExtMacOS,
};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{ContextMenu, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::{WebView, WebViewBuilder};

use crate::activity::{self, Activity, Report, Tracker};
use crate::alerts::{self, Alerts};
use crate::card;
use crate::client;
use crate::config::{data_dir, Config, ICON_BUCKET};
use crate::connect;
use crate::error::Unavailable;
use crate::ledger::Ledger;
use crate::login;
use crate::mascot::{self, Eyes, Look, Mascot, Mood, Outfit, Palette};
use crate::poller::{log, Poller};
use crate::prefs;
use crate::prizes::Shelf;
use crate::receipt::{Desk, Share};
use crate::settings::{self, SettingsWindow};
use crate::snapshot::Snapshot;
use crate::system;
use crate::updates;
use crate::widget::Widget;

const WIDTH: f64 = 340.0;
const HEIGHT: f64 = 570.0;
/// Room between the panel and the mascot, or his speech bubble.
const GAP: f64 = 30.0;

/// How long after losing focus the panel hides, leaving time for a click on the
/// menu bar item to be seen as "close" rather than "reopen".
const BLUR_DELAY: Duration = Duration::from_millis(100);

/// How often the floating widget animates and looks for the mouse.
const WIDGET_TICK: Duration = Duration::from_millis(100);

/// How often to look at what Claude Code is doing.
const ACTIVITY_TICK: Duration = Duration::from_millis(400);

/// Who wants a check of the usage now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    You,
    /// A receipt, which can do without if Anthropic has asked for patience.
    Receipt,
}

enum AppEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// A message from the panel.
    Panel(String),
    /// A message from the Settings window.
    Settings(String),
    /// A finished poll; true when the Refresh button asked for it.
    Usage(Snapshot, bool),
    /// Claude Code has started or finished doing something.
    Activity(Report),
    /// The answer to "Check for updates".
    Updates(updates::Answer),
}

/// The menu, shared by the menu bar item and the widget. Everything else is in
/// the Settings window.
struct Shortcuts {
    menu: Menu,
    /// Moves between the menu bar and the widget.
    switch: MenuItem,
}

impl Shortcuts {
    fn new(floating: bool) -> Self {
        let menu = Menu::new();
        let switch = MenuItem::with_id("switch", switch_label(floating), true, None);

        menu.append_items(&[
            &MenuItem::with_id("today", "Today's receipts", true, None),
            &switch,
            &MenuItem::with_id("settings", "Settings…", true, None),
            &MenuItem::with_id("quit", "Quit Claude Tracker", true, None),
        ])
        .expect("could not create the menu");

        Self { menu, switch }
    }
}

fn switch_label(floating: bool) -> &'static str {
    if floating {
        "Show in menu bar"
    } else {
        "Show as floating widget"
    }
}

struct App {
    config: Config,
    proxy: EventLoopProxy<AppEvent>,
    refresh: Sender<Ask>,
    poller: Poller,
    alerting: Alerts,
    claude_settings: PathBuf,
    wardrobe: PathBuf,
    mascots: Vec<Mascot>,
    outfits: Vec<Outfit>,
    look: Look,
    activity: Option<Activity>,
    desk: Desk,
    ledger: Ledger,
    shelf: Shelf,
    /// The panel that drops from the menu bar item.
    window: Window,
    webview: WebView,
    tray: Option<TrayIcon>,
    widget: Option<Widget>,
    shortcuts: Option<Shortcuts>,
    settings: Option<SettingsWindow>,
    /// The outcome of the last thing asked for in Settings.
    note: String,
    download: Option<String>,
}

impl App {
    /// The status item can only be made once the app is running.
    fn start(&mut self, mtm: MainThreadMarker) {
        let snapshot = self.poller.current();
        let mut widget = Widget::new(mtm, data_dir(), snapshot.clone(), self.look.clone());
        let room = self.ledger.room(&snapshot, activity::now());
        widget.receive(snapshot.clone(), room);

        login::repair();
        if let Some(app) = login::executable() {
            connect::repair(&self.claude_settings, &app);
        }
        if self.alerting.enabled() {
            alerts::request_permission(false);
        }

        let shortcuts = Shortcuts::new(widget.is_visible());
        let tray = build_tray(&self.config, &snapshot, &self.look, &shortcuts.menu);
        let _ = tray.set_visible(!widget.is_visible());
        // SAFETY: muda's NSMenu, kept alive by `shortcuts`.
        widget.set_menu(unsafe { &*shortcuts.menu.ns_menu().cast::<NSMenu>() });

        self.tray = Some(tray);
        self.widget = Some(widget);
        self.shortcuts = Some(shortcuts);
    }

    fn floating(&self) -> bool {
        self.widget.as_ref().is_some_and(Widget::is_visible)
    }

    fn set_floating(&mut self, floating: bool) {
        if let (Some(tray), Some(widget), Some(shortcuts)) =
            (&self.tray, self.widget.as_mut(), &self.shortcuts)
        {
            shortcuts.switch.set_text(switch_label(floating));
            widget.set_visible(floating);
            let _ = tray.set_visible(!floating);

            if floating {
                self.window.set_visible(false);
            }
        }

        self.paint();
    }

    fn paint(&self) {
        if let Some(tray) = self.tray.as_ref().filter(|_| !self.floating()) {
            paint(
                tray,
                &self.config,
                &self.poller.current(),
                &self.look,
                self.activity.as_ref(),
            );
        }
    }

    /// Pass a new look to everything that draws him.
    fn dressed(&mut self) {
        dress(&self.webview, &self.look);

        if let Some(widget) = self.widget.as_mut() {
            widget.set_look(self.look.clone());
        }

        self.paint();
    }

    fn reload_panel(&self) {
        let html = panel_html(
            &self.poller.current(),
            &self.look,
            &self.outfits,
            self.activity.as_ref(),
            &self.today(),
        );
        let _ = self.webview.load_html(&html);
    }

    /// Pick up drawings added since the last look.
    fn read_wardrobe(&mut self) {
        let dir = data_dir();
        let outfits = mascot::outfits(&self.wardrobe, |why| log(&dir, &why));
        let mascots = mascot::mascots(&self.wardrobe, |why| log(&dir, &why));
        let look = saved_look(&prefs::load(&dir), &mascots, &outfits);
        let changed = outfits != self.outfits || mascots != self.mascots;

        self.outfits = outfits;
        self.mascots = mascots;
        self.look = look;

        if changed {
            self.reload_panel();
            self.dressed();
        }
    }

    fn settings_state(&self) -> settings::State<'_> {
        settings::State {
            floating: self.floating(),
            look: &self.look,
            mascots: &self.mascots,
            outfits: &self.outfits,
            shelf: &self.shelf,
            connected: connect::is_connected(&self.claude_settings),
            outdated: connect::is_connected(&self.claude_settings)
                && !connect::is_current(&self.claude_settings),
            sound: prefs::load(&data_dir())["sound"] == true,
            receipts: wants_receipts(),
            notifications: self.alerting.enabled(),
            login: login::is_enabled(),
            bundled: login::executable().is_some(),
            note: &self.note,
            download: self.download.is_some(),
            version: updates::current(),
        }
    }

    fn show_settings(&self) {
        if let Some(settings) = &self.settings {
            settings.show(&self.settings_state());
        }
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<AppEvent>) {
        self.window.set_visible(false);
        self.read_wardrobe();

        if let Some(settings) = &self.settings {
            settings.focus();
            self.show_settings();
            return;
        }

        self.note.clear();
        let proxy = self.proxy.clone();
        let opened = SettingsWindow::open(target, &self.settings_state(), move |message| {
            let _ = proxy.send_event(AppEvent::Settings(message));
        });

        if opened.is_none() {
            log(&data_dir(), "Could not open the Settings window.");
        }
        self.settings = opened;
    }

    /// Something was changed or asked for in the Settings window.
    fn change(&mut self, message: &str) {
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            return;
        };
        let what = message["what"].as_str().unwrap_or_default();
        let id = message["value"].as_str().unwrap_or_default();
        let on = message["value"] == true;
        let dir = data_dir();
        self.note.clear();

        match what {
            "mode" => self.set_floating(id == "widget"),
            "mascot" => {
                if let Some(mascot) = self.mascots.iter().find(|mascot| mascot.id == id) {
                    self.look.mascot = mascot.clone();
                    prefs::set(&dir, "mascot", id);
                    self.reload_panel();
                    self.dressed();
                }
            }
            "outfit" => {
                if let Some(how) = self.shelf.locked(id) {
                    self.note = format!("Locked. To win it: {how}.");
                } else if let Some(outfit) = self.outfits.iter().find(|outfit| outfit.id == id) {
                    self.look.outfit = outfit.clone();
                    prefs::set(&dir, "outfit", id);
                    self.dressed();
                }
            }
            "colour" => {
                self.look.palette = Palette::from_id(id);
                prefs::set(&dir, "colour", self.look.palette.id);
                self.dressed();
            }
            "silly" => {
                self.look.silly = on;
                prefs::set(&dir, "silly", on);
                self.dressed();
            }
            "connect" => self.note = set_connected(&self.claude_settings, on),
            "update_hooks" => self.note = set_connected(&self.claude_settings, true),
            "sound" => {
                prefs::set(&dir, "sound", on);

                if on {
                    chime();
                }
            }
            "receipts" => prefs::set(&dir, "receipts", on),
            "notifications" => {
                self.alerting.set_enabled(on);

                if on {
                    alerts::request_permission(true);
                    // Proof that they arrive, or a line in the log if not.
                    alerts::deliver(&alerts::Alert {
                        id: "enabled",
                        title: "Claude Tracker".to_string(),
                        body: "Notifications are on.".to_string(),
                    });
                }
            }
            "login" => {
                if let Err(error) = login::set(on) {
                    self.note = format!("Could not set start at login: {error}");
                }
            }
            "drawings" => {
                if let Err(error) = mascot::prepare_wardrobe(&self.wardrobe) {
                    self.note = format!("Could not make the drawings folder: {error}");
                } else {
                    system::open(&self.wardrobe);
                    self.note =
                        "After adding a file, choose Settings… again to see it.".to_string();
                }
            }
            "notification_settings" => system::open(system::NOTIFICATION_SETTINGS),
            "refresh" => {
                let _ = self.refresh.send(Ask::You);
                self.note = "Checking your usage…".to_string();
            }
            "updates" => {
                self.note = "Checking for updates…".to_string();
                let proxy = self.proxy.clone();
                thread::spawn(move || {
                    let _ = proxy.send_event(AppEvent::Updates(updates::check()));
                });
            }
            "star" => system::open(updates::REPOSITORY),
            "download" => {
                if let Some(page) = &self.download {
                    system::open(page);
                }
            }
            _ => {}
        }

        self.show_settings();
    }

    fn update_answer(&mut self, answer: updates::Answer) {
        self.download = None;
        self.note = match answer {
            updates::Answer::Newer { version, page } => {
                self.download = Some(page);
                format!("Version {version} is available.")
            }
            updates::Answer::UpToDate => "You have the latest version.".to_string(),
            updates::Answer::Unknown(why) => why,
        };
        self.show_settings();
    }

    fn usage(&mut self, snapshot: Snapshot, refreshed: bool) {
        for alert in self.alerting.check(&snapshot, Utc::now()) {
            alerts::deliver(&alert);
        }

        send(&self.webview, &snapshot, refreshed);
        self.paint();

        for receipt in self.desk.read(&snapshot) {
            self.ledger.note(&receipt);

            if let Some(widget) = self.widget.as_mut() {
                widget.amend(&receipt);
            }
        }
        self.show_today();
        let room = self.ledger.room(&snapshot, activity::now());

        if refreshed && self.note.starts_with("Checking your usage") {
            self.note = snapshot
                .error
                .clone()
                .unwrap_or_else(|| "Usage is up to date.".to_string());
            self.show_settings();
        }
        if let Some(widget) = self.widget.as_mut() {
            widget.receive(snapshot, room);
        }
    }

    fn activity(&mut self, report: Report) {
        if report.finished && prefs::load(&data_dir())["sound"] == true {
            chime();
        }

        if let Some(body) = report.waiting.filter(|_| self.alerting.enabled()) {
            alerts::deliver(&alerts::Alert {
                id: "waiting",
                title: "Claude is waiting for you".to_string(),
                body,
            });
        }

        self.activity = report.shown;
        act(&self.webview, self.activity.as_ref());
        self.paint();

        if let Some(widget) = self.widget.as_mut() {
            widget.set_activity(self.activity.clone(), report.finished);

            // There is one slip, so of tasks that end together the last stays.
            for bill in report.bills.into_iter().filter(|_| wants_receipts()) {
                let receipt = self.desk.finish(bill);
                let new = self.ledger.note(&receipt);
                let prize = new
                    .then(|| self.shelf.finished(Local::now().date_naive()))
                    .flatten()
                    .map(|prize| prize.label);
                widget.hand_over(&receipt, prize, self.tray.as_ref().and_then(item_frame));

                if receipt.share == Share::Counting {
                    let _ = self.refresh.send(Ask::Receipt);
                }
            }
        }
        self.show_today();
        self.show_settings();
    }

    /// The panel has drawn the weekly card, to be copied or saved.
    fn share(&mut self, how: &str, address: &str) {
        // Nothing to boast about yet.
        if self.ledger.days().is_empty() {
            return;
        }

        let today = Local::now().date_naive();
        let outcome = if how == "copy" {
            card::copy(address).map(|()| None)
        } else {
            let folder = PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Pictures/Claude Tracker");

            card::save(address, &folder, &format!("My week {today}")).map(Some)
        };
        let answer = match outcome {
            Ok(file) => {
                let prize = self.shelf.shared(today).map(|prize| prize.label);

                // Finder would cover the news of a prize.
                if let Some(file) = file.as_ref().filter(|_| prize.is_none()) {
                    system::reveal(file);
                }

                let words = if file.is_some() {
                    "Saved in Pictures, in Claude Tracker."
                } else {
                    "Copied. Paste it anywhere."
                };

                json!({"words": words, "prize": prize})
            }
            Err(error) => json!({"words": error, "prize": null}),
        };
        let _ = self
            .webview
            .evaluate_script(&format!("window.shared?.({})", script_json(&answer)));
        self.show_settings();
    }

    /// The panel has drawn a receipt, to be copied. No prize is won by it: they
    /// are for the weekly card.
    fn copy_receipt(&self, address: &str) {
        let words = match card::copy(address) {
            Ok(()) => "Copied. Paste it anywhere.".to_string(),
            Err(error) => error,
        };
        let _ = self.webview.evaluate_script(&format!(
            "window.receiptCopied?.({})",
            script_json(&json!(words))
        ));
    }

    /// The day's receipts, and how many more tasks fit in the session.
    fn today(&self) -> Value {
        let now = activity::now();
        let mut today = self.ledger.today(now);
        today["room"] = json!(self.ledger.room(&self.poller.current(), now));

        today
    }

    fn show_today(&self) {
        let today = script_json(&self.today());
        let _ = self
            .webview
            .evaluate_script(&format!("window.today?.({today})"));
    }

    /// Open the panel where it has been put, with everything up to date.
    fn open_panel(&mut self) {
        self.window.set_visible(true);
        self.window.set_focus();

        if let Some(widget) = self.widget.as_mut() {
            widget.put_receipt_away();
        }

        send(&self.webview, &self.poller.current(), false);
        dress(&self.webview, &self.look);
        act(&self.webview, self.activity.as_ref());
        self.show_today();
    }

    /// Open the panel by the mascot, or under the menu bar item.
    fn open_panel_nearby(&mut self) {
        let floating = self.widget.as_ref().filter(|widget| widget.is_visible());

        if let Some((mascot, screen)) = floating.and_then(Widget::place) {
            ns_window(&self.window).setFrameTopLeftPoint(beside(mascot, screen));
        } else if let Some((item, screen)) = self.tray.as_ref().and_then(item_frame) {
            place_under(&self.window, item.origin.x + item.size.width / 2.0, screen);
        }

        self.open_panel();
    }
}

pub fn run(config: Config) {
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let proxy = event_loop.create_proxy();
    let tray_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        let _ = tray_proxy.send_event(AppEvent::Tray(event));
    }));
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = menu_proxy.send_event(AppEvent::Menu(event));
    })));

    // Without this, App Nap throttles the timer of an app with no open window.
    // The token is held for as long as the app runs.
    let _activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Checking Claude usage"),
    );

    let dir = data_dir();
    let poller = Poller::new(dir.clone());
    let first = poller.current();
    let ledger = Ledger::load(&dir);
    let shelf = Shelf::load(&dir, &ledger.days());
    let wardrobe = dir.join("wardrobe");
    let outfits = mascot::outfits(&wardrobe, |why| log(&dir, &why));
    let mascots = mascot::mascots(&wardrobe, |why| log(&dir, &why));
    let look = saved_look(&prefs::load(&dir), &mascots, &outfits);

    let window = WindowBuilder::new()
        .with_title("Claude Tracker")
        .with_inner_size(LogicalSize::new(WIDTH, HEIGHT))
        .with_resizable(false)
        .with_visible(false)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_movable_by_window_background(false)
        .build(&event_loop)
        .expect("could not create the panel window");
    style_as_panel(&window);

    let panel_proxy = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_html(panel_html(
            &first,
            &look,
            &outfits,
            None,
            &ledger.today(activity::now()),
        ))
        .with_accept_first_mouse(true)
        .with_ipc_handler(move |request| {
            let _ = panel_proxy.send_event(AppEvent::Panel(request.body().clone()));
        })
        .build(&window)
        .expect("could not create the panel");

    let (refresh, refresh_requests) = channel();
    let mut worker = Some((config.clone(), refresh_requests));
    let mut app = App {
        claude_settings: config.claude_config_dir.join("settings.json"),
        config,
        proxy,
        refresh,
        poller,
        alerting: Alerts::load(dir),
        wardrobe,
        mascots,
        outfits,
        look,
        activity: None,
        desk: Desk::default(),
        ledger,
        shelf,
        window,
        webview,
        tray: None,
        widget: None,
        shortcuts: None,
        settings: None,
        note: String::new(),
        download: None,
    };
    let mut hide_at: Option<Instant> = None;
    // Whether the panel was open when the mouse went down on the item. Focus can
    // be lost, and the panel hidden, before the button comes back up.
    let mut was_open = false;
    let mut next_tick = Instant::now();

    event_loop.run(move |event, target, control_flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                if let Some((config, requests)) = worker.take() {
                    if let Some(mtm) = MainThreadMarker::new() {
                        app.start(mtm);
                    }

                    let watcher = app.proxy.clone();
                    let poller = app.proxy.clone();
                    thread::spawn(move || follow(watcher));
                    thread::spawn(move || watch(config, requests, poller));
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if hide_at.is_some_and(|at| Instant::now() >= at) {
                    app.window.set_visible(false);
                    hide_at = None;
                }
            }
            // Opening the app again brings the menu bar item back, in case the
            // widget cannot be found.
            Event::Reopen { .. } => {
                if app.floating() {
                    app.set_floating(false);
                    app.show_settings();
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Focused(focused),
                ..
            } if window_id == app.window.id() => {
                hide_at = (!focused).then(|| Instant::now() + BLUR_DELAY);
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == app.window.id() {
                    app.window.set_visible(false);
                } else if app.settings.as_ref().map(SettingsWindow::id) == Some(window_id) {
                    app.settings = None;
                }
            }
            Event::UserEvent(AppEvent::Tray(TrayIconEvent::Click {
                button_state: MouseButtonState::Down,
                ..
            })) => {
                was_open = app.window.is_visible();
            }
            Event::UserEvent(AppEvent::Tray(TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                rect,
                ..
            })) => {
                hide_at = None;

                // A right click opens the menu, so get the panel out of the way.
                if button != MouseButton::Left || was_open {
                    app.window.set_visible(false);
                } else {
                    position_under(&app.window, rect.position.x, f64::from(rect.size.width));
                    app.open_panel();
                }
            }
            Event::UserEvent(AppEvent::Menu(event)) => match event.id().0.as_str() {
                "switch" => {
                    app.set_floating(!app.floating());
                    app.show_settings();
                }
                "today" => {
                    hide_at = None;
                    app.open_panel_nearby();
                }
                "settings" => app.open_settings(target),
                "quit" => {
                    app.tray = None;
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                _ => {}
            },
            Event::UserEvent(AppEvent::Panel(message)) => match message.as_str() {
                "refresh" => {
                    let _ = app.refresh.send(Ask::You);
                }
                "sync" => {
                    send(&app.webview, &app.poller.current(), false);
                    app.show_today();
                }
                message => {
                    if let Some((how, address)) = message
                        .strip_prefix("card ")
                        .and_then(|rest| rest.split_once(' '))
                    {
                        app.share(how, address);
                    } else if let Some(address) = message.strip_prefix("receipt ") {
                        app.copy_receipt(address);
                    }
                }
            },
            Event::UserEvent(AppEvent::Settings(message)) => app.change(&message),
            Event::UserEvent(AppEvent::Updates(answer)) => app.update_answer(answer),
            Event::UserEvent(AppEvent::Usage(snapshot, refreshed)) => {
                app.usage(snapshot, refreshed);
            }
            Event::UserEvent(AppEvent::Activity(report)) => app.activity(report),
            _ => {}
        }

        let widget_tick = app
            .widget
            .as_mut()
            .filter(|widget| widget.is_active())
            .map(|widget| {
                if Instant::now() >= next_tick {
                    widget.tick();
                    next_tick = Instant::now() + WIDGET_TICK;
                }

                next_tick
            });

        if app.floating() && app.widget.as_ref().is_some_and(Widget::take_click) {
            hide_at = None;

            if app.window.is_visible() {
                app.window.set_visible(false);
            } else {
                app.open_panel_nearby();
            }
        }

        *control_flow = match hide_at.into_iter().chain(widget_tick).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
    });
}

/// Polls on a timer, and at once when the panel asks. A single thread, so two
/// requests to Anthropic never overlap. Told to slow down, it waits longer.
fn watch(config: Config, refresh: Receiver<Ask>, proxy: EventLoopProxy<AppEvent>) {
    let poller = Poller::new(data_dir());
    let mut asked = None;
    let mut refusals = 0;

    loop {
        let mut answer = None;
        let fetch = || {
            let result = client::fetch(&config);
            answer = Some(match &result {
                Err(Unavailable::RateLimited(wait)) => Some(wait.unwrap_or(0)),
                _ => None,
            });

            result
        };
        let snapshot = if asked.is_some() {
            poller.poll(fetch)
        } else {
            poller.poll_if_stale(config.stale_after, fetch)
        };

        // `None` means the stored reading was fresh and nothing was asked.
        let wait = answer.flatten();
        if answer.is_some() {
            refusals = if wait.is_some() { refusals + 1 } else { 0 };
        }

        let refreshed = asked == Some(Ask::You);
        if proxy
            .send_event(AppEvent::Usage(snapshot, refreshed))
            .is_err()
        {
            return;
        }

        let interval = pause(config.poll_interval, refusals, wait.unwrap_or(0));
        let until = Instant::now() + interval;
        asked = loop {
            match refresh.recv_timeout(until.saturating_duration_since(Instant::now())) {
                // Told to slow down, so the receipt gets the last reading.
                Ok(Ask::Receipt) if refusals > 0 => {
                    let _ = proxy.send_event(AppEvent::Usage(poller.current(), false));
                }
                Ok(ask) => break Some(ask),
                Err(RecvTimeoutError::Timeout) => break None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
    }
}

/// How long until the next check: doubled for each refusal in a row, and never
/// less than Anthropic asked for, up to an hour.
fn pause(interval: u64, refusals: u32, asked: u64) -> Duration {
    let doubled = interval.saturating_mul(1 << refusals.min(4));

    Duration::from_secs(doubled.max(asked).min(3600).max(interval))
}

/// Reports what Claude Code is doing, as its hooks write it down.
fn follow(proxy: EventLoopProxy<AppEvent>) {
    let dir = data_dir();
    let mut tracker = Tracker::default();

    loop {
        if let Some(report) = tracker.look(&dir) {
            if proxy.send_event(AppEvent::Activity(report)).is_err() {
                return;
            }
        }

        thread::sleep(ACTIVITY_TICK);
    }
}

/// Add or remove the hooks. Returns what to tell the user.
fn set_connected(settings: &Path, connected: bool) -> String {
    let outcome = if connected {
        let Some(app) = login::executable() else {
            return "Run Claude Tracker as an app to connect it.".to_string();
        };

        connect::connect(settings, &app).map(|()| {
            let mut message = format!("Connected. The hooks are in {}.", settings.display());

            if connect::backup(settings).exists() {
                message.push_str(&format!(
                    "\nA copy from before is at {}.",
                    connect::backup(settings).display()
                ));
            }
            message.push_str("\nIf an open Claude Code session does not react, start a new one.");

            message
        })
    } else {
        connect::disconnect(settings).map(|()| {
            activity::clear(&data_dir());
            "Disconnected. The hooks have been removed.".to_string()
        })
    };

    outcome.unwrap_or_else(|error| error)
}

/// Receipts are on until turned off.
fn wants_receipts() -> bool {
    prefs::load(&data_dir())["receipts"] != false
}

fn chime() {
    if let Some(sound) = NSSound::soundNamed(&NSString::from_str("Glass")) {
        sound.play();
    }
}

/// What was chosen last time, where it still exists.
fn saved_look(saved: &Value, mascots: &[Mascot], outfits: &[Outfit]) -> Look {
    let chosen = |key: &str| saved[key].as_str().unwrap_or_default();

    Look {
        mascot: mascots
            .iter()
            .find(|mascot| mascot.id == chosen("mascot"))
            .cloned()
            .unwrap_or_else(Mascot::built_in),
        outfit: outfits
            .iter()
            .find(|outfit| outfit.id == chosen("outfit"))
            .cloned()
            .unwrap_or_else(Outfit::plain),
        palette: Palette::from_id(chosen("colour")),
        silly: saved["silly"].as_bool().unwrap_or(true),
    }
}

fn icon(config: &Config, snapshot: &Snapshot, look: &Look, mood: Mood) -> Option<Icon> {
    let percent = snapshot
        .headline_percent(config.menu_bar_metric)
        .map(|percent| (percent / ICON_BUCKET).round() * ICON_BUCKET);
    let side = mascot::ICON_PIXELS as u32;

    // Two pixels per point: 32px drawn at 16pt, sharp on Retina.
    let rgba = look.mascot.icon_rgba(percent, mood);

    Icon::from_rgba_with_scale(rgba, side, side, 2.0).ok()
}

fn build_tray(config: &Config, snapshot: &Snapshot, look: &Look, menu: &Menu) -> TrayIcon {
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_menu_on_left_click(false)
        .with_title(snapshot.menu_bar_label(config.menu_bar_metric))
        .with_tooltip(snapshot.tooltip());

    if let Some(icon) = icon(config, snapshot, look, snapshot.mood()) {
        builder = builder.with_icon_templated(icon);
    }

    builder.build().expect("could not create the menu bar item")
}

fn paint(
    tray: &TrayIcon,
    config: &Config,
    snapshot: &Snapshot,
    look: &Look,
    activity: Option<&Activity>,
) {
    let mood = activity.map_or_else(|| snapshot.mood(), |activity| activity.state.mood());
    let mut tooltip = snapshot.tooltip();

    if let Some(activity) = activity {
        let mut lines = vec![activity.text.clone()];
        lines.extend(activity.helpers.iter().cloned());
        tooltip = format!("{}\n{tooltip}", lines.join("\n"));
    }

    let _ = tray.set_icon_templated(icon(config, snapshot, look, mood));
    tray.set_title(Some(snapshot.menu_bar_label(config.menu_bar_metric)));
    let _ = tray.set_tooltip(Some(tooltip));
}

fn panel_html(
    snapshot: &Snapshot,
    look: &Look,
    outfits: &[Outfit],
    activity: Option<&Activity>,
    today: &Value,
) -> String {
    include_str!("../assets/panel.html")
        .replace("__ART__", &look.mascot.svg())
        .replace("__EXTRAS__", &mascot::svg_extras(outfits))
        .replace("__LOOK__", &script_json(&look_json(look)))
        .replace("__USAGE__", &script_json(&snapshot.to_json()))
        .replace("__ACTIVITY__", &script_json(&activity_json(activity)))
        .replace("__TODAY__", &script_json(today))
}

fn look_json(look: &Look) -> Value {
    json!({
        "outfit": mascot::safe_id(&look.outfit.id),
        "colour": format!("#{:06X}", look.palette.body),
        "hidesEyes": look.outfit.covers(&look.mascot.eyes(Eyes::Open)),
        "squares": look
            .squares(Mood::Done)
            .iter()
            .map(|(x, y, rgb)| json!([x, y, format!("#{rgb:06X}")]))
            .collect::<Vec<_>>(),
    })
}

fn activity_json(activity: Option<&Activity>) -> Value {
    activity.map_or(Value::Null, |activity| {
        json!({
            "mood": activity.state.mood().name(),
            "text": activity.text,
            "helpers": activity.helpers,
        })
    })
}

/// JSON that is safe inside a `<script>` element.
fn script_json(value: &Value) -> String {
    value.to_string().replace('<', "\\u003c")
}

fn send(webview: &WebView, snapshot: &Snapshot, refreshed: bool) {
    let script = format!(
        "window.receive?.({}, {refreshed})",
        script_json(&snapshot.to_json())
    );
    let _ = webview.evaluate_script(&script);
}

fn dress(webview: &WebView, look: &Look) {
    let script = format!("window.dress?.({})", script_json(&look_json(look)));
    let _ = webview.evaluate_script(&script);
}

fn act(webview: &WebView, activity: Option<&Activity>) {
    let script = format!("window.act?.({})", script_json(&activity_json(activity)));
    let _ = webview.evaluate_script(&script);
}

/// Where the menu bar item is, and the part of its screen below the menu bar.
fn item_frame(tray: &TrayIcon) -> Option<(NSRect, NSRect)> {
    let mtm = MainThreadMarker::new()?;
    let item = tray.ns_status_item()?.button(mtm)?.window()?;

    Some((item.frame(), item.screen()?.visibleFrame()))
}

fn ns_window(window: &Window) -> &NSWindow {
    // SAFETY: tao returns its live NSWindow, used only on the main thread.
    unsafe { &*window.ns_window().cast::<NSWindow>() }
}

/// Keep the system's rounded corners and shadow, without any title bar buttons.
fn style_as_panel(window: &Window) {
    let panel = ns_window(window);

    for button in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = panel.standardWindowButton(button) {
            button.setHidden(true);
        }
    }

    panel.setMovable(false);
    panel.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace);
}

/// Centre the panel under the menu bar item, on the screen that was clicked.
/// `item_x` and `item_width` are in that screen's physical pixels.
fn position_under(window: &Window, item_x: f64, item_width: f64) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let mouse = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let screen = screens.iter().find(|screen| {
        let frame = screen.frame();

        mouse.x >= frame.origin.x
            && mouse.x <= frame.origin.x + frame.size.width
            && mouse.y >= frame.origin.y
            && mouse.y <= frame.origin.y + frame.size.height
    });
    let Some(screen) = screen.or_else(|| NSScreen::mainScreen(mtm)) else {
        return;
    };

    let centre = (item_x + item_width / 2.0) / screen.backingScaleFactor();
    place_under(window, centre, screen.visibleFrame());
}

/// Centre the panel on a point along the menu bar. `visible` is the part of the
/// screen below it.
fn place_under(window: &Window, centre: f64, visible: NSRect) {
    let x = (centre - WIDTH / 2.0)
        .min(visible.origin.x + visible.size.width - WIDTH)
        .max(visible.origin.x);

    // AppKit measures upwards from the bottom, so this is just below the bar.
    ns_window(window).setFrameTopLeftPoint(NSPoint::new(x, visible.origin.y + visible.size.height));
}

/// The top left corner of the panel when it opens by the mascot: over him, under
/// him, or where there is no room for that, on the side with more.
fn beside(mascot: NSRect, screen: NSRect) -> NSPoint {
    let centre = mascot.origin.x + mascot.size.width / 2.0;
    let (right, top) = (
        screen.origin.x + screen.size.width,
        screen.origin.y + screen.size.height,
    );
    let over = mascot.origin.y + mascot.size.height + GAP + HEIGHT;
    let under = mascot.origin.y - GAP;
    let mut x = centre - WIDTH / 2.0;

    let y = if over <= top {
        over
    } else if under - HEIGHT >= screen.origin.y {
        under
    } else {
        x = if centre > screen.origin.x + screen.size.width / 2.0 {
            mascot.origin.x - WIDTH
        } else {
            mascot.origin.x + mascot.size.width
        };

        over.min(top)
    };

    NSPoint::new(x.min(right - WIDTH).max(screen.origin.x), y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::State;

    #[test]
    fn fills_in_the_whole_panel_template() {
        let outfits = mascot::outfits(Path::new("/nonexistent"), |_| {});
        let look = saved_look(&json!({}), &[], &outfits);
        let activity = Activity {
            state: State::Writing,
            text: "Editing </script><i>".to_string(),
            helpers: vec!["Explore: </script><u>".to_string()],
        };
        let html = panel_html(
            &Snapshot::unavailable("</script><b>"),
            &look,
            &outfits,
            Some(&activity),
            &json!({"receipts": [{"name": "</script><s>"}]}),
        );

        assert!(!html.contains("__"));
        assert!(!html.contains("</script><b>") && !html.contains("</script><i>"));
        assert!(!html.contains("</script><s>"));
        assert!(html.contains("\\u003c/script>"));
    }

    #[test]
    fn opens_by_the_mascot_without_covering_him() {
        let rect = |x, y, width, height| {
            NSRect::new(
                NSPoint::new(x, y),
                objc2_foundation::NSSize::new(width, height),
            )
        };
        let tall = rect(0.0, 0.0, 1500.0, 1000.0);

        let low = beside(rect(1400.0, 20.0, 88.0, 88.0), tall);
        assert_eq!((low.x, low.y), (1500.0 - WIDTH, 108.0 + GAP + HEIGHT));
        assert_eq!(beside(rect(700.0, 800.0, 88.0, 88.0), tall).y, 800.0 - GAP);

        let short = rect(0.0, 0.0, 1500.0, 700.0);
        let middle = beside(rect(1000.0, 300.0, 88.0, 88.0), short);
        assert_eq!((middle.x, middle.y), (1000.0 - WIDTH, 700.0));
    }

    #[test]
    fn waits_longer_each_time_it_is_refused() {
        let seconds = |refusals, asked| pause(120, refusals, asked).as_secs();

        assert_eq!(seconds(0, 0), 120);
        assert_eq!(seconds(1, 0), 240);
        assert_eq!(seconds(2, 0), 480);
        assert_eq!(seconds(1, 900), 900);
        assert_eq!(seconds(30, 90_000), 3600);
    }

    #[test]
    fn remembers_the_look_and_forgets_what_is_gone() {
        let outfits = mascot::outfits(Path::new("/nonexistent"), |_| {});
        let look = saved_look(
            &json!({"outfit": "crown", "colour": "ocean", "mascot": "gone", "silly": false}),
            &[],
            &outfits,
        );

        assert_eq!(look.outfit.id, "crown");
        assert_eq!(look.palette.id, "ocean");
        assert_eq!(look.mascot.id, "claude");
        assert!(!look.silly);
    }
}
