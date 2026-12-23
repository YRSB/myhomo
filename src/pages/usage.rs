use std::collections::BTreeMap;

use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, SettingsPane};
use crate::backend::config::split_bytes;
use crate::backend::usage::{self, TrafficAmount, MAX_USAGE_DAYS};
use crate::ui::*;

const TOP_ROWS: usize = 8;

fn bytes_text(bytes: u64) -> String {
    let (value, unit) = split_bytes(bytes);
    format!("{value} {unit}")
}

fn traffic_stat(
    icon_name: &'static str,
    label: &'static str,
    bytes: u64,
) -> Div {
    let (value, unit) = split_bytes(bytes);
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

fn breakdown_section(
    icon_name: &'static str,
    title: &'static str,
    map: &BTreeMap<String, TrafficAmount>,
) -> AnyElement {
    let top = usage::top_entries(map, TOP_ROWS);
    let rows = if top.is_empty() {
        vec![
            setting_row(
                icon_name,
                "暂无记录",
                None,
                None,
            ),
        ]
    } else {
        top.into_iter()
            .map(|(name, amount)| {
                setting_row(
                    icon_name,
                    name.to_string(),
                    Some(
                        format!(
                            "下载 {} · 上传 {}",
                            bytes_text(amount.download),
                            bytes_text(amount.upload)
                        )
                        .into(),
                    ),
                    Some(
                        latin(text(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE,
                            bytes_text(amount.total()),
                        ))
                        .into_any_element(),
                    ),
                )
            })
            .collect()
    };
    section(title).child(group(rows)).into_any_element()
}

impl Myhomo {
    pub(crate) fn page_usage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let today = usage::today_key();
        let day = self.usage.days.get(&today).cloned().unwrap_or_default();
        let total = self.usage.total();
        let enabled = self.settings.traffic_statistics;
        let only_proxy = self.settings.traffic_only_proxy;

        let settings = material_button("usage-settings", ButtonVariant::Text)
            .button_size(ButtonSize::Small)
            .icon(icon("settings", 18., ColorRole::ON_SURFACE_VARIANT))
            .label("设置")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.settings_pane = SettingsPane::System;
                this.settings_pane_open = true;
                this.go("settings", cx);
            }));

        let summary = hero(
            HeroTone::Neutral,
            vec![
                status_line(
                    if enabled {
                        ColorRole::SUCCESS
                    } else {
                        ColorRole::OUTLINE
                    },
                    ColorRole::ON_SURFACE_VARIANT,
                    if enabled { "正在记录" } else { "统计已关闭" },
                )
                .into_any_element(),
                text(
                    TypeRole::HeadlineMedium,
                    ColorRole::ON_SURFACE,
                    format!("今日 {}", bytes_text(day.total())),
                )
                .into_any_element(),
                lede(if only_proxy {
                    format!(
                        "{today} · 近 {} 天 {} · 仅统计代理流量",
                        MAX_USAGE_DAYS,
                        bytes_text(total.total())
                    )
                } else {
                    format!(
                        "{today} · 近 {} 天 {}",
                        MAX_USAGE_DAYS,
                        bytes_text(total.total())
                    )
                })
                .into_any_element(),
            ],
            vec![
                traffic_stat("arrow_downward", "今日下载", day.download).into_any_element(),
                traffic_stat("arrow_upward", "今日上传", day.upload).into_any_element(),
                traffic_stat("database", "近 30 天下载", total.download).into_any_element(),
                traffic_stat("database", "近 30 天上传", total.upload).into_any_element(),
            ],
        );

        let mut body: Vec<AnyElement> = vec![summary.into_any_element()];
        if !enabled {
            body.push(
                notice_banner(
                    "usage-disabled",
                    NoticeKind::Info,
                    "流量统计已关闭，开启后开始记录新的流量；此前数据仍保留。",
                )
                .into_any_element(),
            );
        }
        if day.total() == 0 {
            body.push(
                empty(
                    "monitoring",
                    "今日暂无流量记录",
                    if enabled {
                        "运行内核并产生流量后，会按节点、应用与域名汇总到本机。"
                    } else {
                        "可在设置 → 系统设置中开启流量统计。"
                    },
                )
                .into_any_element(),
            );
        } else {
            body.push(breakdown_section("hub", "今日节点", &day.nodes));
            body.push(breakdown_section("apps", "今日应用", &day.apps));
            body.push(breakdown_section("language", "今日域名", &day.domains));
        }

        let history: Vec<AnyElement> = self
            .usage
            .days
            .iter()
            .rev()
            .filter(|(_, entry)| entry.total() > 0)
            .take(7)
            .map(|(date, entry)| {
                setting_row(
                    "calendar_month",
                    date.clone(),
                    Some(
                        format!(
                            "下载 {} · 上传 {}",
                            bytes_text(entry.download),
                            bytes_text(entry.upload)
                        )
                        .into(),
                    ),
                    Some(
                        latin(text(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE,
                            bytes_text(entry.total()),
                        ))
                        .into_any_element(),
                    ),
                )
            })
            .collect();
        if !history.is_empty() {
            body.push(section("近 7 天").child(group(history)).into_any_element());
        }
        body.push(
            footnote("数据仅保存在本机 usage.json；只统计采样到的活动连接，不包含应用退出期间的流量。")
                .into_any_element(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "流量统计",
                is_scrolled(&self.scrolls.usage),
                vec![settings.into_any_element()],
            ))
            .child(page_body_items(&self.scrolls.usage, body))
            .into_any_element()
    }
}
