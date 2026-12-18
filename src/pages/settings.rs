use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, THEME_CHOICES};
use crate::backend::config::EMBEDDED_KERNEL_VERSION;
use crate::ui::*;

impl Myhomo {
    pub(crate) fn page_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut els = vec![
            page_intro("设置", "内核、系统代理与外观设置，修改后自动保存。").into_any_element(),
        ];

        let running = self.kernel_running;
        let port = self.settings.mixed_port;

        let status_role = if running {
            ColorRole::SUCCESS
        } else {
            ColorRole::ERROR
        };
        let status = if running {
            format!(
                "运行中 · PID {} · {}",
                self.kernel_pid,
                if self.kernel_version.is_empty() {
                    "mihomo"
                } else {
                    self.kernel_version.as_str()
                }
            )
        } else {
            "已停止".to_string()
        };

        let mut kernel_children: Vec<AnyElement> = vec![
            status_badge(status, status_role).into_any_element(),
            row(vec![
                if running {
                    material_button("settings-stop", ButtonVariant::Outlined)
                        .tone(ButtonTone::Danger)
                        .icon(icon("stop"))
                        .child("停止")
                        .on_click(click_action(cx, |this| this.stop_kernel()))
                        .into_any_element()
                } else {
                    material_button("settings-start", ButtonVariant::Filled)
                        .icon(icon("play_arrow"))
                        .child("启动")
                        .on_click(click_action(cx, |this| this.start_kernel()))
                        .into_any_element()
                },
                material_button("settings-restart", ButtonVariant::Tonal)
                    .icon(icon("refresh"))
                    .child("重启内核")
                    .on_click(click_action(cx, |this| this.restart_kernel()))
                    .into_any_element(),
                material_button("settings-refresh", ButtonVariant::Outlined)
                    .icon(icon("sync"))
                    .child("刷新状态")
                    .on_click(click_action(cx, |this| {
                        this.refresh_configs();
                        this.refresh_proxies();
                        this.refresh_rules();
                    }))
                    .into_any_element(),
            ])
            .into_any_element(),
        ];
        if let Some(msg) = &self.kernel_message {
            kernel_children.push(
                typed(msg.clone(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .into_any_element(),
            );
        }

        let port_row = row(vec![
            div()
                .w(rem(200.))
                .child(
                    TextField::new("mixed-port", &self.mixed_port_input)
                        .variant(TextFieldVariant::Outlined)
                        .label("混合代理端口")
                        .supporting_text("HTTP / SOCKS 混合端口"),
                )
                .into_any_element(),
            div()
                .w(rem(200.))
                .child(
                    TextField::new("controller-port", &self.controller_port_input)
                        .variant(TextFieldVariant::Outlined)
                        .label("控制端口")
                        .supporting_text("仅监听 127.0.0.1"),
                )
                .into_any_element(),
            material_button("apply-ports", ButtonVariant::Filled)
                .icon(icon("check"))
                .child("保存端口")
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.apply_ports(cx);
                    cx.notify();
                }))
                .into_any_element(),
        ]);
        kernel_children.push(port_row.into_any_element());
        if let Some(err) = &self.port_error {
            kernel_children.push(
                typed(err.clone(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .into_any_element(),
            );
        } else {
            kernel_children.push(
                hint("修改端口会重启内核；控制端口仅绑定 127.0.0.1。").into_any_element(),
            );
        }
        kernel_children.push(MaterialDivider::new("settings-divider-1").into_any_element());
        kernel_children.push(
            MaterialSwitch::new("sw-allow-lan", "允许局域网连接")
                .show_label(true)
                .supporting_text("开启后监听 0.0.0.0（bind-address: *），局域网设备可连接代理端口。")
                .checked(self.settings.allow_lan)
                .on_change(cx.listener(|this, on: &bool, _window, cx| {
                    this.set_allow_lan(*on);
                    cx.notify();
                }))
                .into_any_element(),
        );
        kernel_children.push(
            MaterialSwitch::new("sw-tun", "TUN 模式")
                .show_label(true)
                .supporting_text("创建虚拟网卡接管全局流量，需要以管理员身份运行 MyHomo。")
                .checked(self.settings.tun)
                .on_change(cx.listener(|this, on: &bool, _window, cx| {
                    this.set_tun(*on);
                    cx.notify();
                }))
                .into_any_element(),
        );
        kernel_children.push(
            MaterialSwitch::new("sw-auto-start", "启动应用时自动启动内核")
                .show_label(true)
                .checked(self.settings.auto_start)
                .on_change(cx.listener(|this, on: &bool, _window, cx| {
                    this.settings.auto_start = *on;
                    this.persist_settings();
                    cx.notify();
                }))
                .into_any_element(),
        );
        els.push(section("内核", kernel_children));

        let proxy_children = vec![
            MaterialSwitch::new("sw-system-proxy", "系统代理")
                .show_label(true)
                .supporting_text(format!(
                    "将 Windows 系统 HTTP/HTTPS 代理设为 127.0.0.1:{port}。"
                ))
                .checked(self.settings.system_proxy)
                .on_change(cx.listener(|this, on: &bool, _window, cx| {
                    this.set_system_proxy(*on);
                    cx.notify();
                }))
                .into_any_element(),
            hint("系统代理只影响遵循 Windows 代理设置的应用；TUN 模式可接管其余流量。退出应用时会自动关闭系统代理。")
                .into_any_element(),
        ];
        els.push(section("系统代理", proxy_children));

        let (_, theme_name) = THEME_CHOICES[self.settings.theme.min(THEME_CHOICES.len() - 1)];
        let appearance_children = vec![
            MaterialSwitch::new("sw-dark", "深色模式")
                .show_label(true)
                .checked(self.settings.dark)
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    this.settings.dark = *on;
                    this.retheme(window, cx);
                }))
                .into_any_element(),
            row(vec![
                caption(format!("配色方案：{theme_name}")).into_any_element(),
                material_button("cycle-theme-settings", ButtonVariant::Tonal)
                    .icon(icon("palette"))
                    .button_size(ButtonSize::Small)
                    .child("切换配色")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.cycle_theme(window, cx);
                    }))
                    .into_any_element(),
            ])
            .into_any_element(),
        ];
        els.push(section("外观", appearance_children));

        let data_dir_text = self.core.data_dir.display().to_string();
        let about_children = vec![
            typed(format!("数据目录：{data_dir_text}"), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .into_any_element(),
            row(vec![
                material_button("open-data-dir", ButtonVariant::Tonal)
                    .icon(icon("folder"))
                    .child("打开数据目录")
                    .on_click(click_action(cx, |this| this.open_data_dir()))
                    .into_any_element(),
            ])
            .into_any_element(),
            hint(format!(
                "内嵌内核：mihomo {EMBEDDED_KERNEL_VERSION}（首次启动时释放到数据目录 bin/）。"
            ))
            .into_any_element(),
        ];
        els.push(section("数据与关于", about_children));

        page_column(els)
    }
}
