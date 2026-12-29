use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::{Color, Scheme};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, SettingsPane, UsageChart, UsageChartFocus, UsageChartHover};
use crate::backend::usage::{
    self, TrafficAmount, UsageDimension, UsageFilter, UsageRange, UsageSort,
};
use crate::domain::format::{bytes_text, split_bytes};
use crate::domain::time::now_day_hour;
use crate::ui::*;

const TOP_ROWS: usize = 12;
/// 折线宽度、数据点半径与焦点点放大半径（px）。
const LINE_WIDTH: f32 = 2.;
const POINT_RADIUS: f32 = 2.;
const FOCUS_POINT_RADIUS: f32 = 3.;
/// 折线在画布上下留出线宽与圆点余量；0 值落在底部基线上。
const LINE_TOP_PAD: f32 = 4.;
const LINE_BOTTOM_PAD: f32 = 2.;
/// Y 轴数值列的宽度与到绘图区的间距（px）。
const Y_AXIS_WIDTH: f32 = 56.;
const Y_AXIS_GAP: f32 = 8.;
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

/// 图表调色板：主色（download）绘制总流量折线；upload 保留给双系列主题的
/// 色相距离与对比度契约测试，当前不参与绘制。
#[derive(Clone, Copy)]
struct UsageChartColors {
    download: ColorRole,
    #[allow(dead_code)]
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

/// 折线图的像素几何：`count` 个等宽槽位，x 取槽中心，y 把字节值线性映射到
/// `[top, bottom]`，0 落在底部基线；全零数据（max 为 0）时 y 恒为基线。
#[derive(Clone, Copy, Debug)]
struct LineGeometry {
    top: f32,
    bottom: f32,
    width: f32,
    count: usize,
}

impl LineGeometry {
    fn new(top: f32, bottom: f32, width: f32, count: usize) -> Self {
        Self {
            top,
            bottom,
            width,
            count,
        }
    }

    fn slot(&self) -> f32 {
        if self.count == 0 {
            0.
        } else {
            self.width / self.count as f32
        }
    }

    fn slot_left(&self, index: usize) -> f32 {
        index as f32 * self.slot()
    }

    fn center_x(&self, index: usize) -> f32 {
        self.slot_left(index) + self.slot() * 0.5
    }

    fn y(&self, value: u64, max: u64) -> f32 {
        if max == 0 {
            return self.bottom;
        }
        let fraction = (value as f64 / max as f64).clamp(0., 1.) as f32;
        self.bottom - fraction * (self.bottom - self.top)
    }
}

fn paint_total_line(
    bounds: Bounds<Pixels>,
    geometry: &LineGeometry,
    values: &[TrafficAmount],
    recorded: &[bool],
    max: u64,
    role: ColorRole,
    alpha: f32,
    focus: Option<usize>,
    window: &mut Window,
) {
    let mut line = PathBuilder::stroke(px(LINE_WIDTH));
    let mut pen_down = false;
    for (index, amount) in values.iter().enumerate() {
        if !recorded.get(index).copied().unwrap_or(false) {
            pen_down = false;
            continue;
        }
        let x = bounds.left() + px(geometry.center_x(index));
        let y = bounds.top() + px(geometry.y(amount.total(), max));
        if pen_down {
            line.line_to(point(x, y));
        } else {
            line.move_to(point(x, y));
            pen_down = true;
        }
    }
    if let Ok(path) = line.build() {
        let mut ink = color(role);
        ink.a = alpha;
        window.paint_path(path, ink);
    }
    for (index, amount) in values.iter().enumerate() {
        if !recorded.get(index).copied().unwrap_or(false)
            || amount.total() == 0
            || focus == Some(index)
        {
            continue;
        }
        let x = bounds.left() + px(geometry.center_x(index));
        let y = bounds.top() + px(geometry.y(amount.total(), max));
        let mut ink = color(role);
        ink.a = alpha;
        let dot = Bounds::centered_at(
            point(x, y),
            size(px(POINT_RADIUS * 2.), px(POINT_RADIUS * 2.)),
        );
        window.paint_quad(fill(dot, ink).corner_radii(px(POINT_RADIUS)));
    }
}

/// 已记录点的合计流量峰值，Y 轴刻度与折线共用同一上限。
fn chart_max(values: &[TrafficAmount], recorded: &[bool]) -> u64 {
    values
        .iter()
        .zip(recorded.iter())
        .filter(|(_, recorded)| **recorded)
        .map(|(amount, _)| amount.total())
        .max()
        .unwrap_or(0)
}

fn y_axis_labels(max: u64, height: f32) -> Div {
    let mut labels: Vec<Div> = Vec::with_capacity(3);
    if max > 0 {
        labels.push(text(
            TypeRole::LabelSmall,
            ColorRole::ON_SURFACE_VARIANT,
            bytes_text(max),
        ));
        let mid = max / 2;
        if mid > 0 {
            labels.push(text(
                TypeRole::LabelSmall,
                ColorRole::ON_SURFACE_VARIANT,
                bytes_text(mid),
            ));
        }
    }
    labels.push(text(
        TypeRole::LabelSmall,
        ColorRole::ON_SURFACE_VARIANT,
        "0".to_string(),
    ));
    div()
        .flex()
        .flex_none()
        .flex_col()
        .justify_between()
        .items_end()
        .w(px(Y_AXIS_WIDTH))
        .h(rem(height))
        .children(labels)
}

/// 绘制单条总流量折线（下载 + 上传）：未记录的列断开连线，已记录但流量为 0 的列
/// 落到基线上并继续连线且不描点；有焦点列时其余折线与点降到 0.28 透明度，焦点列
/// 保留竖带与亮点。全零数据只画基线。
fn paint_line_chart(
    bounds: Bounds<Pixels>,
    values: &[TrafficAmount],
    recorded: &[bool],
    colors: UsageChartColors,
    hovered_index: Option<usize>,
    selected_index: Option<usize>,
    window: &mut Window,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0. || height <= 0. {
        return;
    }
    let baseline = Bounds::new(
        point(bounds.left(), bounds.bottom() - px(1.)),
        size(bounds.size.width, px(1.)),
    );
    window.paint_quad(fill(baseline, color(ColorRole::SURFACE_CONTAINER_HIGHEST)));
    let count = values.len();
    if count == 0 {
        return;
    }
    let geometry = LineGeometry::new(LINE_TOP_PAD, height - LINE_BOTTOM_PAD, width, count);
    let focus = hovered_index.or(selected_index).filter(|index| *index < count);
    if let Some(index) = focus {
        let band = Bounds::new(
            point(bounds.left() + px(geometry.slot_left(index)), bounds.top()),
            size(px(geometry.slot()), bounds.size.height),
        );
        let band_color = if hovered_index == Some(index) {
            color(ColorRole::SURFACE_CONTAINER_HIGHEST)
        } else {
            let mut selected = color(ColorRole::SECONDARY_CONTAINER);
            selected.a = 0.45;
            selected
        };
        window.paint_quad(fill(band, band_color));
    }
    let max = chart_max(values, recorded);
    if max == 0 {
        return;
    }
    let alpha = if focus.is_some() { 0.28 } else { 1.0 };
    paint_total_line(
        bounds,
        &geometry,
        values,
        recorded,
        max,
        colors.download,
        alpha,
        focus,
        window,
    );
    let Some(index) = focus else {
        return;
    };
    let amount = &values[index];
    if !recorded.get(index).copied().unwrap_or(false) || amount.total() == 0 {
        return;
    }
    let x = bounds.left() + px(geometry.center_x(index));
    let y = bounds.top() + px(geometry.y(amount.total(), max));
    let dot = Bounds::centered_at(
        point(x, y),
        size(px(FOCUS_POINT_RADIUS * 2.), px(FOCUS_POINT_RADIUS * 2.)),
    );
    window.paint_quad(
        fill(dot, color(colors.download)).corner_radii(px(FOCUS_POINT_RADIUS)),
    );
}

/// 时段序列的记录范围：当前小时及以前视为已记录（0 流量也连线到基线），未来小时
/// 断开；已出现流量的未来桶（时钟异常）仍保留。
fn recorded_hours(points: &[(String, TrafficAmount)], now_hour: u8) -> Vec<bool> {
    points
        .iter()
        .enumerate()
        .map(|(index, (_, amount))| {
            index <= usize::from(now_hour) || amount.total() > 0
        })
        .collect()
}

/// 日序列画满整个时间窗口：只要窗口内存在非零流量，缺失的日期也作为 0 值参与
/// 连线；整个窗口都没有数据时返回全 false，由页面空态承接。
fn recorded_days(points: &[(String, TrafficAmount)]) -> Vec<bool> {
    let has_data = points.iter().any(|(_, amount)| amount.total() > 0);
    vec![has_data; points.len()]
}

fn line_chart(
    chart: UsageChart,
    tip_id: &'static str,
    column_id: &'static str,
    points: &[(String, TrafficAmount)],
    recorded: &[bool],
    colors: UsageChartColors,
    focus_keys: &[UsageChartFocus],
    hovered_index: Option<usize>,
    selected_index: Option<usize>,
    allow_select: bool,
    height: f32,
    cx: &mut Context<Myhomo>,
) -> Div {
    let values: Vec<TrafficAmount> = points
        .iter()
        .map(|(_, amount)| amount.clone())
        .collect();
    let recorded_flags = recorded.to_vec();
    let max = chart_max(&values, &recorded_flags);
    let show_y_axis = matches!(chart, UsageChart::Main);
    let plot = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_line_chart(
                bounds,
                &values,
                &recorded_flags,
                colors,
                hovered_index,
                selected_index,
                window,
            );
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let columns = points
        .iter()
        .enumerate()
        .map(|(index, (label, amount))| {
            let is_recorded = recorded.get(index).copied().unwrap_or(false);
            let supporting = if !is_recorded {
                "暂无记录".to_string()
            } else if amount.total() == 0 {
                "无流量".to_string()
            } else {
                format!(
                    "下载 {} · 上传 {} · 合计 {}",
                    bytes_text(amount.download),
                    bytes_text(amount.upload),
                    bytes_text(amount.total())
                )
            };
            let hover_key = UsageChartHover { chart, index };
            let mut hit = div()
                .id((column_id, index))
                .w_full()
                .h(rem(height))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    let next = (*hovered).then_some(hover_key);
                    let changed = match next {
                        Some(key) => this.usage_chart_hover != Some(key),
                        None => this.usage_chart_hover == Some(hover_key),
                    };
                    if changed {
                        this.usage_chart_hover = next;
                        cx.notify();
                    }
                }));
            if allow_select && amount.total() > 0 {
                if let Some(focus_key) = focus_keys.get(index).cloned() {
                    hit = hit.cursor_pointer().on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if this.usage_chart_focus.as_ref() == Some(&focus_key) {
                                this.usage_chart_focus = None;
                            } else {
                                this.usage_chart_focus = Some(focus_key.clone());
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
        .w_full()
        .when(show_y_axis, |row| {
            row.gap(px(Y_AXIS_GAP))
                .child(y_axis_labels(max, height))
        })
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(rem(height))
                .child(plot)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .w_full()
                        .h(rem(height))
                        .children(columns),
                ),
        )
}

/// X 轴标签沿用折线的等宽列槽位：标签在对应列槽内居中，首尾标签与首尾数据点
/// 的 x 坐标一致。
fn axis_labels(labels: &[(usize, String)], count: usize, show_y_axis: bool) -> Div {
    div()
        .flex()
        .w_full()
        .mt(rem(6.))
        .when(show_y_axis, |labels| {
            labels.pl(px(Y_AXIS_WIDTH + Y_AXIS_GAP))
        })
        .children((0..count).map(|index| {
            let label = labels
                .iter()
                .find(|(slot, _)| *slot == index)
                .map(|(_, label)| label.clone());
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .whitespace_nowrap()
                .when_some(label, |cell, label| {
                    cell.child(text(
                        TypeRole::LabelSmall,
                        ColorRole::ON_SURFACE_VARIANT,
                        label,
                    ))
                })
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
    chart_focus: Option<&UsageChartFocus>,
) -> usage::BreakdownView {
    match chart_focus {
        Some(UsageChartFocus::Hour(hour)) if is_today => {
            usage::hour_breakdown_view(usage, today, *hour, filter, dim)
        }
        Some(UsageChartFocus::Day(date)) => {
            usage::breakdown_view(usage, std::slice::from_ref(date), filter, dim)
        }
        _ => usage::breakdown_view(usage, dates, filter, dim),
    }
}

impl Myhomo {
    pub(crate) fn page_usage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (today, now_hour) = now_day_hour();
        let range = self.usage_range;
        let chart_colors = UsageChartColors::for_scheme(&self.target_scheme(cx));
        let dim = self.usage_dimension;
        let sort = self.usage_sort;
        let show_all = self.usage_show_all;
        let chart_focus = self.usage_chart_focus.clone();
        let chart_hover = self.usage_chart_hover;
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
                    this.usage_chart_focus = None;
                    this.usage_chart_hover = None;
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
        let main_recorded = if is_today {
            recorded_hours(&points, now_hour)
        } else {
            recorded_days(&points)
        };
        let main_focus_keys: Vec<UsageChartFocus> = if is_today {
            (0..points.len())
                .map(|index| UsageChartFocus::Hour(index as u8))
                .collect()
        } else {
            points
                .iter()
                .map(|(label, _)| UsageChartFocus::Day(label.clone()))
                .collect()
        };
        let main_selected = chart_focus.as_ref().and_then(|focus| {
            main_focus_keys.iter().position(|key| key == focus)
        });
        let main_hovered = chart_hover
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
            .child(legend_item("总流量", chart_colors.download));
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
            let labels: Vec<(usize, String)> = if is_today {
                [0usize, 6, 12, 18, 23]
                    .iter()
                    .filter_map(|index| {
                        points
                            .get(*index)
                            .map(|(label, _)| (*index, label.clone()))
                    })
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
                        .map(|index| (index, short_point_label(&points[index].0)))
                        .collect()
                }
            };
            trend_card = trend_card
                .child(line_chart(
                    UsageChart::Main,
                    "usage-range-tip",
                    "usage-range-line",
                    &points,
                    &main_recorded,
                    chart_colors,
                    &main_focus_keys,
                    main_hovered,
                    main_selected,
                    true,
                    160.,
                    cx,
                ))
                .child(axis_labels(&labels, points.len(), true));
        }

        let scoped_hour = match &chart_focus {
            Some(UsageChartFocus::Hour(hour)) if is_today => Some(*hour),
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
            chart_focus.as_ref(),
        );
        let previous_view = if chart_focus.is_none() && range == UsageRange::Last7 {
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
        let focus_label = match &chart_focus {
            Some(UsageChartFocus::Hour(hour)) if is_today => {
                Some(format!("时段 {hour:02}:00"))
            }
            Some(UsageChartFocus::Day(date)) => Some(format!("日期 {date}")),
            _ => None,
        };
        let filter_row = focus_label.as_ref().map(|label| {
            let clear_focus =
                material_button("usage-clear-bar-focus", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .label("查看全部")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.usage_chart_focus = None;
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
        let (today, _) = now_day_hour();
        let range = self.usage_range;
        let dim = self.usage_dimension;
        let filter = if self.settings.traffic_only_proxy {
            UsageFilter::ProxyOnly
        } else {
            UsageFilter::All
        };
        let dates = usage::recent_dates(&today, range);
        let is_today = range == UsageRange::Today;
        let chart_focus = self.usage_chart_focus.clone();
        let chart_hover = self.usage_chart_hover;
        let chart_colors = UsageChartColors::for_scheme(&self.target_scheme(cx));
        let view = scoped_breakdown_view(
            &self.usage,
            &today,
            &dates,
            is_today,
            filter,
            dim,
            chart_focus.as_ref(),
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
                let labels: Vec<(usize, String)> = {
                    let len = series_dates.len();
                    if len == 0 {
                        Vec::new()
                    } else {
                        let mut indexes = vec![0, len / 2, len - 1];
                        indexes.sort_unstable();
                        indexes.dedup();
                        indexes
                            .into_iter()
                            .map(|index| {
                                (index, short_point_label(&series_dates[index]))
                            })
                            .collect()
                    }
                };
                let drill_focus_keys: Vec<UsageChartFocus> = series
                    .iter()
                    .map(|(label, _)| UsageChartFocus::Day(label.clone()))
                    .collect();
                let drill_selected = chart_focus.as_ref().and_then(|focus| {
                    drill_focus_keys.iter().position(|key| key == focus)
                });
                let drill_hovered = chart_hover
                    .filter(|hovered| hovered.chart == UsageChart::Drilldown)
                    .map(|hovered| hovered.index);
                let drill_recorded = recorded_days(&series);
                MaterialDialog::new("usage-trend-dialog")
                    .headline(format!("「{name}」{span_label}"))
                    .supporting_text(series_subline)
                    .width(560.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .flex()
                            .flex_col()
                            .gap(rem(12.))
                            .child(line_chart(
                                UsageChart::Drilldown,
                                "usage-drilldown-tip",
                                "usage-drilldown-line",
                                &series,
                                &drill_recorded,
                                chart_colors,
                                &drill_focus_keys,
                                drill_hovered,
                                drill_selected,
                                false,
                                200.,
                                cx,
                            ))
                            .child(axis_labels(&labels, series_dates.len(), false)),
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
    fn chart_max_uses_total_of_recorded_points() {
        let values = [
            TrafficAmount {
                download: 10,
                upload: 5,
            },
            TrafficAmount {
                download: 100,
                upload: 0,
            },
            TrafficAmount {
                download: 2,
                upload: 3,
            },
        ];
        assert_eq!(chart_max(&values, &[true, false, true]), 15);
        assert_eq!(chart_max(&values, &[false, false, false]), 0);
    }

    #[test]
    fn recorded_flags_cover_whole_window_when_range_has_data() {
        let points = (0u8..24)
            .map(|hour| {
                let download = if hour == 22 { 10 } else { 0 };
                (
                    format!("{hour:02}:00"),
                    TrafficAmount { download, upload: 0 },
                )
            })
            .collect::<Vec<_>>();
        let hours = recorded_hours(&points, 19);
        assert_eq!(hours.len(), 24);
        assert!(hours[..=19].iter().all(|flag| *flag));
        assert!(!hours[20]);
        assert!(hours[22]);
        assert!(!hours[23]);

        let days = vec![
            (
                "2026-12-23".to_string(),
                TrafficAmount {
                    download: 0,
                    upload: 0,
                },
            ),
            (
                "2026-12-24".to_string(),
                TrafficAmount {
                    download: 10,
                    upload: 0,
                },
            ),
            (
                "2026-12-25".to_string(),
                TrafficAmount {
                    download: 0,
                    upload: 0,
                },
            ),
        ];
        assert_eq!(recorded_days(&days), vec![true, true, true]);
        let empty = vec![
            (
                "2026-12-23".to_string(),
                TrafficAmount {
                    download: 0,
                    upload: 0,
                },
            ),
            (
                "2026-12-24".to_string(),
                TrafficAmount {
                    download: 0,
                    upload: 0,
                },
            ),
        ];
        assert_eq!(recorded_days(&empty), vec![false, false]);
    }

    #[test]
    fn line_geometry_maps_slots_and_values_to_pixels() {
        let geometry = LineGeometry::new(4., 158., 300., 3);
        assert!((geometry.slot() - 100.).abs() < 1e-4);
        assert!((geometry.slot_left(0) - 0.).abs() < 1e-4);
        assert!((geometry.slot_left(2) - 200.).abs() < 1e-4);
        assert!((geometry.center_x(0) - 50.).abs() < 1e-4);
        assert!((geometry.center_x(1) - 150.).abs() < 1e-4);
        assert!((geometry.center_x(2) - 250.).abs() < 1e-4);
        assert!((geometry.y(0, 200) - 158.).abs() < 1e-4);
        assert!((geometry.y(100, 200) - 81.).abs() < 1e-4);
        assert!((geometry.y(200, 200) - 4.).abs() < 1e-4);
        assert!((geometry.y(400, 200) - 4.).abs() < 1e-4);
        assert!((geometry.y(0, 0) - 158.).abs() < 1e-4);
        assert_eq!(LineGeometry::new(4., 158., 300., 0).slot(), 0.);
    }

    #[test]
    fn column_hits_match_nearest_point_hits_on_real_chart_widths() {
        for (count, width) in [
            (24, 448.),
            (30, 448.),
            (24, 504.),
            (7, 504.),
            (30, 504.),
            (7, 512.),
            (30, 512.),
            (24, 568.),
            (7, 568.),
            (30, 568.),
            (30, 840.),
        ] {
            let geometry = LineGeometry::new(4., 158., width, count);
            let slot = geometry.slot();
            assert!(
                slot >= 10.,
                "{count} points in {width}px: slot {slot} under minimum hit width"
            );
            let mut x = 0.5;
            while x < width {
                let column = ((x / slot) as usize).min(count - 1);
                let nearest = (0..count)
                    .min_by(|a, b| {
                        (geometry.center_x(*a) - x)
                            .abs()
                            .partial_cmp(&(geometry.center_x(*b) - x).abs())
                            .unwrap()
                    })
                    .unwrap();
                assert_eq!(column, nearest, "{count} points in {width}px at x={x}");
                x += 1.;
            }
        }
    }

    #[test]
    fn chart_series_stay_distinct_in_every_theme() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for (theme, name) in crate::ui::THEMES {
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
