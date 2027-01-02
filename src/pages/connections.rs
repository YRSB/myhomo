use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarHandle};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{
    CONN_REFRESH_OPTIONS, CONN_SORTS, ConnSpeed, DEFAULT_CONN_REFRESH_MS, Myhomo,
    clean_detail_selection,
};
use crate::backend::api::{ConnMetadata, Connection};
use crate::backend::config::ConnsSort;
use crate::domain::connections::{ConnPathParts, ConnRowData, ConnRowsCache, ConnViewKey};
use crate::domain::format::{split_bytes, split_speed};
use crate::domain::query::{QueryMatcher, hide_rule_error};
use crate::ui::*;

const CONN_ROW_MIN_HEIGHT: f32 = 72.;
const CONN_ROW_GAP: f32 = 2.;
const CONN_ROW_HEIGHT_HINT: Pixels = px(CONN_ROW_MIN_HEIGHT + CONN_ROW_GAP);
/// 行尾关闭按钮平时可见但压淡，行悬停升到不透明；宽度固定所以没有位移。
const CLOSE_REST_OPACITY: f32 = 0.38;

#[derive(Clone)]
struct ConnScrollbar(ListState);

impl ScrollbarHandle for ConnScrollbar {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.0.scroll_px_offset_for_scrollbar()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set_offset_from_scrollbar(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.viewport_bounds().size + self.0.max_offset_for_scrollbar().into()
    }
}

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

fn process_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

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

fn host_port(host: &str, port: &str) -> String {
    if host.is_empty() {
        "-".to_owned()
    } else if port.is_empty() {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    }
}

fn source_address(meta: &ConnMetadata) -> String {
    host_port(&meta.source_ip, &meta.source_port)
}

fn destination_address(meta: &ConnMetadata) -> String {
    let host = if !meta.destination_ip.is_empty() {
        &meta.destination_ip
    } else {
        &meta.host
    };
    host_port(host, &meta.destination_port)
}

fn start_time_text(start: &str) -> String {
    if start.is_empty() {
        return "-".to_owned();
    }
    if let Some(time) = start.split_once('T').map(|(_, time)| time) {
        let bytes = time.as_bytes();
        let clock = bytes.len() >= 8
            && bytes[0].is_ascii_digit()
            && bytes[1].is_ascii_digit()
            && bytes[2] == b':'
            && bytes[3].is_ascii_digit()
            && bytes[4].is_ascii_digit()
            && bytes[5] == b':'
            && bytes[6].is_ascii_digit()
            && bytes[7].is_ascii_digit();
        if clock {
            return time[..8].to_owned();
        }
    }
    start.to_owned()
}

fn dash(value: &str) -> String {
    if value.is_empty() {
        "-".to_owned()
    } else {
        value.to_owned()
    }
}

const BREAK_HINT: char = '\u{200B}';

/// Inserts zero-width break hints so unbroken values (paths, ids) stay inside
/// the value column instead of overflowing into the label.
fn wrap_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    let mut run = 0usize;
    for ch in text.chars() {
        out.push(ch);
        if ch.is_whitespace() {
            run = 0;
        } else {
            run += 1;
            if run >= 24 {
                out.push(BREAK_HINT);
                run = 0;
            }
        }
    }
    out
}

/// `order` 为本行起始序号：label 占它、value 占下一个，函数内递增 2。
fn detail_row(
    label: &'static str,
    value: String,
    order: &mut u64,
    label_style: &TextStyleRefinement,
    value_style: &TextStyleRefinement,
) -> AnyElement {
    let label_order = *order;
    *order += 2;
    div()
        .flex()
        .items_start()
        .gap(rem(16.))
        .px(rem(16.))
        .py(rem(8.))
        .cursor_text()
        .child(
            div().w(rem(88.)).flex_none().child(
                SelectableText::new(("conn-detail-label", label_order), label)
                    .document_order(label_order)
                    .text_style(label_style.clone()),
            ),
        )
        .child(
            div().flex_1().min_w_0().child(
                SelectableText::new(
                    ("conn-detail-value", label_order + 1),
                    wrap_value(&value),
                )
                .document_order(label_order + 1)
                .text_style(value_style.clone()),
            ),
        )
        .into_any_element()
}

/// `title_order` 由调用方在构造 `rows` 前分配，保证标题排在各行之前。
fn detail_section(
    label: &'static str,
    title_order: u64,
    title_style: &TextStyleRefinement,
    rows: Vec<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(rem(8.))
        .cursor_text()
        .child(
            div().px(rem(4.)).child(
                SelectableText::new(("conn-detail-section", title_order), label)
                    .document_order(title_order)
                    .text_style(title_style.clone()),
            ),
        )
        .child(group_on(sheet_card_role(), rows))
        .into_any_element()
}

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

fn chain_text(conn: &Connection) -> String {
    conn.chains
        .iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" → ")
}

/// 第二行的分段路径：进程/来源、规则、中间代理组与最终出口。链首与规则同名
/// 时去掉链首，避免出现 `Match → Match`；`chains` 为空时 `egress` 为空。
fn path_parts(conn: &Connection, meta: &ConnMetadata) -> ConnPathParts {
    let process = if !meta.process.is_empty() {
        process_name(&meta.process).to_owned()
    } else if !meta.destination_ip.is_empty() && meta.destination_ip != meta.host {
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
    let rule = rule_text(conn);
    let mut chain: Vec<String> = conn.chains.iter().rev().cloned().collect();
    if chain.first() == Some(&rule) {
        chain.remove(0);
    }
    let egress = chain.pop().unwrap_or_default();
    ConnPathParts {
        process,
        rule,
        groups: chain,
        egress,
    }
}

/// 第二行：进程 · 规则 → 组 → 出口。分隔符与箭头降到 OUTLINE，出口用
/// ON_SURFACE 加粗；空间不够时规则先省略，出口保持完整。
fn path_row(
    path: &ConnPathParts,
    include: &QueryMatcher,
    include_active: bool,
    match_style: HighlightStyle,
    muted: ColorRole,
) -> AnyElement {
    let mut row = div().flex().items_center().min_w_0().gap(rem(4.));
    if !path.process.is_empty() {
        row = row
            .child(latin(highlighted_line(
                TypeRole::BodyMedium,
                muted,
                path.process.clone(),
                match_highlights(&path.process, include, include_active, match_style),
            )))
            .child(path_sep("·"));
    }
    row = row.child(latin(highlighted_line(
        TypeRole::BodyMedium,
        muted,
        path.rule.clone(),
        match_highlights(&path.rule, include, include_active, match_style),
    )));
    if !path.groups.is_empty() || !path.egress.is_empty() {
        let mut chain = div().flex().flex_none().items_center().gap(rem(4.)).ml(rem(4.));
        for group in &path.groups {
            chain = chain
                .child(path_sep("→"))
                .child(latin(highlighted_line(
                    TypeRole::BodyMedium,
                    muted,
                    group.clone(),
                    match_highlights(group, include, include_active, match_style),
                )));
        }
        if !path.egress.is_empty() {
            chain = chain.child(path_sep("→")).child(
                latin(highlighted_line(
                    TypeRole::BodyMedium,
                    ColorRole::ON_SURFACE,
                    path.egress.clone(),
                    match_highlights(&path.egress, include, include_active, match_style),
                ))
                .font_weight(FontWeight::SEMIBOLD),
            );
        }
        row = row.child(chain);
    }
    row.into_any_element()
}

fn path_sep(glyph: &'static str) -> Div {
    latin(text(TypeRole::BodyMedium, ColorRole::OUTLINE, glyph))
}

/// 计数区文案：主标题是当前可见数量；副行在分母与可见数不同时出现，
/// 解释总数与排除规则隐藏的数量（`excluded` 与搜索词无关）。
fn count_copy(
    total: usize,
    matched: usize,
    excluded: usize,
    searching: bool,
) -> (String, Option<String>) {
    let title = if searching {
        format!("{matched} 个匹配连接")
    } else {
        format!("{matched} 个活动连接")
    };
    let note = (matched != total || excluded > 0).then(|| format!("共 {total} 个活动连接"));
    (title, note)
}

fn text_order(a: &str, b: &str) -> Ordering {
    natural_cmp(&a.to_lowercase(), &b.to_lowercase())
}

fn connection_order(
    a: &Connection,
    b: &Connection,
    speeds: &HashMap<String, ConnSpeed>,
    field: ConnsSort,
) -> Ordering {
    match field {
        ConnsSort::Host => text_order(&target(&a.metadata), &target(&b.metadata)),
        ConnsSort::Process => text_order(
            process_name(&a.metadata.process),
            process_name(&b.metadata.process),
        ),
        ConnsSort::Rule => text_order(&rule_text(a), &rule_text(b)),
        ConnsSort::Chains => text_order(&chain_text(a), &chain_text(b)),
        ConnsSort::Network => text_order(&a.metadata.network, &b.metadata.network),
        ConnsSort::Source => text_order(
            &format!("{}:{}", a.metadata.source_ip, a.metadata.source_port),
            &format!("{}:{}", b.metadata.source_ip, b.metadata.source_port),
        ),
        ConnsSort::Speed => {
            let total = |conn: &Connection| {
                speeds
                    .get(&conn.id)
                    .map(|speed| speed.down + speed.up)
                    .unwrap_or(0.)
            };
            total(a).total_cmp(&total(b))
        }
        ConnsSort::Total => a
            .download
            .saturating_add(a.upload)
            .cmp(&b.download.saturating_add(b.upload)),
        ConnsSort::Start => a.start.cmp(&b.start),
    }
}

fn sort_connections(
    conns: &mut [&Connection],
    speeds: &HashMap<String, ConnSpeed>,
    field: ConnsSort,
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

fn connections_exclude_matcher(enabled: bool, query: &str) -> Option<QueryMatcher> {
    if !enabled {
        return None;
    }
    let matcher = QueryMatcher::exclude(query);
    matcher.active().then_some(matcher)
}

fn excluded_by(exclude: Option<&QueryMatcher>, conn: &Connection) -> bool {
    exclude.is_some_and(|matcher| connection_matches(conn, matcher))
}

fn count_visible(conns: &[Connection], exclude: Option<&QueryMatcher>) -> usize {
    conns
        .iter()
        .filter(|conn| !excluded_by(exclude, conn))
        .count()
}

impl Myhomo {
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

    /// 排除规则过滤后的全部连接引用，与计数口径一致。
    pub(crate) fn visible_connection_refs(&self) -> Vec<&Connection> {
        let exclude = self.connections_exclude();
        self.conns
            .connections
            .iter()
            .filter(|conn| !excluded_by(exclude.as_ref(), conn))
            .collect()
    }

    pub(crate) fn page_connections(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let actions = vec![
            self.connections_search(cx),
            self.connections_sort_popup(cx),
            self.connections_sort_direction(cx),
            material_button("conns-settings", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .toggle(true)
                .selected(self.conns_settings_open)
                .icon(icon("tune", 18., ColorRole::PRIMARY))
                .label("连接设置")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.conns_settings_open = true;
                    this.conns_detail_id = None;
                    cx.notify();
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
        let top = self.conns_list.logical_scroll_top();
        let list_scrolled = top.item_ix > 0
            || top.offset_in_item > px(0.)
            || is_scrolled(&self.scrolls.connections);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header("连接", list_scrolled, actions))
            .child(self.connections_body(cx))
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

    pub(crate) fn render_conns_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(detail_id) = self.conns_detail_id.as_deref() {
            let conn = self
                .conns
                .connections
                .iter()
                .find(|conn| conn.id == detail_id)?;
            let dismiss = {
                let view = cx.weak_entity();
                move |_: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.conns_detail_id = None;
                        this.conns_detail_selection.clear();
                        cx.notify();
                    });
                }
            };
            return Some(
                MaterialSideSheet::new("conns-detail-sheet")
                    .open(true)
                    .modal(true)
                    .contained(true)
                    .headline("连接详情")
                    .close_button("关闭")
                    .width(rem(380.))
                    .on_dismiss(dismiss)
                    .child(self.connection_detail_content(conn, cx))
                    .into_any_element(),
            );
        }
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

    fn connection_detail_content(
        &self,
        conn: &Connection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let meta = &conn.metadata;
        let speed = self.conn_speeds.get(&conn.id).copied().unwrap_or_default();
        let (down, down_unit) = split_bytes(conn.download);
        let (up, up_unit) = split_bytes(conn.upload);
        let (down_rate, down_rate_unit) = split_speed(speed.down);
        let (up_rate, up_rate_unit) = split_speed(speed.up);
        let title_style = type_role(div(), TypeRole::TitleSmall)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .text_style()
            .clone();
        let label_style = type_role(div(), TypeRole::BodyMedium)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .text_style()
            .clone();
        let value_style = latin(
            type_role(div(), TypeRole::BodyMedium).text_color(color(ColorRole::ON_SURFACE)),
        )
        .text_style()
        .clone();
        let mut order = 0u64;
        let mut sections = Vec::new();
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "基本信息",
            title_order,
            &title_style,
            vec![
                detail_row("ID", dash(&conn.id), &mut order, &label_style, &value_style),
                detail_row(
                    "开始时间",
                    start_time_text(&conn.start),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row("规则", dash(&conn.rule), &mut order, &label_style, &value_style),
                detail_row(
                    "规则载荷",
                    dash(&conn.rule_payload),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "流量",
            title_order,
            &title_style,
            vec![
                detail_row(
                    "下载",
                    format!("{down} {down_unit}"),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "上传",
                    format!("{up} {up_unit}"),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "下载速度",
                    format!("{down_rate} {down_rate_unit}"),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "上传速度",
                    format!("{up_rate} {up_rate_unit}"),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "元数据",
            title_order,
            &title_style,
            vec![
                detail_row("网络", dash(&meta.network), &mut order, &label_style, &value_style),
                detail_row("类型", dash(&meta.kind), &mut order, &label_style, &value_style),
                detail_row("主机", dash(&meta.host), &mut order, &label_style, &value_style),
                detail_row(
                    "嗅探域名",
                    dash(&meta.sniff_host),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "DNS 模式",
                    dash(&meta.dns_mode),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "源与目标",
            title_order,
            &title_style,
            vec![
                detail_row("源", source_address(meta), &mut order, &label_style, &value_style),
                detail_row(
                    "目标地址",
                    destination_address(meta),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "远程目的地",
                    dash(&meta.remote_destination),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "入站",
            title_order,
            &title_style,
            vec![
                detail_row(
                    "入站名称",
                    dash(&meta.inbound_name),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "入站 IP",
                    host_port(&meta.inbound_ip, &meta.inbound_port),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "入站用户",
                    dash(&meta.inbound_user),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "进程",
            title_order,
            &title_style,
            vec![
                detail_row(
                    "进程名称",
                    dash(&meta.process),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row(
                    "进程路径",
                    dash(&meta.process_path),
                    &mut order,
                    &label_style,
                    &value_style,
                ),
                detail_row("UID", dash(&meta.uid), &mut order, &label_style, &value_style),
            ],
        ));
        let title_order = order;
        order += 1;
        sections.push(detail_section(
            "链路",
            title_order,
            &title_style,
            vec![detail_row(
                "代理链",
                dash(&chain_text(conn)),
                &mut order,
                &label_style,
                &value_style,
            )],
        ));
        if !meta.special_proxy.is_empty() || !meta.special_rules.is_empty() {
            let title_order = order;
            order += 1;
            sections.push(detail_section(
                "特殊",
                title_order,
                &title_style,
                vec![
                    detail_row(
                        "特殊代理",
                        dash(&meta.special_proxy),
                        &mut order,
                        &label_style,
                        &value_style,
                    ),
                    detail_row(
                        "特殊规则",
                        dash(&meta.special_rules),
                        &mut order,
                        &label_style,
                        &value_style,
                    ),
                ],
            ));
        }
        let context_selection = self.conns_detail_selection.clone();
        let context_menu =
            MaterialContextMenu::new("conns-detail-context-menu", move |_window, _cx| {
                let selected = context_selection.clone();
                let has_selection = !selected.trim().is_empty();
                MaterialMenu::new("conns-detail-context-menu-items").item(
                    MaterialMenuItem::new("复制选中文本")
                        .leading(symbol("content_copy", false))
                        .trailing_text("Ctrl+C")
                        .disabled(!has_selection)
                        .on_click(move |_, _, cx| {
                            if !selected.trim().is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    selected.clone(),
                                ));
                            }
                        }),
                )
            });
        let scroll = div()
            .id("conns-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(rem(24.))
            .py(rem(8.))
            .flex()
            .flex_col()
            .gap(rem(18.))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.conns_detail_selection = clean_detail_selection(
                        TextSelection::selected_text(window, cx),
                    );
                    cx.notify();
                }),
            )
            .children(sections);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(context_menu)
            .child(scroll)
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
            .map(|(id, name)| self.connections_sort_item(name, *id, cx))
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
        value: ConnsSort,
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
                    this.settings.conns_sort = value;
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

    fn sync_conns_list(&mut self, count: usize, rows_changed: bool) {
        if self.conns_list.item_count() == count {
            if rows_changed && count > 0 && self.conns_list.viewport_bounds().size.height > px(0.) {
                self.conns_list.remeasure_items(0..count);
            }
            return;
        }
        if count == 0 {
            self.conns_list.reset(0);
            self.conns_list_hints_pending = false;
            self.conns_list_hints_requested = false;
            return;
        }
        let previous = self.conns_list.logical_scroll_top();
        if self.conns_list.viewport_bounds().size.height <= px(0.) {
            self.conns_list.reset(count);
            self.conns_list_hints_pending = true;
            self.conns_list_hints_requested = false;
        } else {
            self.conns_list
                .reset_with_uniform_height(count, CONN_ROW_HEIGHT_HINT);
            self.conns_list_hints_pending = false;
            self.conns_list_hints_requested = false;
            if previous.item_ix > 0 || previous.offset_in_item > px(0.) {
                self.conns_list.scroll_to(previous);
            }
        }
    }

    fn connections_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let (down, down_unit) = split_bytes(self.conns.download_total);
        let (up, up_unit) = split_bytes(self.conns.upload_total);
        let (rate_down, rate_down_unit) = split_speed(self.rate_down);
        let (rate_up, rate_up_unit) = split_speed(self.rate_up);
        let query = self.conns_query.read(cx).value().trim().to_string();
        let include = QueryMatcher::search(&query, false);
        let include_active = include.active();
        let searching = !query.is_empty();
        let exclude = self.connections_exclude();
        let key = ConnViewKey {
            revision: self.conns_revision,
            query,
            hide_enabled: self.settings.conns_hide_enabled,
            hide_query: self.settings.conns_hide_regex.clone(),
            sort: self.settings.conns_sort,
            desc: self.settings.conns_sort_desc,
        };
        let cached = self
            .conns_rows_cache
            .as_ref()
            .filter(|cache| cache.key == key)
            .map(|cache| (cache.rows.clone(), cache.matched, cache.excluded));
        let rows_changed = cached.is_none();
        let (rows, matched, excluded_count) = match cached {
            Some(cached) => cached,
            None => {
                let mut matching: Vec<&Connection> = Vec::new();
                let mut excluded_count = 0usize;
                for conn in &self.conns.connections {
                    if excluded_by(exclude.as_ref(), conn) {
                        excluded_count += 1;
                    } else if connection_matches(conn, &include) {
                        matching.push(conn);
                    }
                }
                sort_connections(
                    &mut matching,
                    &self.conn_speeds,
                    self.settings.conns_sort,
                    self.settings.conns_sort_desc,
                );
                let matched = matching.len();
                let rows: Rc<Vec<ConnRowData>> = Rc::new(
                    matching
                        .iter()
                        .map(|conn| {
                            let meta = &conn.metadata;
                            let target_text = target(meta);
                            let detail_aria = format!("查看连接详情 {target_text}");
                            let speed =
                                self.conn_speeds.get(&conn.id).copied().unwrap_or_default();
                            ConnRowData {
                                id: conn.id.clone(),
                                target_text,
                                detail_aria,
                                path: path_parts(conn, meta),
                                network: meta.network.to_uppercase(),
                                down: speed.down,
                                up: speed.up,
                                total: conn.download.saturating_add(conn.upload),
                            }
                        })
                        .collect(),
                );
                drop(matching);
                self.conns_rows_cache = Some(ConnRowsCache {
                    key,
                    rows: rows.clone(),
                    matched,
                    excluded: excluded_count,
                });
                (rows, matched, excluded_count)
            }
        };
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let (count_title, count_note) = count_copy(total, matched, excluded_count, searching);
        let mut summary_main = vec![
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
            text(TypeRole::HeadlineMedium, ColorRole::ON_SURFACE, count_title)
                .into_any_element(),
        ];
        if let Some(note) = count_note {
            let mut note_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rem(6.))
                .child(text(TypeRole::BodySmall, ColorRole::ON_SURFACE_VARIANT, note));
            if excluded_count > 0 {
                note_row = note_row
                    .child(text(TypeRole::BodySmall, ColorRole::OUTLINE, "·"))
                    .child(
                        material_button("conns-open-exclude", ButtonVariant::Text)
                            .button_size(ButtonSize::Small)
                            .accessibility_label(format!(
                                "排除规则隐藏 {excluded_count} 个，调整排除规则"
                            ))
                            .child(format!("排除规则隐藏 {excluded_count} 个 · 调整"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.conns_settings_open = true;
                                this.conns_detail_id = None;
                                cx.notify();
                            })),
                    );
            }
            summary_main.push(note_row.into_any_element());
        }
        let summary = hero(
            HeroTone::Neutral,
            summary_main,
            vec![
                traffic_stat("arrow_downward", "下载总量", down, down_unit).into_any_element(),
                traffic_stat("arrow_upward", "上传总量", up, up_unit).into_any_element(),
                traffic_stat("arrow_downward", "下载速度", rate_down, rate_down_unit)
                    .into_any_element(),
                traffic_stat("arrow_upward", "上传速度", rate_up, rate_up_unit).into_any_element(),
            ],
        )
        .into_any_element();
        if !running {
            self.sync_conns_list(0, false);
            return page_body(
                &self.scrolls.connections,
                vec![
                    summary,
                    empty("swap_vert", "内核未运行", "").into_any_element(),
                ],
            )
            .into_any_element();
        }
        if total == 0 {
            self.sync_conns_list(0, false);
            return page_body(
                &self.scrolls.connections,
                vec![
                    summary,
                    empty(
                        "swap_vert",
                        "当前没有活动连接",
                        "新连接会在下次刷新时出现。",
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element();
        }
        if matched == 0 {
            self.sync_conns_list(0, false);
            return page_body(
                &self.scrolls.connections,
                vec![
                    summary,
                    empty(
                        "search_off",
                        "没有匹配的连接",
                        "调整搜索条件或排除规则。",
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element();
        }

        let count = matched;
        let match_style = HighlightStyle {
            background_color: Some(color(ColorRole::TERTIARY_CONTAINER).into()),
            ..Default::default()
        };
        self.sync_conns_list(count, rows_changed);
        if self.conns_list_hints_pending {
            if self.conns_list.viewport_bounds().size.height > px(0.) {
                self.conns_list
                    .reset_with_uniform_height(count, CONN_ROW_HEIGHT_HINT);
                self.conns_list_hints_pending = false;
                self.conns_list_hints_requested = false;
            } else if !self.conns_list_hints_requested {
                self.conns_list_hints_requested = true;
                cx.notify();
            }
        }

        let view = cx.weak_entity();
        let include = include.clone();
        let close_hover = self.conns_close_hover.clone();
        let list = list(self.conns_list.clone(), move |ix, _window, _app| {
            let Some(row) = rows.get(ix) else {
                return div().into_any_element();
            };
            let target_highlights =
                match_highlights(&row.target_text, &include, include_active, match_style);
            let network_highlights =
                match_highlights(&row.network, &include, include_active, match_style);
            let title = div()
                .flex()
                .items_center()
                .gap(rem(8.))
                .min_w_0()
                .child(latin(highlighted_line(
                    TypeRole::BodyLarge,
                    ColorRole::ON_SURFACE,
                    row.target_text.clone(),
                    target_highlights,
                )))
                .when(!row.network.is_empty(), move |d| {
                    d.child(highlighted_tag(
                        row.network.clone(),
                        network_highlights,
                    ))
                });
            let content = div()
                .flex()
                .flex_col()
                .gap(rem(2.))
                .child(title)
                .child(path_row(
                    &row.path,
                    &include,
                    include_active,
                    match_style,
                    muted,
                ))
                .into_any_element();
            let (down_rate, down_rate_unit) = split_speed(row.down);
            let (up_rate, up_rate_unit) = split_speed(row.up);
            let (total, total_unit) = split_bytes(row.total);
            let speed_ink = if row.down > 0.5 || row.up > 0.5 {
                ColorRole::PRIMARY
            } else {
                muted
            };
            let traffic = div()
                .flex_none()
                .w(rem(180.))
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
                    TypeRole::BodySmall,
                    ColorRole::OUTLINE,
                    format!("累计 {total} {total_unit}"),
                )));
            let close_view = view.clone();
            let close_id = row.id.clone();
            let close = MaterialTooltip::plain(("close-conn-tip", ix), "关闭连接").trigger(
                IconButton::new(("close-conn", ix), symbol("close", false), "关闭连接")
                    .button_size(ButtonSize::ExtraSmall)
                    .on_click(move |_: &ClickEvent, _, app| {
                        app.stop_propagation();
                        let _ = close_view.update(app, |this, _| {
                            this.close_connection(close_id.clone());
                        });
                    }),
            );
            let close_hovered = close_hover.as_deref() == Some(row.id.as_str());
            // MaterialButton 的 hitbox 会阻断祖先行的 hover；这层与素材自带的
            // tooltip 探测层一样置于按钮之上且非阻塞，用来补回行高亮与按钮亮度。
            let hover_view = view.clone();
            let hover_id = row.id.clone();
            let close_hover_layer = div()
                .id(("close-conn-hover", ix))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_hover(move |hovered: &bool, _, app| {
                    let id = hover_id.clone();
                    let next = (*hovered).then(|| id.clone());
                    let _ = hover_view.update(app, |this, cx| {
                        let changed = match &next {
                            Some(id) => this.conns_close_hover.as_deref() != Some(id.as_str()),
                            None => this.conns_close_hover.as_deref() == Some(id.as_str()),
                        };
                        if changed {
                            this.conns_close_hover = next;
                            cx.notify();
                        }
                    });
                });
            let row_group: SharedString = format!("conn-row-{ix}").into();
            let close_slot = div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .opacity(if close_hovered {
                    1.
                } else {
                    CLOSE_REST_OPACITY
                })
                .group_hover(row_group.clone(), |style| style.opacity(1.))
                .child(close)
                .child(close_hover_layer);
            let detail_view = view.clone();
            let detail_id = row.id.clone();
            let row_element = list_row(
                (ix, count),
                None,
                content,
                vec![
                    traffic.into_any_element(),
                    close_slot.into_any_element(),
                ],
            )
            .id(("conn-row", ix))
            .group(row_group)
            .pr(rem(8.))
            .gap(rem(8.))
            .cursor_pointer()
            .hover(|style| style.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
            .when(close_hovered, |row| {
                row.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            })
            .role(Role::Button)
            .aria_label(row.detail_aria.clone())
            .on_click(move |_: &ClickEvent, _, app| {
                let _ = detail_view.update(app, |this, cx| {
                    this.conns_detail_id = Some(detail_id.clone());
                    this.conns_detail_selection.clear();
                    this.conns_settings_open = false;
                    cx.notify();
                });
            })
            .into_any_element();
            div()
                .w_full()
                .pb(rem(CONN_ROW_GAP))
                .px(rem(PAGE_PAD))
                .child(row_element)
                .into_any_element()
        })
        .w_full()
        .flex_1()
        .min_h_0();

        let list_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(list)
            .child(scrollbar_overlay(&ConnScrollbar(self.conns_list.clone())));

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(rem(PAGE_PAD))
                    .pt(rem(16.))
                    .pb(rem(16.))
                    .child(summary),
            )
            .child(list_area)
            .into_any_element()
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
        let ids = |field: ConnsSort, desc: bool| {
            let mut list = vec![&a, &b, &c];
            sort_connections(&mut list, &speeds, field, desc);
            list.iter().map(|conn| conn.id.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(ids(ConnsSort::Start, true), ["b", "c", "a"]);
        assert_eq!(ids(ConnsSort::Start, false), ["a", "c", "b"]);
        assert_eq!(ids(ConnsSort::Host, false), ["a", "b", "c"]);
        assert_eq!(ids(ConnsSort::Host, true), ["c", "b", "a"]);
        assert_eq!(ids(ConnsSort::Speed, true), ["b", "c", "a"]);
        assert_eq!(ids(ConnsSort::Total, true), ["c", "b", "a"]);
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

    #[test]
    fn wraps_long_detail_values_without_changing_short_ones() {
        assert_eq!(wrap_value("DIRECT"), "DIRECT");
        assert_eq!(wrap_value(""), "");
        let long = "C:\\Users\\nobody\\AppData\\Local\\Programs\\Python\\Python312\\python.exe";
        let wrapped = wrap_value(long);
        assert!(wrapped.contains('\u{200B}'));
        assert_eq!(wrapped.replace('\u{200B}', ""), long);
    }

    #[test]
    fn detail_selection_strips_break_hints() {
        assert_eq!(clean_detail_selection("abc".to_owned()), "abc");
        assert_eq!(clean_detail_selection(String::new()), "");
        let long = "C:\\Users\\nobody\\AppData\\Local\\Programs\\Python\\Python312\\python.exe";
        assert_eq!(clean_detail_selection(wrap_value(long)), long);
    }

    #[test]
    fn formats_detail_addresses_and_start_time() {
        assert_eq!(start_time_text("2026-12-25T08:39:34.406Z"), "08:39:34");
        assert_eq!(start_time_text("2026-12-25T08:39:34+08:00"), "08:39:34");
        assert_eq!(start_time_text(""), "-");
        assert_eq!(start_time_text("08:39:34"), "08:39:34");

        assert_eq!(host_port("", "443"), "-");
        assert_eq!(host_port("example.com", ""), "example.com");
        assert_eq!(host_port("example.com", "443"), "example.com:443");

        let mut meta = ConnMetadata {
            host: "example.com".into(),
            destination_port: "443".into(),
            source_ip: "127.0.0.1".into(),
            source_port: "50964".into(),
            ..Default::default()
        };
        assert_eq!(destination_address(&meta), "example.com:443");
        assert_eq!(source_address(&meta), "127.0.0.1:50964");
        meta.destination_ip = "93.184.216.34".into();
        assert_eq!(destination_address(&meta), "93.184.216.34:443");
    }

    #[test]
    fn splits_path_into_rule_groups_and_egress() {
        let mut c = conn("c", "alpha.example.com", "2026-01-01T00:00:00Z", 0, 0);
        c.metadata.process = "C:\\Apps\\tern.exe".into();
        c.rule = "Match".into();
        c.chains = vec![
            "US-Fixed-02".into(),
            "Auto".into(),
            "Proxy".into(),
            "Match".into(),
        ];
        let parts = path_parts(&c, &c.metadata);
        assert_eq!(parts.process, "tern.exe");
        assert_eq!(parts.rule, "Match");
        assert_eq!(parts.groups, ["Proxy", "Auto"]);
        assert_eq!(parts.egress, "US-Fixed-02");

        c.chains = vec!["DIRECT".into()];
        let parts = path_parts(&c, &c.metadata);
        assert!(parts.groups.is_empty());
        assert_eq!(parts.egress, "DIRECT");

        c.chains.clear();
        let parts = path_parts(&c, &c.metadata);
        assert_eq!(parts.egress, "");
    }

    #[test]
    fn counts_copy_explains_total_and_hidden_connections() {
        assert_eq!(
            count_copy(43, 43, 0, false),
            ("43 个活动连接".to_owned(), None)
        );
        assert_eq!(
            count_copy(43, 32, 11, false),
            ("32 个活动连接".to_owned(), Some("共 43 个活动连接".to_owned()))
        );
        assert_eq!(
            count_copy(43, 32, 11, true),
            ("32 个匹配连接".to_owned(), Some("共 43 个活动连接".to_owned()))
        );
        assert_eq!(
            count_copy(43, 43, 0, true),
            ("43 个匹配连接".to_owned(), None)
        );
    }
}
