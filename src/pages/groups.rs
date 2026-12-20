use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;
use gpui_kit_material::tokens::state;

use crate::app::{Myhomo, is_group, unprobeable_kind};
use crate::backend::api::ProxyInfo;
use crate::ui::*;

/// Narrowest node card before the grid drops a column, the gap between cards
/// and between grid rows, and the horizontal padding inside a group card.
const NODE_CARD_MIN: f32 = 200.;
const NODE_GAP: f32 = 16.;
const NODE_PANEL_PAD: f32 = 16.;
const NODE_PANEL_RADIUS: f32 = 20.;
/// How far one click of the tab strip's arrows scrolls horizontally.
const TAB_SCROLL_STEP: f32 = 240.;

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

/// A group member's type, in the short English terms cards show: Auto,
/// Select, Fallback and so on.
fn group_type_label(kind: &str) -> &'static str {
    match kind {
        "Selector" => "Select",
        "URLTest" => "Auto",
        "Smart" => "Smart",
        "Fallback" => "Fallback",
        "LoadBalance" => "LoadBalance",
        "Relay" => "Relay",
        _ => "Group",
    }
}

/// A member's kind: a node's protocol, or the kind of group it is.
fn member_kind_label(info: Option<&ProxyInfo>) -> String {
    match info {
        Some(info) if is_group(info) => group_type_label(&info.kind).into(),
        Some(info) => node_type_label(&info.kind),
        None => "节点".into(),
    }
}

/// A group's second line: its type and current choice, in the same short
/// English terms the node cards use. Its latency follows this and the group
/// size closes the line.
fn group_summary(group: &Group) -> String {
    let label = group_type_label(&group.kind);
    match group.pinned().or(group.now.as_deref()) {
        Some(name) => format!("{label}: {name}"),
        None if group.kind == "LoadBalance" => label.to_string(),
        None => format!("{label}: —"),
    }
}

impl Myhomo {
    pub(crate) fn page_groups(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let actions = self.groups_actions(cx);
        let header = page_header(
            "代理组",
            is_scrolled(&self.scrolls.groups),
            actions,
        );
        if self.settings.group_view == "tab" {
            let content: AnyElement = match self.groups_status_items(cx) {
                Err(status) => {
                    let mut items = Vec::new();
                    if let Some(notice) = self.kernel_notice_item() {
                        items.push(notice);
                    }
                    items.extend(status);
                    page_body_items(&self.scrolls.groups, items).into_any_element()
                }
                Ok(groups) => self.groups_tab_view(groups, cx).into_any_element(),
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(content)
                .into_any_element();
        }
        let items = self.groups_items(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(page_body_items(&self.scrolls.groups, items))
            .into_any_element()
    }

    /// The proxy groups in the subscription's order, those it does not list
    /// by name after them.
    pub(crate) fn proxy_groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = self
            .proxies
            .values()
            .filter(|p| {
                is_group(p)
                    // GLOBAL 是内核的全局选择组，常驻显示，不受 hidden 与
                    // “显示隐藏代理组”开关影响。
                    && (p.name.eq_ignore_ascii_case("GLOBAL")
                        || self.settings.show_hidden_groups
                        || !p.hidden)
            })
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

    /// A node's last measured latency: the leaf's latest entry in the
    /// kernel's history (this session's tests write there at once); a leaf
    /// the kernel does not list falls back to the local record.
    fn node_delay(&self, member: &str) -> Option<u32> {
        let leaf = self.resolve_leaf(member);
        self.proxies
            .get(&leaf)
            .and_then(|info| info.history.last())
            .map(|h| h.delay)
            .or_else(|| self.delays.get(&leaf).copied())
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
                .child(input_context_menu(
                    "input-menu-proxy-search",
                    self.proxies_query.clone(),
                    field,
                ))
                .into_any_element(),
        );

        // 显示形式、排序与筛选。
        let menu = MaterialMenu::new("group-options-menu")
            .group(
                MenuGroup::new()
                    .label("显示形式")
                    .items(vec![
                        self.view_item("列表", "list", cx),
                        self.view_item("分页", "tab", cx),
                    ]),
            )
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
                    .items(vec![
                        self.hide_timeout_item(cx),
                        self.show_hidden_groups_item(cx),
                    ]),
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
            busy_button(
                "test-all-groups",
                ButtonVariant::Tonal,
                icon("bolt", 18., ColorRole::PRIMARY),
                "全部测速",
                busy,
                cx,
            )
            .disabled(!running || busy)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.test_all_groups(cx);
            }))
                .into_any_element(),
        );
        actions
    }

    fn view_item(
        &self,
        label: &'static str,
        value: &'static str,
        cx: &mut Context<Self>,
    ) -> MaterialMenuItem {
        let selected = self.settings.group_view == value;
        let view = cx.weak_entity();
        let mut item = MaterialMenuItem::new(label).selected(selected);
        if selected {
            item = item.trailing(symbol("check", false));
        }
        item.on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_options_open = false;
                if this.settings.group_view != value {
                    this.settings.group_view = value.to_string();
                    this.persist_settings();
                    this.scrolls.groups.scroll_to_item(0);
                }
                cx.notify();
            });
        })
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

    fn show_hidden_groups_item(&self, cx: &mut Context<Self>) -> MaterialMenuItem {
        let checked = self.settings.show_hidden_groups;
        let view = cx.weak_entity();
        let mut item = MaterialMenuItem::new("显示隐藏代理组")
            .leading(symbol("visibility", false))
            .selected(checked);
        if checked {
            item = item.trailing(symbol("check", false));
        }
        item.on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_options_open = false;
                this.settings.show_hidden_groups = !checked;
                this.persist_settings();
                cx.notify();
            });
        })
    }

    fn kernel_notice_item(&self) -> Option<AnyElement> {
        self.kernel_message.as_ref().map(|message| {
            div()
                .w_full()
                .pt(rem(16.))
                .child(notice_banner(
                    "groups-kernel-message",
                    NoticeKind::Danger,
                    message.clone(),
                ))
                .into_any_element()
        })
    }

    fn status_empty_item(
        icon: &'static str,
        title: &'static str,
        body: &'static str,
    ) -> AnyElement {
        div()
            .w_full()
            .pt(rem(16.))
            .child(empty(icon, title, body))
            .into_any_element()
    }

    /// Why no groups can be shown (kernel off, still loading, no groups, or
    /// nothing matching the search), or `Ok` with all groups when ready.
    fn groups_status_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Result<Vec<Group>, Vec<AnyElement>> {
        if !self.kernel_running {
            return Err(vec![Self::status_empty_item(
                "hub",
                "代理组尚未加载",
                "启动内核后，订阅中的代理组与节点会显示在这里。",
            )]);
        }
        if !self.proxies_loaded {
            return Err(vec![Self::status_empty_item(
                "progress_activity",
                "正在加载代理组",
                "正在向内核读取代理组与节点。",
            )]);
        }
        let groups = self.proxy_groups();
        if groups.is_empty() {
            return Err(vec![Self::status_empty_item(
                "search_off",
                "没有可用的代理组",
                "当前订阅没有代理组。在「订阅」页导入一个，或改用全局、直连模式。",
            )]);
        }
        let query = self.proxies_query.read(cx).value().to_lowercase();
        let any_visible = groups.iter().any(|group| {
            let named = query.is_empty() || group.name.to_lowercase().contains(&query);
            named || !self.group_members(group, &query).is_empty()
        });
        if !any_visible {
            return Err(vec![Self::status_empty_item(
                "search_off",
                "没有匹配的节点",
                "换个关键词，或清除搜索。",
            )]);
        }
        Ok(groups)
    }

    fn groups_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut items: Vec<AnyElement> = vec![
            div()
                .w_full()
                .pt(rem(16.))
                .child(lede(
                    "点击节点卡片选择线路；卡片右下角的闪电可单独测速，组头的闪电可测试整个代理组。",
                ))
                .into_any_element(),
        ];
        if let Some(notice) = self.kernel_notice_item() {
            items.push(notice);
        }
        let groups = match self.groups_status_items(cx) {
            Ok(groups) => groups,
            Err(status) => {
                items.extend(status);
                return items;
            }
        };
        let query = self.proxies_query.read(cx).value().to_lowercase();
        let columns = self.node_columns(2. * NODE_PANEL_PAD);
        for (gi, group) in groups.iter().enumerate() {
            // A group is shown by its name, whole; else by the nodes of its
            // own that match.
            let named = query.is_empty() || group.name.to_lowercase().contains(&query);
            let members = self.group_members(group, &query);
            if members.is_empty() && !named {
                continue;
            }
            self.push_group(&mut items, gi, group, &members, columns, cx);
        }
        items
    }

    /// The paged form of the proxy groups page, after FlClash's tab view:
    /// group chips stay above the scroll area and the selected group's cards
    /// fill the page in the same responsive grid.
    fn groups_tab_view(&mut self, groups: Vec<Group>, cx: &mut Context<Self>) -> Div {
        let query = self.proxies_query.read(cx).value().to_lowercase();
        let visible: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| {
                let named = query.is_empty() || group.name.to_lowercase().contains(&query);
                named || !self.group_members(group, &query).is_empty()
            })
            .map(|(gi, _)| gi)
            .collect();
        if !visible.iter().any(|&gi| groups[gi].name == self.groups_tab) {
            if let Some(&gi) = visible.first() {
                self.groups_tab = groups[gi].name.clone();
            }
        }
        let Some(selected) = visible
            .iter()
            .copied()
            .find(|&gi| groups[gi].name == self.groups_tab)
        else {
            return div().flex_1().min_h_0();
        };
        let group = &groups[selected];
        let members = self.group_members(group, &query);
        let columns = self.node_columns(0.);
        let target = group
            .pinned()
            .map(str::to_owned)
            .or_else(|| group.now.clone());
        let locate_index = target
            .as_ref()
            .and_then(|target| members.iter().position(|member| member == target))
            .map(|row| row / columns);

        // One line of group tabs that scrolls horizontally (the vertical
        // wheel over it turns into horizontal scrolling in GPUI).
        let mut chips = div()
            .id("group-tabs")
            .flex_1()
            .min_w_0()
            .h(rem(40.))
            .flex()
            .items_center()
            .gap(rem(8.))
            .overflow_x_scroll()
            .track_scroll(&self.scrolls.groups_tabs);
        for &gi in &visible {
            let name = groups[gi].name.clone();
            let is_selected = gi == selected;
            let bg = if is_selected {
                color(ColorRole::PRIMARY)
            } else {
                color(ColorRole::SURFACE_CONTAINER_HIGH)
            };
            let ink = if is_selected {
                ColorRole::ON_PRIMARY
            } else {
                ColorRole::ON_SURFACE_VARIANT
            };
            let hover = state::hovered(
                bg,
                color(if is_selected {
                    ColorRole::ON_PRIMARY
                } else {
                    ColorRole::ON_SURFACE
                }),
            );
            let click_name = name.clone();
            chips = chips.child(
                div()
                    .id(("group-tab", gi))
                    .flex_none()
                    .h(rem(40.))
                    .px(rem(16.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .bg(bg)
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(format!("{name} 代理组"))
                    .aria_selected(is_selected)
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if this.groups_tab != click_name {
                            this.groups_tab = click_name.clone();
                            this.scrolls.groups.scroll_to_item(0);
                            cx.notify();
                        }
                    }))
                    .child(name_line(TypeRole::LabelLarge, ink, name)),
            );
        }

        let mut tab_actions = div().flex_none().flex().items_center().gap(rem(4.));
        if let Some(index) = locate_index {
            tab_actions = tab_actions.child(
                MaterialTooltip::plain(("tab-locate-tip", selected), "定位到当前节点")
                    .trigger(
                        IconButton::new(
                            ("tab-locate", selected),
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
        let testing = self.testing.contains(&group.name);
        let test_name = group.name.clone();
        let test_control: AnyElement = if testing {
            div()
                .size(rem(40.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_spinner(
                    ("tab-delay-spin", selected),
                    "测速中",
                    rem(18.),
                    cx,
                ))
                .into_any_element()
        } else {
            MaterialTooltip::plain(("tab-delay-tip", selected), "测试此代理组延迟")
                .trigger(
                    IconButton::new(
                        ("tab-delay-btn", selected),
                        symbol("bolt", false),
                        "测试此代理组延迟",
                    )
                    .button_size(ButtonSize::Small)
                    .on_click(click_action(cx, move |this| {
                        this.test_group_delay(test_name.clone())
                    })),
                )
                .into_any_element()
        };
        tab_actions = tab_actions.child(test_control);

        let tabs = div()
            .w_full()
            .flex()
            .items_start()
            .gap(rem(8.))
            .px(rem(PAGE_PAD))
            .pt(rem(16.))
            .child(
                MaterialTooltip::plain("group-tabs-left-tip", "向左滚动分组")
                    .trigger(
                        IconButton::new(
                            "group-tabs-left",
                            symbol("chevron_left", false),
                            "向左滚动分组",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.scroll_group_tabs(TAB_SCROLL_STEP, cx);
                        })),
                    )
                    .into_any_element(),
            )
            .child(chips)
            .child(
                MaterialTooltip::plain("group-tabs-right-tip", "向右滚动分组")
                    .trigger(
                        IconButton::new(
                            "group-tabs-right",
                            symbol("chevron_right", false),
                            "向右滚动分组",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.scroll_group_tabs(-TAB_SCROLL_STEP, cx);
                        })),
                    )
                    .into_any_element(),
            )
            .child(tab_actions);

        let mut items: Vec<AnyElement> = Vec::new();
        if members.is_empty() {
            items.push(
                div()
                    .w_full()
                    .pt(rem(16.))
                    .child(
                        div()
                            .w_full()
                            .px(rem(NODE_PANEL_PAD))
                            .py(rem(NODE_PANEL_PAD))
                            .rounded(rem(NODE_PANEL_RADIUS))
                            .border_1()
                            .border_color(color(ColorRole::OUTLINE_VARIANT))
                            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                            .child(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                "这个组没有节点。",
                            )),
                    )
                    .into_any_element(),
            );
        } else {
            for row_members in members.chunks(columns) {
                let mut row = div().w_full().flex().items_stretch().gap(rem(NODE_GAP));
                for member in row_members {
                    row = row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.node_card(selected, member, group, cx)),
                    );
                }
                for _ in row_members.len()..columns {
                    row = row.child(div().flex_1().min_w_0());
                }
                items.push(div().w_full().pt(rem(16.)).child(row).into_any_element());
            }
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tabs)
            .child(page_body_items(&self.scrolls.groups, items))
    }

    /// Scrolls the paged view's tab strip horizontally, for its arrow buttons.
    fn scroll_group_tabs(&mut self, delta: f32, cx: &mut Context<Self>) {
        let handle = &self.scrolls.groups_tabs;
        let offset = handle.offset().x;
        let max = handle.max_offset().x;
        let next = (offset + px(delta)).clamp(-max, px(0.));
        handle.set_offset(Point::new(next, px(0.)));
        cx.notify();
    }

    /// How many node cards fit in one grid row, after `extra_inset` is taken
    /// from the page width. Like FlClash's views, the grid reflows with the
    /// available width around a minimum card width.
    fn node_columns(&self, extra_inset: f32) -> usize {
        let available = (self.width - 2. * PAGE_PAD - extra_inset).max(0.);
        let fit = ((available + NODE_GAP) / (NODE_CARD_MIN + NODE_GAP)).floor() as usize;
        fit.clamp(1, 5)
    }

    /// Adds a group's header and, when expanded, its grid rows of node cards
    /// to the page's direct children, so each row can be scrolled to by index.
    fn push_group(
        &self,
        items: &mut Vec<AnyElement>,
        gi: usize,
        group: &Group,
        members: &[String],
        columns: usize,
        cx: &mut Context<Self>,
    ) {
        let collapsed = !self.expanded_groups.contains(&group.name);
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
        // Items are the scroll area's direct children in order: the header,
        // then one item per grid row of cards.
        let locate_index = locate_row.map(|row| header_index + 1 + row / columns);
        items.push(
            div()
                .w_full()
                .pt(rem(16.))
                .child(self.group_header(gi, group, collapsed, locate_index, cx))
                .into_any_element(),
        );
        if collapsed {
            return;
        }
        if members.is_empty() {
            items.push(
                div()
                    .w_full()
                    .px(rem(NODE_PANEL_PAD))
                    .py(rem(NODE_PANEL_PAD))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .rounded_b(rem(NODE_PANEL_RADIUS))
                    .child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        "这个组没有节点。",
                    ))
                    .into_any_element(),
            );
            return;
        }
        // The group is one card that unfolds downward: the header is its top
        // strip and, when expanded, each grid row is a body strip sharing the
        // same fill and side borders. Rows stay direct scroll items so locate
        // can target one, and only the last row rounds and closes the bottom.
        let chunks: Vec<&[String]> = members.chunks(columns).collect();
        let row_count = chunks.len();
        for (row_idx, row_members) in chunks.into_iter().enumerate() {
            let first = row_idx == 0;
            let last = row_idx + 1 == row_count;
            let mut row = div().w_full().flex().items_stretch().gap(rem(NODE_GAP));
            for member in row_members {
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.node_card(gi, member, group, cx)),
                );
            }
            for _ in row_members.len()..columns {
                row = row.child(div().flex_1().min_w_0());
            }
            let mut strip = div()
                .w_full()
                .px(rem(NODE_PANEL_PAD))
                .pt(rem(if first { NODE_PANEL_PAD } else { NODE_GAP }))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .border_l_1()
                .border_r_1()
                .child(row);
            if last {
                strip = strip
                    .pb(rem(NODE_PANEL_PAD))
                    .rounded_b(rem(NODE_PANEL_RADIUS))
                    .border_b_1();
            }
            items.push(strip.into_any_element());
        }
    }

    /// A group's card header: its kind icon, name and current pick, with the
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
        let mut controls = div().flex().items_center().gap(rem(4.));
        if let Some(index) = locate_index {
            controls = controls.child(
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
        let test_control: AnyElement = if testing {
            div()
                .size(rem(40.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_spinner(
                    ("delay-spin", gi),
                    "测速中",
                    rem(18.),
                    cx,
                ))
                .into_any_element()
        } else {
            MaterialTooltip::plain(("delay-tip", gi), "测试此代理组延迟")
                .trigger(
                    IconButton::new(
                        ("delay-btn", gi),
                        symbol("bolt", false),
                        "测试此代理组延迟",
                    )
                    .button_size(ButtonSize::Small)
                    .on_click(click_action(cx, move |this| {
                        this.test_group_delay(test_name.clone())
                    })),
                )
                .into_any_element()
        };
        controls = controls
            .child(test_control)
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
                .button_size(ButtonSize::Small)
                .on_click(button_toggle),
            );

        let mut header = div()
            .w_full()
            .flex()
            .items_center()
            .gap(rem(8.))
            .pl(rem(NODE_PANEL_PAD))
            .pr(rem(8.))
            .py(rem(10.))
            .min_h(rem(76.))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .border_t_1()
            .border_l_1()
            .border_r_1()
            .child(
                div()
                    .id(("group-toggle-area", gi))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(rem(12.))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(format!("{} 代理组", group.name))
                    .aria_expanded(!collapsed)
                    .on_click(area_toggle)
                    .child(tinted_icon(symbol(icon_name, true), tint, rem(40.)))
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
                                    .min_w_0()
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
                            .child({
                                let delay = group
                                    .pinned()
                                    .or(group.now.as_deref())
                                    .map(|target| self.node_delay(target));
                                let mut row = div()
                                    .flex()
                                    .items_center()
                                    .gap(rem(6.))
                                    .child(
                                        div().min_w_0().child(latin(line(
                                            TypeRole::BodySmall,
                                            ColorRole::ON_SURFACE_VARIANT,
                                            group_summary(group),
                                        ))),
                                    );
                                if let Some(delay) = delay {
                                    let ink = match delay {
                                        None => ColorRole::ON_SURFACE_VARIANT,
                                        Some(ms) => latency_role(Some(ms)),
                                    };
                                    row = row
                                        .child(
                                            text(TypeRole::BodySmall, ColorRole::OUTLINE, "·")
                                                .flex_none()
                                                .whitespace_nowrap(),
                                        )
                                        .child(
                                            latin(text(
                                                TypeRole::LabelMedium,
                                                ink,
                                                delay_text(delay),
                                            ))
                                            .flex_none()
                                            .whitespace_nowrap(),
                                        );
                                }
                                row
                                    .child(
                                        text(TypeRole::BodySmall, ColorRole::OUTLINE, "·")
                                            .flex_none()
                                            .whitespace_nowrap(),
                                    )
                                    .child(
                                        text(
                                            TypeRole::BodySmall,
                                            ColorRole::ON_SURFACE_VARIANT,
                                            format!("{} 个节点", group.members.len()),
                                        )
                                        .flex_none()
                                        .whitespace_nowrap(),
                                    )
                            }),
                    ),
            )
            .child(controls);
        if collapsed {
            header = header
                .rounded(rem(NODE_PANEL_RADIUS))
                .border_b_1();
        } else {
            header = header
                .rounded_t(rem(NODE_PANEL_RADIUS))
                .border_b_1();
        }
        header
    }

    /// A node's compact grid card, after FlClash's proxy card: the name (up
    /// to two lines) with its check or pin badge at the top right, and the
    /// protocol, latency and bolt test along the bottom.
    fn node_card(
        &self,
        gi: usize,
        member: &str,
        group: &Group,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let info = self.proxies.get(member);
        let selected = group.now.as_deref() == Some(member);
        let pinned = group.pinned() == Some(member);
        let delay = self.node_delay(member);
        let leaf = self.resolve_leaf(member);
        let testing_node = self.testing_nodes.contains(&leaf);
        // Group cards can be tested too (the kernel measures through the
        // group); only built-in unprobeable outbounds lack the bolt.
        let probeable = !testing_node
            && info.is_some_and(|info| is_group(info) || !unprobeable_kind(&info.kind));
        let key = format!("{gi}-{member}");

        let badge: Option<AnyElement> = if pinned {
            Some(
                symbol("push_pin", true)
                    .size(rem(18.))
                    .color(color(ColorRole::PRIMARY))
                    .into_any_element(),
            )
        } else if selected {
            Some(
                symbol("check_circle", true)
                    .size(rem(20.))
                    .color(color(ColorRole::PRIMARY))
                    .into_any_element(),
            )
        } else {
            None
        };

        let latency_slot: AnyElement = if testing_node {
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(rem(24.))
                .child(icon_spinner(
                    (ElementId::from("node-delay-spin"), key.clone()),
                    format!("正在测试 {member}"),
                    rem(18.),
                    cx,
                ))
                .into_any_element()
        } else {
            let ink = match delay {
                None => ColorRole::ON_SURFACE_VARIANT,
                Some(ms) => latency_role(Some(ms)),
            };
            latin(text(TypeRole::LabelMedium, ink, delay_text(delay)))
                .flex_none()
                .whitespace_nowrap()
                .into_any_element()
        };

        let test_button: Option<AnyElement> = probeable.then(|| {
            let view = cx.weak_entity();
            let group_name = group.name.clone();
            let member_name = member.to_string();
            let bolt = div()
                .id((ElementId::from("node-delay"), key.clone()))
                .size(rem(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(format!("测试 {member} 延迟"))
                .hover(|style| style.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
                .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                    cx.stop_propagation();
                    let _ = view.update(cx, |this, cx| {
                        this.test_node_delay(&group_name, &member_name);
                        cx.notify();
                    });
                })
                .child(
                    symbol("bolt", false)
                        .size(rem(20.))
                        .color(color(ColorRole::PRIMARY)),
                );
            // The button box is 28dp around a 20dp glyph, like the badge at
            // the top right. Let the box take 4dp of the card's padding so
            // the glyph's box lines up with the badge's and both share the
            // same centre line, while the round hit area stays 28dp.
            div()
                .flex_none()
                .mr(rem(-4.))
                .child(
                    MaterialTooltip::plain(
                        (ElementId::from("node-delay-tip"), key.clone()),
                        "测试此节点延迟",
                    )
                    .trigger(bolt),
                )
                .into_any_element()
        });

        let base = if selected {
            color(ColorRole::SECONDARY_CONTAINER)
        } else {
            color(ColorRole::SURFACE_CONTAINER_LOWEST)
        };
        let edge = if selected {
            color(ColorRole::SECONDARY)
        } else {
            color(ColorRole::OUTLINE_VARIANT)
        };
        let hover = state::hovered(base, color(ColorRole::ON_SURFACE));
        let group_name = group.name.clone();
        let member_name = member.to_string();
        div()
            .id((ElementId::from("node-card"), key))
            .w_full()
            .h(rem(104.))
            .flex()
            .flex_col()
            .justify_between()
            .gap(rem(8.))
            .px(rem(14.))
            .pt(rem(12.))
            // The 28dp test button centres its glyph 14dp above the row's
            // bottom, so a 8dp inset keeps its optical edge even with the
            // top row's padding; cards without the button keep 12dp.
            .pb(rem(if probeable { 8. } else { 12. }))
            .rounded(rem(16.))
            .border_1()
            .border_color(edge)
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
                    .flex()
                    .items_start()
                    .gap(rem(6.))
                    .child(
                        div().flex_1().min_w_0().child(
                            latin(text(TypeRole::TitleSmall, ColorRole::ON_SURFACE, member.to_string()))
                                .min_w_0()
                                .w_full()
                                .line_clamp(2),
                        ),
                    )
                    .when_some(badge, |row, badge| {
                        row.child(div().flex_none().mt(rem(1.)).child(badge))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(4.))
                    .child(
                        div().flex_1().min_w_0().child(line(
                            TypeRole::BodySmall,
                            ColorRole::ON_SURFACE_VARIANT,
                            member_kind_label(info),
                        )),
                    )
                    .child(latency_slot)
                    .when_some(test_button, |row, button| row.child(button)),
            )
    }
}
