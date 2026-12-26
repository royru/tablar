//! Scrolling a list inside the scrollable window.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

/// A scrollable list inside the scrollable window. gpui scrolls both at once; this makes
/// the window wait until the list is at its end and a new scroll gesture starts.
#[derive(Default)]
pub(super) struct NestedScroll {
    pub(super) handle: ScrollHandle,
    last_scrolled: Rc<Cell<Option<Instant>>>,
}

impl NestedScroll {
    /// Events of one gesture, including its momentum, are closer together than this.
    pub(super) const GESTURE_GAP: Duration = Duration::from_millis(200);

    /// Runs after gpui has scrolled the list and before it scrolls the window.
    pub(super) fn listener(&self) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
        let handle = self.handle.clone();
        let last_scrolled = self.last_scrolled.clone();
        move |event, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            let after = handle.offset().y;
            let scrolled = is_scrolling(after - delta, after, handle.max_offset().y);
            let same_gesture = last_scrolled
                .get()
                .is_some_and(|at| at.elapsed() < Self::GESTURE_GAP);
            if scrolled || same_gesture {
                last_scrolled.set(Some(Instant::now()));
                cx.stop_propagation();
            }
        }
    }
}

/// Scrolls just enough to bring `bounds` into `view`. Returns how far it moves them.
pub(super) fn scroll_into(
    handle: &ScrollHandle,
    view: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
) -> Pixels {
    let distance = if bounds.top() < view.top() {
        view.top() - bounds.top()
    } else if bounds.bottom() > view.bottom() {
        view.bottom() - bounds.bottom()
    } else {
        return px(0.);
    };
    handle.set_offset(handle.offset() + point(px(0.), distance));
    distance
}

/// Whether a list moves between two offsets, which may lie beyond its ends.
pub(super) fn is_scrolling(before: Pixels, after: Pixels, max: Pixels) -> bool {
    before.clamp(-max, px(0.)) != after.clamp(-max, px(0.))
}
