use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::{MODES, Myhomo, is_group, mode_label, unprobeable_kind};
use crate::backend::usage::{self, UsageFilter, UsageRange};
use crate::domain::format::{bytes_text, format_speed, thousands};
use crate::domain::rules::effective_rule_count;
use crate::domain::time::{expire_date_text, now_day_hour, uptime_text};
use crate::ui::*;

fn home_card() -> Div {
    div().rounded(rem(20.)).bg(color(card_role()))
}

fn card_label(label: impl Into<SharedString>) -> Div {
    text(TypeRole::BodySmall, ColorRole::ON_SURFACE_VARIANT, label)
}

fn icon_box(icon_name: &'static str, bg: ColorRole, fg: ColorRole) -> Div {
    div()
        .flex_none()
        .size(rem(36.))
        .rounded(rem(10.))
        .bg(color(bg))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(icon_name, 20., fg))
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
        let starting = self.kernel_starting;
        let power = if self.kernel_running {
            material_button("stop-kernel", ButtonVariant::Outlined)
                .tone(ButtonTone::Danger)
                .icon(icon("stop", 18., ColorRole::ERROR))
                .button_size(ButtonSize::Small)
                .label("停止内核")
                .disabled(starting)
                .on_click(click_action(cx, |this| this.stop_kernel()))
        } else {
            material_button("start-kernel", ButtonVariant::Filled)
                .icon(icon("play_arrow", 18., ColorRole::ON_PRIMARY))
                .button_size(ButtonSize::Small)
                .label("启动内核")
                .disabled(starting)
                .on_click(click_action(cx, |this| this.start_kernel()))
        };
        let restart = material_button("restart-kernel", ButtonVariant::Tonal)
            .icon(icon("restart_alt", 18., ColorRole::PRIMARY))
            .button_size(ButtonSize::Small)
            .label("重启内核")
            .disabled(!self.kernel_running || starting)
            .on_click(click_action(cx, |this| this.restart_kernel()));
        vec![power.into_any_element(), restart.into_any_element()]
    }

    fn home_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![self.home_hero(cx).into_any_element()];
        if let Some(message) = &self.kernel_message {
            els.push(
                notice_banner("kernel-message", NoticeKind::Danger, message.clone())
                    .into_any_element(),
            );
        }
        if self.kernel_running {
            els.push(self.home_telemetry(cx).into_any_element());
        }
        els.push(self.home_takeover(cx).into_any_element());
        els.push(self.home_subscription(cx));
        els.push(self.home_tiles(cx).into_any_element());
        els
    }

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
                    if starting {
                        "正在启动"
                    } else {
                        "尚未启动"
                    },
                )
                .into_any_element(),
                lede(if starting {
                    "正在启动内核并校验配置…"
                } else {
                    "启动后加载当前配置；无配置时使用直连。"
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
            return hero(HeroTone::Neutral, main, vec![]);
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
        let counts = if self.proxies_loaded {
            format!(" · {groups} 个代理组 · {nodes} 个节点")
        } else {
            String::new()
        };
        let kernel_status = match self.kernel_started_at {
            Some(started) => format!(
                "内核运行中 · Concord {} · 已运行 {}",
                self.kernel_version,
                uptime_text(started.elapsed())
            ),
            None => format!("内核运行中 · Concord {}", self.kernel_version),
        };
        let main = vec![
            status_line(ColorRole::SUCCESS, ink, kernel_status)
            .into_any_element(),
            text(
                TypeRole::HeadlineMedium,
                ink,
                format!("{}模式", mode_label(&self.settings.mode)),
            )
            .into_any_element(),
            text(TypeRole::BodyMedium, ink, format!("{profile}{counts}")).into_any_element(),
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

    fn visible_groups(&self) -> usize {
        self.proxies
            .values()
            .filter(|p| is_group(p) && !p.hidden && !p.name.eq_ignore_ascii_case("GLOBAL"))
            .count()
    }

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

    fn today_usage_bytes(&self) -> u64 {
        let (today, hour) = now_day_hour();
        let filter = if self.settings.traffic_only_proxy {
            UsageFilter::ProxyOnly
        } else {
            UsageFilter::All
        };
        usage::range_total(&self.usage, UsageRange::Today, filter, &today, hour)
            .amount
            .total()
    }

    fn home_telemetry(&self, cx: &mut Context<Self>) -> Div {
        if self.wide(SETTINGS_SPLIT) {
            div()
                .flex()
                .gap(rem(12.))
                .child(self.home_rate_card())
                .child(self.home_top_connections_card(cx))
                .child(self.home_memory_card())
        } else {
            div()
                .flex()
                .flex_col()
                .gap(rem(12.))
                .child(self.home_rate_card())
                .child(self.home_top_connections_card(cx))
                .child(self.home_memory_card())
        }
    }

    fn home_rate_card(&self) -> Div {
        // 固定 48 个采样槽的时间窗，最新在右；无数据时只画基线轴。
        let history: Vec<f64> = self.rate_history_down.iter().copied().collect();
        let max = history.iter().copied().fold(0.0f64, f64::max);
        let chart = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                if width <= 0. || height <= 0. {
                    return;
                }
                let bottom = bounds.bottom();
                let axis: Rgba = color(ColorRole::SURFACE_CONTAINER_HIGHEST).into();
                let mut axis_path = PathBuilder::stroke(px(1.));
                axis_path.move_to(point(bounds.left(), bottom));
                axis_path.line_to(point(bounds.right(), bottom));
                if let Ok(path) = axis_path.build() {
                    window.paint_path(path, axis);
                }
                if history.is_empty() {
                    return;
                }
                let slots = 48usize;
                let offset = slots.saturating_sub(history.len());
                let points: Vec<Point<Pixels>> = history
                    .iter()
                    .enumerate()
                    .map(|(i, value)| {
                        let frac = if max > 0. {
                            (value / max).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        let x = bounds.left()
                            + px(width * (offset + i) as f32 / slots as f32
                                + width / slots as f32 * 0.5);
                        let y = bottom - px(2. + frac * (height - 4.));
                        point(x, y)
                    })
                    .collect();
                let ink: Rgba = color(ColorRole::PRIMARY).into();
                if points.len() >= 2 {
                    let mut fill_path = PathBuilder::fill();
                    fill_path.move_to(points[0]);
                    for point in &points[1..] {
                        fill_path.line_to(*point);
                    }
                    fill_path.line_to(point(points[points.len() - 1].x, bottom));
                    fill_path.line_to(point(points[0].x, bottom));
                    fill_path.close();
                    let mut tint = color(ColorRole::PRIMARY);
                    tint.a = 0.14;
                    if let Ok(path) = fill_path.build() {
                        window.paint_path(path, Rgba::from(tint));
                    }
                    let mut line_path = PathBuilder::stroke(px(2.));
                    line_path.move_to(points[0]);
                    for point in &points[1..] {
                        line_path.line_to(*point);
                    }
                    if let Ok(path) = line_path.build() {
                        window.paint_path(path, ink);
                    }
                }
                let last = points[points.len() - 1];
                let dot_bounds =
                    Bounds::centered_at(last, size(px(6.), px(6.)));
                window.paint_quad(fill(dot_bounds, ink).corner_radii(px(3.)));
            },
        )
        .w_full()
        .h_full();
        let chart = div().w_full().h(rem(110.)).child(chart);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(rem(8.))
            .p(rem(16.))
            .rounded(rem(16.))
            .bg(color(card_role()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(6.))
                    .child(icon("arrow_downward", 16., ColorRole::ON_SURFACE_VARIANT))
                    .child(card_label("下载速率")),
            )
            .child(
                latin(text(
                    TypeRole::TitleLarge,
                    ColorRole::ON_SURFACE,
                    format_speed(self.rate_down),
                ))
                .whitespace_nowrap(),
            )
            .child(chart)
            .child(card_label(format!(
                "↑ {} · 今日 {}",
                format_speed(self.rate_up),
                bytes_text(self.today_usage_bytes())
            )))
    }

    fn home_top_connections_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut refs = self.visible_connection_refs();
        refs.sort_by(|a, b| {
            let down = |id: &str| {
                self.conn_speeds
                    .get(id)
                    .map(|speed| speed.down)
                    .unwrap_or(0.)
            };
            down(&b.id)
                .partial_cmp(&down(&a.id))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut card = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(rem(10.))
            .p(rem(16.))
            .rounded(rem(16.))
            .bg(color(card_role()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(card_label("活动连接"))
                    .child(div().ml_auto().child(card_label(format!(
                        "共 {}",
                        self.visible_connection_count()
                    )))),
            );
        if refs.is_empty() {
            card = card.child(card_label("暂无活动连接"));
        }
        for conn in refs.iter().take(3) {
            let host = if !conn.metadata.sniff_host.is_empty() {
                conn.metadata.sniff_host.clone()
            } else if !conn.metadata.host.is_empty() {
                conn.metadata.host.clone()
            } else {
                conn.metadata.destination_ip.clone()
            };
            let process = if !conn.metadata.process.is_empty() {
                conn.metadata.process.clone()
            } else if !conn.metadata.process_path.is_empty() {
                conn.metadata.process_path.clone()
            } else {
                "—".to_string()
            };
            let down = self
                .conn_speeds
                .get(&conn.id)
                .map(|speed| speed.down)
                .unwrap_or(0.);
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rem(8.))
                            .child(
                                div().flex_1().min_w_0().child(line(
                                    TypeRole::BodyMedium,
                                    ColorRole::ON_SURFACE,
                                    host,
                                )),
                            )
                            .child(latin(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE,
                                format_speed(down),
                            ))),
                    )
                    .child(line(TypeRole::BodySmall, ColorRole::ON_SURFACE_VARIANT, process)),
            );
        }
        if !refs.is_empty() {
            let rest = self
                .visible_connection_count()
                .saturating_sub(refs.len().min(3));
            card = card.child(div().flex_1());
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(4.))
                    .when(rest > 0, |d| d.child(card_label(format!("其余 {rest} 个"))))
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap(rem(2.))
                            .child(card_label("查看全部"))
                            .child(icon("chevron_right", 16., ColorRole::ON_SURFACE_VARIANT)),
                    ),
            );
        }
        div()
            .id("home-top-connections-card")
            .flex()
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.go("connections", cx);
            }))
            .child(card)
            .into_any_element()
    }

    fn home_memory_card(&self) -> Div {
        let mut card = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(rem(8.))
            .p(rem(16.))
            .rounded(rem(16.))
            .bg(color(card_role()))
            .child(card_label("内存占用"));
        match self.mem_kernel {
            Some(kernel) => {
                let helper = self.mem_helper.unwrap_or(0);
                let total = kernel
                    .saturating_add(self.mem_self.unwrap_or(0))
                    .saturating_add(helper);
                card = card.child(
                    latin(text(
                        TypeRole::TitleLarge,
                        ColorRole::ON_SURFACE,
                        bytes_text(total),
                    ))
                    .whitespace_nowrap(),
                );
                if let Some(mine) = self.mem_self {
                    let sum = kernel.saturating_add(mine).saturating_add(helper);
                    let share = |bytes: u64| {
                        if sum > 0 {
                            bytes as f32 / sum as f32
                        } else {
                            0.
                        }
                    };
                    card = card.child(
                        div()
                            .flex()
                            .w_full()
                            .h(rem(8.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(share(kernel)))
                                    .bg(color(ColorRole::PRIMARY)),
                            )
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(share(mine)))
                                    .bg(color(ColorRole::PRIMARY_CONTAINER)),
                            )
                            .when(helper > 0, |d| {
                                d.child(
                                    div()
                                        .h_full()
                                        .w(relative(share(helper)))
                                        .bg(color(ColorRole::TERTIARY)),
                                )
                            }),
                    );
                }
                card = card.child(div().flex_1());
                let legend = |role: ColorRole, label: String| {
                    div()
                        .flex()
                        .items_center()
                        .gap(rem(8.))
                        .child(
                            div()
                                .size(rem(8.))
                                .rounded(rem(2.))
                                .bg(color(role)),
                        )
                        .child(card_label(label))
                };
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(4.))
                        .child(legend(
                            ColorRole::PRIMARY,
                            format!("内核 {}", bytes_text(kernel)),
                        ))
                        .when_some(self.mem_self, |d, mine| {
                            d.child(legend(
                                ColorRole::PRIMARY_CONTAINER,
                                format!("界面 {}", bytes_text(mine)),
                            ))
                        })
                        .when_some(self.mem_helper, |d, helper| {
                            d.child(legend(
                                ColorRole::TERTIARY,
                                format!("Helper {}", bytes_text(helper)),
                            ))
                        }),
                );
            }
            None => {
                card = card.child(card_label("正在采样…"));
            }
        }
        card
    }

    fn home_takeover(&self, cx: &mut Context<Self>) -> Div {
        let tun_chip = if self.kernel_running && self.tun.failure.is_some() {
            Some(
                pill(
                    "本次未生效",
                    ColorRole::ERROR_CONTAINER,
                    ColorRole::ON_ERROR_CONTAINER,
                )
                .into_any_element(),
            )
        } else {
            None
        };
        let mut section = section("网络接管").child(group(vec![
            setting_row(
                "public",
                "系统代理",
                Some(format!("127.0.0.1:{}", self.settings.mixed_port).into()),
                Some(
                    MaterialSwitch::new("home-sw-system-proxy", "系统代理")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.system_proxy)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_system_proxy(*on);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ),
            div()
                .flex()
                .items_center()
                .gap(rem(16.))
                .min_h(rem(72.))
                .px(rem(20.))
                .py(rem(12.))
                .child(icon("shield", 24., ColorRole::ON_SURFACE_VARIANT))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(rem(8.))
                        .child(text(TypeRole::BodyLarge, ColorRole::ON_SURFACE, "TUN 模式"))
                        .when_some(tun_chip, |d, chip| d.child(div().flex_none().child(chip))),
                )
                .child(
                    MaterialSwitch::new("home-sw-tun", "TUN 模式")
                        .icons(SwitchIcons::Both)
                        .checked(self.settings.tun)
                        .disabled(self.helper_busy || self.tun.pending.is_some())
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.set_tun(*on, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                )
                .into_any_element(),
        ]));
        if self.kernel_running {
            if let Some(failure) = &self.tun.failure {
                section = section.child(footnote(format!(
                    "TUN 本次运行未生效：{}",
                    failure.reason()
                )));
            }
        }
        section
    }

    fn home_subscription(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(profile) = self
            .settings
            .selected_profile
            .as_deref()
            .and_then(|id| self.profiles.iter().find(|p| p.id == id))
            .cloned()
        else {
            let go = cx.listener(|this, _: &ClickEvent, _, cx| this.go("profiles", cx));
            return segmented_list(vec![
                ListItem::new("home-no-profile", "未选择配置")
                    .container(card_role())
                    .supporting("订阅与本地配置管理")
                    .leading(ListLeading::Tinted(
                        symbol("cloud_download", true),
                        Tint::Teal,
                        40.,
                    ))
                    .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                    .on_click(go),
            ])
            .into_any_element();
        };
        if profile.is_local() {
            div()
                .id("home-local-profile-card")
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.go("profiles", cx);
                }))
                .child(self.home_local_profile_card(&profile))
                .into_any_element()
        } else {
            div()
                .id("home-remote-profile-card")
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.go("profiles", cx);
                }))
                .child(self.home_remote_profile_card(&profile, cx))
                .into_any_element()
        }
    }

    fn home_remote_profile_card(
        &self,
        profile: &crate::backend::profile::Profile,
        cx: &mut Context<Self>,
    ) -> Div {
        let traffic = profile.traffic;
        let profile_id = profile.id.clone();
        let update = material_button("home-profile-update", ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(icon("refresh", 16., ColorRole::PRIMARY))
            .label("更新")
            .disabled(self.updating_profile.is_some())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(index) = this.profiles.iter().position(|p| p.id == profile_id) {
                    this.update_profile(index);
                }
                cx.notify();
            }));
        let stats = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(rem(16.))
            .gap_y(rem(4.))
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
                .child(card_label(format!(
                    "剩余 {}",
                    bytes_text(traffic.remaining())
                )))
            })
            .when(traffic.total == 0 && traffic.expire == 0, |d| {
                d.child(card_label(profile.summary()))
            })
            .when(traffic.expire > 0, |d| {
                d.child(div().ml_auto().child(text(
                    TypeRole::BodyMedium,
                    ColorRole::ON_SURFACE,
                    format!("到期时间 {}", expire_date_text(traffic.expire)),
                )))
            });
        home_card()
            .p(rem(16.))
            .flex()
            .flex_col()
            .gap(rem(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(12.))
                    .child(icon_box(
                        "cloud_download",
                        ColorRole::TERTIARY_CONTAINER,
                        ColorRole::ON_TERTIARY_CONTAINER,
                    ))
                    .child(div().flex_1().min_w_0().child(text(
                        TypeRole::TitleMedium,
                        ColorRole::ON_SURFACE,
                        profile.name.clone(),
                    )))
                    .child(update),
            )
            .when(traffic.total > 0, |d| {
                d.child(
                    LinearProgress::new("home-sub-progress", "订阅流量")
                        .value(Some(traffic.fraction()))
                        .into_any_element(),
                )
            })
            .child(stats)
    }

    fn home_local_profile_card(&self, profile: &crate::backend::profile::Profile) -> Div {
        let mut card = home_card()
            .p(rem(16.))
            .flex()
            .flex_col()
            .gap(rem(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rem(12.))
                    .child(icon_box(
                        "folder_open",
                        ColorRole::SECONDARY_CONTAINER,
                        ColorRole::ON_SECONDARY_CONTAINER,
                    ))
                    .child(div().flex_1().min_w_0().child(text(
                        TypeRole::TitleMedium,
                        ColorRole::ON_SURFACE,
                        profile.name.clone(),
                    )))
                    .child(icon("chevron_right", 20., ColorRole::ON_SURFACE_VARIANT)),
            )
            .child(card_label(format!(
                "{} 个代理提供者 · {} 个节点",
                profile.proxy_providers, profile.proxies
            )));
        if !profile.provider_traffic.is_empty() {
            for row in &profile.provider_traffic {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(6.))
                        .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(rem(16.))
                                    .child(div().flex_1().min_w_0().child(line(
                                        TypeRole::BodyLarge,
                                        ColorRole::ON_SURFACE,
                                        row.name.clone(),
                                    )))
                                .child(text(
                                    TypeRole::BodyMedium,
                                    ColorRole::ON_SURFACE,
                                    format!(
                                        "已用 {} / 总量 {}",
                                        bytes_text(row.traffic.used()),
                                        bytes_text(row.traffic.total)
                                    ),
                                ))
                                .child(div().ml_auto().child(card_label(format!(
                                    "剩余 {}",
                                    bytes_text(row.traffic.remaining())
                                )))),
                        )
                        .child(
                            LinearProgress::new(
                                format!("home-provider-progress-{}", row.name),
                                "提供者流量",
                            )
                            .value(Some(row.traffic.fraction()))
                            .into_any_element(),
                        ),
                );
            }
        }
        card
    }

    fn home_tiles(&self, cx: &mut Context<Self>) -> AnyElement {
        fn row(
            cx: &mut Context<Myhomo>,
            id: &'static str,
            icon_name: &'static str,
            tint: Tint,
            title: String,
            supporting: SharedString,
            page: &'static str,
        ) -> ListItem {
            ListItem::new(id, title)
                .container(card_role())
                .supporting(supporting)
                .leading(ListLeading::Tinted(symbol(icon_name, true), tint, 40.))
                .trailing(ListTrailing::Icon(symbol("chevron_right", false)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.go(page, cx);
                }))
        }
        let mut rows: Vec<ListItem> = Vec::new();
        if self.kernel_running {
            rows.push(row(
                cx,
                "home-tile-groups",
                "hub",
                Tint::Blue,
                format!("{} 个代理组", self.visible_groups()),
                "点开切换各组当前节点".into(),
                "groups",
            ));
            let rules_title = if self.rules_loaded {
                format!(
                    "{} 条规则",
                    thousands(effective_rule_count(
                        &self.rules,
                        &self.rule_providers,
                        &self.geosite_counts
                    ))
                )
            } else {
                "规则读取中…".to_string()
            };
            rows.push(row(
                cx,
                "home-tile-rules",
                "tune",
                Tint::Amber,
                rules_title,
                "点开看命中与提供者".into(),
                "rules",
            ));
            rows.push(row(
                cx,
                "home-tile-connections",
                "swap_horiz",
                Tint::Green,
                format!("{} 个活动连接", self.visible_connection_count()),
                "查看每条走哪个节点".into(),
                "connections",
            ));
        }
        rows.push(row(
            cx,
            "home-tile-traffic",
            "bar_chart",
            Tint::Teal,
            format!("今日流量 {}", bytes_text(self.today_usage_bytes())),
            "本地记录 · 近 7 天分布".into(),
            "usage",
        ));
        if !self.kernel_running {
            let (title, supporting) = match self
                .settings
                .selected_profile
                .as_deref()
                .and_then(|id| self.profiles.iter().find(|p| p.id == id))
            {
                Some(profile) => {
                    let mut parts: Vec<SharedString> = Vec::new();
                    if profile.proxy_providers > 0 {
                        parts.push(format!("{} 个代理提供者", profile.proxy_providers).into());
                    }
                    if profile.rule_providers > 0 {
                        parts.push(format!("{} 个规则提供者", profile.rule_providers).into());
                    }
                    (
                        format!("配置构成 {} 个节点", profile.proxies),
                        if parts.is_empty() {
                            "当前配置".to_string()
                        } else {
                            parts.join(" · ").to_string()
                        },
                    )
                }
                None => ("配置构成 未选择配置".to_string(), "当前配置".to_string()),
            };
            rows.push(row(
                cx,
                "home-tile-profile",
                "folder_open",
                Tint::Amber,
                title,
                supporting.into(),
                "profiles",
            ));
        }
        segmented_list(rows).into_any_element()
    }
}
