use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::sync::Arc;

use gpui_kit::base::input::InputState;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::Scheme;
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::prelude::*;
use gpui_kit_material::theme;

use crate::backend::api::{Connections, LogEntry, ProxyInfo, RuleItem};
use crate::backend::config::{
    Profile, Settings, data_dir, download_profile, load_profiles, load_settings, save_profiles,
    save_settings,
};
use crate::backend::kernel::{Core, CoreEvent, send_event};
use crate::backend::system_proxy;
use crate::ui::*;

pub(crate) struct PageDef {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

pub(crate) const PAGES: [PageDef; 6] = [
    PageDef { id: "proxies", label: "代理", icon: "swap_horiz" },
    PageDef { id: "profiles", label: "订阅", icon: "cloud_download" },
    PageDef { id: "rules", label: "规则", icon: "rule" },
    PageDef { id: "connections", label: "连接", icon: "hub" },
    PageDef { id: "logs", label: "日志", icon: "article" },
    PageDef { id: "settings", label: "设置", icon: "settings" },
];

pub(crate) const THEME_CHOICES: [(ThemeId, &str); 6] = [
    (ThemeId::Baseline, "Baseline"),
    (ThemeId::Ocean, "Ocean"),
    (ThemeId::Forest, "Forest"),
    (ThemeId::Sunset, "Sunset"),
    (ThemeId::Vibrant, "Vibrant"),
    (ThemeId::Monochrome, "Monochrome"),
];

pub(crate) const TITLE_BAR_HEIGHT: f32 = 40.;

fn caption_labels() -> CaptionLabels {
    CaptionLabels {
        minimize: "最小化".into(),
        maximize: "最大化".into(),
        restore: "还原".into(),
        close: "关闭".into(),
    }
}

pub struct Myhomo {
    pub(crate) page: &'static str,
    pub(crate) rail_expanded: bool,
    theme_frame_pending: bool,

    pub(crate) core: Arc<Core>,
    pub(crate) settings: Settings,
    pub(crate) profiles: Vec<Profile>,

    pub(crate) sub_url: Entity<InputState>,
    pub(crate) rules_query: Entity<InputState>,
    pub(crate) mixed_port_input: Entity<InputState>,
    pub(crate) controller_port_input: Entity<InputState>,
    pub(crate) port_error: Option<String>,

    pub(crate) kernel_running: bool,
    pub(crate) kernel_version: String,
    pub(crate) kernel_message: Option<String>,
    pub(crate) kernel_pid: u32,

    pub(crate) proxies: HashMap<String, ProxyInfo>,
    pub(crate) proxies_loaded: bool,
    pub(crate) rules: Vec<RuleItem>,
    pub(crate) rules_loaded: bool,
    pub(crate) conns: Connections,
    pub(crate) logs: VecDeque<LogEntry>,
    pub(crate) log_filter: &'static str,
    pub(crate) delays: HashMap<String, u32>,
    pub(crate) testing: HashSet<String>,

    pub(crate) importing: bool,
    pub(crate) updating_profile: Option<String>,
    pub(crate) profile_error: Option<String>,

    pub(crate) confirm_delete: Option<Profile>,
    pub(crate) snackbar: Option<(String, u64)>,
    pub(crate) snackbar_seq: u64,

    _subs: Vec<Subscription>,
}

impl Myhomo {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data_dir = data_dir();
        let _ = fs::create_dir_all(&data_dir);
        let settings = load_settings(&data_dir);
        let profiles = load_profiles(&data_dir);

        let sub_url = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://example.com/subscription.yaml")
        });
        let rules_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("域名 / 规则类型 / 策略"));
        let mixed_port_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.mixed_port.to_string())
        });
        let controller_port_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.controller_port.to_string())
        });

        let (tx, rx) = async_channel::unbounded::<CoreEvent>();
        let core = Core::new(data_dir, tx);
        let subs = vec![
            cx.observe(&rules_query, |_, _, cx| cx.notify()),
            cx.observe(&sub_url, |this: &mut Self, _, cx| {
                if this.profile_error.take().is_some() {
                    cx.notify();
                }
            }),
        ];

        let mut this = Self {
            page: "proxies",
            rail_expanded: true,
            theme_frame_pending: false,
            core,
            settings,
            profiles,
            sub_url,
            rules_query,
            mixed_port_input,
            controller_port_input,
            port_error: None,
            kernel_running: false,
            kernel_version: String::new(),
            kernel_message: None,
            kernel_pid: 0,
            proxies: HashMap::new(),
            proxies_loaded: false,
            rules: Vec::new(),
            rules_loaded: false,
            conns: Connections::default(),
            logs: VecDeque::new(),
            log_filter: "all",
            delays: HashMap::new(),
            testing: HashSet::new(),
            importing: false,
            updating_profile: None,
            profile_error: None,
            confirm_delete: None,
            snackbar: None,
            snackbar_seq: 0,
            _subs: subs,
        };

        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update(cx, |this, cx| this.handle_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        if this.settings.auto_start {
            this.start_kernel();
        }
        this
    }

    fn target_scheme(&self) -> Scheme {
        let (id, _) = THEME_CHOICES[self.settings.theme.min(THEME_CHOICES.len() - 1)];
        id.scheme(
            if self.settings.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Contrast::Standard,
        )
    }

    fn prepare_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        set_motion_scheme(MotionScheme::Expressive);
        let scheme = self.target_scheme();
        let running = theme::advance_component_theme(scheme, 1.0, window, cx);
        if running && !self.theme_frame_pending {
            self.theme_frame_pending = true;
            let view = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.theme_frame_pending = false;
                    this.prepare_theme(window, cx);
                });
            });
        }
    }

    pub(crate) fn retheme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_settings();
        self.prepare_theme(window, cx);
        cx.notify();
    }

    pub(crate) fn cycle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = (self.settings.theme + 1) % THEME_CHOICES.len();
        self.retheme(window, cx);
    }

    pub(crate) fn toggle_dark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.dark = !self.settings.dark;
        self.retheme(window, cx);
    }

    pub(crate) fn persist_settings(&mut self) {
        if let Err(e) = save_settings(&self.core.data_dir, &self.settings) {
            self.show_snackbar(e);
        }
    }

    fn show_snackbar(&mut self, message: impl Into<String>) {
        self.snackbar_seq = self.snackbar_seq.wrapping_add(1);
        self.snackbar = Some((message.into(), self.snackbar_seq));
    }

    fn selected_profile(&self) -> Option<Profile> {
        let id = self.settings.selected_profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id).cloned()
    }

    pub(crate) fn start_kernel(&mut self) {
        self.kernel_message = None;
        let profile = self.selected_profile();
        self.core.start(self.settings.clone(), profile);
    }

    pub(crate) fn stop_kernel(&mut self) {
        self.core.stop();
    }

    pub(crate) fn restart_kernel(&mut self) {
        self.start_kernel();
    }

    pub(crate) fn refresh_configs(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.configs() {
                Ok(configs) => send_event(&tx, CoreEvent::Configs(configs)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("读取内核配置失败：{e}"))),
            });
        }
    }

    pub(crate) fn refresh_proxies(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.proxies() {
                Ok(proxies) => send_event(&tx, CoreEvent::Proxies(proxies)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("获取代理列表失败：{e}"))),
            });
        }
    }

    pub(crate) fn refresh_rules(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.rules() {
                Ok(rules) => send_event(&tx, CoreEvent::Rules(rules)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("获取规则失败：{e}"))),
            });
        }
    }

    pub(crate) fn refresh_connections(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.connections() {
                Ok(conns) => send_event(&tx, CoreEvent::Connections(conns)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("获取连接失败：{e}"))),
            });
        }
    }

    fn refresh_all(&mut self) {
        self.refresh_configs();
        self.refresh_proxies();
        self.refresh_rules();
    }

    pub(crate) fn set_mode(&mut self, mode: &str) {
        if self.settings.mode == mode {
            return;
        }
        self.settings.mode = mode.to_string();
        self.persist_settings();
        if self.kernel_running {
            if let Some(api) = self.core.api() {
                let tx = self.core.events.clone();
                let mode = mode.to_string();
                std::thread::spawn(
                    move || match api.patch_configs(serde_json::json!({ "mode": mode })) {
                        Ok(()) => {}
                        Err(e) => {
                            send_event(&tx, CoreEvent::Error(format!("切换模式失败：{e}")))
                        }
                    },
                );
            }
        }
    }

    pub(crate) fn select_proxy(&mut self, group: String, name: String) {
        if !self.kernel_running {
            return;
        }
        match self.proxies.get(&group) {
            Some(info)
                if info.kind == "Selector"
                    && info.now.as_deref() != Some(name.as_str()) =>
            {
                if let Some(api) = self.core.api() {
                    let tx = self.core.events.clone();
                    std::thread::spawn(move || match api.select_proxy(&group, &name) {
                        Ok(()) => send_event(&tx, CoreEvent::ProxySelected { group, name }),
                        Err(e) => {
                            send_event(&tx, CoreEvent::Error(format!("切换节点失败：{e}")))
                        }
                    });
                }
            }
            _ => {}
        }
    }

    pub(crate) fn test_group_delay(&mut self, group: String) {
        if self.testing.contains(&group) {
            return;
        }
        let Some(api) = self.core.api() else {
            self.show_snackbar("内核未运行，无法测速");
            return;
        };
        self.testing.insert(group.clone());
        let tx = self.core.events.clone();
        std::thread::spawn(move || match api.group_delay(
            &group,
            "https://www.gstatic.com/generate_204",
            5000,
        ) {
            Ok(delays) => send_event(&tx, CoreEvent::Delay { group, delays }),
            Err(e) => send_event(&tx, CoreEvent::DelayFailed { group, message: e }),
        });
    }

    pub(crate) fn import_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let url = self.sub_url.read(cx).value().as_ref().trim().to_string();
        if url.is_empty() {
            self.profile_error = Some("请输入订阅链接".into());
            self.show_snackbar("请输入订阅链接");
            cx.notify();
            return;
        }
        self.profile_error = None;
        self.importing = true;
        self.sub_url
            .update(cx, |state, cx| state.set_value("", window, cx));
        let tx = self.core.events.clone();
        let dir = self.core.data_dir.clone();
        std::thread::spawn(move || match download_profile(&dir, &url, None) {
            Ok(profile) => send_event(
                &tx,
                CoreEvent::Imported {
                    profile,
                    activate: true,
                },
            ),
            Err(e) => send_event(&tx, CoreEvent::Error(e)),
        });
        cx.notify();
    }

    pub(crate) fn apply_profile(&mut self, index: usize) {
        let Some(profile) = self.profiles.get(index).cloned() else {
            return;
        };
        if self.settings.selected_profile.as_deref() == Some(profile.id.as_str()) {
            return;
        }
        self.settings.selected_profile = Some(profile.id.clone());
        self.persist_settings();
        if self.kernel_running {
            self.core
                .reload_config(self.settings.clone(), Some(profile.clone()));
        }
        self.show_snackbar(format!("已切换到订阅「{}」", profile.name));
    }

    pub(crate) fn update_profile(&mut self, index: usize) {
        let Some(profile) = self.profiles.get(index).cloned() else {
            return;
        };
        if self.updating_profile.is_some() {
            return;
        }
        self.updating_profile = Some(profile.id.clone());
        let tx = self.core.events.clone();
        let dir = self.core.data_dir.clone();
        std::thread::spawn(
            move || match download_profile(&dir, &profile.url, Some(&profile)) {
                Ok(updated) => send_event(&tx, CoreEvent::Updated { profile: updated }),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("更新订阅失败：{e}"))),
            },
        );
    }

    fn delete_profile(&mut self, profile: Profile) {
        self.profiles.retain(|p| p.id != profile.id);
        let _ = save_profiles(&self.core.data_dir, &self.profiles);
        let _ = fs::remove_file(profile.yaml_path(&self.core.data_dir));
        let was_selected = self.settings.selected_profile.as_deref() == Some(profile.id.as_str());
        if was_selected {
            self.settings.selected_profile = None;
            self.persist_settings();
            if self.kernel_running {
                self.core.reload_config(self.settings.clone(), None);
            }
        }
        self.show_snackbar(format!("已删除订阅「{}」", profile.name));
    }

    pub(crate) fn apply_ports(&mut self, cx: &mut Context<Self>) {
        let mixed_raw = self.mixed_port_input.read(cx).value().as_ref().to_string();
        let ctrl_raw = self
            .controller_port_input
            .read(cx)
            .value()
            .as_ref()
            .to_string();
        let mixed = parse_port(&mixed_raw);
        let ctrl = parse_port(&ctrl_raw);
        match (mixed, ctrl) {
            (Some(m), Some(c)) if m == c => {
                self.port_error = Some("混合端口与控制端口不能相同".into());
                self.show_snackbar("混合端口与控制端口不能相同");
            }
            (Some(m), Some(c)) => {
                self.settings.mixed_port = m;
                self.settings.controller_port = c;
                self.port_error = None;
                self.persist_settings();
                if self.settings.system_proxy {
                    if let Err(e) = system_proxy::apply(true, m) {
                        self.show_snackbar(format!("更新系统代理端口失败：{e}"));
                    }
                }
                if self.kernel_running {
                    self.start_kernel();
                    self.show_snackbar("端口已保存，正在重启内核…");
                } else {
                    self.show_snackbar("端口已保存，启动内核后生效");
                }
            }
            _ => {
                self.port_error = Some("端口必须是 1024–65535 之间的数字".into());
                self.show_snackbar("端口必须是 1024–65535 之间的数字");
            }
        }
    }

    pub(crate) fn set_allow_lan(&mut self, on: bool) {
        if self.settings.allow_lan == on {
            return;
        }
        self.settings.allow_lan = on;
        self.persist_settings();
        if self.kernel_running {
            self.start_kernel();
            self.show_snackbar("已保存，正在重启内核…");
        }
    }

    pub(crate) fn set_tun(&mut self, on: bool) {
        if self.settings.tun == on {
            return;
        }
        self.settings.tun = on;
        self.persist_settings();
        if self.kernel_running {
            self.start_kernel();
            self.show_snackbar(if on {
                "TUN 已开启，正在重启内核…"
            } else {
                "TUN 已关闭，正在重启内核…"
            });
        }
    }

    pub(crate) fn set_system_proxy(&mut self, on: bool) {
        match system_proxy::apply(on, self.settings.mixed_port) {
            Ok(()) => {
                self.settings.system_proxy = on;
                self.persist_settings();
                self.show_snackbar(if on {
                    format!("系统代理已开启：127.0.0.1:{}", self.settings.mixed_port)
                } else {
                    "系统代理已关闭".into()
                });
            }
            Err(e) => self.show_snackbar(format!("设置系统代理失败：{e}")),
        }
    }

    pub(crate) fn close_connection(&mut self, id: String) {
        self.conns.connections.retain(|c| c.id != id);
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || {
                if let Err(e) = api.close_connection(&id) {
                    send_event(&tx, CoreEvent::Error(format!("关闭连接失败：{e}")));
                }
            });
        }
    }

    pub(crate) fn close_all_connections(&mut self) {
        self.conns.connections.clear();
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || {
                if let Err(e) = api.close_all_connections() {
                    send_event(&tx, CoreEvent::Error(format!("关闭全部连接失败：{e}")));
                }
            });
        }
    }

    pub(crate) fn open_data_dir(&self) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe")
            .arg(&self.core.data_dir)
            .spawn();
        #[cfg(not(windows))]
        let _ = &self.core.data_dir;
    }

    fn handle_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        let mut notify = true;
        match event {
            CoreEvent::KernelStarted { version, pid } => {
                self.kernel_running = true;
                self.kernel_version = version;
                self.kernel_pid = pid;
                self.kernel_message = None;
                self.proxies_loaded = false;
                self.rules_loaded = false;
                if self.settings.system_proxy {
                    if let Err(e) = system_proxy::apply(true, self.settings.mixed_port) {
                        self.kernel_message = Some(format!("重新应用系统代理失败：{e}"));
                    }
                }
                self.refresh_all();
            }
            CoreEvent::KernelFailed { message } => {
                self.kernel_running = false;
                self.kernel_pid = 0;
                self.kernel_message = Some(message.clone());
                self.proxies.clear();
                self.rules.clear();
                self.conns = Connections::default();
                self.testing.clear();
                self.show_snackbar(format!("内核启动失败：{}", truncate(&message, 120)));
            }
            CoreEvent::KernelStopped { message } => {
                self.kernel_running = false;
                self.kernel_pid = 0;
                self.proxies.clear();
                self.rules.clear();
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.conns = Connections::default();
                self.testing.clear();
                if !message.is_empty() {
                    self.kernel_message = Some(message.clone());
                    self.show_snackbar(message);
                }
            }
            CoreEvent::Configs(configs) => {
                if matches!(configs.mode.as_str(), "rule" | "global" | "direct") {
                    self.settings.mode = configs.mode;
                }
            }
            CoreEvent::Proxies(proxies) => {
                self.proxies = proxies;
                self.proxies_loaded = true;
                self.testing.clear();
            }
            CoreEvent::Rules(rules) => {
                self.rules = rules;
                self.rules_loaded = true;
            }
            CoreEvent::Connections(conns) => {
                self.conns = conns;
            }
            CoreEvent::Log(entry) => {
                self.logs.push_back(entry);
                while self.logs.len() > 600 {
                    self.logs.pop_front();
                }
                notify = self.page == "logs";
            }
            CoreEvent::Delay { group, delays } => {
                self.testing.remove(&group);
                for (name, delay) in delays {
                    self.delays.insert(name, delay);
                }
            }
            CoreEvent::DelayFailed { group, message } => {
                self.testing.remove(&group);
                self.show_snackbar(format!("测速失败：{}", truncate(&message, 120)));
            }
            CoreEvent::Reloaded => {
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.delays.clear();
                self.show_snackbar("配置已重新加载");
                self.refresh_all();
            }
            CoreEvent::Error(message) => {
                if self.importing {
                    self.profile_error = Some(message.clone());
                }
                self.importing = false;
                self.updating_profile = None;
                self.show_snackbar(message);
            }
            CoreEvent::Imported { profile, activate } => {
                self.importing = false;
                self.profile_error = None;
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                } else {
                    self.profiles.push(profile.clone());
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.show_snackbar(format!(
                    "已导入订阅「{}」（{} 个节点）",
                    profile.name, profile.proxies
                ));
                if activate {
                    self.settings.selected_profile = Some(profile.id.clone());
                    self.persist_settings();
                    if self.kernel_running {
                        self.core
                            .reload_config(self.settings.clone(), Some(profile));
                    } else {
                        self.show_snackbar(format!(
                            "已选择订阅「{}」，启动内核后生效",
                            profile.name
                        ));
                    }
                }
            }
            CoreEvent::Updated { profile } => {
                self.updating_profile = None;
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.show_snackbar(format!(
                    "订阅「{}」已更新（{} 个节点）",
                    profile.name, profile.proxies
                ));
                if self.settings.selected_profile.as_deref() == Some(profile.id.as_str())
                    && self.kernel_running
                {
                    self.core
                        .reload_config(self.settings.clone(), Some(profile));
                }
            }
            CoreEvent::ProxySelected { group, name } => {
                if let Some(info) = self.proxies.get_mut(&group) {
                    info.now = Some(name);
                }
                self.refresh_proxies();
            }
        }
        if notify {
            cx.notify();
        }
    }

    fn render_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = PAGES
            .iter()
            .map(|p| NavItem::new(p.id, p.label, NavIcon::symbol(sym(p.icon))))
            .collect::<Vec<_>>();
        NavigationRail::new("myhomo-rail", "MyHomo 导航")
            .items(items)
            .selected(self.page)
            .expanded(self.rail_expanded)
            .menu(
                IconButton::new(
                    "rail-toggle",
                    icon(if self.rail_expanded { "menu_open" } else { "menu" }),
                    "折叠或展开导航栏",
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.rail_expanded = !this.rail_expanded;
                    cx.notify();
                })),
            )
            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                if let Some(page) = PAGES.iter().find(|p| p.id == value.as_ref()) {
                    this.page = page.id;
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> TitleBar {
        let role = if self.kernel_running {
            ColorRole::SUCCESS
        } else {
            ColorRole::ERROR
        };
        let status = if self.kernel_running {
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
        let (_, theme_name) = THEME_CHOICES[self.settings.theme.min(THEME_CHOICES.len() - 1)];
        let title_sub = format!(
            "mihomo 控制台 · {theme_name} · {}",
            if self.settings.dark { "深色" } else { "浅色" }
        );

        TitleBar::new("app-titlebar", px(TITLE_BAR_HEIGHT), caption_labels())
            .w_full()
            .bg(color(ColorRole::SURFACE))
            .border_b_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .gap(rem(12.))
            .child(typed("MyHomo", TypeRole::TitleMedium))
            .child(
                typed(title_sub, TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT)),
            )
            .child(
                div()
                    .w(rem(1.))
                    .h(rem(16.))
                    .bg(color(ColorRole::OUTLINE_VARIANT)),
            )
            .child(status_badge(status, role))
            .child(div().flex_1())
            .child(title_bar_control(MaterialButton::from(
                IconButton::new("top-theme-cycle", icon("palette"), "切换主题配色")
                    .variant(IconButtonVariant::Standard)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.cycle_theme(window, cx);
                    })),
            )))
            .child(title_bar_control(MaterialButton::from(
                IconButton::new(
                    "top-dark-toggle",
                    icon(if self.settings.dark {
                        "light_mode"
                    } else {
                        "dark_mode"
                    }),
                    "切换深浅色",
                )
                .variant(IconButtonVariant::Tonal)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.toggle_dark(window, cx);
                })),
            )))
    }

    fn render_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = cx.weak_entity();
        let mut out = Vec::new();

        let delete_open = self.confirm_delete.is_some();
        let delete_text = self
            .confirm_delete
            .as_ref()
            .map(|p| format!("将删除订阅「{}」及其本地配置文件，此操作不可撤销。", p.name))
            .unwrap_or_default();
        out.push(
            MaterialDialog::new("delete-profile-dialog")
                .modal(delete_open)
                .icon(icon("delete"))
                .headline("删除订阅？")
                .supporting_text(delete_text)
                .action(
                    material_button("delete-cancel", ButtonVariant::Text)
                        .child("取消")
                        .on_click({
                            let view = view.clone();
                            move |_: &ClickEvent, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.confirm_delete = None;
                                    cx.notify();
                                });
                            }
                        }),
                )
                .action(
                    material_button("delete-confirm", ButtonVariant::Filled)
                        .tone(ButtonTone::Danger)
                        .child("删除")
                        .on_click({
                            let view = view.clone();
                            move |_: &ClickEvent, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(profile) = this.confirm_delete.take() {
                                        this.delete_profile(profile);
                                    }
                                    cx.notify();
                                });
                            }
                        }),
                )
                .dismiss_on_scrim(true)
                .dismiss_on_escape(true)
                .on_dismiss({
                    let view = view.clone();
                    move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.confirm_delete = None;
                            cx.notify();
                        });
                    }
                })
                .into_any_element(),
        );

        let open = self.snackbar.is_some();
        let (message, seq) = self
            .snackbar
            .as_ref()
            .map(|(m, s)| (m.clone(), *s))
            .unwrap_or_else(|| (String::new(), self.snackbar_seq));
        out.push(
            Snackbar::new(("myhomo-snackbar", seq), message)
                .open(open)
                .duration(SnackbarDuration::Short)
                .position(SnackbarPosition::Center)
                .close("关闭", {
                    let view = view.clone();
                    move |_: &ClickEvent, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.snackbar = None;
                            cx.notify();
                        });
                    }
                })
                .on_dismiss({
                    let view = view.clone();
                    move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.snackbar = None;
                            cx.notify();
                        });
                    }
                })
                .into_any_element(),
        );
        out
    }

    fn render_current_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.page {
            "profiles" => self.page_profiles(cx),
            "rules" => self.page_rules(cx),
            "connections" => self.page_connections(cx),
            "logs" => self.page_logs(cx),
            "settings" => self.page_settings(cx),
            _ => self.page_proxies(cx),
        }
    }
}

fn parse_port(value: &str) -> Option<u16> {
    value.trim().parse::<u16>().ok().filter(|p| *p >= 1024)
}

impl Render for Myhomo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.render_current_page(cx);
        let titlebar = self.render_titlebar(cx);
        let rail = self.render_rail(cx);
        let overlays = self.render_overlays(cx);
        let page_index = PAGES
            .iter()
            .position(|p| p.id == self.page)
            .unwrap_or(0);
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(color(ColorRole::SURFACE))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(titlebar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(rail)
                    .child(
                        div()
                            .id(("myhomo-content", page_index))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(rem(1040.))
                                    .mx_auto()
                                    .flex()
                                    .flex_col()
                                    .gap(rem(20.))
                                    .px(rem(32.))
                                    .py(rem(24.))
                                    .child(page),
                            ),
                    ),
            )
            .children(overlays)
    }
}
