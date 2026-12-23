//! Presentation helpers shared by the pages: type, icons, surfaces, the page
//! frame, hero cards, tables and settings rows.
use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
};

use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::icons::{Icon, Style, Symbol};
use gpui_kit_material::prelude::*;

/// The height of the title bar the window draws itself.
pub const TITLE_BAR_HEIGHT: f32 = 40.;
/// The navigation rail's width (collapsed; the kit's `RAIL_EXPANDED_WIDTH`
/// is the other one).
pub const RAIL_WIDTH: f32 = 96.;
/// The window width from which an expanded rail sits beside the content; a
/// narrower one shows it floating over the content instead.
pub const RAIL_DOCKS_AT: f32 = 1000.;
/// The margin between the content pane and the window's edges.
pub const PANE_MARGIN: f32 = 8.;
/// A page's inset from the pane's edges.
pub const PAGE_PAD: f32 = 24.;
/// The width of the content area below which the settings page shows one pane.
pub const SETTINGS_SPLIT: f32 = 1000.;

// Type.

/// The interface's typeface: the platform's CJK UI face, whose Latin keeps
/// step with the Chinese beside it. User content is set in [`latin`] instead.
pub fn font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "PingFang SC"
    } else if cfg!(target_os = "windows") {
        "Microsoft YaHei UI"
    } else {
        "Noto Sans CJK SC"
    }
}

/// The face of user content: names, hosts and numbers.
fn latin_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Helvetica Neue"
    } else if cfg!(target_os = "windows") {
        "Segoe UI"
    } else {
        "Noto Sans"
    }
}

/// The colour emoji face, for the flags and icons subscriptions name
/// their nodes with.
fn emoji_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Apple Color Emoji"
    } else if cfg!(target_os = "windows") {
        "Segoe UI Emoji"
    } else {
        "Noto Color Emoji"
    }
}

/// The monospace face of addresses and log lines, and what it falls back to.
fn mono_family() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        ("Menlo", "Monaco")
    } else if cfg!(target_os = "windows") {
        ("Cascadia Mono", "Consolas")
    } else {
        ("DejaVu Sans Mono", "Noto Sans Mono")
    }
}

/// Applies a Material type role to text.
pub fn type_role<E: Styled>(element: E, role: TypeRole) -> E {
    let scale = role.scale();
    element
        .font_family(font_family())
        .text_size(scale.font_size)
        .line_height(scale.line_height)
        .font_weight(FontWeight(scale.font_weight as f32))
}

/// Text in a type role.
pub fn text(role: TypeRole, ink: ColorRole, content: impl Into<SharedString>) -> Div {
    type_role(div(), role)
        .text_color(color(ink))
        .child(content.into())
}

fn line_frame(role: TypeRole, ink: ColorRole) -> Div {
    type_role(div(), role)
        .text_color(color(ink))
        .min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

/// One line that ends in an ellipsis when it does not fit.
pub fn line(role: TypeRole, ink: ColorRole, content: impl Into<SharedString>) -> Div {
    line_frame(role, ink).child(content.into())
}

/// [`line`] whose matching runs carry highlight styling, as search hits do.
pub fn highlighted_line(
    role: TypeRole,
    ink: ColorRole,
    content: impl Into<SharedString>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
) -> Div {
    let content = content.into();
    if highlights.is_empty() {
        line_frame(role, ink).child(content)
    } else {
        line_frame(role, ink).child(StyledText::new(content).with_highlights(highlights))
    }
}

/// [`line`] for user content, in the [`latin`] face.
pub fn name_line(role: TypeRole, ink: ColorRole, content: impl Into<SharedString>) -> Div {
    latin(line(role, ink, content))
}

/// Sets user content in its own face, with the interface's for what it lacks.
/// Applied after a type role, which picks the interface's face.
pub fn latin<E: Styled>(mut element: E) -> E {
    let style = element.text_style();
    style.font_family = Some(latin_family().into());
    style.font_fallbacks = Some(FontFallbacks::from_fonts(vec![
        font_family().to_owned(),
        emoji_family().to_owned(),
    ]));
    element
}

/// Applies the monospace face and its fallbacks to any styled element, so
/// code editors and code text share the log and address typography.
pub fn mono_style<E: Styled>(mut element: E) -> E {
    let (family, fallback) = mono_family();
    element = element.font_family(family).text_size(rem(13.));
    let style = element.text_style();
    style.font_fallbacks = Some(FontFallbacks::from_fonts(vec![
        fallback.to_owned(),
        font_family().to_owned(),
        emoji_family().to_owned(),
    ]));
    element
}

/// An address, a port or a log line, in monospace.
pub fn mono(content: impl Into<SharedString>) -> Div {
    mono_style(div()).child(content.into())
}

// Icons.

thread_local! {
    static PATHS: RefCell<HashMap<(&'static str, bool), SharedString>> = Default::default();
}

/// A rounded Material Symbol by name; resolved paths are cached.
pub fn symbol(name: &'static str, filled: bool) -> Icon {
    let path = PATHS.with(|paths| {
        paths
            .borrow_mut()
            .entry((name, filled))
            .or_insert_with(|| {
                Symbol::named(name)
                    .unwrap_or(Symbol::HELP)
                    .icon()
                    .style(Style::Rounded)
                    .filled(filled)
                    .asset_path()
                    .into()
            })
            .clone()
    });
    Icon::new(path)
}

/// A 24dp-class symbol in an ink of the theme.
pub fn icon(name: &'static str, size: f32, ink: ColorRole) -> Icon {
    symbol(name, false).size(rem(size)).color(color(ink))
}

// Surfaces.

/// A Material Symbol by name, or the placeholder for a name that does not
/// exist.
pub fn sym(name: &'static str) -> Symbol {
    Symbol::named(name).unwrap_or(Symbol::HELP)
}

/// The container of a card that holds rows, on the surface every page has:
/// tinted in light, and in dark a step lighter than the page, never darker.
pub fn card_role() -> ColorRole {
    if gpui_kit_material::theme::is_dark() {
        ColorRole::SURFACE_CONTAINER_HIGH
    } else {
        ColorRole::SURFACE_CONTAINER_LOW
    }
}

/// An informational chip (not interactive).
pub fn pill(label: impl Into<SharedString>, bg: ColorRole, fg: ColorRole) -> Div {
    type_role(div(), TypeRole::LabelMedium)
        .flex_none()
        .px(rem(8.))
        .py(rem(2.))
        .rounded(RADIUS_SMALL)
        .bg(color(bg))
        .text_color(color(fg))
        .child(label.into())
}

/// A card holding rows, as the settings panes group them.
pub fn group(rows: Vec<AnyElement>) -> Div {
    let count = rows.len();
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .children(rows.into_iter().enumerate().map(move |(i, row)| {
            let first = i == 0;
            let last = i + 1 == count;
            let big = rem(20.);
            let small = rem(6.);
            div()
                .bg(color(card_role()))
                .rounded_tl(if first { big } else { small })
                .rounded_tr(if first { big } else { small })
                .rounded_bl(if last { big } else { small })
                .rounded_br(if last { big } else { small })
                .child(row)
        }))
}

/// Small print under a group, inset like a section label.
pub fn footnote(content: impl Into<SharedString>) -> Div {
    text(TypeRole::BodySmall, ColorRole::ON_SURFACE_VARIANT, content).px(rem(4.))
}

pub fn section_label(label: impl Into<SharedString>) -> Div {
    text(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, label).px(rem(4.))
}

/// A labelled group of settings.
pub fn section(label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(8.))
        .child(section_label(label))
}

/// The empty state of a list: an icon over a short explanation.
pub fn empty(
    icon_name: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
) -> Div {
    let detail = detail.into();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(rem(8.))
        .py(rem(56.))
        .px(rem(24.))
        .child(icon(icon_name, 48., ColorRole::OUTLINE))
        .child(text(TypeRole::TitleMedium, ColorRole::ON_SURFACE, title))
        .when(!detail.is_empty(), |d| {
            d.child(
                text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, detail)
                    .text_center()
                    .max_w(rem(420.)),
            )
        })
}

// Settings rows.

/// The indent of a settings row's text from the row's content edge: the
/// leading icon (24) and the gap after it (16).
pub const ROW_INDENT: f32 = 40.;

/// A settings row's title over its supporting element.
fn row_text(title: SharedString, supporting: Option<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .child(text(TypeRole::BodyLarge, ColorRole::ON_SURFACE, title))
        .children(supporting)
}

/// Supporting text under a settings row's title.
pub fn supporting(content: impl Into<SharedString>) -> AnyElement {
    text(
        TypeRole::BodyMedium,
        ColorRole::ON_SURFACE_VARIANT,
        content,
    )
    .into_any_element()
}

/// A settings row: an icon, a title over supporting text, and a trailing control.
pub fn setting_row(
    icon_name: &'static str,
    title: impl Into<SharedString>,
    supporting: Option<SharedString>,
    trailing: Option<AnyElement>,
) -> AnyElement {
    setting_row_with(icon_name, title, supporting.map(self::supporting), trailing)
}

/// [`setting_row`] with any element as supporting text.
pub fn setting_row_with(
    icon_name: &'static str,
    title: impl Into<SharedString>,
    supporting: Option<AnyElement>,
    trailing: Option<AnyElement>,
) -> AnyElement {
    // The icon sits on the title's first line, however many lines the text
    // takes. The text claims a real width, so a control that does not fit
    // beside it wraps onto a line of its own, under the title.
    div()
        .flex()
        .items_center()
        .min_h(rem(72.))
        .px(rem(20.))
        .py(rem(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(rem(16.))
                .gap_y(rem(8.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(rem(16.))
                        .flex_grow(1.)
                        .flex_basis(rem(240. + ROW_INDENT))
                        .min_w(rem(200. + ROW_INDENT))
                        .child(div().flex_none().flex().child(icon(
                            icon_name,
                            24.,
                            ColorRole::ON_SURFACE_VARIANT,
                        )))
                        .child(row_text(title.into(), supporting).flex_1().min_w_0()),
                )
                .when_some(trailing, |d, t| {
                    d.child(div().flex_none().ml(rem(ROW_INDENT)).child(t))
                }),
        )
        .into_any_element()
}

/// A settings row whose control sits under the text, lined up with the title:
/// for controls too wide to share a line with it.
pub fn setting_row_stacked(
    icon_name: &'static str,
    title: impl Into<SharedString>,
    supporting: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(rem(16.))
        .px(rem(20.))
        .py(rem(16.))
        .child(div().flex_none().flex().child(icon(
            icon_name,
            24.,
            ColorRole::ON_SURFACE_VARIANT,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .gap(rem(12.))
                .child(row_text(title.into(), supporting.map(self::supporting)).w_full())
                .child(control),
        )
        .into_any_element()
}

// The page frame.

/// A page's header, above what scrolls: its headline and its actions at the
/// trailing edge, with a divider once the page has scrolled beneath it.
pub fn page_header(
    title: impl Into<SharedString>,
    scrolled: bool,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rem(12.))
        .pt(rem(24.))
        .px(rem(PAGE_PAD))
        .pb(rem(16.))
        .border_b_1()
        .border_color(if scrolled {
            color(ColorRole::OUTLINE_VARIANT)
        } else {
            gpui_kit::transparent_black().into()
        })
        .child(div().flex_1().min_w(rem(96.)).child(text(
            TypeRole::HeadlineSmall,
            ColorRole::ON_SURFACE,
            title,
        )))
        // The actions wrap together, and inside themselves when the pane is
        // too narrow for one line.
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rem(8.))
                .min_w_0()
                .max_w_full()
                .children(actions),
        )
}

/// Whether a page has been scrolled under its header.
pub fn is_scrolled(handle: &ScrollHandle) -> bool {
    handle.offset().y < px(0.)
}

/// A scrollbar overlay over `handle`'s viewport. The kit's
/// `vertical_scrollbar` attaches the overlay inside the scroll container, so
/// it scrolls away with the content; placing it as a sibling of the scroll
/// area keeps it over the viewport.
pub fn scrollbar_overlay<H: ScrollbarHandle + Clone>(handle: &H) -> Div {
    div().absolute().inset_0().child(
        Scrollbar::vertical(handle)
            .mode(ScrollbarMode::Always)
            .viewport_from_layout(),
    )
}

/// A page's scrolling content, under its header.
pub fn page_body(
    handle: &ScrollHandle,
    children: impl IntoIterator<Item = AnyElement>,
) -> impl IntoElement {
    let content = div()
        .id("page-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(handle)
        .overflow_y_scroll()
        .child(
            div()
                .px(rem(PAGE_PAD))
                .py(rem(16.))
                .flex()
                .flex_col()
                .gap(rem(16.))
                .children(children),
        );
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(content)
        .child(scrollbar_overlay(handle))
}

/// [`page_body`] whose every item is a direct child of the scroll area,
/// inset horizontally the same way. Vertical spacing belongs to each item,
/// so related items (e.g. rows of one grid) can share a continuous surface.
/// The handle knows where each item lies, so `scroll_to_item` can bring one
/// into view.
pub fn page_body_items(
    handle: &ScrollHandle,
    items: impl IntoIterator<Item = AnyElement>,
) -> impl IntoElement {
    let content = div()
        .id("page-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(handle)
        .overflow_y_scroll()
        .children(items.into_iter().map(|item| {
            div().w_full().px(rem(PAGE_PAD)).child(item)
        }))
        .child(div().h(rem(16.)));
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(content)
        .child(scrollbar_overlay(handle))
}

/// A paragraph under a headline, in the page's own words.
pub fn lede(content: impl Into<SharedString>) -> Div {
    text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, content)
}

// Hero cards.

/// The tone of a [`hero`]: the primary container, or a neutral surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroTone {
    Neutral,
    Primary,
}

impl HeroTone {
    /// The container and the ink of the text on it.
    fn roles(self) -> (ColorRole, ColorRole) {
        match self {
            Self::Primary => (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER),
            Self::Neutral => (ColorRole::SURFACE_CONTAINER_LOW, ColorRole::ON_SURFACE),
        }
    }
}

/// A summary card at the top of a page: `main` (a status line, a headline, a
/// supporting line) beside `trailing` controls and metrics, which wrap under
/// the text when narrow.
pub fn hero(tone: HeroTone, main: Vec<AnyElement>, trailing: Vec<AnyElement>) -> Div {
    let (bg, ink) = tone.roles();
    div()
        .rounded(rem(24.))
        .bg(color(bg))
        .text_color(color(ink))
        .p(rem(24.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rem(24.))
        .child(
            div()
                .flex_1()
                .min_w(rem(260.))
                .flex()
                .flex_col()
                .items_start()
                .gap(rem(8.))
                .children(main),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rem(24.))
                .children(trailing),
        )
}

/// A status dot with its label.
pub fn status_line(dot: ColorRole, ink: ColorRole, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rem(8.))
        .child(div().flex_none().size(rem(8.)).rounded_full().bg(color(dot)))
        .child(text(TypeRole::LabelLarge, ink, label))
}

// Tables.

/// The width of a table column: fixed, or the rest of the row, at least a
/// minimum wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Col {
    Fixed(f32),
    Rest(f32),
}

/// A cell of a table row or header, as wide as its column.
pub fn cell(width: Col, content: impl IntoElement) -> Div {
    div()
        .map(|d| match width {
            Col::Fixed(w) => d.flex_none().w(rem(w)).min_w_0(),
            Col::Rest(min) => d.flex_1().min_w(rem(min)),
        })
        // The gutter after the column.
        .pr(rem(12.))
        .child(content)
}

/// The label of a column in a table's header row.
pub fn head(label: impl Into<SharedString>, width: Col) -> Div {
    cell(
        width,
        line(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, label),
    )
}

/// An outlined table: a header row over rows separated by hairlines.
pub fn table(header: Vec<AnyElement>, rows: Vec<AnyElement>) -> Div {
    div()
        .rounded(rem(16.))
        .border_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .h(rem(48.))
                .px(rem(16.))
                .children(header),
        )
        .children(rows.into_iter().map(|row| {
            div()
                .border_t_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .child(row)
        }))
}

/// A row of a [`table`]: `cells` between the insets, at least `height` tall,
/// tinted when it is the one in use.
pub fn table_row(cells: Vec<AnyElement>, height: f32, tint: Option<Rgba>) -> Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .min_h(rem(height))
        .px(rem(16.))
        .when_some(tint, |d, tint| d.bg(tint))
        .children(cells)
}

// Latency.

/// A latency's health: green under 300 ms, amber under a second, red beyond
/// and when it timed out; grey when unmeasured.
pub fn latency_role(delay: Option<u32>) -> ColorRole {
    match delay {
        None => ColorRole::OUTLINE,
        Some(0) => ColorRole::ERROR,
        Some(ms) if ms >= 1000 => ColorRole::ERROR,
        Some(ms) if ms >= 300 => ColorRole::WARNING,
        Some(_) => ColorRole::SUCCESS,
    }
}

/// A latency in words: unmeasured, timed out, or whole milliseconds.
pub fn delay_text(delay: Option<u32>) -> String {
    match delay {
        None => "未测速".into(),
        Some(0) => "超时".into(),
        Some(ms) => format!("{ms} ms"),
    }
}

// Ordering.

/// Names in the order people expect: case aside, and runs of digits by their
/// value, so "节点 2" comes before "节点 10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = chars.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        chars.next();
                    }
                    digits
                };
                let (x, y) = (run(&mut a), run(&mut b));
                let ord = x.parse::<u128>().unwrap_or(0).cmp(&y.parse::<u128>().unwrap_or(0));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            _ => {
                let (x, y) = (
                    a.next().unwrap().to_lowercase().next().unwrap_or_default(),
                    b.next().unwrap().to_lowercase().next().unwrap_or_default(),
                );
                if x != y {
                    return x.cmp(&y);
                }
            }
        }
    }
}

/// The part of a name that sorts: the emoji and symbols subscriptions prefix
/// their groups with are dropped, circled letters such as Ⓜ among them (they
/// count as alphabetic, though they only decorate).
pub fn sort_name(name: &str) -> &str {
    name.trim_start_matches(|c: char| {
        let circled = ('\u{2460}'..='\u{24FF}').contains(&c);
        !(c.is_ascii_alphanumeric() || (c.is_alphabetic() && !circled))
    })
}

// Actions.

pub fn click_action<T: 'static>(
    cx: &Context<T>,
    f: impl Fn(&mut T) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let view = cx.weak_entity();
    move |_, _, cx| {
        let _ = view.update(cx, |this, cx| {
            f(this);
            cx.notify();
        });
    }
}

/// A button's label, shown on it and read out by assistive technology. A
/// plain text child is only shown.
pub trait ButtonLabel: Sized {
    fn label(self, label: &'static str) -> Self;
}

impl ButtonLabel for MaterialButton {
    fn label(self, label: &'static str) -> Self {
        self.accessibility_label(label).child(label)
    }
}

/// Small Material button with a leading icon, or a round spinner while `loading`.
/// The kit's `MaterialButton::loading` sizes a Small button's icon slot 20dp
/// wide by 24dp tall on the progress indicator, painting it as an oval; passing
/// the spinner and label as children keeps the spinner square.
pub fn busy_button(
    id: impl Into<ElementId> + Clone,
    variant: ButtonVariant,
    icon: Icon,
    label: &'static str,
    loading: bool,
    cx: &App,
) -> MaterialButton {
    let spinner_key: ElementId = id.clone().into();
    let button = material_button(id, variant)
        .button_size(ButtonSize::Small)
        .accessibility_label(label);
    if loading {
        button
            .disabled(true)
            .child(icon_spinner(
                (spinner_key, "spinner"),
                format!("{label}中"),
                rem(18.),
                cx,
            ))
            .child(label)
    } else {
        button.icon(icon).child(label)
    }
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (count, ch) in text.chars().enumerate() {
        if count >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

// Segmented rows with a trailing element of the caller's.

/// A two-line row of a segmented list. The kit's list item takes only its
/// own leading and trailing kinds; this one takes any element, for a row
/// that carries figures or a button. `place` is the row's index and the
/// list's length, which pick its corners.
pub fn list_row(
    place: (usize, usize),
    leading: Option<AnyElement>,
    content: AnyElement,
    trailing: Vec<AnyElement>,
) -> Div {
    let (index, count) = place;
    // 16dp round the list's ends, 4dp where two of its rows meet.
    let top = if index == 0 {
        LIST_SEGMENT_RADIUS
    } else {
        LIST_SEGMENT_INNER_RADIUS
    };
    let bottom = if index + 1 == count {
        LIST_SEGMENT_RADIUS
    } else {
        LIST_SEGMENT_INNER_RADIUS
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(rem(16.))
        .px(rem(16.))
        .py(rem(8.))
        .min_h(rem(72.))
        .bg(color(card_role()))
        .rounded_tl(rem(f32::from(top)))
        .rounded_tr(rem(f32::from(top)))
        .rounded_bl(rem(f32::from(bottom)))
        .rounded_br(rem(f32::from(bottom)))
        .children(leading)
        .child(div().flex_1().min_w_0().child(content))
        .children(trailing)
}

/// A [`list_row`]'s text: its headline over one supporting line, each cut
/// with an ellipsis where it does not fit.
pub fn list_text(headline: impl Into<SharedString>, supporting: Option<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .child(name_line(TypeRole::BodyLarge, ColorRole::ON_SURFACE, headline))
        .when_some(supporting, |d, text| {
            d.child(line(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, text))
        })
}

/// A list row's leading figure, as the kit's `ListLeading::Monogram`: a
/// number or letter in a round primary-container circle.
pub fn monogram(figure: impl Into<SharedString>) -> Div {
    type_role(div(), TypeRole::TitleMedium)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(rem(40.))
        .rounded_full()
        .bg(color(ColorRole::PRIMARY_CONTAINER))
        .text_color(color(ColorRole::ON_PRIMARY_CONTAINER))
        .child(figure.into())
}

fn tag_frame() -> Div {
    type_role(div(), TypeRole::LabelMedium)
        .flex_none()
        .px(rem(6.))
        .py(rem(1.))
        .rounded(RADIUS_SMALL)
        .border_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
}

/// A quiet label beside a name, as what kind of thing it is: small text in
/// a hairline box, taking no colour from the theme.
pub fn tag(label: impl Into<SharedString>) -> Div {
    tag_frame().child(label.into())
}

/// [`tag`] whose matching runs carry highlight styling, as search hits do.
pub fn highlighted_tag(
    label: impl Into<SharedString>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
) -> Div {
    let label = label.into();
    if highlights.is_empty() {
        tag_frame().child(label)
    } else {
        tag_frame().child(StyledText::new(label).with_highlights(highlights))
    }
}

/// A count with its thousands set off: `68,312`.
pub fn thousands(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}


/// The rows of one segmented list, 2dp apart.
pub fn segment_rows(rows: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(LIST_SEGMENT_GAP)
        .children(rows)
}

// Themes.

/// One colour family of themes.
pub struct ThemeFamily {
    pub label: &'static str,
    /// Places in `THEMES`.
    pub themes: Vec<usize>,
}

const THEME_FAMILIES: [&str; 8] = ["中性", "棕色", "红色", "暖色", "绿色", "青色", "蓝色", "紫色"];

/// A theme's primary in the light scheme, as hue in degrees and saturation
/// and lightness from 0 to 1.
fn theme_hsl(theme: ThemeId) -> (f32, f32, f32) {
    let primary = gpui_kit_material::theme::rgba(
        theme
            .scheme(ThemeMode::Light, Contrast::Standard)
            .get(ColorRole::PRIMARY),
    );
    let (r, g, b) = (primary.r, primary.g, primary.b);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let lightness = (high + low) / 2.;
    let span = high - low;
    if span < f32::EPSILON {
        return (0., 0., lightness);
    }
    let saturation = if lightness > 0.5 {
        span / (2. - high - low)
    } else {
        span / (high + low)
    };
    let hue = if high == r {
        (g - b) / span + if g < b { 6. } else { 0. }
    } else if high == g {
        (b - r) / span + 2.
    } else {
        (r - g) / span + 4.
    };
    (hue * 60., saturation, lightness)
}

/// The themes by the colour of their primary: greys first, then round the
/// colour wheel from red to violet, with muted warm colours as browns. Read
/// off the schemes, so a theme the library adds falls into place by itself.
/// Families without a theme are left out.
pub fn theme_families() -> &'static [ThemeFamily] {
    static FAMILIES: std::sync::OnceLock<Vec<ThemeFamily>> = std::sync::OnceLock::new();
    FAMILIES.get_or_init(|| {
        let count = crate::app::THEMES.len();
        let mut places: Vec<Vec<usize>> = vec![Vec::new(); THEME_FAMILIES.len()];
        for place in 0..count {
            let (hue, saturation, _) = theme_hsl(crate::app::THEMES[place].0);
            let family = if saturation < 0.12 {
                0
            } else if hue < 60. && saturation < 0.5 {
                1
            } else if hue < 15. {
                2
            } else if hue < 60. {
                3
            } else if hue < 165. {
                4
            } else if hue < 195. {
                5
            } else if hue < 245. {
                6
            } else {
                7
            };
            places[family].push(place);
        }
        places
            .into_iter()
            .zip(THEME_FAMILIES)
            .filter(|(themes, _)| !themes.is_empty())
            .map(|(themes, label)| ThemeFamily {
                label,
                themes,
            })
            .collect()
    })
}

/// A theme's primary in the given scheme.
fn theme_primary(place: usize, mode: ThemeMode) -> Rgba {
    let themes = &crate::app::THEMES;
    gpui_kit_material::theme::rgba(
        themes[place.min(themes.len() - 1)]
            .0
            .scheme(mode, Contrast::Standard)
            .get(ColorRole::PRIMARY),
    )
}

/// A theme's primary as a round swatch.
pub fn theme_dot(place: usize, mode: ThemeMode, size: f32) -> Div {
    div()
        .flex_none()
        .size(rem(size))
        .rounded_full()
        .bg(theme_primary(place, mode))
}

/// [`theme_dot`] for a slot that takes an icon, as a button's.
pub fn theme_dot_icon(place: usize, mode: ThemeMode, size: f32) -> Icon {
    symbol("circle", true)
        .size(rem(size))
        .color(theme_primary(place, mode))
}

/// Wraps a text field with the app's Material context menu instead of the
/// native OS menu, offering cut, copy, paste and select all.
pub fn input_context_menu<M: gpui_kit::base::input::InputModeKind + 'static>(
    id: &'static str,
    state: Entity<gpui_kit::base::input::InputBaseState<M>>,
    field: impl IntoElement + 'static,
) -> Div {
    let menu_state = state.clone();
    let menu_id = format!("{id}-items");
    let handle = ContextMenuHandle::default();
    let follow_handle = handle.clone();
    let follow_input = state.clone();
    let menu = MaterialContextMenu::new(id, move |window, cx| {
        if follow_handle.is_open(cx) {
            let input = follow_input.read(cx);
            let input_focus = input.presentation().focus_handle().clone();
            if window.focused(cx).as_ref() == Some(&input_focus) {
                follow_menu_focus(window, follow_input.clone(), follow_handle.clone(), 0);
            }
        }
        let input = menu_state.read(cx);
        let capabilities = input.context_menu_capabilities();
        let editable = capabilities.is_editable();
        let copyable = capabilities.is_copyable();
        let selectable = !input.value().is_empty() && input.selected_value() != input.value();
        let focus = input.presentation().focus_handle().clone();

        let cut_state = menu_state.clone();
        let cut_focus = focus.clone();
        let copy_state = menu_state.clone();
        let copy_focus = focus.clone();
        let paste_state = menu_state.clone();
        let paste_focus = focus.clone();
        let all_state = menu_state.clone();
        let all_focus = focus.clone();

        MaterialMenu::new(menu_id.clone())
            .item(
                MaterialMenuItem::new("剪切")
                    .leading(symbol("content_cut", false))
                    .trailing_text("Ctrl+X")
                    .disabled(!(editable && copyable))
                    .on_click(move |_, window, cx| {
                        cut_state.update(cx, |input, cx| input.focus(window, cx));
                        cut_focus.dispatch_action(&gpui_kit::base::input::Cut, window, cx);
                    }),
            )
            .item(
                MaterialMenuItem::new("复制")
                    .leading(symbol("content_copy", false))
                    .trailing_text("Ctrl+C")
                    .disabled(!copyable)
                    .on_click(move |_, window, cx| {
                        copy_state.update(cx, |input, cx| input.focus(window, cx));
                        copy_focus.dispatch_action(&gpui_kit::base::input::Copy, window, cx);
                    }),
            )
            .item(
                MaterialMenuItem::new("粘贴")
                    .leading(symbol("content_paste", false))
                    .trailing_text("Ctrl+V")
                    .disabled(!editable)
                    .on_click(move |_, window, cx| {
                        paste_state.update(cx, |input, cx| input.focus(window, cx));
                        paste_focus.dispatch_action(&gpui_kit::base::input::Paste, window, cx);
                    }),
            )
            .item(
                MaterialMenuItem::new("全选")
                    .leading(symbol("select_all", false))
                    .trailing_text("Ctrl+A")
                    .disabled(!selectable)
                    .on_click(move |_, window, cx| {
                        all_state.update(cx, |input, cx| input.focus(window, cx));
                        all_focus.dispatch_action(&gpui_kit::base::input::SelectAll, window, cx);
                    }),
            )
    })
    .handle(&handle);
    div().relative().child(field).child(menu)
}

/// Keeps the input's selected text highlighted while the context menu owns
/// focus: wait for the popup to take focus over the next frames, then make it
/// the input's selection focus.
fn follow_menu_focus<M: gpui_kit::base::input::InputModeKind + 'static>(
    window: &mut Window,
    input: Entity<gpui_kit::base::input::InputBaseState<M>>,
    handle: ContextMenuHandle,
    attempts: usize,
) {
    window.on_next_frame(move |window, cx| {
        if !handle.is_open(cx) {
            return;
        }
        let input_focus = input.read(cx).presentation().focus_handle().clone();
        let menu_focus = window
            .focused(cx)
            .filter(|focus| *focus != input_focus && attempts > 0);
        if let Some(focus) = menu_focus {
            if !input.read(cx).has_selection_focus(window, cx) {
                input.update(cx, |input, cx| input.set_selection_focus(Some(focus), cx));
            }
        } else if attempts < 60 {
            follow_menu_focus(window, input, handle, attempts + 1);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    /// The symbols the pages name exist (an unknown name falls back to a
    /// placeholder at runtime).
    #[test]
    fn symbols_resolve() {
        for name in [
            "swap_horiz",
            "cloud_download",
            "rule",
            "swap_vert",
            "receipt_long",
            "settings",
            "settings_ethernet",
            "power_settings_new",
            "play_arrow",
            "stop",
            "restart_alt",
            "refresh",
            "speed",
            "search",
            "close",
            "delete",
            "link",
            "check",
            "check_circle",
            "cancel",
            "warning",
            "error",
            "info",
            "expand_more",
            "expand_less",
            "chevron_right",
            "highlight_off",
            "arrow_upward",
            "arrow_downward",
            "public",
            "shield",
            "admin_panel_settings",
            "lan",
            "power",
            "palette",
            "light_mode",
            "dark_mode",
            "folder_open",
            "memory",
            "input",
            "hub",
            "article",
            "search_off",
            "rocket_launch",
            "flight_takeoff",
            "done_all",
            "history",
            "bolt",
            "tune",
            "stop_circle",
            "brightness_auto",
            "menu",
            "menu_open",
            "circle",
            "arrow_drop_down",
            "cloud",
            "sync",
            "apps",
            "dns",
            "web",
            "download",
            "upload",
            "arrow_right",
            "terminal",
            "domain",
            "package",
            "home",
            "hub",
            "ads_click",
            "speed",
            "auto_awesome",
            "alt_route",
            "balance",
            "route",
            "push_pin",
            "my_location",
            "visibility_off",
            "tune",
            "bolt",
            "network_ping",
            "cloud_sync",
            "progress_activity",
            "brightness_auto",
            "edit",
            "save",
            "arrow_back",
            "filter_alt",
            "regular_expression",
            "block",
            "pause",
            "pause_circle",
            "content_cut",
            "content_copy",
            "content_paste",
            "select_all",
            "copy_all",
        ] {
            assert!(Symbol::named(name).is_some(), "{name}");
        }
    }

    /// Every theme is in one family, and the order of the menu is the
    /// order of the wheel.
    #[test]
    fn theme_families_hold_every_theme_once() {
        let families = theme_families();
        let listed: Vec<usize> = families.iter().flat_map(|family| family.themes.clone()).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..crate::app::THEMES.len()).collect::<Vec<_>>());
        assert!(families.iter().any(|family| family.label == "中性"));
    }

    #[test]
    fn natural_order_counts_digits_by_value() {
        assert_eq!(natural_cmp("节点 2", "节点 10"), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp("HK-9", "hk-10"), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp("b", "a"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn sort_name_drops_leading_symbols() {
        assert_eq!(sort_name("🚀 节点选择"), "节点选择");
        assert_eq!(sort_name("Ⓜ️ 微软服务"), "微软服务");
        assert_eq!(sort_name("DIRECT"), "DIRECT");
    }
}
