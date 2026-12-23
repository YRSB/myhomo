use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;
use regex::{Regex, RegexBuilder};

use crate::app::{LogLine, Myhomo};
use crate::ui::*;

/// Scrollbar adapter for the log list. Mapping a drag against the live item
/// heights keeps the thumb and the row under it in step while rows outside the
/// uniform-height hint get measured; freezing the hint height at drag start let
/// a drag near the end resolve past the measured content and snap to the bottom.
#[derive(Clone)]
struct LogScrollbar(ListState);

impl ScrollbarHandle for LogScrollbar {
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

const LOG_ROW_HEIGHT_HINT: Pixels = px(30.);
const FILTERS: [(&str, &str); 5] = [
    ("all", "全部"),
    ("info", "信息"),
    ("warning", "警告"),
    ("error", "错误"),
    ("debug", "调试"),
];

fn log_bucket(level: &str) -> &'static str {
    match level.to_ascii_lowercase().as_str() {
        "error" | "err" | "fatal" | "panic" => "error",
        "warning" | "warn" => "warning",
        "debug" | "trace" => "debug",
        _ => "info",
    }
}

fn log_style(bucket: &str) -> (&'static str, ColorRole) {
    match bucket {
        "error" => ("ERROR", ColorRole::ERROR),
        "warning" => ("WARN", ColorRole::WARNING),
        "debug" => ("DEBUG", ColorRole::OUTLINE),
        _ => ("INFO", ColorRole::PRIMARY),
    }
}

fn log_source(payload: &str) -> &str {
    let end = payload.find(char::is_whitespace).unwrap_or(payload.len());
    &payload[..end]
}

/// The text a log row shows and copies: its time, level and message.
pub(crate) fn log_row_text(line: &LogLine) -> String {
    let (tag, _) = log_style(log_bucket(&line.entry.level));
    format!("{}  {:<5}  {}", line.at, tag, line.entry.payload)
}

const LONG_TOKEN_CHARS: usize = 24;
const BREAK_HINT: char = '\u{200B}';

struct WrappedText {
    display: String,
    offsets: Vec<usize>,
}

fn wrap_long_tokens(text: &str) -> WrappedText {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut display = String::with_capacity(text.len());
    let mut offsets = vec![0usize; text.len() + 1];
    let mut at = 0;
    while at < chars.len() {
        if chars[at].1.is_whitespace() {
            offsets[chars[at].0] = display.len();
            display.push(chars[at].1);
            at += 1;
            continue;
        }
        let start = at;
        while at < chars.len() && !chars[at].1.is_whitespace() {
            at += 1;
        }
        let breakable = at - start > LONG_TOKEN_CHARS;
        for k in start..at {
            let (byte, ch) = chars[k];
            offsets[byte] = display.len();
            display.push(ch);
            if breakable && k + 1 < at {
                display.push(BREAK_HINT);
            }
        }
    }
    offsets[text.len()] = display.len();
    WrappedText { display, offsets }
}

fn mapped_range(range: Range<usize>, map: &[usize], display_len: usize) -> Range<usize> {
    let start = map.get(range.start).copied().unwrap_or(display_len).min(display_len);
    let end = map.get(range.end).copied().unwrap_or(display_len).min(display_len);
    start..end
}

fn search_tokens(query: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = query.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        while at < chars.len() && chars[at].is_whitespace() {
            at += 1;
        }
        if at >= chars.len() {
            break;
        }
        let mut excluded = false;
        if chars[at] == '-' && at + 1 < chars.len() && !chars[at + 1].is_whitespace() {
            excluded = true;
            at += 1;
        }
        let mut term = String::new();
        if at < chars.len() && (chars[at] == '"' || chars[at] == '\'') {
            let quote = chars[at];
            at += 1;
            while at < chars.len() && chars[at] != quote {
                if chars[at] == '\\' && at + 1 < chars.len() {
                    at += 1;
                }
                term.push(chars[at]);
                at += 1;
            }
            if at < chars.len() && chars[at] == quote {
                at += 1;
            }
        } else {
            while at < chars.len() && !chars[at].is_whitespace() {
                term.push(chars[at]);
                at += 1;
            }
        }
        if !term.is_empty() {
            tokens.push((term, excluded));
        }
    }
    tokens
}

#[derive(Clone)]
struct QueryTerm {
    regex: Regex,
    excluded: bool,
}

/// A compiled search or exclusion filter shared by the log and connection
/// pages. Whitespace-separated terms all have to match; each term hits any of
/// the fields passed to [`Self::matches`]. Matching is case-insensitive.
#[derive(Clone)]
pub(crate) struct QueryMatcher {
    terms: Vec<QueryTerm>,
    error: Option<String>,
}

impl QueryMatcher {
    fn build(tokens: impl IntoIterator<Item = (String, bool)>, regex_mode: bool) -> Self {
        let mut terms = Vec::new();
        for (token, excluded) in tokens {
            let source = if regex_mode {
                token.clone()
            } else {
                regex::escape(&token)
            };
            match RegexBuilder::new(&source).case_insensitive(true).build() {
                Ok(regex) => terms.push(QueryTerm { regex, excluded }),
                Err(_) => {
                    return Self {
                        terms: Vec::new(),
                        error: Some(format!("“{token}”不是有效的正则表达式")),
                    };
                }
            }
        }
        Self {
            terms,
            error: None,
        }
    }

    /// The search box: plain terms unless regex mode is on, with `-term`
    /// meaning that a line must not contain it.
    pub(crate) fn search(query: &str, regex_mode: bool) -> Self {
        Self::build(search_tokens(query), regex_mode)
    }

    /// The exclusion rule always uses regex terms; all of them have to match
    /// before the row is hidden. An invalid regex leaves the matcher inactive.
    pub(crate) fn exclude(query: &str) -> Self {
        let tokens = query
            .split_whitespace()
            .map(|token| (token.to_owned(), false));
        Self::build(tokens, true)
    }

    /// Whether the matcher has at least one term and no invalid regex.
    pub(crate) fn active(&self) -> bool {
        self.error.is_none() && !self.terms.is_empty()
    }

    /// Whether every term hits at least one of `fields`; an excluded search
    /// term instead requires none of the fields to hit.
    pub(crate) fn matches(&self, fields: &[&str]) -> bool {
        self.terms.iter().all(|term| {
            let hit = fields.iter().any(|field| term.regex.is_match(field));
            if term.excluded { !hit } else { hit }
        })
    }

    /// Collects the byte ranges included terms match inside `field`, shifted
    /// by `offset` into the row's displayed text. Excluded terms are not
    /// highlighted because no visible line matches them.
    pub(crate) fn highlight(&self, field: &str, offset: usize, out: &mut Vec<Range<usize>>) {
        for term in &self.terms {
            if term.excluded {
                continue;
            }
            for found in term.regex.find_iter(field) {
                if found.end() > found.start() {
                    out.push(offset + found.start()..offset + found.end());
                }
            }
        }
    }
}

/// The error shown beside the exclusion rule field, if its regex is invalid.
pub(crate) fn hide_rule_error(query: &str) -> Option<String> {
    QueryMatcher::exclude(query).error
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogFilterSpec {
    pub query: String,
    pub hide_query: String,
    pub regex: bool,
    pub hide_enabled: bool,
    pub level: &'static str,
    pub source: Option<String>,
}

pub(crate) struct LogFilter {
    spec: LogFilterSpec,
    include: QueryMatcher,
    exclude: QueryMatcher,
    exclude_active: bool,
}

impl LogFilter {
    pub(crate) fn new(spec: LogFilterSpec) -> Self {
        let include = QueryMatcher::search(&spec.query, spec.regex);
        let exclude = QueryMatcher::exclude(&spec.hide_query);
        let exclude_active = spec.hide_enabled
            && !spec.hide_query.trim().is_empty()
            && exclude.error.is_none();
        Self {
            spec,
            include,
            exclude,
            exclude_active,
        }
    }

    pub(crate) fn spec(&self) -> &LogFilterSpec {
        &self.spec
    }

    pub(crate) fn matches(&self, line: &LogLine) -> bool {
        let bucket = log_bucket(&line.entry.level);
        if self.spec.level != "all" && bucket != self.spec.level {
            return false;
        }
        let source = log_source(&line.entry.payload);
        if let Some(wanted) = self.spec.source.as_deref()
            && source != wanted
        {
            return false;
        }
        let tag = log_style(bucket).0;
        let fields = [
            line.at.as_str(),
            tag,
            line.entry.level.as_str(),
            source,
            line.entry.payload.as_str(),
        ];
        if self.include.active() && !self.include.matches(&fields) {
            return false;
        }
        if self.exclude_active && self.exclude.matches(&fields) {
            return false;
        }
        true
    }

    fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if let Some(error) = &self.include.error {
            errors.push(format!("搜索：{error}"));
        }
        if self.spec.hide_enabled
            && let Some(error) = &self.exclude.error
        {
            errors.push(format!("排除规则：{error}"));
        }
        errors
    }
}

fn log_text_style(ink: ColorRole) -> TextStyleRefinement {
    let mut sample = mono("").line_height(rem(20.)).text_color(color(ink));
    sample.text_style().clone()
}

/// Combines fixed row styling (muted timestamp, colored level) with search
/// matches, splitting at every boundary so the ranges stay sorted and
/// non-overlapping as `SelectableText` requires.
pub(crate) fn combined_highlights(
    text_len: usize,
    base: &[(Range<usize>, HighlightStyle)],
    matches: &[Range<usize>],
    match_style: HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut points = Vec::with_capacity(base.len() * 2 + matches.len() * 2);
    let mut push = |range: &Range<usize>| {
        let start = range.start.min(text_len);
        let end = range.end.min(text_len);
        if start < end {
            points.push(start);
            points.push(end);
        }
    };
    for (range, _) in base {
        push(range);
    }
    for range in matches {
        push(range);
    }
    points.sort_unstable();
    points.dedup();

    let mut out = Vec::new();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end || end > text_len {
            continue;
        }
        let mut style = HighlightStyle::default();
        let mut covered = false;
        if let Some((_, base_style)) = base
            .iter()
            .find(|(range, _)| range.start <= start && end <= range.end)
        {
            style = *base_style;
            covered = true;
        }
        if matches
            .iter()
            .any(|range| range.start <= start && end <= range.end)
        {
            style.background_color = match_style.background_color;
            style.font_weight = Some(FontWeight::SEMIBOLD);
            covered = true;
        }
        if covered {
            out.push((start..end, style));
        }
    }
    out
}

fn log_row(
    line: &LogLine,
    include_match: &QueryMatcher,
    include_active: bool,
    time_style: &TextStyleRefinement,
    cell_style: &TextStyleRefinement,
    match_style: HighlightStyle,
    hover: Rgba,
) -> AnyElement {
    let bucket = log_bucket(&line.entry.level);
    let (tag, ink) = log_style(bucket);
    let payload = line.entry.payload.as_str();
    let wrapped = wrap_long_tokens(payload);
    let display_payload = wrapped.display;
    let payload_map = wrapped.offsets;
    let mut time_matches = Vec::new();
    let mut tag_matches = Vec::new();
    let mut payload_matches = Vec::new();
    if include_active {
        include_match.highlight(&line.at, 0, &mut time_matches);
        include_match.highlight(tag, 0, &mut tag_matches);
        include_match.highlight(payload, 0, &mut payload_matches);
    }
    let payload_matches: Vec<Range<usize>> = payload_matches
        .into_iter()
        .map(|range| mapped_range(range, &payload_map, display_payload.len()))
        .collect();
    let time_highlights = combined_highlights(line.at.len(), &[], &time_matches, match_style);
    let tag_base = [(
        0..tag.len(),
        HighlightStyle {
            color: Some(color(ink).into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        },
    )];
    let tag_highlights = combined_highlights(tag.len(), &tag_base, &tag_matches, match_style);
    let payload_highlights = combined_highlights(
        display_payload.len(),
        &[],
        &payload_matches,
        match_style,
    );
    div()
        .id(("log-line", line.id))
        .flex()
        .items_start()
        .gap(rem(12.))
        .w_full()
        .min_w_0()
        .px(rem(16.))
        .py(rem(5.))
        .cursor_text()
        .hover(move |style| style.bg(hover))
        .child(
            div().flex_none().w(rem(76.)).child(
                SelectableText::new(("log-time", line.id), line.at.clone())
                    .document_order(line.id * 4)
                    .text_style(time_style.clone())
                    .highlights(time_highlights),
            ),
        )
        .child(
            div().flex_none().w(rem(52.)).child(
                SelectableText::new(("log-level", line.id), tag)
                    .document_order(line.id * 4 + 1)
                    .text_style(cell_style.clone())
                    .highlights(tag_highlights),
            ),
        )
        .child(
            div().flex_1().min_w_0().child(
                SelectableText::new(("log-message", line.id), display_payload)
                    .document_order(line.id * 4 + 2)
                    .text_style(cell_style.clone())
                    .highlights(payload_highlights),
            ),
        )
        .into_any_element()
}

impl Myhomo {
    fn log_sources(&self) -> Vec<String> {
        let mut sources: Vec<String> = self.log_source_counts.keys().cloned().collect();
        if let Some(current) = &self.log_source
            && !self.log_source_counts.contains_key(current)
        {
            sources.push(current.clone());
        }
        sources.sort();
        sources
    }

    fn log_matches_filter(&self, line: &LogLine) -> bool {
        self.logs_filter
            .as_ref()
            .is_some_and(|filter| filter.matches(line))
    }

    /// Adds a received line to the retained log and the filtered view, keeping
    /// the list and source counts in step. Returns whether the line is visible
    /// under the current filter.
    pub(crate) fn push_log_line(&mut self, line: Rc<LogLine>, limit: usize) -> bool {
        let source = log_source(&line.entry.payload);
        if !source.is_empty() {
            *self.log_source_counts.entry(source.to_owned()).or_default() += 1;
        }
        let matched = self.log_matches_filter(&line);
        self.logs.push_front(line.clone());
        if matched {
            Rc::make_mut(&mut self.logs_view).push_front(line);
            if self.page == "logs" {
                self.logs_list.splice(0..0, 1);
            } else {
                self.logs_list_dirty = true;
            }
        }
        self.trim_logs(limit);
        matched
    }

    /// Drops the oldest logs beyond `limit`, from the retained log, filtered
    /// view, list state and source counts alike.
    pub(crate) fn trim_logs(&mut self, limit: usize) {
        while self.logs.len() > limit {
            let Some(line) = self.logs.pop_back() else {
                break;
            };
            let source = log_source(&line.entry.payload);
            if !source.is_empty() {
                let remove = match self.log_source_counts.get_mut(source) {
                    Some(count) => {
                        *count -= 1;
                        *count == 0
                    }
                    None => false,
                };
                if remove {
                    self.log_source_counts.remove(source);
                }
            }
            if self.log_matches_filter(&line) {
                let view = Rc::make_mut(&mut self.logs_view);
                if view.back().is_some_and(|last| last.id == line.id) {
                    let len = view.len();
                    view.pop_back();
                    if self.page == "logs" {
                        if len > 0 {
                            self.logs_list.splice(len - 1..len, 0);
                        }
                    } else {
                        self.logs_list_dirty = true;
                    }
                }
            }
        }
    }

    /// Rebuilds the virtual list's extent for the current filtered view with
    /// an initial row-height hint so the scrollbar is usable before rows are
    /// measured. Off-page log changes only update the view; the list is reset
    /// here when the page opens instead.
    pub(crate) fn reset_logs_list(&mut self) {
        let count = self.logs_view.len();
        if count == 0 {
            self.logs_list.reset(0);
            self.logs_list_hints_pending = false;
            self.logs_list_hints_requested = false;
            return;
        }
        if self.logs_list.viewport_bounds().size.height <= px(0.) {
            // The list drops its height hints on the first layout, so seed them
            // again once layout has set the viewport.
            self.logs_list.reset(count);
            self.logs_list_hints_pending = true;
            self.logs_list_hints_requested = false;
        } else {
            self.logs_list
                .reset_with_uniform_height(count, LOG_ROW_HEIGHT_HINT);
            self.logs_list_hints_pending = false;
            self.logs_list_hints_requested = false;
        }
    }

    /// The console opens on its newest line.
    pub(crate) fn log_scroll_to_top(&self) {
        self.logs_list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
    }

    pub(crate) fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.logs.clear();
        self.log_source_counts.clear();
        Rc::make_mut(&mut self.logs_view).clear();
        self.logs_list_hints_pending = false;
        self.logs_list_hints_requested = false;
        if self.page == "logs" {
            self.logs_list.reset(0);
            self.logs_list_dirty = false;
        } else {
            self.logs_list_dirty = true;
        }
        cx.notify();
    }

    pub(crate) fn page_logs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.logs_query.read(cx).value().to_string();
        let hide_query = self.logs_hide_query.read(cx).value().to_string();
        let spec = LogFilterSpec {
            query: query.clone(),
            hide_query,
            regex: self.settings.log_regex,
            hide_enabled: self.settings.log_hide_enabled,
            level: self.log_filter,
            source: self.log_source.clone(),
        };
        if self
            .logs_filter
            .as_ref()
            .is_none_or(|filter| filter.spec() != &spec)
        {
            let filter = LogFilter::new(spec);
            let view: VecDeque<Rc<LogLine>> = self
                .logs
                .iter()
                .filter(|line| filter.matches(line))
                .cloned()
                .collect();
            self.logs_view = Rc::new(view);
            self.reset_logs_list();
            self.logs_list_dirty = false;
            self.logs_filter = Some(filter);
        }
        if self.logs_list_hints_pending {
            if self.logs_view.is_empty() {
                self.logs_list_hints_pending = false;
                self.logs_list_hints_requested = false;
            } else if self.logs_list.viewport_bounds().size.height > px(0.) {
                self.logs_list.reset_with_uniform_height(
                    self.logs_view.len(),
                    LOG_ROW_HEIGHT_HINT,
                );
                self.logs_list_hints_pending = false;
                self.logs_list_hints_requested = false;
            } else if !self.logs_list_hints_requested {
                self.logs_list_hints_requested = true;
                cx.notify();
            }
        }
        let top = self.logs_list.logical_scroll_top();
        self.log_follow = top.item_ix == 0 && top.offset_in_item <= px(8.);

        let log_filter_state = self.logs_filter.as_ref().expect("log filter");
        let include_match = log_filter_state.include.clone();
        let errors = log_filter_state.errors();
        let matched = self.logs_view.len();
        let total = self.logs.len();

        let search = SearchField::new(&self.logs_query)
            .id("logs-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon(
                if self.settings.log_regex {
                    "regular_expression"
                } else {
                    "search"
                },
                20.,
                ColorRole::ON_SURFACE_VARIANT,
            ))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-logs-search", symbol("close", false), "清除搜索")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.logs_query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        })),
                )
            });
        let filter = ConnectedButtonGroup::new("log-filter", "日志级别")
            .options(FILTERS.iter().map(|(id, label)| (*id, *label)))
            .button_size(ButtonSize::Small)
            .selected(self.log_filter)
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                if let Some((id, _)) = FILTERS.iter().find(|(id, _)| *id == value.as_ref()) {
                    this.log_filter = id;
                    this.log_follow = true;
                    this.log_scroll_to_top();
                    cx.notify();
                }
            }));

        let sources = self.log_sources();
        let selected_source = self
            .log_source
            .as_deref()
            .and_then(|current| sources.iter().position(|source| source == current))
            .map(|index| index + 1)
            .unwrap_or(0);
        let source_options: Vec<SharedString> = std::iter::once(SharedString::from("全部来源"))
            .chain(sources.iter().cloned().map(SharedString::from))
            .collect();
        let source_choices = sources.clone();
        let source_select = ExposedDropdown::new("log-source-select", "来源")
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .width(150.)
            .options(source_options)
            .selected(Some(selected_source))
            .open(self.log_source_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.log_source_open = *open;
                cx.notify();
            }))
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                this.log_source = if *index == 0 {
                    None
                } else {
                    source_choices.get(*index - 1).cloned()
                };
                if this.log_follow {
                    this.log_scroll_to_top();
                }
                cx.notify();
            }));

        let paused = self.log_paused;
        let pause_icon = if paused { "play_arrow" } else { "pause" };
        let pause_label = if paused { "继续日志" } else { "暂停日志" };
        let pause_tip = if paused {
            "日志已暂停（点击继续输出）"
        } else {
            "暂停日志输出"
        };
        let base_count = if matched == total {
            format!("{total} 条")
        } else {
            format!("{matched} / {total} 条")
        };
        let count = if paused {
            format!("已暂停 · {base_count}")
        } else {
            base_count
        };
        let actions = vec![
            div()
                .w(rem(240.))
                .max_w_full()
                .child(input_context_menu(
                    "input-menu-logs-search",
                    self.logs_query.clone(),
                    search,
                ))
                .into_any_element(),
            source_select.into_any_element(),
            filter.into_any_element(),
            text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, count).into_any_element(),
            MaterialTooltip::plain("log-pause-tip", pause_tip)
                .trigger(
                    IconButton::new("log-pause", symbol(pause_icon, paused), pause_label)
                        .variant(IconButtonVariant::Tonal)
                        .toggle(true)
                        .selected(paused)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.log_paused = !this.log_paused;
                            if !this.log_paused && this.log_follow {
                                this.log_scroll_to_top();
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
            MaterialTooltip::plain("log-settings-tip", "日志筛选与显示设置")
                .trigger(
                    IconButton::new("log-settings", symbol("tune", false), "日志设置")
                        .variant(IconButtonVariant::Tonal)
                        .toggle(true)
                        .selected(self.log_settings_open)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.log_settings_open = true;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            MaterialTooltip::plain("clear-logs-tip", "清空日志")
                .trigger(
                    IconButton::new("clear-logs", symbol("delete", false), "清空日志")
                        .disabled(self.logs.is_empty())
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_logs(cx))),
                )
                .into_any_element(),
        ];

        let match_style = HighlightStyle {
            background_color: Some(color(ColorRole::TERTIARY_CONTAINER).into()),
            ..Default::default()
        };
        let time_style = log_text_style(ColorRole::ON_SURFACE_VARIANT);
        let cell_style = log_text_style(ColorRole::ON_SURFACE);
        let hover = gpui_kit_material::tokens::state::hovered(
            color(ColorRole::SURFACE_CONTAINER_LOWEST),
            color(ColorRole::ON_SURFACE),
        );
        let rows = self.logs_view.clone();
        let include_active = include_match.active();
        let log_list = list(self.logs_list.clone(), move |ix, _window, _cx| {
            rows.get(ix)
                .map(|line| {
                    log_row(
                        line,
                        &include_match,
                        include_active,
                        &time_style,
                        &cell_style,
                        match_style,
                        hover,
                    )
                })
                .unwrap_or_else(|| div().into_any_element())
        })
        .w_full()
        .flex_1()
        .min_h_0()
        .py(rem(8.));

        let empty_state = if self.logs.is_empty() {
            if self.log_paused {
                empty(
                    "pause_circle",
                    "日志已暂停",
                    "",
                )
            } else {
                empty(
                    "receipt_long",
                    "暂无日志",
                    "启动内核后可用。",
                )
            }
        } else {
            empty(
                "search_off",
                "没有匹配的日志",
                "调整筛选条件。",
            )
        };
        let error_bar = (!errors.is_empty()).then(|| {
            div()
                .flex_none()
                .w_full()
                .px(rem(16.))
                .py(rem(8.))
                .flex()
                .items_center()
                .gap(rem(8.))
                .bg(color(ColorRole::ERROR_CONTAINER))
                .border_b_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .child(icon("error", 18., ColorRole::ON_ERROR_CONTAINER))
                .child(text(
                    TypeRole::BodySmall,
                    ColorRole::ON_ERROR_CONTAINER,
                    errors.join("；"),
                ))
                .into_any_element()
        });
        let context_selection = self.log_context_selection.clone();
        let context_menu = MaterialContextMenu::new("log-context-menu", move |_window, _cx| {
            let selected = context_selection.clone();
            let has_selection = !selected.trim().is_empty();
            MaterialMenu::new("log-context-menu-items").item(
                MaterialMenuItem::new("复制选中文本")
                    .leading(symbol("content_copy", false))
                    .trailing_text("Ctrl+C")
                    .disabled(!has_selection)
                    .on_click(move |_, _, cx| {
                        if !selected.trim().is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(selected.clone()));
                        }
                    }),
            )
        });
        let empty = self.logs_view.is_empty();
        let content = div()
            .id("log-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.log_context_selection =
                        TextSelection::selected_text(window, cx).replace(BREAK_HINT, "");
                    cx.notify();
                }),
            )
            .when(empty, |d| d.child(empty_state))
            .when(!empty, |d| d.child(log_list));
        let scroll_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .flex()
            .flex_col()
            .child(context_menu)
            .child(content)
            .child(scrollbar_overlay(&LogScrollbar(self.logs_list.clone())));
        let console = div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(error_bar, |d, bar| d.child(bar))
            .child(scroll_area);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header("日志", false, actions))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(rem(PAGE_PAD))
                    .pb(rem(PAGE_PAD))
                    .child(
                        div()
                            .size_full()
                            .rounded(rem(16.))
                            .border_1()
                            .border_color(color(ColorRole::OUTLINE_VARIANT))
                            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                            .overflow_hidden()
                            .child(console),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of gpui shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    fn fields<'a>(
        time: &'a str,
        tag: &'a str,
        level: &'a str,
        payload: &'a str,
    ) -> Vec<&'a str> {
        vec![time, tag, level, log_source(payload), payload]
    }

    #[test]
    fn search_terms_include_and_exclude() {
        let matcher = QueryMatcher::search("TCP -HK", false);
        assert!(matcher.active());
        assert!(matcher.matches(&fields(
            "13:00:00",
            "INFO",
            "info",
            "[TCP] concord --> 10.0.0.1:443",
        )));
        assert!(!matcher.matches(&fields(
            "13:00:00",
            "INFO",
            "info",
            "[TCP] HK 01 --> 10.0.0.1:443",
        )));
        let dns = QueryMatcher::search("DNS blog.me", false);
        assert!(dns.matches(&fields(
            "13:00:01",
            "INFO",
            "info",
            "[DNS] query blog.me A",
        )));
        assert!(!dns.matches(&fields(
            "13:00:01",
            "INFO",
            "info",
            "[DNS] query example.com A",
        )));
    }

    #[test]
    fn tokenizer_keeps_quotes_and_negation() {
        assert_eq!(
            search_tokens(r#"TCP -HK "blog me" -"gateway timeout""#),
            vec![
                ("TCP".into(), false),
                ("HK".into(), true),
                ("blog me".into(), false),
                ("gateway timeout".into(), true),
            ]
        );
    }

    #[test]
    fn filter_combines_level_source_and_terms() {
        let entry = |level: &str, payload: &str| LogLine {
            id: 0,
            at: "13:00:00".into(),
            entry: crate::backend::api::LogEntry {
                level: level.into(),
                payload: payload.into(),
            },
        };
        let spec = LogFilterSpec {
            query: "dial".into(),
            hide_query: "timeout".into(),
            regex: false,
            hide_enabled: true,
            level: "warning",
            source: Some("[TCP]".into()),
        };
        let filter = LogFilter::new(spec);
        assert!(filter.matches(&entry("warning", "[TCP] dial failed")));
        assert!(!filter.matches(&entry("info", "[TCP] dial failed")));
        assert!(!filter.matches(&entry("warning", "[DNS] dial failed")));
        assert!(!filter.matches(&entry("warning", "[TCP] dial timeout")));
        assert!(!filter.matches(&entry("warning", "[TCP] connected")));
    }

    #[test]
    fn invalid_regex_reports_error_and_deactivates() {
        let matcher = QueryMatcher::search("[", true);
        assert!(!matcher.active());
        assert!(matcher.error.is_some());
        assert!(hide_rule_error("[").is_some());
        assert!(hide_rule_error("404").is_none());
    }

    #[test]
    fn source_is_the_first_payload_word() {
        assert_eq!(log_source("[TCP] concord --> example"), "[TCP]");
        assert_eq!(log_source("fetch answered 404"), "fetch");
        assert_eq!(log_source(""), "");
    }

    #[test]
    fn highlights_stay_sorted_and_disjoint() {
        let base = [
            (0..8, HighlightStyle::default()),
            (10..14, HighlightStyle::default()),
        ];
        let matches = vec![4..12, 12..15, 20..25];
        let out = combined_highlights(
            30,
            &base,
            &matches,
            HighlightStyle {
                background_color: Some(gpui_kit::transparent_black().into()),
                ..Default::default()
            },
        );
        assert!(out.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start));
    }

    #[test]
    fn long_tokens_get_break_hints_and_highlight_map() {
        let short = "[Provider] pull error: 404 Not Found";
        let wrapped = wrap_long_tokens(short);
        assert_eq!(wrapped.display, short);
        assert_eq!(
            mapped_range(11..15, &wrapped.offsets, wrapped.display.len()),
            11..15
        );

        let long_token = "x".repeat(40);
        let text = format!("[Provider] {long_token} pull error: 404 Not Found");
        let wrapped = wrap_long_tokens(&text);
        assert!(wrapped.display.contains('\u{200B}'));
        assert_eq!(wrapped.display.replace('\u{200B}', ""), text);
        let mapped = mapped_range(11..16, &wrapped.offsets, wrapped.display.len());
        assert_eq!(wrapped.display[mapped].replace('\u{200B}', ""), "xxxxx");
    }
}
