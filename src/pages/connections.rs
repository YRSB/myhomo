use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::config::{split_bytes, split_speed};
use crate::ui::*;

/// The most connections the table draws.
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
        let show_kind = self.wide(860.);
        let mut header: Vec<AnyElement> = vec![head("目标", Col::Rest(220.)).into_any_element()];
        if show_kind {
            header.push(head("网络", Col::Fixed(128.)).into_any_element());
        }
        header.push(head("规则", Col::Rest(200.)).into_any_element());
        header.push(cell(Col::Fixed(136.), div()).into_any_element());
        header.push(cell(Col::Fixed(56.), div()).into_any_element());

        let rows = self
            .conns
            .connections
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, conn)| {
                let meta = &conn.metadata;
                let host = if !meta.host.is_empty() {
                    meta.host.clone()
                } else if meta.destination_ip.is_empty() {
                    "未知目标".to_string()
                } else {
                    meta.destination_ip.clone()
                };
                // What the target resolves to, or who connected.
                let detail = if !meta.process.is_empty() {
                    process_name(&meta.process).to_string()
                } else if !meta.destination_ip.is_empty() && meta.destination_ip != host {
                    if meta.destination_port.is_empty() {
                        meta.destination_ip.clone()
                    } else {
                        format!("{}:{}", meta.destination_ip, meta.destination_port)
                    }
                } else if !meta.source_ip.is_empty() {
                    format!("{}:{}", meta.source_ip, meta.source_port)
                } else {
                    String::new()
                };
                let target = cell(
                    Col::Rest(220.),
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(2.))
                        .child(name_line(TypeRole::BodyLarge, ColorRole::ON_SURFACE, host))
                        .when(!detail.is_empty(), |d| {
                            d.child(latin(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                detail,
                            )))
                        }),
                );
                let mut cells = vec![target.into_any_element()];
                if show_kind {
                    let network = match (meta.network.is_empty(), meta.kind.is_empty()) {
                        (true, true) => "—".to_string(),
                        (true, false) => meta.kind.clone(),
                        (false, true) => meta.network.to_uppercase(),
                        (false, false) => {
                            format!("{} · {}", meta.network.to_uppercase(), meta.kind)
                        }
                    };
                    cells.push(
                        cell(
                            Col::Fixed(128.),
                            latin(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                network,
                            )),
                        )
                        .into_any_element(),
                    );
                }
                let mut rule = conn.rule.clone();
                if !conn.rule_payload.is_empty() {
                    rule.push_str(&format!("({})", conn.rule_payload));
                }
                if rule.is_empty() {
                    rule = "未知规则".into();
                }
                // The chain from the rule's group down to the node that
                // carried the connection.
                let chain = conn
                    .chains
                    .iter()
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" → ");
                cells.push(
                    cell(
                        Col::Rest(200.),
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(2.))
                            .child(name_line(TypeRole::BodyMedium, ColorRole::ON_SURFACE, rule))
                            .when(!chain.is_empty(), |d| {
                                d.child(line(
                                    TypeRole::BodySmall,
                                    ColorRole::ON_SURFACE_VARIANT,
                                    chain,
                                ))
                            }),
                    )
                    .into_any_element(),
                );
                let (down, down_unit) = split_bytes(conn.download);
                let (up, up_unit) = split_bytes(conn.upload);
                let traffic = cell(
                    Col::Fixed(136.),
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(rem(2.))
                        .child(latin(text(
                            TypeRole::BodySmall,
                            ColorRole::ON_SURFACE_VARIANT,
                            format!("↓ {down} {down_unit}"),
                        )))
                        .child(latin(text(
                            TypeRole::BodySmall,
                            ColorRole::ON_SURFACE_VARIANT,
                            format!("↑ {up} {up_unit}"),
                        ))),
                );
                cells.push(traffic.into_any_element());
                let id = conn.id.clone();
                let close = IconButton::new(("close-conn", i), symbol("close", false), "关闭连接")
                    .on_click(click_action(cx, move |this| this.close_connection(id.clone())));
                cells.push(
                    cell(
                        Col::Fixed(56.),
                        div().flex().justify_end().child(
                            MaterialTooltip::plain(("close-conn-tip", i), "关闭连接")
                                .trigger(close),
                        ),
                    )
                    .into_any_element(),
                );
                table_row(cells, 60., None).into_any_element()
            })
            .collect();
        els.push(table(header, rows).into_any_element());
        if total > SHOWN {
            els.push(
                footnote(format!("仅显示前 {SHOWN} 条活动连接（共 {total} 条）。"))
                    .into_any_element(),
            );
        }
        els
    }
}
