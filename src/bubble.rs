//! The speech bubble over the widget, saying what Claude Code is doing. It
//! lets the mouse through, so it never gets in the way.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSBezierPath, NSEvent, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSPanel, NSStringDrawing, NSView,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSString};

use crate::widget::{colour, floating_panel, rect, SIDE};

const HEIGHT: f64 = 22.0;
const PADDING: f64 = 9.0;
const FONT: f64 = 11.0;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<String>]
    struct BubbleView;

    impl BubbleView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.draw();
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}
    }
);

impl BubbleView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::default());

        // SAFETY: NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, SIDE, HEIGHT)] }
    }

    fn attributes(&self) -> Retained<NSDictionary<NSString, AnyObject>> {
        let dark = self
            .effectiveAppearance()
            .name()
            .to_string()
            .contains("Dark");
        let ink = colour(if dark { 0xF2F0EA } else { 0x1A1A18 });
        let font = NSFont::systemFontOfSize(FONT);

        // SAFETY: constants exported by AppKit, each paired with its type.
        unsafe {
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font.as_ref() as &AnyObject, ink.as_ref()],
            )
        }
    }

    fn draw(&self) {
        let dark = self
            .effectiveAppearance()
            .name()
            .to_string()
            .contains("Dark");

        colour(if dark { 0x1C1C1A } else { 0xF0EEE6 }).setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), 8.0, 8.0).fill();

        let text = NSString::from_str(&self.ivars().borrow());
        // SAFETY: the attributes pair AppKit's keys with their types.
        unsafe {
            text.drawAtPoint_withAttributes(NSPoint::new(PADDING, 4.0), Some(&self.attributes()));
        }
    }
}

pub struct Bubble {
    panel: Retained<NSPanel>,
    view: Retained<BubbleView>,
    width: f64,
}

impl Bubble {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let panel = floating_panel(mtm, rect(0.0, 0.0, SIDE, HEIGHT));
        panel.setIgnoresMouseEvents(true);

        let view = BubbleView::new(mtm);
        panel.setContentView(Some(&view));

        Self {
            panel,
            view,
            width: SIDE,
        }
    }

    pub fn say(&mut self, words: &str) {
        let text = NSString::from_str(words);
        // SAFETY: the attributes pair AppKit's keys with their types.
        let size = unsafe { text.sizeWithAttributes(Some(&self.view.attributes())) };

        self.width = (size.width + 2.0 * PADDING).ceil();
        *self.view.ivars().borrow_mut() = words.to_string();
        self.view.setNeedsDisplay(true);
    }

    /// Above the mascot, or below him at the top of the screen.
    pub fn place(&self, mascot: NSRect, screen: Option<NSRect>) {
        let frame = beside(mascot, self.width, screen);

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

fn beside(mascot: NSRect, width: f64, screen: Option<NSRect>) -> NSRect {
    let mut x = mascot.origin.x + (mascot.size.width - width) / 2.0;
    let mut y = mascot.origin.y + mascot.size.height + 2.0;

    if let Some(screen) = screen {
        x = x
            .min(screen.origin.x + screen.size.width - width)
            .max(screen.origin.x);

        if y + HEIGHT > screen.origin.y + screen.size.height {
            y = mascot.origin.y - HEIGHT - 2.0;
        }
    }

    rect(x.round(), y, width, HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_the_screen() {
        let screen = Some(rect(0.0, 0.0, 1000.0, 800.0));

        let corner = beside(rect(930.0, 20.0, 64.0, 64.0), 160.0, screen);
        assert_eq!((corner.origin.x, corner.origin.y), (840.0, 86.0));

        let top = beside(rect(400.0, 736.0, 64.0, 64.0), 100.0, screen);
        assert_eq!(top.origin.y, 712.0);
    }
}
