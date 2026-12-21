use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{MODES, Myhomo, is_group, mode_label, unprobeable_kind};
use crate::backend::config::format_speed;
use crate::ui::*;

/// A throughput with its arrow: the hero's live figures.
fn throughput(icon_name: &'static str, bytes_per_sec: f64, ink: ColorRole) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rem(6.))
        .child(icon(icon_name, 18., ink))
        .child(
            latin(text(
                TypeRole::TitleMedium,
                ink,
                format_speed(bytes_per_sec),
            ))
            .whitespace_nowrap(),
        )
}

impl Myhomo {
    pub(crate) fn page_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.home_body(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "首页",
                is_scrolled(&self.scrolls.home),
                self.home_actions(cx),
            ))
            .child(page_body(&self.scrolls.home, body))
            .into_any_element()
    }

    fn home_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut actions = Vec::new();
        if self.kernel_running {
            actions.push(
                MaterialTooltip::plain("restart-tip", "重启内核")
                    .trigger(
                        IconButton::new("restart-kernel", symbol("restart_alt", false), "重启内核")
                            .on_click(click_action(cx, |this| this.restart_kernel())),
                    )
                    .into_any_element(),
            );
        }
        actions
    }

    fn home_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![
            lede("查看内核运行概况并切换出站模式；节点选择与延迟测试在「代理组」页。")
                .into_any_element(),
            self.home_hero(cx).into_any_element(),
        ];
        if let Some(message) = &self.kernel_message {
            els.push(
                notice_banner("kernel-message", NoticeKind::Danger, message.clone())
                    .into_any_element(),
            );
        }
        if self.kernel_running && self.proxies_loaded {
            els.push(
                section("运行概况")
                    .child(self.home_overview(cx))
                    .into_any_element(),
            );
        }
        els
    }

    /// The kernel's state and the outbound mode: the page's headline card.
    fn home_hero(&self, cx: &mut Context<Self>) -> Div {
        let running = self.kernel_running;
        let groups = self.visible_groups();
        let nodes = self.visible_nodes();
        if !running {
            let failed = self.kernel_message.is_some();
            let starting = self.kernel_starting;
            let main = vec![
                status_line(
                    if starting {
                        ColorRole::PRIMARY
                    } else if failed {
                        ColorRole::ERROR
                    } else {
                        ColorRole::OUTLINE
                    },
                    ColorRole::ON_SURFACE_VARIANT,
                    if starting {
                        "正在启动内核"
                    } else if failed {
                        "内核启动失败"
                    } else {
                        "内核未运行"
                    },
                )
                .into_any_element(),
                text(
                    TypeRole::HeadlineMedium,
                    ColorRole::ON_SURFACE,
                    if starting { "正在启动" } else { "尚未启动" },
                )
                .into_any_element(),
                lede(if starting {
                    "正在启动内核并校验订阅配置，通常只需一两秒。"
                } else {
                    "启动后按当前配置加载代理组与节点；没有配置时回退为直连，仅开启本地代理端口。"
                })
                .into_any_element(),
            ];
            let mut main = main;
            if starting {
                main.push(
                    LinearProgress::new("kernel-starting", "正在启动内核")
                        .value(None)
                        .into_any_element(),
                );
            }
            let start = material_button("start-kernel", ButtonVariant::Filled)
                .icon(icon("play_arrow", 18., ColorRole::ON_PRIMARY))
                .label("启动内核")
                .disabled(starting)
                .on_click(click_action(cx, |this| this.start_kernel()));
            return hero(HeroTone::Neutral, main, vec![start.into_any_element()]);
        }
        let ink = ColorRole::ON_PRIMARY_CONTAINER;
        let profile = match self
            .settings
            .selected_profile
            .as_deref()
            .and_then(|id| self.profiles.iter().find(|profile| profile.id == id))
        {
            Some(profile) if profile.is_local() => format!("本地配置「{}」", profile.name),
            Some(profile) => format!("订阅「{}」", profile.name),
            None => "未选择配置".to_string(),
        };
        let main = vec![
            status_line(
                ColorRole::SUCCESS,
                ink,
                format!("内核运行中 · Concord {}", self.kernel_version),
            )
            .into_any_element(),
            text(
                TypeRole::HeadlineMedium,
                ink,
                format!("{}模式", mode_label(&self.settings.mode)),
            )
            .into_any_element(),
            text(
                TypeRole::BodyMedium,
                ink,
                format!("{profile} · {groups} 个代理组 · {nodes} 个节点"),
            )
            .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(rem(20.))
                .child(throughput("arrow_downward", self.rate_down, ink))
                .child(throughput("arrow_upward", self.rate_up, ink))
                .into_any_element(),
        ];
        let mut group = ConnectedButtonGroup::new("outbound-mode", "出站模式")
            .options(MODES.iter().map(|(id, label, _)| (*id, *label)))
            .variant(ButtonVariant::Elevated)
            .selected(self.settings.mode.clone());
        for (id, _, icon_name) in MODES {
            group = group.icon(id, symbol(icon_name, false));
        }
        let group = group.on_change(cx.listener(|this, value: &SharedString, _, cx| {
            this.set_mode(value);
            cx.notify();
        }));
        hero(HeroTone::Primary, main, vec![group.into_any_element()])
    }

    /// The groups the kernel lists, without hidden or built-in ones.
    fn visible_groups(&self) -> usize {
        self.proxies
            .values()
            .filter(|p| is_group(p) && !p.hidden && !p.name.eq_ignore_ascii_case("GLOBAL"))
            .count()
    }

    /// The subscription's nodes: not groups, not built-ins.
    fn visible_nodes(&self) -> usize {
        self.proxies
            .values()
            .filter(|p| {
                !is_group(p)
                    && !p.hidden
                    && !unprobeable_kind(&p.kind)
                    && !p.name.eq_ignore_ascii_case("GLOBAL")
            })
            .count()
    }

    /// What the app knows at a glance, each row a way into its page.
    fn home_overview(&self, cx: &mut Context<Self>) -> Div {
        let groups = self.visible_groups();
        let nodes = self.visible_nodes();
        let go = |page: &'static str| {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.go(page, cx);
            })
        };
        let rules = if self.rules_loaded {
            format!("{} 条规则", thousands(self.rules.len() as u64))
        } else {
            "正在读取规则…".to_string()
        };
        let connections = format!("{} 个活动连接", self.conns.connections.len());
        let profile = self
            .active_profile_name()
            .unwrap_or_else(|| "未选择配置".into());
        segmented_list(vec![
            ListItem::new("home-groups", format!("{groups} 个代理组 · {nodes} 个节点"))
                .container(card_role())
                .supporting("查看当前线路、切换节点与延迟测试")
                .leading(ListLeading::Tinted(symbol("hub", true), Tint::Blue, 40.))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(go("groups")),
            ListItem::new("home-rules", rules)
                .container(card_role())
                .supporting("查看当前生效的分流规则，可临时停用某条规则")
                .leading(ListLeading::Tinted(symbol("rule", true), Tint::Amber, 40.))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(go("rules")),
            ListItem::new("home-connections", connections)
                .container(card_role())
                .supporting("查看实时连接，关闭不需要的连接")
                .leading(ListLeading::Tinted(
                    symbol("swap_vert", true),
                    Tint::Green,
                    40.,
                ))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(go("connections")),
            ListItem::new("home-profiles", profile)
                .container(card_role())
                .supporting("导入远程订阅或本地配置，查看与编辑配置文件")
                .leading(ListLeading::Tinted(
                    symbol("cloud_download", true),
                    Tint::Teal,
                    40.,
                ))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(go("profiles")),
        ])
    }
}
