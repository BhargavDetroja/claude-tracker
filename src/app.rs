//! The app shows itself one of two ways: a menu bar item with a panel that drops
//! out of it, or a floating widget. There is no main window and no Dock icon.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSMenu, NSScreen, NSWindow, NSWindowButton, NSWindowCollectionBehavior,
};
use objc2_foundation::{NSActivityOptions, NSPoint, NSProcessInfo, NSString};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{
    ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS, WindowExtMacOS,
};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::{WebView, WebViewBuilder};

use crate::client;
use crate::config::{data_dir, Config, ICON_BUCKET};
use crate::mascot;
use crate::poller::Poller;
use crate::snapshot::Snapshot;
use crate::widget::Widget;

const WIDTH: f64 = 340.0;
const HEIGHT: f64 = 430.0;

/// How long after losing focus the panel hides, leaving time for a click on the
/// menu bar item to be seen as "close" rather than "reopen".
const BLUR_DELAY: Duration = Duration::from_millis(100);

/// How often the floating widget animates and looks for the mouse.
const WIDGET_TICK: Duration = Duration::from_millis(100);

enum AppEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// A message from the panel.
    Panel(String),
    /// A finished poll; true when the Refresh button asked for it.
    Usage(Snapshot, bool),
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

    let poller = Poller::new(data_dir());
    let first = poller.current();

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
        .with_html(panel_html(&first))
        .with_accept_first_mouse(true)
        .with_ipc_handler(move |request| {
            let _ = panel_proxy.send_event(AppEvent::Panel(request.body().clone()));
        })
        .build(&window)
        .expect("could not create the panel");

    let (refresh, refresh_requests) = channel();
    let mut first = Some(first);
    let mut tray: Option<TrayIcon> = None;
    let mut hide_at: Option<Instant> = None;
    // Whether the panel was open when the mouse went down on the item. Focus can
    // be lost, and the panel hidden, before the button comes back up.
    let mut was_open = false;
    let mut worker = Some((refresh_requests, proxy));
    let mut widget: Option<Widget> = None;
    let mut choices: Option<Choices> = None;
    let mut next_tick = Instant::now();
    let worker_config = config.clone();

    event_loop.run(move |event, _, control_flow| {
        match event {
            // The status item can only be made once the app is running.
            Event::NewEvents(StartCause::Init) => {
                if let (Some(snapshot), Some(mtm)) = (first.take(), MainThreadMarker::new()) {
                    let floating = Widget::new(mtm, data_dir(), snapshot.clone());
                    let both = Choices::new(floating.is_visible());
                    let item = build_tray(&config, &snapshot, &both.menu);
                    let _ = item.set_visible(!floating.is_visible());

                    // SAFETY: muda's NSMenu, kept alive by `choices`.
                    floating.set_menu(unsafe { &*both.menu.ns_menu().cast::<NSMenu>() });

                    tray = Some(item);
                    widget = Some(floating);
                    choices = Some(both);
                }
                if let Some((requests, proxy)) = worker.take() {
                    let config = worker_config.clone();
                    thread::spawn(move || watch(config, requests, proxy));
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if hide_at.is_some_and(|at| Instant::now() >= at) {
                    window.set_visible(false);
                    hide_at = None;
                }
            }
            Event::UserEvent(AppEvent::Menu(event))
                if event.id() == "menu_bar" || event.id() == "widget" =>
            {
                if let (Some(choices), Some(tray), Some(widget)) =
                    (&choices, &tray, widget.as_mut())
                {
                    let floating = event.id() == "widget";
                    choices.check(floating);
                    widget.set_visible(floating);
                    let _ = tray.set_visible(!floating);

                    if floating {
                        window.set_visible(false);
                    } else {
                        paint(tray, &config, &poller.current());
                    }
                }
            }
            Event::UserEvent(AppEvent::Menu(event)) if event.id() == "refresh" => {
                let _ = refresh.send(());
            }
            // Opening the app again brings the menu bar item back, in case the
            // widget cannot be found.
            Event::Reopen { .. } => {
                if let (Some(choices), Some(tray), Some(widget)) =
                    (&choices, &tray, widget.as_mut())
                {
                    if widget.is_visible() {
                        choices.check(false);
                        widget.set_visible(false);
                        let _ = tray.set_visible(true);
                        paint(tray, &config, &poller.current());
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => {
                hide_at = (!focused).then(|| Instant::now() + BLUR_DELAY);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
            }
            Event::UserEvent(AppEvent::Tray(TrayIconEvent::Click {
                button_state: MouseButtonState::Down,
                ..
            })) => {
                was_open = window.is_visible();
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
                    window.set_visible(false);
                } else {
                    position_under(&window, rect.position.x, f64::from(rect.size.width));
                    window.set_visible(true);
                    window.set_focus();
                    send(&webview, &poller.current(), false);
                }
            }
            Event::UserEvent(AppEvent::Menu(event)) if event.id() == "quit" => {
                tray = None;
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(AppEvent::Panel(message)) => match message.as_str() {
                "refresh" => {
                    let _ = refresh.send(());
                }
                "sync" => send(&webview, &poller.current(), false),
                _ => {}
            },
            Event::UserEvent(AppEvent::Usage(snapshot, refreshed)) => {
                let floating = widget.as_ref().is_some_and(Widget::is_visible);

                if let Some(tray) = tray.as_ref().filter(|_| !floating) {
                    paint(tray, &config, &snapshot);
                }
                send(&webview, &snapshot, refreshed);

                if let Some(widget) = widget.as_mut() {
                    widget.update(snapshot);
                }
            }
            _ => {}
        }

        let widget_tick = widget
            .as_mut()
            .filter(|widget| widget.is_visible())
            .map(|widget| {
                if Instant::now() >= next_tick {
                    widget.tick();
                    next_tick = Instant::now() + WIDGET_TICK;
                }

                next_tick
            });

        *control_flow = match hide_at.into_iter().chain(widget_tick).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
    });
}

/// Polls on a timer, and at once when the panel asks. A single thread, so two
/// requests to Anthropic never overlap.
fn watch(config: Config, refresh: Receiver<()>, proxy: EventLoopProxy<AppEvent>) {
    let poller = Poller::new(data_dir());
    let interval = Duration::from_secs(config.poll_interval);
    let mut asked = false;

    loop {
        let fetch = || client::fetch(&config);
        let snapshot = if asked {
            poller.poll(fetch)
        } else {
            poller.poll_if_stale(config.stale_after, fetch)
        };

        if proxy.send_event(AppEvent::Usage(snapshot, asked)).is_err() {
            return;
        }

        asked = match refresh.recv_timeout(interval) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

fn icon(config: &Config, snapshot: &Snapshot) -> Option<Icon> {
    let percent = snapshot
        .headline_percent(config.menu_bar_metric)
        .map(|percent| (percent / ICON_BUCKET).round() * ICON_BUCKET);
    let side = mascot::ICON_PIXELS as u32;

    // Two pixels per point: 32px drawn at 16pt, sharp on Retina.
    Icon::from_rgba_with_scale(mascot::icon_rgba(percent), side, side, 2.0).ok()
}

/// The menu, shared by the menu bar item and the widget, with its two ways of
/// showing the app. Exactly one is ticked.
struct Choices {
    menu: Menu,
    menu_bar: CheckMenuItem,
    widget: CheckMenuItem,
}

impl Choices {
    fn new(floating: bool) -> Self {
        let menu = Menu::new();
        let menu_bar =
            CheckMenuItem::with_id("menu_bar", "Show in menu bar", true, !floating, None);
        let widget =
            CheckMenuItem::with_id("widget", "Show as floating widget", true, floating, None);

        menu.append_items(&[
            &MenuItem::new("Claude Tracker", true, None),
            &PredefinedMenuItem::separator(),
            &menu_bar,
            &widget,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("refresh", "Refresh now", true, None),
            &MenuItem::with_id("quit", "Quit Claude Tracker", true, None),
        ])
        .expect("could not create the menu");

        Self {
            menu,
            menu_bar,
            widget,
        }
    }

    /// A click toggles the clicked item, so both are set afresh.
    fn check(&self, floating: bool) {
        self.menu_bar.set_checked(!floating);
        self.widget.set_checked(floating);
    }
}

fn build_tray(config: &Config, snapshot: &Snapshot, menu: &Menu) -> TrayIcon {
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_menu_on_left_click(false)
        .with_title(snapshot.menu_bar_label(config.menu_bar_metric))
        .with_tooltip(snapshot.tooltip());

    if let Some(icon) = icon(config, snapshot) {
        builder = builder.with_icon_templated(icon);
    }

    builder.build().expect("could not create the menu bar item")
}

fn paint(tray: &TrayIcon, config: &Config, snapshot: &Snapshot) {
    let _ = tray.set_icon_templated(icon(config, snapshot));
    tray.set_title(Some(snapshot.menu_bar_label(config.menu_bar_metric)));
    let _ = tray.set_tooltip(Some(snapshot.tooltip()));
}

fn panel_html(snapshot: &Snapshot) -> String {
    let (top, bottom) = mascot::body_bounds();

    include_str!("../assets/panel.html")
        .replace("__GRID__", &mascot::GRID.to_string())
        .replace("__ROWS__", &mascot::svg_rows())
        .replace("__BODY_TOP__", &top.to_string())
        .replace("__BODY_BOTTOM__", &bottom.to_string())
        .replace("__USAGE__", &script_json(snapshot))
}

/// JSON that is safe inside a `<script>` element.
fn script_json(snapshot: &Snapshot) -> String {
    snapshot.to_json().to_string().replace('<', "\\u003c")
}

fn send(webview: &WebView, snapshot: &Snapshot, refreshed: bool) {
    let script = format!("window.receive?.({}, {refreshed})", script_json(snapshot));
    let _ = webview.evaluate_script(&script);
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

    let visible = screen.visibleFrame();
    let centre = (item_x + item_width / 2.0) / screen.backingScaleFactor();
    let x = (centre - WIDTH / 2.0)
        .min(visible.origin.x + visible.size.width - WIDTH)
        .max(visible.origin.x);

    // AppKit measures upwards from the bottom, so this is just below the bar.
    ns_window(window).setFrameTopLeftPoint(NSPoint::new(x, visible.origin.y + visible.size.height));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_the_whole_panel_template() {
        let html = panel_html(&Snapshot::unavailable("</script><b>"));

        assert!(!html.contains("__"));
        assert!(!html.contains("</script><b>"));
        assert!(html.contains("\\u003c/script>"));
    }
}
