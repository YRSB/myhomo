use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
    rc::Rc,
};

use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::icons::{Icon, Style, Symbol};
use gpui_kit_material::prelude::*;

pub const TITLE_BAR_HEIGHT: f32 = 40.;

/// The preset themes the appearance settings offer, with their places in
/// the settings file. The first six are the ones the first release had, in
/// its order, so a saved place still names the same theme; the rest follow
/// the library's order.
pub const THEMES: [(ThemeId, &str); 20] = [
    (ThemeId::Baseline, "Baseline"),
    (ThemeId::Ocean, "Ocean"),
    (ThemeId::Forest, "Forest"),
    (ThemeId::Sunset, "Sunset"),
    (ThemeId::Vibrant, "Vibrant"),
    (ThemeId::Monochrome, "Monochrome"),
    (ThemeId::Autumn, "Autumn"),
    (ThemeId::Brownbeige, "Brownbeige"),
    (ThemeId::Content, "Content"),
    (ThemeId::Desert, "Desert"),
    (ThemeId::Expressive, "Expressive"),
    (ThemeId::Fidelity, "Fidelity"),
    (ThemeId::FruitSalad, "FruitSalad"),
    (ThemeId::Highcontrast, "Highcontrast"),
    (ThemeId::Neutral, "Neutral"),
    (ThemeId::Rainbow, "Rainbow"),
    (ThemeId::Sageivory, "Sageivory"),
    (ThemeId::Spring, "Spring"),
    (ThemeId::Summer, "Summer"),
    (ThemeId::Tealcaramel, "Tealcaramel"),
];
pub use gpui_kit_material::components::RAIL_COLLAPSED_WIDTH as RAIL_WIDTH;
/// The window width from which an expanded rail sits beside the content; a
/// narrower one shows it floating over the content instead.
pub const RAIL_DOCKS_AT: f32 = 1000.;
pub const PANE_MARGIN: f32 = 8.;
pub const PAGE_PAD: f32 = 24.;
/// The width of the content area below which the settings page shows one pane.
pub const SETTINGS_SPLIT: f32 = 1000.;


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

fn latin_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Helvetica Neue"
    } else if cfg!(target_os = "windows") {
        "Segoe UI"
    } else {
        "Noto Sans"
    }
}

fn emoji_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Apple Color Emoji"
    } else if cfg!(target_os = "windows") {
        "Segoe UI Emoji"
    } else {
        "Noto Color Emoji"
    }
}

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

/// Combines fixed row styling (muted timestamp, colored level) with search
/// matches, splitting at every boundary so the ranges stay sorted and
/// non-overlapping as `SelectableText` requires.
pub fn combined_highlights(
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

pub fn mono(content: impl Into<SharedString>) -> Div {
    mono_style(div()).child(content.into())
}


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

pub fn icon(name: &'static str, size: f32, ink: ColorRole) -> Icon {
    symbol(name, false).size(rem(size)).color(color(ink))
}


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

/// The container of a card on a modal sheet's `SURFACE_CONTAINER_LOW`
/// surface. In light mode the page card role matches that surface, so sheet
/// cards take the high container to stay visible.
pub fn sheet_card_role() -> ColorRole {
    ColorRole::SURFACE_CONTAINER_HIGH
}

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

const GROUP_EDGE_RADIUS: f32 = 20.;
const GROUP_INNER_RADIUS: f32 = 6.;

/// The corner radii `(top, bottom)` of row `place` in a [`group`], so a
/// clickable row's state layer follows its container.
pub fn group_row_radii(place: (usize, usize)) -> (f32, f32) {
    let (index, count) = place;
    (
        if index == 0 {
            GROUP_EDGE_RADIUS
        } else {
            GROUP_INNER_RADIUS
        },
        if index + 1 == count {
            GROUP_EDGE_RADIUS
        } else {
            GROUP_INNER_RADIUS
        },
    )
}

pub fn group(rows: Vec<AnyElement>) -> Div {
    group_on(card_role(), rows)
}

/// Rows grouped into cards painted in `role`.
pub fn group_on(role: ColorRole, rows: Vec<AnyElement>) -> Div {
    let count = rows.len();
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .children(rows.into_iter().enumerate().map(move |(i, row)| {
            let (top, bottom) = group_row_radii((i, count));
            div()
                .bg(color(role))
                .rounded_tl(rem(top))
                .rounded_tr(rem(top))
                .rounded_bl(rem(bottom))
                .rounded_br(rem(bottom))
                .child(row)
        }))
}

pub fn footnote(content: impl Into<SharedString>) -> Div {
    text(TypeRole::BodySmall, ColorRole::ON_SURFACE_VARIANT, content).px(rem(4.))
}

pub fn section_label(label: impl Into<SharedString>) -> Div {
    text(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, label).px(rem(4.))
}

pub fn section(label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(8.))
        .child(section_label(label))
}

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
        .child(
            text(TypeRole::TitleMedium, ColorRole::ON_SURFACE, title).text_center(),
        )
        .when(!detail.is_empty(), |d| {
            d.child(
                text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, detail)
                    .text_center()
                    .max_w(rem(420.)),
            )
        })
}


/// The indent of a settings row's text from the row's content edge: the
/// leading icon (24) and the gap after it (16).
pub const ROW_INDENT: f32 = 40.;

fn row_text(title: SharedString, supporting: Option<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .child(text(TypeRole::BodyLarge, ColorRole::ON_SURFACE, title))
        .children(supporting)
}

pub fn supporting(content: impl Into<SharedString>) -> AnyElement {
    text(
        TypeRole::BodyMedium,
        ColorRole::ON_SURFACE_VARIANT,
        content,
    )
    .into_any_element()
}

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

pub fn lede(content: impl Into<SharedString>) -> Div {
    text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, content)
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroTone {
    Neutral,
    Primary,
}

impl HeroTone {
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

pub fn status_line(dot: ColorRole, ink: ColorRole, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rem(8.))
        .child(div().flex_none().size(rem(8.)).rounded_full().bg(color(dot)))
        .child(text(TypeRole::LabelLarge, ink, label))
}


/// The width of a table column: fixed, or the rest of the row, at least a
/// minimum wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Col {
    Fixed(f32),
    Rest(f32),
}

pub fn cell(width: Col, content: impl IntoElement) -> Div {
    div()
        .map(|d| match width {
            Col::Fixed(w) => d.flex_none().w(rem(w)).min_w_0(),
            Col::Rest(min) => d.flex_1().min_w(rem(min)),
        })
        .pr(rem(12.))
        .child(content)
}

pub fn head(label: impl Into<SharedString>, width: Col) -> Div {
    cell(
        width,
        line(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, label),
    )
}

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
/// tinted when it is the one in use. The last row's bottom corners follow
/// the table container's radius so its tint does not square off the curve.
pub fn table_row(
    cells: Vec<AnyElement>,
    height: f32,
    tint: Option<Rgba>,
    place: (usize, usize),
) -> Div {
    let (index, count) = place;
    div()
        .flex()
        .items_center()
        .w_full()
        .min_h(rem(height))
        .px(rem(16.))
        .when(index + 1 == count, |d| d.rounded_bl(rem(16.)).rounded_br(rem(16.)))
        .when_some(tint, |d, tint| d.bg(tint))
        .children(cells)
}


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

pub fn delay_text(delay: Option<u32>) -> String {
    match delay {
        None => "未测速".into(),
        Some(0) => "超时".into(),
        Some(ms) => format!("{ms} ms"),
    }
}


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

pub fn tag(label: impl Into<SharedString>) -> Div {
    tag_frame().child(label.into())
}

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


pub fn segment_rows(rows: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(LIST_SEGMENT_GAP)
        .children(rows)
}


pub struct ThemeFamily {
    pub label: &'static str,
    pub themes: Vec<usize>,
}

const THEME_FAMILIES: [&str; 8] = ["中性", "棕色", "红色", "暖色", "绿色", "青色", "蓝色", "紫色"];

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
        let count = THEMES.len();
        let mut places: Vec<Vec<usize>> = vec![Vec::new(); THEME_FAMILIES.len()];
        for place in 0..count {
            let (hue, saturation, _) = theme_hsl(THEMES[place].0);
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

fn theme_primary(place: usize, mode: ThemeMode) -> Rgba {
    let themes = &THEMES;
    gpui_kit_material::theme::rgba(
        themes[place.min(themes.len() - 1)]
            .0
            .scheme(mode, Contrast::Standard)
            .get(ColorRole::PRIMARY),
    )
}

pub fn theme_dot(place: usize, mode: ThemeMode, size: f32) -> Div {
    div()
        .flex_none()
        .size(rem(size))
        .rounded_full()
        .bg(theme_primary(place, mode))
}

pub fn theme_dot_icon(place: usize, mode: ThemeMode, size: f32) -> Icon {
    symbol("circle", true)
        .size(rem(size))
        .color(theme_primary(place, mode))
}

/// The cut, copy, paste and select-all items shared by the text-field and
/// editor context menus.
fn text_edit_menu_items<M: gpui_kit::base::input::InputModeKind + 'static>(
    state: Entity<gpui_kit::base::input::InputBaseState<M>>,
    cx: &mut App,
) -> Vec<MaterialMenuItem> {
    let (editable, copyable, selectable, focus) = {
        let input = state.read(cx);
        let capabilities = input.context_menu_capabilities();
        (
            capabilities.is_editable(),
            capabilities.is_copyable(),
            !input.value().is_empty() && input.selected_value() != input.value(),
            input.presentation().focus_handle().clone(),
        )
    };

    let cut_state = state.clone();
    let cut_focus = focus.clone();
    let copy_state = state.clone();
    let copy_focus = focus.clone();
    let paste_state = state.clone();
    let paste_focus = focus.clone();
    let all_state = state;
    let all_focus = focus;

    vec![
        MaterialMenuItem::new("剪切")
            .leading(symbol("content_cut", false))
            .trailing_text("Ctrl+X")
            .disabled(!(editable && copyable))
            .on_click(move |_, window, cx| {
                cut_state.update(cx, |input, cx| input.focus(window, cx));
                cut_focus.dispatch_action(&gpui_kit::base::input::Cut, window, cx);
            }),
        MaterialMenuItem::new("复制")
            .leading(symbol("content_copy", false))
            .trailing_text("Ctrl+C")
            .disabled(!copyable)
            .on_click(move |_, window, cx| {
                copy_state.update(cx, |input, cx| input.focus(window, cx));
                copy_focus.dispatch_action(&gpui_kit::base::input::Copy, window, cx);
            }),
        MaterialMenuItem::new("粘贴")
            .leading(symbol("content_paste", false))
            .trailing_text("Ctrl+V")
            .disabled(!editable)
            .on_click(move |_, window, cx| {
                paste_state.update(cx, |input, cx| input.focus(window, cx));
                paste_focus.dispatch_action(&gpui_kit::base::input::Paste, window, cx);
            }),
        MaterialMenuItem::new("全选")
            .leading(symbol("select_all", false))
            .trailing_text("Ctrl+A")
            .disabled(!selectable)
            .on_click(move |_, window, cx| {
                all_state.update(cx, |input, cx| input.focus(window, cx));
                all_focus.dispatch_action(&gpui_kit::base::input::SelectAll, window, cx);
            }),
    ]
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
        MaterialMenu::new(menu_id.clone()).items(text_edit_menu_items(menu_state.clone(), cx))
    })
    .handle(&handle);
    div().relative().child(field).child(menu)
}

/// The editor buffer row under the latest right-click, shared across renders so
/// the context menu can target the YAML node the user clicked.
pub type EditorMenuRow = Rc<Cell<Option<usize>>>;

/// Wraps a code editor with the same Material context menu, plus YAML folding
/// for the node under the right-clicked pointer (falling back to the caret's
/// line) and for the whole document.
pub fn editor_context_menu(
    id: &'static str,
    state: Entity<gpui_kit::base::input::EditorState>,
    field: impl IntoElement + 'static,
    clicked_row: EditorMenuRow,
) -> Div {
    let menu_state = state.clone();
    let menu_id = format!("{id}-items");
    let handle = ContextMenuHandle::default();
    let follow_handle = handle.clone();
    let follow_input = state.clone();
    // The MaterialContextMenu overlay consumes the right-click before the
    // editor sees it, so the caret stays where it was. The probe below
    // captures the pointer's buffer row on the press instead.
    let menu_clicked_row = clicked_row.clone();
    let menu = MaterialContextMenu::new(id, move |window, cx| {
        if follow_handle.is_open(cx) {
            let input = follow_input.read(cx);
            let input_focus = input.presentation().focus_handle().clone();
            if window.focused(cx).as_ref() == Some(&input_focus) {
                follow_menu_focus(window, follow_input.clone(), follow_handle.clone(), 0);
            }
        }
        let (line, has_fold_here, has_candidates, has_folds) = {
            let input = menu_state.read(cx);
            let value = input.value();
            let line = match menu_clicked_row.get() {
                Some(row) => row,
                None => {
                    let offset = input.cursor().min(value.len());
                    value.as_bytes()[..offset]
                        .iter()
                        .filter(|&&byte| byte == b'\n')
                        .count()
                }
            };
            let candidates = input.fold_candidates();
            (
                line,
                candidates
                    .iter()
                    .any(|candidate| candidate.start_line == line),
                !candidates.is_empty(),
                !input.display_map().folded_ranges().is_empty(),
            )
        };
        let fold_state = menu_state.clone();
        let unfold_state = menu_state.clone();
        let fold_all_state = menu_state.clone();
        let unfold_all_state = menu_state.clone();
        let mut menu = MaterialMenu::new(menu_id.clone())
            .items(text_edit_menu_items(menu_state.clone(), cx))
            .item(
                MaterialMenuItem::new("折叠此节点")
                    .disabled(!has_fold_here)
                    .on_click(move |_, _, cx| {
                        fold_state.update(cx, |state, cx| {
                            state.set_folded(line, true, cx);
                        });
                    }),
            )
            .item(
                MaterialMenuItem::new("展开此节点")
                    .disabled(!has_fold_here)
                    .on_click(move |_, _, cx| {
                        unfold_state.update(cx, |state, cx| {
                            state.set_folded(line, false, cx);
                        });
                    }),
            );
        if has_folds {
            menu = menu.item(MaterialMenuItem::new("全部展开").on_click(move |_, _, cx| {
                unfold_all_state.update(cx, |state, cx| state.unfold_all(cx));
            }));
        } else {
            menu = menu.item(
                MaterialMenuItem::new("全部折叠")
                    .disabled(!has_candidates)
                    .on_click(move |_, _, cx| {
                        fold_all_state.update(cx, |state, cx| state.fold_all(cx));
                    }),
            );
        }
        menu
    })
    .handle(&handle);
    let probe_row = clicked_row.clone();
    let probe_state = state.clone();
    let probe = canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let slot = probe_row.clone();
            let input = probe_state.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Right {
                    let row = input
                        .read(cx)
                        .hit_test(event.position)
                        .and_then(|hit| hit.row);
                    slot.set(row);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .child(field)
        .child(probe)
        .child(menu)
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

    #[test]
    fn theme_families_hold_every_theme_once() {
        let families = theme_families();
        let listed: Vec<usize> = families.iter().flat_map(|family| family.themes.clone()).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..THEMES.len()).collect::<Vec<_>>());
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
}
