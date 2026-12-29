use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{
    APPEARANCES, DNS_CACHE_ALGORITHMS, DNS_FILTER_MODES, DNS_MODES, INTERFACE_NAME_MODES,
    LOG_LEVELS, Myhomo, PROCESS_MATCH_MODES, SettingsPane, THEMES, TUN_CONGESTION_CONTROLLERS,
    UpdateState,
};
use crate::backend::build_info::{
    EMBEDDED_KERNEL_RELEASE, EMBEDDED_KERNEL_VERSION, kernel_platform_label,
};
use crate::backend::config::{DnsOverrideKey, EDITOR_FONT_SIZES};
use crate::backend::geo::{GeoFileStatus, GeoKind};
use crate::backend::helper;
use crate::backend::hotkeys;
use crate::backend::update::RELEASES_URL;
use crate::domain::format::split_bytes;
use crate::domain::time::ago_text;
use crate::ui::*;

const MAX_W: f32 = 860.;

fn dns_override_add_button(id: &'static str, cx: &mut Context<Myhomo>) -> AnyElement {
    material_button(id, ButtonVariant::Tonal)
        .button_size(ButtonSize::Small)
        .icon(icon("add", 18., ColorRole::PRIMARY))
        .label("添加覆写项")
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.open_dns_override_add(cx);
        }))
        .into_any_element()
}

fn dns_override_remove_button(key: DnsOverrideKey, cx: &mut Context<Myhomo>) -> AnyElement {
    IconButton::new(
        format!("dns-override-remove-{}", key.as_str()),
        symbol("close", false),
        format!("移除{}", key.label()),
    )
    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
        this.remove_dns_override_key(key, window, cx);
    }))
    .into_any_element()
}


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
        if two_panes {
            self.settings_pane_open = true;
        }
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
        let subtitle = |pane: SettingsPane| -> &'static str {
            match pane {
                SettingsPane::Kernel => "启停、端口与运行选项",
                SettingsPane::SystemIntegration => "系统代理与 TUN 模式",
                SettingsPane::Dns => "DNS、Fake-IP 与 Hosts",
                SettingsPane::Network => "测速与订阅下载网络请求",
                SettingsPane::Appearance => "颜色模式、强调色与编辑器",
                SettingsPane::Startup => "开机启动与关窗行为",
                SettingsPane::Traffic => "流量记录开关",
                SettingsPane::Hotkeys => "全局快捷键与动作绑定",
                SettingsPane::About => "版本、更新与备份",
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
                    if this.hotkey_capture.is_some() {
                        this.cancel_hotkey_capture(cx);
                    }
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
            .child(
                text(TypeRole::HeadlineSmall, ColorRole::ON_SURFACE, "设置")
                    .px(rem(8.))
                    .pt(rem(8.))
                    .pb(rem(4.)),
            )
            .child(list_subheader("settings-group-proxy", "代理"))
            .child(segmented_list(vec![
                item(SettingsPane::Kernel),
                item(SettingsPane::SystemIntegration),
                item(SettingsPane::Dns),
                item(SettingsPane::Network),
            ]))
            .child(list_subheader("settings-group-general", "通用"))
            .child(segmented_list(vec![
                item(SettingsPane::Appearance),
                item(SettingsPane::Startup),
                item(SettingsPane::Traffic),
                item(SettingsPane::Hotkeys),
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
                            if this.hotkey_capture.is_some() {
                                this.cancel_hotkey_capture(cx);
                            }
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
            SettingsPane::SystemIntegration => self.pane_system(cx),
            SettingsPane::Dns => self.pane_dns(cx),
            SettingsPane::Network => self.pane_network(cx),
            SettingsPane::Appearance => self.pane_appearance(cx),
            SettingsPane::Startup => self.pane_startup(cx),
            SettingsPane::Traffic => self.pane_traffic(cx),
            SettingsPane::Hotkeys => self.pane_hotkeys(cx),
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
                            .when(!two_panes, |d| d.max_w(rem(MAX_W)).mx_auto())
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

    /// 一种地理数据文件的设置行：上次更新时间与大小，行尾编辑（弹对话框改地址）与更新。
    fn geo_file_row(&self, kind: GeoKind, cx: &mut Context<Self>) -> AnyElement {
        let index = kind.index();
        let cfg = self.settings.geo_data.get(kind);
        let status = GeoFileStatus::stat(&self.core.data_dir, kind, cfg);
        let detail = match (status.size, status.modified_at) {
            (Some(size), Some(at)) => {
                let (value, unit) = split_bytes(size);
                format!(
                    "{} · {value} {unit} · 更新于 {}",
                    kind.file_name(),
                    ago_text(at)
                )
            }
            _ => format!("{} · 尚未下载", kind.file_name()),
        };
        let icon_name = match kind {
            GeoKind::Geoip => "location_on",
            GeoKind::Geosite => "language",
            GeoKind::Mmdb => "database",
        };
        let (update_id, edit_id) = match kind {
            GeoKind::Geoip => ("geoip-update", "geoip-edit"),
            GeoKind::Geosite => ("geosite-update", "geosite-edit"),
            GeoKind::Mmdb => ("mmdb-update", "mmdb-edit"),
        };
        let updating = self.geo_updating[index];
        let update_button = material_button(update_id, ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(icon("refresh", 18., ColorRole::PRIMARY))
            .label(if updating { "更新中…" } else { "更新" })
            .disabled(updating)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.update_geo_file(kind, cx);
            }));
        let edit_button = IconButton::new(edit_id, symbol("edit", false), "编辑下载地址")
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_geo_url_dialog(kind, window, cx);
            }));
        setting_row(
            icon_name,
            kind.label(),
            Some(detail.into()),
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(4.))
                    .flex_none()
                    .child(edit_button)
                    .child(update_button)
                    .into_any_element(),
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
            let secret_field = input_context_menu(
                "input-menu-secret",
                self.secret_input.clone(),
                TextField::new("controller-secret", &self.secret_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .placeholder("控制接口密钥")
                    .w(rem(180.)),
            )
            .into_any_element();
            group(vec![
                setting_row(
                    "swap_horiz",
                    "混合代理端口",
                    Some("HTTP / SOCKS".into()),
                    Some(mixed_field),
                ),
                setting_row(
                    "settings_ethernet",
                    "控制端口",
                    Some("仅监听 127.0.0.1".into()),
                    Some(controller_field),
                ),
                setting_row(
                    "key",
                    "控制密钥",
                    Some("本机控制接口的 Bearer 密钥".into()),
                    Some(secret_field),
                ),
                setting_row(
                    "save",
                    "保存端口与密钥",
                    None,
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
            let secret_text = {
                let secret = self.settings.secret.clone();
                if secret.chars().count() > 18 {
                    format!("{}…", secret.chars().take(16).collect::<String>())
                } else {
                    secret
                }
            };
            let secret_edit = IconButton::new("edit-secret", symbol("edit", false), "编辑端口与密钥")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.begin_port_edit(window, cx);
                }));
            group(vec![
                setting_row(
                    "swap_horiz",
                    "混合代理端口",
                    Some("HTTP / SOCKS".into()),
                    Some(trailing(self.settings.mixed_port, mixed_edit)),
                ),
                setting_row(
                    "settings_ethernet",
                    "控制端口",
                    Some("仅监听 127.0.0.1".into()),
                    Some(trailing(self.settings.controller_port, controller_edit)),
                ),
                setting_row(
                    "key",
                    "控制密钥",
                    Some("本机控制接口的 Bearer 密钥".into()),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(4.))
                            .child(
                                mono(secret_text)
                                    .flex_none()
                                    .max_w(rem(170.))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
                            )
                            .child(secret_edit)
                            .into_any_element(),
                    ),
                ),
            ])
        };
        let mut ports_section = section("端口与密钥").child(ports);
        if let Some(error) = &self.port_error {
            ports_section = ports_section.child(notice_banner(
                "settings-port-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }

        let access_rows = vec![
            setting_row(
                "lan",
                "允许局域网连接",
                None,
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
        ];

        let log_index = LOG_LEVELS
            .iter()
            .position(|(id, _)| *id == self.settings.log_level)
            .unwrap_or(3);
        let log_select = ExposedDropdown::new("log-level-select", "日志等级")
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .width(160.)
            .options(LOG_LEVELS.iter().map(|(_, label)| *label))
            .selected(Some(log_index))
            .open(self.log_level_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.log_level_open = *open;
                cx.notify();
            }))
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                if let Some((value, _)) = LOG_LEVELS.get(*index) {
                    this.set_log_level(value);
                }
                cx.notify();
            }));
        let process_match = ConnectedButtonGroup::new("find-process-mode", "进程匹配模式")
            .options(
                PROCESS_MATCH_MODES
                    .iter()
                    .map(|(id, label)| (id.as_str(), *label)),
            )
            .selected(self.settings.find_process_mode.as_str())
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                if let Some((mode, _)) = PROCESS_MATCH_MODES
                    .iter()
                    .find(|(id, _)| id.as_str() == value.as_ref())
                {
                    this.set_find_process_mode(*mode);
                }
                cx.notify();
            }));
        let options = group(vec![
            setting_row(
                "receipt_long",
                "日志等级",
                None,
                Some(log_select.into_any_element()),
            ),
            setting_row(
                "lan",
                "IPv6",
                None,
                Some(
                    MaterialSwitch::new("sw-ipv6", "IPv6")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.ipv6)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_ipv6(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "speed",
                "统一延迟",
                None,
                Some(
                    MaterialSwitch::new("sw-unified-delay", "统一延迟")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.unified_delay)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_unified_delay(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "conversion_path",
                "TCP 并发",
                None,
                Some(
                    MaterialSwitch::new("sw-tcp-concurrent", "TCP 并发")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tcp_concurrent)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tcp_concurrent(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "manage_search",
                "进程匹配模式",
                None,
                Some(process_match.into_any_element()),
            ),
        ]);
        let interface_name_field = input_context_menu(
            "input-menu-interface-name",
            self.interface_name_input.clone(),
            TextField::new("interface-name", &self.interface_name_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("出站接口名")
                .supporting_text("出站接口模式选择「自定义」时生效")
                .w_full(),
        );
        let interface_mode_select =
            ConnectedButtonGroup::new("interface-mode-select", "出站接口模式")
                .options(
                    INTERFACE_NAME_MODES
                        .iter()
                        .map(|(id, label)| (id.as_str(), *label)),
                )
                .selected(self.settings.interface_name_mode.as_str())
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    if let Some((mode, _)) = INTERFACE_NAME_MODES
                        .iter()
                        .find(|(id, _)| id.as_str() == value.as_ref())
                    {
                        this.set_interface_name_mode(*mode);
                    }
                    cx.notify();
                }));
        let mut outbound_section = section("出站接口").child(group(vec![
            setting_row(
                "settings_ethernet",
                "出站接口模式",
                None,
                Some(interface_mode_select.into_any_element()),
            ),
            setting_row_stacked(
                "tune",
                "出站接口名",
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .w_full()
                    .child(interface_name_field)
                    .child(
                        div().flex().justify_end().child(
                            material_button("save-interface-name", ButtonVariant::Filled)
                                .button_size(ButtonSize::Small)
                                .icon(icon("save", 18., ColorRole::ON_PRIMARY))
                                .label("保存")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.save_interface_name(cx);
                                })),
                        ),
                    ),
            ),
        ]));
        if let Some(error) = &self.tun_error {
            outbound_section = outbound_section.child(notice_banner(
                "settings-tun-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }
        let mut geo_rows: Vec<AnyElement> = GeoKind::ALL
            .iter()
            .map(|kind| self.geo_file_row(*kind, cx))
            .collect();
        geo_rows.push(setting_row(
            "refresh",
            "自动更新",
            Some("到期的地理数据文件将按下面的间隔自动更新".into()),
            Some(
                MaterialSwitch::new("sw-geo-auto-update", "自动更新")
                    .icons(SwitchIcons::Both)
                    .checked(self.settings.geo_data.auto_update)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.set_geo_auto_update(*on, cx);
                    }))
                    .into_any_element(),
            ),
        ));
        let interval_row: AnyElement = if self.geo_interval_editing {
            let geo_interval_field = input_context_menu(
                "input-menu-geo-interval",
                self.geo_interval_input.clone(),
                TextField::new("geo-interval", &self.geo_interval_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .input_type(TextFieldInputType::Number)
                    .placeholder("24")
                    .w(rem(90.)),
            );
            setting_row_stacked(
                "schedule",
                "自动更新间隔",
                Some("每隔多少小时检查一次到期的地理数据文件".into()),
                div()
                    .flex()
                    .items_center()
                    .gap(rem(8.))
                    .child(geo_interval_field)
                    .child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        "小时",
                    ))
                    .child(div().flex_1())
                    .child(
                        material_button("cancel-geo-interval", ButtonVariant::Text)
                            .button_size(ButtonSize::Small)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.cancel_geo_interval_edit(cx);
                            })),
                    )
                    .child(
                        material_button("save-geo-interval", ButtonVariant::Filled)
                            .button_size(ButtonSize::Small)
                            .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                            .label("保存")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.save_geo_interval(cx);
                            })),
                    ),
            )
        } else {
            let hours = self.settings.geo_data.interval_hours;
            setting_row(
                "schedule",
                "自动更新间隔",
                Some(format!("每隔多少小时检查一次到期的地理数据文件").into()),
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(4.))
                        .child(
                            mono(format!("{hours} 小时"))
                                .flex_none()
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
                        )
                        .child(
                            IconButton::new(
                                "edit-geo-interval",
                                symbol("edit", false),
                                "编辑自动更新间隔",
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.begin_geo_interval_edit(window, cx);
                            })),
                        )
                        .into_any_element(),
                ),
            )
        };
        geo_rows.push(interval_row);
        let mut geo_section = section("地理数据")
            .child(group(geo_rows))
            .child(footnote(
                "文件保存在数据目录根部（geoip.dat、GeoSite.dat、geoip.metadb），内核启动时加载；更新成功后若内核运行中会自动重载。",
            ));
        if let Some(error) = &self.geo_error {
            geo_section = geo_section.child(notice_banner(
                "settings-geo-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }
        vec![
            status_section.into_any_element(),
            ports_section.into_any_element(),
            section("启动与访问").child(group(access_rows)).into_any_element(),
            section("内核选项").child(options).into_any_element(),
            outbound_section.into_any_element(),
            geo_section.into_any_element(),
        ]
    }

    fn pane_system(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let port = self.settings.mixed_port;
        let bypass_field = input_context_menu(
            "input-menu-proxy-bypass",
            self.bypass_input.clone(),
            TextField::new("proxy-bypass", &self.bypass_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("排除域名")
                .error(self.bypass_error.is_some())
                .w_full(),
        );
        let mut proxy_section = section("系统代理")
            .child(group(vec![
                setting_row(
                    "public",
                    "系统代理",
                    Some(format!("127.0.0.1:{port}").into()),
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
                ),
                setting_row_stacked(
                    "block",
                    "排除域名",
                    None,
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(8.))
                        .w_full()
                        .child(div().flex_1().min_w_0().child(bypass_field))
                        .child(
                            material_button("save-proxy-bypass", ButtonVariant::Tonal)
                                .button_size(ButtonSize::Small)
                                .icon(icon("save", 18., ColorRole::PRIMARY))
                                .label("保存")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.save_proxy_bypass(cx);
                                })),
                        ),
                ),
            ]))
            .child(footnote("仅影响遵循系统代理的应用；退出时自动关闭。"));
        if let Some(error) = &self.bypass_error {
            proxy_section = proxy_section.child(notice_banner(
                "proxy-bypass-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }

        let helper_ready = self.helper_ready;
        let helper_outdated = self.helper_outdated;
        let linux_tun = cfg!(target_os = "linux");
        let helper_supporting = if linux_tun {
            if helper_ready && !helper_outdated {
                "已授予内核 CAP_NET_ADMIN/CAP_NET_RAW 文件能力。".to_string()
            } else {
                "未授权；授权后即可开启 TUN（通过 pkexec 调用 setcap）。".to_string()
            }
        } else if helper_ready && !helper_outdated {
            "按需服务，仅托管内核与 TUN 时运行；卸载会停止内核与 TUN。".to_string()
        } else if helper_ready {
            "需更新以匹配当前内核或 Helper 组件；更新会请求一次 UAC，应用不重启。".to_string()
        } else {
            "未安装；安装并授权后即可开启 TUN。".to_string()
        };
        let tun_supporting = if linux_tun {
            if helper_ready && !helper_outdated {
                "虚拟网卡接管全部流量，由已授权的内核进程创建 TUN。".to_string()
            } else {
                "需先授权 TUN 权限".to_string()
            }
        } else if helper_ready && !helper_outdated {
            "虚拟网卡接管全部流量，由 Helper 托管内核。".to_string()
        } else if helper_ready {
            "虚拟网卡接管全部流量；开启前会先更新 Helper。".to_string()
        } else {
            "需先安装并授权 Helper 服务".to_string()
        };
        let tun_switch_disabled = self.helper_busy || self.tun.pending.is_some();
        let uninstall_label = if linux_tun { "撤销授权" } else { "卸载" };
        let uninstall = material_button("uninstall-helper", ButtonVariant::Text)
            .tone(ButtonTone::Danger)
            .button_size(ButtonSize::Small)
            .icon(icon("delete", 18., ColorRole::ERROR))
            .label(uninstall_label)
            .disabled(self.helper_busy)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.confirm_uninstall_helper = true;
                cx.notify();
            }));
        let helper_trailing = if helper_ready && !helper_outdated {
            div()
                .flex()
                .items_center()
                .gap(rem(4.))
                .child(
                    status_chip(StatusKind::Success)
                        .child(if linux_tun { "已授权" } else { "已就绪" }),
                )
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
                .label(if linux_tun { "授权" } else { "安装并授权" })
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
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tun(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "admin_panel_settings",
                if linux_tun { "TUN 权限" } else { "Helper 服务" },
                Some(helper_supporting.into()),
                Some(helper_trailing),
            ),
        ]));
        if self.helper_busy {
            tun_section = tun_section.child(notice_banner(
                "helper-busy",
                NoticeKind::Info,
                if linux_tun {
                    "正在等待管理员授权；如已弹出 polkit/pkexec 密码提示，请确认。"
                } else if helper_outdated {
                    "正在更新 Helper 服务以匹配当前内核或 Helper 组件；如已弹出 UAC，请确认。"
                } else {
                    "正在等待管理员授权；如已弹出 UAC，请确认。"
                },
            ));
        }
        if let Some(pending) = self.tun.pending {
            tun_section = tun_section.child(notice_banner(
                "tun-pending",
                NoticeKind::Info,
                if pending {
                    "正在应用 TUN 模式…"
                } else {
                    "正在关闭 TUN 模式…"
                },
            ));
        }
        if let Some(failure) = &self.tun.failure {
            let banner = notice_banner(
                "settings-tun-failure",
                NoticeKind::Danger,
                format!("TUN 模式本次运行未生效：{}", failure.reason()),
            );
            let banner = if let Some(label) = failure.helper_action_label() {
                banner.child(
                    material_button("settings-tun-fix", ButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .label(label)
                        .disabled(self.helper_busy)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.install_helper(true, cx);
                        })),
                )
            } else {
                banner.child(
                    material_button("settings-tun-retry", ButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .label("重试")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.retry_tun(cx);
                        })),
                )
            };
            tun_section = tun_section.child(banner);
        }

        let tun_mtu_field = input_context_menu(
            "input-menu-tun-mtu",
            self.tun_mtu_input.clone(),
            TextField::new("tun-mtu", &self.tun_mtu_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("MTU")
                .input_type(TextFieldInputType::Number)
                .placeholder("1280–65535")
                .w_full(),
        );
        let tun_udp_field = input_context_menu(
            "input-menu-tun-udp",
            self.tun_udp_timeout_input.clone(),
            TextField::new("tun-udp", &self.tun_udp_timeout_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("UDP 超时（秒）")
                .input_type(TextFieldInputType::Number)
                .placeholder("300")
                .w_full(),
        );
        let tun_exclude_field = input_context_menu(
            "input-menu-tun-exclude",
            self.tun_exclude_input.clone(),
            TextField::new("tun-exclude", &self.tun_exclude_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("排除路由地址")
                .supporting_text("逗号分隔的 CIDR，例如 10.0.0.0/8")
                .w_full(),
        );
        let tun_route_field = input_context_menu(
            "input-menu-tun-route",
            self.tun_route_address_input.clone(),
            TextField::new("tun-route", &self.tun_route_address_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("路由地址（route-address）")
                .supporting_text("逗号分隔的 CIDR，留空使用内核默认路由")
                .w_full(),
        );
        let congestion_select =
            ConnectedButtonGroup::new("tun-congestion-select", "拥塞控制")
                .options(
                    TUN_CONGESTION_CONTROLLERS
                        .iter()
                        .map(|(id, label)| (id.as_str(), *label)),
                )
                .selected(self.settings.tun_congestion_controller.as_str())
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    if let Some((controller, _)) = TUN_CONGESTION_CONTROLLERS
                        .iter()
                        .find(|(id, _)| id.as_str() == value.as_ref())
                    {
                        this.set_tun_congestion_controller(*controller);
                    }
                    cx.notify();
                }));
        let mut tun_advanced_section = section("高级 TUN").child(group(vec![
            setting_row(
                "route",
                "严格路由",
                None,
                Some(
                    MaterialSwitch::new("sw-tun-strict", "严格路由")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tun_strict_route)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tun_strict_route(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "lan",
                "绕过私有路由",
                None,
                Some(
                    MaterialSwitch::new("sw-tun-private-route", "绕过私有路由")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tun_bypass_private_route)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tun_bypass_private_route(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "speed",
                "拥塞控制",
                None,
                Some(congestion_select.into_any_element()),
            ),
            setting_row(
                "block",
                "禁用 ICMP 转发",
                None,
                Some(
                    MaterialSwitch::new("sw-tun-disable-icmp", "禁用 ICMP 转发")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tun_disable_icmp_forwarding)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tun_disable_icmp_forwarding(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row_stacked(
                "tune",
                "高级 TUN 参数",
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .w_full()
                    .child(tun_mtu_field)
                    .child(tun_udp_field)
                    .child(tun_route_field)
                    .child(tun_exclude_field)
                    .child(
                        div().flex().justify_end().child(
                            material_button("save-tun-advanced", ButtonVariant::Filled)
                                .button_size(ButtonSize::Small)
                                .icon(icon("save", 18., ColorRole::ON_PRIMARY))
                                .label("保存")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.save_tun_advanced(cx);
                                })),
                        ),
                    ),
            ),
        ]));
        if let Some(error) = &self.tun_error {
            tun_advanced_section = tun_advanced_section.child(notice_banner(
                "settings-tun-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }

        vec![
            proxy_section.into_any_element(),
            tun_section.into_any_element(),
            tun_advanced_section.into_any_element(),
        ]
    }

    fn pane_network(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let test_section = if self.test_editing {
            let url_field = input_context_menu(
                "input-menu-test-url",
                self.test_url_input.clone(),
                TextField::new("test-url", &self.test_url_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .placeholder("https://www.gstatic.com/generate_204")
                    .w(rem(260.)),
            )
            .into_any_element();
            let timeout_field = input_context_menu(
                "input-menu-test-timeout",
                self.test_timeout_input.clone(),
                TextField::new("test-timeout", &self.test_timeout_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .input_type(TextFieldInputType::Number)
                    .placeholder("500–60000")
                    .w(rem(140.)),
            )
            .into_any_element();
            section("测速").child(group(vec![
                setting_row(
                    "link",
                    "测速链接",
                    None,
                    Some(url_field),
                ),
                setting_row(
                    "timer",
                    "延迟测试超时",
                    Some("单位毫秒，范围 500–60000".into()),
                    Some(timeout_field),
                ),
                setting_row(
                    "save",
                    "保存测速设置",
                    None,
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(8.))
                            .child(
                                material_button("cancel-test", ButtonVariant::Text)
                                    .button_size(ButtonSize::Small)
                                    .label("取消")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, window, cx| {
                                            this.cancel_test_edit(window, cx);
                                        },
                                    )),
                            )
                            .child(
                                material_button("apply-test", ButtonVariant::Filled)
                                    .button_size(ButtonSize::Small)
                                    .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                                    .label("保存")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _, cx| {
                                            this.apply_test_settings(cx);
                                            cx.notify();
                                        },
                                    )),
                            )
                            .into_any_element(),
                    ),
                ),
            ]))
        } else {
            let edit_test = IconButton::new("edit-test", symbol("edit", false), "编辑测速设置")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.begin_test_edit(window, cx);
                }));
            section("测速").child(group(vec![
                setting_row(
                    "link",
                    "测速链接",
                    None,
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(4.))
                            .child(
                                mono(self.settings.test_url.clone())
                                    .flex_none()
                                    .max_w(rem(200.))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
                            )
                            .child(edit_test)
                            .into_any_element(),
                    ),
                ),
                setting_row(
                    "timer",
                    "延迟测试超时",
                    None,
                    Some(
                        mono(format!("{} ms", self.settings.delay_timeout_ms))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .into_any_element(),
                    ),
                ),
            ]))
        };
        let mut test_section = test_section;
        if let Some(error) = &self.test_error {
            test_section = test_section.child(notice_banner(
                "settings-test-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }
        let user_agent_field = input_context_menu(
            "input-menu-user-agent",
            self.user_agent_input.clone(),
            TextField::new("user-agent", &self.user_agent_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("User-Agent")
                .supporting_text("留空使用 clash.meta；写入内核 global-ua")
                .w_full(),
        );
        let request_section = section("订阅与请求").child(group(vec![
            setting_row_stacked(
                "http",
                "User-Agent",
                Some("用于订阅下载与内核发起的请求".into()),
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .w_full()
                    .child(user_agent_field)
                    .child(
                        div().flex().justify_end().child(
                            material_button("save-user-agent", ButtonVariant::Filled)
                                .button_size(ButtonSize::Small)
                                .icon(icon("save", 18., ColorRole::ON_PRIMARY))
                                .label("保存")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.save_user_agent(cx);
                                })),
                        ),
                    ),
            ),
            setting_row(
                "lock",
                "校验 TLS 证书",
                Some("仅影响应用发起的订阅下载；关闭后可能遭中间人攻击".into()),
                Some(
                    MaterialSwitch::new("sw-check-certificate", "校验 TLS 证书")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.check_certificate)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_check_certificate(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
        ]));
        vec![
            test_section.into_any_element(),
            request_section.into_any_element(),
        ]
    }

    fn pane_startup(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let startup_rows = vec![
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
                "rocket_launch",
                "开机自启动",
                None,
                Some(
                    MaterialSwitch::new("sw-auto-launch", "开机自启动")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.auto_launch)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_auto_launch(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "visibility_off",
                "静默启动",
                None,
                Some(
                    MaterialSwitch::new("sw-silent-launch", "静默启动")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.silent_launch)
                        .disabled(!self.settings.auto_launch)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_silent_launch(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "close",
                "关闭按钮最小化到托盘",
                crate::backend::tray::hide_blocked_hint().map(Into::into),
                Some(
                    MaterialSwitch::new("sw-close-to-tray", "关闭按钮最小化到托盘")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.close_to_tray)
                        .disabled(!crate::backend::tray::can_hide_to_tray())
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_close_to_tray(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
        ];
        vec![section("启动行为").child(group(startup_rows)).into_any_element()]
    }

    fn pane_traffic(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![section("记录开关").child(group(vec![
            setting_row(
                "bar_chart",
                "记录流量统计",
                Some("记录本机流量，仅写入 usage.json。".into()),
                Some(
                    MaterialSwitch::new("sw-traffic-stats", "记录流量统计")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.traffic_statistics)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_traffic_statistics(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_row(
                "filter_alt",
                "仅统计代理流量",
                Some("直连与拒绝连接不计入；历史数据按当前口径重新筛选。".into()),
                Some(
                    MaterialSwitch::new("sw-traffic-proxy-only", "仅统计代理流量")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.traffic_only_proxy)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_traffic_only_proxy(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
        ]))
        .into_any_element()]
    }

    fn pane_hotkeys(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut hotkey_rows = vec![setting_row(
            "keyboard",
            "启用全局快捷键",
            None,
            Some(
                MaterialSwitch::new("sw-hotkeys", "启用全局快捷键")
                    .icons(SwitchIcons::Both)
                    .checked(self.settings.hotkeys_enabled)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.set_hotkeys_enabled(*on, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
        )];
        for binding in hotkeys::normalize_bindings(&self.settings.hotkey_bindings) {
            let action = binding.action;
            let bound = binding.is_bound();
            let edit = material_button(("edit-hotkey", action.id()), ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(icon("edit", 18., ColorRole::PRIMARY))
                .label(if bound { "修改" } else { "设置" })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.begin_hotkey_capture(action, cx);
                }));
            let mut controls = div().flex().items_center().gap(rem(4.)).child(edit);
            if bound {
                controls = controls.child(
                    material_button(("clear-hotkey", action.id()), ButtonVariant::Text)
                        .button_size(ButtonSize::Small)
                        .label("清除")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.clear_hotkey(action, cx);
                        })),
                );
            }
            hotkey_rows.push(setting_row(
                "keyboard",
                action.label(),
                Some(binding.label().into()),
                Some(controls.into_any_element()),
            ));
        }
        hotkey_rows.push(setting_row(
            "restart_alt",
            "恢复默认快捷键",
            None,
            Some(
                material_button("reset-hotkeys", ButtonVariant::Text)
                    .button_size(ButtonSize::Small)
                    .label("恢复默认")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.reset_hotkeys(cx);
                    }))
                    .into_any_element(),
            ),
        ));
        let mut hotkeys_section = section("全局快捷键").child(group(hotkey_rows));
        if let Some(action) = self.hotkey_capture {
            let capture = div()
                .id("hotkey-capture-card")
                .track_focus(&self.hotkey_focus)
                .flex()
                .flex_col()
                .gap(rem(8.))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    let key = event.keystroke.key.clone();
                    if key == "escape" {
                        this.cancel_hotkey_capture(cx);
                        cx.stop_propagation();
                        return;
                    }
                    let Some(key) = hotkeys::normalize_key(&key) else {
                        return;
                    };
                    let modifiers = event.keystroke.modifiers;
                    if !(modifiers.control
                        || modifiers.alt
                        || modifiers.shift
                        || modifiers.platform)
                    {
                        this.hotkey_error =
                            Some("至少按下一个修饰键（Ctrl、Alt、Shift 或 Win/Super）".into());
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    this.capture_hotkey(
                        action,
                        modifiers.control,
                        modifiers.alt,
                        modifiers.shift,
                        modifiers.platform,
                        &key,
                        cx,
                    );
                    cx.stop_propagation();
                }))
                .child(notice_banner(
                    "hotkey-capture-banner",
                    NoticeKind::Info,
                    format!(
                        "正在设置「{}」快捷键：请按下包含修饰键的组合，Esc 取消。",
                        action.label()
                    ),
                ))
                .when_some(self.hotkey_error.clone(), |d, error| {
                    d.child(notice_banner("hotkey-error", NoticeKind::Danger, error))
                });
            hotkeys_section = hotkeys_section.child(capture);
        }
        vec![hotkeys_section.into_any_element()]
    }

    fn dns_override_item(&self, key: DnsOverrideKey, cx: &mut Context<Self>) -> AnyElement {
        let control = self.dns_override_control(key, cx);
        let row = match key {
            DnsOverrideKey::EnhancedMode
            | DnsOverrideKey::FakeIpFilterMode
            | DnsOverrideKey::CacheAlgorithm
            | DnsOverrideKey::UseHosts
            | DnsOverrideKey::UseSystemHosts
            | DnsOverrideKey::RespectRules
            | DnsOverrideKey::PreferH3
            | DnsOverrideKey::FallbackFilterGeoip => div()
                .flex()
                .items_center()
                .gap(rem(16.))
                .min_h(rem(72.))
                .px(rem(20.))
                .py(rem(12.))
                .child(
                    text(TypeRole::BodyLarge, ColorRole::ON_SURFACE, key.label())
                        .flex_1()
                        .min_w_0(),
                )
                .child(control),
            _ => div()
                .flex()
                .items_center()
                .gap(rem(16.))
                .min_h(rem(72.))
                .px(rem(20.))
                .py(rem(12.))
                .child(div().flex_1().min_w_0().child(control)),
        };
        row.child(dns_override_remove_button(key, cx)).into_any_element()
    }

    fn dns_override_control(&self, key: DnsOverrideKey, cx: &mut Context<Self>) -> AnyElement {
        match key {
            DnsOverrideKey::EnhancedMode => ConnectedButtonGroup::new("dns-mode-select", "DNS 模式")
                .options(DNS_MODES.iter().map(|(id, label)| (id.as_str(), *label)))
                .selected(self.settings.dns_enhanced_mode.as_str())
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    if let Some((mode, _)) = DNS_MODES
                        .iter()
                        .find(|(id, _)| id.as_str() == value.as_ref())
                    {
                        this.set_dns_enhanced_mode(*mode);
                    }
                    cx.notify();
                }))
                .into_any_element(),
            DnsOverrideKey::FakeIpFilterMode => {
                ConnectedButtonGroup::new("dns-filter-mode-select", "Fake-IP 过滤模式")
                    .options(
                        DNS_FILTER_MODES
                            .iter()
                            .map(|(id, label)| (id.as_str(), *label)),
                    )
                    .selected(self.settings.dns_fake_ip_filter_mode.as_str())
                    .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                        if let Some((mode, _)) = DNS_FILTER_MODES
                            .iter()
                            .find(|(id, _)| id.as_str() == value.as_ref())
                            && this.settings.dns_fake_ip_filter_mode != *mode
                        {
                            this.settings.dns_fake_ip_filter_mode = *mode;
                            this.reload_kernel_setting();
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            }
            DnsOverrideKey::CacheAlgorithm => {
                ConnectedButtonGroup::new("dns-cache-algorithm-select", "DNS 缓存算法")
                    .options(
                        DNS_CACHE_ALGORITHMS
                            .iter()
                            .map(|(id, label)| (id.as_str(), *label)),
                    )
                    .selected(self.settings.dns_cache_algorithm.as_str())
                    .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                        if let Some((algorithm, _)) = DNS_CACHE_ALGORITHMS
                            .iter()
                            .find(|(id, _)| id.as_str() == value.as_ref())
                            && this.settings.dns_cache_algorithm != *algorithm
                        {
                            this.settings.dns_cache_algorithm = *algorithm;
                            this.reload_kernel_setting();
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            }
            DnsOverrideKey::UseHosts => MaterialSwitch::new("sw-dns-use-hosts", "使用 Hosts")
                .icons(SwitchIcons::Both)
                .checked(self.settings.dns_use_hosts)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.settings.dns_use_hosts = *on;
                    this.reload_kernel_setting();
                    cx.notify();
                }))
                .into_any_element(),
            DnsOverrideKey::UseSystemHosts => {
                MaterialSwitch::new("sw-dns-use-system-hosts", "使用系统 Hosts")
                    .icons(SwitchIcons::Both)
                    .checked(self.settings.dns_use_system_hosts)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.settings.dns_use_system_hosts = *on;
                        this.reload_kernel_setting();
                        cx.notify();
                    }))
                    .into_any_element()
            }
            DnsOverrideKey::RespectRules => {
                MaterialSwitch::new("sw-dns-respect-rules", "DNS 连接遵守路由规则")
                    .icons(SwitchIcons::Both)
                    .checked(self.settings.dns_respect_rules)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.settings.dns_respect_rules = *on;
                        this.reload_kernel_setting();
                        cx.notify();
                    }))
                    .into_any_element()
            }
            DnsOverrideKey::PreferH3 => MaterialSwitch::new("sw-dns-prefer-h3", "优先 HTTP/3")
                .icons(SwitchIcons::Both)
                .checked(self.settings.dns_prefer_h3)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.settings.dns_prefer_h3 = *on;
                    this.reload_kernel_setting();
                    cx.notify();
                }))
                .into_any_element(),
            DnsOverrideKey::FallbackFilterGeoip => {
                MaterialSwitch::new("sw-dns-fallback-geoip", "Fallback GeoIP 过滤")
                    .icons(SwitchIcons::Both)
                    .checked(self.settings.dns_fallback_filter_geoip)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.settings.dns_fallback_filter_geoip = *on;
                        this.reload_kernel_setting();
                        cx.notify();
                    }))
                    .into_any_element()
            }
            DnsOverrideKey::Nameserver => input_context_menu(
                "input-menu-dns-nameserver",
                self.dns_nameserver_input.clone(),
                TextField::new("dns-nameserver", &self.dns_nameserver_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("名称服务器（nameserver）")
                    .supporting_text("逗号或换行分隔，例如 https://doh.pub/dns-query")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::Fallback => input_context_menu(
                "input-menu-dns-fallback",
                self.dns_fallback_input.clone(),
                TextField::new("dns-fallback", &self.dns_fallback_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("回退 DNS（fallback）")
                    .supporting_text("逗号或换行分隔")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::ProxyServerNameserver => input_context_menu(
                "input-menu-dns-proxy-ns",
                self.dns_proxy_ns_input.clone(),
                TextField::new("dns-proxy-ns", &self.dns_proxy_ns_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("代理节点 DNS（proxy-server-nameserver）")
                    .supporting_text("解析代理节点域名")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FakeIpRange => input_context_menu(
                "input-menu-dns-fake-range",
                self.dns_fake_ip_range_input.clone(),
                TextField::new("dns-fake-range", &self.dns_fake_ip_range_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fake-IP 范围")
                    .supporting_text("例如 198.18.0.1/16")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FakeIpRange6 => input_context_menu(
                "input-menu-dns-fake-range6",
                self.dns_fake_ip_range6_input.clone(),
                TextField::new("dns-fake-range6", &self.dns_fake_ip_range6_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fake-IP IPv6 范围")
                    .supporting_text("例如 fdfe:dcba:9876::1/64，留空沿用订阅")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FakeIpFilter => input_context_menu(
                "input-menu-dns-fake-filter",
                self.dns_fake_ip_filter_input.clone(),
                TextField::new("dns-fake-filter", &self.dns_fake_ip_filter_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fake-IP 过滤（fake-ip-filter）")
                    .supporting_text("逗号或换行分隔，例如 *.local, localhost")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::DefaultNameserver => input_context_menu(
                "input-menu-dns-default-nameserver",
                self.dns_default_nameserver_input.clone(),
                TextField::new("dns-default-nameserver", &self.dns_default_nameserver_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("引导 DNS（default-nameserver）")
                    .supporting_text("用于解析 DNS 服务器域名，逗号或换行分隔")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::NameserverPolicy => input_context_menu(
                "input-menu-dns-policy",
                self.dns_nameserver_policy_input.clone(),
                TextField::new("dns-nameserver-policy", &self.dns_nameserver_policy_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("域名 DNS 策略（nameserver-policy）")
                    .supporting_text("域名=服务器，分号分隔，例如 example.com=1.1.1.1")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FakeIpTtl => input_context_menu(
                "input-menu-dns-fake-ttl",
                self.dns_fake_ip_ttl_input.clone(),
                TextField::new("dns-fake-ttl", &self.dns_fake_ip_ttl_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fake-IP TTL（fake-ip-ttl，秒）")
                    .input_type(TextFieldInputType::Number)
                    .supporting_text("0–86400，留空沿用默认值")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::CacheMaxSize => input_context_menu(
                "input-menu-dns-cache-max",
                self.dns_cache_max_size_input.clone(),
                TextField::new("dns-cache-max", &self.dns_cache_max_size_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("DNS 缓存上限（cache-max-size）")
                    .input_type(TextFieldInputType::Number)
                    .supporting_text("1–1000000 条，留空沿用默认值")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::Ipv6Timeout => input_context_menu(
                "input-menu-dns-ipv6-timeout",
                self.dns_ipv6_timeout_input.clone(),
                TextField::new("dns-ipv6-timeout", &self.dns_ipv6_timeout_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("IPv6 DNS 超时（ipv6-timeout）")
                    .input_type(TextFieldInputType::Number)
                    .supporting_text("毫秒，1–60000")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FallbackFilterGeoipCode => input_context_menu(
                "input-menu-dns-geoip-code",
                self.dns_geoip_code_input.clone(),
                TextField::new("dns-geoip-code", &self.dns_geoip_code_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fallback GeoIP 国家代码")
                    .supporting_text("例如 CN，留空使用内核默认")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FallbackFilterGeosite => input_context_menu(
                "input-menu-dns-geosite",
                self.dns_fallback_geosite_input.clone(),
                TextField::new("dns-fallback-geosite", &self.dns_fallback_geosite_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fallback GeoSite")
                    .supporting_text("逗号或换行分隔")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FallbackFilterIpcidr => input_context_menu(
                "input-menu-dns-ipcidr",
                self.dns_fallback_ipcidr_input.clone(),
                TextField::new("dns-fallback-ipcidr", &self.dns_fallback_ipcidr_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fallback IP-CIDR")
                    .supporting_text("逗号或换行分隔，例如 203.0.113.0/24")
                    .w_full(),
            )
            .into_any_element(),
            DnsOverrideKey::FallbackFilterDomain => input_context_menu(
                "input-menu-dns-domain",
                self.dns_fallback_domain_input.clone(),
                TextField::new("dns-fallback-domain", &self.dns_fallback_domain_input)
                    .variant(TextFieldVariant::Outlined)
                    .density(TextFieldDensity::Compact)
                    .label("Fallback 域名")
                    .supporting_text("逗号或换行分隔，例如 +.google.com")
                    .w_full(),
            )
            .into_any_element(),
        }
    }

    fn pane_dns(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let keys = &self.settings.dns_override_keys;
        let mut sections: Vec<AnyElement> = Vec::new();
        if keys.is_empty() {
            sections.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(empty(
                        "dns",
                        "暂无覆写项",
                        "添加的项覆写订阅与文件配置的 DNS。",
                    ))
                    .child(dns_override_add_button("dns-override-add", cx))
                    .into_any_element(),
            );
        } else {
            for group_name in DnsOverrideKey::GROUPS {
                let rows: Vec<AnyElement> = DnsOverrideKey::ALL
                    .iter()
                    .copied()
                    .filter(|key| keys.contains(key) && key.group() == group_name)
                    .map(|key| self.dns_override_item(key, cx))
                    .collect();
                if !rows.is_empty() {
                    sections.push(section(group_name).child(group(rows)).into_any_element());
                }
            }
            sections.push(
                footnote("添加的项覆写订阅与文件配置的 DNS，不改动订阅原文；输入留空的项沿用订阅原值。")
                    .into_any_element(),
            );
            sections.push(
                div()
                    .flex()
                    .items_center()
                    .px(rem(4.))
                    .child(dns_override_add_button("dns-override-add", cx))
                    .into_any_element(),
            );
        }
        let hosts_field = input_context_menu(
            "input-menu-dns-hosts",
            self.hosts_input.clone(),
            TextField::new("dns-hosts", &self.hosts_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("Hosts 覆写")
                .supporting_text("域名=地址，分号分隔，例如 example.com=1.2.3.4")
                .w_full(),
        );
        let mut hosts_section = section("Hosts 与系统 DNS").child(group(vec![
            setting_row_stacked(
                "dns",
                "Hosts 覆写",
                Some("合并到运行时 hosts，不改动订阅原文".into()),
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .w_full()
                    .child(hosts_field)
                    .child(
                        div().flex().justify_end().child(
                            material_button("save-hosts", ButtonVariant::Filled)
                                .button_size(ButtonSize::Small)
                                .icon(icon("save", 18., ColorRole::ON_PRIMARY))
                                .label("保存 Hosts")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.save_hosts(cx);
                                })),
                        ),
                    ),
            ),
            setting_row(
                "router",
                "追加系统 DNS",
                Some("DNS 启用时把 system:// 追加到 nameserver".into()),
                Some(
                    MaterialSwitch::new("sw-append-system-dns", "追加系统 DNS")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.append_system_dns)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_append_system_dns(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
        ]));
        if let Some(error) = &self.hosts_error {
            hosts_section = hosts_section.child(notice_banner(
                "settings-hosts-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }
        sections.push(hosts_section.into_any_element());
        let tun_hijack_field = input_context_menu(
            "input-menu-tun-hijack",
            self.tun_dns_hijack_input.clone(),
            TextField::new("tun-hijack", &self.tun_dns_hijack_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("DNS 劫持")
                .supporting_text("逗号分隔，例如 any:53")
                .w_full(),
        );
        let mut hijack_section = section("DNS 劫持").child(group(vec![setting_row_stacked(
            "dns",
            "DNS 劫持",
            None,
            div()
                .flex()
                .flex_col()
                .gap(rem(12.))
                .w_full()
                .child(tun_hijack_field)
                .child(
                    div().flex().justify_end().child(
                        material_button("save-dns-hijack", ButtonVariant::Filled)
                            .button_size(ButtonSize::Small)
                            .icon(icon("save", 18., ColorRole::ON_PRIMARY))
                            .label("保存")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.save_dns_hijack(cx);
                            })),
                    ),
                ),
        )]));
        if let Some(error) = &self.tun_error {
            hijack_section = hijack_section.child(notice_banner(
                "settings-tun-error",
                NoticeKind::Danger,
                error.clone(),
            ));
        }
        sections.push(hijack_section.into_any_element());
        if let Some(error) = &self.dns_error {
            sections.push(
                notice_banner(
                    "settings-dns-error",
                    NoticeKind::Danger,
                    error.clone(),
                )
                .into_any_element(),
            );
        }
        sections
    }

    fn pane_appearance(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
        let font_group = ConnectedButtonGroup::new("editor-font-size", "编辑器字号").options(
            EDITOR_FONT_SIZES
                .iter()
                .map(|(id, label, _)| (*id, *label)),
        );
        let font_group = font_group
            .selected(self.settings.editor_font_size.as_str())
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                this.set_editor_font_size(value.as_ref(), cx);
                cx.notify();
            }));
        vec![
            section("外观")
                .child(group(vec![
                    setting_row_stacked("contrast", "颜色模式", None, mode),
                    setting_row(
                        "dark_mode",
                        "纯黑模式",
                        Some("仅深色模式生效".into()),
                        Some(
                            MaterialSwitch::new("sw-pure-black", "纯黑模式")
                                .icons(SwitchIcons::Both)
                                .checked(self.settings.pure_black)
                                .on_change(cx.listener(|this, on: &bool, window, cx| {
                                    this.set_pure_black(*on, window, cx);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ),
                    setting_row(
                        "palette",
                        "强调色",
                        None,
                        Some(picker.into_any_element()),
                    ),
                ]))
                .into_any_element(),
            section("编辑器")
                .child(group(vec![
                    setting_row(
                        "wrap_text",
                        "自动换行",
                        None,
                        Some(
                            MaterialSwitch::new("sw-editor-wrap", "自动换行")
                                .icons(SwitchIcons::Both)
                                .checked(self.settings.editor_line_wrap)
                                .on_change(cx.listener(|this, on: &bool, window, cx| {
                                    this.set_editor_line_wrap(*on, window, cx);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ),
                    setting_row_stacked(
                        "format_size",
                        "编辑器字号",
                        None,
                        font_group,
                    ),
                ]))
                .into_any_element(),
        ]
    }

    fn pane_about(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let data_dir = self.core.data_dir.display().to_string();
        let platform = kernel_platform_label();
        let kernel = format!("Concord {EMBEDDED_KERNEL_RELEASE}, {platform}");
        let open = material_button("open-data-dir", ButtonVariant::Text)
            .icon(icon("folder_open", 18., ColorRole::PRIMARY))
            .label("打开数据目录")
            .on_click(click_action(cx, |this| this.open_data_dir()));
        let backup_busy = self.backup_export_busy || self.backup_import_busy;
        let export = busy_button(
            "export-backup",
            ButtonVariant::Outlined,
            icon("cloud_download", 18., ColorRole::PRIMARY),
            "导出备份",
            self.backup_export_busy,
            cx,
        )
        .disabled(backup_busy)
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.export_backup(window, cx);
        }));
        let import = busy_button(
            "import-backup",
            ButtonVariant::Outlined,
            icon("folder_open", 18., ColorRole::PRIMARY),
            "导入备份",
            self.backup_import_busy,
            cx,
        )
        .disabled(backup_busy)
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.pick_backup_import(window, cx);
        }));
        let checking = matches!(self.update_state, UpdateState::Checking);
        let check = busy_button(
            "check-update",
            ButtonVariant::Outlined,
            icon("system_update_alt", 18., ColorRole::PRIMARY),
            "检查更新",
            checking,
            cx,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.check_update(true, cx);
        }));
        let update_supporting: Option<AnyElement> = match &self.update_state {
            UpdateState::Idle | UpdateState::Available(_) => None,
            UpdateState::Checking => Some(supporting("正在检查…")),
            UpdateState::UpToDate => Some(supporting("已是最新版本")),
            UpdateState::Failed => Some(
                text(TypeRole::BodyMedium, ColorRole::ERROR, "检查更新失败").into_any_element(),
            ),
        };
        let mut update_rows: Vec<AnyElement> = vec![setting_row_with(
            "system_update_alt",
            "检查更新",
            update_supporting,
            Some(check.into_any_element()),
        )];
        match &self.update_state {
            UpdateState::Available(info) => {
                let url = info.release_url.clone();
                let open_release = material_button("open-update-release", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .icon(icon("open_in_new", 18., ColorRole::PRIMARY))
                    .label("查看发布")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_update_release(&url, cx);
                    }));
                update_rows.push(setting_row(
                    "new_releases",
                    format!("新版本 {}", info.label()),
                    None,
                    Some(open_release.into_any_element()),
                ));
            }
            UpdateState::Failed => {
                let open_release = material_button("open-releases", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .icon(icon("open_in_new", 18., ColorRole::PRIMARY))
                    .label("打开发布页")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_update_release(RELEASES_URL, cx);
                    }));
                update_rows.push(setting_row(
                    "open_in_new",
                    "手动下载",
                    None,
                    Some(open_release.into_any_element()),
                ));
            }
            _ => {}
        }
        let auto_check = MaterialSwitch::new("sw-check-updates", "启动时检查更新")
            .icons(SwitchIcons::Both)
            .checked(self.settings.check_updates_on_startup)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.set_check_updates_on_startup(*on, cx);
                cx.notify();
            }));
        update_rows.push(setting_row(
            "update",
            "启动时检查更新",
            Some("每天最多检查一次".into()),
            Some(auto_check.into_any_element()),
        ));
        vec![
            group(vec![
                setting_row(
                    "hub",
                    "myhomo",
                    Some(format!("v{}", env!("CARGO_PKG_VERSION")).into()),
                    None,
                ),
                setting_row("memory", "内核版本", Some(kernel.into()), None),
                setting_row_with(
                    "folder_open",
                    "数据目录",
                    Some(
                        name_line(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE_VARIANT,
                            data_dir,
                        )
                        .text_ellipsis_middle()
                        .into_any_element(),
                    ),
                    Some(open.into_any_element()),
                ),
            ])
            .into_any_element(),
            section("更新")
                .child(group(update_rows))
                .into_any_element(),
            section("备份与恢复")
                .child(group(vec![setting_row_with(
                    "save",
                    "设置与配置备份",
                    Some(
                        supporting(
                            "包含设置、订阅列表与本地配置；可能含订阅链接和控制密钥，请妥善保管。",
                        ),
                    ),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(8.))
                            .child(export)
                            .child(import)
                            .into_any_element(),
                    ),
                )]))
                .into_any_element(),
        ]
    }
}
