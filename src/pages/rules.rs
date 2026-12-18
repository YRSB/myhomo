use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::RuleItem;
use crate::ui::*;

impl Myhomo {
    pub(crate) fn page_rules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut els = vec![
            page_intro("规则", "查看当前生效的分流规则，可按域名、类型或策略搜索。").into_any_element(),
        ];

        let running = self.kernel_running;
        let loaded = self.rules_loaded;
        let query = self.rules_query.read(cx).value().as_ref().to_lowercase();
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
        let shown = filtered.len();

        let count_text = if !running {
            "内核未运行".to_string()
        } else if !loaded {
            "加载中…".to_string()
        } else if query.is_empty() {
            format!("共 {total} 条")
        } else {
            format!("匹配 {shown} / {total} 条")
        };

        let mut children = vec![
            row(vec![
                div()
                    .w(rem(340.))
                    .max_w_full()
                    .child(
                        TextField::new("rules-search", &self.rules_query)
                            .variant(TextFieldVariant::Outlined)
                            .label("搜索规则")
                            .placeholder("域名 / 规则类型 / 策略")
                            .leading_icon(icon("search")),
                    )
                    .into_any_element(),
                caption(count_text).into_any_element(),
                div().flex_1().into_any_element(),
                material_button("refresh-rules", ButtonVariant::Tonal)
                    .icon(icon("refresh"))
                    .button_size(ButtonSize::Small)
                    .child("刷新")
                    .disabled(!running)
                    .on_click(click_action(cx, |this| this.refresh_rules()))
                    .into_any_element(),
            ])
            .into_any_element(),
        ];

        if !running {
            children.push(hint("启动内核后会自动加载规则。").into_any_element());
        } else if loaded && filtered.is_empty() {
            children.push(hint("没有匹配的规则。").into_any_element());
        } else {
            let mut rows = Vec::new();
            for (i, rule) in filtered.iter().take(300).enumerate() {
                rows.push(
                    ListItem::new(("rule-row", i), rule.payload.clone())
                        .overline(rule.kind.clone())
                        .trailing_text(rule.proxy.clone())
                        .divider(true)
                        .into_any_element(),
                );
            }
            if rows.is_empty() {
                children.push(hint("加载中…").into_any_element());
            }
            children.push(div().flex().flex_col().children(rows).into_any_element());
            if shown > 300 {
                children.push(
                    hint(format!("仅显示前 300 条（共 {shown} 条匹配），可用搜索缩小范围。"))
                        .into_any_element(),
                );
            }
        }

        els.push(section("规则列表", children));
        page_column(els)
    }
}
