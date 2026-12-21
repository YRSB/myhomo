use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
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

/// The connection's mark: a name lookup, or any other stream.
fn mark(meta: &ConnMetadata) -> (&'static str, Tint) {
    if matches!(meta.destination_port.as_str(), "53" | "853" | "5353") {
        ("dns", Tint::Green)
    } else {
        ("public", Tint::Blue)
    }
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
    let mut rule = conn.rule.clone();
    if !conn.rule_payload.is_empty() {
        rule = format!("{rule}({})", conn.rule_payload);
    }
    if rule.is_empty() {
        rule = "未知规则".into();
    }
    parts.push(rule);
    let mut line = parts.join(" · ");
    let chain = conn
        .chains
        .iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" → ");
    if !chain.is_empty() {
        line = format!("{line} → {chain}");
    }
    line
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

    fn connections_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let (down, down_unit) = split_bytes(self.conns.download_total);
        let (up, up_unit) = split_bytes(self.conns.upload_total);
        let (rate_down, rate_down_unit) = split_speed(self.rate_down);
        let (rate_up, rate_up_unit) = split_speed(self.rate_up);
        let query = self.conns_query.read(cx).value().trim().to_string();
        let matching: Vec<&Connection> = self
            .conns
            .connections
            .iter()
            .filter(|conn| connection_matches(conn, &query))
            .collect();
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
                    if running { "内核运行中 · 约每 1.5 秒刷新" } else { "内核未运行" },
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
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(12.))
            .child(
                div()
                    .w(rem(340.))
                    .max_w_full()
                    .child(input_context_menu(
                        "input-menu-conns-search",
                        self.conns_query.clone(),
                        search,
                    )),
            )
            .when(!query.is_empty(), |d| {
                d.child(text(
                    TypeRole::BodyMedium,
                    ColorRole::ON_SURFACE_VARIANT,
                    format!("匹配 {matched} / {total} 条"),
                ))
            });
        let mut els = vec![summary.into_any_element(), controls.into_any_element()];
        if !running {
            els.push(
                empty(
                    "swap_vert",
                    "内核未运行",
                    "启动内核后可用。",
                )
                .into_any_element(),
            );
            return els;
        }
        if total == 0 {
            els.push(
                empty(
                    "swap_vert",
                    "当前没有活动连接",
                    "新连接约 1.5 秒内出现。",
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
                let (icon_name, tint) = mark(meta);
                let leading =
                    tinted_icon(symbol(icon_name, false), tint, rem(40.)).into_any_element();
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
                let (down, down_unit) = split_bytes(conn.download);
                let (up, up_unit) = split_bytes(conn.upload);
                let traffic = div()
                    .flex_none()
                    .w(rem(104.))
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(latin(text(
                        TypeRole::BodySmall,
                        muted,
                        format!("↓ {down} {down_unit}"),
                    )))
                    .child(latin(text(
                        TypeRole::BodySmall,
                        muted,
                        format!("↑ {up} {up_unit}"),
                    )));
                let id = conn.id.clone();
                let close = MaterialTooltip::plain(("close-conn-tip", i), "关闭连接").trigger(
                    IconButton::new(("close-conn", i), symbol("close", false), "关闭连接")
                        .on_click(click_action(cx, move |this| this.close_connection(id.clone()))),
                );
                list_row(
                    (i, count),
                    Some(leading),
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
