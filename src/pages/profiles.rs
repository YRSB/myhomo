use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::config::ago_text;
use crate::ui::*;

impl Myhomo {
    pub(crate) fn page_profiles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut els = vec![
            page_intro("订阅", "导入 Clash / mihomo 订阅链接，切换或更新已有订阅。").into_any_element(),
        ];

        let importing = self.importing;
        let import_row = row(vec![
            div()
                .flex_1()
                .min_w(rem(240.))
                .child(
                    TextField::new("sub-url", &self.sub_url)
                        .variant(TextFieldVariant::Outlined)
                        .label("订阅链接")
                        .placeholder("https://example.com/subscription.yaml")
                        .leading_icon(icon("link")),
                )
                .into_any_element(),
            material_button("import-sub", ButtonVariant::Filled)
                .icon(icon("cloud_download"))
                .loading(importing, "下载中…")
                .child("导入订阅")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.import_profile(window, cx);
                }))
                .into_any_element(),
        ]);
        let mut import_children = vec![
            import_row.into_any_element(),
            hint("只接受 Clash / mihomo YAML 订阅；导入后会自动选中并保存到本地，内核运行时立即切换。")
                .into_any_element(),
        ];
        if let Some(err) = &self.profile_error {
            import_children.push(
                typed(err.clone(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .into_any_element(),
            );
        }
        els.push(section("导入订阅", import_children));

        let profiles = self.profiles.clone();
        if profiles.is_empty() {
            els.push(section(
                "我的订阅",
                vec![
                    hint("还没有订阅。").into_any_element(),
                    hint("也可以不导入订阅直接启动内核：运行配置会回退为 MATCH,DIRECT，仅开启本地代理端口。")
                        .into_any_element(),
                ],
            ));
            return page_column(els);
        }

        let mut list_children = Vec::new();
        for (i, profile) in profiles.iter().enumerate() {
            let selected = self.settings.selected_profile.as_deref() == Some(profile.id.as_str());
            let updating = self.updating_profile.as_deref() == Some(profile.id.as_str());
            let meta = format!(
                "{} 个节点 · 更新于 {}",
                profile.proxies,
                ago_text(profile.updated_at)
            );

            let mut actions: Vec<AnyElement> = Vec::new();
            if selected {
                actions.push(
                    typed("使用中", TypeRole::LabelLarge)
                        .text_color(color(ColorRole::PRIMARY))
                        .into_any_element(),
                );
            } else {
                actions.push(
                    material_button(("apply-profile", i), ButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .child("应用")
                        .on_click(click_action(cx, move |this| this.apply_profile(i)))
                        .into_any_element(),
                );
            }
            actions.push(
                IconButton::new(("refresh-profile", i), icon("refresh"), "更新订阅")
                    .variant(IconButtonVariant::Standard)
                    .disabled(updating)
                    .on_click(click_action(cx, move |this| this.update_profile(i)))
                    .into_any_element(),
            );
            actions.push(
                IconButton::new(("delete-profile", i), icon("delete"), "删除订阅")
                    .variant(IconButtonVariant::Outlined)
                    .on_click(click_action(cx, move |this| {
                        let next = this.profiles.get(i).cloned();
                        this.confirm_delete = next;
                    }))
                    .into_any_element(),
            );

            list_children.push(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(12.))
                    .w_full()
                    .py(rem(6.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(2.))
                            .flex_1()
                            .min_w(rem(220.))
                            .child(typed(profile.name.clone(), TypeRole::TitleMedium))
                            .child(caption(meta)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(6.))
                            .children(actions),
                    )
                    .into_any_element(),
            );
            if i + 1 < profiles.len() {
                list_children
                    .push(MaterialDivider::new(("profile-divider", i)).into_any_element());
            }
        }
        els.push(section("我的订阅", list_children));

        page_column(els)
    }
}
