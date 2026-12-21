use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui_kit::base::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::Scheme;
use gpui_kit_material::color::themes::{Contrast, ThemeId, ThemeMode};
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::prelude::*;
use gpui_kit_material::theme;
use gpui_kit_material::tokens::{elevation, shape::RADIUS_LARGE};

use crate::backend::api::{
    Connections, DelayHistory, LogEntry, ProxyInfo, ProxyProvider, RuleItem, RuleProvider,
};
use crate::backend::config::{
    Profile, Settings, data_dir, download_profile, import_local_profile as import_local_file,
    load_profiles, load_settings, save_profile_text, save_profiles, save_settings,
};
use crate::backend::file_dialog;
use crate::backend::helper;
use crate::backend::kernel::{Core, CoreEvent, send_event, validate_config_text};
use crate::backend::system_proxy;
use crate::ui::*;

/// Keeps the component code editor's ground and gutter colours in step with
/// the painted Material scheme, including while a theme transition runs.
pub(crate) fn sync_component_highlight_theme(cx: &mut App) {
    let highlight = crate::yaml::highlight_theme();
    let changed = {
        let current = &gpui_kit::component::Theme::global(cx).highlight_theme;
        current.name != highlight.name
            || current.style.editor_background != highlight.style.editor_background
            || current.style.editor_foreground != highlight.style.editor_foreground
            || current.style.editor_active_line != highlight.style.editor_active_line
            || current.style.editor_gutter_background != highlight.style.editor_gutter_background
    };
    if changed {
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.highlight_theme = std::sync::Arc::new(highlight);
        });
    }
}

pub(crate) struct PageDef {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

pub(crate) const PAGES: [PageDef; 7] = [
    PageDef { id: "home", label: "首页", icon: "home" },
    PageDef { id: "groups", label: "代理组", icon: "hub" },
    PageDef { id: "profiles", label: "订阅", icon: "cloud_download" },
    PageDef { id: "rules", label: "规则", icon: "rule" },
    PageDef { id: "connections", label: "连接", icon: "swap_vert" },
    PageDef { id: "logs", label: "日志", icon: "receipt_long" },
    PageDef { id: "settings", label: "设置", icon: "settings" },
];

/// The preset themes the appearance settings offer, with their places in
/// the settings file. The first six are the ones the first release had, in
/// its order, so a saved place still names the same theme; the rest follow
/// the library's order.
pub(crate) const THEMES: [(ThemeId, &str); 20] = [
    (ThemeId::Baseline, "Baseline"),
    (ThemeId::Ocean, "Ocean"),
    (ThemeId::Forest, "Forest"),
    (ThemeId::Sunset, "Sunset"),
    (ThemeId::Vibrant, "Vibrant"),
    (ThemeId::Monochrome, "Monochrome"),
    (ThemeId::Autumn, "Autumn"),
    (ThemeId::Brownbeige, "Brownbeige"),
    (ThemeId::Content, "Content"),
    (ThemeId::Desert, "Desert"),
    (ThemeId::Expressive, "Expressive"),
    (ThemeId::Fidelity, "Fidelity"),
    (ThemeId::FruitSalad, "FruitSalad"),
    (ThemeId::Highcontrast, "Highcontrast"),
    (ThemeId::Neutral, "Neutral"),
    (ThemeId::Rainbow, "Rainbow"),
    (ThemeId::Sageivory, "Sageivory"),
    (ThemeId::Spring, "Spring"),
    (ThemeId::Summer, "Summer"),
    (ThemeId::Tealcaramel, "Tealcaramel"),
];

/// The theme of a window's pages: the system's, or one of the two.
pub(crate) const APPEARANCES: [(&str, &str, &str); 3] = [
    ("system", "跟随系统", "brightness_auto"),
    ("light", "浅色", "light_mode"),
    ("dark", "深色", "dark_mode"),
];

/// The outbound modes the kernel takes, with their names and symbols.
pub(crate) const MODES: [(&str, &str, &str); 3] = [
    ("rule", "规则", "call_split"),
    ("global", "全局", "public"),
    ("direct", "直连", "bolt"),
];

pub(crate) fn mode_label(mode: &str) -> &'static str {
    MODES
        .iter()
        .find(|(id, ..)| *id == mode)
        .map(|(_, label, _)| *label)
        .unwrap_or("规则")
}

/// 延迟测试的默认地址与超时。
pub(crate) const DELAY_TEST_URL: &str = "https://www.gstatic.com/generate_204";
const DELAY_TIMEOUT_MS: u32 = 5000;
/// 一组同时测速的节点数。
const GROUP_TEST_WORKERS: usize = 8;

/// 内核列出的代理组类型。
pub(crate) fn is_group(info: &ProxyInfo) -> bool {
    matches!(
        info.kind.as_str(),
        "Selector" | "URLTest" | "Smart" | "Fallback" | "LoadBalance" | "Relay"
    )
}

/// 内置出站里无法测延迟的类型，超时说明不了什么。
pub(crate) fn unprobeable_kind(kind: &str) -> bool {
    matches!(
        kind,
        "Direct" | "Reject" | "RejectDrop" | "Pass" | "PassRule" | "Rematch" | "Compatible" | "Dns"
    )
}

/// A category of the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsPane {
    Kernel,
    System,
    Appearance,
    About,
}

impl SettingsPane {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Kernel => "内核",
            Self::System => "系统设置",
            Self::Appearance => "外观",
            Self::About => "关于",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Kernel => "memory",
            Self::System => "public",
            Self::Appearance => "palette",
            Self::About => "info",
        }
    }

    pub(crate) fn tint(self) -> Tint {
        match self {
            Self::Kernel => Tint::Blue,
            Self::System => Tint::Teal,
            Self::Appearance => Tint::Orange,
            Self::About => Tint::Amber,
        }
    }
}

/// 订阅页的子视图：列表、配置文件查看/编辑、配置提供者、运行时配置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProfilesView {
    List,
    Config(String),
    Providers,
    Runtime,
}

/// A line of the kernel's log with the time it reached the app: the kernel
/// does not stamp its lines.
pub(crate) struct LogLine {
    pub id: u64,
    pub at: String,
    pub entry: LogEntry,
}

/// The range the log retention setting accepts.
pub(crate) const LOG_LIMIT_MIN: usize = 10;
pub(crate) const LOG_LIMIT_MAX: usize = 100_000;

/// Parses the retention field: a whole number in the accepted range.
pub(crate) fn parse_log_limit(text: &str) -> Result<usize, &'static str> {
    match text.trim().parse::<usize>() {
        Ok(value) if (LOG_LIMIT_MIN..=LOG_LIMIT_MAX).contains(&value) => Ok(value),
        _ => Err("请输入 10–100000 之间的整数"),
    }
}

/// The scroll position of what each page scrolls, kept between renders.
#[derive(Default)]
pub(crate) struct Scrolls {    pub home: ScrollHandle,
    pub groups: ScrollHandle,
    /// The horizontal strip of group tabs on the paged proxy groups page.
    pub groups_tabs: ScrollHandle,
    pub profiles: ScrollHandle,
    /// 订阅页内：配置文件查看/编辑、配置提供者、运行时配置。
    pub profile_config: ScrollHandle,
    pub providers: ScrollHandle,
    pub runtime_config: ScrollHandle,
    pub rules: ScrollHandle,
    pub connections: ScrollHandle,
    /// The log console, inside the logs page.
    pub logs: ScrollHandle,
    /// The settings index, and the pane shown beside it.
    pub settings: ScrollHandle,
    pub pane: ScrollHandle,
}

fn caption_labels() -> CaptionLabels {
    CaptionLabels {
        minimize: "最小化".into(),
        maximize: "最大化".into(),
        restore: "还原".into(),
        close: "关闭".into(),
    }
}

/// The local time of day, as HH:MM:SS.
fn clock_text() -> String {
    #[cfg(windows)]
    let (hour, minute, second) = {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut now) };
        (now.wHour, now.wMinute, now.wSecond)
    };
    #[cfg(not(windows))]
    let (hour, minute, second) = {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (
            (secs / 3600 % 24) as u16,
            (secs / 60 % 60) as u16,
            (secs % 60) as u16,
        )
    };
    format!("{hour:02}:{minute:02}:{second:02}")
}

pub struct Myhomo {
    /// The view's own focus, so a click on empty space leaves text fields.
    focus: FocusHandle,
    pub(crate) page: &'static str,
    /// The content pane's size, for the pages' breakpoints.
    pub(crate) width: f32,
    pub(crate) height: f32,
    theme_frame_pending: bool,
    /// Whether the expanded rail floats over the content: what its menu
    /// button opens in a window too narrow to keep it beside the content.
    rail_modal: bool,
    /// Whether the accent menu is open.
    pub(crate) theme_menu_open: bool,

    pub(crate) core: Arc<Core>,
    pub(crate) settings: Settings,
    pub(crate) profiles: Vec<Profile>,
    /// 订阅页当前显示的子视图。
    pub(crate) profiles_view: ProfilesView,

    pub(crate) sub_url: Entity<InputState>,
    pub(crate) local_path: Entity<InputState>,
    pub(crate) editor_text: Entity<EditorState>,
    pub(crate) rules_query: Entity<InputState>,
    pub(crate) proxies_query: Entity<InputState>,
    pub(crate) logs_query: Entity<InputState>,
    /// 日志页“排除匹配”规则输入框。
    pub(crate) logs_hide_query: Entity<InputState>,
    /// 日志页保留条数输入框。
    pub(crate) logs_limit_input: Entity<InputState>,
    /// Whether the proxy-group options menu is open.
    pub(crate) group_options_open: bool,
    pub(crate) mixed_port_input: Entity<InputState>,
    pub(crate) controller_port_input: Entity<InputState>,
    /// 端口是否处于编辑模式（常态显示当前值，编辑时显示输入框与保存行）。
    pub(crate) ports_editing: bool,
    port_focus: bool,
    pub(crate) port_error: Option<String>,
    /// Whether the import dialog is showing, and whether its field still
    /// needs the focus once the dialog is in the tree.
    pub(crate) import_open: bool,
    import_focus: bool,
    /// 本地配置文件导入对话框。
    pub(crate) local_open: bool,
    local_focus: bool,
    pub(crate) local_importing: bool,
    /// 系统文件选择对话框正在后台线程中打开。
    pub(crate) local_browsing: bool,
    /// 对话框选中的路径，等下一帧拿到 window 后写进输入框。
    pending_local_path: Option<String>,
    pub(crate) local_error: Option<String>,

    /// 配置文件查看与编辑。
    pub(crate) config_text: String,
    /// 配置文件文本的 YAML 高亮结果，随文本一起更新。
    pub(crate) config_yaml: crate::yaml::Document,
    pub(crate) config_editing: bool,
    config_focus: bool,
    pub(crate) config_saving: bool,
    pub(crate) config_error: Option<String>,
    /// 运行时配置（runtime.yaml）只读文本、高亮结果与读取错误。
    pub(crate) runtime_text: String,
    pub(crate) runtime_yaml: crate::yaml::Document,
    pub(crate) runtime_error: Option<String>,

    pub(crate) kernel_running: bool,
    /// Between a start asked for and the kernel answering, or failing to.
    pub(crate) kernel_starting: bool,
    pub(crate) kernel_version: String,
    pub(crate) kernel_message: Option<String>,
    pub(crate) kernel_pid: u32,
    pub(crate) kernel_warnings: Vec<String>,
    pub(crate) helper_ready: bool,
    /// 已安装的 Helper 能响应，但其构建标识与当前应用不同，需要更新。
    pub(crate) helper_outdated: bool,
    pub(crate) helper_busy: bool,

    pub(crate) proxies: HashMap<String, ProxyInfo>,
    pub(crate) proxies_loaded: bool,
    /// The groups in the order the subscription lists them.
    pub(crate) group_order: Vec<String>,
    /// Groups the user has unfolded on the proxy groups page. They start
    /// collapsed.
    pub(crate) expanded_groups: HashSet<String>,
    /// The group selected on the paged (tab) view of the proxy groups page.
    pub(crate) groups_tab: String,
    pub(crate) rules: Vec<RuleItem>,
    pub(crate) rules_loaded: bool,
    /// The rule sets the rules refer to, in the order the rules first use them.
    pub(crate) rule_providers: Vec<RuleProvider>,
    pub(crate) rule_providers_loaded: bool,
    /// The proxy providers of the current config, in name order.
    pub(crate) proxy_providers: Vec<ProxyProvider>,
    pub(crate) proxy_providers_loaded: bool,
    pub(crate) proxy_provider_updating: Option<String>,
    /// The rule provider being fetched again.
    pub(crate) rule_set_updating: Option<String>,
    pub(crate) conns: Connections,
    /// Throughput in bytes per second, smoothed over the last polls.
    pub(crate) rate_down: f64,
    pub(crate) rate_up: f64,
    traffic_mark: Option<(Instant, u64, u64)>,
    pub(crate) logs: VecDeque<LogLine>,
    pub(crate) log_filter: &'static str,
    /// 日志页设置 Side sheet 是否展开。
    pub(crate) log_settings_open: bool,
    /// 日志页来源 Select 是否展开。
    pub(crate) log_source_open: bool,
    /// 日志页来源类型筛选；`None` 为全部来源。
    pub(crate) log_source: Option<String>,
    /// 日志页是否暂停接收/显示新日志。
    pub(crate) log_paused: bool,
    /// 最近一次在日志区右键时选中的文本，供右键菜单复制。
    pub(crate) log_context_selection: String,
    /// Whether the log console follows its newest lines.
    pub(crate) log_follow: bool,
    /// How many lines the console had drawn when it last read its scroll
    /// position: a line arrived since when the counts differ.
    pub(crate) logs_rendered: usize,
    /// 下一条日志的稳定编号，用于日志行的按键状态与文本选择。
    logs_next_id: u64,
    /// The console's scroll offset at its last render: moved without new
    /// lines, the user scrolled, which decides whether it follows.
    pub(crate) logs_scroll_y: f32,
    /// The console's maximum scroll offset at its last render, so layout
    /// changes (a panel opening, a filter narrowing the list) are not taken
    /// for the reader scrolling.
    pub(crate) logs_max_scroll_y: f32,
    /// 不在内核代理列表里的节点最近一次测速的延迟（毫秒）；0 表示超时或失败。
    pub(crate) delays: HashMap<String, u32>,
    /// 正在测速的代理组；全部测速时排队逐组进行。
    pub(crate) testing: HashSet<String>,
    /// 正在测速的叶子节点名。
    pub(crate) testing_nodes: HashSet<String>,
    /// 等待轮到测速的代理组。
    group_test_queue: Vec<String>,
    /// 本轮“全部测速”已经测过的叶子节点，避免同一节点被多个组重复测速。
    all_tested: HashSet<String>,

    pub(crate) importing: bool,
    pub(crate) updating_profile: Option<String>,
    pub(crate) profile_error: Option<String>,

    pub(crate) confirm_delete: Option<Profile>,
    /// Whether the removal of the Helper service is being confirmed.
    pub(crate) confirm_uninstall_helper: bool,
    pub(crate) snackbar: Option<(String, u64)>,
    pub(crate) snackbar_seq: u64,

    pub(crate) settings_pane: SettingsPane,
    /// Whether a pane is open in the one-pane layout; the two-pane layout
    /// always shows the selected one.
    pub(crate) settings_pane_open: bool,
    /// The pane, if any, whose scroll position the page last showed.
    pub(crate) pane_shown: Option<SettingsPane>,
    pub(crate) scrolls: Scrolls,
    /// The floating rail, which holds the focus while it is open.
    rail_focus: FocusHandle,
    /// 窗口位置与大小有变化，等待合并写入设置文件。
    window_geom_dirty: bool,
    window_geom_scheduled: bool,
    /// 触屏指针监听，随视图存活。
    _touch_hook: crate::backend::touch::TouchHook,

    _subs: Vec<Subscription>,
}

impl Myhomo {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start_on_launch = std::env::args().any(|arg| arg == "--start-kernel");
        let data_dir = data_dir();
        let _ = fs::create_dir_all(&data_dir);
        let settings = load_settings(&data_dir);
        let profiles = load_profiles(&data_dir);

        let sub_url = cx.new(|cx| InputState::new(window, cx));
        let local_path = cx.new(|cx| {
            InputState::new(window, cx).placeholder(r"C:\path\to\config.yaml")
        });
        let editor_text = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language("yaml")
                .folding(false)
                .auto_close(false)
                .smart_indent(false)
                .searchable(false);
            state.set_highlighter_factory(crate::yaml::highlighter_factory(), cx);
            state
        });
        let rules_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索域名、类型或策略"));
        let proxies_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索代理组或节点"));
        let logs_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索日志"));
        let logs_hide_query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("排除规则（正则）")
                .default_value(settings.log_hide_regex.clone())
        });
        let logs_limit_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("600")
                .default_value(settings.log_limit.to_string())
        });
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
            cx.observe(&proxies_query, |_, _, cx| cx.notify()),
            cx.observe(&logs_query, |this, _, cx| {
                if this.log_follow {
                    this.scrolls.logs.set_offset(Point::default());
                }
                cx.notify();
            }),
            cx.observe(&logs_hide_query, |this, _, cx| {
                let value = this.logs_hide_query.read(cx).value().to_string();
                if this.settings.log_hide_regex != value {
                    this.settings.log_hide_regex = value;
                    this.persist_settings();
                }
                if this.log_follow {
                    this.scrolls.logs.set_offset(Point::default());
                }
                cx.notify();
            }),
            cx.observe(&logs_limit_input, |this, _, cx| {
                let value = this.logs_limit_input.read(cx).value().to_string();
                if let Ok(limit) = parse_log_limit(&value) {
                    if this.settings.log_limit != limit {
                        this.settings.log_limit = limit;
                        while this.logs.len() > limit {
                            this.logs.pop_back();
                        }
                        this.persist_settings();
                        if this.log_follow && !this.log_paused {
                            this.scrolls.logs.set_offset(Point::default());
                        }
                    }
                }
                cx.notify();
            }),
            cx.subscribe_in(
                &sub_url,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } if this.import_open => this.import_profile(cx),
                    // An edit answers the error under the field. The input also
                    // reports focus and its own redraws; those must not clear
                    // an error just shown.
                    InputEvent::Change if this.profile_error.take().is_some() => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &local_path,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } if this.local_open => {
                        this.import_local_profile(cx)
                    }
                    InputEvent::Change if this.local_error.take().is_some() => cx.notify(),
                    _ => {}
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                // The system's dark or light matters only while followed.
                if this.settings.follow_system {
                    this.prepare_theme(window, cx);
                    cx.notify();
                }
            }),
        ];

        let touch_hook = crate::backend::touch::attach(window, cx);
        let helper_probe = helper::probe();
        let mut this = Self {
            focus: cx.focus_handle(),
            page: "home",
            width: 0.,
            height: 0.,
            theme_frame_pending: false,
            rail_modal: false,
            theme_menu_open: false,
            core,
            settings,
            profiles,
            profiles_view: ProfilesView::List,
            sub_url,
            local_path,
            editor_text,
            rules_query,
            proxies_query,
            logs_query,
            logs_hide_query,
            logs_limit_input,
            group_options_open: false,
            mixed_port_input,
            controller_port_input,
            ports_editing: false,
            port_focus: false,
            port_error: None,
            import_open: false,
            import_focus: false,
            local_open: false,
            local_focus: false,
            local_importing: false,
            local_browsing: false,
            pending_local_path: None,
            local_error: None,
            config_text: String::new(),
            config_yaml: crate::yaml::Document::default(),
            config_editing: false,
            config_focus: false,
            config_saving: false,
            config_error: None,
            runtime_text: String::new(),
            runtime_yaml: crate::yaml::Document::default(),
            runtime_error: None,
            kernel_running: false,
            kernel_starting: false,
            kernel_version: String::new(),
            kernel_message: None,
            kernel_pid: 0,
            kernel_warnings: Vec::new(),
            helper_ready: helper_probe.ready,
            helper_outdated: helper_probe.ready && !helper_probe.current,
            helper_busy: false,
            proxies: HashMap::new(),
            proxies_loaded: false,
            group_order: Vec::new(),
            expanded_groups: HashSet::new(),
            groups_tab: String::new(),
            rules: Vec::new(),
            rules_loaded: false,
            rule_providers: Vec::new(),
            rule_providers_loaded: false,
            proxy_providers: Vec::new(),
            proxy_providers_loaded: false,
            proxy_provider_updating: None,
            rule_set_updating: None,
            conns: Connections::default(),
            rate_down: 0.,
            rate_up: 0.,
            traffic_mark: None,
            logs: VecDeque::new(),
            log_filter: "all",
            log_settings_open: false,
            log_source_open: false,
            log_source: None,
            log_paused: false,
            log_context_selection: String::new(),
            log_follow: true,
            logs_rendered: 0,
            logs_next_id: 0,
            logs_scroll_y: 0.,
            logs_max_scroll_y: 0.,
            delays: HashMap::new(),
            testing: HashSet::new(),
            testing_nodes: HashSet::new(),
            group_test_queue: Vec::new(),
            all_tested: HashSet::new(),
            importing: false,
            updating_profile: None,
            profile_error: None,
            confirm_delete: None,
            confirm_uninstall_helper: false,
            snackbar: None,
            snackbar_seq: 0,
            settings_pane: SettingsPane::Kernel,
            settings_pane_open: false,
            pane_shown: None,
            scrolls: Scrolls::default(),
            rail_focus: cx.focus_handle(),
            window_geom_dirty: false,
            window_geom_scheduled: false,
            _touch_hook: touch_hook,
            _subs: subs,
        };

        let geom_sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.remember_window_bounds(window, cx, false);
        });
        this._subs.push(geom_sub);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.remember_window_bounds(window, cx, true);
            });
            // 仅关闭按钮与 Alt+F4 隐藏到托盘；最小化保持普通最小化，退出由托盘菜单或系统注销触发。
            crate::backend::tray::hide_window(window);
            false
        });

        let tray_events = crate::backend::tray::start();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = tray_events.recv().await {
                match event {
                    crate::backend::tray::TrayEvent::Show => {
                        let _ = cx.update(|window, _| crate::backend::tray::show_window(window));
                    }
                    crate::backend::tray::TrayEvent::Quit => {
                        let _ = cx.update(|window, app| {
                            let _ = this.update(app, |this, cx| {
                                this.remember_window_bounds(window, cx, true);
                                this.persist_settings();
                            });
                            app.quit();
                        });
                        break;
                    }
                }
            }
        })
        .detach();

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

        if this.settings.auto_start || start_on_launch {
            this.start_kernel();
        }
        this
    }

    /// The theme's place in `THEMES`, whatever the settings file says.
    pub(crate) fn theme_place(&self) -> usize {
        self.settings.theme.min(THEMES.len() - 1)
    }

    /// The appearance setting: `system`, `light` or `dark`.
    pub(crate) fn appearance(&self) -> &'static str {
        if self.settings.follow_system {
            "system"
        } else if self.settings.dark {
            "dark"
        } else {
            "light"
        }
    }

    /// The scheme the interface is drawn in: the one chosen, or the system's.
    pub(crate) fn theme_mode(&self, cx: &App) -> ThemeMode {
        let dark = if self.settings.follow_system {
            theme::system_dark(cx)
        } else {
            self.settings.dark
        };
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        }
    }

    fn target_scheme(&self, cx: &App) -> Scheme {
        THEMES[self.theme_place()]
            .0
            .scheme(self.theme_mode(cx), Contrast::Standard)
    }

    fn prepare_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        set_motion_scheme(MotionScheme::Expressive);
        let scheme = self.target_scheme(cx);
        let running = theme::advance_component_theme(scheme, 1.0, window, cx);
        sync_component_highlight_theme(cx);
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

    /// `appearance` is one of `APPEARANCES`: the system's, or a fixed one.
    pub(crate) fn set_appearance(
        &mut self,
        appearance: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (follow_system, dark) = match appearance {
            "dark" => (false, true),
            "light" => (false, false),
            _ => (true, false),
        };
        if self.appearance() != appearance {
            self.settings.follow_system = follow_system;
            if !follow_system {
                self.settings.dark = dark;
            }
            self.retheme(window, cx);
        }
    }

    pub(crate) fn set_theme(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.theme_place() != index {
            self.settings.theme = index.min(THEMES.len() - 1);
            self.retheme(window, cx);
        }
    }

    pub(crate) fn persist_settings(&mut self) {
        if let Err(e) = save_settings(&self.core.data_dir, &self.settings) {
            self.show_snackbar(e);
        }
    }

    /// 记下窗口当前的位置与大小，供下次启动恢复；`save_now` 用于关闭前立即落盘，
    /// 平时合并移动/缩放过程中的连续变化，稍后再写设置文件。
    pub(crate) fn remember_window_bounds(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        save_now: bool,
    ) {
        // 最小化时窗口放置会报告普通位置，不应覆盖此前保存的最大化状态。
        if !window.is_visible() || window_is_minimized(window) {
            return;
        }
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            WindowBounds::Fullscreen(bounds) => (bounds, false),
        };
        let x = bounds.origin.x.as_f32();
        let y = bounds.origin.y.as_f32();
        let width = bounds.size.width.as_f32();
        let height = bounds.size.height.as_f32();
        if ![x, y, width, height].iter().all(|value| value.is_finite()) {
            return;
        }
        let changed = self.settings.window_x != Some(x)
            || self.settings.window_y != Some(y)
            || self.settings.window_width != Some(width)
            || self.settings.window_height != Some(height)
            || self.settings.window_maximized != maximized;
        if !changed {
            if save_now && self.window_geom_dirty {
                self.window_geom_dirty = false;
                self.persist_settings();
            }
            return;
        }
        self.settings.window_x = Some(x);
        self.settings.window_y = Some(y);
        self.settings.window_width = Some(width);
        self.settings.window_height = Some(height);
        self.settings.window_maximized = maximized;
        self.window_geom_dirty = true;
        if save_now {
            self.window_geom_dirty = false;
            self.persist_settings();
        } else if !self.window_geom_scheduled {
            self.window_geom_scheduled = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                let _ = this.update(cx, |this, _| {
                    this.window_geom_scheduled = false;
                    if this.window_geom_dirty {
                        this.window_geom_dirty = false;
                        this.persist_settings();
                    }
                });
            })
            .detach();
        }
    }

    pub(crate) fn show_snackbar(&mut self, message: impl Into<String>) {
        self.snackbar_seq = self.snackbar_seq.wrapping_add(1);
        self.snackbar = Some((message.into(), self.snackbar_seq));
    }

    fn selected_profile(&self) -> Option<Profile> {
        let id = self.settings.selected_profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id).cloned()
    }

    /// The name of the subscription in use.
    pub(crate) fn active_profile_name(&self) -> Option<String> {
        let id = self.settings.selected_profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id).map(|p| p.name.clone())
    }

    /// Whether the content area is at least this wide.
    pub(crate) fn wide(&self, width: f32) -> bool {
        self.width >= width
    }

    pub(crate) fn go(&mut self, page: &'static str, cx: &mut Context<Self>) {
        if !PAGES.iter().any(|p| p.id == page) {
            return;
        }
        self.page = page;
        if page != "groups" {
            self.group_options_open = false;
        }
        if page != "logs" {
            self.log_settings_open = false;
            self.log_source_open = false;
        }
        if page == "profiles" {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
        if page == "logs" {
            // Newest lines sit at the top; that is what the page opens on.
            self.scrolls.logs.set_offset(Point::default());
        }
        cx.notify();
    }

    pub(crate) fn start_kernel(&mut self) {
        self.kernel_message = None;
        self.kernel_starting = true;
        let profile = self.selected_profile();
        self.core.start(self.settings.clone(), profile);
    }

    pub(crate) fn stop_kernel(&mut self) {
        self.core.stop();
    }

    pub(crate) fn restart_kernel(&mut self) {
        self.start_kernel();
    }

    /// 后台请求一次 UAC 仅安装/启动 Helper 服务；GUI 不退出、不重启。
    pub(crate) fn install_helper(&mut self, enable_tun: bool, cx: &mut Context<Self>) {
        if self.helper_busy {
            self.show_snackbar("正在等待 Helper 管理员授权，请先确认 UAC 提示");
            cx.notify();
            return;
        }
        let probe = helper::probe();
        if probe.current {
            self.helper_ready = true;
            self.helper_outdated = false;
            if enable_tun {
                self.settings.tun = true;
                self.persist_settings();
                if self.kernel_running {
                    self.start_kernel();
                    self.show_snackbar("Helper 已就绪，TUN 模式已开启，正在重启内核…");
                } else {
                    self.show_snackbar("Helper 已就绪，TUN 模式已开启");
                }
            } else {
                self.show_snackbar("Helper 服务已就绪");
            }
            cx.notify();
            return;
        }
        let updating = probe.ready;
        self.helper_busy = true;
        self.helper_ready = probe.ready;
        self.helper_outdated = probe.ready;
        let tx = self.core.events.clone();
        let data_dir = self.core.data_dir.clone();
        std::thread::spawn(move || {
            let result = helper::authorize(&data_dir);
            match result {
                Ok(()) => send_event(
                    &tx,
                    CoreEvent::HelperResult {
                        ok: true,
                        message: None,
                        enable_tun,
                        updated: updating,
                    },
                ),
                Err(error) => send_event(
                    &tx,
                    CoreEvent::HelperResult {
                        ok: false,
                        message: Some(error),
                        enable_tun,
                        updated: updating,
                    },
                ),
            }
        });
        cx.notify();
    }

    /// Removes the Helper service once the user confirmed it. TUN goes off
    /// with it, and the kernel the service hosted stops.
    pub(crate) fn uninstall_helper(&mut self, cx: &mut Context<Self>) {
        if self.helper_busy {
            self.show_snackbar("正在等待 Helper 管理员授权，请先确认 UAC 提示");
            cx.notify();
            return;
        }
        self.helper_busy = true;
        self.helper_outdated = false;
        self.settings.tun = false;
        self.persist_settings();
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            let message = helper::uninstall().err();
            send_event(
                &tx,
                CoreEvent::HelperRemoved {
                    ok: message.is_none(),
                    message,
                },
            );
        });
        cx.notify();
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

    pub(crate) fn refresh_rule_providers(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.rule_providers() {
                Ok(providers) => send_event(&tx, CoreEvent::RuleProviders(providers)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("获取规则提供者失败：{e}"))),
            });
        }
    }

    pub(crate) fn refresh_proxy_providers(&self) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match api.proxy_providers() {
                Ok(providers) => send_event(&tx, CoreEvent::ProxyProviders(providers)),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("获取代理提供者失败：{e}"))),
            });
        }
    }

    /// Parks a rule until the kernel reloads its config, or lets it match
    /// again. The list changes at once; a refusal puts it back.
    pub(crate) fn set_rule_disabled(
        &mut self,
        index: usize,
        disabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rule) = self.rules.iter_mut().find(|rule| rule.index == index) else {
            return;
        };
        if rule.extra.disabled == disabled {
            return;
        }
        rule.extra.disabled = disabled;
        cx.notify();
        let Some(api) = self.core.api() else {
            return;
        };
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            if let Err(e) = api.set_rules_disabled(&[(index, disabled)]) {
                send_event(&tx, CoreEvent::Error(format!("切换规则失败：{e}")));
            }
            // Either way, the list takes the kernel's own state.
            if let Ok(rules) = api.rules() {
                send_event(&tx, CoreEvent::Rules(rules));
            }
        });
    }

    /// Fetches a rule set again: from its URL, or from its file. Returns
    /// whether it started; one set is fetched at a time.
    pub(crate) fn update_rule_set(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.rule_set_updating.is_some() {
            return false;
        }
        let Some(api) = self.core.api() else {
            return false;
        };
        self.rule_set_updating = Some(name.to_owned());
        let tx = self.core.events.clone();
        let name = name.to_owned();
        std::thread::spawn(move || {
            let message = api.update_rule_provider(&name).err();
            send_event(&tx, CoreEvent::RuleSetUpdated { name, message });
            // A set that changed takes its rules with it.
            if let Ok(providers) = api.rule_providers() {
                send_event(&tx, CoreEvent::RuleProviders(providers));
            }
            if let Ok(rules) = api.rules() {
                send_event(&tx, CoreEvent::Rules(rules));
            }
        });
        cx.notify();
        true
    }

    /// 重新拉取一个代理提供者：远程的重新下载，本地的重读文件。一次只更新一个。
    pub(crate) fn update_proxy_provider(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.proxy_provider_updating.is_some() {
            return false;
        }
        let Some(api) = self.core.api() else {
            return false;
        };
        self.proxy_provider_updating = Some(name.to_owned());
        let tx = self.core.events.clone();
        let name = name.to_owned();
        std::thread::spawn(move || {
            let message = api.update_proxy_provider(&name).err();
            send_event(&tx, CoreEvent::ProxyProviderUpdated { name, message });
            if let Ok(providers) = api.proxy_providers() {
                send_event(&tx, CoreEvent::ProxyProviders(providers));
            }
            if let Ok(proxies) = api.proxies() {
                send_event(&tx, CoreEvent::Proxies(proxies));
            }
        });
        cx.notify();
        true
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
        self.refresh_rule_providers();
        self.refresh_proxy_providers();
    }

    /// The order the subscription lists its proxy groups in, read from the
    /// generated runtime config: the kernel's API returns them unsorted.
    fn load_group_order(&mut self) {
        let path = self.core.data_dir.join("runtime.yaml");
        self.group_order = fs::read_to_string(&path)
            .ok()
            .and_then(|text| yaml_serde::from_str::<yaml_serde::Value>(&text).ok())
            .and_then(|value| {
                let groups = value.get("proxy-groups")?.as_sequence()?;
                Some(
                    groups
                        .iter()
                        .filter_map(|group| {
                            group.get("name").and_then(|name| name.as_str()).map(str::to_owned)
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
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

    /// 组员最终拨号到的叶子节点：代理组沿 `now` 往下找，节点或未列出的名字就是它自己。
    pub(crate) fn resolve_leaf(&self, name: &str) -> String {
        let mut current = name.to_string();
        for _ in 0..8 {
            let Some(info) = self.proxies.get(&current) else {
                break;
            };
            if !is_group(info) {
                break;
            }
            let Some(next) = info.now.as_deref().filter(|name| !name.is_empty()) else {
                break;
            };
            if next == current {
                break;
            }
            current = next.to_string();
        }
        current
    }

    fn group_test_url(&self, group: &str) -> String {
        self.proxies
            .get(group)
            .and_then(|info| info.test_url.as_deref())
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| DELAY_TEST_URL.to_string())
    }

    /// 是否有代理组正在测速，或排队等待测速。
    pub(crate) fn group_test_busy(&self) -> bool {
        !self.testing.is_empty() || !self.group_test_queue.is_empty()
    }

    /// 选择节点：手动选择的组直接切换；可固定的组（自动测速、故障转移、
    /// 智能选择）把节点设为首选，再点一次取消；其余组提示不可选。
    pub(crate) fn select_proxy(&mut self, group: String, name: String, cx: &mut Context<Self>) {
        if !self.kernel_running {
            return;
        }
        let Some(info) = self.proxies.get(&group).cloned() else {
            return;
        };
        let Some(api) = self.core.api() else {
            return;
        };
        if info.kind == "Selector" {
            if info.now.as_deref() == Some(name.as_str()) {
                return;
            }
            if let Some(proxy) = self.proxies.get_mut(&group) {
                proxy.now = Some(name.clone());
            }
            cx.notify();
            let tx = self.core.events.clone();
            std::thread::spawn(move || {
                if let Err(e) = api.select_proxy(&group, &name) {
                    send_event(&tx, CoreEvent::Error(format!("切换节点失败：{e}")));
                }
                if let Ok(proxies) = api.proxies() {
                    send_event(&tx, CoreEvent::Proxies(proxies));
                }
            });
            return;
        }
        if info.fixed.is_some() {
            let pinned = info.fixed.as_deref() == Some(name.as_str());
            if let Some(proxy) = self.proxies.get_mut(&group) {
                if pinned {
                    proxy.fixed = Some(String::new());
                } else {
                    proxy.fixed = Some(name.clone());
                    proxy.now = Some(name.clone());
                }
            }
            cx.notify();
            let tx = self.core.events.clone();
            std::thread::spawn(move || {
                let result = if pinned {
                    api.unfix_proxy(&group)
                } else {
                    api.select_proxy(&group, &name)
                };
                if let Err(e) = result {
                    send_event(
                        &tx,
                        CoreEvent::Error(format!(
                            "{}失败：{e}",
                            if pinned { "取消首选" } else { "设为首选" }
                        )),
                    );
                }
                if let Ok(proxies) = api.proxies() {
                    send_event(&tx, CoreEvent::Proxies(proxies));
                }
            });
            return;
        }
        self.show_snackbar("当前代理组无法选中");
        cx.notify();
    }

    /// 测试单个节点的延迟；结果记在最终拨号的叶子节点上。
    pub(crate) fn test_node_delay(&mut self, group: &str, member: &str) {
        if !self.kernel_running {
            self.show_snackbar("内核未运行，无法测速");
            return;
        }
        let leaf = self.resolve_leaf(member);
        if self.testing_nodes.contains(&leaf) {
            return;
        }
        let Some(info) = self.proxies.get(member).or_else(|| self.proxies.get(&leaf)) else {
            return;
        };
        let group_member = is_group(info);
        if !group_member && unprobeable_kind(&info.kind) {
            return;
        }
        let Some(api) = self.core.api() else {
            self.show_snackbar("内核未运行，无法测速");
            return;
        };
        // 组类型的卡片测它当前拨号的叶子节点，内核会把延迟记在叶子节点上。
        let target = leaf.clone();
        let url = if group_member {
            self.group_test_url(member)
        } else {
            self.group_test_url(group)
        };
        self.testing_nodes.insert(leaf.clone());
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            // 超时或失败记为 0：界面显示“超时”，隐藏超时开关据此过滤。
            let delay = api.proxy_delay(&target, &url, DELAY_TIMEOUT_MS).unwrap_or(0);
            send_event(&tx, CoreEvent::NodeDelay { name: leaf, delay });
        });
    }

    /// 测试一个代理组里所有可测的节点：逐个节点调用内核的延迟测试
    /// 接口，最多同时测 `GROUP_TEST_WORKERS` 个，全部结束后一次回报。
    /// 不用 `/group/{name}/delay`：后者会把自动测速组的首选节点清掉，
    /// 也不会报告超时的节点。
    pub(crate) fn test_group_delay(&mut self, group: String) {
        self.test_group_delay_inner(group, false);
    }

    fn test_group_delay_inner(&mut self, group: String, batch: bool) {
        if self.testing.contains(&group) {
            return;
        }
        if !self.kernel_running {
            if !batch {
                self.show_snackbar("内核未运行，无法测速");
            }
            return;
        }
        let Some(api) = self.core.api() else {
            if !batch {
                self.show_snackbar("内核未运行，无法测速");
            }
            return;
        };
        let Some(info) = self.proxies.get(&group) else {
            return;
        };
        let mut targets: Vec<String> = Vec::new();
        for member in info.all.clone().unwrap_or_default() {
            let leaf = self.resolve_leaf(&member);
            let probeable = self
                .proxies
                .get(&leaf)
                .is_some_and(|info| is_group(info) || !unprobeable_kind(&info.kind));
            // 全部测速时不同代理组常共享同一节点，每个叶子节点只测一次。
            if probeable
                && !targets.contains(&leaf)
                && !(batch
                    && (self.all_tested.contains(&leaf)
                        || self.testing_nodes.contains(&leaf)))
            {
                targets.push(leaf);
            }
        }
        if targets.is_empty() {
            if !batch {
                self.show_snackbar("这个代理组没有可测速的节点");
            }
            return;
        }
        let url = self.group_test_url(&group);
        let workers = targets.len().min(GROUP_TEST_WORKERS);
        for leaf in &targets {
            self.testing_nodes.insert(leaf.clone());
        }
        self.testing.insert(group.clone());
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            let queue = Arc::new(Mutex::new(VecDeque::from(targets)));
            let results = Arc::new(Mutex::new(HashMap::<String, u32>::new()));
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let api = api.clone();
                    let queue = queue.clone();
                    let results = results.clone();
                    let url = url.clone();
                    std::thread::spawn(move || loop {
                        let next = queue.lock().ok().and_then(|mut queue| queue.pop_front());
                        let Some(name) = next else {
                            break;
                        };
                        let delay = api.proxy_delay(&name, &url, DELAY_TIMEOUT_MS).unwrap_or(0);
                        if let Ok(mut results) = results.lock() {
                            results.insert(name, delay);
                        }
                    })
                })
                .collect();
            for handle in handles {
                let _ = handle.join();
            }
            let results = results.lock().map(|results| results.clone()).unwrap_or_default();
            send_event(&tx, CoreEvent::GroupTested { group, results });
        });
    }

    /// 测速当前列表中的全部代理组，一组接一组；同一个叶子节点只测一次。
    pub(crate) fn test_all_groups(&mut self, cx: &mut Context<Self>) {
        let query = self.proxies_query.read(cx).value().to_lowercase();
        self.all_tested.clear();
        self.group_test_queue = self
            .proxy_groups()
            .into_iter()
            .filter(|group| query.is_empty() || group.name.to_lowercase().contains(&query))
            .map(|group| group.name)
            .collect();
        self.run_next_group_test(cx);
    }

    fn run_next_group_test(&mut self, cx: &mut Context<Self>) {
        while self.testing.is_empty() {
            let Some(name) = (!self.group_test_queue.is_empty())
                .then(|| self.group_test_queue.remove(0))
            else {
                self.all_tested.clear();
                break;
            };
            self.test_group_delay_inner(name, true);
        }
        cx.notify();
    }

    pub(crate) fn toggle_group(&mut self, group: &str, cx: &mut Context<Self>) {
        if !self.expanded_groups.remove(group) {
            self.expanded_groups.insert(group.to_owned());
        }
        cx.notify();
    }

    /// Opens the import dialog on an empty link. A link stays in the field
    /// only while a failed import brings the dialog back.
    pub(crate) fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.profile_error = None;
        self.import_open = true;
        self.import_focus = true;
        self.sub_url
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn close_import(&mut self, cx: &mut Context<Self>) {
        self.import_open = false;
        self.profile_error = None;
        cx.notify();
    }

    pub(crate) fn open_local_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.local_error = None;
        self.local_open = true;
        self.local_focus = true;
        self.local_path
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn close_local_import(&mut self, cx: &mut Context<Self>) {
        self.local_open = false;
        self.local_error = None;
        cx.notify();
    }

    pub(crate) fn browse_local_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local_browsing {
            return;
        }
        // 系统对话框有自己的模态消息循环，跑在 GPUI 主线程上会重入事件
        // 循环并 panic；放到后台线程，选完后通过事件把路径带回 UI。
        self.local_browsing = true;
        let owner = window_hwnd(window);
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            let path = file_dialog::pick_yaml_file(owner)
                .map(|path| path.to_string_lossy().to_string());
            send_event(&tx, CoreEvent::LocalFilePicked { path });
        });
        cx.notify();
    }

    pub(crate) fn import_local_profile(&mut self, cx: &mut Context<Self>) {
        if self.local_importing {
            return;
        }
        let path = self.local_path.read(cx).value().as_ref().trim().to_string();
        if path.is_empty() {
            self.local_error = Some("请输入本地配置文件路径".into());
            cx.notify();
            return;
        }
        self.local_error = None;
        self.local_importing = true;
        // 路径留在输入框里，失败时对话框带回来修改。
        self.local_open = false;
        let tx = self.core.events.clone();
        let dir = self.core.data_dir.clone();
        std::thread::spawn(move || match import_local_file(&dir, &path) {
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

    /// 打开某个订阅或本地配置的配置文件查看页；读取失败时留在列表并提示。
    pub(crate) fn open_profile_config(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let path = profile.yaml_path(&self.core.data_dir);
        match fs::read_to_string(&path) {
            Ok(text) => {
                self.config_text = text;
                self.config_yaml = crate::yaml::Document::parse(&self.config_text);
                self.config_editing = false;
                self.config_error = None;
                self.config_saving = false;
                self.profiles_view = ProfilesView::Config(profile.id);
                self.scrolls.profile_config.set_offset(Point::default());
            }
            Err(e) => self.show_snackbar(format!("读取配置文件失败：{e}")),
        }
        cx.notify();
    }

    pub(crate) fn start_edit_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        let text = self.config_text.clone();
        self.editor_text
            .update(cx, |state, cx| state.set_value(text, window, cx));
        self.config_editing = true;
        self.config_error = None;
        self.config_focus = true;
        cx.notify();
    }

    pub(crate) fn cancel_edit_config(&mut self, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        self.config_editing = false;
        self.config_error = None;
        cx.notify();
    }

    /// 保存编辑后的配置文件：先用 Concord 预检，成功后再写回并热重载。
    pub(crate) fn save_config(&mut self, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        let ProfilesView::Config(id) = self.profiles_view.clone() else {
            return;
        };
        let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let text = self.editor_text.read(cx).value().as_ref().to_string();
        if text.trim().is_empty() {
            self.config_error = Some("配置内容为空".into());
            cx.notify();
            return;
        }
        self.config_error = None;
        self.config_saving = true;
        let tx = self.core.events.clone();
        let dir = self.core.data_dir.clone();
        std::thread::spawn(
            move || match validate_config_text(&dir, &text) {
                Ok(_) => match save_profile_text(&dir, profile, &text) {
                    Ok(profile) => {
                        send_event(&tx, CoreEvent::ProfileConfigSaved { profile, text })
                    }
                    Err(e) => send_event(&tx, CoreEvent::ProfileConfigFailed { message: e }),
                },
                Err(e) => send_event(&tx, CoreEvent::ProfileConfigFailed { message: e }),
            },
        );
        cx.notify();
    }

    /// 返回订阅列表，或在编辑配置时先回到查看状态。
    pub(crate) fn leave_profiles_subview(&mut self, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        if self.config_editing && matches!(self.profiles_view, ProfilesView::Config(_)) {
            self.config_editing = false;
            self.config_error = None;
        } else {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
        cx.notify();
    }

    /// 打开配置提供者视图，并刷新代理与规则提供者。
    pub(crate) fn open_providers(&mut self, cx: &mut Context<Self>) {
        self.profiles_view = ProfilesView::Providers;
        self.scrolls.providers.set_offset(Point::default());
        if self.kernel_running {
            self.refresh_proxy_providers();
            self.refresh_rule_providers();
        }
        cx.notify();
    }

    fn load_runtime_text(&mut self) {
        let path = self.core.data_dir.join("runtime.yaml");
        match fs::read_to_string(&path) {
            Ok(text) => {
                self.runtime_text = text;
                self.runtime_yaml = crate::yaml::Document::parse(&self.runtime_text);
                self.runtime_error = None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.runtime_text.clear();
                self.runtime_yaml = crate::yaml::Document::default();
                self.runtime_error = Some(
                    "尚未生成运行时配置：启动内核或切换订阅后会自动生成 runtime.yaml。".into(),
                );
            }
            Err(e) => {
                self.runtime_text.clear();
                self.runtime_yaml = crate::yaml::Document::default();
                self.runtime_error = Some(format!("读取运行时配置失败：{e}"));
            }
        }
    }

    pub(crate) fn open_runtime_config(&mut self, cx: &mut Context<Self>) {
        self.load_runtime_text();
        self.profiles_view = ProfilesView::Runtime;
        self.scrolls.runtime_config.set_offset(Point::default());
        cx.notify();
    }

    pub(crate) fn refresh_runtime_config(&mut self, cx: &mut Context<Self>) {
        self.load_runtime_text();
        cx.notify();
    }

    pub(crate) fn import_profile(&mut self, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let url = self.sub_url.read(cx).value().as_ref().trim().to_string();
        if url.is_empty() {
            self.profile_error = Some("请输入订阅链接".into());
            cx.notify();
            return;
        }
        self.profile_error = None;
        self.importing = true;
        // The link stays in the field: a failed import brings the dialog
        // back with it, to be corrected.
        self.import_open = false;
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
        self.show_snackbar(format!(
            "已切换到{}「{}」",
            if profile.is_local() { "本地配置" } else { "订阅" },
            profile.name
        ));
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
        if matches!(&self.profiles_view, ProfilesView::Config(id) if id == &profile.id) {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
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
        self.show_snackbar(format!(
            "已删除{}「{}」",
            if profile.is_local() { "本地配置" } else { "订阅" },
            profile.name
        ));
    }

    /// 进入端口编辑模式：把输入框重置为已保存的端口，并聚焦混合端口。
    pub(crate) fn begin_port_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mixed = self.settings.mixed_port.to_string();
        let ctrl = self.settings.controller_port.to_string();
        self.mixed_port_input
            .update(cx, |input, cx| input.set_value(mixed, window, cx));
        self.controller_port_input
            .update(cx, |input, cx| input.set_value(ctrl, window, cx));
        self.ports_editing = true;
        self.port_focus = true;
        self.port_error = None;
        cx.notify();
    }

    /// 退出端口编辑模式，丢弃未保存的输入。
    pub(crate) fn cancel_port_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mixed = self.settings.mixed_port.to_string();
        let ctrl = self.settings.controller_port.to_string();
        self.mixed_port_input
            .update(cx, |input, cx| input.set_value(mixed, window, cx));
        self.controller_port_input
            .update(cx, |input, cx| input.set_value(ctrl, window, cx));
        self.ports_editing = false;
        self.port_error = None;
        cx.notify();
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
                self.ports_editing = false;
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

    pub(crate) fn set_tun(&mut self, on: bool, cx: &mut Context<Self>, _window: &mut Window) {
        if self.settings.tun == on {
            return;
        }
        if on && cfg!(windows) {
            let probe = helper::probe();
            self.helper_ready = probe.ready;
            self.helper_outdated = probe.ready && !probe.current;
            if !probe.ready {
                self.show_snackbar("请先安装并授权 Helper 服务");
                return;
            }
            if !probe.current {
                self.install_helper(true, cx);
                return;
            }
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

    pub(crate) fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.logs.clear();
        cx.notify();
    }

    pub(crate) fn open_data_dir(&self) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe")
            .arg(&self.core.data_dir)
            .spawn();
        #[cfg(not(windows))]
        let _ = &self.core.data_dir;
    }

    /// The throughput since the last poll, smoothed, from the totals of
    /// consecutive polls of the kernel's connections.
    fn measure_traffic(&mut self, conns: &Connections) {
        let now = Instant::now();
        if let Some((at, down, up)) = self.traffic_mark {
            let seconds = now.duration_since(at).as_secs_f64();
            if seconds > 0.2 {
                let down = conns.download_total.saturating_sub(down) as f64 / seconds;
                let up = conns.upload_total.saturating_sub(up) as f64 / seconds;
                // Two polls, so a burst does not flicker the figures.
                self.rate_down = if self.rate_down > 0. {
                    self.rate_down * 0.35 + down * 0.65
                } else {
                    down
                };
                self.rate_up = if self.rate_up > 0. {
                    self.rate_up * 0.35 + up * 0.65
                } else {
                    up
                };
            }
        }
        self.traffic_mark = Some((now, conns.download_total, conns.upload_total));
    }

    /// 记下一次测速结果：节点在内核代理列表里时写入它的延迟历史，与内核
    /// 随后返回的 `/proxies` 保持一致；不在列表里的叶子退回本地记录。
    fn record_node_delay(&mut self, name: &str, delay: u32) {
        if let Some(info) = self.proxies.get_mut(name) {
            info.history.push(DelayHistory { delay });
        } else {
            self.delays.insert(name.to_string(), delay);
        }
    }

    fn handle_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        let mut notify = true;
        match event {
            CoreEvent::KernelStarted {
                version,
                pid,
                warnings,
            } => {
                self.kernel_running = true;
                self.kernel_starting = false;
                self.kernel_version = version;
                self.kernel_pid = pid;
                self.kernel_warnings = warnings;
                self.kernel_message = None;
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.proxy_providers_loaded = false;
                self.traffic_mark = None;
                self.rate_down = 0.;
                self.rate_up = 0.;
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.load_group_order();
                if self.settings.system_proxy {
                    if let Err(e) = system_proxy::apply(true, self.settings.mixed_port) {
                        self.kernel_message = Some(format!("重新应用系统代理失败：{e}"));
                    }
                }
                self.refresh_all();
            }
            CoreEvent::KernelFailed { message } => {
                self.kernel_running = false;
                self.kernel_starting = false;
                self.kernel_pid = 0;
                self.kernel_message = Some(message.clone());
                self.proxies.clear();
                self.rules.clear();
                self.proxy_providers.clear();
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating = None;
                self.conns = Connections::default();
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.show_snackbar(format!("内核启动失败：{}", truncate(&message, 120)));
            }
            CoreEvent::KernelStopped { message } => {
                self.kernel_running = false;
                self.kernel_starting = false;
                self.kernel_pid = 0;
                self.proxies.clear();
                self.rules.clear();
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.proxy_providers.clear();
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating = None;
                self.conns = Connections::default();
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.rate_down = 0.;
                self.rate_up = 0.;
                self.traffic_mark = None;
                if !message.is_empty() {
                    self.kernel_message = Some(message.clone());
                    self.show_snackbar(message);
                }
            }
            CoreEvent::HelperResult {
                ok,
                message,
                enable_tun,
                updated,
            } => {
                self.helper_busy = false;
                let probe = helper::probe();
                self.helper_ready = probe.ready;
                self.helper_outdated = probe.ready && !probe.current;
                if ok && probe.current {
                    if enable_tun {
                        self.settings.tun = true;
                        self.persist_settings();
                        if self.kernel_running {
                            self.start_kernel();
                            self.show_snackbar("Helper 已就绪，TUN 模式已开启，正在重启内核…");
                        } else {
                            self.show_snackbar(if updated {
                                "Helper 服务已更新，TUN 模式已开启"
                            } else {
                                "Helper 服务已安装并就绪，TUN 模式已开启"
                            });
                        }
                    } else {
                        self.show_snackbar(if updated {
                            "Helper 服务已更新到当前版本"
                        } else {
                            "Helper 服务已安装并就绪"
                        });
                    }
                } else {
                    if enable_tun {
                        self.settings.tun = false;
                        self.persist_settings();
                    }
                    let text = message.unwrap_or_else(|| "Helper 更新后版本仍不匹配".into());
                    if !updated || enable_tun {
                        self.kernel_message = Some(format!("Helper 服务不可用：{text}"));
                    }
                    self.show_snackbar(format!("Helper 授权失败：{}", truncate(&text, 120)));
                }
            }
            CoreEvent::HelperUpdateStarted => {
                self.helper_busy = true;
                self.helper_ready = true;
                self.helper_outdated = true;
                self.show_snackbar("检测到旧版 Helper 服务，正在请求管理员授权更新…");
            }
            CoreEvent::HelperUpdated { ok, message } => {
                self.helper_busy = false;
                let probe = helper::probe();
                self.helper_ready = probe.ready;
                self.helper_outdated = probe.ready && !probe.current;
                if ok {
                    self.show_snackbar("Helper 服务已更新，正在使用当前版本内核");
                } else {
                    let text = message.unwrap_or_else(|| "未知错误".into());
                    self.show_snackbar(format!("更新 Helper 服务失败：{}", truncate(&text, 120)));
                }
            }
            CoreEvent::Configs(configs) => {
                if matches!(configs.mode.as_str(), "rule" | "global" | "direct") {
                    self.settings.mode = configs.mode;
                }
            }
            CoreEvent::Proxies(proxies) => {
                let changed = !self.proxies_loaded || self.proxies != proxies;
                // 内核已经列出该节点，延迟以它的历史为准。
                self.delays.retain(|name, _| !proxies.contains_key(name));
                self.proxies = proxies;
                self.proxies_loaded = true;
                notify = changed && matches!(self.page, "home" | "groups");
            }
            CoreEvent::Rules(rules) => {
                self.rules = rules;
                self.rules_loaded = true;
                notify = matches!(self.page, "rules" | "home");
            }
            CoreEvent::RuleProviders(providers) => {
                // In the order the rules first use them; the kernel's map
                // has none of its own.
                let first_use = |name: &str| {
                    self.rules
                        .iter()
                        .position(|rule| rule.kind == "RuleSet" && rule.payload == name)
                };
                let mut providers = providers;
                providers.sort_by(|a, b| {
                    match (first_use(&a.name), first_use(&b.name)) {
                        (Some(x), Some(y)) => x.cmp(&y),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => natural_cmp(sort_name(&a.name), sort_name(&b.name)),
                    }
                });
                self.rule_providers = providers;
                self.rule_providers_loaded = true;
                notify = matches!(self.page, "rules" | "home");
            }
            CoreEvent::ProxyProviders(providers) => {
                let mut providers = providers;
                providers.sort_by(|a, b| natural_cmp(sort_name(&a.name), sort_name(&b.name)));
                self.proxy_providers = providers;
                self.proxy_providers_loaded = true;
                notify = self.page == "profiles";
            }
            CoreEvent::RuleSetUpdated { name, message } => {
                self.rule_set_updating = None;
                match message {
                    Some(text) => self.show_snackbar(format!(
                        "更新规则提供者「{name}」失败：{}",
                        truncate(&text, 120)
                    )),
                    None => self.show_snackbar(format!("已更新规则提供者「{name}」")),
                }
            }
            CoreEvent::ProxyProviderUpdated { name, message } => {
                self.proxy_provider_updating = None;
                match message {
                    Some(text) => self.show_snackbar(format!(
                        "更新代理提供者「{name}」失败：{}",
                        truncate(&text, 120)
                    )),
                    None => self.show_snackbar(format!("已更新代理提供者「{name}」")),
                }
                notify = self.page == "profiles";
            }
            CoreEvent::ProfileConfigSaved { profile, text } => {
                self.config_saving = false;
                self.config_editing = false;
                self.config_error = None;
                self.config_text = text;
                self.config_yaml = crate::yaml::Document::parse(&self.config_text);
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.show_snackbar(format!("已保存「{}」的配置", profile.name));
                if self.settings.selected_profile.as_deref() == Some(profile.id.as_str())
                    && self.kernel_running
                {
                    self.core
                        .reload_config(self.settings.clone(), Some(profile));
                }
            }
            CoreEvent::ProfileConfigFailed { message } => {
                self.config_saving = false;
                self.config_error = Some(message);
                notify = self.page == "profiles";
            }
            CoreEvent::HelperRemoved { ok, message } => {
                self.helper_busy = false;
                let probe = helper::probe();
                self.helper_ready = probe.ready;
                self.helper_outdated = probe.ready && !probe.current;
                if ok {
                    self.show_snackbar("Helper 服务已卸载");
                } else {
                    let text = message.unwrap_or_else(|| "未知错误".into());
                    self.show_snackbar(format!("卸载 Helper 失败：{}", truncate(&text, 120)));
                }
            }
            CoreEvent::Connections(mut conns) => {
                self.measure_traffic(&conns);
                // Newest first, so the rows keep their places between polls.
                conns.connections.sort_by(|a, b| b.start.cmp(&a.start));
                self.conns = conns;
                notify = matches!(self.page, "home" | "connections");
            }
            CoreEvent::Log(entry) => {
                if self.log_paused {
                    notify = false;
                } else {
                    let id = self.logs_next_id;
                    self.logs_next_id = self.logs_next_id.wrapping_add(1);
                    self.logs.push_front(LogLine {
                        id,
                        at: clock_text(),
                        entry,
                    });
                    let limit = self.settings.log_limit.max(1);
                    while self.logs.len() > limit {
                        self.logs.pop_back();
                    }
                    if self.page == "logs" {
                        if self.log_follow {
                            self.scrolls.logs.set_offset(Point::default());
                        }
                        notify = true;
                    } else {
                        notify = false;
                    }
                }
            }
            CoreEvent::NodeDelay { name, delay } => {
                self.testing_nodes.remove(&name);
                self.all_tested.insert(name.clone());
                self.record_node_delay(&name, delay);
                notify = self.page == "groups";
            }
            CoreEvent::GroupTested { group, results } => {
                self.testing.remove(&group);
                for (name, delay) in results {
                    self.testing_nodes.remove(&name);
                    self.all_tested.insert(name.clone());
                    self.record_node_delay(&name, delay);
                }
                self.run_next_group_test(cx);
                notify = self.page == "groups";
            }
            CoreEvent::Reloaded => {
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.rule_providers_loaded = false;
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating = None;
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.load_group_order();
                self.show_snackbar("配置已重新加载");
                self.refresh_all();
            }
            CoreEvent::Error(message) => {
                let import_failed = self.importing;
                let local_failed = self.local_importing;
                if local_failed {
                    // The dialog comes back on the path, to be corrected.
                    self.local_error = Some(message);
                    self.local_open = true;
                    self.local_focus = true;
                } else if import_failed {
                    // The dialog comes back on the link, to be corrected.
                    self.profile_error = Some(message);
                    self.import_open = true;
                    self.import_focus = true;
                } else {
                    self.show_snackbar(message);
                }
                self.importing = false;
                self.local_importing = false;
                self.updating_profile = None;
            }
            CoreEvent::Imported { profile, activate } => {
                self.importing = false;
                self.local_importing = false;
                self.profile_error = None;
                self.local_error = None;
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                } else {
                    self.profiles.push(profile.clone());
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.show_snackbar(format!(
                    "已导入{}「{}」（{}）",
                    if profile.is_local() { "本地配置" } else { "订阅" },
                    profile.name,
                    profile.summary()
                ));
                if activate {
                    self.settings.selected_profile = Some(profile.id.clone());
                    self.persist_settings();
                    if self.kernel_running {
                        self.core
                            .reload_config(self.settings.clone(), Some(profile));
                    } else {
                        self.show_snackbar(format!(
                            "已选择{}「{}」，启动内核后生效",
                            if profile.is_local() { "本地配置" } else { "订阅" },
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
                    "订阅「{}」已更新（{}）",
                    profile.name,
                    profile.summary()
                ));
                if self.settings.selected_profile.as_deref() == Some(profile.id.as_str())
                    && self.kernel_running
                {
                    self.core
                        .reload_config(self.settings.clone(), Some(profile));
                }
            }
            CoreEvent::LocalFilePicked { path } => {
                self.local_browsing = false;
                if let Some(path) = path.filter(|_| self.local_open) {
                    self.pending_local_path = Some(path);
                    self.local_error = None;
                    self.local_focus = true;
                }
            }
        }
        if notify {
            cx.notify();
        }
    }

    /// Whether the expanded rail sits beside the content of a window this
    /// wide.
    fn rail_docked(&self, window: f32) -> bool {
        window >= RAIL_DOCKS_AT && self.settings.rail_expanded
    }

    /// What the rail takes beyond its collapsed width, which the pages'
    /// breakpoints leave out.
    fn rail_extra(&self, window: f32) -> f32 {
        if self.rail_docked(window) {
            RAIL_EXPANDED_WIDTH - RAIL_WIDTH
        } else {
            0.
        }
    }

    /// The rail beside the content.
    fn render_rail(&mut self, viewport: Size<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        // A window widened past the breakpoint docks the rail instead.
        if f32::from(viewport.width) >= RAIL_DOCKS_AT && self.rail_modal {
            self.rail_modal = false;
        }
        self.rail_column(false, viewport, cx)
            .into_any_element()
    }

    /// The expanded rail floating over the content of a window too narrow
    /// to keep it beside the content, on a scrim.
    fn render_floating_rail(
        &self,
        viewport: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.rail_modal {
            return None;
        }
        let close = cx.listener(|this, _: &(), window, cx| {
            this.rail_modal = false;
            window.focus(&this.focus, cx);
            cx.notify();
        });
        let close = std::rc::Rc::new(close);
        let (scrim_close, key_close) = (close.clone(), close);
        Some(
            div()
                .id("nav-overlay")
                .absolute()
                .inset_0()
                // The page under it takes neither the pointer nor the
                // wheel; a press on the scrim only closes the rail.
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(navigation_scrim("nav-scrim", move |window, cx| {
                    scrim_close(&(), window, cx)
                }))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .bg(color(ColorRole::SURFACE_CONTAINER))
                        .rounded_r(RADIUS_LARGE)
                        .shadow(elevation::level(2))
                        .overflow_hidden()
                        .track_focus(&self.rail_focus)
                        .on_key_down(move |event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                cx.stop_propagation();
                                key_close(&(), window, cx);
                            }
                        })
                        .child(self.rail_column(true, viewport, cx)),
                )
                .into_any_element(),
        )
    }

    /// One rail, in a column that scrolls when its destinations do not fit
    /// (the kit's rail clips them).
    fn rail_column(&self, floating: bool, viewport: Size<Pixels>, cx: &mut Context<Self>) -> Div {
        let window_width = f32::from(viewport.width);
        let docks = window_width >= RAIL_DOCKS_AT;
        let expanded = floating || self.rail_docked(window_width);
        let connections = self.conns.connections.len();
        let items = PAGES
            .iter()
            .map(|p| {
                let item = NavItem::new(p.id, p.label, NavIcon::symbol(sym(p.icon)));
                if p.id == "connections" && connections > 0 {
                    item.badge(NavBadge::Large(connections.to_string().into()))
                } else {
                    item
                }
            })
            .collect::<Vec<_>>();
        // The kit's geometry: its top inset, the menu, the FAB and the gap
        // under them; then the destinations and the bottom inset.
        let item_height = if expanded { 56. } else { 68. };
        let need = 44. + 48. + 4. + 56. + 40. + items.len() as f32 * item_height + 20.;
        let room = f32::from(viewport.height) - TITLE_BAR_HEIGHT;
        // A short window takes back most of the kit's top inset, made for a
        // window without a title bar, and the bottom one under the last
        // label; what still does not fit scrolls.
        let (lift, drop) = if need > room { (28., 16.) } else { (0., 0.) };
        let rail = NavigationRail::new(
            if floating { "modal-rail" } else { "myhomo-rail" },
            "主导航",
        )
        .container(ColorRole::SURFACE_CONTAINER)
        .items(items)
        .selected(self.page)
        .expanded(expanded)
        .expanded_width(RAIL_EXPANDED_WIDTH)
        .modal(floating)
        .menu(self.rail_menu(
            expanded,
            docks,
            if floating { "modal-rail-menu" } else { "rail-menu" },
            cx,
        ))
        .fab(self.power_fab(expanded, floating, cx))
        .on_change(cx.listener(|this, value: &SharedString, window, cx| {
            // Choosing a place closes the floating rail.
            if this.rail_modal {
                this.rail_modal = false;
                window.focus(&this.focus, cx);
            }
            let page = PAGES
                .iter()
                .find(|p| p.id == value.as_ref())
                .map(|p| p.id);
            if let Some(page) = page {
                this.go(page, cx);
            }
        }));
        div()
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(if floating { "modal-rail-scroll" } else { "rail-scroll" })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .h(rem(room.max(need)))
                            .mt(rem(-lift))
                            .mb(rem(-drop))
                            .flex()
                            .child(rail),
                    ),
            )
    }

    /// The menu button: it collapses or expands a docked rail, and opens or
    /// closes the floating one.
    fn rail_menu(
        &self,
        expanded: bool,
        docks: bool,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> IconButton {
        let (icon, label) = if expanded {
            ("menu_open", "收起导航栏")
        } else {
            ("menu", "展开导航栏")
        };
        IconButton::new(id, sym(icon), label).on_click(cx.listener(
            move |this, _: &ClickEvent, window, cx| {
                if docks {
                    this.settings.rail_expanded = !this.settings.rail_expanded;
                    this.rail_modal = false;
                    this.persist_settings();
                } else {
                    this.rail_modal = !this.rail_modal;
                    if this.rail_modal {
                        // Escape goes to the focused element, so the
                        // floating rail takes the focus to close on it.
                        window.focus(&this.rail_focus, cx);
                    }
                }
                cx.notify();
            },
        ))
    }

    /// The kernel's button: a play that starts it, a stop that ends it.
    /// Starting is what a stopped app waits for, in the primary tonal
    /// colour; stopping is to be thought about, in the warmer tertiary one.
    fn power_fab(&self, expanded: bool, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = |name: &'static str| -> ElementId {
            if floating {
                (name, 1usize).into()
            } else {
                name.into()
            }
        };
        let running = self.kernel_running;
        let (icon, label) = if running {
            ("stop", "停止内核")
        } else {
            ("play_arrow", "启动内核")
        };
        let color = if running {
            FabColor::TertiaryContainer
        } else {
            FabColor::PrimaryContainer
        };
        let click = cx.listener(|this, _: &ClickEvent, _, cx| {
            if this.kernel_running {
                this.stop_kernel();
            } else {
                this.start_kernel();
            }
            cx.notify();
        });
        if expanded {
            ExtendedFab::new(id("power"), symbol(icon, true), label)
                .color(color)
                .disabled(self.kernel_starting)
                .on_click(click)
                .into_any_element()
        } else {
            Fab::new(id("power"), symbol(icon, true), label)
                .color(color)
                .disabled(self.kernel_starting)
                .on_click(click)
                .into_any_element()
        }
    }

    fn render_snackbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (message, seq) = self.snackbar.as_ref()?;
        let view = cx.weak_entity();
        Some(
            // Messages name subscriptions and errors: set in user content's
            // face, Latin first.
            latin(div().absolute().inset_0())
                .child(
                    Snackbar::new(("myhomo-snackbar", *seq), message.clone())
                        // A line to glance at leaves in four seconds, an
                        // error to read in ten.
                        .duration(if message.chars().count() > 24 {
                            SnackbarDuration::Long
                        } else {
                            SnackbarDuration::Short
                        })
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
                        }),
                )
                .into_any_element(),
        )
    }

    /// The logs settings side sheet, over the whole window like the dialogs.
    fn render_log_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.log_settings_open {
            return None;
        }
        let hide_value = self.logs_hide_query.read(cx).value().to_string();
        let hide_error = crate::pages::logs::hide_rule_error(&hide_value);
        let limit_value = self.logs_limit_input.read(cx).value().to_string();
        let limit_error = parse_log_limit(&limit_value).err();
        let dismiss = {
            let view = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.log_settings_open = false;
                    cx.notify();
                });
            }
        };
        let switch_row =
            |title: &'static str, supporting: &'static str, switch: AnyElement| -> AnyElement {
                div()
                    .flex()
                    .items_center()
                    .gap(rem(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(rem(2.))
                            .child(text(
                                TypeRole::BodyLarge,
                                ColorRole::ON_SURFACE,
                                title,
                            ))
                            .child(text(
                                TypeRole::BodySmall,
                                ColorRole::ON_SURFACE_VARIANT,
                                supporting,
                            )),
                    )
                    .child(switch)
                    .into_any_element()
            };
        let regex_switch = MaterialSwitch::new("log-side-regex", "正则搜索")
            .icons(SwitchIcons::Both)
            .checked(self.settings.log_regex)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.settings.log_regex = *on;
                this.persist_settings();
                cx.notify();
            }));
        let hide_switch = MaterialSwitch::new("log-side-hide", "排除匹配")
            .icons(SwitchIcons::Both)
            .checked(self.settings.log_hide_enabled)
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.settings.log_hide_enabled = *on;
                this.persist_settings();
                if this.log_follow {
                    this.scrolls.logs.set_offset(Point::default());
                }
                cx.notify();
            }));
        let hide_field = TextField::new("log-hide-rule-side", &self.logs_hide_query)
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .label("排除规则")
            .leading_icon(icon("block", 18., ColorRole::ON_SURFACE_VARIANT))
            .error(hide_error.is_some())
            .supporting_text(
                hide_error
                    .unwrap_or_else(|| "空格分隔多个正则条件，全部命中才隐藏。".into()),
            )
            .w_full();
        let limit_field = TextField::new("log-limit", &self.logs_limit_input)
            .variant(TextFieldVariant::Outlined)
            .density(TextFieldDensity::Compact)
            .label("日志保留条数")
            .input_type(TextFieldInputType::Number)
            .error(limit_error.is_some())
            .supporting_text(
                limit_error
                    .map(str::to_owned)
                    .unwrap_or_else(|| "超过后自动丢弃最早的日志。".into()),
            )
            .w_full();
        let content = div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(rem(24.))
            .py(rem(8.))
            .flex()
            .flex_col()
            .gap(rem(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .child(text(
                        TypeRole::TitleSmall,
                        ColorRole::ON_SURFACE,
                        "搜索与筛选",
                    ))
                    .child(text(
                        TypeRole::BodySmall,
                        ColorRole::ON_SURFACE_VARIANT,
                        "搜索框输入多个词时需全部命中；在词前加减号表示排除。",
                    ))
                    .child(switch_row(
                        "正则搜索",
                        "搜索词与排除规则按正则表达式解析。",
                        regex_switch.into_any_element(),
                    ))
                    .child(switch_row(
                        "排除匹配",
                        "隐藏命中排除规则的日志行。",
                        hide_switch.into_any_element(),
                    ))
                    .child(input_context_menu(
                        "input-menu-log-hide",
                        self.logs_hide_query.clone(),
                        hide_field,
                    )),
            )
            .child(
                div()
                    .h(px(1.))
                    .w_full()
                    .bg(color(ColorRole::OUTLINE_VARIANT)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.))
                    .child(text(
                        TypeRole::TitleSmall,
                        ColorRole::ON_SURFACE,
                        "显示",
                    ))
                    .child(input_context_menu(
                        "input-menu-log-limit",
                        self.logs_limit_input.clone(),
                        limit_field,
                    )),
            );
        Some(
            MaterialSideSheet::new("log-settings-sheet")
                .open(true)
                .modal(true)
                .contained(true)
                .headline("日志设置")
                .close_button("关闭")
                .width(rem(380.))
                .on_dismiss(dismiss)
                .child(content)
                .into_any_element(),
        )
    }

    /// The dialogs, over the whole window including the title bar. Mounted
    /// only while open, so they never animate in from stale content.
    fn render_dialogs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Over the whole window, dismissed by its scrim and by Escape alike.
        let view = cx.weak_entity();
        let framed = |dialog: MaterialDialog| {
            let view = view.clone();
            dialog
                .modal(true)
                .contained(true)
                .dismiss_on_scrim(true)
                .dismiss_on_escape(true)
                .on_dismiss(move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.import_open = false;
                        this.local_open = false;
                        this.confirm_delete = None;
                        this.confirm_uninstall_helper = false;
                        this.profile_error = None;
                        this.local_error = None;
                        cx.notify();
                    });
                })
        };
        let inner = if self.import_open {
            let field = TextField::new("sub-url", &self.sub_url)
                .variant(TextFieldVariant::Outlined)
                .label("订阅链接")
                .placeholder("https://example.com/subscription")
                .input_type(TextFieldInputType::Url)
                .leading_icon(icon("link", 20., ColorRole::ON_SURFACE_VARIANT))
                .error(self.profile_error.is_some())
                .w_full();
            framed(
                MaterialDialog::new("import-dialog")
                    .icon(icon("cloud_download", 24., ColorRole::PRIMARY))
                    .headline("导入订阅")
                    .width(480.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .flex()
                            .flex_col()
                            .gap(rem(12.))
                            .child(input_context_menu(
                                "input-menu-sub-url",
                                self.sub_url.clone(),
                                field,
                            ))
                            .when_some(self.profile_error.clone(), |d, error| {
                                d.child(notice_banner("import-error", NoticeKind::Danger, error))
                            })
                            .child(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                "只接受 Concord 可加载的 YAML 订阅。导入后会自动选中，内核运行时立即切换。",
                            )),
                    )
                    .action(
                        material_button("import-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_import(cx)
                            })),
                    )
                    .action(
                        busy_button(
                            "import-confirm",
                            ButtonVariant::Filled,
                            icon("cloud_download", 18., ColorRole::ON_PRIMARY),
                            "导入",
                            self.importing,
                            cx,
                        )
                        .disabled(self.importing)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.import_profile(cx);
                        })),
                    ),
            )
            .into_any_element()
        } else if self.local_open {
            let field = TextField::new("local-path", &self.local_path)
                .variant(TextFieldVariant::Outlined)
                .label("配置文件路径")
                .float_label(true)
                .leading_icon(icon("folder_open", 20., ColorRole::ON_SURFACE_VARIANT))
                .error(self.local_error.is_some())
                .w_full();
            let browse = busy_button(
                "browse-local-config",
                ButtonVariant::Outlined,
                icon("folder_open", 18., ColorRole::PRIMARY),
                "浏览",
                self.local_browsing,
                cx,
            )
            .disabled(self.local_browsing)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.browse_local_config(window, cx);
            }));
            framed(
                MaterialDialog::new("local-import-dialog")
                    .icon(icon("folder_open", 24., ColorRole::PRIMARY))
                    .headline("导入本地配置")
                    .width(540.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .flex()
                            .flex_col()
                            .gap(rem(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(rem(8.))
                                    .child(div().flex_1().min_w_0().child(input_context_menu(
                                        "input-menu-local-path",
                                        self.local_path.clone(),
                                        field,
                                    )))
                                    .child(browse),
                            )
                            .when_some(self.local_error.clone(), |d, error| {
                                d.child(notice_banner(
                                    "local-import-error",
                                    NoticeKind::Danger,
                                    error,
                                ))
                            })
                            .child(text(
                                TypeRole::BodyMedium,
                                ColorRole::ON_SURFACE_VARIANT,
                                "支持 Concord 可加载的 YAML 配置（proxies、proxy-providers、proxy-groups）；文件会复制到 myhomo 数据目录，导入后自动选中。",
                            )),
                    )
                    .action(
                        material_button("local-import-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_local_import(cx)
                            })),
                    )
                    .action(
                        busy_button(
                            "local-import-confirm",
                            ButtonVariant::Filled,
                            icon("folder_open", 18., ColorRole::ON_PRIMARY),
                            "导入",
                            self.local_importing,
                            cx,
                        )
                        .disabled(self.local_importing)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.import_local_profile(cx);
                        })),
                    ),
            )
            .into_any_element()
        } else if let Some(profile) = self.confirm_delete.clone() {
            let kind = if profile.is_local() { "本地配置" } else { "订阅" };
            let text = format!(
                "将删除{kind}「{}」及其本地配置文件，此操作不可撤销。",
                profile.name
            );
            framed(
                MaterialDialog::new("delete-profile-dialog")
                    .icon(icon("delete", 24., ColorRole::ERROR))
                    .headline(format!("删除{kind}？"))
                    .supporting_text(text)
                    .width(440.)
                    .action(
                        material_button("delete-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_delete = None;
                                cx.notify();
                            })),
                    )
                    .action(
                        material_button("delete-confirm", ButtonVariant::Filled)
                            .tone(ButtonTone::Danger)
                            .label("删除")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                if let Some(profile) = this.confirm_delete.take() {
                                    this.delete_profile(profile);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
        } else if self.confirm_uninstall_helper {
            framed(
                MaterialDialog::new("uninstall-helper-dialog")
                    .icon(icon("delete", 24., ColorRole::ERROR))
                    .headline("卸载 Helper 服务？")
                    .supporting_text(
                        "TUN 模式会随之关闭，由 Helper 托管的内核会停止。之后需要时可以重新安装，再授权一次即可。",
                    )
                    .width(440.)
                    .action(
                        material_button("uninstall-helper-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_uninstall_helper = false;
                                cx.notify();
                            })),
                    )
                    .action(
                        material_button("uninstall-helper-confirm", ButtonVariant::Filled)
                            .tone(ButtonTone::Danger)
                            .label("卸载")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_uninstall_helper = false;
                                this.uninstall_helper(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else {
            return None;
        };
        Some(div().absolute().inset_0().child(inner).into_any_element())
    }

    fn render_current_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.page {
            "groups" => self.page_groups(cx),
            "profiles" => self.page_profiles(cx),
            "rules" => self.page_rules(cx),
            "connections" => self.page_connections(cx),
            "logs" => self.page_logs(cx),
            "settings" => self.page_settings(cx),
            _ => self.page_home(cx),
        }
    }
}

fn parse_port(value: &str) -> Option<u16> {
    value.trim().parse::<u16>().ok().filter(|p| *p >= 1024)
}

#[cfg(windows)]
fn window_hwnd(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window)
        .ok()
        .map(|handle| handle.as_raw())
    {
        Some(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
fn window_hwnd(_window: &Window) -> isize {
    0
}

/// 窗口最小化时 `window_bounds()` 报的是恢复后的普通位置，不应当作当前几何保存。
#[cfg(windows)]
fn window_is_minimized(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
    let hwnd = window_hwnd(window);
    hwnd != 0 && unsafe { IsIconic(hwnd as _) } != 0
}

#[cfg(not(windows))]
fn window_is_minimized(_window: &Window) -> bool {
    false
}

impl Render for Myhomo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        self.width = f32::from(viewport.width)
            - RAIL_WIDTH
            - self.rail_extra(f32::from(viewport.width))
            - PANE_MARGIN;
        self.height = f32::from(viewport.height) - TITLE_BAR_HEIGHT - PANE_MARGIN;
        if self.import_focus {
            // The dialog moves the focus to its own surface on the frame it
            // opens; the field takes it back on the next one.
            self.import_focus = false;
            let input = self.sub_url.clone();
            window.on_next_frame(move |window, cx| {
                input.update(cx, |state, cx| state.focus(window, cx));
            });
        }
        if let Some(path) = self.pending_local_path.take() {
            self.local_path
                .update(cx, |state, cx| state.set_value(path, window, cx));
        }
        if self.local_focus {
            self.local_focus = false;
            let input = self.local_path.clone();
            window.on_next_frame(move |window, cx| {
                input.update(cx, |state, cx| state.focus(window, cx));
            });
        }
        if self.config_focus {
            self.config_focus = false;
            let input = self.editor_text.clone();
            window.on_next_frame(move |window, cx| {
                input.update(cx, |state, cx| state.focus(window, cx));
            });
        }
        if self.port_focus {
            self.port_focus = false;
            let input = self.mixed_port_input.clone();
            window.on_next_frame(move |window, cx| {
                input.update(cx, |state, cx| state.focus(window, cx));
            });
        }
        let page = self.render_current_page(cx);
        let rail = self.render_rail(viewport, cx);
        let floating_rail = self.render_floating_rail(viewport, cx);
        let snackbar = self.render_snackbar(cx);
        let dialog = self.render_dialogs(cx);
        let sheet = self.render_log_sheet(cx);
        let sheet_open = sheet.is_some();
        let over_dialog = dialog.is_some();
        // The modal log sheet covers the whole window, including the caption
        // buttons, so the title bar draws no caption controls while it is up.
        let titlebar = if sheet_open {
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(TITLE_BAR_HEIGHT))
                .px(rem(16.))
                .bg(color(ColorRole::SURFACE_CONTAINER))
                .child(text(
                    TypeRole::TitleSmall,
                    ColorRole::ON_SURFACE_VARIANT,
                    "myhomo",
                ))
                .into_any_element()
        } else {
            TitleBar::new("app-titlebar", px(TITLE_BAR_HEIGHT), caption_labels())
                .bg(color(ColorRole::SURFACE_CONTAINER))
                .child(
                    text(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, "myhomo").flex_1(),
                )
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(font_family())
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(
                div()
                    // Moving the window leaves the focus in an open dialog,
                    // where the page's own focus would take it.
                    .when(over_dialog, |d| {
                        d.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    })
                    .child(titlebar),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(rail)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .mr(rem(PANE_MARGIN))
                            .mb(rem(PANE_MARGIN))
                            .rounded(rem(24.))
                            .bg(color(ColorRole::SURFACE))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(page)
                            .children(snackbar),
                    )
                    .children(floating_rail),
            )
            .children(dialog)
            .children(sheet)
    }
}
