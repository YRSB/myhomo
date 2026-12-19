use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::RuleItem;
use crate::ui::*;

/// The most rules the table draws; the rest are found by searching.
const SHOWN: usize = 300;

impl Myhomo {
    pub(crate) fn page_rules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.rules_body(cx);
        let query = self.rules_query.read(cx).value();
        let search = SearchField::new(&self.rules_query)
            .id("rules-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-rules-search", symbol("close", false), "清除搜索")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.rules_query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        })),
                )
            });
        let mut actions = vec![
            div()
                .w(rem(300.))
                .max_w_full()
                .child(search)
                .into_any_element(),
        ];
        actions.push(
            MaterialTooltip::plain("refresh-rules-tip", "刷新规则")
                .trigger(
                    IconButton::new("refresh-rules", symbol("refresh", false), "刷新规则")
                        .disabled(!self.kernel_running)
                        .on_click(click_action(cx, |this| this.refresh_rules())),
                )
                .into_any_element(),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header("规则", is_scrolled(&self.scrolls.rules), actions))
            .child(page_body(&self.scrolls.rules, body))
            .into_any_element()
    }

    fn rules_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![
            lede("查看当前生效的分流规则，可按域名、类型或策略搜索。").into_any_element(),
        ];
        if !self.kernel_running {
            els.push(
                empty("rule", "规则尚未加载", "启动内核后，这里会列出当前生效的分流规则。")
                    .into_any_element(),
            );
            return els;
        }
        if !self.rules_loaded {
            els.push(
                empty("progress_activity", "正在加载规则", "正在向内核读取生效的规则。")
                    .into_any_element(),
            );
            return els;
        }
        let query = self.rules_query.read(cx).value().to_lowercase();
        let total = self.rules.len();
        let filtered: Vec<&RuleItem> = self
            .rules
            .iter()
            .filter(|r| {
                query.is_empty()
                    || r.payload.to_lowercase().contains(&query)
                    || r.kind.to_lowercase().contains(&query)
                    || r.proxy.to_lowercase().contains(&query)
            })
            .collect();
        let count = if query.is_empty() {
            format!("共 {total} 条规则")
        } else {
            format!("匹配 {} / {total} 条", filtered.len())
        };
        els.push(section_label(count).into_any_element());
        if filtered.is_empty() {
            els.push(
                empty("search_off", "没有匹配的规则", "换个关键词，或清除搜索。")
                    .into_any_element(),
            );
            return els;
        }
        let header: Vec<AnyElement> = vec![
            head("#", Col::Fixed(56.)).into_any_element(),
            head("类型", Col::Fixed(136.)).into_any_element(),
            head("内容", Col::Rest(240.)).into_any_element(),
            head("策略", Col::Fixed(220.)).into_any_element(),
        ];
        let rows = filtered
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, rule)| {
                let index = latin(text(
                    TypeRole::BodySmall,
                    ColorRole::ON_SURFACE_VARIANT,
                    (i + 1).to_string(),
                ))
                .w_full()
                .text_right();
                let kind = latin(text(TypeRole::LabelLarge, ColorRole::PRIMARY, rule.kind.clone()))
                    .whitespace_nowrap();
                let payload = if rule.payload.is_empty() {
                    text(TypeRole::BodyMedium, ColorRole::OUTLINE, "—").into_any_element()
                } else {
                    // The whole content, on hover, where a line has cut it.
                    MaterialTooltip::plain(("rule-payload-tip", i), rule.payload.clone())
                        .trigger(name_line(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE,
                            rule.payload.clone(),
                        ))
                        .into_any_element()
                };
                let proxy = name_line(
                    TypeRole::BodyMedium,
                    ColorRole::ON_SURFACE_VARIANT,
                    rule.proxy.clone(),
                );
                table_row(
                    vec![
                        cell(Col::Fixed(56.), index).into_any_element(),
                        cell(Col::Fixed(136.), kind).into_any_element(),
                        cell(Col::Rest(240.), payload).into_any_element(),
                        cell(Col::Fixed(220.), proxy).into_any_element(),
                    ],
                    44.,
                    None,
                )
                .into_any_element()
            })
            .collect();
        els.push(table(header, rows).into_any_element());
        if filtered.len() > SHOWN {
            els.push(
                footnote(format!(
                    "仅显示前 {SHOWN} 条（共 {} 条匹配），可用搜索缩小范围。",
                    filtered.len()
                ))
                .into_any_element(),
            );
        }
        els
    }
}
