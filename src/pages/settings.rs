use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{
    APPEARANCES, DNS_CACHE_ALGORITHMS, DNS_FILTER_MODES, DNS_MODES, INTERFACE_NAME_MODES,
    LOG_LEVELS, Myhomo, PROCESS_MATCH_MODES, SettingField, SettingsPane,
    TUN_CONGESTION_CONTROLLERS, UpdateState,
};
use crate::backend::build_info::{
    EMBEDDED_KERNEL_RELEASE, EMBEDDED_KERNEL_VERSION, kernel_platform_label,
};
use crate::backend::config::{
    DnsOverrideKey, EDITOR_FONT_SIZES, LinuxDisplayBackend, parse_hosts_entries,
    parse_policy_entries, split_list,
};
use crate::backend::geo::{GeoFileStatus, GeoKind};
use crate::backend::helper;
use crate::backend::hotkeys;
use crate::backend::update::RELEASES_URL;
use crate::domain::format::split_bytes;
use crate::domain::time::ago_text;
use crate::ui::*;

const MAX_W: f32 = 860.;

/// 键帽：圆角等宽小芯片，macOS 连写符号，其余平台用 `+` 连接。
fn hotkey_caps(keys: &str, os: OperatingSystem) -> Div {
    let mac = os == OperatingSystem::Mac;
    let caps = hotkeys::caps(keys, os);
    let count = caps.len();
    let mut row = div().flex().items_center().gap(rem(3.));
    for (i, cap) in caps.into_iter().enumerate() {
        row = row.child(
            mono(cap)
                .flex_none()
                .min_w(rem(24.))
                .h(rem(24.))
                .px(rem(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(rem(6.))
                .bg(color(if gpui_kit_material::theme::is_dark() {
                    ColorRole::SURFACE_BRIGHT
                } else {
                    ColorRole::SURFACE_CONTAINER_HIGHEST
                }))
                .border_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .text_color(color(ColorRole::ON_SURFACE)),
        );
        if !mac && i + 1 < count {
            row = row.child(text(
                TypeRole::LabelMedium,
                ColorRole::ON_SURFACE_VARIANT,
                "+",
            ));
        }
    }
    row
}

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
        cx.stop_propagation();
        this.remove_dns_override_key(key, window, cx);
    }))
    .into_any_element()
}

/// 可整行点击的设置项：点击打开对应字段的编辑对话框。`place`
/// 是它在分组中的位置，让 hover 背景沿用分组的圆角。
fn setting_click_row(
    place: (usize, usize),
    row_id: &'static str,
    field: SettingField,
    supporting: String,
    trailing: AnyElement,
    cx: &mut Context<Myhomo>,
) -> AnyElement {
    let (top, bottom) = group_row_radii(place);
    div()
        .id(row_id)
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(field.title().to_string())
        .rounded_tl(rem(top))
        .rounded_tr(rem(top))
        .rounded_bl(rem(bottom))
        .rounded_br(rem(bottom))
        .hover(|style| style.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.open_setting_dialog(field, window, cx);
        }))
        .child(setting_row(
            field.icon_name(),
            field.title(),
            Some(supporting.into()),
            Some(trailing),
        ))
        .into_any_element()
}

/// 行尾值单行省略的近似阈值：ASCII 按 1 列、非 ASCII 按 2 列估算。
const SETTING_VALUE_MAX_COLUMNS: usize = 32;

fn setting_value_columns(content: &str) -> usize {
    content
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum()
}

/// 可点击设置行尾的只读标量值；过长时单行省略，悬停显示完整值。
fn setting_value(id: impl Into<ElementId>, content: impl Into<SharedString>) -> AnyElement {
    let content = content.into();
    let value = mono(content.clone())
        .flex_none()
        .max_w(rem(260.))
        .overflow_hidden()
        .text_ellipsis()
        .text_color(color(ColorRole::ON_SURFACE_VARIANT));
    if setting_value_columns(&content) > SETTING_VALUE_MAX_COLUMNS {
        MaterialTooltip::plain(id, content)
            .trigger(value)
            .into_any_element()
    } else {
        value.into_any_element()
    }
}

/// 列表类设置项的行尾摘要：多项显示「首项 等 N 项」，悬停显示完整值，
/// 保证数量后缀不会被首项的长文本挤掉。
fn setting_list_summary(
    id: impl Into<ElementId>,
    full: impl Into<SharedString>,
    first: Option<String>,
    count: usize,
) -> AnyElement {
    match count {
        0 => setting_value(id, "未设置"),
        1 => setting_value(id, first.unwrap_or_default()),
        count => {
            let full = full.into();
            MaterialTooltip::plain(id, full)
                .trigger(
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(4.))
                        .flex_none()
                        .max_w(rem(300.))
                        .overflow_hidden()
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            mono(first.unwrap_or_default())
                                .flex_shrink_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis(),
                        )
                        .child(mono(format!("等 {count} 项")).flex_none()),
                )
                .into_any_element()
        }
    }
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
                "Concord {EMBEDDED_KERNEL_VERSION} · 混合端口 {} · 外部控制端口 {}",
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

        let port_value = |value: String| {
            mono(value)
                .flex_none()
                .min_w(rem(48.))
                .text_right()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .into_any_element()
        };
        let secret_text = {
            let secret = self.settings.secret.clone();
            if secret.chars().count() > 18 {
                format!("{}…", secret.chars().take(16).collect::<String>())
            } else {
                secret
            }
        };
        let ports = group(vec![
            setting_click_row(
                (0, 4),
                "mixed-port-row",
                SettingField::MixedPort,
                "HTTP / SOCKS".into(),
                port_value(self.settings.mixed_port.to_string()),
                cx,
            ),
            setting_row(
                "public",
                "外部控制",
                Some(
                    "开启后外部程序可通过外部控制端口与密钥访问内核 API；关闭时仅 myhomo 内部使用随机端口与密钥"
                        .into(),
                ),
                Some(
                    MaterialSwitch::new("sw-external-control", "外部控制")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.external_control)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_external_control(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            setting_click_row(
                (2, 4),
                "controller-port-row",
                SettingField::ControllerPort,
                "仅监听 127.0.0.1".into(),
                port_value(self.settings.controller_port.to_string()),
                cx,
            ),
            setting_click_row(
                (3, 4),
                "controller-secret-row",
                SettingField::Secret,
                "本机控制接口的 Bearer 密钥".into(),
                port_value(secret_text),
                cx,
            ),
        ]);
        let ports_section = section("端口与密钥").child(ports);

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
        let interface_name_value = if self.settings.interface_name.trim().is_empty() {
            "未设置".to_string()
        } else {
            self.settings.interface_name.clone()
        };
        let outbound_section = section("出站接口").child(group(vec![
            setting_row(
                "settings_ethernet",
                "出站接口模式",
                None,
                Some(interface_mode_select.into_any_element()),
            ),
            setting_click_row(
                (1, 2),
                "interface-name-row",
                SettingField::InterfaceName,
                "出站接口模式选择「自定义」时生效".into(),
                setting_value("interface-name-row-tip", interface_name_value),
                cx,
            ),
        ]));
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
        let hours = self.settings.geo_data.interval_hours;
        let interval_place = (geo_rows.len(), geo_rows.len() + 1);
        geo_rows.push(setting_click_row(
            interval_place,
            "geo-interval-row",
            SettingField::GeoInterval,
            "每隔多少小时检查一次到期的地理数据文件".into(),
            setting_value("geo-interval-row-tip", format!("{hours} 小时")),
            cx,
        ));
        let geo_section = section("地理数据")
            .child(group(geo_rows))
            .child(footnote(
                "文件保存在数据目录根部（geoip.dat、GeoSite.dat、geoip.metadb），内核启动时加载；更新成功后若内核运行中会自动重载。",
            ));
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
        let bypass_raw = self.settings.system_proxy_bypass.clone();
        let bypass_items = split_list(&bypass_raw);
        let bypass_first = bypass_items.first().cloned();
        let bypass_count = bypass_items.len();
        let proxy_section = section("系统代理")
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
                setting_click_row(
                    (1, 2),
                    "proxy-bypass-row",
                    SettingField::ProxyBypass,
                    "分号分隔，保存后应用到系统代理".into(),
                    setting_list_summary(
                        "proxy-bypass-row-tip",
                        bypass_raw,
                        bypass_first,
                        bypass_count,
                    ),
                    cx,
                ),
            ]))
            .child(footnote("仅影响遵循系统代理的应用；退出时自动关闭。"));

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
        let test_section = section("测速").child(group(vec![
            setting_click_row(
                (0, 2),
                "test-url-row",
                SettingField::TestUrl,
                "延迟测试与测速使用的 http/https 地址".into(),
                setting_value("test-url-row-tip", self.settings.test_url.clone()),
                cx,
            ),
            setting_click_row(
                (1, 2),
                "test-timeout-row",
                SettingField::DelayTimeout,
                "单位毫秒，范围 500–60000".into(),
                setting_value(
                    "test-timeout-row-tip",
                    format!("{} ms", self.settings.delay_timeout_ms),
                ),
                cx,
            ),
        ]));
        let user_agent_value = if self.settings.user_agent.trim().is_empty() {
            "默认（clash.meta）".to_string()
        } else {
            self.settings.user_agent.clone()
        };
        let request_section = section("订阅与请求").child(group(vec![
            setting_click_row(
                (0, 2),
                "user-agent-row",
                SettingField::UserAgent,
                "用于订阅下载与内核发起的请求".into(),
                setting_value("user-agent-row-tip", user_agent_value),
                cx,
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
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut startup_rows = vec![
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
        #[cfg(target_os = "linux")]
        {
            let backend = ConnectedButtonGroup::new("linux-display-backend", "显示后端")
                .options(
                    LinuxDisplayBackend::ALL
                        .iter()
                        .copied()
                        .map(|backend| (backend.as_str(), backend.label())),
                )
                .selected(self.settings.linux_display_backend.as_str())
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    if let Some(backend) = LinuxDisplayBackend::parse(value.as_ref()) {
                        this.settings.linux_display_backend = backend;
                        this.persist_settings();
                    }
                    cx.notify();
                }));
            startup_rows.insert(
                0,
                setting_row(
                    "desktop_windows",
                    "显示后端",
                    Some(
                        "自动跟随会话。Wayland 不支持恢复窗口位置。下次启动生效，MYHOMO_BACKEND 优先。"
                            .into(),
                    ),
                    Some(backend.into_any_element()),
                ),
            );
        }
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
        let os = hotkeys::host_os();
        let overrides = &self.settings.hotkey_overrides;
        let bindings = hotkeys::bindings(overrides);
        let mut sections = Vec::new();
        let switch_row = setting_row(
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
        );
        sections.push(
            section("全局快捷键")
                .child(group(vec![switch_row]))
                .into_any_element(),
        );
        if let Some(action) = self.hotkey_capture {
            let mut banner = div().flex().flex_col().gap(rem(8.)).child(notice_banner(
                "hotkey-capture-banner",
                NoticeKind::Info,
                format!(
                    "正在设置「{}」快捷键：录制期间全局快捷键暂停生效，Esc 取消。",
                    action.label()
                ),
            ));
            if let Some(error) = &self.hotkey_error {
                banner = banner.child(notice_banner(
                    "hotkey-error",
                    NoticeKind::Danger,
                    error.clone(),
                ));
            }
            sections.push(banner.into_any_element());
        }
        for kind in hotkeys::HotkeySection::ALL {
            let rows: Vec<AnyElement> = bindings
                .iter()
                .filter(|binding| binding.action.section() == kind)
                .map(|binding| self.hotkey_row(binding, os, cx))
                .collect();
            if rows.is_empty() {
                continue;
            }
            sections.push(
                section(kind.label())
                    .child(group(rows))
                    .into_any_element(),
            );
        }
        let reset = setting_row(
            "restart_alt",
            "恢复默认快捷键",
            None,
            Some(
                material_button("reset-hotkeys", ButtonVariant::Text)
                    .button_size(ButtonSize::Small)
                    .disabled(overrides.is_empty())
                    .label("恢复默认")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.reset_hotkeys(cx);
                    }))
                    .into_any_element(),
            ),
        );
        sections.push(
            div()
                .flex()
                .flex_col()
                .gap(rem(8.))
                .child(group(vec![reset]))
                .child(footnote(
                    "全局快捷键在系统范围内生效；被其它程序占用时无法注册，会保留原设置。",
                ))
                .into_any_element(),
        );
        sections
    }

    /// 一条动作行：可点击的键帽或“未设置”，录制中显示提示；被改动的行提供
    /// 清除与重置，冲突时在行下方给出替换或取消。
    fn hotkey_row(
        &self,
        binding: &hotkeys::Binding,
        os: OperatingSystem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = binding.action;
        let changed = binding.changed();
        let recording = self.hotkey_capture == Some(action);
        let mut keys = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(rem(6.));
        if recording {
            keys = keys.child(
                pill(
                    "按下新的快捷键…",
                    ColorRole::PRIMARY_CONTAINER,
                    ColorRole::ON_PRIMARY_CONTAINER,
                )
                .py(rem(4.)),
            );
        } else if let Some(keys_text) = binding.keys.as_deref() {
            let shown = hotkeys::display(keys_text, os);
            let tip: SharedString = format!("点按以更改 {shown}").into();
            let chip = div()
                .id(("hotkey-keys", action.id()))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(format!("更改「{}」的快捷键：{shown}", action.label()))
                .flex()
                .items_center()
                .gap(rem(3.))
                .rounded(rem(8.))
                .px(rem(4.))
                .py(rem(3.))
                .hover(|style| style.bg(color(ColorRole::ON_SURFACE).opacity(0.08)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.begin_hotkey_capture(action, cx);
                }))
                .child(hotkey_caps(keys_text, os));
            keys = keys.child(MaterialTooltip::plain(("hotkey-keys-tip", action.id()), tip).trigger(chip));
        } else {
            keys = keys.child(
                div()
                    .id(("hotkey-unset", action.id()))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(format!("更改「{}」的快捷键：未设置", action.label()))
                    .rounded(rem(8.))
                    .px(rem(6.))
                    .py(rem(4.))
                    .hover(|style| style.bg(color(ColorRole::ON_SURFACE).opacity(0.08)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.begin_hotkey_capture(action, cx);
                    }))
                    .child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        "未设置",
                    )),
            );
        }
        if recording {
            keys = keys.child(
                material_button(("hotkey-cancel", action.id()), ButtonVariant::Text)
                    .button_size(ButtonSize::Small)
                    .accessibility_label(format!("取消设置「{}」的快捷键", action.label()))
                    .child("取消")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.cancel_hotkey_capture(cx);
                    })),
            );
        } else {
            if binding.keys.is_some() {
                keys = keys.child(
                    material_button(("hotkey-clear", action.id()), ButtonVariant::Text)
                        .button_size(ButtonSize::Small)
                        .accessibility_label(format!("清除「{}」的快捷键", action.label()))
                        .child("清除")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.clear_hotkey(action, cx);
                        })),
                );
            }
            if changed {
                keys = keys.child(
                    material_button(("hotkey-reset", action.id()), ButtonVariant::Text)
                        .button_size(ButtonSize::Small)
                        .accessibility_label(format!("重置「{}」的快捷键", action.label()))
                        .child("重置")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.reset_hotkey(action, cx);
                        })),
                );
            }
        }
        let mut row = div().flex().flex_col().child(setting_row(
            "keyboard",
            action.label(),
            None,
            Some(keys.into_any_element()),
        ));
        if let Some(conflict) = self
            .hotkey_conflict
            .as_ref()
            .filter(|conflict| conflict.action == action)
        {
            let names: Vec<&str> = conflict.others.iter().map(|other| other.label()).collect();
            let keys = hotkeys::display(&conflict.keys, os);
            let message = format!("{keys} 已被「{}」使用", names.join("」「"));
            row = row.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(8.))
                    .mx(rem(12.))
                    .mb(rem(12.))
                    .pl(rem(12.))
                    .pr(rem(4.))
                    .py(rem(4.))
                    .rounded(rem(12.))
                    .bg(color(ColorRole::ERROR_CONTAINER))
                    .child(icon("warning", 20., ColorRole::ON_ERROR_CONTAINER))
                    .child(
                        text(
                            TypeRole::BodyMedium,
                            ColorRole::ON_ERROR_CONTAINER,
                            message.clone(),
                        )
                        .id(("hotkey-conflict-message", action.id()))
                        .role(Role::Status)
                        .aria_label(message)
                        .flex_1()
                        .min_w(rem(160.)),
                    )
                    .child(
                        material_button(("hotkey-conflict-cancel", action.id()), ButtonVariant::Text)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.dismiss_hotkey_conflict(cx);
                            }))
                            .label("取消"),
                    )
                    .child(
                        material_button(("hotkey-conflict-replace", action.id()), ButtonVariant::Tonal)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.replace_hotkey_conflict(cx);
                            }))
                            .label("替换"),
                    ),
            );
        }
        row.into_any_element()
    }

    fn dns_override_item(
        &self,
        key: DnsOverrideKey,
        place: (usize, usize),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(control) = self.dns_override_control(key, cx) else {
            return self.dns_override_click_row(key, place, cx);
        };
        div()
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
            .child(control)
            .child(dns_override_remove_button(key, cx))
            .into_any_element()
    }

    fn dns_override_value_element(&self, key: DnsOverrideKey) -> AnyElement {
        let raw = self.dns_override_value(key);
        let id = format!("dns-override-value-tip-{}", key.as_str());
        match key {
            DnsOverrideKey::Nameserver
            | DnsOverrideKey::Fallback
            | DnsOverrideKey::ProxyServerNameserver
            | DnsOverrideKey::FakeIpFilter
            | DnsOverrideKey::DefaultNameserver
            | DnsOverrideKey::FallbackFilterGeosite
            | DnsOverrideKey::FallbackFilterIpcidr
            | DnsOverrideKey::FallbackFilterDomain => {
                let items = split_list(&raw);
                let first = items.first().cloned();
                setting_list_summary(id, raw, first, items.len())
            }
            DnsOverrideKey::NameserverPolicy => {
                let (first, count) = match parse_policy_entries(&raw) {
                    Ok(entries) => (
                        entries
                            .first()
                            .map(|(domain, server)| format!("{domain}={server}")),
                        entries.len(),
                    ),
                    Err(_) => (Some(raw.clone()), 1),
                };
                setting_list_summary(id, raw, first, count)
            }
            _ => {
                let display = if raw.trim().is_empty() {
                    "未设置".into()
                } else {
                    raw
                };
                setting_value(id, display)
            }
        }
    }

    /// DNS 覆写文本项：整行可点击，点击打开对应字段的编辑对话框。
    fn dns_override_click_row(
        &self,
        key: DnsOverrideKey,
        place: (usize, usize),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (top, bottom) = group_row_radii(place);
        let field = SettingField::DnsOverride(key);
        div()
            .id(format!("dns-override-row-{}", key.as_str()))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(key.label().to_string())
            .rounded_tl(rem(top))
            .rounded_tr(rem(top))
            .rounded_bl(rem(bottom))
            .rounded_br(rem(bottom))
            .hover(|style| style.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_setting_dialog(field, window, cx);
            }))
            .child(
                div()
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
                    .child(self.dns_override_value_element(key))
                    .child(dns_override_remove_button(key, cx)),
            )
            .into_any_element()
    }

    fn dns_override_control(
        &self,
        key: DnsOverrideKey,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(match key {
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
            _ => return None,
        })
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
                let active: Vec<DnsOverrideKey> = DnsOverrideKey::ALL
                    .iter()
                    .copied()
                    .filter(|key| keys.contains(key) && key.group() == group_name)
                    .collect();
                let count = active.len();
                let rows: Vec<AnyElement> = active
                    .into_iter()
                    .enumerate()
                    .map(|(index, key)| self.dns_override_item(key, (index, count), cx))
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
        let hosts_raw = self.settings.hosts.clone();
        let (hosts_first, hosts_count) = match parse_hosts_entries(&hosts_raw) {
            Ok(entries) => (
                entries.first().map(|(domain, address)| format!("{domain}={address}")),
                entries.len(),
            ),
            Err(_) => (Some(hosts_raw.clone()), 1),
        };
        let hosts_section = section("Hosts 与系统 DNS").child(group(vec![
            setting_click_row(
                (0, 2),
                "hosts-row",
                SettingField::Hosts,
                "合并到运行时 hosts，不改动订阅原文".into(),
                setting_list_summary("hosts-row-tip", hosts_raw, hosts_first, hosts_count),
                cx,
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
        sections.push(hosts_section.into_any_element());
        let hijack_raw = self.settings.tun_dns_hijack.clone();
        let hijack_items = split_list(&hijack_raw);
        let hijack_first = hijack_items.first().cloned();
        let hijack_count = hijack_items.len();
        let hijack_section = section("DNS 劫持").child(group(vec![setting_click_row(
            (0, 1),
            "dns-hijack-row",
            SettingField::DnsHijack,
            "逗号分隔，例如 any:53".into(),
            setting_list_summary("dns-hijack-row-tip", hijack_raw, hijack_first, hijack_count),
            cx,
        )]));
        sections.push(hijack_section.into_any_element());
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
