#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod app;
mod app_task;
mod backend;
mod domain;
mod pages;
mod ui;
mod yaml;

use app::Myhomo;
use backend::config::Settings;
#[cfg(target_os = "linux")]
use backend::config::LinuxDisplayBackend;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeMode};
use gpui_kit_material::components::title_bar_window_options;
use gpui_kit_material::icons::Assets;
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::theme;
use gpui_kit_material::tokens::typography::BASE_PX;
use ui::{THEMES, TITLE_BAR_HEIGHT};

const MIN_WINDOW: (f32, f32) = (720., 620.);

/// `gpui-component` client-side decoration shadow inset on Linux (`SHADOW_SIZE`).
#[cfg(target_os = "linux")]
const LINUX_WINDOW_SHADOW: f32 = 20.0;

#[cfg(target_os = "linux")]
fn has_display_value(value: &Option<std::ffi::OsString>) -> bool {
    value.as_ref().is_some_and(|value| !value.is_empty())
}

/// 解析启动时使用的显示后端，并只把选中的显示变量交给 GPUI。
/// `MYHOMO_BACKEND` 环境变量覆盖设置项；`Auto` 优先跟随 `XDG_SESSION_TYPE`：
/// Wayland 会话优先 Wayland，X11 会话优先 X11；会话类型缺失或目标显示不可用时
/// 回退旧启发式（有 DISPLAY 优先 X11，否则 Wayland）。
#[cfg(target_os = "linux")]
fn resolve_linux_backend(
    setting: LinuxDisplayBackend,
    env_override: Option<LinuxDisplayBackend>,
    session_type: Option<&str>,
    mut environment: gpui_kit::GraphicalEnvironment,
) -> Result<(LinuxDisplayBackend, gpui_kit::GraphicalEnvironment), String> {
    let preference = env_override.unwrap_or(setting);
    let backend = match preference {
        LinuxDisplayBackend::Auto => {
            let x11 = has_display_value(&environment.x11_display);
            let wayland = has_display_value(&environment.wayland_display);
            let session = session_type.map(|value| value.trim().to_ascii_lowercase());
            match session.as_deref() {
                Some("wayland") if wayland => LinuxDisplayBackend::Wayland,
                Some("x11") if x11 => LinuxDisplayBackend::X11,
                _ if x11 => LinuxDisplayBackend::X11,
                _ => LinuxDisplayBackend::Wayland,
            }
        }
        LinuxDisplayBackend::X11 => LinuxDisplayBackend::X11,
        LinuxDisplayBackend::Wayland => LinuxDisplayBackend::Wayland,
    };
    match backend {
        LinuxDisplayBackend::X11 => {
            if !has_display_value(&environment.x11_display) {
                return Err(
                    "无法启动：显示后端 X11 不可用（未检测到 DISPLAY）。\n\
                     请改选可用的显示后端，或检查会话的 X11/XWayland 显示。\n\
                     若设置了 MYHOMO_BACKEND，它会覆盖设置项。"
                        .into(),
                );
            }
            environment.wayland_display = None;
        }
        LinuxDisplayBackend::Wayland => {
            if !has_display_value(&environment.wayland_display) {
                let message = if preference == LinuxDisplayBackend::Auto {
                    "无法启动：未检测到可用的显示后端（DISPLAY 与 WAYLAND_DISPLAY 均未设置）。\n\
                     请从图形会话启动 myhomo，或设置可用的显示后端环境。"
                } else {
                    "无法启动：显示后端 Wayland 不可用（未检测到 WAYLAND_DISPLAY）。\n\
                     请改选可用的显示后端，或检查会话的 Wayland 显示。\n\
                     若设置了 MYHOMO_BACKEND，它会覆盖设置项。"
                };
                return Err(message.into());
            }
            environment.x11_display = None;
        }
        LinuxDisplayBackend::Auto => unreachable!(),
    }
    Ok((backend, environment))
}

#[cfg(target_os = "linux")]
fn env_linux_backend_override() -> Option<LinuxDisplayBackend> {
    std::env::var("MYHOMO_BACKEND")
        .ok()
        .and_then(|value| LinuxDisplayBackend::parse(&value))
}

#[cfg(target_os = "linux")]
fn run_error_dialog(program: &str, args: &[String]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .status()
        .is_ok_and(|status| status.success())
}

/// 启动失败时尽量给出桌面可见提示；没有图形会话或工具时仍写入 stderr。
#[cfg(target_os = "linux")]
fn show_startup_error(message: &str) {
    eprintln!("myhomo: {message}");
    let x11 = std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty());
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
    if x11 || wayland {
        if run_error_dialog(
            "zenity",
            &[
                "--error".into(),
                "--no-wrap".into(),
                "--no-markup".into(),
                "--title=myhomo".into(),
                format!("--text={message}"),
            ],
        ) {
            return;
        }
        if run_error_dialog(
            "kdialog",
            &[
                "--title".into(),
                "myhomo".into(),
                "--error".into(),
                message.into(),
            ],
        ) {
            return;
        }
    }
    if run_error_dialog(
        "notify-send",
        &[
            "-u".into(),
            "critical".into(),
            "-a".into(),
            "myhomo".into(),
            "myhomo".into(),
            message.into(),
        ],
    ) {
        return;
    }
    if x11 {
        let _ = run_error_dialog(
            "xmessage",
            &[
                "-center".into(),
                "-title".into(),
                "myhomo".into(),
                message.into(),
            ],
        );
    }
}

fn restored_window_bounds(
    settings: &Settings,
    wayland_backend: bool,
    cx: &App,
) -> (WindowBounds, Option<DisplayId>) {
    #[cfg(not(target_os = "linux"))]
    let _ = wayland_backend;
    let default_bounds = || Bounds::centered(None, size(px(1180.), px(760.)), cx);
    let (Some(x), Some(y), Some(width), Some(height)) = (
        settings.window_x,
        settings.window_y,
        settings.window_width,
        settings.window_height,
    ) else {
        return (WindowBounds::Windowed(default_bounds()), None);
    };
    if ![x, y, width, height].iter().all(|value| value.is_finite()) {
        return (WindowBounds::Windowed(default_bounds()), None);
    }
    #[cfg(target_os = "linux")]
    let (x, y, width, height) = if wayland_backend {
        // Wayland 的 position 由合成器决定，忽略即可；保存的宽高就是外层 surface 尺寸。
        (x, y, width, height)
    } else {
        // X11 上 gpui-component 通过 `_GTK_FRAME_EXTENTS` 声明四周 20px 阴影，
        // 窗口管理器会把请求尺寸视为可见窗口尺寸并向外扩 40px；而保存的
        // `window_bounds()` 是可见原点 + 外层尺寸，恢复时需还原为请求尺寸，
        // 否则每次启动宽高都会增加 40px。GPUI 的 X11 创建路径还会给 x 加 2px。
        (
            x - 2.0,
            y,
            width - 2.0 * LINUX_WINDOW_SHADOW,
            height - 2.0 * LINUX_WINDOW_SHADOW,
        )
    };
    let width = width.max(MIN_WINDOW.0);
    let height = height.max(MIN_WINDOW.1);
    let saved = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    let displays = cx.displays();
    let center = saved.center();
    let display = displays
        .iter()
        .find(|display| display.visible_bounds().contains(&center))
        .cloned()
        .or_else(|| {
            displays
                .iter()
                .max_by(|a, b| {
                    overlap_area(a.visible_bounds(), saved)
                        .total_cmp(&overlap_area(b.visible_bounds(), saved))
                })
                .cloned()
        });
    let Some(display) = display else {
        return (WindowBounds::Windowed(default_bounds()), None);
    };
    let area = display.visible_bounds();
    let area_x = area.origin.x.as_f32();
    let area_y = area.origin.y.as_f32();
    let area_width = area.size.width.as_f32();
    let area_height = area.size.height.as_f32();
    let width = width.min(area_width.max(MIN_WINDOW.0));
    let height = height.min(area_height.max(MIN_WINDOW.1));
    let x = x.clamp(area_x, area_x + (area_width - width).max(0.));
    let y = y.clamp(area_y, area_y + (area_height - height).max(0.));
    let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    let window_bounds = if settings.window_maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (window_bounds, Some(display.id()))
}

fn overlap_area(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let left = a.origin.x.as_f32().max(b.origin.x.as_f32());
    let top = a.origin.y.as_f32().max(b.origin.y.as_f32());
    let right = (a.origin.x.as_f32() + a.size.width.as_f32())
        .min(b.origin.x.as_f32() + b.size.width.as_f32());
    let bottom = (a.origin.y.as_f32() + a.size.height.as_f32())
        .min(b.origin.y.as_f32() + b.size.height.as_f32());
    (right - left).max(0.) * (bottom - top).max(0.)
}

fn run_ui(cx: &mut App, settings: Settings, wayland_backend: bool) {
    gpui_kit::init(cx);
    gpui_kit_material::init(cx);
    set_motion_scheme(MotionScheme::Expressive);
    std::mem::forget(cx.on_app_quit(|_| {
        backend::tray::shutdown();
        backend::shutdown();
        async {}
    }));

    let (theme_id, _) = THEMES[settings.theme.min(THEMES.len() - 1)];
    let dark = if settings.follow_system {
        theme::system_dark(cx)
    } else {
        settings.dark
    };
    let scheme = theme_id.scheme(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        Contrast::Standard,
    );
    let scheme = if dark && settings.pure_black {
        app::pure_black_scheme(scheme)
    } else {
        scheme
    };
    theme::init_component_theme(scheme, 1.0, cx);
    app::sync_component_highlight_theme(cx);
    // gpui-component 的 Root/WindowBorder 用 window_radius 决定客户端装饰的
    // 圆角；默认 0，Linux 上显式设为与 Material 大组件一致的大圆角。
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.window_radius = px(12.);
    });

    let (window_bounds, display_id) = restored_window_bounds(&settings, wayland_backend, cx);
    // 客户端装饰的阴影和圆角需要透明表面；X11 后端据此选择 ARGB visual。
    let window_options = WindowOptions {
        window_bounds: Some(window_bounds),
        display_id,
        window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        window_background: gpui_kit::WindowBackgroundAppearance::Transparent,
        ..title_bar_window_options(
            "myhomo",
            px(TITLE_BAR_HEIGHT),
            size(px(1180.), px(760.)),
            cx,
        )
    };
    gpui_kit::open_window(window_options, cx, move |window, cx| {
        window.set_rem_size(px(BASE_PX));
        cx.new(|cx| Myhomo::new(window, cx))
    })
    .detach_and_log_err(cx);
}

/// 在 Linux 上从启动阶段捕获显示服务连接失败，避免把 panic 直接抛给用户。
#[cfg(target_os = "linux")]
fn run_linux_application(
    application: gpui_kit::Application,
    settings: Settings,
    backend: LinuxDisplayBackend,
) {
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let started = Arc::new(AtomicBool::new(false));
    let startup_panic = Arc::new(Mutex::new(None::<String>));
    let default_hook = panic::take_hook();
    {
        let started = started.clone();
        let startup_panic = startup_panic.clone();
        panic::set_hook(Box::new(move |info| {
            if started.load(Ordering::SeqCst) {
                default_hook(info);
            } else {
                let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
                    (*text).to_owned()
                } else if let Some(text) = info.payload().downcast_ref::<String>() {
                    text.clone()
                } else {
                    "未知错误".to_owned()
                };
                if let Ok(mut slot) = startup_panic.lock() {
                    *slot = Some(message);
                }
            }
        }));
    }

    let started_for_run = started.clone();
    let result = panic::catch_unwind(AssertUnwindSafe(move || {
        application.run(move |cx| {
            started_for_run.store(true, Ordering::SeqCst);
            run_ui(cx, settings, backend == LinuxDisplayBackend::Wayland);
        });
    }));
    if let Err(payload) = result {
        if started.load(Ordering::SeqCst) {
            panic::resume_unwind(payload);
        }
        let detail = startup_panic
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .unwrap_or_else(|| "未知错误".to_owned());
        show_startup_error(&format!(
            "无法启动：连接显示后端 {} 失败。\n{}\n请确认显示服务正在运行，或改选可用的显示后端。若设置了 MYHOMO_BACKEND，它会覆盖设置项。",
            backend.label(),
            detail.trim()
        ));
        std::process::exit(1);
    }
}

fn main() {
    if let Some(code) = backend::helper::try_run_cli() {
        std::process::exit(code);
    }

    let silent = std::env::args().any(|arg| arg == "--silent");
    if !backend::single_instance::acquire(silent) {
        std::process::exit(0);
    }

    #[cfg(target_os = "linux")]
    {
        let data_dir = backend::build_info::data_dir();
        let settings = backend::config::load_settings(&data_dir);
        let session_type = std::env::var("XDG_SESSION_TYPE").ok();
        let resolved = resolve_linux_backend(
            settings.linux_display_backend,
            env_linux_backend_override(),
            session_type.as_deref(),
            gpui_kit::GraphicalEnvironment::detect(),
        );
        let (backend, environment) = match resolved {
            Ok(resolved) => resolved,
            Err(message) => {
                show_startup_error(&message);
                std::process::exit(1);
            }
        };
        let application = gpui_kit::application()
            .with_windowing(gpui_kit::WindowingRequest::Windowed(environment));
        run_linux_application(
            application.with_assets(Assets::new()),
            settings,
            backend,
        );
    }
    #[cfg(not(target_os = "linux"))]
    {
        let application = gpui_kit::application();
        application.with_assets(Assets::new()).run(|cx| {
            let data_dir = backend::build_info::data_dir();
            let settings = backend::config::load_settings(&data_dir);
            run_ui(cx, settings, false);
        });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn environment(x11: Option<&str>, wayland: Option<&str>) -> gpui_kit::GraphicalEnvironment {
        gpui_kit::GraphicalEnvironment {
            wayland_display: wayland.map(Into::into),
            x11_display: x11.map(Into::into),
            xdg_runtime_dir: None,
            current_desktop: None,
            activation_token: None,
        }
    }

    fn resolve(
        setting: LinuxDisplayBackend,
        env_override: Option<LinuxDisplayBackend>,
        session_type: Option<&str>,
        x11: Option<&str>,
        wayland: Option<&str>,
    ) -> Result<(LinuxDisplayBackend, gpui_kit::GraphicalEnvironment), String> {
        resolve_linux_backend(
            setting,
            env_override,
            session_type,
            environment(x11, wayland),
        )
    }

    #[test]
    fn auto_without_session_prefers_x11_when_display_is_present() {
        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            None,
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::X11);
        assert_eq!(
            resolved_env.x11_display.as_deref(),
            Some(std::ffi::OsStr::new(":0"))
        );
        assert!(resolved_env.wayland_display.is_none());
    }

    #[test]
    fn auto_prefers_wayland_in_wayland_session() {
        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            Some(" Wayland "),
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
        assert!(resolved_env.x11_display.is_none());
        assert_eq!(
            resolved_env.wayland_display.as_deref(),
            Some(std::ffi::OsStr::new("wayland-1"))
        );
    }

    #[test]
    fn auto_prefers_x11_in_x11_session() {
        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            Some("x11"),
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::X11);
        assert!(resolved_env.wayland_display.is_none());
    }

    #[test]
    fn auto_falls_back_when_session_backend_display_is_missing() {
        let (backend, _) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            Some("wayland"),
            Some(":0"),
            None,
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::X11);

        let (backend, _) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            Some("x11"),
            None,
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
    }

    #[test]
    fn auto_uses_wayland_when_x11_is_absent() {
        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::Auto,
            None,
            None,
            None,
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
        assert!(resolved_env.x11_display.is_none());
        assert_eq!(
            resolved_env.wayland_display.as_deref(),
            Some(std::ffi::OsStr::new("wayland-1"))
        );
    }

    #[test]
    fn explicit_selection_clears_the_other_display_variable() {
        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::Wayland,
            None,
            None,
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
        assert!(resolved_env.x11_display.is_none());

        let (backend, resolved_env) = resolve(
            LinuxDisplayBackend::X11,
            None,
            None,
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::X11);
        assert!(resolved_env.wayland_display.is_none());
    }

    #[test]
    fn environment_variable_overrides_setting() {
        let (backend, _) = resolve(
            LinuxDisplayBackend::Wayland,
            Some(LinuxDisplayBackend::X11),
            Some("wayland"),
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::X11);

        let (backend, _) = resolve(
            LinuxDisplayBackend::X11,
            Some(LinuxDisplayBackend::Wayland),
            Some("x11"),
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
    }

    #[test]
    fn environment_auto_override_follows_session() {
        let (backend, _) = resolve(
            LinuxDisplayBackend::X11,
            Some(LinuxDisplayBackend::Auto),
            Some("wayland"),
            Some(":0"),
            Some("wayland-1"),
        )
        .unwrap();
        assert_eq!(backend, LinuxDisplayBackend::Wayland);
    }

    #[test]
    fn unavailable_selected_backend_reports_error_instead_of_falling_back() {
        let error = resolve(
            LinuxDisplayBackend::Wayland,
            None,
            Some("wayland"),
            Some(":0"),
            None,
        )
        .unwrap_err();
        assert!(
            error.contains("Wayland") && error.contains("WAYLAND_DISPLAY"),
            "{error}"
        );

        let error = resolve(
            LinuxDisplayBackend::X11,
            None,
            Some("x11"),
            None,
            Some("wayland-1"),
        )
        .unwrap_err();
        assert!(error.contains("X11") && error.contains("DISPLAY"), "{error}");
    }

    #[test]
    fn auto_without_any_display_reports_error() {
        let error = resolve(
            LinuxDisplayBackend::Auto,
            None,
            Some("wayland"),
            None,
            None,
        )
        .unwrap_err();
        assert!(
            error.contains("DISPLAY") && error.contains("WAYLAND_DISPLAY"),
            "{error}"
        );
    }
}
