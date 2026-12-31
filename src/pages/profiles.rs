use gpui_kit::component::input::{Editor, GutterStyle};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, ProfilesView, ProviderConfigView};
use crate::backend::api::{ProxyProvider, RuleProvider};
use crate::backend::config::editor_font_size_px;
use crate::backend::profile::{ProviderTraffic, SubscriptionTraffic};
use crate::domain::format::{bytes_text, thousands};
use crate::domain::time::{ago_text, expire_date_text, rfc3339_to_unix};
use crate::ui::*;

const TINTS: [Tint; 4] = [Tint::Blue, Tint::Teal, Tint::Purple, Tint::Green];

fn rule_provider_matches(provider: &RuleProvider, query: &str) -> bool {
    query.is_empty()
        || provider.name.to_lowercase().contains(query)
        || provider.behavior.to_lowercase().contains(query)
        || provider.format.to_lowercase().contains(query)
        || provider.vehicle_type.to_lowercase().contains(query)
}

fn provider_line(provider: &RuleProvider) -> String {
    let mut parts = vec![provider.behavior.clone()];
    match provider.format.as_str() {
        "YamlRule" => parts.push("YAML".into()),
        "TextRule" => parts.push("TEXT".into()),
        "MrsRule" => parts.push("MRS".into()),
        _ => {}
    }
    parts.push(format!("{} 条", thousands(provider.rule_count)));
    if provider.is_remote() {
        parts.push(match rfc3339_to_unix(&provider.updated_at) {
            Some(at) => format!("更新于 {}", ago_text(at)),
            None => "尚未更新".into(),
        });
    } else if provider.vehicle_type == "Inline" {
        parts.push("随配置内置".into());
    } else {
        parts.push("本地文件".into());
    }
    parts.join(" · ")
}

fn proxy_provider_line(provider: &ProxyProvider) -> String {
    let vehicle = match provider.vehicle_type.to_ascii_lowercase().as_str() {
        "http" => "远程".to_string(),
        "file" => "本地文件".to_string(),
        other => other.to_string(),
    };
    let mut parts = vec![format!("{vehicle} · {} 个节点", provider.proxies.len())];
    if let Some(at) = rfc3339_to_unix(&provider.updated_at) {
        parts.push(format!("更新于 {}", ago_text(at)));
    } else if provider.is_remote() {
        parts.push("尚未更新".into());
    }
    if !provider.test_url.trim().is_empty() {
        parts.push(format!("测速 {}", provider.test_url.trim()));
    }
    parts.join(" · ")
}

/// 主页同款流量块：进度条加「已用 / 总量 · 剩余 · 到期」统计行。
fn traffic_block(traffic: &SubscriptionTraffic, progress_id: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rem(6.))
        .w_full()
        .when(traffic.total > 0, |d| {
            d.child(
                LinearProgress::new(progress_id, "流量")
                    .value(Some(traffic.fraction()))
                    .into_any_element(),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(rem(16.))
                .gap_y(rem(2.))
                .when(traffic.total > 0, |d| {
                    d.child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE,
                        format!(
                            "已用 {} / 总量 {}",
                            bytes_text(traffic.used()),
                            bytes_text(traffic.total)
                        ),
                    ))
                    .child(text(
                        TypeRole::BodyMedium,
                        ColorRole::ON_SURFACE_VARIANT,
                        format!("剩余 {}", bytes_text(traffic.remaining())),
                    ))
                })
                .when(traffic.expire > 0, |d| {
                    d.child(
                        div()
                            .ml_auto()
                            .child(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE,
                                format!("到期时间 {}", expire_date_text(traffic.expire)),
                            )),
                    )
                }),
        )
}

fn provider_look(remote: bool) -> (&'static str, Tint) {
    if remote {
        ("cloud", Tint::Blue)
    } else {
        ("folder_open", Tint::Amber)
    }
}

impl Myhomo {
    fn yaml_editor_panel(
        &self,
        id: &'static str,
        state: Entity<gpui_kit::base::input::EditorState>,
        editable: bool,
        border: ColorRole,
        aria_label: &'static str,
    ) -> Div {
        let gutter_style = GutterStyle::default()
            .with_gap(rem(12.))
            .with_line_number_color(color(ColorRole::OUTLINE).into())
            .with_active_line_number_color(color(ColorRole::ON_SURFACE_VARIANT).into());
        let font_px = editor_font_size_px(&self.settings.editor_font_size);
        let editor = mono_style(Editor::new(&state))
            .appearance(false)
            .bordered(false)
            .readonly(!editable)
            .h(relative(1.))
            .text_size(rem(font_px))
            .line_height(rem((font_px * 1.55).ceil()))
            .text_color(color(ColorRole::ON_SURFACE))
            .gutter_style(gutter_style)
            .aria_label(aria_label);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .rounded(rem(16.))
            .border_1()
            .border_color(color(border))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .overflow_hidden()
            .child(
                editor_context_menu(id, state, editor, self.editor_menu_row.clone())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col(),
            )
    }

    pub(crate) fn page_profiles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.profiles_view.clone() {
            ProfilesView::List => self.profiles_list(cx),
            ProfilesView::Config(id) => self.profile_config_page(&id, cx),
            ProfilesView::Runtime => self.runtime_config_page(cx),
            ProfilesView::ProviderConfig(view) => self.provider_config_page(&view, cx),
        }
    }

    fn profiles_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.profiles_body(cx);
        let import = material_button("import-sub", ButtonVariant::Filled)
            .icon(icon("add", 18., ColorRole::ON_PRIMARY))
            .label("导入订阅")
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_import(window, cx)
            }));
        let local = material_button("import-local", ButtonVariant::Tonal)
            .icon(icon("folder_open", 18., ColorRole::PRIMARY))
            .label("导入本地配置")
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_local_import(window, cx)
            }));
        let runtime = MaterialTooltip::plain("runtime-config-entry-tip", "运行时配置").trigger(
            IconButton::new(
                "runtime-config-entry",
                symbol("article", false),
                "运行时配置",
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_runtime_config(window, cx);
            })),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "订阅",
                is_scrolled(&self.scrolls.profiles),
                vec![
                    import.into_any_element(),
                    local.into_any_element(),
                    runtime.into_any_element(),
                ],
            ))
            .child(page_body(&self.scrolls.profiles, body))
            .into_any_element()
    }

    fn profiles_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = Vec::new();
        if self.profiles.is_empty() {
            els.push(
                empty(
                    "cloud_download",
                    "还没有订阅或本地配置",
                    "无配置时内核以直连运行。",
                )
                .into_any_element(),
            );
        } else {
            let header: Vec<AnyElement> = vec![
                head("名称", Col::Rest(260.)).into_any_element(),
                head("更新时间", Col::Fixed(120.)).into_any_element(),
                cell(
                    Col::Fixed(124.),
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(line(
                            TypeRole::TitleSmall,
                            ColorRole::ON_SURFACE_VARIANT,
                            "状态",
                        )),
                )
                .into_any_element(),
                cell(Col::Fixed(184.), div()).into_any_element(),
            ];
            let rows = self
                .profiles
                .iter()
                .enumerate()
                .map(|(i, profile)| {
                    let selected =
                        self.settings.selected_profile.as_deref() == Some(profile.id.as_str());
                    let updating =
                        self.updating_profile.as_deref() == Some(profile.id.as_str());
                    let local = profile.is_local();
                    let kind_label = if local { "本地" } else { "远程" };
                    let name = cell(
                        Col::Rest(260.),
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(16.))
                            .child(tinted_icon(
                                symbol(if local { "folder_open" } else { "cloud_sync" }, true),
                                TINTS[i % TINTS.len()],
                                rem(40.),
                            ))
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
                                            .child(name_line(
                                                TypeRole::BodyLarge,
                                                ColorRole::ON_SURFACE,
                                                profile.name.clone(),
                                            ))
                                            .child(tag(kind_label)),
                                    )
                                    .child(text(
                                        TypeRole::BodyMedium,
                                        ColorRole::ON_SURFACE_VARIANT,
                                        if !local && profile.auto_update {
                                            format!(
                                                "{} · 每 {} 小时自动更新",
                                                profile.summary(),
                                                profile.auto_update_interval_hours.max(1)
                                            )
                                        } else {
                                            profile.summary()
                                        },
                                    ))
                                    .when(
                                        !local
                                            && (profile.traffic.total > 0
                                                || profile.traffic.expire > 0),
                                        |d| {
                                            d.child(traffic_block(
                                                &profile.traffic,
                                                format!("profile-progress-{i}"),
                                            ))
                                        },
                                    ),
                            ),
                    );
                    let updated = ago_text(profile.updated_at);
                    let state = cell(
                        Col::Fixed(124.),
                        div().flex().w_full().items_center().justify_center().child(if selected {
                            pill("使用中", ColorRole::PRIMARY, ColorRole::ON_PRIMARY)
                                .into_any_element()
                        } else {
                            material_button(("apply-profile", i), ButtonVariant::Tonal)
                                .button_size(ButtonSize::Small)
                                .label("应用")
                                .on_click(click_action(cx, move |this| this.apply_profile(i)))
                                .into_any_element()
                        }),
                    );
                    let profile_id = profile.id.clone();
                    let edit = IconButton::new(
                        ("edit-profile", i),
                        symbol("edit", false),
                        "查看与编辑配置",
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_profile_config(&profile_id, window, cx);
                    }));
                    let edit = MaterialTooltip::plain(("edit-profile-tip", i), "查看与编辑配置")
                        .trigger(edit);
                    let mut actions_row = div()
                        .flex()
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap(rem(4.))
                        .child(edit);
                    if !local {
                        let auto_id = profile.id.clone();
                        let auto = IconButton::new(
                            ("auto-update-profile", i),
                            symbol("timer", false),
                            "自动更新设置",
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_auto_update_dialog(&auto_id, window, cx);
                        }));
                        let auto = MaterialTooltip::plain(
                            ("auto-update-profile-tip", i),
                            if profile.auto_update {
                                "自动更新设置（已开启）"
                            } else {
                                "自动更新设置"
                            },
                        )
                        .trigger(auto);
                        actions_row = actions_row.child(auto);
                        let update = IconButton::new(
                            ("refresh-profile", i),
                            symbol("refresh", false),
                            "更新订阅",
                        )
                        .disabled(updating)
                        .on_click(click_action(cx, move |this| this.update_profile(i)));
                        let update = MaterialTooltip::plain(
                            ("refresh-profile-tip", i),
                            if updating { "正在更新…" } else { "更新订阅" },
                        )
                        .trigger(update);
                        actions_row = actions_row.child(update);
                    }
                    let delete_label = if local { "删除本地配置" } else { "删除订阅" };
                    let delete = IconButton::new(
                        ("delete-profile", i),
                        symbol("delete", false),
                        delete_label,
                    )
                    .tone(ButtonTone::Danger)
                    .on_click(click_action(cx, move |this| {
                        let next = this.profiles.get(i).cloned();
                        this.confirm_delete = next;
                    }));
                    let actions = cell(Col::Fixed(184.), actions_row.child(delete));
                    let tint =
                        selected.then(|| color(ColorRole::SECONDARY_CONTAINER).opacity(0.5));
                    table_row(
                        vec![
                            name.into_any_element(),
                            cell(
                                Col::Fixed(120.),
                                text(
                                    TypeRole::BodyMedium,
                                    ColorRole::ON_SURFACE_VARIANT,
                                    updated,
                                ),
                            )
                            .into_any_element(),
                            state.into_any_element(),
                            actions.into_any_element(),
                        ],
                        72.,
                        tint,
                        (i, self.profiles.len()),
                    )
                    .into_any_element()
                })
                .collect();
            els.push(table(header, rows).into_any_element());
        }

        if let Some(section) = self.proxy_providers_section(cx) {
            els.push(section);
        }
        els
    }

    #[allow(clippy::too_many_arguments)]
    fn subview_header(
        &self,
        title: impl Into<SharedString>,
        subtitle: Option<String>,
        scrolled: bool,
        back_tip: &'static str,
        back_disabled: bool,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let back = IconButton::new("profiles-sub-back", symbol("arrow_back", false), back_tip)
            .disabled(back_disabled)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.leave_profiles_subview(window, cx);
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(rem(8.))
            .pt(rem(24.))
            .px(rem(PAGE_PAD))
            .pb(rem(16.))
            .border_b_1()
            .border_color(if scrolled {
                color(ColorRole::OUTLINE_VARIANT)
            } else {
                gpui_kit::transparent_black().into()
            })
            .child(back)
            .child(
                div()
                    .flex_1()
                    .min_w(rem(96.))
                    .flex()
                    .flex_col()
                    .gap(rem(2.))
                    .child(text(
                        TypeRole::HeadlineSmall,
                        ColorRole::ON_SURFACE,
                        title.into(),
                    ))
                    .when_some(subtitle, |d, subtitle| {
                        d.child(line(
                            TypeRole::BodySmall,
                            ColorRole::ON_SURFACE_VARIANT,
                            subtitle,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(8.))
                    .children(actions),
            )
    }

    fn profile_config_page(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
            self.profiles_view = ProfilesView::List;
            return self.profiles_list(cx);
        };
        let local = profile.is_local();
        let editing = self.config_editing;
        let saving = self.config_saving;
        let kind_label = if local { "本地配置" } else { "远程订阅" };
        let subtitle = format!("{kind_label} · profiles/{}.yaml", profile.id);
        let back_tip = if editing {
            "取消编辑并返回查看"
        } else {
            "返回订阅"
        };
        let mut actions: Vec<AnyElement> = Vec::new();
        if editing {
            actions.push(
                material_button("profile-config-cancel", ButtonVariant::Text)
                    .label("取消")
                    .disabled(saving)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.cancel_edit_config(window, cx);
                    }))
                    .into_any_element(),
            );
            actions.push(
                busy_button(
                    "profile-config-save",
                    ButtonVariant::Filled,
                    icon("check", 18., ColorRole::ON_PRIMARY),
                    "保存",
                    saving,
                    cx,
                )
                .disabled(saving)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.save_config(cx);
                }))
                    .into_any_element(),
            );
        } else {
            actions.push(
                material_button("profile-config-edit", ButtonVariant::Tonal)
                    .icon(icon("edit", 18., ColorRole::PRIMARY))
                    .label("编辑")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.start_edit_config(window, cx);
                    }))
                    .into_any_element(),
            );
        }
        actions.push(if self.config_has_folds {
            material_button("profile-config-unfold-all", ButtonVariant::Text)
                .label("全部展开")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.fold_all_config(false, cx);
                }))
                .into_any_element()
        } else {
            material_button("profile-config-fold-all", ButtonVariant::Text)
                .label("全部折叠")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.fold_all_config(true, cx);
                }))
                .into_any_element()
        });
        let scrolled = false;
        let header =
            self.subview_header(profile.name.clone(), Some(subtitle), scrolled, back_tip, saving, actions, cx);
        let error = self.config_error.clone();
        let border_role = if editing && error.is_some() {
            ColorRole::ERROR
        } else if editing {
            ColorRole::PRIMARY
        } else {
            ColorRole::CARD_LINE
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .px(rem(PAGE_PAD))
            .pt(rem(16.))
            .pb(rem(PAGE_PAD))
            .gap(rem(12.))
            .when(!editing && !local, |d| {
                d.child(footnote("远程订阅下次更新会覆盖这里的修改。"))
            })
            .when_some(if editing { error } else { None }, |d, error| {
                d.child(notice_banner(
                    "profile-config-error",
                    NoticeKind::Danger,
                    error,
                ))
            })
            .child(self.yaml_editor_panel(
                "profile-config-editor",
                self.editor_text.clone(),
                editing,
                border_role,
                "配置文件内容（YAML）",
            ))
            .into_any_element();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(crate) fn rule_providers_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut els: Vec<AnyElement> = Vec::new();
        if self.rule_providers.is_empty() {
            els.push(footnote("当前配置没有规则提供者（rule-providers）。").into_any_element());
        } else {
            let query = self
                .rule_providers_query
                .read(cx)
                .value()
                .to_lowercase();
            let filtered: Vec<(usize, &RuleProvider)> = self
                .rule_providers
                .iter()
                .enumerate()
                .filter(|(_, provider)| rule_provider_matches(provider, &query))
                .collect();
            if filtered.is_empty() {
                els.push(
                    empty("search_off", "没有匹配的规则提供者", "").into_any_element(),
                );
            } else {
                let shown = filtered.len();
                let updating = &self.rule_set_updating;
                let running = self.kernel_running;
                let rows = filtered
                    .iter()
                    .enumerate()
                    .map(|(at, &(i, provider))| {
                        let remote = provider.is_remote();
                        let (icon_name, tint) = provider_look(remote);
                        let leading = tinted_icon(symbol(icon_name, false), tint, rem(40.))
                            .into_any_element();
                        let name = provider.name.clone();
                        let busy = updating.contains(provider.name.as_str());
                        let mut trailing = Vec::new();
                        if !provider.vehicle_type.eq_ignore_ascii_case("inline") {
                            trailing.push(
                                busy_button(
                                    ("update-rule-provider", i),
                                    ButtonVariant::Tonal,
                                    icon("sync", 16., ColorRole::PRIMARY),
                                    "更新",
                                    busy,
                                    cx,
                                )
                                .disabled(!running || busy)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.update_rule_set(&name, cx);
                                }))
                                .into_any_element(),
                            );
                        }
                        list_row(
                            (at, shown),
                            Some(leading),
                            list_text(
                                provider.name.clone(),
                                Some(provider_line(provider).into()),
                            )
                            .into_any_element(),
                            trailing,
                        )
                        .into_any_element()
                    })
                    .collect();
                els.push(segment_rows(rows).into_any_element());
                els.push(
                    footnote("更新会重新拉取远程资源或重读本地文件。")
                        .into_any_element(),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(rem(16.))
            .children(els)
            .into_any_element()
    }

    pub(crate) fn proxy_providers_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.profiles.is_empty()
            || !self.kernel_running
            || (self.proxy_providers_loaded && self.proxy_providers.is_empty())
        {
            return None;
        }
        let proxy_count = self.proxy_providers.len();
        let mut section = section("代理提供者");
        if !self.proxy_providers_loaded {
            section = section.child(footnote("正在加载提供者…"));
        } else {
            let updating = &self.proxy_provider_updating;
            let persisted_traffic: &[ProviderTraffic] = self
                .profiles
                .iter()
                .find(|p| {
                    Some(p.id.as_str()) == self.settings.selected_profile.as_deref()
                })
                .map(|p| p.provider_traffic.as_slice())
                .unwrap_or(&[]);
            let rows = self
                .proxy_providers
                .iter()
                .enumerate()
                .map(|(i, provider)| {
                    let (icon_name, tint) = provider_look(provider.is_remote());
                    let leading = tinted_icon(symbol(icon_name, false), tint, rem(40.))
                        .into_any_element();
                    let name = provider.name.clone();
                    let busy = updating.contains(provider.name.as_str());
                    let mut trailing = Vec::new();
                    if provider.is_remote() {
                        let view_name = name.clone();
                        let view = IconButton::new(
                            ("view-proxy-provider", i),
                            symbol("visibility", false),
                            "查看",
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| {
                                this.open_provider_config(&view_name, window, cx);
                            },
                        ));
                        trailing.push(
                            MaterialTooltip::plain(("view-proxy-provider-tip", i), "查看")
                                .trigger(view)
                                .into_any_element(),
                        );
                    }
                    trailing.push(
                        busy_button(
                            ("update-proxy-provider", i),
                            ButtonVariant::Tonal,
                            icon("sync", 16., ColorRole::PRIMARY),
                            "更新",
                            busy,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.update_proxy_provider(&name, cx);
                        }))
                            .into_any_element(),
                    );
                    let matched_traffic = persisted_traffic
                        .iter()
                        .find(|row| row.name == provider.name)
                        .map(|row| row.traffic);
                    let content = div()
                        .flex()
                        .flex_col()
                        .gap(rem(6.))
                        .child(list_text(
                            provider.name.clone(),
                            Some(proxy_provider_line(provider).into()),
                        ))
                        .when_some(matched_traffic, |d, traffic| {
                            d.child(traffic_block(&traffic, format!("provider-progress-{i}")))
                        });
                    list_row((i, proxy_count), Some(leading), content.into_any_element(), trailing)
                    .into_any_element()
                })
                .collect();
            section = section.child(segment_rows(rows));
        }
        Some(section.into_any_element())
    }

    fn provider_config_page(
        &mut self,
        view: &ProviderConfigView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtitle = match &view.source {
            Some(source) => format!("代理提供者 · {source}"),
            None => "代理提供者".to_string(),
        };
        let actions = vec![
            if self.config_has_folds {
                material_button("provider-config-unfold-all", ButtonVariant::Text)
                    .label("全部展开")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.fold_all_config(false, cx);
                    }))
                    .into_any_element()
            } else {
                material_button("provider-config-fold-all", ButtonVariant::Text)
                    .label("全部折叠")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.fold_all_config(true, cx);
                    }))
                    .into_any_element()
            },
            pill(
                "只读",
                ColorRole::SURFACE_CONTAINER_HIGHEST,
                ColorRole::ON_SURFACE_VARIANT,
            )
            .into_any_element(),
        ];
        let header = self.subview_header(
            view.name.clone(),
            Some(subtitle),
            false,
            "返回订阅",
            false,
            actions,
            cx,
        );
        let mut body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .px(rem(PAGE_PAD))
            .pt(rem(16.))
            .pb(rem(PAGE_PAD))
            .gap(rem(12.));
        if let Some(error) = view.error.clone() {
            body = body.child(notice_banner("provider-config-error", NoticeKind::Danger, error));
        } else {
            body = body.child(self.yaml_editor_panel(
                "provider-config-editor",
                self.editor_text.clone(),
                false,
                ColorRole::CARD_LINE,
                "代理提供者源配置内容（YAML）",
            ));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn runtime_config_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let refresh = MaterialTooltip::plain("refresh-runtime-tip", "重新读取").trigger(
            IconButton::new("refresh-runtime", symbol("refresh", false), "重新读取运行时配置")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.refresh_runtime_config(window, cx);
                })),
        );
        let header = self.subview_header(
            "运行时配置",
            Some("runtime.yaml".into()),
            false,
            "返回订阅",
            false,
            vec![
                if self.runtime_has_folds {
                    material_button("runtime-config-unfold-all", ButtonVariant::Text)
                        .label("全部展开")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.fold_all_runtime(false, cx);
                        }))
                        .into_any_element()
                } else {
                    material_button("runtime-config-fold-all", ButtonVariant::Text)
                        .label("全部折叠")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.fold_all_runtime(true, cx);
                        }))
                        .into_any_element()
                },
                pill(
                    "只读",
                    ColorRole::SURFACE_CONTAINER_HIGHEST,
                    ColorRole::ON_SURFACE_VARIANT,
                )
                .into_any_element(),
                refresh.into_any_element(),
            ],
            cx,
        );
        let mut body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .px(rem(PAGE_PAD))
            .pt(rem(16.))
            .pb(rem(PAGE_PAD))
            .gap(rem(12.));
        if let Some(error) = self.runtime_error.clone() {
            body = body.child(notice_banner("runtime-config-error", NoticeKind::Danger, error));
        } else {
            body = body.child(self.yaml_editor_panel(
                "runtime-config-editor",
                self.runtime_editor.clone(),
                false,
                ColorRole::CARD_LINE,
                "运行时配置内容（YAML）",
            ));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }
}
