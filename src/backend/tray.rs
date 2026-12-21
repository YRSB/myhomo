//! Windows 系统托盘：关闭主窗口时隐藏到托盘，最小化保持普通最小化。
//!
//! 这里在独立线程上创建隐藏的消息窗口与通知区图标，右键菜单提供“显示主窗口”
//! 与“退出”，左键点击恢复主窗口。关闭时隐藏而非销毁由主窗口的关闭回调处理。
//! 托盘线程只负责系统窗口与菜单，通过通道把操作送回 GPUI。

#[cfg(not(any(windows, target_os = "linux")))]
use gpui_kit::Window;

/// 托盘向应用主线程发送的操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// 显示并激活主窗口。
    Show,
    /// 正常退出应用。
    Quit,
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::slice;
    use std::sync::mpsc::{self, Sender};
    use std::sync::Mutex;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
                GetCursorPos, GetMessageW, GetWindowPlacement, ICONINFO, IDI_APPLICATION, IsIconic,
                IsWindowVisible, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
                PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE,
                SW_SHOW, SW_SHOWMAXIMIZED, SetForegroundWindow, SetMenuDefaultItem,
                ShowWindowAsync, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
                UnregisterClassW, WINDOWPLACEMENT, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY,
                WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_OVERLAPPED,
                WPF_RESTORETOMAXIMIZED, HICON,
            },
        },
    };

    use super::TrayEvent;

    const TRAY_ICON_ID: u32 = 1;
    const WM_TRAY: u32 = WM_APP + 1;
    const WM_TRAY_SHUTDOWN: u32 = WM_APP + 2;
    const MENU_SHOW: u32 = 1;
    const MENU_QUIT: u32 = 2;

    struct TrayWindowState {
        events: async_channel::Sender<TrayEvent>,
        taskbar_created: u32,
        icon: HICON,
        owns_icon: bool,
    }

    thread_local! {
        static STATE: RefCell<Option<TrayWindowState>> = const { RefCell::new(None) };
    }

    struct TrayRuntime {
        hwnd: isize,
        thread: Option<JoinHandle<()>>,
    }

    static RUNTIME: Mutex<Option<TrayRuntime>> = Mutex::new(None);

    /// 把主窗口隐藏到托盘；关闭流程使用，不改变窗口的最大化/还原状态。
    pub fn hide_window(window: &Window) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        unsafe { ShowWindowAsync(hwnd as HWND, SW_HIDE) };
    }

    /// 在主窗口可见且未最小化时隐藏到托盘，否则从托盘恢复并激活。
    pub fn toggle_window(window: &Window) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        let hwnd = hwnd as HWND;
        let visible = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
        if visible {
            hide_window(window);
        } else {
            show_window(window);
        }
    }

    /// 从托盘恢复并激活主窗口；普通最小化到任务栏的窗口也会恢复。
    pub fn show_window(window: &Window) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        let hwnd = hwnd as HWND;
        unsafe {
            if IsIconic(hwnd) != 0 {
                let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
                placement.length = size_of::<WINDOWPLACEMENT>() as u32;
                let to_maximize = GetWindowPlacement(hwnd, &mut placement) != 0
                    && placement.flags & WPF_RESTORETOMAXIMIZED != 0;
                ShowWindowAsync(hwnd, if to_maximize { SW_SHOWMAXIMIZED } else { SW_RESTORE });
            } else if IsWindowVisible(hwnd) == 0 {
                ShowWindowAsync(hwnd, SW_SHOW);
            }
            SetForegroundWindow(hwnd);
        }
    }

    fn window_hwnd(window: &Window) -> Option<isize> {
        match HasWindowHandle::window_handle(window)
            .ok()
            .map(|handle| handle.as_raw())
        {
            Some(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
            _ => None,
        }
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
                    // 创建失败时线程已自行结束；超时则让 JoinHandle 分离，不影响主程序启动。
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
            let (icon, owns_icon) = create_icon();
            if icon.is_null() {
                let _ = ready.send(None);
                return;
            }
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(TrayWindowState {
                    events,
                    taskbar_created,
                    icon,
                    owns_icon,
                });
            });

            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: icon,
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: icon,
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
        if let Some(state) = state.filter(|state| state.owns_icon) {
            unsafe { DestroyIcon(state.icon) };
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
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => send_event(TrayEvent::Show),
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match (wparam & 0xffff) as u32 {
                    MENU_SHOW => send_event(TrayEvent::Show),
                    MENU_QUIT => send_event(TrayEvent::Quit),
                    _ => {}
                }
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

    fn add_icon(hwnd: HWND) -> bool {
        let Some(icon) = STATE.with(|cell| cell.borrow().as_ref().map(|state| state.icon)) else {
            return false;
        };
        if icon.is_null() {
            return false;
        }
        let mut nid = notify_data(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        fill_wide(&mut nid.szTip, "myhomo");
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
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
        let show_label = wide("显示主窗口");
        let quit_label = wide("退出");
        unsafe {
            AppendMenuW(menu, MF_STRING, MENU_SHOW as usize, show_label.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, quit_label.as_ptr());
            SetMenuDefaultItem(menu, MENU_SHOW, 0);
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

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn fill_wide(destination: &mut [u16], text: &str) {
        destination.fill(0);
        for (slot, unit) in destination.iter_mut().zip(text.encode_utf16()) {
            *slot = unit;
        }
    }

    /// 生成 32×32 的品牌托盘图标；失败时退回系统应用图标。
    fn create_icon() -> (HICON, bool) {
        if let Some(icon) = brand_icon() {
            return (icon, true);
        }
        let fallback = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        (fallback, false)
    }

    fn brand_icon() -> Option<HICON> {
        const SIZE: i32 = 32;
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
        paint_icon(pixels);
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

    fn paint_icon(pixels: &mut [u8]) {
        // Material 3 主色圆角方块，中间是圆头笔画的小写 m。
        const TOP: (f32, f32, f32) = (0x67 as f32, 0x50 as f32, 0xA4 as f32);
        const BOTTOM: (f32, f32, f32) = (0x4F as f32, 0x37 as f32, 0x8B as f32);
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

        for y in 0..32 {
            for x in 0..32 {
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
                let t = (y as f32 / 31.0).clamp(0.0, 1.0);
                let mut red = TOP.0 + (BOTTOM.0 - TOP.0) * t;
                let mut green = TOP.1 + (BOTTOM.1 - TOP.1) * t;
                let mut blue = TOP.2 + (BOTTOM.2 - TOP.2) * t;
                if glyph_alpha > 0.0 {
                    red += (255.0 - red) * glyph_alpha;
                    green += (255.0 - green) * glyph_alpha;
                    blue += (255.0 - blue) * glyph_alpha;
                }
                let index = ((y * 32 + x) * 4) as usize;
                // 32 位 DIB 为预乘 alpha 的 BGRA。
                pixels[index] = (blue * alpha).round() as u8;
                pixels[index + 1] = (green * alpha).round() as u8;
                pixels[index + 2] = (red * alpha).round() as u8;
                pixels[index + 3] = (alpha * 255.0).round() as u8;
            }
        }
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
pub use imp::{hide_window, show_window, shutdown, start, toggle_window};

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
    use ksni::menu::{MenuItem, StandardItem};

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
            vec![brand_icon()]
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            let _ = self.events.try_send(TrayEvent::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: "显示主窗口".into(),
                    activate: Box::new(|tray: &mut Self| {
                        let _ = tray.events.try_send(TrayEvent::Show);
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "退出".into(),
                    activate: Box::new(|tray: &mut Self| {
                        let _ = tray.events.try_send(TrayEvent::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
        }

    static TRAY: LazyLock<Mutex<Option<Handle<MyTray>>>> = LazyLock::new(|| Mutex::new(None));
    static HIDDEN: AtomicBool = AtomicBool::new(false);

    pub fn start() -> async_channel::Receiver<TrayEvent> {
        let (sender, receiver) = async_channel::unbounded();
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

    pub fn toggle_window(window: &Window) {
        if HIDDEN.load(Ordering::SeqCst) || !window.is_visible() {
            show_window(window);
        } else {
            hide_window(window);
        }
    }

    pub fn shutdown() {
        let handle = TRAY.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = handle {
            handle.shutdown().wait();
        }
    }

    /// 生成 32×32 的 ARGB 品牌托盘图标（与 Windows 托盘图标同一造型）。
    fn brand_icon() -> ksni::Icon {
        const SIZE: i32 = 32;
        const TOP: (f32, f32, f32) = (0x67 as f32, 0x50 as f32, 0xA4 as f32);
        const BOTTOM: (f32, f32, f32) = (0x4F as f32, 0x37 as f32, 0x8B as f32);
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

        let mut data = vec![0u8; (SIZE * SIZE * 4) as usize];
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
                let mut red = TOP.0 + (BOTTOM.0 - TOP.0) * t;
                let mut green = TOP.1 + (BOTTOM.1 - TOP.1) * t;
                let mut blue = TOP.2 + (BOTTOM.2 - TOP.2) * t;
                if glyph_alpha > 0.0 {
                    red += (255.0 - red) * glyph_alpha;
                    green += (255.0 - green) * glyph_alpha;
                    blue += (255.0 - blue) * glyph_alpha;
                }
                let index = ((y * SIZE + x) * 4) as usize;
                // StatusNotifierItem 的 ARGB32 为网络字节序。
                data[index] = (alpha * 255.0).round() as u8;
                data[index + 1] = red.round() as u8;
                data[index + 2] = green.round() as u8;
                data[index + 3] = blue.round() as u8;
            }
        }
        ksni::Icon {
            width: SIZE,
            height: SIZE,
            data,
        }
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

#[cfg(target_os = "linux")]
pub use linux_imp::{
    can_hide_to_tray, hide_blocked_hint, hide_window, show_window, shutdown, start, toggle_window,
};

#[cfg(not(any(windows, target_os = "linux")))]
pub fn hide_window(_window: &Window) {}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn show_window(_window: &Window) {}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn toggle_window(_window: &Window) {}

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
