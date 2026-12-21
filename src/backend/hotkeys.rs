//! 应用级全局快捷键：Windows 使用 `RegisterHotKey`，Linux 通过 X11（XGrabKey，
//! 仅 X11/XWayland）注册。
//!
//! 固定注册一组三修饰键组合，避免与系统或其他应用的常见快捷键冲突：
//! `Ctrl+Alt+Shift+H` 显示/隐藏主窗口、`P` 启动/停止内核、`M` 切换出站模式、
//! `D` 全部测速。事件由独立线程接收后通过通道发回 GPUI 主线程。

/// 全局快捷键触发的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleWindow,
    ToggleKernel,
    CycleMode,
    TestAll,
}

/// 设置页展示的快捷键说明。
#[cfg(target_os = "linux")]
pub const HOTKEY_HELP: &str =
    "Ctrl+Alt+Shift+H 显示/隐藏窗口 · P 启动/停止内核 · M 切换出站模式 · D 全部测速（仅 X11/XWayland）";

/// 设置页展示的快捷键说明。
#[cfg(not(target_os = "linux"))]
pub const HOTKEY_HELP: &str =
    "Ctrl+Alt+Shift+H 显示/隐藏窗口 · P 启动/停止内核 · M 切换出站模式 · D 全部测速";

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
        UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage,
        WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSEXW,
    };

    use super::HotkeyAction;

    const WM_COMMAND_ENABLE: u32 = WM_APP + 17;
    const HOTKEYS: [(i32, u32, HotkeyAction); 4] = [
        (1, b'H' as u32, HotkeyAction::ToggleWindow),
        (2, b'P' as u32, HotkeyAction::ToggleKernel),
        (3, b'M' as u32, HotkeyAction::CycleMode),
        (4, b'D' as u32, HotkeyAction::TestAll),
    ];

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static SENDER: Mutex<Option<async_channel::Sender<HotkeyAction>>> = Mutex::new(None);

    fn modifiers() -> HOT_KEY_MODIFIERS {
        (MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT) as HOT_KEY_MODIFIERS
    }

    fn register_all(hwnd: HWND) {
        for (id, key, _) in HOTKEYS {
            unsafe {
                RegisterHotKey(hwnd, id, modifiers(), key);
            }
        }
    }

    fn unregister_all(hwnd: HWND) {
        for (id, _, _) in HOTKEYS {
            unsafe {
                UnregisterHotKey(hwnd, id);
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_HOTKEY => {
                if let Some((_, _, action)) = HOTKEYS.iter().find(|(id, _, _)| *id == wparam as i32)
                {
                    if let Ok(guard) = SENDER.lock() {
                        if let Some(sender) = guard.as_ref() {
                            let _ = sender.send_blocking(*action);
                        }
                    }
                }
                0
            }
            WM_COMMAND_ENABLE => {
                if wparam != 0 {
                    register_all(hwnd);
                } else {
                    unregister_all(hwnd);
                }
                0
            }
            WM_CLOSE => {
                unregister_all(hwnd);
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    pub fn start(enabled: bool) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        if let Ok(mut guard) = SENDER.lock() {
            *guard = Some(sender);
        }
        std::thread::Builder::new()
            .name("myhomo-hotkeys".into())
            .spawn(move || {
                let class_name: Vec<u16> = "MyHomoHotkeyWindow\0".encode_utf16().collect();
                let title: Vec<u16> = "myhomo-hotkeys\0".encode_utf16().collect();
                let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
                let mut class: WNDCLASSEXW = unsafe { std::mem::zeroed() };
                class.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
                class.lpfnWndProc = Some(window_proc);
                class.hInstance = hinstance;
                class.lpszClassName = class_name.as_ptr();
                unsafe {
                    RegisterClassExW(&class);
                }
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        title.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        std::ptr::null_mut(),
                        hinstance,
                        std::ptr::null(),
                    )
                };
                if hwnd.is_null() {
                    return;
                }
                WINDOW.store(hwnd as isize, Ordering::SeqCst);
                if enabled {
                    register_all(hwnd);
                }
                let mut message: MSG = unsafe { std::mem::zeroed() };
                while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
                    unsafe {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                WINDOW.store(0, Ordering::SeqCst);
                let _ = std::mem::size_of::<c_void>();
            })
            .ok();
        receiver
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        for _ in 0..100 {
            let hwnd = WINDOW.load(Ordering::SeqCst);
            if hwnd != 0 {
                let ok = unsafe {
                    PostMessageW(
                        hwnd as HWND,
                        WM_COMMAND_ENABLE,
                        usize::from(enabled),
                        0,
                    )
                };
                return if ok != 0 {
                    Ok(())
                } else {
                    Err("发送快捷键设置失败".into())
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Err("全局快捷键线程尚未就绪".into())
    }

    pub fn shutdown() {
        let hwnd = WINDOW.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Ok(mut guard) = SENDER.lock() {
            *guard = None;
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::{Mutex, OnceLock};

    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

    use super::HotkeyAction;

    static MANAGER: Mutex<Option<GlobalHotKeyManager>> = Mutex::new(None);
    static LISTENER: OnceLock<()> = OnceLock::new();

    fn bindings() -> [(HotKey, HotkeyAction); 4] {
        let modifiers = Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT);
        [
            (HotKey::new(modifiers, Code::KeyH), HotkeyAction::ToggleWindow),
            (HotKey::new(modifiers, Code::KeyP), HotkeyAction::ToggleKernel),
            (HotKey::new(modifiers, Code::KeyM), HotkeyAction::CycleMode),
            (HotKey::new(modifiers, Code::KeyD), HotkeyAction::TestAll),
        ]
    }

    pub fn start(enabled: bool) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        LISTENER.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("myhomo-hotkeys".into())
                .spawn(move || {
                    let bindings = bindings();
                    while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                        if event.state() != HotKeyState::Pressed {
                            continue;
                        }
                        if let Some((_, action)) =
                            bindings.iter().find(|(hotkey, _)| hotkey.id() == event.id())
                        {
                            let _ = sender.try_send(*action);
                        }
                    }
                });
        });
        if enabled {
            let _ = set_enabled(true);
        }
        receiver
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        if !enabled {
            if let Ok(mut slot) = MANAGER.lock() {
                *slot = None;
            }
            return Ok(());
        }
        if std::env::var_os("DISPLAY").is_none() {
            return Err("当前为纯 Wayland 会话（无 X11 DISPLAY），暂不支持全局快捷键".into());
        }
        let mut slot = MANAGER
            .lock()
            .map_err(|_| "全局快捷键状态锁已损坏".to_string())?;
        if slot.is_some() {
            return Ok(());
        }
        let manager =
            GlobalHotKeyManager::new().map_err(|error| format!("初始化全局快捷键失败：{error}"))?;
        for (hotkey, _) in bindings() {
            manager
                .register(hotkey)
                .map_err(|error| format!("注册全局快捷键失败：{error}"))?;
        }
        *slot = Some(manager);
        Ok(())
    }

    pub fn shutdown() {
        let _ = set_enabled(false);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::HotkeyAction;

    pub fn start(_enabled: bool) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        std::mem::forget(sender);
        receiver
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        if enabled {
            Err("当前平台不支持全局快捷键".into())
        } else {
            Ok(())
        }
    }

    pub fn shutdown() {}
}

pub use imp::{set_enabled, shutdown, start};
