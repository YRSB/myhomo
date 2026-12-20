//! 触屏与手写笔输入：Windows 8 起，触摸指针默认以 `WM_POINTER*` 消息送达；
//! 应用若不处理，`DefWindowProc` 会把它转成鼠标消息。GPUI 只把原始触摸事件
//! 交给手势识别器（点按、拖动滚动与惯性），而它的 Windows 后端没有接管这些
//! 消息，于是触屏拖动只会被当成鼠标操作，列表不会滚动。
//!
//! 这里在主窗口的窗口过程前置一个子类过程，把触摸/手写笔指针消息转成 GPUI
//! 的 `TouchEvent` 投递给窗口；鼠标指针消息照常交给 GPUI。子类过程运行在
//! 窗口消息线程上，不能直接重入 GPUI，所以事件先经通道送出，再由前台任务
//! 在主线程调用 `Window::dispatch_event`。

#[cfg(not(windows))]
use gpui_kit::{prelude::*, *};

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;

    use gpui_kit::{prelude::*, *};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::Pointer::{
                GetPointerInfo, GetPointerType, POINTER_FLAG_CANCELED, POINTER_INFO,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                PT_PEN, PT_TOUCH, POINTER_INPUT_TYPE, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN,
                WM_POINTERENTER, WM_POINTERLEAVE, WM_POINTERUPDATE, WM_POINTERUP,
            },
        },
    };

    const SUBCLASS_ID: usize = 0x6D79_686F; // "myho"

    const PHASE_STARTED: u8 = 0;
    const PHASE_MOVED: u8 = 1;
    const PHASE_ENDED: u8 = 2;
    const PHASE_CANCELLED: u8 = 3;

    struct TouchSample {
        id: u64,
        phase: u8,
        x: f32,
        y: f32,
    }

    impl TouchSample {
        fn into_event(self) -> TouchEvent {
            TouchEvent {
                id: TouchId(self.id),
                phase: match self.phase {
                    PHASE_STARTED => TouchPhase::Started,
                    PHASE_MOVED => TouchPhase::Moved,
                    PHASE_ENDED => TouchPhase::Ended,
                    _ => TouchPhase::Cancelled,
                },
                position: point(px(self.x), px(self.y)),
                predicted_position: None,
                force: None,
            }
        }
    }

    struct ActivePointer {
        touch: TouchId,
        x: f32,
        y: f32,
    }

    struct HookState {
        tx: async_channel::Sender<TouchSample>,
        next_id: u64,
        active: HashMap<u32, ActivePointer>,
    }

    impl HookState {
        fn send(&self, touch: TouchId, phase: u8, x: f32, y: f32) {
            let _ = self.tx.try_send(TouchSample {
                id: touch.0,
                phase,
                x,
                y,
            });
        }
    }

    pub struct TouchHook {
        inner: Option<WindowsHook>,
    }

    struct WindowsHook {
        hwnd: isize,
        state: *mut HookState,
    }

    impl Drop for TouchHook {
        fn drop(&mut self) {
            let Some(hook) = self.inner.take() else {
                return;
            };
            unsafe {
                RemoveWindowSubclass(
                    hook.hwnd as HWND,
                    Some(subclass_proc),
                    SUBCLASS_ID,
                );
                drop(Box::from_raw(hook.state));
            }
        }
    }

    pub fn attach<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> TouchHook {
        let hwnd = match HasWindowHandle::window_handle(window)
            .ok()
            .map(|handle| handle.as_raw())
        {
            Some(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => return TouchHook { inner: None },
        };
        let (tx, rx) = async_channel::unbounded::<TouchSample>();
        let state = Box::into_raw(Box::new(HookState {
            tx,
            next_id: 1,
            active: HashMap::new(),
        }));
        let installed = unsafe {
            SetWindowSubclass(
                hwnd as HWND,
                Some(subclass_proc),
                SUBCLASS_ID,
                state as usize,
            )
        };
        if installed == 0 {
            unsafe { drop(Box::from_raw(state)) };
            return TouchHook { inner: None };
        }
        cx.spawn_in(window, async move |_this, cx| {
            while let Ok(sample) = rx.recv().await {
                let event = sample.into_event();
                let _ = cx.update(|window, cx| {
                    window.dispatch_event(PlatformInput::Touch(event), cx);
                });
            }
        })
        .detach();
        TouchHook {
            inner: Some(WindowsHook { hwnd, state }),
        }
    }

    fn pointer_kind(pointer_id: u32) -> Option<POINTER_INPUT_TYPE> {
        let mut pointer_type: POINTER_INPUT_TYPE = 0;
        let ok = unsafe { GetPointerType(pointer_id, &mut pointer_type) };
        if ok == 0 {
            return None;
        }
        Some(pointer_type)
    }

    fn pointer_position(hwnd: HWND, pointer_id: u32) -> Option<(f32, f32, bool)> {
        let mut info = POINTER_INFO::default();
        let ok = unsafe { GetPointerInfo(pointer_id, &mut info) };
        if ok == 0 {
            return None;
        }
        let mut pt: POINT = info.ptPixelLocation;
        unsafe { ScreenToClient(hwnd, &mut pt) };
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let canceled = info.pointerFlags & POINTER_FLAG_CANCELED != 0;
        Some((pt.x as f32 / scale, pt.y as f32 / scale, canceled))
    }

    /// 返回 `Some(0)` 表示这条消息已由触摸处理接管；其余交回 GPUI 的窗口过程。
    fn handle_pointer(
        state: *mut HookState,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_POINTERDOWN
            | WM_POINTERUPDATE
            | WM_POINTERUP
            | WM_POINTERCAPTURECHANGED
            | WM_POINTERENTER
            | WM_POINTERLEAVE => {}
            _ => return None,
        }
        let pointer_id = (wparam & 0xffff) as u32;
        let state = unsafe { &mut *state };
        let tracked = state.active.contains_key(&pointer_id);
        if !tracked {
            // 已经结束或不是触摸/手写笔（例如鼠标或触控板）的指针交给 GPUI。
            if !matches!(pointer_kind(pointer_id), Some(PT_TOUCH | PT_PEN)) {
                return None;
            }
        }

        if msg == WM_POINTERCAPTURECHANGED {
            if let Some(active) = state.active.remove(&pointer_id) {
                state.send(active.touch, PHASE_CANCELLED, active.x, active.y);
            }
            return Some(0);
        }

        if matches!(msg, WM_POINTERENTER | WM_POINTERLEAVE) {
            return Some(0);
        }

        let Some((x, y, canceled)) = pointer_position(hwnd, pointer_id) else {
            if msg == WM_POINTERDOWN || msg == WM_POINTERUP {
                if let Some(active) = state.active.remove(&pointer_id) {
                    state.send(active.touch, PHASE_CANCELLED, active.x, active.y);
                }
            }
            return Some(0);
        };
        if canceled {
            if let Some(active) = state.active.remove(&pointer_id) {
                state.send(active.touch, PHASE_CANCELLED, x, y);
            }
            return Some(0);
        }

        match msg {
            WM_POINTERDOWN => {
                if let Some(old) = state.active.remove(&pointer_id) {
                    state.send(old.touch, PHASE_CANCELLED, old.x, old.y);
                }
                let touch = TouchId(state.next_id);
                state.next_id += 1;
                state.active.insert(pointer_id, ActivePointer { touch, x, y });
                state.send(touch, PHASE_STARTED, x, y);
            }
            WM_POINTERUPDATE => {
                if let Some(active) = state.active.get_mut(&pointer_id) {
                    active.x = x;
                    active.y = y;
                    let touch = active.touch;
                    state.send(touch, PHASE_MOVED, x, y);
                }
            }
            WM_POINTERUP => {
                if let Some(active) = state.active.remove(&pointer_id) {
                    state.send(active.touch, PHASE_ENDED, x, y);
                }
            }
            _ => {}
        }
        Some(0)
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        refdata: usize,
    ) -> LRESULT {
        if let Some(result) = handle_pointer(refdata as *mut HookState, hwnd, msg, wparam) {
            return result;
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }
}

#[cfg(windows)]
pub use imp::{TouchHook, attach};

#[cfg(not(windows))]
pub struct TouchHook;

#[cfg(not(windows))]
pub fn attach<T: 'static>(_window: &mut Window, _cx: &mut Context<T>) -> TouchHook {
    TouchHook
}
