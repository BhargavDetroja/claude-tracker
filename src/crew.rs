//! Sub-agents, as small copies of the mascot standing beside him. Like the
//! speech bubble, they let the mouse through.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSPanel, NSView};
use objc2_foundation::NSRect;

use crate::mascot::{self, Look};
use crate::widget::{colour, floating_panel, rect};

/// Points per mascot cell: half the size of the big one.
const CELL: f64 = 2.0;
/// Room for one helper, and the most that are drawn.
const SLOT: f64 = 32.0;
const MOST: usize = 4;
const HEIGHT: f64 = 36.0;
/// How far above the widget's bottom edge his feet are.
const FLOOR: f64 = 16.0;
/// How far they stand into the clear space around him.
const CLOSE: f64 = 8.0;

#[derive(Default)]
struct Ivars {
    look: RefCell<Option<Look>>,
    count: std::cell::Cell<usize>,
    /// The step of their marching on the spot.
    step: std::cell::Cell<usize>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct CrewView;

    impl CrewView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.draw();
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl CrewView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());

        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, SLOT, HEIGHT)] }
    }

    fn draw(&self) {
        let ivars = self.ivars();
        let look = ivars.look.borrow();
        let Some(look) = look.as_ref() else {
            return;
        };
        let (_, floor) = look.mascot.body_bounds();
        let eyes = look.mascot.eyes(mascot::Eyes::Open);

        for helper in 0..ivars.count.get().min(MOST) {
            let left = helper as f64 * SLOT;
            // Every other one hops, turn about.
            let lift = if (ivars.step.get() + helper).is_multiple_of(2) {
                0.0
            } else {
                CELL
            };
            // Their feet stand just above the bottom of the panel.
            let top = HEIGHT - 2.0 - (floor + 1) as f64 * CELL - lift;
            let square = |x: f64, y: f64| {
                NSBezierPath::fillRect(rect(left + x * CELL, top + y * CELL, CELL, CELL));
            };

            colour(look.palette.body).setFill();
            for cell in look.mascot.cells() {
                square(cell.x as f64, cell.y as f64);
            }

            colour(mascot::EYE_INK).setFill();
            for &(x, y) in &eyes {
                square(f64::from(x), f64::from(y));
            }
        }
    }
}

pub struct Crew {
    panel: Retained<NSPanel>,
    view: Retained<CrewView>,
}

impl Crew {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let panel = floating_panel(mtm, rect(0.0, 0.0, SLOT, HEIGHT));
        panel.setIgnoresMouseEvents(true);

        let view = CrewView::new(mtm);
        panel.setContentView(Some(&view));

        Self { panel, view }
    }

    pub fn gather(&self, look: &Look, count: usize) {
        *self.view.ivars().look.borrow_mut() = Some(look.clone());
        self.view.ivars().count.set(count);
        self.view.setNeedsDisplay(true);
    }

    pub fn march(&self, step: usize) {
        if self.view.ivars().step.replace(step) != step {
            self.view.setNeedsDisplay(true);
        }
    }

    /// Beside the mascot, on the side with more room.
    pub fn place(&self, mascot: NSRect, screen: Option<NSRect>) {
        let frame = beside(mascot, self.view.ivars().count.get(), screen);

        if self.panel.frame() != frame {
            self.panel.setFrame_display(frame, true);
        }
    }

    pub fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    pub fn hide(&self) {
        self.panel.orderOut(None);
    }
}

fn beside(mascot: NSRect, count: usize, screen: Option<NSRect>) -> NSRect {
    let width = count.clamp(1, MOST) as f64 * SLOT;
    let leftwards = screen.is_none_or(|screen| {
        mascot.origin.x + mascot.size.width / 2.0 > screen.origin.x + screen.size.width / 2.0
    });
    let x = if leftwards {
        mascot.origin.x + CLOSE - width
    } else {
        mascot.origin.x + mascot.size.width - CLOSE
    };

    rect(x, mascot.origin.y + FLOOR - 2.0, width, HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stands_towards_the_middle_of_the_screen() {
        let screen = Some(rect(0.0, 0.0, 1000.0, 800.0));

        let right = beside(rect(900.0, 20.0, 88.0, 88.0), 2, screen);
        assert_eq!((right.origin.x, right.size.width), (908.0 - 64.0, 64.0));

        let left = beside(rect(20.0, 20.0, 88.0, 88.0), 9, screen);
        assert_eq!((left.origin.x, left.size.width), (100.0, 128.0));
    }
}
