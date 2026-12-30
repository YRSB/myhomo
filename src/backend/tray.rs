
#[cfg(not(any(windows, target_os = "linux")))]
use gpui_kit::Window;

use std::sync::{LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    pub kernel_running: bool,
    pub kernel_starting: bool,
    pub mode: String,
    pub system_proxy: bool,
    pub tun: bool,
    pub window_hidden: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            kernel_running: false,
            kernel_starting: false,
            mode: "rule".into(),
            system_proxy: false,
            tun: false,
            window_hidden: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Hide,
    ToggleWindow,
    ToggleKernel,
    RestartKernel,
    SetMode(&'static str),
    ToggleSystemProxy,
    ToggleTun,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuItem {
    Action {
        event: TrayEvent,
        label: String,
        checked: bool,
        enabled: bool,
    },
    Submenu {
        label: String,
        items: Vec<TrayMenuItem>,
    },
    Separator,
}

fn action(event: TrayEvent, label: &str, checked: bool, enabled: bool) -> TrayMenuItem {
    TrayMenuItem::Action {
        event,
        label: label.to_string(),
        checked,
        enabled,
    }
}

pub fn menu_items(state: &TrayState) -> Vec<TrayMenuItem> {
    let kernel_label = if state.kernel_starting {
        "正在启动内核…"
    } else if state.kernel_running {
        "停止内核"
    } else {
        "启动内核"
    };
    let modes: Vec<TrayMenuItem> = crate::app::MODES
        .iter()
        .map(|&(id, label, _)| {
            action(
                TrayEvent::SetMode(id),
                label,
                state.mode == id,
                state.kernel_running,
            )
        })
        .collect();
    vec![
        action(TrayEvent::Show, "显示主窗口", false, true),
        action(TrayEvent::Hide, "隐藏到托盘", false, !state.window_hidden),
        TrayMenuItem::Separator,
        action(
            TrayEvent::ToggleKernel,
            kernel_label,
            false,
            !state.kernel_starting,
        ),
        action(
            TrayEvent::RestartKernel,
            "重启内核",
            false,
            state.kernel_running && !state.kernel_starting,
        ),
        TrayMenuItem::Separator,
        TrayMenuItem::Submenu {
            label: "出站模式".into(),
            items: modes,
        },
        action(
            TrayEvent::ToggleSystemProxy,
            "系统代理",
            state.system_proxy,
            state.kernel_running,
        ),
        action(
            TrayEvent::ToggleTun,
            "TUN 模式",
            state.tun,
            state.kernel_running,
        ),
        TrayMenuItem::Separator,
        action(TrayEvent::Quit, "退出", false, true),
    ]
}

pub fn tooltip(state: &TrayState) -> String {
    if state.kernel_starting {
        "myhomo · 正在启动内核".into()
    } else if state.kernel_running {
        format!(
            "myhomo · 内核运行中 · {}模式",
            crate::app::mode_label(&state.mode)
        )
    } else {
        "myhomo · 内核未运行".into()
    }
}

static SHARED: LazyLock<Mutex<TrayState>> = LazyLock::new(|| Mutex::new(TrayState::default()));

pub fn state() -> TrayState {
    SHARED
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

pub fn set_state(next: TrayState) {
    let Ok(mut guard) = SHARED.lock() else {
        return;
    };
    if *guard == next {
        return;
    }
    *guard = next;
    drop(guard);
    #[cfg(windows)]
    imp::refresh();
    #[cfg(target_os = "linux")]
    linux_imp::refresh();
}

/// 窗口隐藏时向用户反馈热键动作结果；Windows 使用托盘气泡通知，其他平台暂不显示。
pub fn notify(message: &str) {
    #[cfg(windows)]
    imp::notify(message);
    #[cfg(not(windows))]
    let _ = message;
}

#[cfg(target_os = "linux")]
static EVENTS: LazyLock<Mutex<Option<async_channel::Sender<TrayEvent>>>> =
    LazyLock::new(|| Mutex::new(None));

/// 由单实例 IPC 触发显示主窗口；托盘尚未就绪时忽略。
#[cfg(target_os = "linux")]
pub fn request_show_from_ipc() {
    if let Ok(guard) = EVENTS.lock()
        && let Some(sender) = guard.as_ref()
    {
        let _ = sender.try_send(TrayEvent::Show);
    }
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
mod icon {
    pub(super) const SIZE: usize = 32;

    pub(super) struct Pixel {
        pub red: f32,
        pub green: f32,
        pub blue: f32,
        pub alpha: f32,
    }

    pub(super) fn rasterize(running: bool) -> Vec<Pixel> {
        let (top, bottom) = if running {
            (
                (0x67 as f32, 0x50 as f32, 0xA4 as f32),
                (0x4F as f32, 0x37 as f32, 0x8B as f32),
            )
        } else {
            (
                (0x9E as f32, 0xA2 as f32, 0xA8 as f32),
                (0x6E as f32, 0x72 as f32, 0x78 as f32),
            )
        };
        const BOUNDS_LEFT: f32 = 2.0;
        const BOUNDS_TOP: f32 = 2.0;
        const BOUNDS_RIGHT: f32 = 30.0;
        const BOUNDS_BOTTOM: f32 = 30.0;
        const CORNER_RADIUS: f32 = 7.0;
        const STROKE_RADIUS: f32 = 1.65;
        const STROKES: [(f32, f32, f32, f32); 7] = [
            (8.5, 13.0, 8.5, 21.0),
            (8.5, 13.0, 12.0, 10.8),
            (12.0, 10.8, 15.5, 13.0),
            (15.5, 13.0, 15.5, 21.0),
            (15.5, 13.0, 19.5, 10.8),
            (19.5, 10.8, 23.5, 13.0),
            (23.5, 13.0, 23.5, 21.0),
        ];
        const SAMPLES: i32 = 4;

        let mut pixels = Vec::with_capacity(SIZE * SIZE);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let mut inside = 0;
                let mut glyph = 0;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let sample_x = x as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                        let sample_y = y as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                        if !inside_rounded_rect(
                            sample_x,
                            sample_y,
                            BOUNDS_LEFT,
                            BOUNDS_TOP,
                            BOUNDS_RIGHT,
                            BOUNDS_BOTTOM,
                            CORNER_RADIUS,
                        ) {
                            continue;
                        }
                        inside += 1;
                        if STROKES.iter().any(|&(ax, ay, bx, by)| {
                            segment_distance(sample_x, sample_y, ax, ay, bx, by) <= STROKE_RADIUS
                        }) {
                            glyph += 1;
                        }
                    }
                }
                let total = (SAMPLES * SAMPLES) as f32;
                let alpha = inside as f32 / total;
                let glyph_alpha = glyph as f32 / total;
                let t = (y as f32 / (SIZE - 1) as f32).clamp(0.0, 1.0);
                let mut red = top.0 + (bottom.0 - top.0) * t;
                let mut green = top.1 + (bottom.1 - top.1) * t;
                let mut blue = top.2 + (bottom.2 - top.2) * t;
                if glyph_alpha > 0.0 {
                    red += (255.0 - red) * glyph_alpha;
                    green += (255.0 - green) * glyph_alpha;
                    blue += (255.0 - blue) * glyph_alpha;
                }
                pixels.push(Pixel {
                    red,
                    green,
                    blue,
                    alpha,
                });
            }
        }
        pixels
    }

    fn inside_rounded_rect(
        x: f32,
        y: f32,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        radius: f32,
    ) -> bool {
        let half_width = (right - left) / 2.0;
        let half_height = (bottom - top) / 2.0;
        let center_x = (left + right) / 2.0;
        let center_y = (top + bottom) / 2.0;
        let qx = (x - center_x).abs() - (half_width - radius);
        let qy = (y - center_y).abs() - (half_height - radius);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) <= radius
    }

    fn segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
        let dx = bx - ax;
        let dy = by - ay;
        let length_squared = dx * dx + dy * dy;
        let t = if length_squared <= f32::EPSILON {
            0.0
        } else {
            (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0)
        };
        let closest_x = ax + dx * t;
        let closest_y = ay + dy * t;
        ((px - closest_x).powi(2) + (py - closest_y).powi(2)).sqrt()
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::slice;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{LazyLock, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use gpui_kit::Window;
    use super::super::win_util::wide;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
                EnumWindows, GetClassNameW, GetCursorPos, GetMessageW, GetWindowPlacement, HMENU,
                ICONINFO, IDI_APPLICATION,
                IsIconic, IsWindowVisible, LoadIconW, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
                MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
                RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWMAXIMIZED,
                SetForegroundWindow, SetMenuDefaultItem, ShowWindow, TPM_BOTTOMALIGN,
                TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, UnregisterClassW,
                WINDOWPLACEMENT, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
                WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_OVERLAPPED,
                WPF_RESTORETOMAXIMIZED, HICON,
            },
        },
    };

    use super::{TrayEvent, TrayMenuItem};

    const TRAY_ICON_ID: u32 = 1;
    const WM_TRAY: u32 = WM_APP + 1;
    const WM_TRAY_SHUTDOWN: u32 = WM_APP + 2;
    const WM_TRAY_REFRESH: u32 = WM_APP + 3;
    const WM_TRAY_ACTIVATE: u32 = WM_APP + 4;
    const WM_TRAY_NOTIFY: u32 = WM_APP + 5;

    impl TrayEvent {
        fn menu_id(self) -> u16 {
            match self {
                TrayEvent::Show => 1,
                TrayEvent::Hide => 2,
                TrayEvent::ToggleKernel => 3,
                TrayEvent::RestartKernel => 4,
                TrayEvent::SetMode("rule") => 5,
                TrayEvent::SetMode("global") => 6,
                TrayEvent::SetMode("direct") => 7,
                TrayEvent::SetMode(_) | TrayEvent::ToggleWindow => 0,
                TrayEvent::ToggleSystemProxy => 8,
                TrayEvent::ToggleTun => 9,
                TrayEvent::Quit => 10,
            }
        }

        fn from_menu_id(id: u16) -> Option<TrayEvent> {
            match id {
                1 => Some(TrayEvent::Show),
                2 => Some(TrayEvent::Hide),
                3 => Some(TrayEvent::ToggleKernel),
                4 => Some(TrayEvent::RestartKernel),
                5 => Some(TrayEvent::SetMode("rule")),
                6 => Some(TrayEvent::SetMode("global")),
                7 => Some(TrayEvent::SetMode("direct")),
                8 => Some(TrayEvent::ToggleSystemProxy),
                9 => Some(TrayEvent::ToggleTun),
                10 => Some(TrayEvent::Quit),
                _ => None,
            }
        }
    }

    struct TrayWindowState {
        events: async_channel::Sender<TrayEvent>,
        taskbar_created: u32,
        stopped_icon: HICON,
        stopped_owns_icon: bool,
        running_icon: HICON,
        running_owns_icon: bool,
    }

    impl TrayWindowState {
        fn icon(&self, running: bool) -> HICON {
            if running {
                self.running_icon
            } else {
                self.stopped_icon
            }
        }
    }

    thread_local! {
        static STATE: RefCell<Option<TrayWindowState>> = const { RefCell::new(None) };
        static SUPPRESS_CLICK: Cell<bool> = const { Cell::new(false) };
    }

    struct TrayRuntime {
        hwnd: isize,
        thread: Option<JoinHandle<()>>,
    }

    static RUNTIME: Mutex<Option<TrayRuntime>> = Mutex::new(None);
    static NOTIFICATIONS: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));

    /// 把主窗口隐藏到托盘；关闭流程使用，不改变窗口的最大化/还原状态。
    pub fn hide_window(window: &Window) {
        let hwnd = crate::backend::window::hwnd(window);
        if hwnd == 0 {
            return;
        }
        unsafe { ShowWindow(hwnd as HWND, SW_HIDE) };
    }

    /// 从托盘恢复并激活主窗口；普通最小化到任务栏的窗口也会恢复。
    pub fn show_window(window: &Window) {
        let hwnd = crate::backend::window::hwnd(window);
        if hwnd == 0 {
            return;
        }
        let hwnd = hwnd as HWND;
        unsafe {
            if IsIconic(hwnd) != 0 {
                let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
                placement.length = size_of::<WINDOWPLACEMENT>() as u32;
                let to_maximize = GetWindowPlacement(hwnd, &mut placement) != 0
                    && placement.flags & WPF_RESTORETOMAXIMIZED != 0;
                ShowWindow(hwnd, if to_maximize { SW_SHOWMAXIMIZED } else { SW_RESTORE });
            } else if IsWindowVisible(hwnd) == 0 {
                ShowWindow(hwnd, SW_SHOW);
            }
            SetForegroundWindow(hwnd);
        }
    }

    /// 向已有实例的托盘窗口投递激活消息，唤起其主窗口。
    pub fn activate_existing() -> bool {
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> i32 {
            let found = unsafe { &mut *(lparam as *mut bool) };
            let mut buffer = [0u16; 64];
            let length = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
            if length > 0 {
                let name = String::from_utf16_lossy(&buffer[..length as usize]);
                if name.starts_with("myhomo-tray-") {
                    unsafe { PostMessageW(hwnd, WM_TRAY_ACTIVATE, 0, 0) };
                    *found = true;
                    return 0;
                }
            }
            1
        }

        let mut found = false;
        unsafe {
            EnumWindows(Some(callback), &mut found as *mut bool as LPARAM);
        }
        found
    }

    /// 状态变化后投递刷新消息；托盘线程未启动时忽略。
    pub fn refresh() {
        let hwnd = RUNTIME
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|runtime| runtime.hwnd));
        if let Some(hwnd) = hwnd {
            unsafe { PostMessageW(hwnd as HWND, WM_TRAY_REFRESH, 0, 0) };
        }
    }

    /// 向托盘图标发送气泡通知；托盘未启动时忽略。
    pub fn notify(message: &str) {
        let hwnd = RUNTIME
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|runtime| runtime.hwnd));
        let Some(hwnd) = hwnd else {
            return;
        };
        if let Ok(mut queue) = NOTIFICATIONS.lock() {
            queue.push(message.to_string());
        }
        unsafe { PostMessageW(hwnd as HWND, WM_TRAY_NOTIFY, 0, 0) };
    }

    /// 启动托盘图标线程，返回接收托盘操作的通道。
    pub fn start() -> async_channel::Receiver<TrayEvent> {
        let (events, rx) = async_channel::unbounded();
        let (ready_tx, ready_rx) = mpsc::channel::<Option<isize>>();
        let spawned = thread::Builder::new()
            .name("myhomo-tray".into())
            .spawn(move || run_tray(events, ready_tx));
        if let Ok(join) = spawned {
            match ready_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(Some(hwnd)) => {
                    if let Ok(mut slot) = RUNTIME.lock() {
                        if slot.is_none() {
                            *slot = Some(TrayRuntime {
                                hwnd,
                                thread: Some(join),
                            });
                        }
                    }
                }
                _ => {
                }
            }
        }
        rx
    }

    /// 移除托盘图标并结束托盘线程；可重复调用。
    pub fn shutdown() {
        let runtime = RUNTIME.lock().ok().and_then(|mut slot| slot.take());
        let Some(mut runtime) = runtime else {
            return;
        };
        unsafe { PostMessageW(runtime.hwnd as HWND, WM_TRAY_SHUTDOWN, 0, 0) };
        if let Some(thread) = runtime.thread.take() {
            let _ = thread.join();
        }
    }

    fn run_tray(events: async_channel::Sender<TrayEvent>, ready: Sender<Option<isize>>) {
        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name_string = format!("myhomo-tray-{}", std::process::id());
            let class_name = wide(&class_name_string);
            let taskbar_created_text = wide("TaskbarCreated");
            let taskbar_created = RegisterWindowMessageW(taskbar_created_text.as_ptr());
            let (stopped_icon, stopped_owns_icon) = create_icon(false);
            if stopped_icon.is_null() {
                let _ = ready.send(None);
                return;
            }
            let (running_icon, running_owns_icon) = create_icon(true);
            if running_icon.is_null() {
                if stopped_owns_icon {
                    DestroyIcon(stopped_icon);
                }
                let _ = ready.send(None);
                return;
            }
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(TrayWindowState {
                    events,
                    taskbar_created,
                    stopped_icon,
                    stopped_owns_icon,
                    running_icon,
                    running_owns_icon,
                });
            });

            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: stopped_icon,
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: stopped_icon,
            };
            if RegisterClassExW(&wc) == 0 {
                clear_state();
                let _ = ready.send(None);
                return;
            }
            let title = wide("myhomo");
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                UnregisterClassW(class_name.as_ptr(), hinstance);
                clear_state();
                let _ = ready.send(None);
                return;
            }
            if !add_icon(hwnd) {
                DestroyWindow(hwnd);
                UnregisterClassW(class_name.as_ptr(), hinstance);
                clear_state();
                let _ = ready.send(None);
                return;
            }
            let _ = ready.send(Some(hwnd as isize));

            let mut msg: MSG = std::mem::zeroed();
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                if result <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            remove_icon(hwnd);
            UnregisterClassW(class_name.as_ptr(), hinstance);
            clear_state();
        }
    }

    fn clear_state() {
        let state = STATE.with(|cell| cell.borrow_mut().take());
        if let Some(state) = state {
            if state.stopped_owns_icon {
                unsafe { DestroyIcon(state.stopped_icon) };
            }
            if state.running_owns_icon {
                unsafe { DestroyIcon(state.running_icon) };
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let taskbar_created = STATE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map_or(0, |state| state.taskbar_created)
        });
        match msg {
            WM_TRAY => {
                let event = (lparam as u32) & 0xffff;
                match event {
                    WM_LBUTTONUP => {
                        if !SUPPRESS_CLICK.with(|flag| flag.replace(false)) {
                            send_event(TrayEvent::ToggleWindow);
                        }
                    }
                    WM_LBUTTONDBLCLK => SUPPRESS_CLICK.with(|flag| flag.set(true)),
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                if let Some(event) = TrayEvent::from_menu_id((wparam & 0xffff) as u16) {
                    send_event(event);
                }
                0
            }
            WM_TRAY_REFRESH => {
                refresh_icon(hwnd);
                0
            }
            WM_TRAY_ACTIVATE => {
                send_event(TrayEvent::Show);
                0
            }
            WM_TRAY_NOTIFY => {
                show_notifications(hwnd);
                0
            }
            WM_TRAY_SHUTDOWN => {
                remove_icon(hwnd);
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                remove_icon(hwnd);
                unsafe { PostQuitMessage(0) };
                0
            }
            _ if taskbar_created != 0 && msg == taskbar_created => {
                add_icon(hwnd);
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn send_event(event: TrayEvent) {
        STATE.with(|cell| {
            if let Some(state) = cell.borrow().as_ref() {
                let _ = state.events.try_send(event);
            }
        });
    }

    fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid
    }

    fn show_notifications(hwnd: HWND) {
        let messages = NOTIFICATIONS
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        for message in messages {
            let mut nid = notify_data(hwnd);
            nid.uFlags = NIF_INFO;
            nid.dwInfoFlags = NIIF_INFO;
            fill_wide(&mut nid.szInfoTitle, "myhomo");
            fill_wide(&mut nid.szInfo, &message);
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        }
    }

    fn add_icon(hwnd: HWND) -> bool {
        let current = super::state();
        let Some(icon) = STATE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|state| state.icon(current.kernel_running))
        }) else {
            return false;
        };
        if icon.is_null() {
            return false;
        }
        let mut nid = notify_data(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        fill_wide(&mut nid.szTip, &super::tooltip(&current));
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
    }

    fn refresh_icon(hwnd: HWND) {
        let current = super::state();
        let Some(icon) = STATE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|state| state.icon(current.kernel_running))
        }) else {
            return;
        };
        if icon.is_null() {
            return;
        }
        let mut nid = notify_data(hwnd);
        nid.uFlags = NIF_ICON | NIF_TIP;
        nid.hIcon = icon;
        fill_wide(&mut nid.szTip, &super::tooltip(&current));
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    fn remove_icon(hwnd: HWND) {
        let nid = notify_data(hwnd);
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }

    fn show_menu(hwnd: HWND) {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let items = super::menu_items(&super::state());
        unsafe {
            build_menu(menu, &items);
            SetMenuDefaultItem(menu, TrayEvent::Show.menu_id() as u32, 0);
        }
        let mut cursor = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut cursor);
            SetForegroundWindow(hwnd);
        }
        // 菜单项选择通过 WM_COMMAND 送回本窗口过程（与系统托盘菜单一致）。
        unsafe {
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                cursor.x,
                cursor.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
    }

    fn build_menu(menu: HMENU, items: &[TrayMenuItem]) {
        for item in items {
            match item {
                TrayMenuItem::Action {
                    event,
                    label,
                    checked,
                    enabled,
                } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    let text = wide(label);
                    unsafe { AppendMenuW(menu, flags, event.menu_id() as usize, text.as_ptr()) };
                }
                TrayMenuItem::Submenu { label, items } => {
                    let submenu = unsafe { CreatePopupMenu() };
                    if submenu.is_null() {
                        continue;
                    }
                    build_menu(submenu, items);
                    let text = wide(label);
                    // MF_POPUP 条目由父菜单负责销毁。
                    unsafe { AppendMenuW(menu, MF_POPUP, submenu as usize, text.as_ptr()) };
                }
                TrayMenuItem::Separator => {
                    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, null()) };
                }
            }
        }
    }

    fn fill_wide(destination: &mut [u16], text: &str) {
        destination.fill(0);
        for (slot, unit) in destination.iter_mut().zip(text.encode_utf16()) {
            *slot = unit;
        }
    }

    /// 生成 32×32 的品牌托盘图标；失败时退回系统应用图标。
    fn create_icon(running: bool) -> (HICON, bool) {
        if let Some(icon) = brand_icon(running) {
            return (icon, true);
        }
        let fallback = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        (fallback, false)
    }

    fn brand_icon(running: bool) -> Option<HICON> {
        const SIZE: i32 = super::icon::SIZE as i32;
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = SIZE;
        bmi.bmiHeader.biHeight = -SIZE;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = null_mut();
        let color = unsafe {
            CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        };
        if color.is_null() || bits.is_null() {
            return None;
        }
        let pixels =
            unsafe { slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize) };
        paint_icon(pixels, running);
        let mask = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, null()) };
        if mask.is_null() {
            unsafe { DeleteObject(color) };
            return None;
        }
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = unsafe { CreateIconIndirect(&info) };
        unsafe {
            DeleteObject(color);
            DeleteObject(mask);
        }
        (!icon.is_null()).then_some(icon)
    }

    fn paint_icon(pixels: &mut [u8], running: bool) {
        for (pixel, icon) in pixels.chunks_exact_mut(4).zip(super::icon::rasterize(running)) {
            pixel[0] = (icon.blue * icon.alpha).round() as u8;
            pixel[1] = (icon.green * icon.alpha).round() as u8;
            pixel[2] = (icon.red * icon.alpha).round() as u8;
            pixel[3] = (icon.alpha * 255.0).round() as u8;
        }
    }

}

#[cfg(windows)]
pub use imp::{activate_existing, hide_window, show_window, shutdown, start};

#[cfg(windows)]
pub fn can_hide_to_tray() -> bool {
    true
}

#[cfg(windows)]
pub fn hide_blocked_hint() -> Option<&'static str> {
    None
}

#[cfg(target_os = "linux")]
mod linux_imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{LazyLock, Mutex};

    use gpui_kit::Window;
    use ksni::blocking::{Handle, TrayMethods};
    use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};

    use super::TrayEvent;

    struct MyTray {
        events: async_channel::Sender<TrayEvent>,
    }

    impl ksni::Tray for MyTray {
        fn id(&self) -> String {
            "myhomo".into()
        }

        fn title(&self) -> String {
            "myhomo".into()
        }

        fn status(&self) -> ksni::Status {
            ksni::Status::Active
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![brand_icon(super::state().kernel_running)]
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: super::tooltip(&super::state()),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            let _ = self.events.try_send(TrayEvent::ToggleWindow);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            convert_menu(super::menu_items(&super::state()))
        }
    }

    fn convert_menu(items: Vec<super::TrayMenuItem>) -> Vec<MenuItem<MyTray>> {
        items
            .into_iter()
            .map(|item| match item {
                super::TrayMenuItem::Action {
                    event,
                    label,
                    checked,
                    enabled,
                } => {
                    let activate: Box<dyn Fn(&mut MyTray) + Send> =
                        Box::new(move |tray: &mut MyTray| {
                            let _ = tray.events.try_send(event);
                        });
                    if is_checkable(event) {
                        CheckmarkItem {
                            label,
                            enabled,
                            checked,
                            activate,
                            ..Default::default()
                        }
                        .into()
                    } else {
                        StandardItem {
                            label,
                            enabled,
                            activate,
                            ..Default::default()
                        }
                        .into()
                    }
                }
                super::TrayMenuItem::Submenu { label, items } => SubMenu {
                    label,
                    enabled: true,
                    submenu: convert_menu(items),
                    ..Default::default()
                }
                .into(),
                super::TrayMenuItem::Separator => MenuItem::Separator,
            })
            .collect()
    }

    /// 只有开关与模式项在 Linux 菜单里显示勾选框；命令项保持普通菜单项。
    fn is_checkable(event: TrayEvent) -> bool {
        matches!(
            event,
            TrayEvent::SetMode(_) | TrayEvent::ToggleSystemProxy | TrayEvent::ToggleTun
        )
    }

    static TRAY: LazyLock<Mutex<Option<Handle<MyTray>>>> = LazyLock::new(|| Mutex::new(None));
    static HIDDEN: AtomicBool = AtomicBool::new(false);

    pub fn start() -> async_channel::Receiver<TrayEvent> {
        let (sender, receiver) = async_channel::unbounded();
        if let Ok(mut slot) = super::EVENTS.lock() {
            *slot = Some(sender.clone());
        }
        let tray = MyTray { events: sender };
        match tray.spawn() {
            Ok(handle) => {
                if let Ok(mut slot) = TRAY.lock() {
                    *slot = Some(handle);
                }
            }
            Err(error) => {
                eprintln!("myhomo: 无法创建系统托盘（{error}），关闭按钮将直接退出");
            }
        }
        receiver
    }

    fn is_available() -> bool {
        TRAY.lock().map(|slot| slot.is_some()).unwrap_or(false)
    }

    pub fn can_hide_to_tray() -> bool {
        is_available()
    }

    pub fn hide_blocked_hint() -> Option<&'static str> {
        if !is_available() {
            Some("当前桌面未提供系统托盘，关闭按钮将直接退出")
        } else {
            None
        }
    }

    pub fn hide_window(window: &Window) {
        HIDDEN.store(true, Ordering::SeqCst);
        #[cfg(target_os = "linux")]
        gpui_platform_linux::begin_tray_hide();
        window.minimize_window();
        #[cfg(target_os = "linux")]
        gpui_platform_linux::end_tray_hide();
    }

    pub fn show_window(window: &Window) {
        HIDDEN.store(false, Ordering::SeqCst);
        window.activate_window();
    }

    pub fn is_hidden() -> bool {
        HIDDEN.load(Ordering::SeqCst)
    }

    pub fn shutdown() {
        let handle = TRAY.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = handle {
            handle.shutdown().wait();
        }
    }

    /// 状态变化后让 ksni 重发图标、悬停提示与菜单属性。
    pub fn refresh() {
        if let Ok(slot) = TRAY.lock() {
            if let Some(handle) = slot.as_ref() {
                let _ = handle.update(|_| ());
            }
        }
    }

    fn brand_icon(running: bool) -> ksni::Icon {
        const SIZE: i32 = super::icon::SIZE as i32;
        let mut data = vec![0u8; (SIZE * SIZE * 4) as usize];
        for (pixel, icon) in data.chunks_exact_mut(4).zip(super::icon::rasterize(running)) {
            pixel[0] = (icon.alpha * 255.0).round() as u8;
            pixel[1] = icon.red.round() as u8;
            pixel[2] = icon.green.round() as u8;
            pixel[3] = icon.blue.round() as u8;
        }
        ksni::Icon {
            width: SIZE,
            height: SIZE,
            data,
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux_imp::{
    can_hide_to_tray, hide_blocked_hint, hide_window, is_hidden as is_hidden_to_tray, shutdown,
    show_window, start,
};

/// 窗口是否由应用主动隐藏到托盘；Windows 与其他平台用窗口可见性或最小化状态判断。
#[cfg(not(target_os = "linux"))]
pub fn is_hidden_to_tray() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn hide_window(_window: &Window) {}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn show_window(_window: &Window) {}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn start() -> async_channel::Receiver<TrayEvent> {
    let (_events, rx) = async_channel::unbounded();
    rx
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn shutdown() {}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn can_hide_to_tray() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn hide_blocked_hint() -> Option<&'static str> {
    Some("当前平台不支持关闭到托盘")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_action<'a>(items: &'a [TrayMenuItem], label: &str) -> &'a TrayMenuItem {
        items
            .iter()
            .find(|item| matches!(item, TrayMenuItem::Action { label: l, .. } if l == label))
            .unwrap_or_else(|| panic!("缺少菜单项：{label}"))
    }

    fn mode_items(items: &[TrayMenuItem]) -> &[TrayMenuItem] {
        items
            .iter()
            .find_map(|item| match item {
                TrayMenuItem::Submenu { label, items } if label == "出站模式" => {
                    Some(items.as_slice())
                }
                _ => None,
            })
            .expect("缺少出站模式子菜单")
    }

    #[test]
    fn stopped_menu_disables_kernel_only_actions() {
        let state = TrayState::default();
        let items = menu_items(&state);
        assert_eq!(
            find_action(&items, "启动内核"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleKernel,
                label: "启动内核".into(),
                checked: false,
                enabled: true,
            }
        );
        assert_eq!(
            find_action(&items, "重启内核"),
            &TrayMenuItem::Action {
                event: TrayEvent::RestartKernel,
                label: "重启内核".into(),
                checked: false,
                enabled: false,
            }
        );
        for (id, label, _) in crate::app::MODES {
            assert_eq!(
                find_action(mode_items(&items), label),
                &TrayMenuItem::Action {
                    event: TrayEvent::SetMode(id),
                    label: label.into(),
                    checked: id == "rule",
                    enabled: false,
                }
            );
        }
        assert_eq!(
            find_action(&items, "系统代理"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleSystemProxy,
                label: "系统代理".into(),
                checked: false,
                enabled: false,
            }
        );
        assert_eq!(
            find_action(&items, "TUN 模式"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleTun,
                label: "TUN 模式".into(),
                checked: false,
                enabled: false,
            }
        );
        assert_eq!(
            find_action(&items, "隐藏到托盘"),
            &TrayMenuItem::Action {
                event: TrayEvent::Hide,
                label: "隐藏到托盘".into(),
                checked: false,
                enabled: true,
            }
        );
        assert_eq!(
            find_action(&items, "显示主窗口"),
            &TrayMenuItem::Action {
                event: TrayEvent::Show,
                label: "显示主窗口".into(),
                checked: false,
                enabled: true,
            }
        );
    }

    #[test]
    fn starting_menu_shows_progress_and_blocks_kernel_controls() {
        let state = TrayState {
            kernel_starting: true,
            window_hidden: true,
            ..Default::default()
        };
        let items = menu_items(&state);
        assert_eq!(
            find_action(&items, "正在启动内核…"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleKernel,
                label: "正在启动内核…".into(),
                checked: false,
                enabled: false,
            }
        );
        assert_eq!(
            find_action(&items, "重启内核"),
            &TrayMenuItem::Action {
                event: TrayEvent::RestartKernel,
                label: "重启内核".into(),
                checked: false,
                enabled: false,
            }
        );
        assert_eq!(
            find_action(&items, "隐藏到托盘"),
            &TrayMenuItem::Action {
                event: TrayEvent::Hide,
                label: "隐藏到托盘".into(),
                checked: false,
                enabled: false,
            }
        );
        assert_eq!(
            find_action(&items, "显示主窗口"),
            &TrayMenuItem::Action {
                event: TrayEvent::Show,
                label: "显示主窗口".into(),
                checked: false,
                enabled: true,
            }
        );
    }

    #[test]
    fn running_menu_reflects_mode_and_toggles() {
        let state = TrayState {
            kernel_running: true,
            mode: "global".into(),
            system_proxy: true,
            tun: true,
            ..Default::default()
        };
        let items = menu_items(&state);
        assert_eq!(
            find_action(&items, "停止内核"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleKernel,
                label: "停止内核".into(),
                checked: false,
                enabled: true,
            }
        );
        assert_eq!(
            find_action(&items, "重启内核"),
            &TrayMenuItem::Action {
                event: TrayEvent::RestartKernel,
                label: "重启内核".into(),
                checked: false,
                enabled: true,
            }
        );
        for (id, label, _) in crate::app::MODES {
            assert_eq!(
                find_action(mode_items(&items), label),
                &TrayMenuItem::Action {
                    event: TrayEvent::SetMode(id),
                    label: label.into(),
                    checked: id == "global",
                    enabled: true,
                }
            );
        }
        assert_eq!(
            find_action(&items, "系统代理"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleSystemProxy,
                label: "系统代理".into(),
                checked: true,
                enabled: true,
            }
        );
        assert_eq!(
            find_action(&items, "TUN 模式"),
            &TrayMenuItem::Action {
                event: TrayEvent::ToggleTun,
                label: "TUN 模式".into(),
                checked: true,
                enabled: true,
            }
        );
    }

    #[test]
    fn tooltip_reports_kernel_phase_and_mode() {
        let stopped = TrayState::default();
        assert_eq!(tooltip(&stopped), "myhomo · 内核未运行");

        let starting = TrayState {
            kernel_starting: true,
            kernel_running: true,
            ..stopped.clone()
        };
        assert_eq!(tooltip(&starting), "myhomo · 正在启动内核");

        let running = TrayState {
            kernel_running: true,
            mode: "direct".into(),
            ..stopped
        };
        assert_eq!(tooltip(&running), "myhomo · 内核运行中 · 直连模式");
    }

    #[test]
    fn icon_palette_distinguishes_running_from_stopped() {
        let stopped = icon::rasterize(false);
        let running = icon::rasterize(true);
        let mut visible = 0usize;
        let mut changed = 0usize;
        for (stopped, running) in stopped.iter().zip(running.iter()) {
            if stopped.alpha <= 0.0 && running.alpha <= 0.0 {
                continue;
            }
            visible += 1;
            if (stopped.red - running.red).abs() > 1.0
                || (stopped.green - running.green).abs() > 1.0
                || (stopped.blue - running.blue).abs() > 1.0
            {
                changed += 1;
            }
        }
        assert!(visible > 0, "图标应有可见像素");
        assert!(
            changed * 2 > visible,
            "运行与停止态图标配色应明显不同（{changed}/{visible}）"
        );
    }
}
