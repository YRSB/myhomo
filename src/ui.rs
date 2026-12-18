use gpui_kit::{prelude::*, *};
use gpui_kit_material::icons::{Icon, Symbol};
use gpui_kit_material::prelude::*;

pub(crate) fn sym(name: &str) -> Symbol {
    Symbol::named(name).unwrap_or_else(|| panic!("unknown Material Symbol: {name}"))
}

pub(crate) fn icon(name: &str) -> Icon {
    Icon::from(sym(name))
}

pub(crate) fn typed(text: impl Into<SharedString>, role: TypeRole) -> Div {
    let scale = role.scale();
    let text: SharedString = text.into();
    div()
        .font_family(scale.font_family)
        .text_size(scale.font_size)
        .line_height(scale.line_height)
        .font_weight(FontWeight(scale.font_weight as f32))
        .text_color(color(ColorRole::ON_SURFACE))
        .child(text)
}

pub(crate) fn page_intro(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(6.))
        .child(typed(title, TypeRole::HeadlineMedium))
        .child(
            typed(subtitle, TypeRole::BodyLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
        )
}

pub(crate) fn section(
    title: impl Into<SharedString>,
    children: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(rem(14.))
        .p(rem(20.))
        .rounded(RADIUS_LARGE)
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .border_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .child(typed(title, TypeRole::TitleMedium))
        .children(children)
        .into_any_element()
}

pub(crate) fn row(children: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rem(12.))
        .children(children)
}

pub(crate) fn caption(text: impl Into<SharedString>) -> Div {
    typed(text, TypeRole::LabelLarge).text_color(color(ColorRole::ON_SURFACE_VARIANT))
}

pub(crate) fn hint(text: impl Into<SharedString>) -> Div {
    typed(text, TypeRole::BodySmall).text_color(color(ColorRole::ON_SURFACE_VARIANT))
}

pub(crate) fn page_column(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(rem(24.))
        .children(children)
        .into_any_element()
}

pub(crate) fn status_badge(text: impl Into<SharedString>, role: ColorRole) -> Div {
    let text: SharedString = text.into();
    div()
        .flex()
        .items_center()
        .gap(rem(6.))
        .child(div().size(rem(8.)).rounded_full().bg(color(role)))
        .child(typed(text, TypeRole::LabelLarge).text_color(color(role)))
}

pub(crate) fn metric(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(2.))
        .min_w(rem(120.))
        .child(
            typed(label, TypeRole::LabelMedium).text_color(color(ColorRole::ON_SURFACE_VARIANT)),
        )
        .child(typed(value, TypeRole::TitleLarge))
}

pub(crate) fn click_action<T: 'static>(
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

pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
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
