use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::LogEntry;
use crate::ui::*;

const FILTERS: [(&str, &str, &str); 4] = [
    ("all", "全部", "log-filter-all"),
    ("info", "信息", "log-filter-info"),
    ("warning", "警告", "log-filter-warning"),
    ("error", "错误", "log-filter-error"),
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
        let mut els = vec![
            page_intro("日志", "来自内嵌 mihomo 内核的实时日志。").into_any_element(),
        ];

        let mut controls: Vec<AnyElement> = Vec::new();
        for (key, label, id) in FILTERS {
            let view = cx.weak_entity();
            let current = self.log_filter;
            controls.push(
                FilterChip::new(id, label)
                    .selected(current == key)
                    .on_toggle(move |checked: &bool, _, cx| {
                        if *checked {
                            let _ = view.update(cx, |this, cx| {
                                this.log_filter = key;
                                cx.notify();
                            });
                        }
                    })
                    .into_any_element(),
            );
        }
        controls.push(div().flex_1().into_any_element());
        controls.push(caption(format!("缓存 {} 条", self.logs.len())).into_any_element());
        controls.push(
            material_button("clear-logs", ButtonVariant::Outlined)
                .icon(icon("delete"))
                .button_size(ButtonSize::Small)
                .child("清空")
                .on_click(click_action(cx, |this| this.logs.clear()))
                .into_any_element(),
        );

        let filtered: Vec<&LogEntry> = self
            .logs
            .iter()
            .filter(|entry| self.log_filter == "all" || log_bucket(&entry.level) == self.log_filter)
            .collect();

        let mut panel = vec![row(controls).into_any_element()];
        if filtered.is_empty() {
            panel.push(
                hint("暂无日志。启动内核后日志会在这里实时滚动显示。").into_any_element(),
            );
        } else {
            let skip = filtered.len().saturating_sub(200);
            let mut lines = Vec::new();
            for entry in filtered.iter().skip(skip) {
                let bucket = log_bucket(&entry.level);
                let (short, role) = log_style(bucket);
                lines.push(
                    div()
                        .flex()
                        .items_start()
                        .gap(rem(10.))
                        .w_full()
                        .child(
                            typed(short, TypeRole::LabelMedium)
                                .w(rem(52.))
                                .flex_none()
                                .text_color(color(role)),
                        )
                        .child(typed(entry.payload.clone(), TypeRole::BodySmall).flex_1().min_w_0())
                        .into_any_element(),
                );
            }
            panel.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(4.))
                    .p(rem(14.))
                    .rounded(RADIUS_MEDIUM)
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                    .border_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .w_full()
                    .children(lines)
                    .into_any_element(),
            );
            if skip > 0 {
                panel.push(
                    hint(format!(
                        "仅显示最新 200 条（当前匹配 {} 条）。",
                        filtered.len()
                    ))
                    .into_any_element(),
                );
            }
        }

        els.push(section("内核日志", panel));
        page_column(els)
    }
}
