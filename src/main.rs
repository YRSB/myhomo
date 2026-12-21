#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod app;
mod backend;
mod pages;
mod ui;
mod yaml;

use app::{Myhomo, THEMES};
use backend::config::Settings;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeMode};
use gpui_kit_material::components::title_bar_window_options;
use gpui_kit_material::icons::Assets;
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::theme;
use gpui_kit_material::tokens::typography::BASE_PX;
use ui::TITLE_BAR_HEIGHT;

/// The smallest window the pages' layouts hold up in: tall enough for
/// the rail's six destinations under its button.
const MIN_WINDOW: (f32, f32) = (720., 620.);

/// `gpui-component` client-side decoration shadow inset on Linux (`SHADOW_SIZE`).
#[cfg(target_os = "linux")]
const LINUX_WINDOW_SHADOW: f32 = 20.0;

#[cfg(target_os = "linux")]
fn x11_display_available() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Linux 默认走 X11（通常是 XWayland）：原生 Wayland 的 xdg-shell 不允许应用
/// 恢复窗口位置。设置 `MYHOMO_BACKEND=wayland` 可强制使用原生 Wayland；
/// 没有 `DISPLAY` 时自动回退到 Wayland。
#[cfg(target_os = "linux")]
fn use_wayland_backend() -> bool {
    if std::env::var("MYHOMO_BACKEND").is_ok_and(|value| value.eq_ignore_ascii_case("wayland")) {
        return true;
    }
    !x11_display_available()
}

/// 上次保存的窗口位置与大小，以及所在显示器；第一次启动时居中。
/// 保存的窗口若已不在任何显示器范围内，就收回最近的显示器里，避免打开后找不到窗口。
fn restored_window_bounds(settings: &Settings, cx: &App) -> (WindowBounds, Option<DisplayId>) {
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
    let (x, y, width, height) = if use_wayland_backend() {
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

fn main() {
    if let Some(code) = backend::helper::try_run_cli() {
        std::process::exit(code);
    }

    #[cfg(target_os = "linux")]
    let application = {
        let application = gpui_kit::application();
        if use_wayland_backend() {
            application
        } else {
            // 只把 X11 显示提供给 GPUI，让它优先连接 XWayland/X11；进程环境
            // 中的 WAYLAND_DISPLAY 保持不变，文件对话框等子进程仍可正常使用。
            let mut environment = gpui_kit::GraphicalEnvironment::detect();
            environment.wayland_display = None;
            application.with_windowing(gpui_kit::WindowingRequest::Windowed(environment))
        }
    };
    #[cfg(not(target_os = "linux"))]
    let application = gpui_kit::application();

    application
        .with_assets(Assets::new())
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            set_motion_scheme(MotionScheme::Expressive);
            std::mem::forget(cx.on_app_quit(|_| {
                backend::tray::shutdown();
                backend::shutdown();
                async {}
            }));

            let data_dir = backend::config::data_dir();
            let settings = backend::config::load_settings(&data_dir);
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

            let (window_bounds, display_id) = restored_window_bounds(&settings, cx);
            let mut window_options = WindowOptions {
                window_bounds: Some(window_bounds),
                display_id,
                window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
                ..title_bar_window_options(
                    "myhomo",
                    px(TITLE_BAR_HEIGHT),
                    size(px(1180.), px(760.)),
                    cx,
                )
            };
            // 客户端装饰的阴影和圆角需要透明表面；X11 后端据此选择 ARGB visual。
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            {
                window_options.window_background =
                    gpui_kit::WindowBackgroundAppearance::Transparent;
            }
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                window.set_rem_size(px(BASE_PX));
                cx.new(|cx| Myhomo::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
