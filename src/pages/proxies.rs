use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{MODES, Myhomo, mode_label};
use crate::backend::api::ProxyInfo;
use crate::backend::config::format_speed;
use crate::ui::*;

/// A proxy group as the page lists it.
struct Group {
    name: String,
    kind: String,
    now: Option<String>,
    members: Vec<String>,
}

fn is_group(info: &ProxyInfo) -> bool {
    matches!(
        info.kind.as_str(),
        "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
    )
}

fn group_kind_label(kind: &str) -> &'static str {
    match kind {
        "Selector" => "手动选择",
        "URLTest" => "自动测速",
        "Fallback" => "故障转移",
        "LoadBalance" => "负载均衡",
        "Relay" => "链式代理",
        _ => "代理组",
    }
}

/// A node's protocol as the tables write it.
fn node_type_label(kind: &str) -> String {
    match kind {
        "" => "节点".into(),
        "Direct" => "直连".into(),
        "Reject" => "拒绝".into(),
        "RejectDrop" => "丢弃".into(),
        "Compatible" => "兼容".into(),
        "Pass" => "直连".into(),
        other => other.to_string(),
    }
}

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
    pub(crate) fn page_proxies(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.proxies_body(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "代理",
                is_scrolled(&self.scrolls.proxies),
                self.proxies_actions(cx),
            ))
            .child(page_body(&self.scrolls.proxies, body))
            .into_any_element()
    }

    /// The proxy groups in the subscription's order, those it does not list
    /// by name after them.
    fn proxy_groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = self
            .proxies
            .values()
            .filter(|p| is_group(p) && !p.name.eq_ignore_ascii_case("GLOBAL"))
            .map(|p| Group {
                name: p.name.clone(),
                kind: p.kind.clone(),
                now: p.now.clone(),
                members: p.all.clone().unwrap_or_default(),
            })
            .collect();
        let listed = |name: &str| self.group_order.iter().position(|g| g == name);
        groups.sort_by(|a, b| match (listed(&a.name), listed(&b.name)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => natural_cmp(sort_name(&a.name), sort_name(&b.name)),
        });
        groups
    }

    /// A node's last measured latency: this session's test, else the
    /// kernel's own history.
    fn node_delay(&self, member: &str) -> Option<u32> {
        self.delays.get(member).copied().or_else(|| {
            self.proxies
                .get(member)
                .and_then(|info| info.history.last())
                .map(|h| h.delay)
        })
    }

    fn proxies_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut actions = Vec::new();
        let query = self.proxies_query.read(cx).value();
        let field = SearchField::new(&self.proxies_query)
            .id("proxy-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-proxy-search", symbol("close", false), "清除搜索")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.proxies_query
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    })),
                )
            });
        actions.push(
            div()
                .w(rem(280.))
                .max_w_full()
                .child(field)
                .into_any_element(),
        );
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

    /// The kernel's state and the outbound mode: the page's headline card.
    fn proxies_hero(&self, cx: &mut Context<Self>) -> Div {
        let running = self.kernel_running;
        let groups = self.proxies.values().filter(|p| is_group(p)).count();
        let nodes = self.proxies.values().filter(|p| !is_group(p)).count();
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
                    "正在释放内核并校验订阅配置，通常只需一两秒。"
                } else {
                    "启动后按当前订阅加载代理组与节点；没有订阅时回退为直连，仅开启本地代理端口。"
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
        let profile = match self.active_profile_name() {
            Some(name) => format!("订阅「{name}」"),
            None => "未选择订阅".to_string(),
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

    fn proxies_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![
            lede("切换代理组的节点、测试延迟，并调整出站模式。").into_any_element(),
            self.proxies_hero(cx).into_any_element(),
        ];
        if let Some(message) = &self.kernel_message {
            els.push(
                notice_banner("kernel-message", NoticeKind::Danger, message.clone())
                    .into_any_element(),
            );
        }
        if !self.kernel_running {
            els.push(
                empty(
                    "hub",
                    "代理组尚未加载",
                    "启动内核后，订阅中的代理组与节点会显示在这里。",
                )
                .into_any_element(),
            );
            return els;
        }
        if !self.proxies_loaded {
            els.push(
                empty(
                    "progress_activity",
                    "正在加载代理组",
                    "正在向内核读取代理组与节点。",
                )
                .into_any_element(),
            );
            return els;
        }
        let groups = self.proxy_groups();
        if groups.is_empty() {
            els.push(
                empty(
                    "search_off",
                    "没有可用的代理组",
                    "当前订阅没有代理组。在「订阅」页导入一个，或改用全局、直连模式。",
                )
                .into_any_element(),
            );
            return els;
        }

        let query = self.proxies_query.read(cx).value().to_lowercase();
        let show_type = self.wide(900.);
        let show_bar = self.wide(760.);
        let mut shown = 0;
        for (gi, group) in groups.iter().enumerate() {
            // A group is shown by its name, whole; else by the nodes of its
            // own that match.
            let named = query.is_empty() || group.name.to_lowercase().contains(&query);
            let members: Vec<&str> = group
                .members
                .iter()
                .map(String::as_str)
                .filter(|m| named || m.to_lowercase().contains(&query))
                .collect();
            if members.is_empty() && !named {
                continue;
            }
            shown += 1;
            let collapsed = self.collapsed_groups.contains(&group.name);
            els.push(self.group_header(gi, group, collapsed, cx).into_any_element());
            if !collapsed {
                els.push(
                    self.group_table(gi, group, &members, show_type, show_bar, cx)
                        .into_any_element(),
                );
            }
        }
        if shown == 0 {
            els.push(
                empty(
                    "search_off",
                    "没有匹配的节点",
                    "换个关键词，或清除搜索。",
                )
                .into_any_element(),
            );
        }
        els
    }

    /// A group's title row: its name, kind and current node, and its test.
    fn group_header(
        &self,
        gi: usize,
        group: &Group,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let selectable = group.kind == "Selector";
        let testing = self.testing.contains(&group.name);
        let toggle_name = group.name.clone();
        let toggle = IconButton::new(
            ("group-toggle", gi),
            symbol(
                if collapsed { "chevron_right" } else { "expand_more" },
                false,
            ),
            if collapsed { "展开代理组" } else { "折叠代理组" },
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.toggle_group(&toggle_name, cx);
        }));
        let test_name = group.name.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rem(12.))
            .pl(rem(4.))
            .child(toggle)
            .child(
                name_line(TypeRole::TitleMedium, ColorRole::ON_SURFACE, group.name.clone())
                    .min_w(rem(96.)),
            )
            .child(pill(
                group_kind_label(&group.kind),
                ColorRole::SECONDARY_CONTAINER,
                ColorRole::ON_SECONDARY_CONTAINER,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(rem(120.))
                    .child(line(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        format!(
                            "{}：{}",
                            if selectable { "当前" } else { "自动选择" },
                            group.now.as_deref().unwrap_or("—")
                        ),
                    )),
            )
            .child(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                format!("{} 个节点", group.members.len()),
            ))
            .child(
                material_button(("delay-btn", gi), ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(icon("network_ping", 18., ColorRole::PRIMARY))
                    .loading(testing, "测速中…")
                    .label("测速")
                    .on_click(click_action(cx, move |this| {
                        this.test_group_delay(test_name.clone())
                    })),
            )
    }

    /// A group's nodes: one row each, with the one in use tinted. The rows of
    /// a group one chooses in act; the others only show the kernel's choice.
    #[allow(clippy::too_many_arguments)]
    fn group_table(
        &self,
        gi: usize,
        group: &Group,
        members: &[&str],
        show_type: bool,
        show_bar: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let selectable = group.kind == "Selector";
        // The indicator's slot, so the header lines up with the names.
        const INDICATOR: f32 = 32.;
        let latency_w = LATENCY_TEXT + if show_bar { LATENCY_GAP + LATENCY_BAR } else { 0. };
        let mut header: Vec<AnyElement> = vec![
            head("节点", Col::Rest(INDICATOR + 180.))
                .pl(rem(INDICATOR))
                .into_any_element(),
        ];
        if show_type {
            header.push(head("类型", Col::Fixed(112.)).into_any_element());
        }
        header.push(head("延迟", Col::Fixed(latency_w)).into_any_element());
        header.push(head("状态", Col::Fixed(88.)).into_any_element());

        // Bars compare the listed nodes, on a scale of at least 200 ms.
        let slowest = members
            .iter()
            .filter_map(|m| self.node_delay(m))
            .max()
            .unwrap_or(0)
            .max(200);
        let mut rows: Vec<AnyElement> = Vec::new();
        if members.is_empty() {
            rows.push(
                table_row(
                    vec![
                        cell(
                            Col::Rest(0.),
                            text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                "这个组没有节点。",
                            ),
                        )
                        .into_any_element(),
                    ],
                    48.,
                    None,
                )
                .into_any_element(),
            );
        }
        for (ni, member) in members.iter().enumerate() {
            let info = self.proxies.get(*member);
            let selected = group.now.as_deref() == Some(*member);
            let delay = self.node_delay(member);
            let indicator = if !selectable && !selected {
                None
            } else {
                Some(
                    symbol(
                        if selected {
                            "check_circle"
                        } else {
                            "radio_button_unchecked"
                        },
                        false,
                    )
                    .size(rem(20.))
                    .color(color(if selected {
                        ColorRole::PRIMARY
                    } else {
                        ColorRole::OUTLINE
                    })),
                )
            };
            let name_cell = cell(
                Col::Rest(INDICATOR + 180.),
                div()
                    .flex()
                    .items_center()
                    .gap(rem(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(rem(20.))
                            .flex()
                            .justify_center()
                            .children(indicator),
                    )
                    .child(name_line(TypeRole::BodyLarge, ColorRole::ON_SURFACE, *member)),
            );
            let mut cells = vec![name_cell.into_any_element()];
            if show_type {
                cells.push(
                    cell(
                        Col::Fixed(112.),
                        latin(text(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE_VARIANT,
                            node_type_label(info.map(|i| i.kind.as_str()).unwrap_or("")),
                        ))
                        .whitespace_nowrap(),
                    )
                    .into_any_element(),
                );
            }
            cells.push(
                cell(Col::Fixed(latency_w), latency(delay, slowest, show_bar)).into_any_element(),
            );
            cells.push(
                cell(
                    Col::Fixed(88.),
                    if selected {
                        pill("使用中", ColorRole::PRIMARY, ColorRole::ON_PRIMARY)
                    } else {
                        div()
                    },
                )
                .into_any_element(),
            );
            let tint = selected
                .then(|| color(ColorRole::SECONDARY_CONTAINER).opacity(0.5));
            let row = if selectable && !selected {
                let group = group.name.clone();
                let member = member.to_string();
                table_button_row(
                    (ElementId::from("node"), format!("{gi}-{ni}")),
                    cells,
                    56.,
                    tint,
                    click_action(cx, move |this| {
                        this.select_proxy(group.clone(), member.clone())
                    }),
                )
                .into_any_element()
            } else {
                table_row(cells, 56., tint).into_any_element()
            };
            rows.push(row);
        }
        table(header, rows)
    }
}
