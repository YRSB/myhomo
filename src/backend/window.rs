//! 主窗口句柄与最小化状态。

use gpui_kit::Window;

#[cfg(windows)]
pub fn hwnd(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window)
        .ok()
        .map(|handle| handle.as_raw())
    {
        Some(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
pub fn hwnd(_window: &Window) -> isize {
    0
}

#[cfg(windows)]
pub fn is_minimized(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
    let hwnd = hwnd(window);
    hwnd != 0 && unsafe { IsIconic(hwnd as _) } != 0
}

#[cfg(not(windows))]
pub fn is_minimized(_window: &Window) -> bool {
    false
}
