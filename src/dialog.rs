//! Message boxes and folder pickers that belong to Hotwire's window.
//!
//! Without an owner, a click on the window puts the box behind it. Hotwire waits for the answer, so
//! it then looks frozen: no button works, and nothing shows why. With an owner, Windows keeps the
//! box in front and doesn't let the window take clicks until it is answered.

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle};
use std::cell::Cell;

thread_local! {
    /// Hotwire's window. Kept per thread: a window handle is only good on the thread that made it.
    static OWNER: Cell<Option<RawWindowHandle>> = const { Cell::new(None) };
}

struct Owner(RawWindowHandle);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the handle is Hotwire's only window, which lives until the program ends.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// Call once, when the window has been made.
pub fn set_owner(w: &impl HasWindowHandle) {
    OWNER.set(w.window_handle().ok().map(|h| h.as_raw()));
}

pub fn message() -> rfd::MessageDialog {
    let d = rfd::MessageDialog::new();
    match OWNER.get() {
        Some(h) => d.set_parent(&Owner(h)),
        None => d,
    }
}

pub fn file() -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    match OWNER.get() {
        Some(h) => d.set_parent(&Owner(h)),
        None => d,
    }
}
