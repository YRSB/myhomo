use std::ops::Range;

use gpui_kit::component::input::{Editor, GutterStyle};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{Myhomo, ProfilesView};
use crate::backend::api::{ProxyProvider, RuleProvider};
use crate::backend::config::{ago_text, editor_font_size_px, rfc3339_to_unix};
use crate::ui::*;
use crate::yaml;

/// The tints the subscription tiles take in turn, so neighbours read apart.
const TINTS: [Tint; 4] = [Tint::Blue, Tint::Teal, Tint::Purple, Tint::Green];

/// A provider's source line: vehicle kind, node count and when it last updated.
/// What a rule provider holds, and where it was last had: "Domain · YAML ·
/// 68,312 条 · 更新于 3 小时前".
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

fn provider_look(remote: bool) -> (&'static str, Tint) {
    if remote {
        ("cloud", Tint::Blue)
    } else {
        ("folder_open", Tint::Amber)
    }
}

/// A read-only code viewer with line numbers, scrolling through `handle`.
fn code_panel(
    id: &'static str,
    handle: &ScrollHandle,
    content: &str,
    document: &yaml::Document,
    font_px: f32,
) -> AnyElement {
    let line_height = (font_px * 1.55).ceil();
    let lines: Vec<AnyElement> = if content.is_empty() {
        vec![div()
            .px(rem(16.))
            .py(rem(12.))
            .child(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                "（空）",
            ))
            .into_any_element()]
    } else {
        let mut lines = Vec::new();
        let mut offset = 0usize;
        for (index, raw) in content.split_inclusive('\n').enumerate() {
            let line = raw.strip_suffix('\n').unwrap_or(raw);
            let line = line.strip_suffix('\r').unwrap_or(line);
            let line_start = offset;
            offset += raw.len();
            let line_end = line_start + line.len();
            let highlights: Vec<(Range<usize>, HighlightStyle)> = document
                .overlapping(&(line_start..line_end))
                .iter()
                .filter_map(|span| {
                    let start = span.start.max(line_start);
                    let end = span.end.min(line_end);
                    (start < end).then(|| {
                        (
                            start - line_start..end - line_start,
                            yaml::highlight_style(span.kind),
                        )
                    })
                })
                .collect();
            lines.push(
                div()
                    .flex()
                    .items_start()
                    .gap(rem(12.))
                    .px(rem(16.))
                    .child(
                        mono((index + 1).to_string())
                            .flex_none()
                            .w(rem(40.))
                            .text_size(rem(font_px))
                            .line_height(rem(line_height))
                            .text_color(color(ColorRole::OUTLINE)),
                    )
                    .child(
                        mono_style(div())
                            .flex_1()
                            .min_w_0()
                            .text_size(rem(font_px))
                            .line_height(rem(line_height))
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(
                                StyledText::new(line.to_string()).with_highlights(highlights),
                            ),
                    )
                    .into_any_element(),
            );
        }
        lines
    };
    let content = div()
        .id(id)
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(handle)
        .overflow_y_scroll()
        .child(div().flex().flex_col().py(rem(8.)).children(lines));
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .rounded(rem(16.))
        .border_1()
        .border_color(color(ColorRole::CARD_LINE))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .overflow_hidden()
        .child(content)
        .child(scrollbar_overlay(handle))
        .into_any_element()
}

impl Myhomo {
    pub(crate) fn page_profiles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.profiles_view.clone() {
            ProfilesView::List => self.profiles_list(cx),
            ProfilesView::Config(id) => self.profile_config_page(&id, cx),
            ProfilesView::Providers => self.providers_page(cx),
            ProfilesView::Runtime => self.runtime_config_page(cx),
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
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "订阅",
                is_scrolled(&self.scrolls.profiles),
                vec![import.into_any_element(), local.into_any_element()],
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
                head("状态", Col::Fixed(124.)).into_any_element(),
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
                                    )),
                            ),
                    );
                    let updated = ago_text(profile.updated_at);
                    // In a flex row the control hugs its label instead of
                    // filling the column.
                    let state = cell(
                        Col::Fixed(124.),
                        div().flex().items_center().child(if selected {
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
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_profile_config(&profile_id, cx);
                    }));
                    let edit = MaterialTooltip::plain(("edit-profile-tip", i), "查看与编辑配置")
                        .trigger(edit);
                    let mut actions_row = div().flex().items_center().gap(rem(4.)).child(edit);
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
                    )
                    .into_any_element()
                })
                .collect();
            els.push(
                section_label(format!("{} 个订阅与配置", self.profiles.len())).into_any_element(),
            );
            els.push(table(header, rows).into_any_element());
            els.push(
                footnote("切换后热重载内核。")
                    .into_any_element(),
            );
        }

        // 配置提供者与运行时配置的入口。
        els.push(section_label("配置与提供者").into_any_element());
        let tools = segmented_list(vec![
            ListItem::new("profiles-providers", "配置提供者")
                .container(card_role())
                .leading(ListLeading::Tinted(symbol("dns", true), Tint::Blue, 40.))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_providers(cx);
                })),
            ListItem::new("profiles-runtime", "运行时配置")
                .container(card_role())
                .leading(ListLeading::Tinted(symbol("article", true), Tint::Teal, 40.))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_runtime_config(cx);
                })),
        ]);
        els.push(tools.into_any_element());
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
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.leave_profiles_subview(cx);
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
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.cancel_edit_config(cx);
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
        let scrolled = false;
        let header =
            self.subview_header(profile.name.clone(), Some(subtitle), scrolled, back_tip, saving, actions, cx);
        let body = if editing {
            let gutter_style = GutterStyle::default()
                .with_gap(rem(12.))
                .with_line_number_color(color(ColorRole::OUTLINE).into())
                .with_active_line_number_color(color(ColorRole::ON_SURFACE_VARIANT).into());
            let font_px = editor_font_size_px(&self.settings.editor_font_size);
            let editor = mono_style(Editor::new(&self.editor_text))
                .appearance(false)
                .bordered(false)
                .h(relative(1.))
                .text_size(rem(font_px))
                .line_height(rem((font_px * 1.55).ceil()))
                .text_color(color(ColorRole::ON_SURFACE))
                .gutter_style(gutter_style)
                .aria_label("配置文件内容（YAML）");
            let error = self.config_error.is_some();
            let panel = div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .rounded(rem(16.))
                .border_1()
                .border_color(if error {
                    color(ColorRole::ERROR)
                } else {
                    color(ColorRole::PRIMARY)
                })
                .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                .overflow_hidden()
                .child(
                    input_context_menu(
                        "input-menu-profile-editor",
                        self.editor_text.clone(),
                        editor,
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col(),
                );
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .px(rem(PAGE_PAD))
                .pt(rem(16.))
                .pb(rem(PAGE_PAD))
                .gap(rem(12.))
                .when_some(self.config_error.clone(), |d, error| {
                    d.child(notice_banner(
                        "profile-config-error",
                        NoticeKind::Danger,
                        error,
                    ))
                })
                .child(panel)
                .into_any_element()
        } else {
            let mut body = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px(rem(PAGE_PAD))
                .pt(rem(16.))
                .pb(rem(PAGE_PAD))
                .gap(rem(12.));
            if !local {
                body = body.child(footnote("远程订阅下次更新会覆盖这里的修改。"));
            }
            body.child(code_panel(
                "profile-config-scroll",
                &self.scrolls.profile_config,
                &self.config_text,
                &self.config_yaml,
                editor_font_size_px(&self.settings.editor_font_size),
            ))
            .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn providers_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.kernel_running;
        let body = self.providers_body(cx);
        let refresh = MaterialTooltip::plain("refresh-providers-tip", "刷新提供者").trigger(
            IconButton::new("refresh-providers", symbol("refresh", false), "刷新提供者")
                .disabled(!running)
                .on_click(click_action(cx, |this| {
                    this.refresh_proxy_providers();
                    this.refresh_rule_providers();
                })),
        );
        let header = self.subview_header(
            "配置提供者",
            Some("proxy-providers 与 rule-providers".into()),
            is_scrolled(&self.scrolls.providers),
            "返回订阅",
            false,
            vec![refresh.into_any_element()],
            cx,
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(page_body(&self.scrolls.providers, body))
            .into_any_element()
    }

    fn providers_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els: Vec<AnyElement> = Vec::new();
        if !self.kernel_running {
            els.push(
                empty(
                    "dns",
                    "内核未运行",
                    "启动内核后可用。",
                )
                .into_any_element(),
            );
            return els;
        }
        if !self.proxy_providers_loaded && !self.rule_providers_loaded {
            els.push(
                empty(
                    "progress_activity",
                    "正在加载提供者",
                    "正在读取…",
                )
                .into_any_element(),
            );
            return els;
        }
        if self.proxy_providers.is_empty() && self.rule_providers.is_empty() {
            els.push(
                empty(
                    "dns",
                    "没有配置提供者",
                    "",
                )
                .into_any_element(),
            );
            return els;
        }

        // 代理提供者：按名称排列，每项显示来源、节点数与更新时间。
        let proxy_count = self.proxy_providers.len();
        els.push(
            list_subheader(
                "proxy-providers-heading",
                format!("代理提供者 · {proxy_count} 个"),
            )
            .into_any_element(),
        );
        if self.proxy_providers.is_empty() {
            els.push(footnote("当前配置没有代理提供者（proxy-providers）。").into_any_element());
        } else {
            let updating = self.proxy_provider_updating.as_deref();
            let running = self.kernel_running;
            let rows = self
                .proxy_providers
                .iter()
                .enumerate()
                .map(|(i, provider)| {
                    let (icon_name, tint) = provider_look(provider.is_remote());
                    let leading = tinted_icon(symbol(icon_name, false), tint, rem(40.))
                        .into_any_element();
                    let name = provider.name.clone();
                    let busy = updating == Some(provider.name.as_str());
                    let trailing = vec![
                        busy_button(
                            ("update-proxy-provider", i),
                            ButtonVariant::Tonal,
                            icon("sync", 16., ColorRole::PRIMARY),
                            "更新",
                            busy,
                            cx,
                        )
                        .disabled(!running || updating.is_some())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.update_proxy_provider(&name, cx);
                        }))
                            .into_any_element(),
                    ];
                    list_row(
                        (i, proxy_count),
                        Some(leading),
                        list_text(provider.name.clone(), Some(proxy_provider_line(provider).into()))
                            .into_any_element(),
                        trailing,
                    )
                    .into_any_element()
                })
                .collect();
            els.push(segment_rows(rows).into_any_element());
        }

        // 规则提供者：沿用规则页的顺序（规则首次引用的先后）。
        let rule_count = self.rule_providers.len();
        els.push(
            list_subheader(
                "rule-providers-heading",
                format!("规则提供者 · {rule_count} 个"),
            )
            .into_any_element(),
        );
        if self.rule_providers.is_empty() {
            els.push(footnote("当前配置没有规则提供者（rule-providers）。").into_any_element());
        } else {
            let updating = self.rule_set_updating.as_deref();
            let running = self.kernel_running;
            let rows = self
                .rule_providers
                .iter()
                .enumerate()
                .map(|(i, provider)| {
                    let remote = provider.is_remote();
                    let (icon_name, tint) = provider_look(remote);
                    let leading = tinted_icon(symbol(icon_name, false), tint, rem(40.))
                        .into_any_element();
                    let name = provider.name.clone();
                    let busy = updating == Some(provider.name.as_str());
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
                            .disabled(!running || updating.is_some())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.update_rule_set(&name, cx);
                            }))
                                .into_any_element(),
                        );
                    }
                    list_row(
                        (i, rule_count),
                        Some(leading),
                        list_text(provider.name.clone(), Some(provider_line(provider).into()))
                            .into_any_element(),
                        trailing,
                    )
                    .into_any_element()
                })
                .collect();
            els.push(segment_rows(rows).into_any_element());
        }
        els.push(
            footnote("更新会重新拉取远程资源或重读本地文件。")
                .into_any_element(),
        );
        els
    }

    fn runtime_config_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let refresh = MaterialTooltip::plain("refresh-runtime-tip", "重新读取").trigger(
            IconButton::new("refresh-runtime", symbol("refresh", false), "重新读取运行时配置")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.refresh_runtime_config(cx);
                })),
        );
        let header = self.subview_header(
            "运行时配置",
            Some("runtime.yaml".into()),
            false,
            "返回订阅",
            false,
            vec![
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
            body = body.child(code_panel(
                "runtime-config-scroll",
                &self.scrolls.runtime_config,
                &self.runtime_text,
                &self.runtime_yaml,
                editor_font_size_px(&self.settings.editor_font_size),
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
