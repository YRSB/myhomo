use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{APPEARANCES, Myhomo, SettingsPane, THEMES};
use crate::backend::config::{EMBEDDED_KERNEL_RELEASE, EMBEDDED_KERNEL_VERSION};
use crate::backend::helper;
use crate::ui::*;

/// The widest the settings panes, and the index when alone, grow.
const MAX_W: f32 = 860.;

impl Myhomo {
    /// The settings index beside the chosen pane in a wide content area, or
    /// one of them at a time in a narrow one, with a way back to the index.
    pub(crate) fn page_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.helper_busy {
            let probe = helper::probe();
            self.helper_ready = probe.ready;
            self.helper_outdated = probe.ready && !probe.current;
        }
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
        // What a pane holds, rather than its present state: the index reads
        // the same whatever the kernel or the theme is doing.
        let subtitle = |pane: SettingsPane| -> &'static str {
            match pane {
                SettingsPane::Kernel => "启停内核，设置端口与启动行为",
                SettingsPane::System => "系统代理、TUN 模式与 Helper 服务",
                SettingsPane::Appearance => "深浅色、强调色与配色方案",
                SettingsPane::About => "版本信息与数据目录",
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
            // The subheads carry the space around their lists.
            .child(
                text(TypeRole::HeadlineSmall, ColorRole::ON_SURFACE, "设置")
                    .px(rem(8.))
                    .pt(rem(8.))
                    .pb(rem(4.)),
            )
            .child(list_subheader("settings-group-proxy", "代理"))
            .child(segmented_list(vec![
                item(SettingsPane::Kernel),
                item(SettingsPane::System),
            ]))
            .child(list_subheader("settings-group-general", "通用"))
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

        // Ports are read-only rows until edited; editing shows both fields
        // and a third row carrying cancel and save.
        let ports = if self.ports_editing {
            let mixed_field = input_context_menu(
                "input-menu-mixed-port",
                self.mixed_port_input.clone(),
                TextField::new("mixed-port", &self.mixed_port_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .input_type(TextFieldInputType::Number)
                    .placeholder("1–65535")
                    .w(rem(140.)),
            )
            .into_any_element();
            let controller_field = input_context_menu(
                "input-menu-controller-port",
                self.controller_port_input.clone(),
                TextField::new("controller-port", &self.controller_port_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .input_type(TextFieldInputType::Number)
                    .placeholder("1–65535")
                    .w(rem(140.)),
            )
            .into_any_element();
            group(vec![
                setting_row(
                    "swap_horiz",
                    "混合代理端口",
                    Some("HTTP / SOCKS 混合端口".into()),
                    Some(mixed_field),
                ),
                setting_row(
                    "settings_ethernet",
                    "控制端口",
                    Some("仅监听 127.0.0.1".into()),
                    Some(controller_field),
                ),
                setting_row(
                    "save",
                    "保存端口",
                    Some("保存后内核会按新端口重启。".into()),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(8.))
                            .child(
                                material_button("cancel-ports", ButtonVariant::Text)
                                    .button_size(ButtonSize::Small)
                                    .label("取消")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, window, cx| {
                                            this.cancel_port_edit(window, cx);
                                        },
                                    )),
                            )
                            .child(
                                material_button("apply-ports", ButtonVariant::Filled)
                                    .button_size(ButtonSize::Small)
                                    .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                                    .label("保存")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _, cx| {
                                            this.apply_ports(cx);
                                            cx.notify();
                                        },
                                    )),
                            )
                            .into_any_element(),
                    ),
                ),
            ])
        } else {
            let trailing = |port: u16, edit: AnyElement| {
                div()
                    .flex()
                    .items_center()
                    .gap(rem(4.))
                    .child(
                        mono(port.to_string())
                            .flex_none()
                            .min_w(rem(48.))
                            .text_right()
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
                    )
                    .child(edit)
                    .into_any_element()
            };
            let mixed_edit = MaterialTooltip::plain("edit-mixed-port-tip", "编辑端口")
                .trigger(
                    IconButton::new("edit-mixed-port", symbol("edit", false), "编辑端口")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.begin_port_edit(window, cx);
                        })),
                )
                .into_any_element();
            let controller_edit =
                MaterialTooltip::plain("edit-controller-port-tip", "编辑端口")
                    .trigger(
                        IconButton::new(
                            "edit-controller-port",
                            symbol("edit", false),
                            "编辑端口",
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.begin_port_edit(window, cx);
                        })),
                    )
                    .into_any_element();
            group(vec![
                setting_row(
                    "swap_horiz",
                    "混合代理端口",
                    Some("HTTP / SOCKS 混合端口".into()),
                    Some(trailing(self.settings.mixed_port, mixed_edit)),
                ),
                setting_row(
                    "settings_ethernet",
                    "控制端口",
                    Some("仅监听 127.0.0.1".into()),
                    Some(trailing(self.settings.controller_port, controller_edit)),
                ),
            ])
        };
        let mut ports_section = section("端口").child(ports);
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
                        .icons(SwitchIcons::Both)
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
                        .icons(SwitchIcons::Both)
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
                        .icons(SwitchIcons::Both)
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
        let helper_outdated = self.helper_outdated;
        let helper_supporting = if helper_ready && !helper_outdated {
            "已就绪：由安装包安装的按需 Windows 服务，仅在托管内核与 TUN 时启动，校验所有者后运行。卸载会关闭 TUN 并停止它托管的内核。"
        } else if helper_ready {
            "检测到旧版 Helper 服务：应用升级后需要更新一次，才能由当前版本托管最新内核。更新会请求一次 UAC，应用不会重启。"
        } else {
            "未安装。请点击「安装并授权」注册按需服务，完成后即可开启 TUN；应用不会在运行时复制或释放可执行文件。"
        };
        let tun_supporting = if helper_ready && !helper_outdated {
            "创建虚拟网卡接管全部流量。内核由 Helper 服务以 SYSTEM 身份托管，应用保持普通权限。"
        } else if helper_ready {
            "创建虚拟网卡接管全部流量。Helper 服务需要更新，开启 TUN 时会先请求一次更新授权；应用保持普通权限。"
        } else {
            "不可用：请先在下方安装并授权 Helper 服务，安装完成后才能开启 TUN。"
        };
        let tun_switch_disabled = !helper_ready || self.helper_busy;
        let uninstall = material_button("uninstall-helper", ButtonVariant::Text)
            .tone(ButtonTone::Danger)
            .button_size(ButtonSize::Small)
            .icon(icon("delete", 18., ColorRole::ERROR))
            .label("卸载")
            .disabled(self.helper_busy)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                // The service is the kernel's host: asked twice.
                this.confirm_uninstall_helper = true;
                cx.notify();
            }));
        let helper_trailing = if helper_ready && !helper_outdated {
            div()
                .flex()
                .items_center()
                .gap(rem(4.))
                .child(status_chip(StatusKind::Success).child("已就绪"))
                .child(uninstall)
                .into_any_element()
        } else if helper_ready {
            div()
                .flex()
                .items_center()
                .gap(rem(4.))
                .child(status_chip(StatusKind::Warning).child("需更新"))
                .child(
                    material_button("update-helper", ButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .icon(icon("refresh", 18., ColorRole::PRIMARY))
                        .label("更新")
                        .disabled(self.helper_busy)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.install_helper(false, cx);
                        })),
                )
                .child(uninstall)
                .into_any_element()
        } else {
            material_button("install-helper", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(icon("admin_panel_settings", 18., ColorRole::PRIMARY))
                .label("安装并授权")
                .disabled(self.helper_busy)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.install_helper(false, cx);
                }))
                .into_any_element()
        };
        let mut tun_section = section("TUN 模式").child(group(vec![
            setting_row(
                "shield",
                "TUN 模式",
                Some(tun_supporting.into()),
                Some(
                    MaterialSwitch::new("sw-tun", "TUN 模式")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tun)
                        .disabled(tun_switch_disabled)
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
                if helper_outdated {
                    "正在更新 Helper 服务以匹配当前应用版本；如已弹出 UAC，请确认。"
                } else {
                    "正在等待管理员授权；如已弹出 UAC，请确认。"
                },
            ));
        }
        vec![proxy_section.into_any_element(), tun_section.into_any_element()]
    }

    fn pane_appearance(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // The system's own light or dark, or one of them fixed.
        let mut mode = ConnectedButtonGroup::new("theme-mode", "外观").options(
            APPEARANCES
                .iter()
                .map(|(id, label, _)| (*id, *label)),
        );
        for (id, _, name) in APPEARANCES {
            mode = mode.icon(id, symbol(name, false));
        }
        let mode = mode
            .selected(self.appearance())
            .on_change(cx.listener(|this, value: &SharedString, window, cx| {
                this.set_appearance(value.as_ref(), window, cx);
            }));

        // The themes in a menu, by the colour of their accent.
        let place = self.theme_place();
        let theme_mode = self.theme_mode(cx);
        let mut menu = MaterialMenu::new("theme-menu");
        for family in theme_families() {
            menu = menu.group(
                MenuGroup::new()
                    .label(family.label)
                    .items(family.themes.iter().map(|&other| {
                        let view = cx.weak_entity();
                        let mut item = MaterialMenuItem::new(THEMES[other].1)
                            .leading(theme_dot(other, theme_mode, 20.))
                            .selected(other == place);
                        if other == place {
                            item = item.trailing(symbol("check", false));
                        }
                        item.on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.set_theme(other, window, cx);
                            });
                        })
                    })),
            );
        }
        let trigger = material_button("theme-picker", ButtonVariant::Outlined)
            .icon(theme_dot_icon(place, theme_mode, 20.))
            .label(THEMES[place].1)
            .child(
                // The menu's arrow, after the label.
                div().flex_none().ml(rem(4.)).child(
                    symbol("arrow_drop_down", false)
                        .size(rem(24.))
                        .color(color(ColorRole::ON_SURFACE_VARIANT)),
                ),
            );
        let picker = MenuPopup::new("theme-popup", trigger, menu)
            .open(self.theme_menu_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.theme_menu_open = *open;
                cx.notify();
            }));
        vec![
            section("外观")
                .child(group(vec![setting_row_stacked(
                    "contrast",
                    "深浅色",
                    Some("跟随系统时，随 Windows 的应用模式在浅色与深色之间切换。".into()),
                    mode,
                )]))
                .into_any_element(),
            section("配色")
                .child(group(vec![setting_row_stacked(
                    "palette",
                    "强调色",
                    Some("Material 3 配色方案，按强调色的色系分组。".into()),
                    picker,
                )]))
                .into_any_element(),
            footnote("外观会即时生效，并保存到设置。").into_any_element(),
        ]
    }

    fn pane_about(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let data_dir = self.core.data_dir.display().to_string();
        let kernel = format!(
            "Concord {EMBEDDED_KERNEL_VERSION}（官方发布 {EMBEDDED_KERNEL_RELEASE}，Windows x64），随安装包/便携包提供。"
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
                "内核版本",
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
