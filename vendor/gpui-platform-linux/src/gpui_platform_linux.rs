#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

use std::sync::atomic::{AtomicBool, Ordering};

pub use linux::{current_platform, linux_platform};

static TRAY_HIDE_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Marks the next window `minimize()` call as a hide-to-tray request.
///
/// Wayland's xdg-shell has no unminimize request, so a minimized window cannot be
/// restored from a tray click. The Wayland backend detaches the surface instead and
/// remaps it with a new configure cycle when `activate()` is called.
pub fn begin_tray_hide() {
    TRAY_HIDE_REQUESTED.store(true, Ordering::SeqCst);
}

/// Clears a pending hide-to-tray request if the minimize call did not consume it.
pub fn end_tray_hide() {
    TRAY_HIDE_REQUESTED.store(false, Ordering::SeqCst);
}

pub(crate) fn take_tray_hide_request() -> bool {
    TRAY_HIDE_REQUESTED.swap(false, Ordering::SeqCst)
}
