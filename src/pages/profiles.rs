use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::config::ago_text;
use crate::ui::*;

/// The tints the subscription tiles take in turn, so neighbours read apart.
const TINTS: [Tint; 4] = [Tint::Blue, Tint::Teal, Tint::Purple, Tint::Green];

impl Myhomo {
    pub(crate) fn page_profiles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.profiles_body(cx);
        let import = material_button("import-sub", ButtonVariant::Filled)
            .icon(icon("add", 18., ColorRole::ON_PRIMARY))
            .label("导入订阅")
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_import(window, cx)
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header(
                "订阅",
                is_scrolled(&self.scrolls.profiles),
                vec![import.into_any_element()],
            ))
            .child(page_body(&self.scrolls.profiles, body))
            .into_any_element()
    }

    fn profiles_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![
            lede("导入 Concord 订阅链接，切换或更新已有订阅；导入后会自动选中。")
                .into_any_element(),
        ];
        if self.profiles.is_empty() {
            els.push(
                empty(
                    "cloud_download",
                    "还没有订阅",
                    "点右上角的「导入订阅」，粘贴订阅链接。没有订阅时内核也会直连，仅开启本地代理端口。",
                )
                .into_any_element(),
            );
            return els;
        }
        let header: Vec<AnyElement> = vec![
            head("名称", Col::Rest(260.)).into_any_element(),
            head("更新时间", Col::Fixed(120.)).into_any_element(),
            head("状态", Col::Fixed(124.)).into_any_element(),
            cell(Col::Fixed(108.), div()).into_any_element(),
        ];
        let rows = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, profile)| {
                let selected =
                    self.settings.selected_profile.as_deref() == Some(profile.id.as_str());
                let updating = self.updating_profile.as_deref() == Some(profile.id.as_str());
                let name = cell(
                    Col::Rest(260.),
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(16.))
                        .child(tinted_icon(
                            symbol("cloud_sync", true),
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
                                .child(name_line(
                                    TypeRole::BodyLarge,
                                    ColorRole::ON_SURFACE,
                                    profile.name.clone(),
                                ))
                                .child(text(
                                    TypeRole::BodyMedium,
                                    ColorRole::ON_SURFACE_VARIANT,
                                    format!("{} 个节点", profile.proxies),
                                )),
                        ),
                );
                let updated = ago_text(profile.updated_at);
                // In a flex row the control hugs its label instead of
                // filling the column.
                let state = cell(
                    Col::Fixed(124.),
                    div().flex().items_center().child(if selected {
                        pill("使用中", ColorRole::PRIMARY, ColorRole::ON_PRIMARY).into_any_element()
                    } else {
                        material_button(("apply-profile", i), ButtonVariant::Tonal)
                            .button_size(ButtonSize::Small)
                            .label("应用")
                            .on_click(click_action(cx, move |this| this.apply_profile(i)))
                            .into_any_element()
                    }),
                );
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
                let delete = IconButton::new(
                    ("delete-profile", i),
                    symbol("delete", false),
                    "删除订阅",
                )
                .tone(ButtonTone::Danger)
                    .on_click(click_action(cx, move |this| {
                        let next = this.profiles.get(i).cloned();
                        this.confirm_delete = next;
                    }));
                let actions = cell(
                    Col::Fixed(108.),
                    div().flex().items_center().gap(rem(4.)).child(update).child(delete),
                );
                let tint = selected.then(|| color(ColorRole::SECONDARY_CONTAINER).opacity(0.5));
                table_row(
                    vec![
                        name.into_any_element(),
                        cell(
                            Col::Fixed(120.),
                            text(TypeRole::BodyMedium, ColorRole::ON_SURFACE_VARIANT, updated),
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
        els.push(section_label(format!("{} 个订阅", self.profiles.len())).into_any_element());
        els.push(table(header, rows).into_any_element());
        els.push(
            footnote("切换订阅会热重载内核；更新会重新下载订阅并统计节点数。").into_any_element(),
        );
        els
    }
}
