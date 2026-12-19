use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;
use gpui_kit_material::tokens::state;

use crate::app::{Myhomo, is_group, unprobeable_kind};
use crate::backend::api::ProxyInfo;
use crate::ui::*;

/// A proxy group as the page lists it.
pub(crate) struct Group {
    pub(crate) name: String,
    kind: String,
    now: Option<String>,
    /// 可固定选择的组（URLTest、Fallback、Smart）才有：空字符串表示未固定，
    /// 否则是首选的节点名。
    fixed: Option<String>,
    members: Vec<String>,
}

impl Group {
    /// 可手动选择节点，或可固定首选节点。
    fn flexible(&self) -> bool {
        self.kind == "Selector" || self.fixed.is_some()
    }

    fn pinned(&self) -> Option<&str> {
        self.fixed.as_deref().filter(|name| !name.is_empty())
    }
}

fn group_kind_label(kind: &str) -> &'static str {
    match kind {
        "Selector" => "手动选择",
        "URLTest" => "自动测速",
        "Smart" => "智能选择",
        "Fallback" => "故障转移",
        "LoadBalance" => "负载均衡",
        "Relay" => "链式代理",
        _ => "代理组",
    }
}

/// A group's leading icon and its tint.
fn group_look(kind: &str) -> (&'static str, Tint) {
    match kind {
        "Selector" => ("ads_click", Tint::Blue),
        "URLTest" => ("speed", Tint::Green),
        "Smart" => ("auto_awesome", Tint::Purple),
        "Fallback" => ("alt_route", Tint::Amber),
        "LoadBalance" => ("balance", Tint::Teal),
        "Relay" => ("route", Tint::Orange),
        _ => ("hub", Tint::Blue),
    }
}

/// A node's protocol as the list writes it.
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

/// A member's kind: a node's protocol, or the kind of group it is.
fn member_kind_label(info: Option<&ProxyInfo>) -> String {
    match info {
        Some(info) if is_group(info) => format!("{} 组", group_kind_label(&info.kind)),
        Some(info) => node_type_label(&info.kind),
        None => "节点".into(),
    }
}

/// A group's second line: what it currently dials through, and its size.
fn group_summary(group: &Group) -> String {
    let current = match group.pinned() {
        Some(name) => format!("首选：{name}"),
        None => match (group.kind.as_str(), group.now.as_deref()) {
            ("LoadBalance", _) => "均衡分配".to_string(),
            ("Selector", now) => format!("当前：{}", now.unwrap_or("—")),
            (_, now) => format!("自动选择：{}", now.unwrap_or("—")),
        },
    };
    format!("{current} · {} 个节点", group.members.len())
}

impl Myhomo {
    pub(crate) fn page_groups(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let actions = self.groups_actions(cx);
        let items = self.groups_items(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "代理组",
                is_scrolled(&self.scrolls.groups),
                actions,
            ))
            .child(page_body_items(&self.scrolls.groups, items))
            .into_any_element()
    }

    /// The proxy groups in the subscription's order, those it does not list
    /// by name after them.
    pub(crate) fn proxy_groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = self
            .proxies
            .values()
            .filter(|p| is_group(p) && !p.hidden && !p.name.eq_ignore_ascii_case("GLOBAL"))
            .map(|p| Group {
                name: p.name.clone(),
                kind: p.kind.clone(),
                now: p.now.clone().filter(|name| !name.is_empty()),
                fixed: p.fixed.clone(),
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

    /// A node's last measured latency: this session's test of the leaf it
    /// resolves to, else the kernel's own history.
    fn node_delay(&self, member: &str) -> Option<u32> {
        let leaf = self.resolve_leaf(member);
        self.delays.get(&leaf).copied().or_else(|| {
            self.proxies
                .get(&leaf)
                .and_then(|info| info.history.last())
                .map(|h| h.delay)
        })
    }

    /// The members a group shows for `query`: filtered by search, minus
    /// timeouts when asked, then in the chosen order. A group whose members
    /// would all be hidden keeps them.
    fn group_members(&self, group: &Group, query: &str) -> Vec<String> {
        let named = query.is_empty() || group.name.to_lowercase().contains(query);
        let mut members: Vec<String> = group
            .members
            .iter()
            .filter(|member| named || member.to_lowercase().contains(query))
            .cloned()
            .collect();
        if self.settings.hide_timeout && !members.is_empty() {
            let visible: Vec<String> = members
                .iter()
                .filter(|member| !self.hides_timeout(group, member))
                .cloned()
                .collect();
            if !visible.is_empty() {
                members = visible;
            }
        }
        match self.settings.group_sort.as_str() {
            "delay" => members.sort_by_key(|member| self.delay_sort_key(member)),
            "name" => members.sort_by(|a, b| natural_cmp(sort_name(a), sort_name(b))),
            _ => {}
        }
        members
    }

    /// Whether a timed-out node is hidden: only a time-out the list shows
    /// counts, and never the one in use, a group, or a built-in.
    fn hides_timeout(&self, group: &Group, member: &str) -> bool {
        if self.node_delay(member) != Some(0) {
            return false;
        }
        if group.now.as_deref() == Some(member) {
            return false;
        }
        let Some(info) = self.proxies.get(member) else {
            return false;
        };
        !is_group(info) && !unprobeable_kind(&info.kind)
    }

    /// The sort key of a member for "按延迟": answered nodes by latency,
    /// then timed-out ones, then untested ones. A node's last known delay
    /// counts, whether this session tested it or the kernel recorded it.
    fn delay_sort_key(&self, member: &str) -> (u8, u32) {
        match self.node_delay(member) {
            Some(ms) if ms > 0 => (0, ms),
            Some(_) => (1, 0),
            None => (2, 0),
        }
    }

    fn groups_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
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

        // 排序与筛选。
        let menu = MaterialMenu::new("group-options-menu")
            .group(
                MenuGroup::new()
                    .label("排序")
                    .items(vec![
                        self.sort_item("默认顺序", "default", cx),
                        self.sort_item("按延迟", "delay", cx),
                        self.sort_item("按名称", "name", cx),
                    ]),
            )
            .group(
                MenuGroup::new()
                    .label("筛选")
                    .items(vec![self.hide_timeout_item(cx)]),
            );
        let trigger = material_button("group-options", ButtonVariant::Outlined)
            .button_size(ButtonSize::Small)
            .icon(icon("tune", 18., ColorRole::ON_SURFACE_VARIANT))
            .label("选项")
            .child(
                div().flex_none().ml(rem(2.)).child(
                    symbol("arrow_drop_down", false)
                        .size(rem(20.))
                        .color(color(ColorRole::ON_SURFACE_VARIANT)),
                ),
            );
        let options = MenuPopup::new("group-options-popup", trigger, menu)
            .open(self.group_options_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.group_options_open = *open;
                cx.notify();
            }));
        actions.push(options.into_any_element());

        let running = self.kernel_running;
        let busy = self.group_test_busy();
        actions.push(
            material_button("test-all-groups", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(icon("bolt", 18., ColorRole::PRIMARY))
                .label("全部测速")
                .loading(busy, "测速中")
                .disabled(!running || busy)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.test_all_groups(cx);
                }))
                .into_any_element(),
        );
        actions
    }

    fn sort_item(
        &self,
        label: &'static str,
        value: &'static str,
        cx: &mut Context<Self>,
    ) -> MaterialMenuItem {
        let selected = self.settings.group_sort == value;
        let view = cx.weak_entity();
        let mut item = MaterialMenuItem::new(label).selected(selected);
        if selected {
            item = item.trailing(symbol("check", false));
        }
        item.on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_options_open = false;
                if this.settings.group_sort != value {
                    this.settings.group_sort = value.to_string();
                    this.persist_settings();
                }
                cx.notify();
            });
        })
    }

    fn hide_timeout_item(&self, cx: &mut Context<Self>) -> MaterialMenuItem {
        let checked = self.settings.hide_timeout;
        let view = cx.weak_entity();
        let mut item = MaterialMenuItem::new("隐藏超时代理")
            .leading(symbol("visibility_off", false))
            .selected(checked);
        if checked {
            item = item.trailing(symbol("check", false));
        }
        item.on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_options_open = false;
                this.settings.hide_timeout = !checked;
                this.persist_settings();
                cx.notify();
            });
        })
    }

    fn groups_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut items: Vec<AnyElement> = vec![
            lede("选择代理组的节点，查看当前线路并测试延迟；点击节点右侧的闪电可单独测速。")
                .into_any_element(),
        ];
        if let Some(message) = &self.kernel_message {
            items.push(
                notice_banner("groups-kernel-message", NoticeKind::Danger, message.clone())
                    .into_any_element(),
            );
        }
        if !self.kernel_running {
            items.push(
                empty(
                    "hub",
                    "代理组尚未加载",
                    "启动内核后，订阅中的代理组与节点会显示在这里。",
                )
                .into_any_element(),
            );
            return items;
        }
        if !self.proxies_loaded {
            items.push(
                empty(
                    "progress_activity",
                    "正在加载代理组",
                    "正在向内核读取代理组与节点。",
                )
                .into_any_element(),
            );
            return items;
        }
        let groups = self.proxy_groups();
        if groups.is_empty() {
            items.push(
                empty(
                    "search_off",
                    "没有可用的代理组",
                    "当前订阅没有代理组。在「订阅」页导入一个，或改用全局、直连模式。",
                )
                .into_any_element(),
            );
            return items;
        }

        let query = self.proxies_query.read(cx).value().to_lowercase();
        let show_bar = self.wide(760.);
        let mut shown = 0;
        for (gi, group) in groups.iter().enumerate() {
            // A group is shown by its name, whole; else by the nodes of its
            // own that match.
            let named = query.is_empty() || group.name.to_lowercase().contains(&query);
            let members = self.group_members(group, &query);
            if members.is_empty() && !named {
                continue;
            }
            shown += 1;
            self.push_group(&mut items, gi, group, &members, show_bar, cx);
        }
        if shown == 0 {
            items.push(
                empty(
                    "search_off",
                    "没有匹配的节点",
                    "换个关键词，或清除搜索。",
                )
                .into_any_element(),
            );
        }
        items
    }

    /// Adds a group's header and, when expanded, its node rows to the page's
    /// direct children, so each row can be scrolled to by index.
    fn push_group(
        &self,
        items: &mut Vec<AnyElement>,
        gi: usize,
        group: &Group,
        members: &[String],
        show_bar: bool,
        cx: &mut Context<Self>,
    ) {
        let collapsed = self.collapsed_groups.contains(&group.name);
        let header_index = items.len();
        let target = group
            .pinned()
            .map(str::to_owned)
            .or_else(|| group.now.clone());
        let locate_row = if collapsed {
            None
        } else {
            target
                .as_ref()
                .and_then(|target| members.iter().position(|member| member == target))
        };
        // The scrollbar overlay is the scroll area's first child, so an item's
        // index in `items` sits one place later among the scroll area's
        // children.
        let locate_index = locate_row.map(|row| header_index + 1 + row + 1);
        items.push(
            self.group_header(gi, group, collapsed, locate_index, cx)
                .into_any_element(),
        );
        if collapsed {
            return;
        }
        if members.is_empty() {
            items.push(self.empty_group_row().into_any_element());
            return;
        }
        // Bars compare the listed nodes, on a scale of at least 200 ms.
        let slowest = members
            .iter()
            .filter_map(|member| self.node_delay(member))
            .max()
            .unwrap_or(0)
            .max(200);
        let count = members.len();
        for (ni, member) in members.iter().enumerate() {
            let last = ni + 1 == count;
            items.push(
                self.node_row(gi, member, group, slowest, show_bar, last, cx)
                    .into_any_element(),
            );
        }
    }

    /// A group's header: its kind icon, name and current pick, with the
    /// locate, test and fold controls at its end.
    fn group_header(
        &self,
        gi: usize,
        group: &Group,
        collapsed: bool,
        locate_index: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let testing = self.testing.contains(&group.name);
        let area_name = group.name.clone();
        let area_toggle = cx.listener(move |this: &mut Myhomo, _: &ClickEvent, _, cx| {
            this.toggle_group(&area_name, cx);
        });
        let button_name = group.name.clone();
        let button_toggle = cx.listener(move |this: &mut Myhomo, _: &ClickEvent, _, cx| {
            this.toggle_group(&button_name, cx);
        });
        let (icon_name, tint) = group_look(&group.kind);
        let mut row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(rem(8.))
            .pl(rem(16.))
            .pr(rem(8.))
            .py(rem(10.))
            .min_h(rem(72.))
            .bg(color(card_role()))
            .rounded_tl(LIST_SEGMENT_RADIUS)
            .rounded_tr(LIST_SEGMENT_RADIUS);
        if collapsed {
            row = row
                .rounded_bl(LIST_SEGMENT_RADIUS)
                .rounded_br(LIST_SEGMENT_RADIUS);
        }
        row = row.child(
            div()
                .id(("group-toggle-area", gi))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(rem(16.))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(format!("{} 代理组", group.name))
                .aria_expanded(!collapsed)
                .on_click(area_toggle)
                .child(tinted_icon(symbol(icon_name, false), tint, rem(40.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(rem(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(rem(8.))
                                .child(
                                    name_line(
                                        TypeRole::TitleMedium,
                                        ColorRole::ON_SURFACE,
                                        group.name.clone(),
                                    )
                                    .min_w_0(),
                                )
                                .child(pill(
                                    group_kind_label(&group.kind),
                                    ColorRole::SECONDARY_CONTAINER,
                                    ColorRole::ON_SECONDARY_CONTAINER,
                                )),
                        )
                        .child(line(
                            TypeRole::BodyMedium,
                            ColorRole::ON_SURFACE_VARIANT,
                            group_summary(group),
                        )),
                ),
        );
        if let Some(index) = locate_index {
            row = row.child(
                MaterialTooltip::plain(("locate-tip", gi), "定位到当前节点")
                    .trigger(
                        IconButton::new(
                            ("locate-node", gi),
                            symbol("my_location", false),
                            "定位到当前节点",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.scrolls.groups.scroll_to_item(index);
                            cx.notify();
                        })),
                    )
                    .into_any_element(),
            );
        }
        let test_name = group.name.clone();
        row.child(
            material_button(("delay-btn", gi), ButtonVariant::Outlined)
                .button_size(ButtonSize::Small)
                .icon(icon("network_ping", 18., ColorRole::PRIMARY))
                .loading(testing, "测速中…")
                .label("测速")
                .on_click(click_action(cx, move |this| {
                    this.test_group_delay(test_name.clone())
                })),
        )
        .child(
            IconButton::new(
                ("group-toggle", gi),
                symbol(
                    if collapsed {
                        "chevron_right"
                    } else {
                        "expand_more"
                    },
                    false,
                ),
                if collapsed {
                    "展开代理组"
                } else {
                    "折叠代理组"
                },
            )
            .on_click(button_toggle),
        )
    }

    fn empty_group_row(&self) -> Div {
        div()
            .w_full()
            .flex()
            .items_center()
            .px(rem(16.))
            .py(rem(16.))
            .min_h(rem(56.))
            .border_t_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .bg(color(card_role()))
            .rounded_bl(LIST_SEGMENT_RADIUS)
            .rounded_br(LIST_SEGMENT_RADIUS)
            .child(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                "这个组没有节点。",
            ))
    }

    /// A node of a group: pick it, read its protocol and latency, or test it
    /// alone with the bolt at its end.
    #[allow(clippy::too_many_arguments)]
    fn node_row(
        &self,
        gi: usize,
        member: &str,
        group: &Group,
        slowest: u32,
        show_bar: bool,
        last: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let info = self.proxies.get(member);
        let selected = group.now.as_deref() == Some(member);
        let pinned = group.pinned() == Some(member);
        let flexible = group.flexible();
        let delay = self.node_delay(member);
        let leaf = self.resolve_leaf(member);
        let testing_node = self.testing_nodes.contains(&leaf);
        let probeable = !testing_node
            && info.is_some_and(|info| !is_group(info) && !unprobeable_kind(&info.kind));
        let key = format!("{gi}-{member}");

        let indicator: AnyElement = if pinned {
            symbol("push_pin", true)
                .size(rem(20.))
                .color(color(ColorRole::PRIMARY))
                .into_any_element()
        } else if selected {
            symbol("check_circle", true)
                .size(rem(20.))
                .color(color(ColorRole::PRIMARY))
                .into_any_element()
        } else if flexible {
            symbol("radio_button_unchecked", false)
                .size(rem(20.))
                .color(color(ColorRole::OUTLINE))
                .into_any_element()
        } else {
            div().size(rem(20.)).into_any_element()
        };

        let latency_slot: AnyElement = if testing_node {
            let width = LATENCY_TEXT
                + if show_bar {
                    LATENCY_GAP + LATENCY_BAR
                } else {
                    0.
                };
            div()
                .w(rem(width))
                .flex_none()
                .flex()
                .items_center()
                .child(icon_spinner(
                    (ElementId::from("node-delay-spin"), key.clone()),
                    format!("正在测试 {member}"),
                    rem(18.),
                    cx,
                ))
                .into_any_element()
        } else {
            latency(delay, slowest, show_bar).into_any_element()
        };

        let test_button: Option<AnyElement> = probeable.then(|| {
            let group_name = group.name.clone();
            let member_name = member.to_string();
            MaterialTooltip::plain(
                (ElementId::from("node-delay-tip"), key.clone()),
                "测试此节点延迟",
            )
            .trigger(
                IconButton::new(
                    (ElementId::from("node-delay"), key.clone()),
                    symbol("bolt", false),
                    format!("测试 {member} 延迟"),
                )
                .button_size(ButtonSize::Small)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.test_node_delay(&group_name, &member_name);
                    cx.notify();
                })),
            )
            .into_any_element()
        });

        let badge: Option<AnyElement> = if pinned {
            Some(
                pill(
                    "首选",
                    ColorRole::TERTIARY_CONTAINER,
                    ColorRole::ON_TERTIARY_CONTAINER,
                )
                .into_any_element(),
            )
        } else if selected {
            Some(pill("使用中", ColorRole::PRIMARY, ColorRole::ON_PRIMARY).into_any_element())
        } else {
            None
        };

        let base = if selected {
            color(ColorRole::SECONDARY_CONTAINER)
        } else {
            color(card_role())
        };
        let hover = state::hovered(base, color(ColorRole::ON_SURFACE));
        let group_name = group.name.clone();
        let member_name = member.to_string();
        let mut row = div()
            .id((ElementId::from("node-row"), key))
            .w_full()
            .flex()
            .items_center()
            .gap(rem(12.))
            .px(rem(16.))
            .py(rem(10.))
            .min_h(rem(60.))
            .border_t_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .bg(base)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!(
                "{member}，{}",
                if pinned {
                    "首选"
                } else if selected {
                    "使用中"
                } else {
                    "未使用"
                }
            ))
            .aria_selected(selected)
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.select_proxy(group_name.clone(), member_name.clone(), cx);
            }))
            .child(
                div()
                    .flex_none()
                    .w(rem(24.))
                    .flex()
                    .justify_center()
                    .child(indicator),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(rem(2.))
                    .child(name_line(
                        TypeRole::BodyLarge,
                        ColorRole::ON_SURFACE,
                        member.to_string(),
                    ))
                    .child(line(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        member_kind_label(info),
                    )),
            )
            .child(latency_slot);
        if let Some(button) = test_button {
            row = row.child(button);
        }
        if let Some(badge) = badge {
            row = row.child(badge);
        }
        if last {
            row = row
                .rounded_bl(LIST_SEGMENT_RADIUS)
                .rounded_br(LIST_SEGMENT_RADIUS);
        }
        row
    }
}
