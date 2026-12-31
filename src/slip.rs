//! The paper slip a receipt is printed on. It rises from the mascot, or drops
//! from the menu bar item, stays a while, and waits for as long as the mouse is on it. A click puts it away.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSEvent, NSFont, NSFontAttributeName, NSFontWeightRegular, NSFontWeightSemibold,
    NSForegroundColorAttributeName, NSPanel, NSStringDrawing, NSView,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

use crate::receipt::{Bill, Receipt};
use crate::widget::{colour, floating_panel, holds, rect};

/// Letters across. The font is monospaced, so columns line up by counting.
const COLUMNS: usize = 21;
const FONT: f64 = 10.5;
const LINE: f64 = 15.0;
const PADDING: f64 = 11.0;
/// The size of the teeth along the torn edge.
const TOOTH: f64 = 5.0;
/// Room left between the mascot and the slip for the speech bubble, and between
/// the menu bar item and the slip.
pub const OVER_BUBBLE: f64 = 28.0;
pub const UNDER_ITEM: f64 = 4.0;
/// Printed in this many steps, one each tick.
const STEPS: usize = 8;
const LASTS: Duration = Duration::from_secs(30);
/// The same for the one line a small task gets.
const SMALL_LASTS: Duration = Duration::from_secs(4);

const PAPER: u32 = 0xFBF9F3;
const EDGE: u32 = 0xCFCBC0;
const INK: u32 = 0x1A1A18;
const MUTED: u32 = 0x6F6B62;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tone {
    Bold,
    Plain,
    Muted,
}

#[derive(Default)]
struct Ivars {
    lines: RefCell<Vec<(String, Tone)>>,
    /// How many steps of the printing are done.
    printed: Cell<usize>,
    /// Below the mascot, it comes down instead of up.
    below: Cell<bool>,
    clicked: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct SlipView;

    impl SlipView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.draw();
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.ivars().clicked.set(true);
        }
    }
);

impl SlipView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());

        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, 1.0, 1.0)] }
    }

    fn draw(&self) {
        let ivars = self.ivars();
        let NSSize { width, height } = self.bounds().size;
        let left = 1.0 - ivars.printed.get().min(STEPS) as f64 / STEPS as f64;
        // The part not printed yet is past the edge nearest the mascot.
        let shift = height * if ivars.below.get() { -left } else { left };
        let at = |x: f64, y: f64| NSPoint::new(x, y + shift);

        let paper = NSBezierPath::bezierPath();
        let bottom = height - 0.5;
        let teeth = ((width - 1.0) / (2.0 * TOOTH)).round();
        let half = (width - 1.0) / teeth / 2.0;
        paper.moveToPoint(at(0.5, 0.5));
        paper.lineToPoint(at(width - 0.5, 0.5));
        paper.lineToPoint(at(width - 0.5, bottom));
        for tooth in 0..teeth as usize {
            let right = width - 0.5 - 2.0 * half * tooth as f64;
            paper.lineToPoint(at(right - half, bottom - TOOTH));
            paper.lineToPoint(at(right - 2.0 * half, bottom));
        }
        paper.closePath();
        colour(PAPER).setFill();
        paper.fill();
        colour(EDGE).setStroke();
        paper.stroke();

        for (row, (words, tone)) in ivars.lines.borrow().iter().enumerate() {
            let point = at(PADDING, PADDING - 2.0 + row as f64 * LINE);
            // SAFETY: the attributes pair AppKit's keys with their types.
            unsafe {
                NSString::from_str(words)
                    .drawAtPoint_withAttributes(point, Some(&attributes(*tone)));
            }
        }
    }
}

fn attributes(tone: Tone) -> Retained<NSDictionary<NSString, AnyObject>> {
    let ink = colour(if tone == Tone::Muted { MUTED } else { INK });

    // SAFETY: constants exported by AppKit, each paired with its type.
    unsafe {
        let weight = if tone == Tone::Bold {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        };
        let font = NSFont::monospacedSystemFontOfSize_weight(FONT, weight);

        NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[font.as_ref() as &AnyObject, ink.as_ref()],
        )
    }
}

pub struct Slip {
    panel: Retained<NSPanel>,
    view: Retained<SlipView>,
    size: NSSize,
    until: Option<Instant>,
    /// Only one line is out, for a small task.
    small: bool,
    /// The task it is for.
    bill: Option<Bill>,
    prize: Option<&'static str>,
}

impl Slip {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let panel = floating_panel(mtm, rect(0.0, 0.0, 1.0, 1.0));
        let view = SlipView::new(mtm);
        panel.setContentView(Some(&view));

        Self {
            panel,
            view,
            size: NSSize::new(1.0, 1.0),
            until: None,
            small: false,
            bill: None,
            prize: None,
        }
    }

    pub fn is_out(&self) -> bool {
        self.until.is_some()
    }

    /// Print a new receipt, with the name of an outfit if it won one. A small
    /// task does not take the place of a full one, unless it did.
    pub fn print(&mut self, receipt: &Receipt, prize: Option<&'static str>) {
        if receipt.is_small() && prize.is_none() && self.is_out() && !self.small {
            return;
        }

        self.prize = prize;
        self.view.ivars().printed.set(0);
        self.view.ivars().clicked.set(false);
        self.write(receipt);
    }

    /// Change what a receipt says, if it is the one that is out.
    pub fn amend(&mut self, receipt: &Receipt) {
        if self.is_out() && self.bill.as_ref() == Some(&receipt.bill) {
            self.write(receipt);
        }
    }

    fn write(&mut self, receipt: &Receipt) {
        let lines = layout(receipt, self.prize);
        // SAFETY: the attributes pair AppKit's keys with their types.
        let across = unsafe {
            NSString::from_str(&"0".repeat(COLUMNS))
                .sizeWithAttributes(Some(&attributes(Tone::Bold)))
        };

        self.size = NSSize::new(
            (across.width + 2.0 * PADDING).ceil(),
            lines.len() as f64 * LINE + 2.0 * PADDING + TOOTH - 4.0,
        );
        *self.view.ivars().lines.borrow_mut() = lines;
        self.view.setNeedsDisplay(true);
        self.small = receipt.is_small() && self.prize.is_none();
        self.bill = Some(receipt.bill.clone());
        self.until = Some(Instant::now() + if self.small { SMALL_LASTS } else { LASTS });
    }

    pub fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    pub fn hide(&mut self) {
        self.until = None;
        self.panel.orderOut(None);
    }

    pub fn place(&self, mascot: NSRect, screen: Option<NSRect>, gap: f64) {
        let (frame, below) = beside(mascot, self.size, screen, gap);

        if self.view.ivars().below.replace(below) != below {
            self.view.setNeedsDisplay(true);
        }
        if self.panel.frame() != frame {
            self.panel.setFrame_display(frame, true);
        }
    }

    /// Called ten times a second while it is out.
    pub fn tick(&mut self, still: bool) {
        let Some(until) = self.until else {
            return;
        };
        let ivars = self.view.ivars();

        if ivars.clicked.get() {
            return self.hide();
        }

        if ivars.printed.get() < STEPS {
            ivars.printed.set(if still {
                STEPS
            } else {
                ivars.printed.get() + 1
            });
            self.view.setNeedsDisplay(true);
        }

        if Instant::now() >= until && !holds(&self.panel.frame(), NSEvent::mouseLocation()) {
            self.hide();
        }
    }
}

fn layout(receipt: &Receipt, prize: Option<&str>) -> Vec<(String, Tone)> {
    let centred = |words: &str, tone| (format!("{words:^COLUMNS$}"), tone);
    let won = prize.into_iter().flat_map(|prize| {
        [
            ("-".repeat(COLUMNS), Tone::Muted),
            centred("You won an outfit!", Tone::Plain),
            centred(prize, Tone::Bold),
            centred("Wear it in Settings", Tone::Muted),
        ]
    });

    if receipt.is_small() {
        let words = format!("Done, {}", receipt.time());

        return std::iter::once(centred(&words, Tone::Bold))
            .chain(won)
            .collect();
    }

    let row = |name: &str, value: &str| {
        let space = COLUMNS.saturating_sub(name.chars().count());

        format!("{name}{value:>space$}")
    };
    let rule = || ("-".repeat(COLUMNS), Tone::Muted);
    let mut title: String = receipt.title().chars().take(COLUMNS).collect();

    if title != receipt.title() {
        title.pop();
        title.push('…');
    }

    let (name, value) = receipt.total();
    let mut lines = vec![(format!("{title:^COLUMNS$}"), Tone::Bold), rule()];
    lines.extend(
        receipt
            .items()
            .iter()
            .map(|(name, value)| (row(name, value), Tone::Plain)),
    );
    lines.push(rule());
    lines.push((row(name, &value), Tone::Bold));
    lines.extend(
        receipt
            .footnote()
            .map(|note| (format!("{note:>COLUMNS$}"), Tone::Muted)),
    );
    lines.extend(won);

    lines
}

/// Over the mascot and his speech bubble, or under him if there is no room.
fn beside(mascot: NSRect, size: NSSize, screen: Option<NSRect>, gap: f64) -> (NSRect, bool) {
    let mut x = mascot.origin.x + (mascot.size.width - size.width) / 2.0;
    let mut y = mascot.origin.y + mascot.size.height + gap;
    let mut below = false;

    if let Some(screen) = screen {
        x = x
            .min(screen.origin.x + screen.size.width - size.width)
            .max(screen.origin.x);

        if y + size.height > screen.origin.y + screen.size.height {
            y = mascot.origin.y - gap - size.height;
            below = true;
        }
    }

    (rect(x.round(), y, size.width, size.height), below)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::{Share, Tally};

    #[test]
    fn stays_on_the_screen_and_clear_of_the_bubble() {
        let screen = Some(rect(0.0, 0.0, 1000.0, 800.0));
        let size = NSSize::new(160.0, 120.0);

        let (corner, below) = beside(rect(910.0, 20.0, 88.0, 88.0), size, screen, OVER_BUBBLE);
        assert_eq!((corner.origin.x, corner.origin.y), (840.0, 136.0));
        assert!(!below);

        let (top, below) = beside(rect(400.0, 700.0, 88.0, 88.0), size, screen, OVER_BUBBLE);
        assert_eq!(top.origin.y, 552.0);
        assert!(below);
    }

    #[test]
    fn lines_up_its_columns() {
        let receipt = Receipt {
            bill: Bill {
                project: "a-project-with-a-very-long-name".to_string(),
                tally: Tally {
                    start: 0,
                    end: Some(14 * 60_000),
                    edits: 22,
                    ..Tally::default()
                },
                others: 2,
            },
            share: Share::Percent(9.2),
        };
        let lines = layout(&receipt, Some("Golden crown"));

        assert!(lines
            .iter()
            .all(|(words, _)| words.chars().count() == COLUMNS));
        assert_eq!(lines[2].0, "Time           14 min");
        assert_eq!(lines[5].0, "Session      about 9%");
    }
}
