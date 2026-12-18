#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod app;
mod backend;
mod pages;
mod ui;

use app::{Myhomo, THEME_CHOICES, TITLE_BAR_HEIGHT};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeMode};
use gpui_kit_material::components::title_bar_window_options;
use gpui_kit_material::icons::Assets;
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::theme;
use gpui_kit_material::tokens::typography::BASE_PX;

fn main() {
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
            let (theme_id, _) = THEME_CHOICES[settings.theme.min(THEME_CHOICES.len() - 1)];
            let scheme = theme_id.scheme(
                if settings.dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                Contrast::Standard,
            );
            theme::init_component_theme(scheme, 1.0, cx);

            let window_options = title_bar_window_options(
                "MyHomo · mihomo 控制台",
                px(TITLE_BAR_HEIGHT),
                size(px(1080.), px(720.)),
                cx,
            );
            gpui_kit::open_window(window_options, cx, |window, cx| {
                window.set_rem_size(px(BASE_PX));
                cx.new(|cx| Myhomo::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
