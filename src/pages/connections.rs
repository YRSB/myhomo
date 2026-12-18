use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::config::format_bytes;
use crate::ui::*;

impl Myhomo {
    pub(crate) fn page_connections(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut els = vec![
            page_intro(
                "连接",
                "实时查看活动连接与累计流量，并可关闭单个或全部连接。",
            )
            .into_any_element(),
        ];

        let running = self.kernel_running;
        let total = self.conns.connections.len();
        let mut stat_row = vec![
            metric("下载总量", format_bytes(self.conns.download_total)).into_any_element(),
            metric("上传总量", format_bytes(self.conns.upload_total)).into_any_element(),
            metric("活动连接", total.to_string()).into_any_element(),
        ];
        stat_row.push(div().flex_1().into_any_element());
        stat_row.push(
            material_button("refresh-conns", ButtonVariant::Tonal)
                .icon(icon("refresh"))
                .button_size(ButtonSize::Small)
                .child("刷新")
                .disabled(!running)
                .on_click(click_action(cx, |this| this.refresh_connections()))
                .into_any_element(),
        );
        stat_row.push(
            material_button("close-all-conns", ButtonVariant::Outlined)
                .tone(ButtonTone::Danger)
                .icon(icon("delete"))
                .button_size(ButtonSize::Small)
                .child("关闭全部")
                .disabled(!running || total == 0)
                .on_click(click_action(cx, |this| this.close_all_connections()))
                .into_any_element(),
        );

        let mut children = vec![row(stat_row).into_any_element()];
        if !running {
            children.push(hint("内核未运行，暂无连接数据。").into_any_element());
        } else if total == 0 {
            children.push(
                hint("当前没有活动连接。新连接会在约 1.5 秒内出现在这里。").into_any_element(),
            );
        } else {
            let mut rows = Vec::new();
            for (i, conn) in self.conns.connections.iter().take(300).enumerate() {
                let meta = &conn.metadata;
                let host = if !meta.host.is_empty() {
                    meta.host.clone()
                } else if !meta.destination_ip.is_empty() {
                    if meta.destination_port.is_empty() {
                        meta.destination_ip.clone()
                    } else {
                        format!("{}:{}", meta.destination_ip, meta.destination_port)
                    }
                } else {
                    "未知目标".into()
                };
                let kind = if meta.network.is_empty() {
                    meta.kind.clone()
                } else if meta.kind.is_empty() {
                    meta.network.clone()
                } else {
                    format!("{} · {}", meta.network, meta.kind)
                };
                let mut rule_text = conn.rule.clone();
                if !conn.rule_payload.is_empty() {
                    rule_text.push(' ');
                    rule_text.push_str(&conn.rule_payload);
                }
                if rule_text.is_empty() {
                    rule_text = "未知规则".into();
                }
                let chain = if conn.chains.is_empty() {
                    "—".to_string()
                } else {
                    conn.chains.join(" ← ")
                };
                let supporting = format!("{rule_text} · {chain}");
                let traffic = format!(
                    "↑ {}  ↓ {}",
                    format_bytes(conn.upload),
                    format_bytes(conn.download)
                );
                let id = conn.id.clone();
                rows.push(
                    ListItem::new(("conn-row", i), host)
                        .overline(kind)
                        .supporting(supporting)
                        .trailing_text(traffic)
                        .divider(true)
                        .on_click(click_action(cx, move |this| {
                            this.close_connection(id.clone());
                        }))
                        .into_any_element(),
                );
            }
            children.push(div().flex().flex_col().children(rows).into_any_element());
            if total > 300 {
                children.push(
                    hint(format!("仅显示前 300 条活动连接（共 {total} 条）。")).into_any_element(),
                );
            }
            children.push(hint("点击任一连接可关闭它。").into_any_element());
        }

        els.push(section("连接", children));
        page_column(els)
    }
}
