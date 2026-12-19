use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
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
        "error" | "err" => "error",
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

impl Myhomo {
    pub(crate) fn page_logs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The console follows its newest lines while it shows them. With no
        // line arrived since the last frame, a position away from the bottom
        // is the reader's own, and it ends the following; scrolled back, it
        // resumes it.
        let scroll = &self.scrolls.logs;
        let at_bottom = scroll.offset().y >= scroll.max_offset().y - px(8.);
        if self.logs_rendered == self.logs.len() {
            self.log_follow = at_bottom;
        }
        self.logs_rendered = self.logs.len();

        let filter = ConnectedButtonGroup::new("log-filter", "日志级别")
            .options(FILTERS.iter().map(|(id, label)| (*id, *label)))
            .button_size(ButtonSize::Small)
            .selected(self.log_filter)
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                if let Some((id, _)) = FILTERS.iter().find(|(id, _)| *id == value.as_ref()) {
                    this.log_filter = id;
                    // A filter keeps following from the newest line.
                    this.log_follow = true;
                    this.scrolls.logs.scroll_to_bottom();
                    cx.notify();
                }
            }));
        let follow = self.log_follow;
        let actions = vec![
            filter.into_any_element(),
            text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                format!("{} 条", self.logs.len()),
            )
            .into_any_element(),
            MaterialTooltip::plain(
                "log-follow-tip",
                if follow { "自动滚动：开" } else { "自动滚动：关" },
            )
            .trigger(
                IconButton::new(
                    "log-follow",
                    symbol("vertical_align_bottom", false),
                    "自动滚动到最新",
                )
                .toggle(true)
                .selected(follow)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.log_follow = !this.log_follow;
                    if this.log_follow {
                        this.scrolls.logs.scroll_to_bottom();
                    }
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

        let lines: Vec<AnyElement> = self
            .logs
            .iter()
            .filter(|line| {
                self.log_filter == "all" || log_bucket(&line.entry.level) == self.log_filter
            })
            .map(|line| {
                let bucket = log_bucket(&line.entry.level);
                let (tag, ink) = log_style(bucket);
                let hover = gpui_kit_material::tokens::state::hovered(
                    color(ColorRole::SURFACE_CONTAINER_LOWEST),
                    color(ColorRole::ON_SURFACE),
                );
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(rem(12.))
                    .px(rem(16.))
                    .py(rem(5.))
                    .hover(move |style| style.bg(hover))
                    .child(
                        mono(line.at.clone())
                            .flex_none()
                            .line_height(rem(20.))
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
                    )
                    .child(text(TypeRole::LabelLarge, ink, tag).flex_none().w(rem(40.)))
                    .child(
                        mono(line.entry.payload.clone())
                            .flex_1()
                            .min_w_0()
                            .line_height(rem(20.)),
                    )
                    .into_any_element()
            })
            .collect();

        let content = div()
            .id("log-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .when(lines.is_empty(), |d| {
                d.child(empty(
                    "receipt_long",
                    "暂无日志",
                    "启动内核后，内核日志会在这里实时滚动。",
                ))
            })
            .child(div().flex().flex_col().py(rem(8.)).children(lines));
        let console = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(content)
            .child(scrollbar_overlay(scroll));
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
