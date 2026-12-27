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

/// The highlighted spans and fold ranges of a whole document.
#[derive(Clone, Debug, Default)]
pub struct Document {
    spans: Vec<Span>,
    folds: Vec<FoldRange>,
}

impl Document {
    /// Scan `text` into highlighted spans and fold candidates.
    pub fn parse(text: &str) -> Self {
        let mut spans = Vec::new();
        let mut folds = FoldScanner::default();
        let mut block: Option<usize> = None;
        let mut quote: Option<u8> = None;
        let bytes = text.as_bytes();
        let mut pos = 0usize;
        let mut line_index = 0usize;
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
            let line = &text[pos..line_end];
            scan_line(line, pos, &mut spans, &mut block, &mut quote);
            folds.push_line(line_index, line);
            pos = if line_end_nl < bytes.len() {
                line_end_nl + 1
            } else {
                bytes.len()
            };
            line_index += 1;
        }
        Self {
            spans,
            folds: folds.finish(),
        }
    }

    /// The foldable line ranges of the document, sorted by start line with
    /// unique starts, and all hiding at least one line.
    pub fn fold_ranges(&self) -> &[FoldRange] {
        &self.folds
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
        self.document.fold_ranges().to_vec()
    }

    fn fold_ranges_for_edit(&self, _range: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        Document::parse(&text.to_string()).fold_ranges().to_vec()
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

/// A block-level fold node still being collected.
struct OpenFold {
    start_line: usize,
    indent: usize,
    kind: FoldKind,
    last_content: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoldKind {
    /// A sequence entry (`- ...`) at `indent`.
    Sequence,
    /// A mapping key (`key:`) at `indent` that expects a nested block value.
    Key,
}

struct BlockScalarFold {
    start_line: usize,
    context_indent: usize,
    /// `None` while auto-detecting the content indent from its first line.
    min_indent: Option<usize>,
    last_content: Option<usize>,
}

struct FlowFold {
    start_line: usize,
    depth: usize,
    quote: Option<u8>,
    last_content: usize,
}

enum ValueShape {
    Empty,
    Scalar,
    BlockScalar(usize),
    MultilineQuote(u8),
    Flow { depth: usize, quote: Option<u8> },
}

/// Collects fold candidates in one pass over the buffer's lines.
#[derive(Default)]
struct FoldScanner {
    raw: Vec<FoldRange>,
    stack: Vec<OpenFold>,
    block: Option<BlockScalarFold>,
    flow: Option<FlowFold>,
    quote: Option<u8>,
}

impl FoldScanner {
    fn push_line(&mut self, line_idx: usize, line: &str) {
        let bytes = line.as_bytes();
        let blank = line.trim().is_empty();

        if let Some(mut block) = self.block.take() {
            if blank {
                self.block = Some(block);
                return;
            }
            let indent = leading_indent(bytes);
            let content = match block.min_indent {
                Some(min) => indent >= min,
                None => {
                    if indent > block.context_indent {
                        block.min_indent = Some(indent);
                        true
                    } else {
                        false
                    }
                }
            };
            if content {
                block.last_content = Some(line_idx);
                self.touch_all(line_idx);
                self.block = Some(block);
                return;
            }
            self.finish_block_scalar(block);
        }

        if let Some(mut flow) = self.flow.take() {
            if blank {
                self.flow = Some(flow);
                return;
            }
            scan_flow(bytes, 0, &mut flow.depth, &mut flow.quote);
            flow.last_content = line_idx;
            self.touch_all(line_idx);
            if flow.depth == 0 {
                self.finish_flow(flow, line_idx, bytes);
            } else {
                self.flow = Some(flow);
            }
            return;
        }

        if let Some(quote) = self.quote {
            if blank {
                return;
            }
            if scan_quote_continuation(bytes, quote) {
                self.quote = None;
            }
            self.touch_all(line_idx);
            return;
        }

        if blank {
            return;
        }
        let indent = leading_indent(bytes);
        let Some(&first) = bytes.get(indent) else {
            return;
        };
        if first == b'#' {
            for node in &mut self.stack {
                if indent > node.indent {
                    node.last_content = line_idx;
                }
            }
            return;
        }
        if is_directive(bytes, indent) {
            self.close_all();
            return;
        }

        let has_dash = is_sequence_dash(bytes, indent);
        while let Some(top) = self.stack.last() {
            let belongs = match top.kind {
                FoldKind::Sequence => indent > top.indent,
                FoldKind::Key => indent > top.indent || (indent == top.indent && has_dash),
            };
            if belongs {
                break;
            }
            let node = self.stack.pop().expect("stack entry checked above");
            self.finish_node(node);
        }
        self.touch_all(line_idx);

        let mut p = indent;
        let mut dash_cols: Vec<usize> = Vec::new();
        while is_sequence_dash(bytes, p) {
            dash_cols.push(p);
            p = skip_horizontal_ws(bytes, p + 1);
            if p >= bytes.len() {
                break;
            }
            if bytes[p] == b'#'
                && (p == 0 || bytes[p - 1].is_ascii_whitespace())
            {
                p = bytes.len();
                break;
            }
        }
        for &col in &dash_cols {
            self.stack.push(OpenFold {
                start_line: line_idx,
                indent: col,
                kind: FoldKind::Sequence,
                last_content: line_idx,
            });
        }
        if p >= bytes.len() {
            return;
        }

        let last_dash = dash_cols.last().copied();
        if let Some(relative) = find_mapping_colon(&line[p..]) {
            let colon = p + relative;
            let key_col = p;
            let value_start = skip_horizontal_ws(bytes, colon + 1);
            let shape = classify_value(line, value_start);
            match shape {
                ValueShape::Empty => self.stack.push(OpenFold {
                    start_line: line_idx,
                    indent: key_col,
                    kind: FoldKind::Key,
                    last_content: line_idx,
                }),
                ValueShape::BlockScalar(explicit) => {
                    self.start_block_scalar(line_idx, key_col, explicit);
                }
                ValueShape::MultilineQuote(quote) => self.quote = Some(quote),
                ValueShape::Flow { depth, quote } => {
                    self.flow = Some(FlowFold {
                        start_line: line_idx,
                        depth,
                        quote,
                        last_content: line_idx,
                    });
                }
                ValueShape::Scalar => {}
            }
        } else {
            let shape = classify_value(line, p);
            match shape {
                ValueShape::BlockScalar(explicit) => {
                    let context = last_dash.unwrap_or(indent);
                    self.start_block_scalar(line_idx, context, explicit);
                }
                ValueShape::MultilineQuote(quote) => self.quote = Some(quote),
                ValueShape::Flow { depth, quote } => {
                    self.flow = Some(FlowFold {
                        start_line: line_idx,
                        depth,
                        quote,
                        last_content: line_idx,
                    });
                }
                _ => {}
            }
        }
    }

    fn start_block_scalar(&mut self, line_idx: usize, context_indent: usize, explicit: usize) {
        self.block = Some(BlockScalarFold {
            start_line: line_idx,
            context_indent,
            min_indent: (explicit > 0).then_some(context_indent + explicit),
            last_content: None,
        });
    }

    fn touch_all(&mut self, line_idx: usize) {
        for node in &mut self.stack {
            node.last_content = line_idx;
        }
    }

    fn close_all(&mut self) {
        while let Some(node) = self.stack.pop() {
            self.finish_node(node);
        }
    }

    fn finish_node(&mut self, node: OpenFold) {
        let end_line = node.last_content + 1;
        if end_line >= node.start_line + 2 {
            self.raw.push(FoldRange {
                start_line: node.start_line,
                end_line,
            });
        }
    }

    fn finish_block_scalar(&mut self, block: BlockScalarFold) {
        let Some(last) = block.last_content else {
            return;
        };
        let end_line = last + 1;
        if end_line >= block.start_line + 2 {
            self.raw.push(FoldRange {
                start_line: block.start_line,
                end_line,
            });
        }
    }

    fn finish_flow(&mut self, flow: FlowFold, close_line: usize, bytes: &[u8]) {
        let first = skip_horizontal_ws(bytes, 0);
        let closing_leads = matches!(bytes.get(first), Some(b']' | b'}'));
        let end_line = if closing_leads {
            close_line
        } else {
            close_line + 1
        };
        if end_line >= flow.start_line + 2 {
            self.raw.push(FoldRange {
                start_line: flow.start_line,
                end_line,
            });
        }
    }

    fn finish(mut self) -> Vec<FoldRange> {
        if let Some(block) = self.block.take() {
            self.finish_block_scalar(block);
        }
        if let Some(flow) = self.flow.take() {
            let end_line = flow.last_content + 1;
            if end_line >= flow.start_line + 2 {
                self.raw.push(FoldRange {
                    start_line: flow.start_line,
                    end_line,
                });
            }
        }
        while let Some(node) = self.stack.pop() {
            self.finish_node(node);
        }
        self.raw.sort_by(|a, b| {
            a.start_line
                .cmp(&b.start_line)
                .then_with(|| b.end_line.cmp(&a.end_line))
        });
        self.raw.dedup_by_key(|range| range.start_line);
        self.raw.retain(|range| range.end_line >= range.start_line + 2);
        self.raw
    }
}

fn is_sequence_dash(bytes: &[u8], i: usize) -> bool {
    bytes.get(i) == Some(&b'-')
        && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace())
}

fn is_directive(bytes: &[u8], i: usize) -> bool {
    if bytes.get(i) == Some(&b'%') {
        return true;
    }
    matches!(bytes.get(i..i + 3), Some(b"---" | b"..."))
        && matches!(
            bytes.get(i + 3),
            None | Some(b' ' | b'\t' | b'#' | b'\r')
        )
}

fn classify_value(line: &str, start: usize) -> ValueShape {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = skip_horizontal_ws(bytes, start);
    while i < len && matches!(bytes[i], b'&' | b'!') {
        let marker = bytes[i];
        i += 1;
        if marker == b'!' && bytes.get(i) == Some(&b'<') {
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
        } else {
            while i < len && !bytes[i].is_ascii_whitespace() && !is_flow_punct(bytes[i]) {
                i += 1;
            }
        }
        i = skip_horizontal_ws(bytes, i);
    }
    if i >= len || (bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace())) {
        return ValueShape::Empty;
    }
    if matches!(bytes[i], b'|' | b'>') {
        if let Some(explicit) = parse_block_scalar_header(bytes, i) {
            return ValueShape::BlockScalar(explicit);
        }
    }
    match bytes[i] {
        q @ (b'\'' | b'"') => {
            let (_, closed) = scan_quoted(line, i, q);
            if closed {
                ValueShape::Scalar
            } else {
                ValueShape::MultilineQuote(q)
            }
        }
        b'[' | b'{' => {
            let mut depth = 0usize;
            let mut quote = None;
            scan_flow(bytes, i, &mut depth, &mut quote);
            if depth > 0 {
                ValueShape::Flow { depth, quote }
            } else {
                ValueShape::Scalar
            }
        }
        _ => ValueShape::Scalar,
    }
}

fn parse_block_scalar_header(bytes: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    let mut chomp = false;
    let mut explicit: Option<usize> = None;
    while j < bytes.len() {
        match bytes[j] {
            b'+' | b'-' if !chomp => {
                chomp = true;
                j += 1;
            }
            b'1'..=b'9' if explicit.is_none() => {
                explicit = Some(usize::from(bytes[j] - b'0'));
                j += 1;
            }
            _ => break,
        }
    }
    let after_ok = j == bytes.len()
        || bytes[j].is_ascii_whitespace()
        || (bytes[j] == b'#' && (j == 0 || bytes[j - 1].is_ascii_whitespace()));
    after_ok.then(|| explicit.unwrap_or(0))
}

/// Advance flow nesting over `bytes[start..]`, skipping comments and quoted
/// strings. Leaves `depth` and `quote` carrying into the next line.
fn scan_flow(bytes: &[u8], start: usize, depth: &mut usize, quote: &mut Option<u8>) {
    let len = bytes.len();
    let mut i = start;
    while i < len {
        if let Some(q) = *quote {
            if q == b'"' {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    *quote = None;
                }
            } else if bytes[i] == b'\'' {
                if bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                *quote = None;
            }
            i += 1;
            continue;
        }
        match bytes[i] {
            b'\'' | b'"' => {
                *quote = Some(bytes[i]);
                i += 1;
            }
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => break,
            b'[' | b'{' => {
                *depth += 1;
                i += 1;
            }
            b']' | b'}' => {
                *depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
}

/// Scan one continuation line of a multi-line quoted scalar; returns whether
/// the quote closed on this line.
fn scan_quote_continuation(bytes: &[u8], q: u8) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        if q == b'"' {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                return true;
            }
        } else if bytes[i] == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            return true;
        }
        i += 1;
    }
    false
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

    fn folds(text: &str) -> Vec<(usize, usize)> {
        let doc = Document::parse(text);
        let ranges = doc.fold_ranges();
        for pair in ranges.windows(2) {
            assert!(
                pair[0].start_line < pair[1].start_line,
                "unsorted or duplicate starts: {:?} {:?}",
                pair[0],
                pair[1]
            );
        }
        for range in ranges {
            assert!(
                range.end_line >= range.start_line + 2,
                "fold hides nothing: {range:?}"
            );
        }
        ranges
            .iter()
            .map(|range| (range.start_line, range.end_line))
            .collect()
    }

    #[test]
    fn folds_sample_local_config() {
        let text = "\
name: \"sample-local\"
proxies:
  - name: \"verify-node\"
    type: ss
    server: 127.0.0.1
    port: 443
    cipher: aes-128-gcm
    password: verify
proxy-groups:
  - name: \"VERIFY\"
    type: select
    proxies: [\"verify-node\"]
rules:
  - \"MATCH,VERIFY\"
";
        assert_eq!(
            folds(text),
            vec![
                (1, 8),
                (2, 8),
                (8, 12),
                (9, 12),
                (12, 14),
            ]
        );
    }

    #[test]
    fn folds_deeply_nested_mappings() {
        let text = "\
a:
  b:
    c:
      d: 1
    e: 2
  f: 3
g: 4
";
        assert_eq!(folds(text), vec![(0, 6), (1, 5), (2, 4)]);
    }

    #[test]
    fn folds_sequence_children_and_same_indent_sequences() {
        let text = "\
key:
- a
- b
next: 1
";
        assert_eq!(folds(text), vec![(0, 3)]);

        let nested = "\
items:
  - name: one
    nested:
      k: v
    end: 1
  - name: two
next: 1
";
        assert_eq!(folds(nested), vec![(0, 6), (1, 5), (2, 4)]);
    }

    #[test]
    fn folds_block_scalars_without_inner_candidates() {
        let text = "\
script: |
  def main():
    key: value
  # not a comment

next: 1
";
        assert_eq!(folds(text), vec![(0, 4)]);

        let chomped = "\
a: |-
  text
b: >+
  folded
c: |2
  indented
d: 1
";
        assert_eq!(folds(chomped), vec![(0, 2), (2, 4), (4, 6)]);

        let seq = "\
- script: |
    body
  type: x
- next
";
        assert_eq!(folds(seq), vec![(0, 3)]);
    }

    #[test]
    fn folds_multiline_flow_collections() {
        let leading_close = "\
list: [
  one,
  two
]
next: 1
";
        assert_eq!(folds(leading_close), vec![(0, 3)]);

        let trailing_content = "\
list: [one,
  two, three]
next: 1
";
        assert_eq!(folds(trailing_content), vec![(0, 2)]);

        let nested = "\
outer: [
  [1, 2],
  {a: 1,
   b: 2}
]
next: 1
";
        assert_eq!(folds(nested), vec![(0, 4)]);

        let under_key = "\
flow:
  [
    a,
    b
  ]
next: 1
";
        assert_eq!(folds(under_key), vec![(0, 5), (1, 4)]);
    }

    #[test]
    fn folds_comments_blank_lines_and_multibyte_keys() {
        let text = "\
# 顶部注释
节点:
  # 内部注释
  子节点:
    值: 1

  同级: 2
  # 内部尾注释
下一个: 3
";
        assert_eq!(folds(text), vec![(1, 8), (3, 5)]);

        let trailing_blank = "\
key:
  child: 1

next: 1
";
        assert_eq!(folds(trailing_blank), vec![(0, 2)]);

        let crlf = "a:\r\n  b: 1\r\nnext: 1\r\n";
        assert_eq!(folds(crlf), vec![(0, 2)]);
    }

    #[test]
    fn folds_single_line_nodes_produce_nothing() {
        let text = "\
a: 1
b: \"x\"
c: [1, 2]
d: {x: 1}
- item
";
        assert!(folds(text).is_empty());
    }

    #[test]
    fn skips_inner_lines_of_multiline_quotes() {
        let text = "\
note: \"first line
  second: not a key
  - not a sequence\"
next: 1
";
        assert!(folds(text).is_empty());
    }

    #[test]
    fn handles_incomplete_input_without_panicking() {
        for text in [
            "a:\n  b:",
            "a: [1,\n  2",
            "a: |\n  text",
            "key: \"open\n  inner",
            "key: {\n",
            "a:\n- - b\n  - c",
            "- a:\n    b:\n      c: 1\n  d:",
            "a: [\n  {b: [\n",
        ] {
            let _ = folds(text);
        }
        assert_eq!(folds("a:\n  b:"), vec![(0, 2)]);
        assert_eq!(folds("a: [1,\n  2"), vec![(0, 2)]);
        assert_eq!(folds("a: |\n  text"), vec![(0, 2)]);
    }
}
