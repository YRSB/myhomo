//! 应用级全局快捷键：Windows 使用 `RegisterHotKey`，Linux 通过 X11（XGrabKey，
//! 仅 X11/XWayland）注册。快捷键绑定保存在设置中，可逐动作修改或清除。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    ToggleWindow,
    ToggleKernel,
    CycleMode,
    RuleMode,
    GlobalMode,
    DirectMode,
    ToggleTun,
    ToggleSystemProxy,
    TestAll,
    UpdateProfiles,
    Exit,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 11] = [
        Self::ToggleWindow,
        Self::ToggleKernel,
        Self::CycleMode,
        Self::RuleMode,
        Self::GlobalMode,
        Self::DirectMode,
        Self::ToggleTun,
        Self::ToggleSystemProxy,
        Self::TestAll,
        Self::UpdateProfiles,
        Self::Exit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleWindow => "显示/隐藏窗口",
            Self::ToggleKernel => "启动/停止内核",
            Self::CycleMode => "循环切换模式",
            Self::RuleMode => "切换到规则模式",
            Self::GlobalMode => "切换到全局模式",
            Self::DirectMode => "切换到直连模式",
            Self::ToggleTun => "切换 TUN 模式",
            Self::ToggleSystemProxy => "切换系统代理",
            Self::TestAll => "全部测速",
            Self::UpdateProfiles => "更新当前订阅",
            Self::Exit => "退出应用",
        }
    }

    pub fn id(self) -> u32 {
        match self {
            Self::ToggleWindow => 1,
            Self::ToggleKernel => 2,
            Self::CycleMode => 3,
            Self::RuleMode => 4,
            Self::GlobalMode => 5,
            Self::DirectMode => 6,
            Self::ToggleTun => 7,
            Self::ToggleSystemProxy => 8,
            Self::TestAll => 9,
            Self::UpdateProfiles => 10,
            Self::Exit => 11,
        }
    }

    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub action: HotkeyAction,
    #[serde(default)]
    pub control: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub platform: bool,
    #[serde(default)]
    pub key: String,
}

impl HotkeyBinding {
    pub fn unbound(action: HotkeyAction) -> Self {
        Self {
            action,
            control: false,
            alt: false,
            shift: false,
            platform: false,
            key: String::new(),
        }
    }

    fn bound(action: HotkeyAction, key: &str) -> Self {
        Self {
            action,
            control: true,
            alt: true,
            shift: true,
            platform: false,
            key: key.to_string(),
        }
    }

    pub fn is_bound(&self) -> bool {
        !self.key.trim().is_empty()
    }

    pub fn label(&self) -> String {
        if !self.is_bound() {
            return "未设置".into();
        }
        let mut parts = Vec::new();
        if self.control {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.platform {
            parts.push(if cfg!(windows) { "Win" } else { "Super" }.to_string());
        }
        parts.push(display_key(&self.key));
        parts.join("+")
    }
}

fn display_key(key: &str) -> String {
    key.trim().to_ascii_uppercase()
}

/// 把 GPUI 或设置里的按键名规范为 `a`–`z`、`0`–`9` 或 `f1`–`f12`。
pub fn normalize_key(raw: &str) -> Option<String> {
    let key = raw.trim().to_ascii_lowercase();
    if key.len() == 1 {
        let byte = key.as_bytes()[0];
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() {
            return Some(key);
        }
    }
    if let Some(number) = key.strip_prefix('f')
        && !number.starts_with('0')
        && let Ok(number) = number.parse::<u8>()
        && (1..=12).contains(&number)
    {
        return Some(key);
    }
    None
}

pub fn default_bindings() -> Vec<HotkeyBinding> {
    [
        HotkeyBinding::bound(HotkeyAction::ToggleWindow, "h"),
        HotkeyBinding::bound(HotkeyAction::ToggleKernel, "p"),
        HotkeyBinding::bound(HotkeyAction::CycleMode, "m"),
        HotkeyBinding::bound(HotkeyAction::TestAll, "d"),
    ]
    .into_iter()
    .chain(
        [
            HotkeyAction::RuleMode,
            HotkeyAction::GlobalMode,
            HotkeyAction::DirectMode,
            HotkeyAction::ToggleTun,
            HotkeyAction::ToggleSystemProxy,
            HotkeyAction::UpdateProfiles,
            HotkeyAction::Exit,
        ]
        .into_iter()
        .map(HotkeyBinding::unbound),
    )
    .collect()
}

/// 按动作顺序补齐缺失项，保留已保存的绑定。
pub fn normalize_bindings(bindings: &[HotkeyBinding]) -> Vec<HotkeyBinding> {
    HotkeyAction::ALL
        .into_iter()
        .map(|action| {
            bindings
                .iter()
                .find(|binding| binding.action == action)
                .cloned()
                .unwrap_or_else(|| HotkeyBinding::unbound(action))
        })
        .collect()
}

/// 校验一条候选绑定：按键受支持、至少含一个修饰键，且不与其它动作冲突。
pub fn validate_new_binding(
    bindings: &[HotkeyBinding],
    candidate: &HotkeyBinding,
) -> Result<(), String> {
    let Some(key) = normalize_key(&candidate.key) else {
        return Err("不支持的按键；支持 A–Z、0–9、F1–F12".into());
    };
    if !(candidate.control || candidate.alt || candidate.shift || candidate.platform) {
        return Err("至少按下一个修饰键（Ctrl、Alt、Shift 或 Win/Super）".into());
    }
    for binding in bindings {
        if binding.action == candidate.action || !binding.is_bound() {
            continue;
        }
        let Some(other_key) = normalize_key(&binding.key) else {
            continue;
        };
        if other_key == key
            && binding.control == candidate.control
            && binding.alt == candidate.alt
            && binding.shift == candidate.shift
            && binding.platform == candidate.platform
        {
            return Err(format!("快捷键已被「{}」占用", binding.action.label()));
        }
    }
    Ok(())
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
        UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage,
        WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSEXW,
    };

    use super::{HotkeyAction, HotkeyBinding};

    const WM_COMMAND_ENABLE: u32 = WM_APP + 17;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static SENDER: Mutex<Option<async_channel::Sender<HotkeyAction>>> = Mutex::new(None);
    static BINDINGS: Mutex<Vec<HotkeyBinding>> = Mutex::new(Vec::new());

    fn modifier_mask(binding: &HotkeyBinding) -> HOT_KEY_MODIFIERS {
        let mut modifiers = MOD_NOREPEAT;
        if binding.control {
            modifiers |= MOD_CONTROL;
        }
        if binding.alt {
            modifiers |= MOD_ALT;
        }
        if binding.shift {
            modifiers |= MOD_SHIFT;
        }
        if binding.platform {
            modifiers |= MOD_WIN;
        }
        modifiers
    }

    fn virtual_key(binding: &HotkeyBinding) -> Option<u32> {
        let key = binding.key.trim().to_ascii_lowercase();
        if key.len() == 1 {
            let byte = key.as_bytes()[0];
            if byte.is_ascii_lowercase() {
                return Some(byte.to_ascii_uppercase() as u32);
            }
            if byte.is_ascii_digit() {
                return Some(byte as u32);
            }
        }
        if let Some(number) = key.strip_prefix('f')
            && let Ok(number) = number.parse::<u32>()
            && (1..=12).contains(&number)
        {
            return Some(0x70 + number - 1);
        }
        None
    }

    fn unregister_all(hwnd: HWND) {
        for action in HotkeyAction::ALL {
            unsafe {
                UnregisterHotKey(hwnd, action.id() as i32);
            }
        }
    }

    fn register_all(hwnd: HWND) {
        unregister_all(hwnd);
        let bindings = BINDINGS
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        for binding in bindings {
            if !binding.is_bound() {
                continue;
            }
            let Some(vk) = virtual_key(&binding) else {
                continue;
            };
            unsafe {
                RegisterHotKey(
                    hwnd,
                    binding.action.id() as i32,
                    modifier_mask(&binding),
                    vk,
                );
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
                if let Some(action) = HotkeyAction::from_id(wparam as u32)
                    && let Ok(guard) = SENDER.lock()
                    && let Some(sender) = guard.as_ref()
                {
                    let _ = sender.send_blocking(action);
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

    pub fn start(enabled: bool, bindings: &[HotkeyBinding]) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        if let Ok(mut guard) = SENDER.lock() {
            *guard = Some(sender);
        }
        if let Ok(mut guard) = BINDINGS.lock() {
            *guard = super::normalize_bindings(bindings);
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

    pub fn apply(enabled: bool, bindings: &[HotkeyBinding]) -> Result<(), String> {
        if let Ok(mut guard) = BINDINGS.lock() {
            *guard = super::normalize_bindings(bindings);
        }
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

    use super::{HotkeyAction, HotkeyBinding};

    static MANAGER: Mutex<Option<GlobalHotKeyManager>> = Mutex::new(None);
    static ACTIVE: Mutex<Vec<(HotKey, HotkeyAction)>> = Mutex::new(Vec::new());
    static LISTENER: OnceLock<()> = OnceLock::new();

    fn key_code(key: &str) -> Option<Code> {
        Some(match key {
            "a" => Code::KeyA,
            "b" => Code::KeyB,
            "c" => Code::KeyC,
            "d" => Code::KeyD,
            "e" => Code::KeyE,
            "f" => Code::KeyF,
            "g" => Code::KeyG,
            "h" => Code::KeyH,
            "i" => Code::KeyI,
            "j" => Code::KeyJ,
            "k" => Code::KeyK,
            "l" => Code::KeyL,
            "m" => Code::KeyM,
            "n" => Code::KeyN,
            "o" => Code::KeyO,
            "p" => Code::KeyP,
            "q" => Code::KeyQ,
            "r" => Code::KeyR,
            "s" => Code::KeyS,
            "t" => Code::KeyT,
            "u" => Code::KeyU,
            "v" => Code::KeyV,
            "w" => Code::KeyW,
            "x" => Code::KeyX,
            "y" => Code::KeyY,
            "z" => Code::KeyZ,
            "0" => Code::Digit0,
            "1" => Code::Digit1,
            "2" => Code::Digit2,
            "3" => Code::Digit3,
            "4" => Code::Digit4,
            "5" => Code::Digit5,
            "6" => Code::Digit6,
            "7" => Code::Digit7,
            "8" => Code::Digit8,
            "9" => Code::Digit9,
            "f1" => Code::F1,
            "f2" => Code::F2,
            "f3" => Code::F3,
            "f4" => Code::F4,
            "f5" => Code::F5,
            "f6" => Code::F6,
            "f7" => Code::F7,
            "f8" => Code::F8,
            "f9" => Code::F9,
            "f10" => Code::F10,
            "f11" => Code::F11,
            "f12" => Code::F12,
            _ => return None,
        })
    }

    fn binding_hotkey(binding: &HotkeyBinding) -> Option<HotKey> {
        let key = super::normalize_key(&binding.key)?;
        let code = key_code(&key)?;
        let mut modifiers = Modifiers::empty();
        if binding.control {
            modifiers |= Modifiers::CONTROL;
        }
        if binding.alt {
            modifiers |= Modifiers::ALT;
        }
        if binding.shift {
            modifiers |= Modifiers::SHIFT;
        }
        if binding.platform {
            modifiers |= Modifiers::SUPER;
        }
        if modifiers.is_empty() {
            return None;
        }
        Some(HotKey::new(Some(modifiers), code))
    }

    fn register_bindings(
        manager: &GlobalHotKeyManager,
        bindings: &[HotkeyBinding],
    ) -> Result<Vec<(HotKey, HotkeyAction)>, String> {
        let mut active = Vec::new();
        for binding in bindings.iter().filter(|binding| binding.is_bound()) {
            let Some(hotkey) = binding_hotkey(binding) else {
                continue;
            };
            if let Err(error) = manager.register(hotkey.clone()) {
                for (hotkey, _) in active {
                    let _ = manager.unregister(hotkey);
                }
                return Err(format!("注册全局快捷键失败：{error}"));
            }
            active.push((hotkey, binding.action));
        }
        Ok(active)
    }

    pub fn start(enabled: bool, bindings: &[HotkeyBinding]) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        LISTENER.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("myhomo-hotkeys".into())
                .spawn(move || {
                    while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                        if event.state() != HotKeyState::Pressed {
                            continue;
                        }
                        if let Ok(active) = ACTIVE.lock()
                            && let Some((_, action)) = active
                                .iter()
                                .find(|(hotkey, _)| hotkey.id() == event.id())
                        {
                            let _ = sender.try_send(*action);
                        }
                    }
                });
        });
        let _ = apply(enabled, bindings);
        receiver
    }

    pub fn apply(enabled: bool, bindings: &[HotkeyBinding]) -> Result<(), String> {
        if !enabled {
            if let Ok(mut slot) = MANAGER.lock()
                && let Some(manager) = slot.take()
                && let Ok(mut active) = ACTIVE.lock()
            {
                for (hotkey, _) in active.drain(..) {
                    let _ = manager.unregister(hotkey);
                }
            }
            return Ok(());
        }
        if std::env::var_os("DISPLAY").is_none() {
            return Err("当前为纯 Wayland 会话（无 X11 DISPLAY），暂不支持全局快捷键".into());
        }
        let normalized = super::normalize_bindings(bindings);
        let mut slot = MANAGER
            .lock()
            .map_err(|_| "全局快捷键状态锁已损坏".to_string())?;
        let mut active = ACTIVE
            .lock()
            .map_err(|_| "全局快捷键状态锁已损坏".to_string())?;
        let manager = match slot.take() {
            Some(manager) => manager,
            None => GlobalHotKeyManager::new()
                .map_err(|error| format!("初始化全局快捷键失败：{error}"))?,
        };
        for (hotkey, _) in active.drain(..) {
            let _ = manager.unregister(hotkey);
        }
        let registered = register_bindings(&manager, &normalized)?;
        *active = registered;
        *slot = Some(manager);
        Ok(())
    }

    pub fn shutdown() {
        let _ = apply(false, &[]);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::{HotkeyAction, HotkeyBinding};

    pub fn start(
        _enabled: bool,
        _bindings: &[HotkeyBinding],
    ) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        std::mem::forget(sender);
        receiver
    }

    pub fn apply(enabled: bool, _bindings: &[HotkeyBinding]) -> Result<(), String> {
        if enabled {
            Err("当前平台不支持全局快捷键".into())
        } else {
            Ok(())
        }
    }

    pub fn shutdown() {}
}

pub use imp::{apply, shutdown, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_keep_legacy_shortcuts() {
        let bindings = default_bindings();
        assert_eq!(bindings.len(), HotkeyAction::ALL.len());
        let label = |action| {
            bindings
                .iter()
                .find(|binding| binding.action == action)
                .unwrap()
                .label()
        };
        assert_eq!(label(HotkeyAction::ToggleWindow), "Ctrl+Alt+Shift+H");
        assert_eq!(label(HotkeyAction::ToggleKernel), "Ctrl+Alt+Shift+P");
        assert_eq!(label(HotkeyAction::ToggleTun), "未设置");
    }

    #[test]
    fn normalize_key_limits_supported_keys() {
        assert_eq!(normalize_key("H"), Some("h".into()));
        assert_eq!(normalize_key(" F12 "), Some("f12".into()));
        assert_eq!(normalize_key("9"), Some("9".into()));
        assert_eq!(normalize_key("f13"), None);
        assert_eq!(normalize_key("space"), None);
    }

    #[test]
    fn validation_rejects_modifierless_and_conflicting_bindings() {
        let bindings = default_bindings();
        let mut candidate = HotkeyBinding::unbound(HotkeyAction::RuleMode);
        candidate.key = "x".into();
        assert!(validate_new_binding(&bindings, &candidate).is_err());

        candidate.control = true;
        candidate.alt = true;
        candidate.shift = true;
        candidate.key = "H".into();
        assert_eq!(
            validate_new_binding(&bindings, &candidate).unwrap_err(),
            "快捷键已被「显示/隐藏窗口」占用"
        );
        candidate.key = "x".into();
        assert!(validate_new_binding(&bindings, &candidate).is_ok());
    }
}
