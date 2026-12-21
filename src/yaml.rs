//! A small, forgiving YAML scanner used to colour configuration text and the
//! YAML editor. It is not a parser: it identifies comments, keys, scalar
//! values (with numbers and booleans told apart), anchors, tags, flow
//! punctuation and block-scalar content, while carrying block scalars and
//! multi-line quoted strings across lines.
use std::ops::Range;

use gpui_kit::base::input::{
    FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, InputHighlighterFactory,
    Rope,
};
use gpui_kit::{FontStyle, FontWeight, HighlightStyle, SharedString, Window};
use gpui_kit_material::color::ColorRole;
use gpui_kit_material::theme::color;

/// The semantic class of a highlighted run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Key,
    String,
    Number,
    Bool,
    Comment,
    Anchor,
    Tag,
    Punctuation,
    Directive,
    Block,
}

/// One highlighted byte range in the source text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// The highlighted spans of a whole document, sorted and non-overlapping.
#[derive(Clone, Debug, Default)]
pub struct Document {
    spans: Vec<Span>,
}

impl Document {
    /// Scan `text` into highlighted spans.
    pub fn parse(text: &str) -> Self {
        let mut spans = Vec::new();
        let mut block: Option<usize> = None;
        let mut quote: Option<u8> = None;
        let bytes = text.as_bytes();
        let mut pos = 0usize;
        while pos < bytes.len() {
            let line_end_nl = bytes[pos..]
                .iter()
                .position(|&b| b == b'\n')
                .map(|i| pos + i)
                .unwrap_or(bytes.len());
            let line_end = if line_end_nl > pos && bytes[line_end_nl - 1] == b'\r' {
                line_end_nl - 1
            } else {
                line_end_nl
            };
            scan_line(
                &text[pos..line_end],
                pos,
                &mut spans,
                &mut block,
                &mut quote,
            );
            pos = if line_end_nl < bytes.len() {
                line_end_nl + 1
            } else {
                bytes.len()
            };
        }
        Self { spans }
    }

    /// The spans touching `range`, in source order.
    pub fn overlapping(&self, range: &Range<usize>) -> &[Span] {
        let start = self.spans.partition_point(|span| span.end <= range.start);
        let count = self.spans[start..]
            .iter()
            .take_while(|span| span.start < range.end)
            .count();
        &self.spans[start..start + count]
    }

    #[cfg(test)]
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }
}

/// The paint for one token class in the current Material scheme.
pub fn highlight_style(kind: Kind) -> HighlightStyle {
    let (role, weight, style) = match kind {
        Kind::Key => (ColorRole::PRIMARY, Some(FontWeight::MEDIUM), None),
        Kind::String | Kind::Block => (ColorRole::ON_TINT_TEAL, None, None),
        Kind::Number => (ColorRole::ON_TINT_ORANGE, None, None),
        Kind::Bool => (ColorRole::ON_TINT_PURPLE, None, None),
        Kind::Comment => (ColorRole::ON_SURFACE_VARIANT, None, Some(FontStyle::Italic)),
        Kind::Anchor => (ColorRole::ON_TINT_PINK, None, None),
        Kind::Tag => (ColorRole::ON_TINT_AMBER, None, None),
        Kind::Punctuation => (ColorRole::ON_SURFACE_VARIANT, None, None),
        Kind::Directive => (ColorRole::ON_TINT_PURPLE, Some(FontWeight::SEMIBOLD), None),
    };
    HighlightStyle {
        color: Some(color(role).into()),
        font_weight: weight,
        font_style: style,
        ..Default::default()
    }
}

/// The component code editor's theme, with its editor ground, active line and
/// gutter matched to the Material surfaces the YAML panels paint on.
pub fn highlight_theme() -> gpui_kit::component::highlighter::HighlightTheme {
    let mut theme = if gpui_kit_material::theme::is_dark() {
        (*gpui_kit::component::highlighter::HighlightTheme::default_dark()).clone()
    } else {
        (*gpui_kit::component::highlighter::HighlightTheme::default_light()).clone()
    };
    theme.name = "myhomo-material".into();
    theme.style.editor_background = Some(color(ColorRole::SURFACE_CONTAINER_LOWEST).into());
    theme.style.editor_foreground = Some(color(ColorRole::ON_SURFACE).into());
    theme.style.editor_active_line = Some(color(ColorRole::SURFACE_CONTAINER_LOW).into());
    theme.style.editor_gutter_background =
        Some(color(ColorRole::SURFACE_CONTAINER_LOWEST).into());
    theme
}

/// A code-editor highlighter factory for YAML.
pub fn highlighter_factory() -> InputHighlighterFactory {
    std::rc::Rc::new(|_language: &str| {
        let highlighter: Box<dyn InputHighlighter> = Box::new(YamlHighlighter {
            document: Document::default(),
        });
        Some(highlighter)
    })
}

struct YamlHighlighter {
    document: Document,
}

impl InputHighlighter for YamlHighlighter {
    fn language(&self) -> SharedString {
        "yaml".into()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut gpui_kit::Context<gpui_kit::base::input::EditorState>,
    ) {
        let text = text.to_string();
        self.document = Document::parse(&text);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        window: &mut Window,
        cx: &mut gpui_kit::Context<gpui_kit::base::input::EditorState>,
    ) {
        if let Some((_, text)) = edits.last() {
            self.update(None, text, folding, window, cx);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::new();
        let mut cursor = range.start.max(0);
        let end = range.end;
        if cursor >= end {
            return runs;
        }
        for span in self.document.overlapping(range) {
            let start = span.start.max(range.start);
            let span_end = span.end.min(end);
            if start >= span_end {
                continue;
            }
            if cursor < start {
                runs.push((cursor..start, HighlightStyle::default()));
            }
            if start < cursor {
                continue;
            }
            runs.push((start..span_end, highlight_style(span.kind)));
            cursor = span_end;
        }
        if cursor < end {
            runs.push((cursor..end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }

    fn fold_ranges_for_edit(&self, _range: Range<usize>, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

struct LineState<'a> {
    line: &'a str,
    base: usize,
    spans: &'a mut Vec<Span>,
}

impl LineState<'_> {
    fn push(&mut self, start: usize, end: usize, kind: Kind) {
        if start < end {
            self.spans.push(Span {
                start: self.base + start,
                end: self.base + end,
                kind,
            });
        }
    }

    fn push_trimmed(&mut self, start: usize, end: usize, kind: Kind) {
        if start >= end {
            return;
        }
        let text = &self.line[start..end];
        let trimmed = text.trim_end_matches([' ', '\t']);
        self.push(start, start + trimmed.len(), kind);
    }
}

fn scan_line(
    line: &str,
    base: usize,
    spans: &mut Vec<Span>,
    block: &mut Option<usize>,
    quote: &mut Option<u8>,
) {
    if line.is_empty() {
        return;
    }
    let bytes = line.as_bytes();
    let len = bytes.len();
    let indent = leading_indent(bytes);
    let mut state = LineState {
        line,
        base,
        spans,
    };

    if let Some(min_indent) = *block {
        if line.trim().is_empty() {
            return;
        }
        if indent >= min_indent {
            state.push(indent, len, Kind::Block);
            return;
        }
        *block = None;
    }

    if let Some(q) = *quote {
        let (end, closed) = scan_quoted(line, 0, q);
        state.push(0, end, Kind::String);
        if !closed {
            return;
        }
        *quote = None;
        scan_value(line, end, base, spans, indent, block, quote);
        return;
    }

    let mut i = indent;
    if i >= len {
        return;
    }
    if bytes[i] == b'#' {
        state.push_trimmed(i, len, Kind::Comment);
        return;
    }

    // Document markers and `%` directives.
    let trimmed = &line[i..];
    if trimmed.starts_with("---") || trimmed.starts_with("...") {
        let after = bytes.get(i + 3).copied();
        if after.is_none() || after.is_some_and(|b| b.is_ascii_whitespace() || b == b'#') {
            state.push(i, i + 3, Kind::Directive);
            scan_value(line, i + 3, base, spans, indent, block, quote);
            return;
        }
    }
    if bytes[i] == b'%' {
        state.push_trimmed(i, len, Kind::Directive);
        return;
    }

    // Sequence entry markers, possibly repeated (`- - item`).
    loop {
        if i >= len {
            return;
        }
        if bytes[i] == b'-' && (i + 1 == len || bytes[i + 1].is_ascii_whitespace()) {
            state.push(i, i + 1, Kind::Punctuation);
            i += 1;
            i = skip_horizontal_ws(bytes, i);
            if i >= len {
                return;
            }
            if bytes[i] == b'#'
                && (i == 0 || bytes[i - 1].is_ascii_whitespace())
            {
                state.push_trimmed(i, len, Kind::Comment);
                return;
            }
            continue;
        }
        if bytes[i] == b'?' && (i + 1 == len || bytes[i + 1].is_ascii_whitespace()) {
            state.push(i, i + 1, Kind::Punctuation);
            i += 1;
            i = skip_horizontal_ws(bytes, i);
            continue;
        }
        break;
    }
    if i >= len {
        return;
    }
    if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
        state.push_trimmed(i, len, Kind::Comment);
        return;
    }

    if let Some(colon) = find_mapping_colon(&line[i..]) {
        let colon = i + colon;
        let key = &line[i..colon];
        let key = key.trim_end_matches([' ', '\t']);
        if !key.is_empty() {
            state.push(i, i + key.len(), Kind::Key);
        }
        state.push(colon, colon + 1, Kind::Punctuation);
        scan_value(line, colon + 1, base, spans, indent, block, quote);
    } else {
        scan_value(line, i, base, spans, indent, block, quote);
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_value(
    line: &str,
    start: usize,
    base: usize,
    spans: &mut Vec<Span>,
    indent: usize,
    block: &mut Option<usize>,
    quote: &mut Option<u8>,
) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let i = skip_horizontal_ws(bytes, start);
    if i >= len {
        return;
    }
    if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
        let mut state = LineState {
            line,
            base,
            spans,
        };
        state.push_trimmed(i, len, Kind::Comment);
        return;
    }

    // A block scalar header opens content on the following, more indented lines.
    if matches!(bytes[i], b'|' | b'>') {
        let mut j = i + 1;
        let mut explicit = 0usize;
        let mut chomp = false;
        while j < len {
            match bytes[j] {
                b'+' | b'-' if !chomp => {
                    chomp = true;
                    j += 1;
                }
                b'0'..=b'9' if explicit == 0 => {
                    explicit = usize::from(bytes[j] - b'0');
                    j += 1;
                }
                _ => break,
            }
        }
        let after_ok = j == len
            || bytes[j].is_ascii_whitespace()
            || (bytes[j] == b'#' && (j == 0 || bytes[j - 1].is_ascii_whitespace()));
        if after_ok {
            {
                let mut state = LineState {
                    line,
                    base,
                    spans,
                };
                state.push(i, j, Kind::Punctuation);
                let rest = skip_horizontal_ws(bytes, j);
                if rest < len
                    && bytes[rest] == b'#'
                    && (rest == 0 || bytes[rest - 1].is_ascii_whitespace())
                {
                    state.push_trimmed(rest, len, Kind::Comment);
                }
            }
            *block = Some(indent + explicit.max(1));
            return;
        }
    }

    let mut flows: Vec<FlowCtx> = Vec::new();
    let mut i = i;
    while i < len {
        i = skip_horizontal_ws(bytes, i);
        if i >= len {
            break;
        }
        if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let mut state = LineState {
                line,
                base,
                spans,
            };
            state.push_trimmed(i, len, Kind::Comment);
            return;
        }

        // Flow collection structure.
        match bytes[i] {
            b'{' => {
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, i + 1, Kind::Punctuation);
                }
                flows.push(FlowCtx {
                    close: b'}',
                    map: true,
                    expect_key: true,
                });
                i += 1;
                continue;
            }
            b'[' => {
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, i + 1, Kind::Punctuation);
                }
                flows.push(FlowCtx {
                    close: b']',
                    map: false,
                    expect_key: false,
                });
                i += 1;
                continue;
            }
            b'}' | b']' => {
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, i + 1, Kind::Punctuation);
                }
                if flows.last().is_some_and(|flow| flow.close == bytes[i]) {
                    flows.pop();
                }
                i += 1;
                continue;
            }
            b',' => {
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, i + 1, Kind::Punctuation);
                }
                if let Some(flow) = flows.last_mut() {
                    flow.expect_key = flow.map;
                }
                i += 1;
                continue;
            }
            _ => {}
        }

        if flows.last().is_some_and(|flow| flow.map && flow.expect_key) {
            if bytes[i] == b':' {
                // An empty key before the colon.
                if let Some(flow) = flows.last_mut() {
                    flow.expect_key = false;
                }
            } else if let Some(rel) = find_flow_key_colon(&line[i..]) {
                let colon = i + rel;
                let key = line[i..colon].trim_end_matches([' ', '\t']);
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    if !key.is_empty() {
                        state.push(i, i + key.len(), Kind::Key);
                    }
                    state.push(colon, colon + 1, Kind::Punctuation);
                }
                if let Some(flow) = flows.last_mut() {
                    flow.expect_key = false;
                }
                i = colon + 1;
                continue;
            } else {
                if let Some(flow) = flows.last_mut() {
                    flow.expect_key = false;
                }
            }
        }

        let b = bytes[i];
        match b {
            b':' => {
                let mut state = LineState {
                    line,
                    base,
                    spans,
                };
                state.push(i, i + 1, Kind::Punctuation);
                i += 1;
                continue;
            }
            b'\'' | b'"' => {
                let (end, closed) = scan_quoted(line, i, b);
                {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, end, Kind::String);
                }
                i = end;
                if !closed {
                    *quote = Some(b);
                    return;
                }
                continue;
            }
            b'&' | b'*' => {
                let mut j = i + 1;
                while j < len && !bytes[j].is_ascii_whitespace() && !is_flow_punct(bytes[j]) {
                    j += 1;
                }
                if j > i + 1 {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, j, Kind::Anchor);
                    i = j;
                    continue;
                }
            }
            b'!' => {
                let mut j = i + 1;
                if j < len && bytes[j] == b'<' {
                    while j < len && bytes[j] != b'>' {
                        j += 1;
                    }
                    if j < len {
                        j += 1;
                    }
                } else {
                    while j < len && !bytes[j].is_ascii_whitespace() && !is_flow_punct(bytes[j]) {
                        j += 1;
                    }
                }
                if j > i + 1 {
                    let mut state = LineState {
                        line,
                        base,
                        spans,
                    };
                    state.push(i, j, Kind::Tag);
                    i = j;
                    continue;
                }
            }
            _ => {}
        }

        // A plain scalar: runs until a structural delimiter, a comment that
        // starts after whitespace, or the end of the line.
        let start = i;
        let mut j = i;
        let mut end = i;
        while j < len {
            let byte = bytes[j];
            if byte == b'#' && (j == 0 || bytes[j - 1].is_ascii_whitespace()) {
                break;
            }
            if !flows.is_empty() && is_flow_punct(byte) {
                break;
            }
            if byte == b':' {
                let next = bytes.get(j + 1).copied();
                let separator = next.is_none()
                    || next.is_some_and(|n| {
                        n.is_ascii_whitespace() || matches!(n, b',' | b'}' | b']')
                    });
                if separator {
                    break;
                }
            }
            if !byte.is_ascii_whitespace() {
                end = j + 1;
            }
            j += 1;
        }
        if end <= start {
            // Ensure forward progress on unexpected input.
            let mut char_end = start + 1;
            while char_end < len && !line.is_char_boundary(char_end) {
                char_end += 1;
            }
            end = char_end;
            j = char_end;
        }
        let text = &line[start..end];
        let kind = if is_number(text) {
            Kind::Number
        } else if is_bool_or_null(text) {
            Kind::Bool
        } else {
            Kind::String
        };
        {
            let mut state = LineState {
                line,
                base,
                spans,
            };
            state.push(start, end, kind);
        }
        i = j.max(end);
    }
}

#[derive(Clone, Copy)]
struct FlowCtx {
    close: u8,
    map: bool,
    expect_key: bool,
}

fn leading_indent(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count()
}

fn skip_horizontal_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
}

fn is_flow_punct(byte: u8) -> bool {
    matches!(byte, b',' | b'[' | b']' | b'{' | b'}')
}

/// The byte index of the colon that makes the rest of the line a mapping
/// entry, if any. A colon only separates when the next byte is whitespace or
/// the line ends, so URLs, times and host:port values stay scalars.
fn find_mapping_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' {
                if escaped {
                    escaped = false;
                    i += 1;
                    continue;
                }
                if b == b'\\' {
                    escaped = true;
                    i += 1;
                    continue;
                }
            }
            if b == q {
                if q == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                quote = Some(b);
                i += 1;
            }
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => return None,
            b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b':' if depth <= 0 => {
                let next = bytes.get(i + 1).copied();
                if next.is_none() || next.is_some_and(|n| n.is_ascii_whitespace()) {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

/// The colon ending a key in a flow mapping (`{a: 1, b: 2}`).
fn find_flow_key_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let quoted_key = matches!(bytes.first(), Some(b'\'' | b'"'));
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut closed_quote = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' {
                if escaped {
                    escaped = false;
                    i += 1;
                    continue;
                }
                if b == b'\\' {
                    escaped = true;
                    i += 1;
                    continue;
                }
            }
            if b == q {
                if q == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = None;
                closed_quote = true;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                quote = Some(b);
                i += 1;
            }
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => return None,
            b',' | b'}' | b']' | b'[' | b'{' => return None,
            b':' => {
                let next = bytes.get(i + 1).copied();
                let separator = next.is_none()
                    || next.is_some_and(|n| {
                        n.is_ascii_whitespace() || matches!(n, b',' | b'}' | b']')
                    })
                    || (quoted_key && closed_quote);
                if separator {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

/// Scans from `start` (which points at `q`) through the closing quote, or to
/// the end of the line when the scalar continues on the next line.
fn scan_quoted(line: &str, start: usize, q: u8) -> (usize, bool) {
    let bytes = line.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if q == b'"' {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                return (i + 1, true);
            }
        } else if b == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            return (i + 1, true);
        }
        i += 1;
    }
    (bytes.len(), false)
}

fn is_number(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(lower.as_str(), ".inf" | "+.inf" | "-.inf" | ".nan") {
        return true;
    }
    let t = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return !hex.is_empty()
            && hex
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == '_');
    }
    if let Some(oct) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        return !oct.is_empty()
            && oct
                .chars()
                .all(|c| c.is_ascii_digit() && c < '8' || c == '_');
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() {
        return false;
    }
    let mut digits = 0usize;
    let mut dots = 0usize;
    let mut exponent = false;
    let mut exp_digits = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '0'..='9' => {
                if exponent {
                    exp_digits += 1;
                } else {
                    digits += 1;
                }
                i += 1;
            }
            '_' => {
                if i == 0 {
                    return false;
                }
                i += 1;
            }
            '.' if !exponent && dots == 0 && digits > 0 => {
                dots = 1;
                i += 1;
            }
            'e' | 'E' if !exponent && digits > 0 => {
                exponent = true;
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                if i >= chars.len() || !chars[i].is_ascii_digit() {
                    return false;
                }
            }
            _ => return false,
        }
    }
    if exponent { exp_digits > 0 } else { digits > 0 }
}

fn is_bool_or_null(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "~"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_at(text: &str, doc: &Document, needle: &str) -> Kind {
        let offset = text.find(needle).expect("needle in test text");
        let span = doc
            .overlapping(&(offset..offset + 1))
            .first()
            .expect("highlighted span");
        span.kind
    }

    #[test]
    fn highlights_common_config() {
        let text = "\
# top comment
mixed-port: 17891
allow-lan: true
mode: rule
proxy-groups:
  - name: \"Select #1\"
    type: select
    proxies: [HK 01, DIRECT]
    labels: {region: hk, tier: 1}
rules:
  - DOMAIN-SUFFIX,example.com,Proxy
url: https://example.com/#frag
script: |
  def main():
    return \"# not a comment\"
other: &base {a: *ref, url: http://x}
";
        let doc = Document::parse(text);
        assert_eq!(kind_at(text, &doc, "# top comment"), Kind::Comment);
        assert_eq!(kind_at(text, &doc, "mixed-port"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "17891"), Kind::Number);
        assert_eq!(kind_at(text, &doc, "allow-lan"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "true"), Kind::Bool);
        assert_eq!(kind_at(text, &doc, "rule"), Kind::String);
        assert_eq!(kind_at(text, &doc, "proxy-groups"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "\"Select #1\""), Kind::String);
        assert_eq!(kind_at(text, &doc, "type"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "select"), Kind::String);
        assert_eq!(kind_at(text, &doc, "HK 01"), Kind::String);
        assert_eq!(kind_at(text, &doc, "DIRECT"), Kind::String);
        assert_eq!(kind_at(text, &doc, "region"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "hk"), Kind::String);
        assert_eq!(kind_at(text, &doc, "tier"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "1}"), Kind::Number);
        assert_eq!(
            kind_at(text, &doc, "DOMAIN-SUFFIX,example.com,Proxy"),
            Kind::String
        );
        assert_eq!(kind_at(text, &doc, "url"), Kind::Key);
        assert_eq!(
            kind_at(text, &doc, "https://example.com/#frag"),
            Kind::String
        );
        assert_eq!(kind_at(text, &doc, "script"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "def main():"), Kind::Block);
        assert_eq!(kind_at(text, &doc, "return \"# not a comment\""), Kind::Block);
        assert_eq!(kind_at(text, &doc, "other"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "&base"), Kind::Anchor);
        assert_eq!(kind_at(text, &doc, "a"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "*ref"), Kind::Anchor);
        assert_eq!(kind_at(text, &doc, "url"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "http://x"), Kind::String);
    }

    #[test]
    fn tracks_block_scalars_and_quoted_lines() {
        let text = "\
key: >-
  first line
  second line
next: value
long: \"starts here
  continues\"
after: 2
";
        let doc = Document::parse(text);
        assert_eq!(kind_at(text, &doc, "key"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "first line"), Kind::Block);
        assert_eq!(kind_at(text, &doc, "second line"), Kind::Block);
        assert_eq!(kind_at(text, &doc, "next"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "value"), Kind::String);
        assert_eq!(kind_at(text, &doc, "starts here"), Kind::String);
        assert_eq!(kind_at(text, &doc, "continues"), Kind::String);
        assert_eq!(kind_at(text, &doc, "after"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "2"), Kind::Number);
    }

    #[test]
    fn highlights_document_markers_and_comments() {
        let text = "---\n%YAML 1.2\nkey: value # tail\n- item # item comment\n";
        let doc = Document::parse(text);
        assert_eq!(kind_at(text, &doc, "---"), Kind::Directive);
        assert_eq!(kind_at(text, &doc, "%YAML 1.2"), Kind::Directive);
        assert_eq!(kind_at(text, &doc, "key"), Kind::Key);
        assert_eq!(kind_at(text, &doc, "value"), Kind::String);
        assert_eq!(kind_at(text, &doc, "# tail"), Kind::Comment);
        assert_eq!(kind_at(text, &doc, "item"), Kind::String);
        assert_eq!(kind_at(text, &doc, "# item comment"), Kind::Comment);
    }

    #[test]
    fn spans_are_sorted_and_non_overlapping() {
        let text = "a: [1, {b: \"c\"}]\n# x\nd: |\n  body\n";
        let doc = Document::parse(text);
        for pair in doc.spans().windows(2) {
            assert!(
                pair[0].end <= pair[1].start,
                "overlapping spans: {:?} {:?}",
                pair[0],
                pair[1]
            );
        }
    }
}
