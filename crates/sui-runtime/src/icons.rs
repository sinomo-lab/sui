//! The icon set an application installs.
//!
//! The toolkit ships no icon art. Widgets name the icon they want, and the
//! icon set the application installed draws it. A widget that needs an icon
//! for its own chrome draws a simple shape where the set has none, or where
//! no set is installed.

use std::cell::RefCell;
use std::rc::Rc;

use sui_core::{Color, Rect};

use crate::PaintCtx;

/// A collection of icons, looked up by name.
///
/// An icon crate implements this for its icons, and the application installs
/// it with [`install_icon_set`] or `Application::icon_set` before its first
/// frame. Names are the set's own, plus whichever of the toolkit's names for
/// the icons its widgets use (such as `chevron-down`, `check`, and `close`)
/// the set chooses to answer.
pub trait IconSet: 'static {
    /// Paint the icon called `name` into `bounds` in `color`. Returns whether
    /// the set has an icon by that name; when it returns `false` it must
    /// have painted nothing.
    fn paint(&self, name: &str, ctx: &mut PaintCtx, bounds: Rect, color: Color) -> bool;
}

thread_local! {
    static ICON_SET: RefCell<Option<Rc<dyn IconSet>>> = const { RefCell::new(None) };
}

/// Install the icon set widgets on this thread draw their icons from,
/// replacing any installed before.
///
/// Install it before the first frame: a frame already painted is not painted
/// again because the set changed.
pub fn install_icon_set(set: impl IconSet) {
    ICON_SET.with(|installed| *installed.borrow_mut() = Some(Rc::new(set)));
}

/// Remove the installed icon set. Widgets go back to their own simple shapes.
pub fn clear_icon_set() {
    ICON_SET.with(|installed| *installed.borrow_mut() = None);
}

/// Whether an icon set is installed on this thread.
pub fn has_icon_set() -> bool {
    ICON_SET.with(|installed| installed.borrow().is_some())
}

impl PaintCtx {
    /// Paint the icon called `name` from the installed icon set. Returns
    /// `false`, having painted nothing, when no set is installed or the set
    /// has no icon by that name; the caller then draws its own fallback, or
    /// nothing.
    pub fn paint_icon(&mut self, name: &str, bounds: Rect, color: Color) -> bool {
        // The set is cloned out so an icon that paints through this context
        // does not find the slot borrowed.
        let Some(set) = ICON_SET.with(|installed| installed.borrow().clone()) else {
            return false;
        };
        set.paint(name, self, bounds, color)
    }
}
