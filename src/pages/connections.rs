use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{
    CONN_REFRESH_OPTIONS, CONN_SORTS, ConnSpeed, DEFAULT_CONN_REFRESH_MS, Myhomo,
};
use crate::backend::api::{ConnMetadata, Connection};
use crate::backend::config::{split_bytes, split_speed};
use crate::pages::logs::{QueryMatcher, combined_highlights, hide_rule_error};
use crate::ui::*;

/// The most connections the list draws.
const SHOWN: usize = 300;

/// A figure with its unit, under a label with an icon: the totals of the page.
fn traffic_stat(
    icon_name: &'static str,
    label: &'static str,
    value: impl Into<SharedString>,
    unit: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(rem(4.))
                .child(icon(icon_name, 16., ColorRole::ON_SURFACE_VARIANT))
                .child(text(TypeRole::LabelMedium, ColorRole::ON_SURFACE_VARIANT, label)),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(rem(4.))
                .whitespace_nowrap()
                .child(latin(text(
                    TypeRole::HeadlineSmall,
                    ColorRole::ON_SURFACE,
                    value,
                )))
                .child(text(
                    TypeRole::BodyMedium,
                    ColorRole::ON_SURFACE_VARIANT,
                    unit,
                )),
        )
}

/// The file name of a process path, or the path itself when it has none.
fn process_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Where the connection went: its host and port, or else its address.
fn target(meta: &ConnMetadata) -> String {
    let host = if !meta.host.is_empty() {
        &meta.host
    } else if !meta.destination_ip.is_empty() {
        &meta.destination_ip
    } else {
        return "未知目标".to_owned();
    };
    if meta.destination_port.is_empty() {
        host.to_owned()
    } else {
        format!("{host}:{}", meta.destination_port)
    }
}

/// The rule that took the connection, with its payload and a fallback.
fn rule_text(conn: &Connection) -> String {
    let mut rule = conn.rule.clone();
    if !conn.rule_payload.is_empty() {
        rule = format!("{rule}({})", conn.rule_payload);
    }
    if rule.is_empty() {
        rule = "未知规则".into();
    }
    rule
}

/// The chain of groups and nodes down to the node that carried it.
fn chain_text(conn: &Connection) -> String {
    conn.chains
        .iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" → ")
}

/// How the connection was routed: who made it, the rule that took it, and
/// the chain of groups and nodes down to the node that carried it.
fn path_line(conn: &Connection, meta: &ConnMetadata) -> String {
    let mut parts = Vec::new();
    if !meta.process.is_empty() {
        parts.push(process_name(&meta.process).to_owned());
    } else if !meta.destination_ip.is_empty() && meta.destination_ip != meta.host {
        parts.push(if meta.destination_port.is_empty() {
            meta.destination_ip.clone()
        } else {
            format!("{}:{}", meta.destination_ip, meta.destination_port)
        });
    } else if !meta.source_ip.is_empty() {
        parts.push(format!("{}:{}", meta.source_ip, meta.source_port));
    }
    parts.push(rule_text(conn));
    let mut line = parts.join(" · ");
    let chain = chain_text(conn);
    if !chain.is_empty() {
        line = format!("{line} → {chain}");
    }
    line
}

fn text_order(a: &str, b: &str) -> Ordering {
    natural_cmp(&a.to_lowercase(), &b.to_lowercase())
}

fn connection_order(
    a: &Connection,
    b: &Connection,
    speeds: &HashMap<String, ConnSpeed>,
    field: &str,
) -> Ordering {
    match field {
        "host" => text_order(&target(&a.metadata), &target(&b.metadata)),
        "process" => text_order(
            process_name(&a.metadata.process),
            process_name(&b.metadata.process),
        ),
        "rule" => text_order(&rule_text(a), &rule_text(b)),
        "chains" => text_order(&chain_text(a), &chain_text(b)),
        "network" => text_order(&a.metadata.network, &b.metadata.network),
        "source" => text_order(
            &format!("{}:{}", a.metadata.source_ip, a.metadata.source_port),
            &format!("{}:{}", b.metadata.source_ip, b.metadata.source_port),
        ),
        "speed" => {
            let total = |conn: &Connection| {
                speeds
                    .get(&conn.id)
                    .map(|speed| speed.down + speed.up)
                    .unwrap_or(0.)
            };
            total(a).total_cmp(&total(b))
        }
        "total" => a
            .download
            .saturating_add(a.upload)
            .cmp(&b.download.saturating_add(b.upload)),
        _ => a.start.cmp(&b.start),
    }
}

/// Sort the connections by the chosen field; ties keep newest first and
/// then by id, so rows stay put between polls.
fn sort_connections(
    conns: &mut [&Connection],
    speeds: &HashMap<String, ConnSpeed>,
    field: &str,
    desc: bool,
) {
    conns.sort_by(|a, b| {
        let primary = connection_order(a, b, speeds, field);
        let primary = if desc { primary.reverse() } else { primary };
        primary
            .then_with(|| b.start.cmp(&a.start))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Whether every term of `matcher` hits one of the connection's searchable
/// fields: its target, process, rule, chains or addresses.
fn connection_matches(conn: &Connection, matcher: &QueryMatcher) -> bool {
    let meta = &conn.metadata;
    let target_text = target(meta);
    let chain = chain_text(conn);
    matcher.matches(&[
        target_text.as_str(),
        meta.host.as_str(),
        meta.destination_ip.as_str(),
        meta.destination_port.as_str(),
        meta.source_ip.as_str(),
        meta.source_port.as_str(),
        meta.process.as_str(),
        process_name(&meta.process),
        meta.network.as_str(),
        meta.kind.as_str(),
        conn.rule.as_str(),
        conn.rule_payload.as_str(),
        chain.as_str(),
    ])
}

/// Search highlights for one displayed connection field, matching the shared
/// search matcher and highlight style the log page uses.
fn match_highlights(
    text: &str,
    matcher: &QueryMatcher,
    active: bool,
    match_style: HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut matches = Vec::new();
    if active {
        matcher.highlight(text, 0, &mut matches);
    }
    combined_highlights(text.len(), &[], &matches, match_style)
}

/// The exclusion matcher when the rule is enabled and its regex is valid;
/// blank rules and invalid regexes do not filter.
fn connections_exclude_matcher(enabled: bool, query: &str) -> Option<QueryMatcher> {
    if !enabled {
        return None;
    }
    let matcher = QueryMatcher::exclude(query);
    matcher.active().then_some(matcher)
}

/// Whether the exclude rule hides this connection.
fn excluded_by(exclude: Option<&QueryMatcher>, conn: &Connection) -> bool {
    exclude.is_some_and(|matcher| connection_matches(conn, matcher))
}

/// Active connections the exclude rule leaves visible.
fn count_visible(conns: &[Connection], exclude: Option<&QueryMatcher>) -> usize {
    conns
        .iter()
        .filter(|conn| !excluded_by(exclude, conn))
        .count()
}

impl Myhomo {
    /// The exclusion matcher for the connection settings, when it filters.
    fn connections_exclude(&self) -> Option<QueryMatcher> {
        connections_exclude_matcher(
            self.settings.conns_hide_enabled,
            &self.settings.conns_hide_regex,
        )
    }

    /// Active connections left after the exclude rule: what the rail badge,
    /// home overview and connection page header count.
    pub(crate) fn visible_connection_count(&self) -> usize {
        let exclude = self.connections_exclude();
        count_visible(&self.conns.connections, exclude.as_ref())
    }

    pub(crate) fn page_connections(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.connections_body(cx);
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let actions = vec![
            self.connections_search(cx),
            self.connections_sort_popup(cx),
            self.connections_sort_direction(cx),
            MaterialTooltip::plain("conns-settings-tip", "连接设置")
                .trigger(
                    IconButton::new("conns-settings", symbol("tune", false), "连接设置")
                        .variant(IconButtonVariant::Tonal)
                        .toggle(true)
                        .selected(self.conns_settings_open)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.conns_settings_open = true;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            material_button("close-all-conns", ButtonVariant::Outlined)
                .tone(ButtonTone::Danger)
                .icon(icon("delete", 18., ColorRole::ERROR))
                .button_size(ButtonSize::Small)
                .label("关闭全部")
                .disabled(!running || total == 0)
                .on_click(click_action(cx, |this| this.close_all_connections()))
                .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "连接",
                is_scrolled(&self.scrolls.connections),
                actions,
            ))
            .child(page_body(&self.scrolls.connections, body))
            .into_any_element()
    }

    fn connections_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.conns_query.read(cx).value().to_string();
        let search = SearchField::new(&self.conns_query)
            .id("conns-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-conns-search", symbol("close", false), "清除搜索")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.conns_query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        })),
                )
            });
        div()
            .w(rem(240.))
            .max_w_full()
            .child(input_context_menu(
                "input-menu-conns-search",
                self.conns_query.clone(),
                search,
            ))
            .into_any_element()
    }

    fn connections_refresh_select(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = CONN_REFRESH_OPTIONS
            .iter()
            .position(|(ms, _)| *ms == self.settings.conns_refresh_ms)
            .or_else(|| {
                CONN_REFRESH_OPTIONS
                    .iter()
                    .position(|(ms, _)| *ms == DEFAULT_CONN_REFRESH_MS)
            })
            .unwrap_or(0);
        let options: Vec<SharedString> = CONN_REFRESH_OPTIONS
            .iter()
            .map(|(_, label)| SharedString::from(*label))
            .collect();
        ExposedDropdown::new("conns-refresh-select", "刷新频率")
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .show_label(false)
            .full_width()
            .options(options)
            .selected(Some(selected))
            .open(self.conns_refresh_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.conns_refresh_open = *open;
                cx.notify();
            }))
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                let Some((ms, _)) = CONN_REFRESH_OPTIONS.get(*index).copied() else {
                    return;
                };
                if this.settings.conns_refresh_ms != ms {
                    this.settings.conns_refresh_ms = ms;
                    this.core.set_conns_interval_ms(ms);
                    this.persist_settings();
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// 连接设置的 Side sheet，盖在整个窗口上，与日志设置一致。
    pub(crate) fn render_conns_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.conns_settings_open {
            return None;
        }
        let running = self.kernel_running;
        let dismiss = {
            let view = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.conns_settings_open = false;
                    this.conns_refresh_open = false;
                    cx.notify();
                });
            }
        };
        let flush_dns = busy_button(
            "flush-dns-cache",
            ButtonVariant::Tonal,
            icon("dns", 18., ColorRole::PRIMARY),
            "清空 DNS 缓存",
            self.dns_cache_busy,
            cx,
        )
        .flex_1()
        .disabled(!running || self.dns_cache_busy)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.clear_dns_cache(cx);
        }));
        let flush_fakeip = busy_button(
            "flush-fakeip-cache",
            ButtonVariant::Tonal,
            icon("restart_alt", 18., ColorRole::PRIMARY),
            "清空 Fake-IP",
            self.fakeip_cache_busy,
            cx,
        )
        .flex_1()
        .disabled(!running || self.fakeip_cache_busy)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.clear_fakeip_cache(cx);
        }));
        let hide_value = self.conns_hide_query.read(cx).value().to_string();
        let hide_error = hide_rule_error(&hide_value);
        let hide_switch = MaterialSwitch::new("conns-hide-switch", "排除连接")
            .icons(SwitchIcons::Both)
            .checked(self.settings.conns_hide_enabled)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.settings.conns_hide_enabled = *on;
                this.persist_settings();
                cx.notify();
            }));
        let mut hide_field = TextField::new("conns-hide-rule", &self.conns_hide_query)
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .label("排除规则")
            .leading_icon(icon("block", 18., ColorRole::ON_SURFACE_VARIANT))
            .error(hide_error.is_some())
            .w_full();
        if let Some(error) = hide_error {
            hide_field = hide_field.supporting_text(error);
        }
        let content = div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(rem(24.))
            .py(rem(8.))
            .flex()
            .flex_col()
            .gap(rem(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .child(text(TypeRole::TitleSmall, ColorRole::ON_SURFACE, "刷新频率"))
                    .child(self.connections_refresh_select(cx)),
            )
            .child(
                div()
                    .h(px(1.))
                    .w_full()
                    .bg(color(ColorRole::OUTLINE_VARIANT)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .child(text(TypeRole::TitleSmall, ColorRole::ON_SURFACE, "排除连接"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(12.))
                            .child(
                                div().flex_1().min_w_0().child(text(
                                    TypeRole::BodyLarge,
                                    ColorRole::ON_SURFACE,
                                    "排除匹配",
                                )),
                            )
                            .child(hide_switch),
                    )
                    .child(input_context_menu(
                        "input-menu-conns-hide",
                        self.conns_hide_query.clone(),
                        hide_field,
                    )),
            )
            .child(
                div()
                    .h(px(1.))
                    .w_full()
                    .bg(color(ColorRole::OUTLINE_VARIANT)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .child(text(TypeRole::TitleSmall, ColorRole::ON_SURFACE, "缓存"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .gap(rem(8.))
                            .child(flush_dns)
                            .child(flush_fakeip),
                    ),
            );
        Some(
            MaterialSideSheet::new("conns-settings-sheet")
                .open(true)
                .modal(true)
                .contained(true)
                .headline("连接设置")
                .close_button("关闭")
                .width(rem(380.))
                .on_dismiss(dismiss)
                .child(content)
                .into_any_element(),
        )
    }

    fn connections_sort_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = CONN_SORTS
            .iter()
            .find(|(id, _)| *id == self.settings.conns_sort)
            .map(|(_, label)| *label)
            .unwrap_or("开始时间");
        let field_items = CONN_SORTS
            .iter()
            .map(|(id, name)| self.connections_sort_item(name, id, cx))
            .collect::<Vec<_>>();
        let menu = MaterialMenu::new("conns-sort-menu")
            .density(MenuDensity::Dense)
            .group(MenuGroup::new().label("排序字段").items(field_items));
        let sort_title: SharedString = label.into();
        let trigger = material_button("conns-sort", ButtonVariant::Outlined)
            .button_size(ButtonSize::Small)
            .icon(icon("sort", 18., ColorRole::ON_SURFACE_VARIANT))
            .accessibility_label(format!("排序：{label}"))
            .child(sort_title)
            .child(
                div().flex_none().ml(rem(2.)).child(
                    symbol("arrow_drop_down", false)
                        .size(rem(20.))
                        .color(color(ColorRole::ON_SURFACE_VARIANT)),
                ),
            );
        MenuPopup::new("conns-sort-popup", trigger, menu)
            .open(self.conns_sort_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.conns_sort_open = *open;
                cx.notify();
            }))
            .into_any_element()
    }

    fn connections_sort_item(
        &self,
        label: &'static str,
        value: &'static str,
        cx: &mut Context<Self>,
    ) -> MaterialMenuItem {
        let selected = self.settings.conns_sort == value;
        let view = cx.weak_entity();
        let mut item = MaterialMenuItem::new(label).selected(selected);
        if selected {
            item = item.trailing(symbol("check", false));
        }
        item.on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.conns_sort_open = false;
                if this.settings.conns_sort != value {
                    this.settings.conns_sort = value.to_string();
                    this.persist_settings();
                }
                cx.notify();
            });
        })
    }

    fn connections_sort_direction(&self, cx: &mut Context<Self>) -> AnyElement {
        let desc = self.settings.conns_sort_desc;
        let icon_name = if desc {
            "arrow_downward"
        } else {
            "arrow_upward"
        };
        let tip = if desc {
            "倒序（点击切换为正序）"
        } else {
            "正序（点击切换为倒序）"
        };
        MaterialTooltip::plain("conns-sort-dir-tip", tip)
            .trigger(
                IconButton::new("conns-sort-dir", symbol(icon_name, false), "切换排序方向")
                    .variant(IconButtonVariant::Outlined)
                    .selected(desc)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.settings.conns_sort_desc = !this.settings.conns_sort_desc;
                        this.persist_settings();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn connections_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let (down, down_unit) = split_bytes(self.conns.download_total);
        let (up, up_unit) = split_bytes(self.conns.upload_total);
        let (rate_down, rate_down_unit) = split_speed(self.rate_down);
        let (rate_up, rate_up_unit) = split_speed(self.rate_up);
        let query = self.conns_query.read(cx).value().trim().to_string();
        let include = QueryMatcher::search(&query, false);
        let include_active = include.active();
        let exclude = self.connections_exclude();
        let filtering = !query.is_empty() || exclude.is_some();
        let mut matching: Vec<&Connection> = self
            .conns
            .connections
            .iter()
            .filter(|conn| connection_matches(conn, &include) && !excluded_by(exclude.as_ref(), conn))
            .collect();
        sort_connections(
            &mut matching,
            &self.conn_speeds,
            &self.settings.conns_sort,
            self.settings.conns_sort_desc,
        );
        let matched = matching.len();
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let summary = hero(
            HeroTone::Neutral,
            vec![
                status_line(
                    if running {
                        ColorRole::SUCCESS
                    } else {
                        ColorRole::OUTLINE
                    },
                    muted,
                    if running { "内核运行中" } else { "内核未运行" },
                )
                .into_any_element(),
                text(
                    TypeRole::HeadlineMedium,
                    ColorRole::ON_SURFACE,
                    if filtering {
                        format!("{matched} / {total} 个活动连接")
                    } else {
                        format!("{total} 个活动连接")
                    },
                )
                .into_any_element(),
            ],
            vec![
                traffic_stat("arrow_downward", "下载总量", down, down_unit).into_any_element(),
                traffic_stat("arrow_upward", "上传总量", up, up_unit).into_any_element(),
                traffic_stat("arrow_downward", "下载速度", rate_down, rate_down_unit)
                    .into_any_element(),
                traffic_stat("arrow_upward", "上传速度", rate_up, rate_up_unit).into_any_element(),
            ],
        );
        let mut els = vec![summary.into_any_element()];
        if !running {
            els.push(
                empty("swap_vert", "内核未运行", "")
                .into_any_element(),
            );
            return els;
        }
        if total == 0 {
            els.push(
                empty(
                    "swap_vert",
                    "当前没有活动连接",
                    "新连接会在下次刷新时出现。",
                )
                .into_any_element(),
            );
            return els;
        }

        if matched == 0 {
            els.push(
                empty(
                    "search_off",
                    "没有匹配的连接",
                    "调整搜索条件或排除规则。",
                )
                .into_any_element(),
            );
            return els;
        }

        // One row per connection: where it went over how it was routed, its
        // traffic at the trailing edge, and a way to close it.
        let count = matched.min(SHOWN);
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let match_style = HighlightStyle {
            background_color: Some(color(ColorRole::TERTIARY_CONTAINER).into()),
            ..Default::default()
        };
        let rows = matching
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, conn)| {
                let meta = &conn.metadata;
                let network = meta.network.to_uppercase();
                let target_text = target(meta);
                let path_text = path_line(conn, meta);
                let target_highlights =
                    match_highlights(&target_text, &include, include_active, match_style);
                let path_highlights =
                    match_highlights(&path_text, &include, include_active, match_style);
                let network_highlights =
                    match_highlights(&network, &include, include_active, match_style);
                let title = div()
                    .flex()
                    .items_center()
                    .gap(rem(8.))
                    .min_w_0()
                    .child(latin(highlighted_line(
                        TypeRole::BodyLarge,
                        ColorRole::ON_SURFACE,
                        target_text,
                        target_highlights,
                    )))
                    .when(!network.is_empty(), move |d| {
                        d.child(highlighted_tag(network, network_highlights))
                    });
                let content = div()
                    .flex()
                    .flex_col()
                    .gap(rem(2.))
                    .child(title)
                    .child(latin(highlighted_line(
                        TypeRole::BodyMedium,
                        muted,
                        path_text,
                        path_highlights,
                    )))
                    .into_any_element();
                let speed = self.conn_speeds.get(&conn.id).copied().unwrap_or_default();
                let (down_rate, down_rate_unit) = split_speed(speed.down);
                let (up_rate, up_rate_unit) = split_speed(speed.up);
                let (total, total_unit) = split_bytes(conn.download.saturating_add(conn.upload));
                let speed_ink = if speed.down > 0.5 || speed.up > 0.5 {
                    ColorRole::PRIMARY
                } else {
                    muted
                };
                let traffic = div()
                    .flex_none()
                    .w(rem(196.))
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(rem(2.))
                    .pl(rem(12.))
                    .border_l_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .child(latin(text(
                        TypeRole::LabelLarge,
                        speed_ink,
                        format!("↓ {down_rate} {down_rate_unit} · ↑ {up_rate} {up_rate_unit}"),
                    )))
                    .child(latin(text(
                        TypeRole::BodyMedium,
                        muted,
                        format!("{total} {total_unit}"),
                    )));
                let id = conn.id.clone();
                let close = MaterialTooltip::plain(("close-conn-tip", i), "关闭连接").trigger(
                    IconButton::new(("close-conn", i), symbol("close", false), "关闭连接")
                        .on_click(click_action(cx, move |this| this.close_connection(id.clone()))),
                );
                list_row(
                    (i, count),
                    None,
                    content,
                    vec![
                        traffic.into_any_element(),
                        close.into_any_element(),
                    ],
                )
                .into_any_element()
            })
            .collect();
        els.push(segment_rows(rows).into_any_element());
        if matched > SHOWN {
            els.push(
                footnote(format!("仅显示前 {SHOWN} 条活动连接（匹配共 {matched} 条）。"))
                    .into_any_element(),
            );
        }
        els
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of gpui shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    fn conn(id: &str, host: &str, start: &str, download: u64, upload: u64) -> Connection {
        Connection {
            id: id.into(),
            upload,
            download,
            start: start.into(),
            metadata: ConnMetadata {
                host: host.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn sorts_connections_by_field_and_direction() {
        let a = conn("a", "alpha.com", "2026-01-01T00:00:01Z", 100, 50);
        let b = conn("b", "beta.com", "2026-01-01T00:00:03Z", 300, 10);
        let c = conn("c", "gamma.com", "2026-01-01T00:00:02Z", 200, 400);
        let speeds = HashMap::from([
            ("a".to_string(), ConnSpeed::rates(3., 10.)),
            ("b".to_string(), ConnSpeed::rates(1., 30.)),
            ("c".to_string(), ConnSpeed::rates(2., 20.)),
        ]);
        let ids = |field: &str, desc: bool| {
            let mut list = vec![&a, &b, &c];
            sort_connections(&mut list, &speeds, field, desc);
            list.iter().map(|conn| conn.id.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(ids("start", true), ["b", "c", "a"]);
        assert_eq!(ids("start", false), ["a", "c", "b"]);
        assert_eq!(ids("host", false), ["a", "b", "c"]);
        assert_eq!(ids("host", true), ["c", "b", "a"]);
        assert_eq!(ids("speed", true), ["b", "c", "a"]);
        assert_eq!(ids("total", true), ["c", "b", "a"]);
    }

    #[test]
    fn excludes_connections_by_regex() {
        let mut direct = conn("d", "alpha.example.com", "2026-01-01T00:00:00Z", 0, 0);
        direct.rule = "DIRECT".into();
        let mut proxied = conn("p", "proxy.example.com", "2026-01-01T00:00:01Z", 0, 0);
        proxied.rule = "Proxy".into();

        let direct_rule = connections_exclude_matcher(true, "DIRECT").expect("DIRECT rule");
        assert!(connection_matches(&direct, &direct_rule));
        assert!(!connection_matches(&proxied, &direct_rule));

        let lower = connections_exclude_matcher(true, "direct").expect("case-insensitive");
        assert!(connection_matches(&direct, &lower));

        let combined =
            connections_exclude_matcher(true, "DIRECT alpha").expect("all terms must hit");
        assert!(connection_matches(&direct, &combined));
        assert!(!connection_matches(&proxied, &combined));

        assert!(connections_exclude_matcher(false, "DIRECT").is_none());
        assert!(connections_exclude_matcher(true, "[").is_none());
        assert!(connections_exclude_matcher(true, "   ").is_none());
    }

    #[test]
    fn matches_connections_by_include_terms() {
        let mut conn = conn("c", "alpha.example.com", "2026-01-01T00:00:00Z", 0, 0);
        conn.metadata.process = "C:\\Program Files\\Browser\\chrome.exe".into();
        conn.rule = "Proxy".into();
        conn.chains = vec!["HK".into(), "Proxy".into()];

        assert!(connection_matches(
            &conn,
            &QueryMatcher::search("alpha", false)
        ));
        assert!(connection_matches(
            &conn,
            &QueryMatcher::search("chrome", false)
        ));
        assert!(connection_matches(
            &conn,
            &QueryMatcher::search("alpha -direct", false)
        ));
        assert!(!connection_matches(
            &conn,
            &QueryMatcher::search("alpha -proxy", false)
        ));
    }

    #[test]
    fn highlights_matching_terms_in_displayed_text() {
        let style = HighlightStyle {
            background_color: Some(gpui_kit::transparent_black().into()),
            ..Default::default()
        };
        let matcher = QueryMatcher::search("ALPHA -beta", false);
        let highlighted = match_highlights("Alpha.example.com", &matcher, matcher.active(), style);
        let ranges: Vec<Range<usize>> = highlighted.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![0..5]);
        assert_eq!(highlighted[0].1.background_color, style.background_color);
        assert_eq!(highlighted[0].1.font_weight, Some(FontWeight::SEMIBOLD));

        let excluded = match_highlights("beta.example.com", &matcher, matcher.active(), style);
        assert!(excluded.is_empty());

        let overlapping = QueryMatcher::search("alpha pha", false);
        let merged = match_highlights(
            "alpha.com",
            &overlapping,
            overlapping.active(),
            style,
        );
        let ranges: Vec<Range<usize>> = merged.iter().map(|(range, _)| range.clone()).collect();
        assert!(ranges.windows(2).all(|pair| pair[0].end <= pair[1].start));
        assert_eq!(ranges.first().map(|range| range.start), Some(0));
        assert_eq!(ranges.last().map(|range| range.end), Some(5));
    }

    #[test]
    fn counts_connections_after_exclusion() {
        let mut direct = conn("d", "alpha.example.com", "2026-01-01T00:00:00Z", 0, 0);
        direct.rule = "DIRECT".into();
        let mut proxied = conn("p", "proxy.example.com", "2026-01-01T00:00:01Z", 0, 0);
        proxied.rule = "Proxy".into();
        let conns = [direct, proxied];
        let count = |enabled: bool, rule: &str| {
            count_visible(&conns, connections_exclude_matcher(enabled, rule).as_ref())
        };

        assert_eq!(count(false, "DIRECT"), 2);
        assert_eq!(count(true, "DIRECT"), 1);
        assert_eq!(count(true, "["), 2);
        assert_eq!(count(true, "   "), 2);
    }
}
