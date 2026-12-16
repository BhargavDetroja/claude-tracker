//! The floating widget, shown instead of the menu bar item if chosen: a faded
//! mascot above other windows that opens into a small usage card under the
//! mouse. Drag it anywhere; right click it for the menu.
//!
//! It is drawn with AppKit rather than a web view, in a non-activating panel so
//! that touching it never takes focus from the app you are working in.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use chrono::{DateTime, Utc};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSBackingStoreType, NSBezierPath, NSColor, NSEvent,
    NSFloatingWindowLevel, NSFont, NSFontAttributeName, NSFontWeightRegular, NSFontWeightSemibold,
    NSForegroundColorAttributeName, NSMenu, NSPanel, NSScreen, NSStringDrawing, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use serde_json::{json, Value};

use crate::mascot;
use crate::snapshot::Snapshot;

/// The widget at rest, in points: a square holding the mascot.
const SIDE: f64 = 56.0;
/// The width of the card shown under the mouse.
const CARD_WIDTH: f64 = 208.0;
/// Points per mascot cell.
const CELL: f64 = 2.5;
const FADED: f64 = 0.45;
const MARGIN: f64 = 20.0;
/// How long a shuffle and blink takes, in milliseconds.
const ACT: u128 = 1200;
/// The row his feet stand on.
const FEET: usize = 13;

/// One moment of his animation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    /// Points off the ground.
    lift: f64,
    eyes_shut: bool,
    /// Which pair of feet is raised.
    step: Option<usize>,
}

/// Every ten seconds, and each time the card opens, he shuffles his feet and
/// blinks. Opening it also makes him hop. Times are in milliseconds.
fn pose(running: u128, since_opened: Option<u128>) -> Pose {
    // How far into a shuffle and blink he is, if one is under way.
    let act = since_opened
        .filter(|at| *at < ACT)
        .or(Some(running % 10_000).filter(|at| *at < ACT));
    let lift = match since_opened {
        Some(0..=99 | 200..=299) => CELL,
        Some(100..=199) => 2.0 * CELL,
        _ => 0.0,
    };

    Pose {
        lift,
        eyes_shut: act.is_some_and(|at| (500..700).contains(&at)),
        step: act.map(|at| (at / 200 % 2) as usize),
    }
}

#[derive(Default)]
struct Content {
    percent: Option<f64>,
    lines: [String; 3],
}

#[derive(Default)]
struct Ivars {
    content: RefCell<Content>,
    pose: Cell<Pose>,
    expanded: Cell<bool>,
    /// The mascot sits at the right end of the card, which opens leftwards.
    leftwards: Cell<bool>,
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

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl WidgetView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());

        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, SIDE, SIDE)] }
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
            let [first, second, third] = &content.lines;

            text(first, text_x, 7.0, 12.0, true, &ink);
            text(second, text_x, 23.0, 10.5, false, &muted);
            text(third, text_x, 37.0, 10.5, false, &muted);
        }

        let inset = (SIDE - mascot::GRID as f64 * CELL) / 2.0;

        let pose = ivars.pose.get();

        for (x, y, eye) in mascot::cells() {
            // A raised foot: its lowest cell is left out.
            if y == FEET && pose.step == Some((x - 3) / 3 % 2) {
                continue;
            }

            // Shut eyes keep only their lower row.
            let eye = eye && !(pose.eyes_shut && y == 4);

            match (eye, mascot::row_is_lit(content.percent, y)) {
                (true, _) => pick(0x17170F, 0x0F0F0D),
                (false, true) => colour(0xC96442),
                (false, false) if ivars.expanded.get() => pick(0xD8D4C8, 0x3A3A36),
                // At rest the desktop is behind him, light or dark.
                (false, false) => colour(0xA8A498),
            }
            .setFill();

            NSBezierPath::fillRect(rect(
                mascot_x + inset + x as f64 * CELL,
                inset + y as f64 * CELL - pose.lift,
                CELL,
                CELL,
            ));
        }
    }
}

pub struct Widget {
    panel: Retained<NSPanel>,
    view: Retained<WidgetView>,
    settings: PathBuf,
    visible: bool,
    /// Bottom left corner of the widget at rest.
    origin: NSPoint,
    snapshot: Snapshot,
    started: Instant,
    opened: Option<Instant>,
}

impl Widget {
    pub fn new(mtm: MainThreadMarker, dir: PathBuf, snapshot: Snapshot) -> Self {
        let settings = dir.join("widget.json");
        let saved: Value = fs::read_to_string(&settings)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();

        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, SIDE, SIDE),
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
        panel.setMovableByWindowBackground(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        let view = WidgetView::new(mtm);
        panel.setContentView(Some(&view));

        // A position on a screen that has since been unplugged is forgotten.
        let origin = saved["x"]
            .as_f64()
            .zip(saved["y"].as_f64())
            .map(|(x, y)| NSPoint::new(x, y))
            .filter(|origin| {
                screen_frames(mtm)
                    .iter()
                    .any(|screen| holds(screen, centre(*origin)))
            })
            .unwrap_or_else(|| default_origin(mtm));

        let mut widget = Self {
            panel,
            view,
            settings,
            visible: saved["mode"] == "widget",
            origin,
            snapshot,
            started: Instant::now(),
            opened: None,
        };
        widget.collapse();
        widget.update(widget.snapshot.clone());

        if widget.visible {
            widget.panel.orderFrontRegardless();
        }

        widget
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

        if visible {
            self.panel.orderFrontRegardless();
        } else {
            self.collapse();
            self.panel.orderOut(None);
        }

        self.save();
    }

    pub fn update(&mut self, snapshot: Snapshot) {
        let content = Content {
            percent: snapshot.five_hour_percent,
            lines: lines(&snapshot, Utc::now()),
        };
        self.snapshot = snapshot;
        *self.view.ivars().content.borrow_mut() = content;
        self.view.setNeedsDisplay(true);
    }

    fn animate(&self) {
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let next = if still {
            Pose::default()
        } else {
            pose(
                self.started.elapsed().as_millis(),
                self.opened.map(|at| at.elapsed().as_millis()),
            )
        };

        if self.view.ivars().pose.replace(next) != next {
            self.view.setNeedsDisplay(true);
        }
    }

    /// Called ten times a second while visible. The mouse is read directly
    /// because a window that never takes focus gets no hover events.
    pub fn tick(&mut self) {
        self.animate();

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
        let mode = if self.visible { "widget" } else { "menu_bar" };
        let settings = json!({"mode": mode, "x": self.origin.x, "y": self.origin.y});

        if let Some(dir) = self.settings.parent() {
            let _ = fs::create_dir_all(dir);
        }

        let _ = fs::write(&self.settings, settings.to_string());
    }
}

/// The card's three lines of text.
fn lines(snapshot: &Snapshot, now: DateTime<Utc>) -> [String; 3] {
    let percent = |value: Option<f64>| match value {
        Some(value) => format!("{}%", value.round()),
        None => "—".to_string(),
    };
    let stale = if snapshot.is_stale { " · stale" } else { "" };
    let resets = match snapshot.five_hour_resets_at {
        Some(at) => match countdown(at, now) {
            Some(left) => format!("resets in {left}"),
            None => "resetting".to_string(),
        },
        None if snapshot.five_hour_percent.is_none() => "no reading yet".to_string(),
        None => String::new(),
    };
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
    ]
}

/// "2h 14m", "6d 22h", "45s"; nothing once the time has passed.
fn countdown(at: DateTime<Utc>, now: DateTime<Utc>) -> Option<String> {
    let seconds = (at - now).num_seconds();
    let (days, hours, minutes) = (seconds / 86400, seconds % 86400 / 3600, seconds % 3600 / 60);

    (seconds > 0).then(|| match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds}s"),
        (0, 0, _) => format!("{minutes}m"),
        (0, _, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    })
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

fn holds(frame: &NSRect, point: NSPoint) -> bool {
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

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn colour(rgb: u32) -> Retained<NSColor> {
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

    #[test]
    fn shuffles_and_blinks_every_ten_seconds() {
        assert_eq!(pose(5000, None), Pose::default());
        assert_eq!(pose(10_100, None).step, Some(0));
        assert_eq!(pose(10_300, None).step, Some(1));
        assert!(pose(10_600, None).eyes_shut);
        assert_eq!(pose(11_300, None), Pose::default());
    }

    #[test]
    fn does_it_at_once_on_hover_with_a_hop() {
        assert_eq!(pose(5000, Some(150)).lift, 2.0 * CELL);
        assert_eq!(pose(5000, Some(300)).step, Some(1));
        assert!(pose(5000, Some(600)).eyes_shut);
        assert_eq!(pose(5000, Some(1500)), Pose::default());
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
        let empty = lines(&Snapshot::unavailable("x"), Utc::now());
        assert_eq!(empty, ["Session — · stale", "no reading yet", "Week —"]);

        let stale = Snapshot::from_api_response(&usage_payload(42.0, 13.0)).mark_stale("x");
        assert_eq!(lines(&stale, Utc::now())[0], "Session 42% · stale");
    }
}
