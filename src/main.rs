#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod app;
mod backend;
mod pages;
mod ui;

use app::{Myhomo, THEMES};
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
            theme::init_component_theme(scheme, 1.0, cx);

            let window_options = WindowOptions {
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
