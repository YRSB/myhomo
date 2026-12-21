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

    gpui_kit::application()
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

            let (window_bounds, display_id) = restored_window_bounds(&settings, cx);
            let window_options = WindowOptions {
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
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                window.set_rem_size(px(BASE_PX));
                cx.new(|cx| Myhomo::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
