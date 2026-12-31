//! 应用级全局快捷键：Windows 使用 `RegisterHotKey`，Linux 通过 X11（XGrabKey，
//! 仅 X11/XWayland）注册。绑定以覆盖表保存（动作 → 按键名，空串表示未设置），
//! 与默认值相同的项不落盘；设置页可逐动作修改、清除或恢复默认。

use std::collections::BTreeMap;

use gpui_kit::{Keystroke, Modifiers, OperatingSystem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    /// 覆盖表与旧版设置文件共用的稳定标识。
    pub fn key(self) -> &'static str {
        match self {
            Self::ToggleWindow => "toggle_window",
            Self::ToggleKernel => "toggle_kernel",
            Self::CycleMode => "cycle_mode",
            Self::RuleMode => "rule_mode",
            Self::GlobalMode => "global_mode",
            Self::DirectMode => "direct_mode",
            Self::ToggleTun => "toggle_tun",
            Self::ToggleSystemProxy => "toggle_system_proxy",
            Self::TestAll => "test_all",
            Self::UpdateProfiles => "update_profiles",
            Self::Exit => "exit",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.key() == key)
    }

    pub fn section(self) -> HotkeySection {
        match self {
            Self::ToggleWindow | Self::ToggleKernel | Self::Exit => HotkeySection::App,
            Self::CycleMode
            | Self::RuleMode
            | Self::GlobalMode
            | Self::DirectMode
            | Self::ToggleTun
            | Self::ToggleSystemProxy => HotkeySection::Modes,
            Self::TestAll | Self::UpdateProfiles => HotkeySection::Profiles,
        }
    }

    /// 默认按键；未列出的动作默认不绑定。
    pub fn default_keys(self) -> Option<&'static str> {
        match self {
            Self::ToggleWindow => Some("ctrl-alt-shift-h"),
            Self::ToggleKernel => Some("ctrl-alt-shift-p"),
            Self::CycleMode => Some("ctrl-alt-shift-m"),
            Self::TestAll => Some("ctrl-alt-shift-d"),
            _ => None,
        }
    }
}

/// 设置页把动作分成的几节。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeySection {
    App,
    Modes,
    Profiles,
}

impl HotkeySection {
    pub const ALL: [HotkeySection; 3] = [Self::App, Self::Modes, Self::Profiles];

    pub fn label(self) -> &'static str {
        match self {
            Self::App => "应用控制",
            Self::Modes => "模式切换",
            Self::Profiles => "订阅与测速",
        }
    }
}

/// 用户改动过的绑定：动作标识 → 按键名，空串表示明确取消绑定。
/// 缺失的动作使用默认值；改回默认值即从表中删除。
pub type HotkeyOverrides = BTreeMap<String, String>;

/// 一个动作当前的绑定，默认值与当前值都已规范化为宿主平台的拼写。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub action: HotkeyAction,
    pub default: Option<String>,
    pub keys: Option<String>,
}

impl Binding {
    pub fn changed(&self) -> bool {
        self.keys != self.default
    }
}

/// 宿主平台，按键拼写与键帽显示按它区分（Win / Super）。
pub fn host_os() -> OperatingSystem {
    if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    }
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

/// 规范化按键名：修饰键按固定顺序、按键名小写、`secondary-` 按宿主平台解析；
/// 只接受全局热键注册层支持的按键。
pub fn normalize(keys: &str) -> Option<String> {
    let keystroke = Keystroke::parse_with_os(keys, host_os()).ok()?;
    if keystroke.modifiers.function {
        return None;
    }
    let key = normalize_key(&keystroke.key)?;
    Some(
        Keystroke {
            modifiers: keystroke.modifiers,
            key,
            key_char: None,
        }
        .unparse(host_os()),
    )
}

/// 一条记录下来的按键能否成为全局热键。
///
/// 需要 Ctrl、Alt 或 Win/Super 至少一个（Shift 单独使用会抢走普通大写输入），
/// 或者按键本身是 F1–F12；按键必须是注册层支持的字母、数字或功能键。
pub fn accepts(keystroke: &Keystroke) -> bool {
    if keystroke.is_modifier_key() || keystroke.key.is_empty() {
        return false;
    }
    if keystroke.modifiers.function {
        return false;
    }
    let Some(key) = normalize_key(&keystroke.key) else {
        return false;
    };
    let function_key =
        key.len() >= 2 && key.starts_with('f') && key[1..].chars().all(|c| c.is_ascii_digit());
    let m = keystroke.modifiers;
    m.platform || m.control || m.alt || function_key
}

/// 键帽：macOS 用符号（⌃⌥⇧⌘），其余平台用词（Ctrl、Shift、Win/Super），最后是按键。
pub fn caps(keys: &str, os: OperatingSystem) -> Vec<String> {
    let Ok(keystroke) = Keystroke::parse_with_os(keys, os) else {
        return vec![keys.to_owned()];
    };
    let m = keystroke.modifiers;
    let mac = os == OperatingSystem::Mac;
    let mut caps: Vec<String> = Vec::new();
    let mut push = |on: bool, cap: &str| {
        if on {
            caps.push(cap.to_owned());
        }
    };
    if mac {
        push(m.function, "fn");
        push(m.control, "⌃");
        push(m.alt, "⌥");
        push(m.shift, "⇧");
        push(m.platform, "⌘");
    } else {
        push(m.control, "Ctrl");
        push(m.alt, "Alt");
        push(m.shift, "Shift");
        push(
            m.platform,
            if os == OperatingSystem::Windows {
                "Win"
            } else {
                "Super"
            },
        );
        push(m.function, "Fn");
    }
    caps.push(key_cap(&keystroke.key, mac));
    caps
}

/// 一行显示的按键名：macOS 连写符号（⇧⌘N），其余平台用 `+` 连接。
pub fn display(keys: &str, os: OperatingSystem) -> String {
    let caps = caps(keys, os);
    if os == OperatingSystem::Mac {
        caps.concat()
    } else {
        caps.join("+")
    }
}

fn key_cap(key: &str, mac: bool) -> String {
    let named = match (key, mac) {
        ("backspace", true) => "⌫",
        ("backspace", false) => "Backspace",
        ("delete", true) => "⌦",
        ("delete", false) => "Delete",
        ("enter", true) => "↩",
        ("enter", false) => "Enter",
        ("escape", _) => "Esc",
        ("tab", true) => "⇥",
        ("tab", false) => "Tab",
        ("space", _) => "Space",
        ("up", true) => "↑",
        ("down", true) => "↓",
        ("left", true) => "←",
        ("right", true) => "→",
        ("up", false) => "Up",
        ("down", false) => "Down",
        ("left", false) => "Left",
        ("right", false) => "Right",
        ("pageup", true) => "⇞",
        ("pagedown", true) => "⇟",
        ("pageup", false) => "PgUp",
        ("pagedown", false) => "PgDn",
        ("home", true) => "↖",
        ("end", true) => "↘",
        ("home", false) => "Home",
        ("end", false) => "End",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// 覆盖表里的一条取值是否为可用的全局热键；返回规范化后的按键名。
fn override_keys(raw: &str) -> Option<String> {
    let keys = normalize(raw)?;
    let keystroke = Keystroke::parse_with_os(&keys, host_os()).ok()?;
    accepts(&keystroke).then_some(keys)
}

/// 全部动作及其当前绑定，按 [`HotkeyAction::ALL`] 的顺序。
/// 无法解析或不合法的覆盖回退到默认值。
pub fn bindings(overrides: &HotkeyOverrides) -> Vec<Binding> {
    HotkeyAction::ALL
        .into_iter()
        .map(|action| {
            let default = action.default_keys().and_then(normalize);
            let keys = match overrides.get(action.key()) {
                Some(raw) if raw.is_empty() => None,
                Some(raw) => override_keys(raw).or_else(|| default.clone()),
                None => default.clone(),
            };
            Binding {
                action,
                default,
                keys,
            }
        })
        .collect()
}

/// 丢弃无法识别、不合法、或与默认值相同的覆盖项，并规范化留下的按键名。
pub fn sanitize_overrides(overrides: &HotkeyOverrides) -> HotkeyOverrides {
    let mut clean = HotkeyOverrides::new();
    for (id, raw) in overrides {
        let Some(action) = HotkeyAction::from_key(id) else {
            continue;
        };
        let default = action.default_keys().and_then(normalize);
        if raw.is_empty() {
            if default.is_some() {
                clean.insert(id.clone(), String::new());
            }
            continue;
        }
        let Some(keys) = override_keys(raw) else {
            continue;
        };
        if default.as_deref() == Some(keys.as_str()) {
            continue;
        }
        clean.insert(id.clone(), keys);
    }
    clean
}

/// 除 `list[ix]` 外，已经占用 `keys` 的绑定。全局热键不分上下文，任何相同组合都冲突。
pub fn conflicts(list: &[Binding], ix: usize, keys: &str) -> Vec<usize> {
    list.iter()
        .enumerate()
        .filter(|&(j, binding)| j != ix && binding.keys.as_deref() == Some(keys))
        .map(|(j, _)| j)
        .collect()
}

/// 把动作 `action` 的绑定设为 `keys`（None 取消绑定）并写进覆盖表；
/// 改回默认值即删除覆盖项。
pub fn set(
    overrides: &mut HotkeyOverrides,
    list: &[Binding],
    action: HotkeyAction,
    keys: Option<String>,
) {
    let Some(binding) = list.iter().find(|binding| binding.action == action) else {
        return;
    };
    match keys {
        Some(keys) if binding.default.as_deref() == Some(keys.as_str()) => {
            overrides.remove(action.key());
        }
        Some(keys) => {
            overrides.insert(action.key().to_owned(), keys);
        }
        None if binding.default.is_none() => {
            overrides.remove(action.key());
        }
        None => {
            overrides.insert(action.key().to_owned(), String::new());
        }
    }
}

/// 旧版 `hotkey_bindings`（完整绑定对象列表）转换为覆盖表。
/// 缺失的旧条目按旧版的补齐规则视为未绑定；不合法或与默认相同的项被丢弃。
pub fn overrides_from_legacy(value: &serde_json::Value) -> HotkeyOverrides {
    let Some(items) = value.as_array() else {
        return HotkeyOverrides::new();
    };
    let mut overrides = HotkeyOverrides::new();
    for action in HotkeyAction::ALL {
        let item = items
            .iter()
            .find(|item| item.get("action").and_then(|value| value.as_str()) == Some(action.key()));
        let legacy = item.and_then(legacy_binding_keys);
        let default = action.default_keys().and_then(normalize);
        match (&legacy, &default) {
            (Some(keys), Some(default)) if keys == default => {}
            (None, None) => {}
            (Some(keys), _) => {
                overrides.insert(action.key().to_owned(), keys.clone());
            }
            (None, _) => {
                overrides.insert(action.key().to_owned(), String::new());
            }
        }
    }
    sanitize_overrides(&overrides)
}

fn legacy_binding_keys(item: &serde_json::Value) -> Option<String> {
    let key = normalize_key(item.get("key")?.as_str()?)?;
    let flag = |name: &str| {
        item.get(name)
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    };
    let keystroke = Keystroke {
        modifiers: Modifiers {
            control: flag("control"),
            alt: flag("alt"),
            shift: flag("shift"),
            platform: flag("platform"),
            function: false,
        },
        key,
        key_char: None,
    };
    normalize(&keystroke.unparse(host_os()))
}

/// 注册层需要的按键组合：规范化按键名与四个修饰键。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyCombo {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub key: String,
}

fn combo(keys: &str) -> Option<HotkeyCombo> {
    let keystroke = Keystroke::parse_with_os(keys, host_os()).ok()?;
    if keystroke.modifiers.function {
        return None;
    }
    let key = normalize_key(&keystroke.key)?;
    let m = keystroke.modifiers;
    Some(HotkeyCombo {
        control: m.control,
        alt: m.alt,
        shift: m.shift,
        platform: m.platform,
        key,
    })
}

/// 需要注册到系统的全部动作与按键组合，跳过未绑定或不合法的项。
pub fn active_bindings(overrides: &HotkeyOverrides) -> Vec<(HotkeyAction, HotkeyCombo)> {
    bindings(overrides)
        .into_iter()
        .filter_map(|binding| {
            let keys = binding.keys?;
            Some((binding.action, combo(&keys)?))
        })
        .collect()
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
        UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
        TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSEXW,
    };

    use super::{HotkeyAction, HotkeyCombo, HotkeyOverrides};

    const WM_COMMAND_ENABLE: u32 = WM_APP + 17;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static SENDER: Mutex<Option<async_channel::Sender<HotkeyAction>>> = Mutex::new(None);
    static DESIRED: Mutex<Vec<(HotkeyAction, HotkeyCombo)>> = Mutex::new(Vec::new());
    static ACTIVE: Mutex<Vec<(HotkeyAction, HotkeyCombo)>> = Mutex::new(Vec::new());
    static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

    fn modifier_mask(combo: &HotkeyCombo) -> HOT_KEY_MODIFIERS {
        let mut modifiers = MOD_NOREPEAT;
        if combo.control {
            modifiers |= MOD_CONTROL;
        }
        if combo.alt {
            modifiers |= MOD_ALT;
        }
        if combo.shift {
            modifiers |= MOD_SHIFT;
        }
        if combo.platform {
            modifiers |= MOD_WIN;
        }
        modifiers
    }

    fn virtual_key(combo: &HotkeyCombo) -> Option<u32> {
        let key = combo.key.as_str();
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

    /// 先注销全部旧热键，再注册 `bindings`。任一条注册失败时注销已注册的部分并返回
    /// 失败的动作；调用方负责恢复之前的有效绑定。
    fn register_all(
        hwnd: HWND,
        bindings: &[(HotkeyAction, HotkeyCombo)],
    ) -> Result<Vec<(HotkeyAction, HotkeyCombo)>, String> {
        unregister_all(hwnd);
        let mut registered = Vec::new();
        let mut failed = Vec::new();
        for (action, combo) in bindings {
            let Some(vk) = virtual_key(combo) else {
                failed.push(format!("「{}」", action.label()));
                continue;
            };
            let ok = unsafe { RegisterHotKey(hwnd, action.id() as i32, modifier_mask(combo), vk) };
            if ok != 0 {
                registered.push((*action, combo.clone()));
            } else {
                failed.push(format!("「{}」", action.label()));
            }
        }
        if failed.is_empty() {
            Ok(registered)
        } else {
            for (action, _) in &registered {
                unsafe {
                    UnregisterHotKey(hwnd, action.id() as i32);
                }
            }
            Err(format!(
                "全局快捷键注册失败（可能被其它程序占用）：{}",
                failed.join("、")
            ))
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
                    let _ = sender.try_send(action);
                }
                0
            }
            WM_COMMAND_ENABLE => {
                let previous = ACTIVE.lock().map(|guard| guard.clone()).unwrap_or_default();
                let (failed, error) = if wparam != 0 {
                    let desired = DESIRED
                        .lock()
                        .map(|guard| guard.clone())
                        .unwrap_or_default();
                    match register_all(hwnd, &desired) {
                        Ok(active) => {
                            if let Ok(mut slot) = ACTIVE.lock() {
                                *slot = active;
                            }
                            (0, None)
                        }
                        Err(error) => {
                            let restored = register_all(hwnd, &previous).unwrap_or_default();
                            if let Ok(mut slot) = ACTIVE.lock() {
                                *slot = restored;
                            }
                            (1, Some(error))
                        }
                    }
                } else {
                    unregister_all(hwnd);
                    if let Ok(mut slot) = ACTIVE.lock() {
                        slot.clear();
                    }
                    (0, None)
                };
                if let Ok(mut slot) = LAST_ERROR.lock() {
                    *slot = error;
                }
                failed
            }
            WM_CLOSE => {
                unregister_all(hwnd);
                if let Ok(mut slot) = ACTIVE.lock() {
                    slot.clear();
                }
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

    pub fn start(
        enabled: bool,
        overrides: &HotkeyOverrides,
    ) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        if let Ok(mut guard) = SENDER.lock() {
            *guard = Some(sender);
        }
        let desired = super::active_bindings(overrides);
        if let Ok(mut guard) = DESIRED.lock() {
            *guard = desired.clone();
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
                    match register_all(hwnd, &desired) {
                        Ok(active) => {
                            if let Ok(mut slot) = ACTIVE.lock() {
                                *slot = active;
                            }
                        }
                        Err(error) => {
                            if let Ok(mut slot) = LAST_ERROR.lock() {
                                *slot = Some(error);
                            }
                        }
                    }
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

    /// 同步等待热键线程处理，使注册失败能返回给调用方并恢复旧绑定。
    pub fn apply(enabled: bool, overrides: &HotkeyOverrides) -> Result<(), String> {
        let desired = super::active_bindings(overrides);
        if let Ok(mut guard) = DESIRED.lock() {
            *guard = desired;
        }
        for _ in 0..100 {
            let hwnd = WINDOW.load(Ordering::SeqCst);
            if hwnd != 0 {
                let failed = unsafe {
                    SendMessageW(hwnd as HWND, WM_COMMAND_ENABLE, usize::from(enabled), 0)
                };
                return if failed == 0 {
                    Ok(())
                } else {
                    Err(LAST_ERROR
                        .lock()
                        .ok()
                        .and_then(|mut guard| guard.take())
                        .unwrap_or_else(|| "全局快捷键注册失败".into()))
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

    use super::{HotkeyAction, HotkeyCombo, HotkeyOverrides};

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

    fn binding_hotkey(combo: &HotkeyCombo) -> Option<HotKey> {
        let code = key_code(&combo.key)?;
        let mut modifiers = Modifiers::empty();
        if combo.control {
            modifiers |= Modifiers::CONTROL;
        }
        if combo.alt {
            modifiers |= Modifiers::ALT;
        }
        if combo.shift {
            modifiers |= Modifiers::SHIFT;
        }
        if combo.platform {
            modifiers |= Modifiers::SUPER;
        }
        let modifiers = (!modifiers.is_empty()).then_some(modifiers);
        Some(HotKey::new(modifiers, code))
    }

    fn register_bindings(
        manager: &GlobalHotKeyManager,
        bindings: &[(HotkeyAction, HotkeyCombo)],
    ) -> Result<Vec<(HotKey, HotkeyAction)>, String> {
        let mut active = Vec::new();
        for (action, combo) in bindings {
            let Some(hotkey) = binding_hotkey(combo) else {
                continue;
            };
            if let Err(error) = manager.register(hotkey.clone()) {
                for (hotkey, _) in active {
                    let _ = manager.unregister(hotkey);
                }
                return Err(format!(
                    "注册全局快捷键失败（可能被其它程序占用）：「{}」（{error}）",
                    action.label()
                ));
            }
            active.push((hotkey, *action));
        }
        Ok(active)
    }

    pub fn start(
        enabled: bool,
        overrides: &HotkeyOverrides,
    ) -> async_channel::Receiver<HotkeyAction> {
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
                            && let Some((_, action)) =
                                active.iter().find(|(hotkey, _)| hotkey.id() == event.id())
                        {
                            let _ = sender.try_send(*action);
                        }
                    }
                });
        });
        let _ = apply(enabled, overrides);
        receiver
    }

    pub fn apply(enabled: bool, overrides: &HotkeyOverrides) -> Result<(), String> {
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
        let bindings = super::active_bindings(overrides);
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
        let previous = std::mem::take(&mut *active);
        for (hotkey, _) in &previous {
            let _ = manager.unregister(hotkey.clone());
        }
        match register_bindings(&manager, &bindings) {
            Ok(registered) => {
                *active = registered;
                *slot = Some(manager);
                Ok(())
            }
            Err(error) => {
                // 恢复之前的有效绑定，设置页随后保持旧设置。
                let mut restored = Vec::new();
                for (hotkey, action) in previous {
                    if manager.register(hotkey.clone()).is_ok() {
                        restored.push((hotkey, action));
                    }
                }
                *active = restored;
                *slot = Some(manager);
                Err(error)
            }
        }
    }

    pub fn shutdown() {
        let _ = apply(false, &HotkeyOverrides::new());
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::{HotkeyAction, HotkeyOverrides};

    pub fn start(
        _enabled: bool,
        _overrides: &HotkeyOverrides,
    ) -> async_channel::Receiver<HotkeyAction> {
        let (sender, receiver) = async_channel::unbounded();
        std::mem::forget(sender);
        receiver
    }

    pub fn apply(enabled: bool, _overrides: &HotkeyOverrides) -> Result<(), String> {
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

    fn key(source: &str) -> Keystroke {
        Keystroke::parse_with_os(source, host_os()).unwrap()
    }

    const MAC: OperatingSystem = OperatingSystem::Mac;
    const WIN: OperatingSystem = OperatingSystem::Windows;
    const LINUX: OperatingSystem = OperatingSystem::Linux;

    /// 默认绑定与旧版一致，且彼此不冲突。
    #[test]
    fn defaults_keep_legacy_shortcuts_and_do_not_clash() {
        let overrides = HotkeyOverrides::new();
        let list = bindings(&overrides);
        assert_eq!(list.len(), HotkeyAction::ALL.len());
        let keys = |action: HotkeyAction| {
            list.iter()
                .find(|binding| binding.action == action)
                .unwrap()
                .keys
                .clone()
        };
        assert_eq!(
            keys(HotkeyAction::ToggleWindow).as_deref(),
            Some("ctrl-alt-shift-h")
        );
        assert_eq!(
            keys(HotkeyAction::ToggleKernel).as_deref(),
            Some("ctrl-alt-shift-p")
        );
        assert_eq!(
            keys(HotkeyAction::CycleMode).as_deref(),
            Some("ctrl-alt-shift-m")
        );
        assert_eq!(
            keys(HotkeyAction::TestAll).as_deref(),
            Some("ctrl-alt-shift-d")
        );
        assert_eq!(keys(HotkeyAction::ToggleTun), None);
        for (ix, binding) in list.iter().enumerate() {
            assert!(!binding.changed());
            if let Some(keys) = binding.keys.as_deref() {
                assert!(
                    conflicts(&list, ix, keys).is_empty(),
                    "{} clashes",
                    binding.action.key()
                );
            }
        }
    }

    /// 所有默认按键都能解析为可注册的组合。
    #[test]
    fn defaults_are_registrable() {
        let active = active_bindings(&HotkeyOverrides::new());
        assert_eq!(active.len(), 4);
        assert!(active.iter().all(|(_, combo)| !combo.key.is_empty()));
    }

    #[test]
    fn formats_key_caps_and_display() {
        assert_eq!(caps("ctrl-alt-shift-h", WIN), ["Ctrl", "Alt", "Shift", "H"]);
        assert_eq!(display("ctrl-alt-shift-h", WIN), "Ctrl+Alt+Shift+H");
        assert_eq!(display("ctrl-shift-h", LINUX), "Ctrl+Shift+H");
        assert_eq!(caps("win-shift-h", WIN), ["Shift", "Win", "H"]);
        assert_eq!(caps("super-shift-h", LINUX), ["Shift", "Super", "H"]);
        assert_eq!(display("f12", WIN), "F12");
        assert_eq!(display("cmd-shift-n", MAC), "⇧⌘N");
        assert_eq!(display("shift-cmd-n", MAC), "⇧⌘N");
        assert_eq!(display("cmd-alt-h", MAC), "⌥⌘H");
    }

    #[test]
    fn normalizes_spellings() {
        assert_eq!(
            normalize("ctrl-alt-shift-h").as_deref(),
            Some("ctrl-alt-shift-h")
        );
        assert_eq!(normalize("shift-ctrl-alt-h"), normalize("ctrl-alt-shift-h"));
        assert_eq!(normalize("win-shift-h"), normalize("super-shift-h"));
        assert_eq!(normalize(""), None);
        assert_eq!(normalize("ctrl-shift-space"), None);
        assert_eq!(normalize("ctrl-shift-f13"), None);
        assert_eq!(normalize("fn-f6"), None);
    }

    /// Shift 单独使用或没有修饰键的字母不会成为全局热键；功能键可单独使用。
    #[test]
    fn accepts_only_safe_keystrokes() {
        assert!(accepts(&key("ctrl-alt-shift-h")));
        assert!(accepts(&key("ctrl-shift-a")));
        assert!(accepts(&key("win-shift-a")));
        assert!(accepts(&key("f6")));
        assert!(accepts(&key("shift-f6")));
        assert!(accepts(&key("ctrl-f12")));
        assert!(!accepts(&key("shift-a")));
        assert!(!accepts(&key("a")));
        assert!(!accepts(&key("5")));
        assert!(!accepts(&key("shift")));
        assert!(!accepts(&key("ctrl-space")));
        assert!(!accepts(&key("ctrl-up")));
        assert!(!accepts(&key("fn-f6")));
    }

    #[test]
    fn detects_conflicts_and_ignores_unset_bindings() {
        let overrides = HotkeyOverrides::new();
        let list = bindings(&overrides);
        let ix = |action: HotkeyAction| {
            list.iter()
                .position(|binding| binding.action == action)
                .unwrap()
        };
        let actions = |found: Vec<usize>| -> Vec<HotkeyAction> {
            found.into_iter().map(|j| list[j].action).collect()
        };
        let toggle_window = ix(HotkeyAction::ToggleWindow);
        assert_eq!(
            actions(conflicts(&list, toggle_window, "ctrl-alt-shift-p")),
            [HotkeyAction::ToggleKernel]
        );
        assert!(conflicts(&list, toggle_window, "ctrl-alt-shift-h").is_empty());
        assert!(conflicts(&list, toggle_window, "ctrl-alt-k").is_empty());
        let mut overrides = overrides;
        set(&mut overrides, &list, HotkeyAction::ToggleKernel, None);
        let list = bindings(&overrides);
        assert!(conflicts(&list, toggle_window, "ctrl-alt-shift-p").is_empty());
    }

    #[test]
    fn overrides_apply_reset_and_fold_into_defaults() {
        let mut overrides = HotkeyOverrides::new();
        let list = bindings(&overrides);
        // 改绑：写入覆盖。
        set(
            &mut overrides,
            &list,
            HotkeyAction::ToggleWindow,
            Some("ctrl-alt-k".into()),
        );
        assert_eq!(overrides["toggle_window"], "ctrl-alt-k");
        let list = bindings(&overrides);
        let toggle_window = list
            .iter()
            .find(|binding| binding.action == HotkeyAction::ToggleWindow)
            .unwrap();
        assert_eq!(toggle_window.keys.as_deref(), Some("ctrl-alt-k"));
        assert!(toggle_window.changed());
        // 改回默认：删除覆盖。
        set(
            &mut overrides,
            &list,
            HotkeyAction::ToggleWindow,
            Some("ctrl-alt-shift-h".into()),
        );
        assert!(!overrides.contains_key("toggle_window"));
        // 取消默认已绑定的动作：记为空串。
        let list = bindings(&overrides);
        set(&mut overrides, &list, HotkeyAction::TestAll, None);
        assert_eq!(overrides["test_all"], "");
        assert_eq!(
            bindings(&overrides)
                .iter()
                .find(|binding| binding.action == HotkeyAction::TestAll)
                .unwrap()
                .keys,
            None
        );
        // 取消默认未绑定的动作：不产生覆盖。
        let list = bindings(&overrides);
        set(&mut overrides, &list, HotkeyAction::Exit, None);
        assert!(!overrides.contains_key("exit"));
        // 为默认未绑定的动作设置按键：写入覆盖。
        let list = bindings(&overrides);
        set(
            &mut overrides,
            &list,
            HotkeyAction::RuleMode,
            Some("ctrl-r".into()),
        );
        assert_eq!(overrides["rule_mode"], "ctrl-r");
    }

    #[test]
    fn sanitize_drops_invalid_and_redundant_overrides() {
        let mut overrides = HotkeyOverrides::new();
        overrides.insert("toggle_window".into(), "shift-a".into());
        overrides.insert("toggle_kernel".into(), "ctrl-space".into());
        overrides.insert("cycle_mode".into(), "ctrl-alt-k".into());
        overrides.insert("rule_mode".into(), String::new());
        overrides.insert("no_such_action".into(), "ctrl-alt-j".into());
        overrides.insert("test_all".into(), "ctrl-alt-shift-d".into());
        let clean = sanitize_overrides(&overrides);
        assert_eq!(clean.len(), 1);
        assert_eq!(
            clean.get("cycle_mode").map(String::as_str),
            Some("ctrl-alt-k")
        );
    }

    #[test]
    fn migrates_legacy_binding_list() {
        let legacy = serde_json::json!([
            {"action": "toggle_window", "control": true, "alt": true, "shift": true, "platform": false, "key": "H"},
            {"action": "toggle_kernel", "control": true, "alt": true, "shift": true, "platform": false, "key": ""},
            {"action": "cycle_mode", "control": true, "alt": true, "shift": true, "platform": false, "key": "M"},
            {"action": "rule_mode", "control": true, "alt": false, "shift": false, "platform": false, "key": "R"},
            {"action": "global_mode", "control": false, "alt": false, "shift": false, "platform": false, "key": ""},
            {"action": "direct_mode", "control": false, "alt": false, "shift": false, "platform": false, "key": ""},
            {"action": "toggle_tun", "control": false, "alt": false, "shift": false, "platform": false, "key": ""},
            {"action": "toggle_system_proxy", "control": false, "alt": false, "shift": false, "platform": false, "key": ""},
            {"action": "test_all", "control": true, "alt": true, "shift": true, "platform": false, "key": "D"},
            {"action": "update_profiles", "control": false, "alt": false, "shift": false, "platform": false, "key": ""},
            {"action": "exit", "control": false, "alt": false, "shift": true, "platform": false, "key": "X"}
        ]);
        let overrides = overrides_from_legacy(&legacy);
        // 与默认相同的不写覆盖。
        assert!(!overrides.contains_key("toggle_window"));
        assert!(!overrides.contains_key("cycle_mode"));
        assert!(!overrides.contains_key("test_all"));
        // 旧版默认绑定被清空：记录为空串。
        assert_eq!(overrides.get("toggle_kernel").map(String::as_str), Some(""));
        // 自定义绑定保留并规范化。
        assert_eq!(
            overrides.get("rule_mode").map(String::as_str),
            Some("ctrl-r")
        );
        // 旧版不安全的 Shift 单修饰绑定被丢弃。
        assert!(!overrides.contains_key("exit"));
        // 默认未绑定且旧版未绑定：不产生覆盖。
        assert!(!overrides.contains_key("global_mode"));
    }
}
