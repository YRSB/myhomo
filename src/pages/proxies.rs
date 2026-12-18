use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::ProxyInfo;
use crate::ui::*;

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "Selector" => "手动选择",
        "URLTest" => "自动测速",
        "Fallback" => "故障转移",
        "LoadBalance" => "负载均衡",
        "Relay" => "链式代理",
        "Direct" => "直连",
        "Reject" => "拒绝",
        "Compatible" => "兼容",
        _ => "节点",
    }
}

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "Selector" => "edit",
        "URLTest" => "speed",
        "Fallback" => "swap_horiz",
        "LoadBalance" => "sync",
        "Relay" => "link",
        "Direct" => "arrow_back",
        "Reject" => "close",
        _ => "router",
    }
}

fn is_group(info: &ProxyInfo) -> bool {
    matches!(
        info.kind.as_str(),
        "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
    )
}

fn delay_text(delay: Option<u32>) -> String {
    match delay {
        None => "未测速".into(),
        Some(0) => "超时".into(),
        Some(d) => format!("{d} ms"),
    }
}

impl Myhomo {
    pub(crate) fn page_proxies(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut els = vec![
            page_intro("代理", "切换代理组节点、测试延迟并调整出站模式。").into_any_element(),
        ];

        let running = self.kernel_running;
        let status_role = if running {
            ColorRole::SUCCESS
        } else {
            ColorRole::ERROR
        };
        let status_text = if running {
            format!(
                "内核运行中 · {}",
                if self.kernel_version.is_empty() {
                    "mihomo"
                } else {
                    self.kernel_version.as_str()
                }
            )
        } else {
            "内核未运行".to_string()
        };

        let mut status_row = vec![
            status_badge(status_text, status_role).into_any_element(),
            div().flex_1().into_any_element(),
        ];
        for (mode, label, id) in [
            ("rule", "规则", "mode-chip-rule"),
            ("global", "全局", "mode-chip-global"),
            ("direct", "直连", "mode-chip-direct"),
        ] {
            let selected = self.settings.mode == mode;
            let view = cx.weak_entity();
            let mode = mode.to_string();
            status_row.push(
                FilterChip::new(id, label)
                    .selected(selected)
                    .on_toggle(move |checked: &bool, _, cx| {
                        if *checked {
                            let m = mode.clone();
                            let _ = view.update(cx, |this, cx| {
                                this.set_mode(&m);
                                cx.notify();
                            });
                        }
                    })
                    .into_any_element(),
            );
        }

        let mut controls = Vec::new();
        if running {
            controls.push(
                material_button("stop-kernel", ButtonVariant::Outlined)
                    .tone(ButtonTone::Danger)
                    .icon(icon("stop"))
                    .child("停止内核")
                    .on_click(click_action(cx, |this| this.stop_kernel()))
                    .into_any_element(),
            );
            controls.push(
                material_button("restart-kernel", ButtonVariant::Tonal)
                    .icon(icon("refresh"))
                    .child("重启内核")
                    .on_click(click_action(cx, |this| this.restart_kernel()))
                    .into_any_element(),
            );
            controls.push(
                material_button("refresh-proxies", ButtonVariant::Outlined)
                    .icon(icon("sync"))
                    .child("刷新代理")
                    .on_click(click_action(cx, |this| {
                        this.refresh_proxies();
                        this.refresh_configs();
                    }))
                    .into_any_element(),
            );
        } else {
            controls.push(
                material_button("start-kernel", ButtonVariant::Filled)
                    .icon(icon("play_arrow"))
                    .child("启动内核")
                    .on_click(click_action(cx, |this| this.start_kernel()))
                    .into_any_element(),
            );
        }

        let mut kernel_children = vec![
            row(status_row).into_any_element(),
            row(controls).into_any_element(),
        ];
        if let Some(msg) = &self.kernel_message {
            kernel_children.push(
                typed(msg.clone(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .into_any_element(),
            );
        } else {
            kernel_children.push(
                hint("模式切换会立即写入内核；测速默认使用 gstatic generate_204，超时为 5 秒。")
                    .into_any_element(),
            );
        }
        els.push(section("内核与模式", kernel_children));

        if !running {
            els.push(section(
                "代理组",
                vec![
                    hint("内核未运行。点击上方「启动内核」后，会加载订阅中的代理组与节点。")
                        .into_any_element(),
                ],
            ));
            return page_column(els);
        }
        if !self.proxies_loaded {
            els.push(section(
                "代理组",
                vec![hint("正在加载代理组…").into_any_element()],
            ));
            return page_column(els);
        }

        let mut groups: Vec<(String, String, Option<String>, Vec<String>)> = self
            .proxies
            .values()
            .filter(|p| is_group(p) && !p.name.eq_ignore_ascii_case("GLOBAL"))
            .map(|p| {
                (
                    p.name.clone(),
                    p.kind.clone(),
                    p.now.clone(),
                    p.all.clone().unwrap_or_default(),
                )
            })
            .collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0));

        if groups.is_empty() {
            els.push(section(
                "代理组",
                vec![
                    hint("当前配置没有可用的代理组。请先在「订阅」页导入订阅，或改用全局/直连模式。")
                        .into_any_element(),
                ],
            ));
            return page_column(els);
        }

        for (gi, (name, kind, now, members)) in groups.into_iter().enumerate() {
            let testing = self.testing.contains(&name);
            let member_count = members.len();
            let selectable = kind == "Selector";
            let group_name = name.clone();

            let delay_group = name.clone();
            let header = row(vec![
                typed(kind_label(&kind), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::PRIMARY))
                    .into_any_element(),
                caption(format!(
                    "当前：{}",
                    now.clone().unwrap_or_else(|| "未选择".into())
                ))
                .into_any_element(),
                div().flex_1().into_any_element(),
                caption(format!("{member_count} 个节点")).into_any_element(),
                material_button(("delay-btn", gi), ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .icon(icon("speed"))
                    .loading(testing, "测速中…")
                    .child("测速")
                    .on_click(click_action(cx, move |this| {
                        this.test_group_delay(delay_group.clone());
                    }))
                    .into_any_element(),
            ]);

            let mut rows: Vec<AnyElement> = Vec::new();
            if members.is_empty() {
                rows.push(hint("该组没有节点。").into_any_element());
            }
            let base_id = SharedString::from(format!("node-{gi}"));
            for (ni, member) in members.iter().enumerate() {
                let info = self.proxies.get(member);
                let selected = now.as_deref() == Some(member.as_str());
                let delay = self.delays.get(member).copied().or_else(|| {
                    info.and_then(|i| i.history.last()).map(|h| h.delay)
                });
                let node_kind = info.map(|i| i.kind.as_str()).unwrap_or("");
                let clickable = selectable && running && !selected;
                let overline = if selected {
                    "当前节点".to_string()
                } else {
                    kind_label(node_kind).to_string()
                };
                let mut item = ListItem::new((base_id.clone(), ni), member.clone())
                    .leading(ListLeading::Icon(icon(if selected {
                        "check"
                    } else {
                        kind_icon(node_kind)
                    })))
                    .overline(overline)
                    .trailing_text(delay_text(delay))
                    .selected(selected)
                    .divider(true);
                if clickable {
                    let g = group_name.clone();
                    let n = member.clone();
                    item = item.on_click(click_action(cx, move |this| {
                        this.select_proxy(g.clone(), n.clone());
                    }));
                }
                rows.push(item.into_any_element());
            }

            els.push(section(
                group_name,
                vec![
                    header.into_any_element(),
                    div()
                        .flex()
                        .flex_col()
                        .children(rows)
                        .into_any_element(),
                ],
            ));
        }

        page_column(els)
    }
}
