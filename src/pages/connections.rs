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
                    format!("{total} 个活动连接"),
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
        let mut els = vec![
            lede("实时查看经过内核的连接与流量，可关闭单条或全部连接。").into_any_element(),
            summary.into_any_element(),
        ];
        if !running {
            els.push(
                empty(
                    "swap_vert",
                    "内核未运行",
                    "启动内核后，经过它的连接会显示在这里。",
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
                    "新连接会在约 1.5 秒内出现在这里。",
                )
                .into_any_element(),
            );
            return els;
        }

        // One row per connection: where it went over how it was routed, its
        // traffic at the trailing edge, and a way to close it.
        let count = total.min(SHOWN);
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let rows = self
            .conns
            .connections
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
        if total > SHOWN {
            els.push(
                footnote(format!("仅显示前 {SHOWN} 条活动连接（共 {total} 条）。"))
                    .into_any_element(),
            );
        }
        els
    }
}
