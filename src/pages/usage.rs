use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::{Color, Scheme};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, SettingsPane};
use crate::backend::config::split_bytes;
use crate::backend::usage::{
    self, TrafficAmount, UsageDimension, UsageFilter, UsageRange, UsageSort,
};
use crate::ui::*;

const TOP_ROWS: usize = 12;
/// Visual gap between chart bars; each bar's hover target absorbs half of it.
const BAR_GAP: f32 = 3.;
const MAX_BAR_WIDTH: f32 = 44.;
const DOWNLOAD_ROLE: ColorRole = ColorRole::PRIMARY;
const UPLOAD_ROLE_CANDIDATES: [ColorRole; 3] = [
    ColorRole::TERTIARY,
    ColorRole::WARNING,
    ColorRole::INFO,
];
const RANGES: [UsageRange; 3] = [UsageRange::Today, UsageRange::Last7, UsageRange::Last30];
const DIMENSIONS: [UsageDimension; 3] = [
    UsageDimension::Nodes,
    UsageDimension::Apps,
    UsageDimension::Domains,
];
const SORTS: [UsageSort; 4] = [
    UsageSort::Total,
    UsageSort::Download,
    UsageSort::Upload,
    UsageSort::Name,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsageChart {
    Main,
    Drilldown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UsageBarHover {
    pub chart: UsageChart,
    pub index: usize,
}

/// Download stays on the theme's primary; upload takes the theme role farthest
/// in hue among the candidates so green or teal accents cannot merge the two.
#[derive(Clone, Copy)]
struct UsageChartColors {
    download: ColorRole,
    upload: ColorRole,
}

impl UsageChartColors {
    fn for_scheme(scheme: &Scheme) -> Self {
        let download_hue = hue_degrees(scheme.get(DOWNLOAD_ROLE));
        let mut upload = UPLOAD_ROLE_CANDIDATES[0];
        let mut best_delta = f32::MIN;
        for role in UPLOAD_ROLE_CANDIDATES {
            let delta = hue_distance(download_hue, hue_degrees(scheme.get(role)));
            if delta > best_delta {
                best_delta = delta;
                upload = role;
            }
        }
        Self {
            download: DOWNLOAD_ROLE,
            upload,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UsageBarFocus {
    Hour(u8),
    Day(String),
}

fn range_id(range: UsageRange) -> &'static str {
    match range {
        UsageRange::Today => "today",
        UsageRange::Last7 => "last7",
        UsageRange::Last30 => "last30",
    }
}

fn dimension_id(dimension: UsageDimension) -> &'static str {
    match dimension {
        UsageDimension::Nodes => "nodes",
        UsageDimension::Apps => "apps",
        UsageDimension::Domains => "domains",
    }
}

fn bytes_text(bytes: u64) -> String {
    let (value, unit) = split_bytes(bytes);
    format!("{value} {unit}")
}

/// A signed relative change from `previous` to `current`, or an honest
/// "无可比数据" when there is no prior baseline.
fn format_change(current: u64, previous: u64) -> String {
    if previous == 0 {
        return "无可比数据".to_string();
    }
    let change = (current as f64 - previous as f64) / previous as f64 * 100.0;
    if change.abs() < 0.05 {
        "0.0%".to_string()
    } else {
        format!("{change:+.1}%")
    }
}

fn share_percent(amount: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        amount as f64 / total as f64 * 100.0
    }
}

fn percent_text(percent: f64) -> String {
    format!("{percent:.1}%")
}

fn short_point_label(label: &str) -> String {
    if label.len() == 10 && label.as_bytes().get(4) == Some(&b'-') {
        label[5..].to_string()
    } else {
        label.to_string()
    }
}

fn hue_degrees(color: Color) -> f32 {
    let (r, g, b) = (color.r, color.g, color.b);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let span = high - low;
    if span < f32::EPSILON {
        return 0.0;
    }
    let mut hue = if high == r {
        (g - b) / span + if g < b { 6.0 } else { 0.0 }
    } else if high == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    hue *= 60.0;
    if hue < 0.0 {
        hue += 360.0;
    }
    hue
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let delta = (a - b).abs();
    delta.min(360.0 - delta)
}

fn traffic_stat(
    icon_name: &'static str,
    label: &'static str,
    value: impl Into<SharedString>,
    unit: impl Into<SharedString>,
) -> Div {
    let value = value.into();
    let unit = unit.into();
    let show_unit = !unit.as_ref().is_empty();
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
                .when(show_unit, |d| {
                    d.child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        unit,
                    ))
                }),
        )
}

fn traffic_amount_stat(icon_name: &'static str, label: &'static str, bytes: u64) -> Div {
    let (value, unit) = split_bytes(bytes);
    traffic_stat(icon_name, label, value, unit)
}

fn legend_item(label: &'static str, role: ColorRole) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rem(6.))
        .child(div().flex_none().size(rem(8.)).rounded_full().bg(color(role)))
        .child(text(TypeRole::LabelSmall, ColorRole::ON_SURFACE_VARIANT, label))
}

fn bar_chart(
    chart: UsageChart,
    tip_id: &'static str,
    column_id: &'static str,
    points: &[(String, TrafficAmount)],
    colors: UsageChartColors,
    focus_keys: &[UsageBarFocus],
    hovered_index: Option<usize>,
    selected_index: Option<usize>,
    allow_select: bool,
    height: f32,
    max_bar_width: Option<f32>,
    cx: &mut Context<Myhomo>,
) -> Div {
    let max = points
        .iter()
        .map(|(_, amount)| amount.total())
        .max()
        .unwrap_or(0);
    let bars = points
        .iter()
        .enumerate()
        .map(|(index, (label, amount))| {
            let mut column = div()
                .w_full()
                .h(rem(height))
                .flex()
                .flex_col()
                .justify_end();
            if let Some(width) = max_bar_width {
                column = column.max_w(rem(width)).mx_auto();
            }
            if amount.total() == 0 || max == 0 {
                column = column.child(
                    div()
                        .w_full()
                        .h(px(2.))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)),
                );
            } else {
                let upload = (amount.upload as f64 / max as f64 * height as f64) as f32;
                let download = (amount.download as f64 / max as f64 * height as f64) as f32;
                if amount.upload > 0 {
                    column = column.child(
                        div()
                            .w_full()
                            .h(rem(upload))
                            .bg(color(colors.upload)),
                    );
                }
                if amount.download > 0 {
                    column = column.child(
                        div()
                            .w_full()
                            .h(rem(download))
                            .bg(color(colors.download)),
                    );
                }
            }
            let supporting = if amount.total() == 0 {
                "无流量".to_string()
            } else {
                format!(
                    "下载 {} · 上传 {} · 合计 {}",
                    bytes_text(amount.download),
                    bytes_text(amount.upload),
                    bytes_text(amount.total())
                )
            };
            let focus_index = hovered_index.or(selected_index);
            let dimmed = focus_index.is_some_and(|focus| focus != index);
            let selected = selected_index == Some(index);
            let hovered = hovered_index == Some(index);
            let hover_key = UsageBarHover { chart, index };
            let mut hit = div()
                .id((column_id, index))
                .w_full()
                .h(rem(height))
                .px(rem(BAR_GAP / 2.))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    let next = (*hovered).then_some(hover_key);
                    let changed = match next {
                        Some(key) => this.usage_bar_hover != Some(key),
                        None => this.usage_bar_hover == Some(hover_key),
                    };
                    if changed {
                        this.usage_bar_hover = next;
                        cx.notify();
                    }
                }))
                .child(
                    column
                        .rounded_t(rem(4.))
                        .opacity(if dimmed { 0.28 } else { 1.0 })
                        .when(selected, |column| {
                            column.bg(color(ColorRole::SECONDARY_CONTAINER).opacity(0.45))
                        })
                        .when(hovered, |column| {
                            column.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                        }),
                );
            if allow_select && amount.total() > 0 {
                if let Some(focus_key) = focus_keys.get(index).cloned() {
                    hit = hit.cursor_pointer().on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if this.usage_bar_focus.as_ref() == Some(&focus_key) {
                                this.usage_bar_focus = None;
                            } else {
                                this.usage_bar_focus = Some(focus_key.clone());
                            }
                            this.usage_show_all = false;
                            cx.notify();
                        },
                    ));
                }
            }
            div()
                .flex_1()
                .min_w_0()
                .h(rem(height))
                .child(
                    MaterialTooltip::rich((tip_id, index), supporting)
                        .subhead(label.clone())
                        .show_delay(std::time::Duration::ZERO)
                        .hide_delay(std::time::Duration::ZERO)
                        .trigger(hit),
                )
        })
        .collect::<Vec<_>>();
    div()
        .flex()
        .items_end()
        .w_full()
        .h(rem(height))
        .children(bars)
}

fn axis_labels(labels: &[String]) -> Div {
    div()
        .flex()
        .justify_between()
        .w_full()
        .mt(rem(6.))
        .children(labels.iter().map(|label| {
            text(TypeRole::LabelSmall, ColorRole::ON_SURFACE_VARIANT, label.clone())
        }))
}

fn breakdown_content(name: impl Into<SharedString>, supporting: String) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .child(latin(text(
            TypeRole::BodyLarge,
            ColorRole::ON_SURFACE,
            name,
        )))
        .child(line(
            TypeRole::BodyMedium,
            ColorRole::ON_SURFACE_VARIANT,
            supporting,
        ))
        .into_any_element()
}

fn share_bar(fraction: f64) -> Div {
    let width = (fraction.clamp(0.0, 1.0) as f32) * 96.0;
    div()
        .flex_none()
        .w(rem(96.))
        .h(rem(6.))
        .rounded_full()
        .bg(color(ColorRole::OUTLINE_VARIANT))
        .overflow_hidden()
        .child(
            div()
                .w(rem(width))
                .h_full()
                .rounded_full()
                .bg(color(ColorRole::PRIMARY)),
        )
}

fn share_trailing(
    amount: &TrafficAmount,
    total: u64,
    action: Option<AnyElement>,
) -> Vec<AnyElement> {
    let percent = share_percent(amount.total(), total);
    let mut items = vec![
        text(TypeRole::LabelMedium, ColorRole::ON_SURFACE_VARIANT, percent_text(percent))
            .w(rem(48.))
            .text_right()
            .into_any_element(),
        share_bar(percent / 100.0).into_any_element(),
        latin(text(
            TypeRole::BodyMedium,
            ColorRole::ON_SURFACE,
            bytes_text(amount.total()),
        ))
        .into_any_element(),
    ];
    if let Some(action) = action {
        items.push(action);
    }
    vec![div()
        .flex()
        .items_center()
        .gap(rem(12.))
        .children(items)
        .into_any_element()]
}

fn breakdown_supporting(
    amount: &TrafficAmount,
    total: u64,
    previous: Option<u64>,
) -> String {
    let mut supporting = format!(
        "下载 {} · 上传 {} · 占比 {}",
        bytes_text(amount.download),
        bytes_text(amount.upload),
        percent_text(share_percent(amount.total(), total))
    );
    if let Some(previous) = previous {
        supporting.push_str(&format!(
            " · 较前 7 天 {}",
            format_change(amount.total(), previous)
        ));
    }
    supporting
}

fn scoped_breakdown_view(
    usage: &usage::TrafficUsage,
    today: &str,
    dates: &[String],
    is_today: bool,
    filter: UsageFilter,
    dim: UsageDimension,
    bar_focus: Option<&UsageBarFocus>,
) -> usage::BreakdownView {
    match bar_focus {
        Some(UsageBarFocus::Hour(hour)) if is_today => {
            usage::hour_breakdown_view(usage, today, *hour, filter, dim)
        }
        Some(UsageBarFocus::Day(date)) => {
            usage::breakdown_view(usage, std::slice::from_ref(date), filter, dim)
        }
        _ => usage::breakdown_view(usage, dates, filter, dim),
    }
}

impl Myhomo {
    pub(crate) fn page_usage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (today, now_hour) = usage::now_day_hour();
        let range = self.usage_range;
        let chart_colors = UsageChartColors::for_scheme(&self.target_scheme(cx));
        let dim = self.usage_dimension;
        let sort = self.usage_sort;
        let show_all = self.usage_show_all;
        let bar_focus = self.usage_bar_focus.clone();
        let bar_hover = self.usage_bar_hover;
        let enabled = self.settings.traffic_statistics;
        let filter = if self.settings.traffic_only_proxy {
            UsageFilter::ProxyOnly
        } else {
            UsageFilter::All
        };
        let dates = usage::recent_dates(&today, range);
        let range_total = usage::range_total(&self.usage, range, filter, &today, now_hour);
        let all_range_total = usage::range_total(&self.usage, range, UsageFilter::All, &today, now_hour);
        let total_bytes = range_total.amount.total();
        let grand_total = self.usage.total().total();
        let any_legacy = dates
            .iter()
            .any(|date| self.usage.days.get(date).is_some_and(|day| day.legacy));
        let query = self.usage_query.read(cx).value().to_string();
        let query_lower = query.trim().to_lowercase();

        let export = material_button("usage-export", ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(icon("download", 18., ColorRole::PRIMARY))
            .label("导出 CSV")
            .disabled(total_bytes == 0 || self.usage_export_busy)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.export_usage(window, cx);
            }));
        let clear = material_button("usage-clear", ButtonVariant::Tonal)
            .tone(ButtonTone::Danger)
            .button_size(ButtonSize::Small)
            .icon(icon("delete", 18., ColorRole::ON_ERROR_CONTAINER))
            .label("清除数据")
            .disabled(grand_total == 0)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.confirm_clear_usage = true;
                cx.notify();
            }));
        let settings = MaterialTooltip::plain("usage-settings-tip", "设置").trigger(
            IconButton::new("usage-settings", symbol("settings", false), "设置")
                .variant(IconButtonVariant::Tonal)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.settings_pane = SettingsPane::Traffic;
                    this.settings_pane_open = true;
                    this.go("settings", cx);
                })),
        );

        let range_group = ConnectedButtonGroup::new("usage-range", "统计范围")
            .options(RANGES.iter().map(|range| (range_id(*range), range.label())))
            .button_size(ButtonSize::Small)
            .selected(range_id(range))
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                let Some(next) = RANGES
                    .iter()
                    .copied()
                    .find(|candidate| range_id(*candidate) == value.as_ref())
                else {
                    return;
                };
                if this.usage_range != next {
                    this.usage_range = next;
                    this.usage_show_all = false;
                    this.usage_selected = None;
                    this.usage_bar_focus = None;
                    this.usage_bar_hover = None;
                }
                cx.notify();
            }));

        let is_today = range == UsageRange::Today;
        let points: Vec<(String, TrafficAmount)> = if is_today {
            usage::hourly_points(&self.usage, &today, filter)
        } else {
            usage::daily_points(&self.usage, &dates, filter)
        };
        let hourly_sum: u64 = if is_today {
            points.iter().map(|(_, amount)| amount.total()).sum()
        } else {
            0
        };
        let legacy_hours = is_today && total_bytes > 0 && hourly_sum == 0;
        let peak_info = usage::peak(&points);
        let main_focus_keys: Vec<UsageBarFocus> = if is_today {
            (0..points.len())
                .map(|index| UsageBarFocus::Hour(index as u8))
                .collect()
        } else {
            points
                .iter()
                .map(|(label, _)| UsageBarFocus::Day(label.clone()))
                .collect()
        };
        let main_selected = bar_focus.as_ref().and_then(|focus| {
            main_focus_keys.iter().position(|key| key == focus)
        });
        let main_hovered = bar_hover
            .filter(|hovered| hovered.chart == UsageChart::Main)
            .map(|hovered| hovered.index);

        let filter_part = if filter == UsageFilter::ProxyOnly {
            format!("{} · ", filter.label())
        } else {
            String::new()
        };
        let mut lede_text = format!(
            "{today} · {filter_part}下载 {} · 上传 {}",
            bytes_text(range_total.amount.download),
            bytes_text(range_total.amount.upload)
        );
        if range != UsageRange::Last30 {
            match &range_total.previous {
                Some(previous) => lede_text.push_str(&format!(
                    " · 较{} {}",
                    range_total.previous_label,
                    format_change(total_bytes, previous.total())
                )),
                None => lede_text.push_str(&format!(
                    " · {}暂无数据",
                    range_total.previous_label
                )),
            }
        }

        let peak_value = match &peak_info {
            Some((index, _)) => short_point_label(&points[*index].0),
            None => "暂无".to_string(),
        };
        let peak_unit = String::new();
        let mut trailing = vec![
            traffic_amount_stat("arrow_downward", "下载", range_total.amount.download)
                .into_any_element(),
            traffic_amount_stat("arrow_upward", "上传", range_total.amount.upload)
                .into_any_element(),
            traffic_stat("speed", "峰值", peak_value, peak_unit).into_any_element(),
        ];
        if range != UsageRange::Today {
            let days = range.day_count().max(1) as u64;
            trailing.push(
                traffic_amount_stat("calendar_month", "日均", total_bytes / days)
                    .into_any_element(),
            );
        }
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
                    format!("{} {}", range.label(), bytes_text(total_bytes)),
                )
                .into_any_element(),
                lede(lede_text).into_any_element(),
            ],
            trailing,
        );

        let trend_title = if is_today { "时段分布" } else { "每日趋势" };
        let subline = match &peak_info {
            Some((index, amount)) => format!(
                "峰值 {} · {}",
                short_point_label(&points[*index].0),
                bytes_text(amount.total())
            ),
            None => "峰值 暂无".to_string(),
        };
        let trend_header = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(rem(12.))
            .child(text(TypeRole::TitleMedium, ColorRole::ON_SURFACE, trend_title))
            .child(text(
                TypeRole::BodySmall,
                ColorRole::ON_SURFACE_VARIANT,
                subline,
            ))
            .child(div().flex_1())
            .child(legend_item("下载", chart_colors.download))
            .child(legend_item("上传", chart_colors.upload));
        let mut trend_card = div()
            .rounded(rem(20.))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .p(rem(20.))
            .flex()
            .flex_col()
            .gap(rem(12.))
            .child(trend_header);
        if legacy_hours {
            trend_card = trend_card.child(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                "该日数据来自旧版本，未记录小时分布。",
            ));
        } else {
            let labels: Vec<String> = if is_today {
                [0usize, 6, 12, 18, 23]
                    .iter()
                    .filter_map(|index| points.get(*index).map(|(label, _)| label.clone()))
                    .collect()
            } else {
                let len = points.len();
                if len == 0 {
                    Vec::new()
                } else {
                    let mut indexes = vec![0, len / 2, len - 1];
                    indexes.sort_unstable();
                    indexes.dedup();
                    indexes
                        .into_iter()
                        .map(|index| short_point_label(&points[index].0))
                        .collect()
                }
            };
            trend_card = trend_card
                .child(bar_chart(
                    UsageChart::Main,
                    "usage-range-tip",
                    "usage-range-bar",
                    &points,
                    chart_colors,
                    &main_focus_keys,
                    main_hovered,
                    main_selected,
                    true,
                    160.,
                    None,
                    cx,
                ))
                .child(axis_labels(&labels));
        }

        let scoped_hour = match &bar_focus {
            Some(UsageBarFocus::Hour(hour)) if is_today => Some(*hour),
            _ => None,
        };
        let hour_details_missing = scoped_hour.is_some_and(|hour| {
            self.usage
                .days
                .get(&today)
                .is_some_and(|day| !day.hour_breakdown_available(hour, filter))
        });
        let view = scoped_breakdown_view(
            &self.usage,
            &today,
            &dates,
            is_today,
            filter,
            dim,
            bar_focus.as_ref(),
        );
        let previous_view = if bar_focus.is_none() && range == UsageRange::Last7 {
            usage::previous_dates(&today, range)
                .map(|previous_dates| usage::breakdown_view(&self.usage, &previous_dates, filter, dim))
        } else {
            None
        };
        let total = view.total.total();
        let mut sorted_entries = view.entries.clone();
        usage::sort_breakdown(&mut sorted_entries, sort);
        let matching: Vec<(String, TrafficAmount)> = if query_lower.is_empty() {
            sorted_entries
        } else {
            sorted_entries
                .into_iter()
                .filter(|(name, _)| name.to_lowercase().contains(&query_lower))
                .collect()
        };
        let (displayed, hidden): (Vec<(String, TrafficAmount)>, Vec<(String, TrafficAmount)>) =
            if query_lower.is_empty() && !show_all && matching.len() > TOP_ROWS {
                (
                    matching[..TOP_ROWS].to_vec(),
                    matching[TOP_ROWS..].to_vec(),
                )
            } else {
                (matching, Vec::new())
            };
        let hidden_sum = hidden.iter().fold(TrafficAmount::default(), |mut sum, (_, amount)| {
            sum.add_amount(amount);
            sum
        });
        let show_other =
            view.other.total() > 0 && (query_lower.is_empty() || query_lower.contains("其他"));
        let search_empty =
            !query_lower.is_empty() && displayed.is_empty() && !show_other;
        let row_count = displayed.len()
            + usize::from(!hidden.is_empty())
            + usize::from(show_other);

        let dimension_group = ConnectedButtonGroup::new("usage-dimension", "统计维度")
            .options(DIMENSIONS.iter().map(|dimension| (dimension_id(*dimension), dimension.label())))
            .button_size(ButtonSize::Small)
            .selected(dimension_id(dim))
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                let Some(next) = DIMENSIONS
                    .iter()
                    .copied()
                    .find(|candidate| dimension_id(*candidate) == value.as_ref())
                else {
                    return;
                };
                if this.usage_dimension != next {
                    this.usage_dimension = next;
                    this.usage_selected = None;
                }
                cx.notify();
            }));
        let search = SearchField::new(&self.usage_query)
            .id("usage-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-usage-search", symbol("close", false), "清除搜索")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.usage_query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        })),
                )
            });
        let search_wrap = div()
            .w(rem(240.))
            .max_w_full()
            .child(input_context_menu(
                "input-menu-usage-search",
                self.usage_query.clone(),
                search,
            ));
        let sort_index = SORTS.iter().position(|candidate| *candidate == sort).unwrap_or(0);
        let sort_select = ExposedDropdown::new("usage-sort-select", "排序")
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .show_label(true)
            .width(150.)
            .options(SORTS.iter().map(|candidate| candidate.label()))
            .selected(Some(sort_index))
            .open(self.usage_sort_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.usage_sort_open = *open;
                cx.notify();
            }))
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                if let Some(next) = SORTS.get(*index) {
                    this.usage_sort = *next;
                }
                cx.notify();
            }));
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(12.))
            .child(dimension_group)
            .child(search_wrap)
            .child(sort_select);
        let focus_label = match &bar_focus {
            Some(UsageBarFocus::Hour(hour)) if is_today => {
                Some(format!("时段 {hour:02}:00"))
            }
            Some(UsageBarFocus::Day(date)) => Some(format!("日期 {date}")),
            _ => None,
        };
        let filter_row = focus_label.as_ref().map(|label| {
            let clear_focus =
                material_button("usage-clear-bar-focus", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .label("查看全部")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.usage_bar_focus = None;
                        this.usage_show_all = false;
                        cx.notify();
                    }));
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rem(8.))
                .child(text(
                    TypeRole::LabelMedium,
                    ColorRole::PRIMARY,
                    format!("已筛选：{label}"),
                ))
                .child(clear_focus)
        });

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut place = 0usize;
        if !search_empty {
            for (name, amount) in &displayed {
                let previous = previous_view.as_ref().and_then(|previous_view| {
                    previous_view
                        .entries
                        .iter()
                        .find(|(previous_name, _)| previous_name == name)
                        .map(|(_, previous_amount)| previous_amount.total())
                });
                let supporting = breakdown_supporting(amount, total, previous);
                let trend_name = name.clone();
                let trend = material_button(("usage-trend", place), ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .label("趋势")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.usage_selected = Some(trend_name.clone());
                        cx.notify();
                    }));
                rows.push(
                    list_row(
                        (place, row_count),
                        None,
                        breakdown_content(name.clone(), supporting),
                        share_trailing(amount, total, Some(trend.into_any_element())),
                    )
                    .into_any_element(),
                );
                place += 1;
            }
            if !hidden.is_empty() {
                let supporting = breakdown_supporting(&hidden_sum, total, None);
                let expand = material_button("usage-expand-all", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .label("展开全部")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.usage_show_all = true;
                        cx.notify();
                    }));
                rows.push(
                    list_row(
                        (place, row_count),
                        None,
                        breakdown_content(format!("其余 {} 项", hidden.len()), supporting),
                        share_trailing(
                            &hidden_sum,
                            total,
                            Some(expand.into_any_element()),
                        ),
                    )
                    .into_any_element(),
                );
                place += 1;
            }
            if show_other {
                rows.push(
                    list_row(
                        (place, row_count),
                        None,
                        breakdown_content("其他", "未采样连接与已归并小项".to_string()),
                        share_trailing(&view.other, total, None),
                    )
                    .into_any_element(),
                );
            }
        }

        let matched_count = displayed.len() + usize::from(show_other);
        let matched_bytes = displayed
            .iter()
            .fold(0u64, |sum, (_, amount)| sum.saturating_add(amount.total()))
            + if show_other { view.other.total() } else { 0 };

        let mut breakdown = section("流量明细");
        if let Some(filter_row) = filter_row {
            breakdown = breakdown.child(filter_row);
        }
        breakdown = breakdown.child(controls);
        if hour_details_missing {
            breakdown = breakdown.child(empty(
                "info",
                "该时段暂无明细",
                "该时段来自旧版本，只记录总量，未记录节点、应用与域名明细。",
            ));
        } else if search_empty {
            breakdown = breakdown.child(empty(
                "search_off",
                "没有匹配的条目",
                "调整搜索关键词或切换维度。",
            ));
        } else {
            breakdown = breakdown.child(segment_rows(rows));
        }
        if !hour_details_missing && !search_empty {
            if !query_lower.is_empty() && !search_empty {
                breakdown = breakdown.child(footnote(format!(
                    "匹配 {matched_count} 项 · 合计 {}",
                    bytes_text(matched_bytes)
                )));
            }
            breakdown = breakdown.child(footnote(
                "「其他」包含未采样到的短连接与已归并的小项。",
            ));
            if filter == UsageFilter::ProxyOnly && view.other.total() > 0 {
                breakdown = breakdown.child(footnote(
                    "仅代理视图下，「其他」中的流量无法判断是否直连，仍保留在总量中。",
                ));
            }
        }

        let mut body: Vec<AnyElement> = vec![
            summary.into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(rem(8.))
                .child(range_group)
                .into_any_element(),
        ];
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
        if any_legacy {
            body.push(
                notice_banner(
                    "usage-legacy",
                    NoticeKind::Info,
                    "所选范围包含旧版数据：旧版按当时开关记录，未记录小时分布，也无法重新区分直连与代理。",
                )
                .into_any_element(),
            );
        }
        if total_bytes == 0 {
            let detail = if !enabled {
                "可在设置 → 流量统计中开启流量统计。"
            } else if filter == UsageFilter::ProxyOnly && all_range_total.amount.total() > 0 {
                "当前范围内流量均来自直连或未识别连接；可在设置中关闭「仅统计代理流量」查看全部。"
            } else {
                "运行内核并产生流量后，会按节点、应用与域名汇总到本机。"
            };
            body.push(
                empty(
                    "monitoring",
                    format!("{}暂无流量记录", range.label()),
                    detail,
                )
                .into_any_element(),
            );
        } else {
            body.push(trend_card.into_any_element());
            body.push(breakdown.into_any_element());
        }
        if total_bytes > 0 {
            body.push(
                footnote(
                    "总量来自内核累计计数；节点、应用与域名为连接采样归因，未采样到的短连接与已归并小项计入「其他」。数据仅保存在本机 usage.json，不包含应用退出期间的流量。",
                )
                .into_any_element(),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "流量统计",
                is_scrolled(&self.scrolls.usage),
                vec![
                    export.into_any_element(),
                    clear.into_any_element(),
                    settings.into_any_element(),
                ],
            ))
            .child(page_body_items(
                &self.scrolls.usage,
                [div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(16.))
                    .children(body)
                    .into_any_element()],
            ))
            .into_any_element()
    }

    pub(crate) fn usage_trend_dialog(
        &self,
        cx: &mut Context<Myhomo>,
    ) -> Option<MaterialDialog> {
        let (today, _) = usage::now_day_hour();
        let range = self.usage_range;
        let dim = self.usage_dimension;
        let filter = if self.settings.traffic_only_proxy {
            UsageFilter::ProxyOnly
        } else {
            UsageFilter::All
        };
        let dates = usage::recent_dates(&today, range);
        let is_today = range == UsageRange::Today;
        let bar_focus = self.usage_bar_focus.clone();
        let bar_hover = self.usage_bar_hover;
        let chart_colors = UsageChartColors::for_scheme(&self.target_scheme(cx));
        let view = scoped_breakdown_view(
            &self.usage,
            &today,
            &dates,
            is_today,
            filter,
            dim,
            bar_focus.as_ref(),
        );
        let selected = self.usage_selected.clone();
        selected
            .as_deref()
            .and_then(|name| {
                view.entries
                    .iter()
                    .find(|(entry_name, _)| entry_name == name)
                    .map(|(entry_name, _)| entry_name.clone())
            })
            .map(|name| {
                let series_range = match range {
                    UsageRange::Last30 => UsageRange::Last30,
                    _ => UsageRange::Last7,
                };
                let span_label = if series_range == UsageRange::Last30 {
                    "近 30 天"
                } else {
                    "近 7 天"
                };
                let series_dates = usage::recent_dates(&today, series_range);
                let series =
                    usage::entity_series(&self.usage, &series_dates, filter, dim, &name);
                let series_total = series.iter().fold(
                    TrafficAmount::default(),
                    |mut sum, (_, amount)| {
                        sum.add_amount(amount);
                        sum
                    },
                );
                let series_subline = match usage::peak(&series) {
                    Some((index, amount)) => format!(
                        "合计 {} · 峰值 {} · {}",
                        bytes_text(series_total.total()),
                        short_point_label(&series[index].0),
                        bytes_text(amount.total())
                    ),
                    None => format!("合计 {}", bytes_text(series_total.total())),
                };
                let labels: Vec<String> = {
                    let len = series_dates.len();
                    if len == 0 {
                        Vec::new()
                    } else {
                        let mut indexes = vec![0, len / 2, len - 1];
                        indexes.sort_unstable();
                        indexes.dedup();
                        indexes
                            .into_iter()
                            .map(|index| short_point_label(&series_dates[index]))
                            .collect()
                    }
                };
                let drill_focus_keys: Vec<UsageBarFocus> = series
                    .iter()
                    .map(|(label, _)| UsageBarFocus::Day(label.clone()))
                    .collect();
                let drill_selected = bar_focus.as_ref().and_then(|focus| {
                    drill_focus_keys.iter().position(|key| key == focus)
                });
                let drill_hovered = bar_hover
                    .filter(|hovered| hovered.chart == UsageChart::Drilldown)
                    .map(|hovered| hovered.index);
                MaterialDialog::new("usage-trend-dialog")
                    .headline(format!("「{name}」{span_label}"))
                    .supporting_text(series_subline)
                    .width(680.)
                    .content(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(12.))
                            .child(bar_chart(
                                UsageChart::Drilldown,
                                "usage-drilldown-tip",
                                "usage-drilldown-bar",
                                &series,
                                chart_colors,
                                &drill_focus_keys,
                                drill_hovered,
                                drill_selected,
                                false,
                                200.,
                                Some(MAX_BAR_WIDTH),
                                cx,
                            ))
                            .child(axis_labels(&labels)),
                    )
                    .action(
                        material_button("usage-trend-close", ButtonVariant::Text)
                            .label("关闭")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.usage_selected = None;
                                cx.notify();
                            })),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn changes_report_honest_comparisons() {
        assert_eq!(format_change(150, 0), "无可比数据");
        assert_eq!(format_change(100, 100), "0.0%");
        assert_eq!(format_change(150, 100), "+50.0%");
        assert_eq!(format_change(50, 100), "-50.0%");
    }

    #[test]
    fn shares_and_percentages_handle_empty_totals() {
        assert_eq!(share_percent(0, 0), 0.0);
        assert_eq!(percent_text(share_percent(0, 0)), "0.0%");
        assert!((share_percent(25, 100) - 25.0).abs() < f64::EPSILON);
        assert_eq!(format!("{:.1}%", share_percent(1, 3)), "33.3%");
    }

    #[test]
    fn chart_series_stay_distinct_in_every_theme() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for (theme, name) in crate::app::THEMES {
                let scheme = theme.scheme(mode, Contrast::Standard);
                let colors = UsageChartColors::for_scheme(&scheme);
                let background = scheme.get(ColorRole::SURFACE_CONTAINER_LOW);
                let download = scheme.get(colors.download);
                let upload = scheme.get(colors.upload);
                let hue_delta = hue_distance(hue_degrees(download), hue_degrees(upload));
                assert!(
                    download.contrast(background) >= 4.5,
                    "{name} {mode:?} download contrast"
                );
                assert!(
                    upload.contrast(background) >= 4.5,
                    "{name} {mode:?} upload contrast"
                );
                assert!(
                    hue_delta >= 45.0,
                    "{name} {mode:?} download/upload hue delta {hue_delta:.1}"
                );
            }
        }
    }
}
