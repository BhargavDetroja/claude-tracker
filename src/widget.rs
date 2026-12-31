//! The floating widget, shown instead of the menu bar item if chosen: a faded
//! mascot above other windows that opens into a small usage card under the
//! mouse. Drag it anywhere; click it for the panel and right click it for the
//! menu. While Claude Code is
//! at work a speech bubble says what it is doing.
//!
//! It is drawn with AppKit rather than a web view, in a non-activating panel so
//! that touching it never takes focus from the app you are working in.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

use crate::activity::Activity;
use crate::bubble::Bubble;
use crate::crew::Crew;
use crate::mascot::{self, Eyes, Look, Mood};
use crate::prefs;
use crate::receipt::Receipt;
use crate::slip::{self, Slip};
use crate::snapshot::{duration, Snapshot};
use chrono::{DateTime, Utc};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSBackingStoreType, NSBezierPath, NSColor, NSEvent,
    NSEventModifierFlags, NSFloatingWindowLevel, NSFont, NSFontAttributeName, NSFontWeightRegular,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSMenu, NSPanel, NSScreen,
    NSStringDrawing, NSView, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

/// The widget at rest, in points: a square holding the mascot, with room
/// around him for hats and props.
pub const SIDE: f64 = 88.0;
/// The width of the card shown under the mouse.
const CARD_WIDTH: f64 = 244.0;
/// Points per mascot cell.
const CELL: f64 = 4.0;
/// Where the top left of his grid sits.
const LEFT: f64 = (SIDE - mascot::GRID as f64 * CELL) / 2.0;
const TOP: f64 = 16.0;
/// How far above the bottom edge the usage bar sits.
const BAR: f64 = 6.0;
const FADED: f64 = 0.8;
const MARGIN: f64 = 20.0;
/// How long a shuffle and blink takes, in milliseconds.
const ACT: u128 = 1200;
/// The wave when he appears, and the party when a task is done.
const WAVE: u128 = 2400;
const PARTY: u128 = 2400;
/// Every few minutes with nothing to do, he takes a short break.
const BREAK_EVERY: u128 = 180_000;
const BREAK_AT: u128 = 90_000;
const BREAK_LASTS: u128 = 8_000;
/// Points the mouse can wander in a click before it is a drag.
const WANDER: f64 = 3.0;

/// One moment of his animation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    /// Points off the ground.
    lift: f64,
    eyes_shut: bool,
    /// Which pair of feet is raised.
    step: Option<usize>,
    /// Points to one side: a tremble or a dance.
    shake: f64,
    /// How far the "z" has floated up.
    drift: f64,
    /// Whether the left and right arm are up.
    arms: [bool; 2],
    /// The step of a moving prop.
    frame: usize,
    /// The step of a moving outfit.
    spin: usize,
    /// A prop for a break, in place of the usual one.
    moment: Option<Mood>,
}

/// What decides how he stands. Times are in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Scene {
    /// Since he appeared.
    running: u128,
    since_opened: Option<u128>,
    since_done: Option<u128>,
    mood: Mood,
    open: bool,
    silly: bool,
}

/// He waves when he appears. Every ten seconds, and each time the card opens,
/// he shuffles his feet and blinks; opening it also makes him hop. Asleep, he
/// only dozes until the card opens; worried, he trembles; waiting for you, he
/// waves; done, he jumps with both arms up. With nothing to do he sometimes has
/// a coffee, a dance or a nap.
fn pose(scene: Scene) -> Pose {
    let Scene {
        running,
        since_opened,
        since_done,
        mood,
        open,
        silly,
    } = scene;
    let dozing = |drift| Pose {
        eyes_shut: true,
        drift,
        ..Pose::default()
    };
    let drift = if running / 1000 % 2 == 1 {
        CELL / 2.0
    } else {
        0.0
    };

    if mood == Mood::Asleep && !open {
        return dozing(drift);
    }

    let mut pose = Pose {
        spin: (running / 150 % 12) as usize,
        frame: (running / 300 % 4) as usize,
        ..Pose::default()
    };
    let resting = mood == Mood::Awake && !open && since_done.is_none_or(|at| at >= PARTY);
    let into_break = (running % BREAK_EVERY)
        .checked_sub(BREAK_AT)
        .filter(|at| silly && resting && *at < BREAK_LASTS);

    if let Some(at) = into_break {
        match running / BREAK_EVERY % 3 {
            0 => {
                pose.moment = Some(Mood::Coffee);
                pose.eyes_shut = (3000..3600).contains(&at);
            }
            1 => {
                let left = at / 400 % 2 == 0;
                pose.shake = if left { -CELL } else { CELL };
                pose.arms = [left, !left];
                pose.step = Some(usize::from(left));
            }
            _ => {
                return Pose {
                    moment: Some(Mood::Asleep),
                    ..dozing(drift)
                }
            }
        }

        return pose;
    }

    // How far into a shuffle and blink he is, if one is under way.
    let act = since_opened
        .filter(|at| *at < ACT)
        .or(Some(running % 10_000).filter(|at| *at < ACT));
    pose.eyes_shut = act.is_some_and(|at| (500..700).contains(&at));
    pose.step = act.map(|at| (at / 200 % 2) as usize);
    pose.lift = match since_opened {
        Some(0..=99 | 200..=299) => CELL / 2.0,
        Some(100..=199) => CELL,
        _ => 0.0,
    };
    pose.shake = match running % 2000 {
        0..600 if mood == Mood::Worried && (running / 100).is_multiple_of(2) => 1.0,
        0..600 if mood == Mood::Worried => -1.0,
        _ => 0.0,
    };

    if running < WAVE || (mood == Mood::Waiting && running % 3000 < 1200) {
        pose.arms[1] = running / 300 % 2 == 0;
    }

    if let Some(at) = since_done.filter(|at| *at < PARTY) {
        pose.lift = if at / 200 % 2 == 0 { CELL } else { 0.0 };
        pose.arms = [true, true];
    }

    pose
}

struct Content {
    percent: Option<f64>,
    mood: Mood,
    /// The second line is a warning about the pace.
    warning: bool,
    lines: [String; 4],
}

struct Ivars {
    content: RefCell<Content>,
    look: RefCell<Look>,
    pose: Cell<Pose>,
    expanded: Cell<bool>,
    /// The mascot sits at the right end of the card, which opens leftwards.
    leftwards: Cell<bool>,
    press: Cell<Option<Press>>,
    clicked: Cell<bool>,
}

/// The mouse button is down on him.
#[derive(Clone, Copy)]
struct Press {
    mouse: NSPoint,
    window: NSPoint,
    dragging: bool,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct WidgetView;

    impl WidgetView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.draw();
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // Dragging is done here, because a window that AppKit drags by its
        // background never hears of clicks.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // The other way to right click.
            if event.modifierFlags().contains(NSEventModifierFlags::Control) {
                return self.rightMouseDown(event);
            }

            self.ivars().press.set(self.window().map(|window| Press {
                mouse: NSEvent::mouseLocation(),
                window: window.frame().origin,
                dragging: false,
            }));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {
            self.drag();
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            let press = self.ivars().press.take();

            if press.is_some_and(|press| !press.dragging) {
                self.ivars().clicked.set(true);
            }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl WidgetView {
    fn new(mtm: MainThreadMarker, look: Look) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            content: RefCell::new(Content {
                percent: None,
                mood: Mood::Awake,
                warning: false,
                lines: Default::default(),
            }),
            look: RefCell::new(look),
            pose: Cell::default(),
            expanded: Cell::new(false),
            leftwards: Cell::new(false),
            press: Cell::new(None),
            clicked: Cell::new(false),
        });

        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, SIDE, SIDE)] }
    }

    fn drag(&self) {
        let (Some(mut press), Some(window)) = (self.ivars().press.get(), self.window()) else {
            return;
        };
        let mouse = NSEvent::mouseLocation();
        let (x, y) = (mouse.x - press.mouse.x, mouse.y - press.mouse.y);

        if press.dragging || x.hypot(y) > WANDER {
            press.dragging = true;
            self.ivars().press.set(Some(press));
            window.setFrameOrigin(NSPoint::new(press.window.x + x, press.window.y + y));
        }
    }

    fn draw(&self) {
        let ivars = self.ivars();
        let content = ivars.content.borrow();
        let dark = self
            .effectiveAppearance()
            .name()
            .to_string()
            .contains("Dark");
        // The same colours as the panel.
        let pick = |light: u32, night: u32| colour(if dark { night } else { light });
        let mut mascot_x = 0.0;

        if ivars.expanded.get() {
            let width = self.bounds().size.width;
            pick(0xF0EEE6, 0x1C1C1A).setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                rect(0.0, 0.0, width, SIDE),
                10.0,
                10.0,
            )
            .fill();

            let text_x = if ivars.leftwards.get() {
                mascot_x = width - SIDE;
                12.0
            } else {
                SIDE
            };
            let ink = pick(0x1A1A18, 0xF2F0EA);
            let muted = pick(0x6F6B62, 0x918C82);
            let [first, second, third, fourth] = &content.lines;

            // The lines sit in the middle of the card, whether three or four.
            let height = if fourth.is_empty() { 64.0 } else { 78.0 };
            let down = (SIDE - height) / 2.0;

            text(first, text_x, down + 11.0, 12.0, true, &ink);
            let warning = colour(0xC96442);
            let tone = if content.warning { &warning } else { &muted };

            text(second, text_x, down + 27.0, 10.5, content.warning, tone);
            text(third, text_x, down + 41.0, 10.5, false, &muted);
            text(fourth, text_x, down + 55.0, 10.5, false, &muted);
        }

        let pose = ivars.pose.get();
        let look = ivars.look.borrow();
        let square = |x: f64, y: f64| {
            NSBezierPath::fillRect(rect(mascot_x + LEFT + x, TOP + y, CELL, CELL));
        };

        for &cell in look.mascot.cells() {
            // A raised foot: its lowest cell is left out.
            if pose.step.is_some() && look.mascot.foot(cell) == pose.step {
                continue;
            }

            let raised = match look.mascot.arm(cell) {
                Some(side) if pose.arms[side] => 3.0 * CELL,
                _ => 0.0,
            };

            colour(look.palette.body).setFill();
            square(
                cell.x as f64 * CELL + pose.shake,
                cell.y as f64 * CELL - raised - pose.lift,
            );
        }

        let prop = pose.moment.unwrap_or(content.mood);
        let eyes = if pose.eyes_shut {
            Eyes::Shut
        } else {
            prop.eyes()
        };

        colour(mascot::EYE_INK).setFill();
        for (x, y) in look.eyes(eyes) {
            square(
                f64::from(x) * CELL + pose.shake,
                f64::from(y) * CELL - pose.lift,
            );
        }

        // The session, as a bar under his feet.
        let width = 10.0 * CELL;
        let left = mascot_x + (SIDE - width) / 2.0;
        pick(0xCFCBC0, 0x4A4A46).setFill();
        NSBezierPath::fillRect(rect(left, SIDE - BAR, width, CELL));

        if let Some(percent) = content.percent {
            colour(mascot::bar_colour(percent, look.palette)).setFill();
            NSBezierPath::fillRect(rect(
                left,
                SIDE - BAR,
                width * percent.clamp(0.0, 100.0) / 100.0,
                CELL,
            ));
        }

        // Some props float beside him; the rest, and the outfit, move with him.
        let worn = look
            .outfit
            .cells(pose.spin)
            .iter()
            .map(|&cell| (cell, false));
        let held = prop
            .cells(pose.frame)
            .into_iter()
            .map(|cell| (cell, prop.floats()));

        for ((x, y, rgb), floating) in worn.chain(held) {
            let (shake, lift) = if floating {
                (0.0, pose.drift)
            } else {
                (pose.shake, pose.lift)
            };
            colour(rgb).setFill();
            square(f64::from(x) * CELL + shake, f64::from(y) * CELL - lift);
        }
    }
}

pub struct Widget {
    panel: Retained<NSPanel>,
    view: Retained<WidgetView>,
    bubble: Bubble,
    crew: Crew,
    slip: Slip,
    dir: PathBuf,
    visible: bool,
    /// Bottom left corner of the widget at rest.
    origin: NSPoint,
    snapshot: Snapshot,
    /// How many more tasks fit in the session, in words.
    room: Option<String>,
    activity: Option<Activity>,
    started: Instant,
    opened: Option<Instant>,
    finished: Option<Instant>,
}

impl Widget {
    pub fn new(mtm: MainThreadMarker, dir: PathBuf, snapshot: Snapshot, look: Look) -> Self {
        let saved = prefs::load(&dir);

        let panel = floating_panel(mtm, rect(0.0, 0.0, SIDE, SIDE));

        let view = WidgetView::new(mtm, look);
        panel.setContentView(Some(&view));

        // A position on a screen that has since been unplugged is forgotten.
        let origin = saved["x"]
            .as_f64()
            .zip(saved["y"].as_f64())
            .map(|(x, y)| NSPoint::new(x, y))
            .and_then(|origin| {
                // Wholly back on its screen, in case the widget has grown.
                screen_frames(mtm)
                    .iter()
                    .find(|screen| holds(screen, centre(origin)))
                    .map(|screen| clamp(origin, *screen))
            })
            .unwrap_or_else(|| default_origin(mtm));

        let mut widget = Self {
            panel,
            view,
            bubble: Bubble::new(mtm),
            crew: Crew::new(mtm),
            slip: Slip::new(mtm),
            dir,
            visible: saved["mode"] == "widget",
            origin,
            snapshot,
            room: None,
            activity: None,
            started: Instant::now(),
            opened: None,
            finished: None,
        };
        widget.collapse();
        widget.update(widget.snapshot.clone());

        if widget.visible {
            widget.panel.orderFrontRegardless();
        }

        widget
    }

    pub fn set_look(&mut self, look: Look) {
        *self.view.ivars().look.borrow_mut() = look;
        self.view.setNeedsDisplay(true);
        self.gather();
    }

    /// The menu a right click opens.
    pub fn set_menu(&self, menu: &NSMenu) {
        // SAFETY: called on the main thread with a live menu.
        unsafe { self.view.setMenu(Some(menu)) };
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.slip.hide();

        if visible {
            // He waves again.
            self.started = Instant::now();
            self.panel.orderFrontRegardless();
            self.speak();
            self.gather();
        } else {
            self.collapse();
            self.panel.orderOut(None);
            self.bubble.hide();
            self.crew.hide();
        }

        prefs::set(
            &self.dir,
            "mode",
            if visible { "widget" } else { "menu_bar" },
        );
    }

    /// A new reading, and how many more tasks fit in the session, in words.
    pub fn receive(&mut self, snapshot: Snapshot, room: Option<String>) {
        self.room = room;
        self.update(snapshot);
    }

    fn update(&mut self, snapshot: Snapshot) {
        let content = Content {
            percent: snapshot.five_hour_percent,
            mood: self
                .activity
                .as_ref()
                .map_or_else(|| snapshot.mood(), |activity| activity.state.mood()),
            warning: snapshot.limit_at.is_some(),
            lines: lines(&snapshot, self.room.as_deref(), Utc::now()),
        };
        self.snapshot = snapshot;
        *self.view.ivars().content.borrow_mut() = content;
        self.view.setNeedsDisplay(true);
    }

    /// What Claude Code is doing, and whether it has just finished something.
    pub fn set_activity(&mut self, activity: Option<Activity>, finished: bool) {
        if finished {
            self.finished = Some(Instant::now());
        }

        self.activity = activity;
        self.update(self.snapshot.clone());

        if self.visible {
            self.speak();
            self.gather();
        }
    }

    /// Hand over the receipt for a finished task: from the mascot, or while he
    /// is away from the menu bar item, given as its frame and its screen's.
    /// `prize` is the outfit it won, if any.
    pub fn hand_over(
        &mut self,
        receipt: &Receipt,
        prize: Option<&'static str>,
        item: Option<(NSRect, NSRect)>,
    ) {
        if self.visible {
            self.slip.print(receipt, prize);
            self.follow();
        } else if let Some((item, screen)) = item {
            self.slip.print(receipt, prize);
            self.slip.place(item, Some(screen), slip::UNDER_ITEM);
        } else {
            return;
        }

        self.slip.show();
    }

    /// Whether he has been clicked since the last time this was asked.
    pub fn take_click(&self) -> bool {
        self.view.ivars().clicked.take()
    }

    /// Where he is, and the usable part of his screen.
    pub fn place(&self) -> Option<(NSRect, NSRect)> {
        Some((self.panel.frame(), self.panel.screen()?.visibleFrame()))
    }

    pub fn put_receipt_away(&mut self) {
        self.slip.hide();
    }

    /// Whether anything of his is on the screen and needs its ticks.
    pub fn is_active(&self) -> bool {
        self.visible || self.slip.is_out()
    }

    /// The receipt's share is known now.
    pub fn amend(&mut self, receipt: &Receipt) {
        self.slip.amend(receipt);
    }

    /// Line up a small copy of him for each sub-agent, out of the card's way.
    fn gather(&self) {
        let count = self.activity.as_ref().map_or(0, |a| a.helpers.len());

        if count == 0 || !self.visible || self.view.ivars().expanded.get() {
            self.crew.hide();
            return;
        }

        self.crew.gather(&self.view.ivars().look.borrow(), count);
        self.follow();
        self.crew.show();
    }

    /// Show the bubble if there is something to say.
    fn speak(&mut self) {
        match &self.activity {
            Some(activity) => {
                self.bubble.say(&activity.text);
                self.follow();
                self.bubble.show();
            }
            None => self.bubble.hide(),
        }
    }

    /// Keep the bubble, helpers and receipt by the mascot, wherever he is.
    fn follow(&self) {
        let mut mascot = self.panel.frame();

        if self.view.ivars().expanded.get() {
            mascot.origin = rest_origin(mascot, self.view.ivars().leftwards.get());
            mascot.size.width = SIDE;
        }

        let screen = self.panel.screen().map(|screen| screen.visibleFrame());
        self.bubble.place(mascot, screen);
        self.crew.place(mascot, screen);

        if self.slip.is_out() {
            self.slip.place(mascot, screen, slip::OVER_BUBBLE);
        }
    }

    fn animate(&self) {
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let open = self.view.ivars().expanded.get();
        let mood = self.view.ivars().content.borrow().mood;
        let look = self.view.ivars().look.borrow();
        let mut next = if still {
            Pose {
                eyes_shut: mood == Mood::Asleep && !open,
                frame: mascot::STILL,
                ..Pose::default()
            }
        } else {
            pose(Scene {
                running: self.started.elapsed().as_millis(),
                since_opened: self.opened.map(|at| at.elapsed().as_millis()),
                since_done: self.finished.map(|at| at.elapsed().as_millis()),
                mood,
                open,
                silly: look.silly,
            })
        };

        // Nothing to redraw for what would not show.
        if !next.moment.unwrap_or(mood).moves() {
            next.frame = 0;
        }
        if !look.outfit.is_animated() {
            next.spin = 0;
        }

        if self.view.ivars().pose.replace(next) != next {
            self.view.setNeedsDisplay(true);
        }
    }

    /// Called ten times a second while active. The mouse is read directly
    /// because a window that never takes focus gets no hover events.
    pub fn tick(&mut self) {
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        self.slip.tick(still);

        if !self.visible {
            return;
        }

        self.animate();

        if self.activity.is_some() || self.slip.is_out() {
            self.follow();

            if !still {
                self.crew
                    .march((self.started.elapsed().as_millis() / 300) as usize);
            }
        }

        // Never reshape the window in the middle of a drag.
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }

        let inside = holds(&self.panel.frame(), NSEvent::mouseLocation());

        match (self.view.ivars().expanded.get(), inside) {
            (false, true) => self.expand(),
            (true, false) => {
                let frame = self.panel.frame();
                let origin = self.on_screen(rest_origin(frame, self.view.ivars().leftwards.get()));
                let moved = origin != self.origin;
                self.origin = origin;
                self.collapse();
                self.gather();

                if moved {
                    self.save();
                }
            }
            // Keep the countdowns current while the card is open.
            (true, true) => self.update(self.snapshot.clone()),
            (false, false) => {
                // Dragged without ever opening: remember where it was left.
                let origin = self.panel.frame().origin;

                if origin != self.origin {
                    self.origin = self.on_screen(origin);
                    self.collapse();
                    self.save();
                }
            }
        }
    }

    /// Never leave him hanging off an edge: in this mode he is the only way
    /// back to the menu.
    fn on_screen(&self, origin: NSPoint) -> NSPoint {
        self.panel
            .screen()
            .map_or(origin, |screen| clamp(origin, screen.visibleFrame()))
    }

    fn expand(&mut self) {
        self.opened = Some(Instant::now());
        let rest = self.panel.frame();
        let leftwards = self
            .panel
            .screen()
            .is_some_and(|screen| opens_leftwards(rest.origin, screen.visibleFrame()));

        self.view.ivars().expanded.set(true);
        self.view.ivars().leftwards.set(leftwards);
        self.panel
            .setFrame_display(card_frame(rest.origin, leftwards), true);
        self.panel.setAlphaValue(1.0);
        self.panel.setHasShadow(true);
        self.panel.invalidateShadow();
        self.crew.hide();
        self.update(self.snapshot.clone());
    }

    fn collapse(&mut self) {
        self.view.ivars().expanded.set(false);
        self.panel.setHasShadow(false);
        self.panel.setAlphaValue(FADED);
        self.panel
            .setFrame_display(rect(self.origin.x, self.origin.y, SIDE, SIDE), true);
        self.view.setNeedsDisplay(true);
    }

    fn save(&self) {
        prefs::set(&self.dir, "x", self.origin.x);
        prefs::set(&self.dir, "y", self.origin.y);
    }
}

/// A clear window above the others that never takes focus.
pub fn floating_panel(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // SAFETY: the Retained handle owns the panel; AppKit must not release it.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(false);
    panel.setLevel(NSFloatingWindowLevel);
    panel.setHidesOnDeactivate(false);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );

    panel
}

/// The card's lines of text. The last is empty if there is nothing to say.
fn lines(snapshot: &Snapshot, room: Option<&str>, now: DateTime<Utc>) -> [String; 4] {
    let percent = |value: Option<f64>| match value {
        Some(value) => format!("{}%", value.round()),
        None => "—".to_string(),
    };
    let stale = if snapshot.is_stale { " · stale" } else { "" };
    let pace = snapshot
        .limit_at
        .and_then(|at| countdown(at, now))
        .map(|left| format!("limit in ~{left}"));
    let resets = pace.unwrap_or_else(|| match snapshot.five_hour_resets_at {
        Some(at) => match countdown(at, now) {
            Some(left) => format!("resets in {left}"),
            None => "resetting".to_string(),
        },
        None if snapshot.five_hour_percent.is_none() => "no reading yet".to_string(),
        None => String::new(),
    });
    let mut week = format!("Week {}", percent(snapshot.seven_day_percent));

    if let Some(left) = snapshot
        .seven_day_resets_at
        .and_then(|at| countdown(at, now))
    {
        week = format!("{week} · {left}");
    }

    [
        format!("Session {}{stale}", percent(snapshot.five_hour_percent)),
        resets,
        week,
        room.unwrap_or_default().to_string(),
    ]
}

/// The time left, or nothing once it has passed.
fn countdown(at: DateTime<Utc>, now: DateTime<Utc>) -> Option<String> {
    let seconds = (at - now).num_seconds();

    (seconds > 0).then(|| duration(seconds))
}

fn opens_leftwards(origin: NSPoint, screen: NSRect) -> bool {
    centre(origin).x > screen.origin.x + screen.size.width / 2.0
}

/// The card grows away from the mascot, which stays where it is.
fn card_frame(origin: NSPoint, leftwards: bool) -> NSRect {
    let x = if leftwards {
        origin.x + SIDE - CARD_WIDTH
    } else {
        origin.x
    };

    rect(x, origin.y, CARD_WIDTH, SIDE)
}

fn rest_origin(card: NSRect, leftwards: bool) -> NSPoint {
    let x = if leftwards {
        card.origin.x + CARD_WIDTH - SIDE
    } else {
        card.origin.x
    };

    NSPoint::new(x, card.origin.y)
}

fn clamp(origin: NSPoint, screen: NSRect) -> NSPoint {
    NSPoint::new(
        origin
            .x
            .min(screen.origin.x + screen.size.width - SIDE)
            .max(screen.origin.x),
        origin
            .y
            .min(screen.origin.y + screen.size.height - SIDE)
            .max(screen.origin.y),
    )
}

fn centre(origin: NSPoint) -> NSPoint {
    NSPoint::new(origin.x + SIDE / 2.0, origin.y + SIDE / 2.0)
}

pub fn holds(frame: &NSRect, point: NSPoint) -> bool {
    point.x >= frame.origin.x
        && point.x <= frame.origin.x + frame.size.width
        && point.y >= frame.origin.y
        && point.y <= frame.origin.y + frame.size.height
}

fn screen_frames(mtm: MainThreadMarker) -> Vec<NSRect> {
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| screen.visibleFrame())
        .collect()
}

/// The bottom right corner of the main screen.
fn default_origin(mtm: MainThreadMarker) -> NSPoint {
    NSScreen::mainScreen(mtm).map_or(NSPoint::new(MARGIN, MARGIN), |screen| {
        let visible = screen.visibleFrame();

        NSPoint::new(
            visible.origin.x + visible.size.width - SIDE - MARGIN,
            visible.origin.y + MARGIN,
        )
    })
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

pub fn colour(rgb: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;

    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.0)
}

fn text(value: &str, x: f64, y: f64, size: f64, bold: bool, colour: &NSColor) {
    // SAFETY: constants exported by AppKit, each paired with the type it expects.
    unsafe {
        let weight = if bold {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        };
        let font = NSFont::monospacedDigitSystemFontOfSize_weight(size, weight);
        let attributes = NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[font.as_ref() as &AnyObject, colour.as_ref()],
        );

        NSString::from_str(value).drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&attributes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::usage_payload;

    #[test]
    fn keeps_the_mascot_still_while_the_card_opens_either_way() {
        let origin = NSPoint::new(900.0, 40.0);

        for leftwards in [true, false] {
            assert_eq!(
                rest_origin(card_frame(origin, leftwards), leftwards),
                origin
            );
        }

        assert_eq!(
            card_frame(origin, true).origin.x + CARD_WIDTH,
            origin.x + SIDE
        );
    }

    #[test]
    fn opens_towards_the_middle_of_the_screen() {
        let screen = rect(0.0, 0.0, 1000.0, 800.0);

        assert!(opens_leftwards(NSPoint::new(900.0, 0.0), screen));
        assert!(!opens_leftwards(NSPoint::new(20.0, 0.0), screen));
    }

    #[test]
    fn stays_wholly_on_the_screen() {
        let screen = rect(0.0, 50.0, 1000.0, 800.0);

        assert_eq!(
            clamp(NSPoint::new(980.0, 10.0), screen),
            NSPoint::new(1000.0 - SIDE, 50.0)
        );
        assert_eq!(
            clamp(NSPoint::new(20.0, 90.0), screen),
            NSPoint::new(20.0, 90.0)
        );
    }

    fn scene(running: u128) -> Scene {
        Scene {
            running,
            since_opened: None,
            since_done: None,
            mood: Mood::Awake,
            open: false,
            silly: true,
        }
    }

    fn hovered(running: u128, since_opened: u128) -> Pose {
        pose(Scene {
            since_opened: Some(since_opened),
            open: true,
            ..scene(running)
        })
    }

    #[test]
    fn shuffles_and_blinks_every_ten_seconds() {
        assert_eq!(pose(scene(5000)).step, None);
        assert_eq!(pose(scene(10_100)).step, Some(0));
        assert_eq!(pose(scene(10_300)).step, Some(1));
        assert!(pose(scene(10_600)).eyes_shut);
        assert_eq!(pose(scene(11_300)).step, None);
    }

    #[test]
    fn does_it_at_once_on_hover_with_a_hop() {
        assert_eq!(hovered(5000, 150).lift, CELL);
        assert_eq!(hovered(5000, 300).step, Some(1));
        assert!(hovered(5000, 600).eyes_shut);
        assert_eq!(hovered(5000, 1500).lift, 0.0);
    }

    #[test]
    fn dozes_until_opened_and_trembles_when_worried() {
        let asleep = Scene {
            mood: Mood::Asleep,
            ..scene(10_100)
        };
        let dozing = pose(asleep);
        assert!(dozing.eyes_shut && dozing.step.is_none());

        let opened = |since| {
            pose(Scene {
                since_opened: Some(since),
                open: true,
                ..asleep
            })
        };
        assert_eq!(opened(150).lift, CELL);
        assert!(!pose(Scene {
            running: 5000,
            ..asleep
        })
        .step
        .is_some());

        let worried = |running| {
            pose(Scene {
                mood: Mood::Worried,
                ..scene(running)
            })
            .shake
        };
        assert_eq!(
            [worried(4000), worried(4100), worried(5000)],
            [1.0, -1.0, 0.0]
        );
    }

    #[test]
    fn waves_hello_and_when_waiting_and_cheers_when_done() {
        assert_eq!(pose(scene(0)).arms, [false, true]);
        assert_eq!(pose(scene(300)).arms, [false, false]);
        assert_eq!(pose(scene(5000)).arms, [false, false]);

        let waiting = Scene {
            mood: Mood::Waiting,
            ..scene(6000)
        };
        assert_eq!(pose(waiting).arms, [false, true]);

        let done = pose(Scene {
            since_done: Some(10),
            ..scene(5000)
        });
        assert_eq!((done.arms, done.lift), ([true, true], CELL));
    }

    #[test]
    fn takes_breaks_only_when_idle_and_allowed() {
        let at = |turn: u128| scene(turn * BREAK_EVERY + BREAK_AT + 100);

        assert_eq!(pose(at(0)).moment, Some(Mood::Coffee));
        assert_ne!(pose(at(1)).shake, 0.0);
        assert_eq!(pose(at(2)).moment, Some(Mood::Asleep));

        for busy in [
            Scene {
                silly: false,
                ..at(0)
            },
            Scene {
                mood: Mood::Writing,
                ..at(0)
            },
            Scene {
                open: true,
                ..at(0)
            },
        ] {
            assert_eq!(pose(busy).moment, None);
        }
    }

    #[test]
    fn counts_down_in_the_two_largest_units() {
        let now = Utc::now();
        let after = |seconds| countdown(now + chrono::Duration::seconds(seconds), now);

        assert_eq!(after(45).as_deref(), Some("45s"));
        assert_eq!(after(600).as_deref(), Some("10m"));
        assert_eq!(after(8100).as_deref(), Some("2h 15m"));
        assert_eq!(after(500_000).as_deref(), Some("5d 18h"));
        assert_eq!(after(-1), None);
    }

    #[test]
    fn says_when_there_is_no_reading_or_it_is_old() {
        let empty = lines(&Snapshot::unavailable("x"), None, Utc::now());
        assert_eq!(empty, ["Session — · stale", "no reading yet", "Week —", ""]);

        let stale = Snapshot::from_api_response(&usage_payload(42.0, 13.0)).mark_stale("x");
        assert_eq!(lines(&stale, None, Utc::now())[0], "Session 42% · stale");
    }
}
