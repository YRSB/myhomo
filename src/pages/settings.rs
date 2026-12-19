use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeMode};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, SettingsPane, THEME_CHOICES};
use crate::backend::config::EMBEDDED_KERNEL_VERSION;
use crate::backend::helper;
use crate::ui::*;

/// The widest the settings panes, and the index when alone, grow.
const MAX_W: f32 = 860.;

impl Myhomo {
    /// The settings index beside the chosen pane in a wide content area, or
    /// one of them at a time in a narrow one, with a way back to the index.
    pub(crate) fn page_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.helper_ready = helper::is_ready();
        let two_panes = self.wide(SETTINGS_SPLIT);
        // A pane shown beside the index stays open when the window narrows
        // to one pane; the back arrow returns to the index.
        if two_panes {
            self.settings_pane_open = true;
        }
        // Each pane scrolls on its own, so switching starts at the top.
        let shown = (two_panes || self.settings_pane_open).then_some(self.settings_pane);
        if self.pane_shown != shown {
            self.pane_shown = shown;
            self.scrolls.pane.set_offset(Point::default());
        }
        let list_w = (self.width * 0.32).clamp(260., 320.);
        let pad = if self.width < 1200. { 24. } else { 32. };
        if shown.is_none() {
            return div()
                .size_full()
                .flex()
                .child(self.settings_index(false, list_w, cx))
                .into_any_element();
        }
        div()
            .size_full()
            .flex()
            .when(two_panes, |d| {
                d.child(self.settings_index(true, list_w, cx))
                    .child(
                        div()
                            .w(px(1.))
                            .h_full()
                            .flex_none()
                            .bg(color(ColorRole::OUTLINE_VARIANT)),
                    )
            })
            .child(self.settings_detail(two_panes, pad, cx))
            .into_any_element()
    }

    fn settings_index(&self, two_panes: bool, list_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let running = self.kernel_running;
        let port = self.settings.mixed_port;
        let (_, theme_name) = THEME_CHOICES[self.settings.theme.min(THEME_CHOICES.len() - 1)];
        let on_off = |on: bool| if on { "开" } else { "关" };
        let subtitle = |pane: SettingsPane| -> SharedString {
            match pane {
                SettingsPane::Kernel => {
                    if running {
                        format!("运行中 · PID {} · 端口 {port}", self.kernel_pid)
                    } else {
                        format!("已停止 · 端口 {port}")
                    }
                    .into()
                }
                SettingsPane::System => format!(
                    "系统代理 {} · TUN {}",
                    on_off(self.settings.system_proxy),
                    on_off(self.settings.tun)
                )
                .into(),
                SettingsPane::Appearance => format!(
                    "{theme_name} · {}",
                    if self.settings.dark { "深色" } else { "浅色" }
                )
                .into(),
                SettingsPane::About => {
                    format!("myhomo {}", env!("CARGO_PKG_VERSION")).into()
                }
            }
        };
        let item = |pane: SettingsPane| {
            let title = pane.title();
            ListItem::new(title, title)
                .container(card_role())
                .supporting(subtitle(pane))
                .leading(ListLeading::Tinted(
                    symbol(pane.icon(), true),
                    pane.tint(),
                    40.,
                ))
                .selected(two_panes && self.settings_pane == pane)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.settings_pane = pane;
                    this.settings_pane_open = true;
                    cx.notify();
                }))
        };
        let column = div()
            .w_full()
            .map(|d| if two_panes { d } else { d.max_w(rem(MAX_W)).mx_auto() })
            .px(rem(16.))
            .py(rem(16.))
            .flex()
            .flex_col()
            .gap(rem(16.))
            .child(
                text(TypeRole::HeadlineSmall, ColorRole::ON_SURFACE, "设置")
                    .px(rem(8.))
                    .pt(rem(8.)),
            )
            .child(segmented_list(vec![item(SettingsPane::Kernel)]))
            .child(segmented_list(vec![item(SettingsPane::System)]))
            .child(segmented_list(vec![
                item(SettingsPane::Appearance),
                item(SettingsPane::About),
            ]));
        div()
            .id("settings-index")
            .h_full()
            .map(|d| {
                if two_panes {
                    d.w(px(list_w)).flex_none()
                } else {
                    d.flex_1().min_w_0()
                }
            })
            .track_scroll(&self.scrolls.settings)
            .overflow_y_scroll()
            .child(column)
            .into_any_element()
    }

    /// The chosen pane: its header above what scrolls, with a way back when
    /// it is shown alone.
    fn settings_detail(&self, two_panes: bool, pad: f32, cx: &mut Context<Self>) -> Div {
        let pane = self.settings_pane;
        let title = pane.title();
        let heading = if two_panes {
            text(TypeRole::HeadlineSmall, ColorRole::ON_SURFACE, title).into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(rem(4.))
                .ml(rem(-12.))
                .child(
                    IconButton::new("settings-back", symbol("arrow_back", false), "返回设置")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.settings_pane_open = false;
                            cx.notify();
                        })),
                )
                .child(line(TypeRole::TitleLarge, ColorRole::ON_SURFACE, title))
                .into_any_element()
        };
        let header = div()
            .flex_none()
            .pt(rem(24.))
            .px(rem(pad))
            .pb(rem(16.))
            .border_b_1()
            .border_color(if is_scrolled(&self.scrolls.pane) {
                color(ColorRole::OUTLINE_VARIANT)
            } else {
                gpui_kit::transparent_black().into()
            })
            .child(heading);
        let content = match pane {
            SettingsPane::Kernel => self.pane_kernel(cx),
            SettingsPane::System => self.pane_system(cx),
            SettingsPane::Appearance => self.pane_appearance(cx),
            SettingsPane::About => self.pane_about(cx),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("settings-pane")
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.scrolls.pane)
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .max_w(rem(MAX_W))
                            .px(rem(pad))
                            .pt(rem(16.))
                            .pb(rem(24.))
                            .flex()
                            .flex_col()
                            .gap(rem(24.))
                            .children(content),
                    ),
            )
    }

    fn pane_kernel(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let running = self.kernel_running;
        let failed = self.kernel_message.is_some();
        let status = if running {
            "内核运行中"
        } else if failed {
            "内核启动失败"
        } else {
            "内核已停止"
        };
        let detail = if running {
            format!(
                "Concord {} · PID {}",
                self.kernel_version, self.kernel_pid
            )
        } else {
            format!(
                "Concord {EMBEDDED_KERNEL_VERSION} · 混合端口 {} · 控制端口 {}",
                self.settings.mixed_port, self.settings.controller_port
            )
        };
        let power = if running {
            material_button("settings-stop", ButtonVariant::Outlined)
                .tone(ButtonTone::Danger)
                .icon(icon("stop", 18., ColorRole::ERROR))
                .label("停止")
                .on_click(click_action(cx, |this| this.stop_kernel()))
        } else {
            material_button("settings-start", ButtonVariant::Filled)
                .icon(icon("play_arrow", 18., ColorRole::ON_PRIMARY))
                .label("启动")
                .on_click(click_action(cx, |this| this.start_kernel()))
        };
        let restart = material_button("settings-restart", ButtonVariant::Tonal)
            .icon(icon("restart_alt", 18., ColorRole::PRIMARY))
            .label("重启")
            .on_click(click_action(cx, |this| this.restart_kernel()));
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(8.))
            .child(power)
            .child(restart);
        let mut status_section = section("运行状态").child(group(vec![setting_row(
            "memory",
            status,
            Some(detail.into()),
            Some(controls.into_any_element()),
        )]));
        if let Some(message) = &self.kernel_message {
            status_section = status_section.child(notice_banner(
                "settings-kernel-message",
                NoticeKind::Danger,
                message.clone(),
            ));
        }
        if !self.kernel_warnings.is_empty() {
            let shown = self
                .kernel_warnings
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("；");
            let more = if self.kernel_warnings.len() > 3 {
                format!("（共 {} 条）", self.kernel_warnings.len())
            } else {
                String::new()
            };
            status_section = status_section.child(notice_banner(
                "settings-kernel-warnings",
                NoticeKind::Warning,
                format!("内核给出了兼容性提示{more}：{shown}"),
            ));
        }

        let ports = div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(rem(12.))
            .child(
                div().w(rem(200.)).child(
                    TextField::new("mixed-port", &self.mixed_port_input)
                        .variant(TextFieldVariant::Outlined)
                        .label("混合代理端口")
                        .supporting_text("HTTP / SOCKS 混合端口"),
                ),
            )
            .child(
                div().w(rem(200.)).child(
                    TextField::new("controller-port", &self.controller_port_input)
                        .variant(TextFieldVariant::Outlined)
                        .label("控制端口")
                        .supporting_text("仅监听 127.0.0.1"),
                ),
            )
            .child(
                // Centred on the 56dp fields beside it.
                div().pt(rem(8.)).child(
                    material_button("apply-ports", ButtonVariant::Filled)
                        .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                        .label("保存端口")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.apply_ports(cx);
                            cx.notify();
                        })),
                ),
            );
        let mut ports_section =
            section("端口").child(group(vec![setting_row_stacked(
                "input",
                "监听端口",
                Some("修改后保存会重启内核；控制端口仅绑定 127.0.0.1。".into()),
                ports,
            )]));
        if let Some(error) = &self.port_error {
            ports_section = ports_section.child(notice_banner(
                "settings-port-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }

        let access = group(vec![
            setting_row(
                "power",
                "启动应用时自动启动内核",
                None,
                Some(
                    MaterialSwitch::new("sw-auto-start", "启动应用时自动启动内核")
                        .checked(self.settings.auto_start)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.settings.auto_start = *on;
                            this.persist_settings();
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "lan",
                "允许局域网连接",
                Some("监听 0.0.0.0，局域网设备可连接代理端口；修改后重启内核。".into()),
                Some(
                    MaterialSwitch::new("sw-allow-lan", "允许局域网连接")
                        .checked(self.settings.allow_lan)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_allow_lan(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
        ]);
        vec![
            status_section.into_any_element(),
            ports_section.into_any_element(),
            section("启动与访问").child(access).into_any_element(),
        ]
    }

    fn pane_system(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let port = self.settings.mixed_port;
        let proxy_section = section("系统代理")
            .child(group(vec![setting_row(
                "public",
                "系统代理",
                Some(
                    format!("将 Windows 系统 HTTP/HTTPS 代理设为 127.0.0.1:{port}。").into(),
                ),
                Some(
                    MaterialSwitch::new("sw-system-proxy", "系统代理")
                        .checked(self.settings.system_proxy)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_system_proxy(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            )]))
            .child(footnote(
                "只影响遵循 Windows 代理设置的应用，TUN 模式可接管其余流量。退出应用时会自动关闭系统代理。",
            ));

        let helper_ready = self.helper_ready;
        let helper_supporting = if helper_ready {
            "已就绪：以 LocalSystem 运行的 Windows 服务，校验所有者后托管内核与 TUN。"
        } else {
            "未安装。首次开启 TUN 或点击安装时请求一次 UAC，应用不会重启。"
        };
        let helper_trailing = if helper_ready {
            status_chip(StatusKind::Success)
                .child("已就绪")
                .into_any_element()
        } else {
            material_button("install-helper", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(icon("admin_panel_settings", 18., ColorRole::PRIMARY))
                .label("安装并授权")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.install_helper(false, cx);
                }))
                .into_any_element()
        };
        let mut tun_section = section("TUN 模式").child(group(vec![
            setting_row(
                "shield",
                "TUN 模式",
                Some(
                    "创建虚拟网卡接管全部流量。内核由 Helper 服务以 SYSTEM 身份托管，应用保持普通权限。"
                        .into(),
                ),
                Some(
                    MaterialSwitch::new("sw-tun", "TUN 模式")
                        .checked(self.settings.tun)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            this.set_tun(*on, cx, window);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "admin_panel_settings",
                "Helper 服务",
                Some(helper_supporting.into()),
                Some(helper_trailing),
            ),
        ]));
        if self.helper_busy {
            tun_section = tun_section.child(notice_banner(
                "helper-busy",
                NoticeKind::Info,
                "正在等待管理员授权；如已弹出 UAC，请确认。",
            ));
        }
        vec![proxy_section.into_any_element(), tun_section.into_any_element()]
    }

    fn pane_appearance(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mode = ConnectedButtonGroup::new("theme-mode", "深浅色")
            .options([("light", "浅色"), ("dark", "深色")])
            .icon("light", symbol("light_mode", false))
            .icon("dark", symbol("dark_mode", false))
            .selected(if self.settings.dark { "dark" } else { "light" })
            .on_change(cx.listener(|this, value: &SharedString, window, cx| {
                this.set_dark(value.as_ref() == "dark", window, cx);
            }));
        let theme_mode = if self.settings.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let swatches = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(12.))
            .py(rem(8.))
            .children(THEME_CHOICES.iter().enumerate().map(|(ix, (id, name))| {
                let selected = self.settings.theme == ix;
                let swatch = div()
                    .id(("theme", ix))
                    .role(Role::RadioButton)
                    .aria_label(*name)
                    .aria_selected(selected)
                    .size(rem(44.))
                    .rounded_full()
                    .bg(gpui_kit_material::theme::rgba(
                        id.scheme(theme_mode, Contrast::Standard).get(ColorRole::PRIMARY),
                    ))
                    .border_3()
                    // A transparent edge keeps every swatch one size.
                    .border_color(if selected {
                        color(ColorRole::ON_SURFACE)
                    } else {
                        gpui_kit::transparent_black().into()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.child(symbol("check", false).size(rem(20.)).color(gpui_kit::white()))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_theme(ix, window, cx);
                    }));
                MaterialTooltip::plain(("theme-tip", ix), *name).trigger(swatch)
            }));
        vec![
            section("深浅色")
                .child(group(vec![setting_row_stacked(
                    "contrast",
                    "深浅色",
                    None,
                    mode,
                )]))
                .into_any_element(),
            section("配色方案")
                .child(group(vec![setting_row_stacked(
                    "palette",
                    "强调色",
                    None,
                    swatches,
                )]))
                .into_any_element(),
            footnote("深浅色与配色会即时生效，并保存到设置。").into_any_element(),
        ]
    }

    fn pane_about(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let data_dir = self.core.data_dir.display().to_string();
        let kernel = format!(
            "Concord {EMBEDDED_KERNEL_VERSION}（官方发布 v0.1.0+3，Windows x64），首次启动释放到数据目录 bin/。"
        );
        let open = material_button("open-data-dir", ButtonVariant::Text)
            .icon(icon("folder_open", 18., ColorRole::PRIMARY))
            .label("打开数据目录")
            .on_click(click_action(cx, |this| this.open_data_dir()));
        vec![group(vec![
            setting_row(
                "hub",
                format!("myhomo {}", env!("CARGO_PKG_VERSION")),
                Some("基于 GPUI 与 Material 3 的 Concord 桌面控制台".into()),
                None,
            ),
            setting_row(
                "memory",
                "内嵌内核",
                Some(kernel.into()),
                None,
            ),
            setting_row_with(
                "folder_open",
                "数据目录",
                Some(
                    // One line, cut in the middle so the folder's name stays
                    // in sight, with the whole path on hover.
                    MaterialTooltip::plain("data-dir-tip", data_dir.clone())
                        .trigger(name_line(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE_VARIANT,
                            data_dir,
                        )
                        .text_ellipsis_middle())
                        .into_any_element(),
                ),
                Some(open.into_any_element()),
            ),
        ])
        .into_any_element()]
    }
}
