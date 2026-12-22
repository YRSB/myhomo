use std::cmp::Ordering;
use std::collections::HashMap;

use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{
    CONN_REFRESH_OPTIONS, CONN_SORTS, ConnSpeed, DEFAULT_CONN_REFRESH_MS, Myhomo,
};
use crate::backend::api::{ConnMetadata, Connection};
use crate::backend::config::{split_bytes, split_speed};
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

/// Whitespace-separated search over a connection: terms match anywhere in
/// its target, process, rule, chains or addresses; a leading `-` excludes.
fn connection_matches(conn: &Connection, query: &str) -> bool {
    let tokens: Vec<(String, bool)> = query
        .split_whitespace()
        .filter_map(|raw| {
            let (excluded, term) = match raw.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest),
                _ => (false, raw),
            };
            (!term.is_empty()).then(|| (term.to_lowercase(), excluded))
        })
        .collect();
    if tokens.is_empty() {
        return true;
    }
    let meta = &conn.metadata;
    let haystack = [
        target(meta),
        meta.host.clone(),
        meta.destination_ip.clone(),
        meta.destination_port.clone(),
        meta.source_ip.clone(),
        meta.source_port.clone(),
        meta.process.clone(),
        process_name(&meta.process).to_string(),
        meta.network.clone(),
        meta.kind.clone(),
        conn.rule.clone(),
        conn.rule_payload.clone(),
        conn.chains.join(" "),
    ]
    .join("
")
    .to_lowercase();
    tokens
        .iter()
        .all(|(term, excluded)| haystack.contains(term) != *excluded)
}

impl Myhomo {
    pub(crate) fn page_connections(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.connections_body(cx);
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let actions = vec![
            self.connections_search(cx),
            self.connections_sort_popup(cx),
            self.connections_sort_direction(cx),
            self.connections_refresh_select(cx),
            MaterialTooltip::plain("refresh-conns-tip", "刷新连接")
                .trigger(
                    IconButton::new("refresh-conns", symbol("refresh", false), "刷新连接")
                        .disabled(!running)
                        .on_click(click_action(cx, |this| this.refresh_connections())),
                )
                .into_any_element(),
            busy_button(
                "flush-dns-cache",
                ButtonVariant::Tonal,
                icon("dns", 18., ColorRole::PRIMARY),
                "清空 DNS 缓存",
                self.dns_cache_busy,
                cx,
            )
            .disabled(!running || self.dns_cache_busy)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.clear_dns_cache(cx);
            }))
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
            .width(132.)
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
        let mut matching: Vec<&Connection> = self
            .conns
            .connections
            .iter()
            .filter(|conn| connection_matches(conn, &query))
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
                    if query.is_empty() {
                        format!("{total} 个活动连接")
                    } else {
                        format!("{matched} / {total} 个活动连接")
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
            let detail = if self.settings.conns_refresh_ms == 0 {
                "点击刷新按钮查看新连接。"
            } else {
                "新连接会在下次刷新时出现。"
            };
            els.push(
                empty(
                    "swap_vert",
                    "当前没有活动连接",
                    detail,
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
                    "尝试其他关键词，或用 -词 排除。",
                )
                .into_any_element(),
            );
            return els;
        }

        // One row per connection: where it went over how it was routed, its
        // traffic at the trailing edge, and a way to close it.
        let count = matched.min(SHOWN);
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let rows = matching
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, conn)| {
                let meta = &conn.metadata;
                let network = meta.network.to_uppercase();
                let title = div()
                    .flex()
                    .items_center()
                    .gap(rem(8.))
                    .min_w_0()
                    .child(name_line(TypeRole::BodyLarge, ColorRole::ON_SURFACE, target(meta)))
                    .when(!network.is_empty(), |d| d.child(tag(network)));
                let content = div()
                    .flex()
                    .flex_col()
                    .gap(rem(2.))
                    .child(title)
                    .child(latin(line(TypeRole::BodyMedium, muted, path_line(conn, meta))))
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
}
