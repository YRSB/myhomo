use std::collections::BTreeSet;
use std::ops::Range;

use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;
use regex::{Regex, RegexBuilder};

use crate::app::{LogLine, Myhomo};
use crate::ui::*;

/// The log levels the page filters by.
const FILTERS: [(&str, &str); 4] = [
    ("all", "全部"),
    ("info", "信息"),
    ("warning", "警告"),
    ("error", "错误"),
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

/// A log's source type: the first word of its payload, such as `[TCP]`,
/// `[Provider]` or `fetch`. This is the same "type" zashboard derives.
fn log_source(payload: &str) -> &str {
    let end = payload.find(char::is_whitespace).unwrap_or(payload.len());
    &payload[..end]
}

/// The text a log row shows and copies: its time, level and message.
fn log_row_text(line: &LogLine) -> String {
    let (tag, _) = log_style(log_bucket(&line.entry.level));
    format!("{}  {:<5}  {}", line.at, tag, line.entry.payload)
}

/// Tokens longer than this get invisible break hints between their characters
/// so a long identifier fills the rest of the current line before wrapping.
const LONG_TOKEN_CHARS: usize = 24;
const BREAK_HINT: char = '\u{200B}';

/// Inserts zero-width break opportunities inside very long unbroken tokens,
/// returning the display text and a map from source byte offsets to display
/// byte offsets.
fn wrap_long_tokens(text: &str) -> (String, Vec<usize>) {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = String::with_capacity(text.len());
    let mut map = vec![0usize; text.len() + 1];
    let mut at = 0;
    while at < chars.len() {
        if chars[at].1.is_whitespace() {
            map[chars[at].0] = out.len();
            out.push(chars[at].1);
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
            map[byte] = out.len();
            out.push(ch);
            if breakable && k + 1 < at {
                out.push(BREAK_HINT);
            }
        }
    }
    map[text.len()] = out.len();
    (out, map)
}

fn mapped_range(range: Range<usize>, map: &[usize], display_len: usize) -> Range<usize> {
    let start = map.get(range.start).copied().unwrap_or(display_len).min(display_len);
    let end = map.get(range.end).copied().unwrap_or(display_len).min(display_len);
    start..end
}

/// Splits a search query into `(term, excluded)` pairs. Whitespace separates
/// terms; a leading `-` excludes the term, and quotes keep a term with
/// spaces together (`TCP -HK`, `"gateway timeout" -debug`).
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

struct QueryTerm {
    regex: Regex,
    excluded: bool,
}

/// A compiled search or exclusion filter. Whitespace-separated terms all have
/// to match; each term may hit the time, level, source or content fields.
struct QueryMatcher {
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
    fn search(query: &str, regex_mode: bool) -> Self {
        Self::build(search_tokens(query), regex_mode)
    }

    /// The exclusion rule always uses regex terms; all of them have to match
    /// before the line is hidden.
    fn exclude(query: &str) -> Self {
        let tokens = query
            .split_whitespace()
            .map(|token| (token.to_owned(), false));
        Self::build(tokens, true)
    }

    fn active(&self) -> bool {
        self.error.is_none() && !self.terms.is_empty()
    }

    fn matches(&self, fields: &[&str]) -> bool {
        self.terms.iter().all(|term| {
            let hit = fields.iter().any(|field| term.regex.is_match(field));
            if term.excluded { !hit } else { hit }
        })
    }

    /// Collects the byte ranges included terms match inside `field`, shifted
    /// by `offset` into the row's displayed text. Excluded terms are not
    /// highlighted because no visible line matches them.
    fn highlight(&self, field: &str, offset: usize, out: &mut Vec<Range<usize>>) {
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

/// The monospace text style log rows are laid out with, including its
/// selectable runs.
fn log_text_style(ink: ColorRole) -> TextStyleRefinement {
    let mut sample = mono("").line_height(rem(20.)).text_color(color(ink));
    sample.text_style().clone()
}

/// Combines fixed row styling (muted timestamp, colored level) with search
/// matches, splitting at every boundary so the ranges stay sorted and
/// non-overlapping as `SelectableText` requires.
fn combined_highlights(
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

impl Myhomo {
    fn log_sources(&self) -> Vec<String> {
        let mut sources = BTreeSet::new();
        for line in &self.logs {
            let source = log_source(&line.entry.payload);
            if !source.is_empty() {
                sources.insert(source.to_owned());
            }
        }
        if let Some(current) = &self.log_source {
            sources.insert(current.clone());
        }
        sources.into_iter().collect()
    }

    pub(crate) fn page_logs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The console follows its newest line at the top while it shows it.
        // With no line arrived since the last frame, an offset that actually
        // moved is the reader's scroll: away from the top it pauses
        // following, back at the top it resumes. Compared with the previous
        // offset, not the current position, so toggling follow at the top
        // sticks.
        let scroll = &self.scrolls.logs;
        let scroll_y = scroll.offset().y.as_f32();
        let max_y = scroll.max_offset().y.as_f32();
        let at_top = scroll.offset().y >= px(-8.);
        if self.logs_rendered == self.logs.len()
            && max_y == self.logs_max_scroll_y
            && scroll_y != self.logs_scroll_y
        {
            self.log_follow = at_top;
        }
        self.logs_scroll_y = scroll_y;
        self.logs_max_scroll_y = max_y;
        self.logs_rendered = self.logs.len();

        let query = self.logs_query.read(cx).value().to_string();
        let hide_query = self.logs_hide_query.read(cx).value().to_string();
        let include_match = QueryMatcher::search(&query, self.settings.log_regex);
        let exclude_match = QueryMatcher::exclude(&hide_query);
        let hide_enabled = self.settings.log_hide_enabled;
        let exclude_active =
            hide_enabled && !hide_query.trim().is_empty() && exclude_match.error.is_none();
        let mut errors = Vec::new();
        if let Some(error) = &include_match.error {
            errors.push(format!("搜索：{error}"));
        }
        if hide_enabled {
            if let Some(error) = &exclude_match.error {
                errors.push(format!("排除规则：{error}"));
            }
        }

        let level_filter = self.log_filter;
        let source_filter = self.log_source.as_deref();
        let matching: Vec<&LogLine> = self
            .logs
            .iter()
            .filter(|line| {
                let bucket = log_bucket(&line.entry.level);
                if level_filter != "all" && bucket != level_filter {
                    return false;
                }
                if let Some(source) = source_filter {
                    if log_source(&line.entry.payload) != source {
                        return false;
                    }
                }
                let tag = log_style(bucket).0;
                let fields = [
                    line.at.as_str(),
                    tag,
                    line.entry.level.as_str(),
                    log_source(&line.entry.payload),
                    line.entry.payload.as_str(),
                ];
                if include_match.active() && !include_match.matches(&fields) {
                    return false;
                }
                if exclude_active && exclude_match.matches(&fields) {
                    return false;
                }
                true
            })
            .collect();
        let matched = matching.len();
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
                    // A filter keeps following from the newest line.
                    this.log_follow = true;
                    this.scrolls.logs.set_offset(Point::default());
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
                    this.scrolls.logs.set_offset(Point::default());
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
                                this.scrolls.logs.set_offset(Point::default());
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
        let visible_copy: Vec<String> = matching.iter().map(|line| log_row_text(line)).collect();
        let time_style = log_text_style(ColorRole::ON_SURFACE_VARIANT);
        let cell_style = log_text_style(ColorRole::ON_SURFACE);
        let lines: Vec<AnyElement> = matching
            .iter()
            .map(|line| {
                let bucket = log_bucket(&line.entry.level);
                let (tag, ink) = log_style(bucket);
                let hover = gpui_kit_material::tokens::state::hovered(
                    color(ColorRole::SURFACE_CONTAINER_LOWEST),
                    color(ColorRole::ON_SURFACE),
                );
                let payload = line.entry.payload.as_str();
                let (display_payload, payload_map) = wrap_long_tokens(payload);
                let mut time_matches = Vec::new();
                let mut tag_matches = Vec::new();
                let mut payload_matches = Vec::new();
                if include_match.active() {
                    include_match.highlight(&line.at, 0, &mut time_matches);
                    include_match.highlight(tag, 0, &mut tag_matches);
                    include_match.highlight(payload, 0, &mut payload_matches);
                }
                let payload_matches: Vec<Range<usize>> = payload_matches
                    .into_iter()
                    .map(|range| mapped_range(range, &payload_map, display_payload.len()))
                    .collect();
                let time_highlights =
                    combined_highlights(line.at.len(), &[], &time_matches, match_style);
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
                // Three columns: only the message column wraps, so long
                // payloads stay under the content rather than the timestamp.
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
            })
            .collect();

        let empty_state = if self.logs.is_empty() {
            if self.log_paused {
                empty(
                    "pause_circle",
                    "日志已暂停",
                    "点击右上角的继续按钮恢复日志输出。",
                )
            } else {
                empty(
                    "receipt_long",
                    "暂无日志",
                    "启动内核后，内核日志会在这里实时滚动。",
                )
            }
        } else {
            empty(
                "search_off",
                "没有匹配的日志",
                "换个关键词，或调整日志级别、来源与排除规则。",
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
            let all_text = visible_copy.join("\n");
            let has_visible = !visible_copy.is_empty();
            MaterialMenu::new("log-context-menu-items")
                .item(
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
                .item(
                    MaterialMenuItem::new("复制全部可见日志")
                        .leading(symbol("copy_all", false))
                        .disabled(!has_visible)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(all_text.clone()));
                        }),
                )
        });
        let content = div()
            .id("log-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.log_context_selection =
                        TextSelection::selected_text(window, cx).replace(BREAK_HINT, "");
                    cx.notify();
                }),
            )
            .when(lines.is_empty(), |d| d.child(empty_state))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w_0()
                    .py(rem(8.))
                    .children(lines),
            );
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
            .child(scrollbar_overlay(scroll));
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
        let (display, map) = wrap_long_tokens(short);
        assert_eq!(display, short);
        assert_eq!(mapped_range(11..15, &map, display.len()), 11..15);

        let long_token = "x".repeat(40);
        let text = format!("[Provider] {long_token} pull error: 404 Not Found");
        let (display, map) = wrap_long_tokens(&text);
        assert!(display.contains('\u{200B}'));
        assert_eq!(display.replace('\u{200B}', ""), text);
        let mapped = mapped_range(11..16, &map, display.len());
        assert_eq!(display[mapped].replace('\u{200B}', ""), "xxxxx");
    }
}
