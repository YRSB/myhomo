use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::base::TextSelection;
use gpui_kit::base::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::color::Scheme;
use gpui_kit_material::color::themes::{Contrast, ThemeMode};
use gpui_kit_material::motion::{MotionScheme, set_motion_scheme};
use gpui_kit_material::prelude::*;
use gpui_kit_material::theme;
use gpui_kit_material::tokens::{elevation, shape::RADIUS_LARGE};

use crate::app_task::{send_task, TaskEvent};
use crate::backend::api::{
    Api, Connections, DelayHistory, ProxyInfo, ProxyProvider, RuleItem, RuleProvider,
};
use crate::backend::autolaunch;
use crate::backend::build_info::data_dir;
use crate::backend::config::{
    BackupFile, ConnsSort, DEFAULT_DELAY_TIMEOUT_MS, DEFAULT_TEST_URL, DnsCacheAlgorithm,
    DnsEnhancedMode, DnsFakeIpFilterMode, DnsOverrideKey, EDITOR_FONT_SIZES, InterfaceNameMode,
    ProcessMatchMode, Settings, TunCongestionController, apply_backup, backup_json, load_settings,
    parse_backup, parse_hosts_entries, parse_policy_entries, reset_dns_setting, save_settings,
    split_list,
};
use crate::backend::file_dialog;
use crate::backend::geo::{GeoKind, download_geo_file, validate_geo_url};
use crate::backend::helper;
use crate::backend::hotkeys;
use crate::backend::kernel::{
    Core, CoreEvent, TunEnableAction, TunFailure, TunOwner, TunRuntime, current_platform,
    helper_auth_failure, plan_tun_enable_action, send_event, should_rebuild_session_after_helper,
    validate_config_text,
};
use crate::backend::profile::{
    Profile, download_profile, fetch_provider_traffic,
    import_local_profile as import_local_file, load_profiles, provider_source_path,
    save_profile_text, save_profiles,
};
use crate::backend::sysinfo::process_memory_bytes;
use crate::backend::system_proxy;
use crate::backend::update::{self, UpdateInfo};
use crate::backend::usage::{self, TrafficUsage, load_usage, save_usage};
use crate::domain::query::hide_rule_error;
use crate::domain::time::{clock_text, now_day_hour, now_unix};
use crate::domain::connections::ConnRowsCache;
use crate::domain::log::{LogLine, LogFilter, LogFilterSpec, log_row_text};
use crate::ui::*;

fn yaml_editor_state(
    window: &mut Window,
    cx: &mut gpui_kit::Context<EditorState>,
    line_wrap: bool,
) -> EditorState {
    let mut state = EditorState::new(window, cx)
        .language("yaml")
        .folding(true)
        .auto_close(false)
        .smart_indent(false)
        .searchable(false)
        .soft_wrap(line_wrap);
    state.set_highlighter_factory(crate::yaml::highlighter_factory(), cx);
    state
}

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

pub(crate) const PAGES: [PageDef; 8] = [
    PageDef { id: "home", label: "首页", icon: "home" },
    PageDef { id: "groups", label: "代理组", icon: "hub" },
    PageDef { id: "profiles", label: "订阅", icon: "cloud_download" },
    PageDef { id: "rules", label: "规则", icon: "rule" },
    PageDef { id: "connections", label: "连接", icon: "swap_vert" },
    PageDef { id: "usage", label: "流量", icon: "monitoring" },
    PageDef { id: "logs", label: "日志", icon: "receipt_long" },
    PageDef { id: "settings", label: "设置", icon: "settings" },
];

pub(crate) const APPEARANCES: [(&str, &str, &str); 3] = [
    ("system", "跟随系统", "brightness_auto"),
    ("light", "浅色", "light_mode"),
    ("dark", "深色", "dark_mode"),
];

pub(crate) const MODES: [(&str, &str, &str); 3] = [
    ("rule", "规则", "call_split"),
    ("global", "全局", "public"),
    ("direct", "直连", "bolt"),
];

pub(crate) const CONN_REFRESH_OPTIONS: [(u64, &str); 4] = [
    (1000, "1 秒"),
    (1500, "1.5 秒"),
    (2000, "2 秒"),
    (5000, "5 秒"),
];
pub(crate) const DEFAULT_CONN_REFRESH_MS: u64 = 1500;

/// 流量统计全量重写 `usage.json` 的落盘间隔。过短会持续磨损 SSD；
/// 退出、关闭与内核停止时仍立即落盘，崩溃最多丢一个间隔的数据。
const USAGE_FLUSH_INTERVAL: Duration = Duration::from_secs(120);

pub(crate) const CONN_SORTS: [(ConnsSort, &str); 9] = [
    (ConnsSort::Start, "开始时间"),
    (ConnsSort::Host, "目标"),
    (ConnsSort::Process, "进程"),
    (ConnsSort::Rule, "规则"),
    (ConnsSort::Chains, "代理链"),
    (ConnsSort::Network, "网络类型"),
    (ConnsSort::Source, "源地址"),
    (ConnsSort::Speed, "速度"),
    (ConnsSort::Total, "总流量"),
];

pub(crate) fn mode_label(mode: &str) -> &'static str {
    MODES
        .iter()
        .find(|(id, ..)| *id == mode)
        .map(|(_, label, _)| *label)
        .unwrap_or("规则")
}

const GROUP_TEST_CONCURRENCY: usize = 8;

const RAIL_TOP_INSET: f32 = 44.;
const RAIL_MENU_SIZE: f32 = 40.;
const RAIL_MENU_GAP: f32 = 4.;
const RAIL_FAB_SIZE: f32 = 56.;
const RAIL_HEADER_GAP: f32 = 40.;
const RAIL_DESTINATION_GAP: f32 = 4.;
const RAIL_BOTTOM_INSET: f32 = 20.;
const RAIL_OVERFLOW_LIFT: f32 = 28.;
const RAIL_OVERFLOW_DROP: f32 = 16.;

pub(crate) const LOG_LEVELS: [(&str, &str); 5] = [
    ("silent", "静默"),
    ("error", "错误"),
    ("warning", "警告"),
    ("info", "信息"),
    ("debug", "调试"),
];

pub(crate) const DNS_MODES: [(DnsEnhancedMode, &str); 2] = [
    (DnsEnhancedMode::FakeIp, "Fake-IP"),
    (DnsEnhancedMode::RedirHost, "Redir-Host"),
];

pub(crate) const DNS_FILTER_MODES: [(DnsFakeIpFilterMode, &str); 3] = [
    (DnsFakeIpFilterMode::Blacklist, "黑名单"),
    (DnsFakeIpFilterMode::Whitelist, "白名单"),
    (DnsFakeIpFilterMode::Rule, "规则"),
];

pub(crate) const DNS_CACHE_ALGORITHMS: [(DnsCacheAlgorithm, &str); 2] = [
    (DnsCacheAlgorithm::Lru, "LRU"),
    (DnsCacheAlgorithm::Arc, "ARC"),
];

pub(crate) const INTERFACE_NAME_MODES: [(InterfaceNameMode, &str); 3] = [
    (InterfaceNameMode::Follow, "跟随配置"),
    (InterfaceNameMode::Clear, "清空"),
    (InterfaceNameMode::Custom, "自定义"),
];

pub(crate) const TUN_CONGESTION_CONTROLLERS: [(TunCongestionController, &str); 3] = [
    (TunCongestionController::Cubic, "cubic"),
    (TunCongestionController::Reno, "reno"),
    (TunCongestionController::Bbr, "bbr"),
];

pub(crate) const PROCESS_MATCH_MODES: [(ProcessMatchMode, &str); 3] = [
    (ProcessMatchMode::Strict, "strict"),
    (ProcessMatchMode::Always, "always"),
    (ProcessMatchMode::Off, "off"),
];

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

/// 设置页中可整行点击、在对话框内单独编辑的字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingField {
    MixedPort,
    ControllerPort,
    Secret,
    InterfaceName,
    GeoInterval,
    ProxyBypass,
    Hosts,
    DnsHijack,
    TunMtu,
    TunUdpTimeout,
    TunRouteAddress,
    TunRouteExclude,
    TestUrl,
    DelayTimeout,
    UserAgent,
    DnsOverride(DnsOverrideKey),
}

impl SettingField {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::MixedPort => "混合代理端口",
            Self::ControllerPort => "外部控制端口",
            Self::Secret => "控制密钥",
            Self::InterfaceName => "出站接口名",
            Self::GeoInterval => "自动更新间隔",
            Self::ProxyBypass => "排除域名",
            Self::Hosts => "Hosts 覆写",
            Self::DnsHijack => "DNS 劫持",
            Self::TunMtu => "MTU",
            Self::TunUdpTimeout => "UDP 超时（秒）",
            Self::TunRouteAddress => "路由地址（route-address）",
            Self::TunRouteExclude => "排除路由地址",
            Self::TestUrl => "测速链接",
            Self::DelayTimeout => "延迟测试超时",
            Self::UserAgent => "User-Agent",
            Self::DnsOverride(key) => key.label(),
        }
    }

    pub(crate) fn icon_name(self) -> &'static str {
        match self {
            Self::MixedPort => "swap_horiz",
            Self::ControllerPort => "settings_ethernet",
            Self::Secret => "key",
            Self::InterfaceName => "tune",
            Self::GeoInterval => "schedule",
            Self::ProxyBypass => "block",
            Self::Hosts | Self::DnsHijack => "dns",
            Self::TunMtu => "tune",
            Self::TunUdpTimeout => "timer",
            Self::TunRouteAddress => "route",
            Self::TunRouteExclude => "block",
            Self::TestUrl => "link",
            Self::DelayTimeout => "timer",
            Self::UserAgent => "http",
            Self::DnsOverride(_) => "dns",
        }
    }

    fn dialog_supporting(self) -> &'static str {
        match self {
            Self::MixedPort => "HTTP / SOCKS 共用；运行中保存立即生效。",
            Self::ControllerPort => "仅监听 127.0.0.1；重启内核后生效。",
            Self::Secret => "本机控制接口的 Bearer 密钥；重启内核后生效。",
            Self::InterfaceName => "出站接口模式选择「自定义」时生效；自定义模式下不能为空。",
            Self::GeoInterval => "每隔多少小时检查一次到期的地理数据文件；1–720 小时。",
            Self::ProxyBypass => "分号或逗号分隔；保存后立即应用到已开启的系统代理。",
            Self::Hosts => "域名=地址，分号或逗号分隔，例如 example.com=1.2.3.4；留空清除覆写。",
            Self::DnsHijack => "逗号分隔，例如 any:53；保存后在内核运行且开启 TUN 时重载。",
            Self::TunMtu => "范围 1280–65535；TUN 运行时保存后重载。",
            Self::TunUdpTimeout => "范围 1–86400 秒；TUN 运行时保存后重载。",
            Self::TunRouteAddress => "逗号分隔的 CIDR，留空使用内核默认路由。",
            Self::TunRouteExclude => "逗号分隔的 CIDR，例如 10.0.0.0/8。",
            Self::TestUrl => "http/https 地址，用于延迟测试与测速。",
            Self::DelayTimeout => "毫秒，500–60000。",
            Self::UserAgent => "留空使用 clash.meta；写入内核 global-ua。",
            Self::DnsOverride(key) => match key {
                DnsOverrideKey::Nameserver => "逗号分隔，例如 https://doh.pub/dns-query；留空沿用订阅。",
                DnsOverrideKey::Fallback => "逗号分隔；留空沿用订阅。",
                DnsOverrideKey::ProxyServerNameserver => "解析代理节点域名，逗号分隔；留空沿用订阅。",
                DnsOverrideKey::FakeIpRange => "例如 198.18.0.1/16；留空沿用订阅。",
                DnsOverrideKey::FakeIpRange6 => "例如 fdfe:dcba:9876::1/64；留空沿用订阅。",
                DnsOverrideKey::FakeIpFilter => "逗号分隔，例如 *.local, localhost；留空沿用订阅。",
                DnsOverrideKey::DefaultNameserver => "用于解析 DNS 服务器域名，逗号分隔；留空沿用订阅。",
                DnsOverrideKey::NameserverPolicy => "域名=服务器，分号分隔，例如 example.com=1.1.1.1；留空沿用订阅。",
                DnsOverrideKey::FakeIpTtl => "0–86400 之间的整数（秒）。",
                DnsOverrideKey::CacheMaxSize => "1–1000000 之间的整数（条）。",
                DnsOverrideKey::Ipv6Timeout => "1–60000 之间的整数（毫秒）。",
                DnsOverrideKey::FallbackFilterGeoipCode => "例如 CN；留空沿用订阅。",
                DnsOverrideKey::FallbackFilterGeosite => "逗号分隔；留空沿用订阅。",
                DnsOverrideKey::FallbackFilterIpcidr => "逗号分隔，例如 203.0.113.0/24；留空沿用订阅。",
                DnsOverrideKey::FallbackFilterDomain => "逗号分隔，例如 +.google.com；留空沿用订阅。",
                _ => "",
            },
        }
    }

    fn placeholder(self) -> Option<&'static str> {
        match self {
            Self::MixedPort | Self::ControllerPort => Some("1–65535"),
            Self::Secret => Some("控制接口密钥"),
            Self::InterfaceName => Some("例如 myhomo0"),
            Self::GeoInterval => Some("24"),
            Self::ProxyBypass => Some("localhost;127.0.0.1"),
            Self::Hosts => Some("example.com=1.2.3.4"),
            Self::DnsHijack => Some("any:53"),
            Self::TunMtu => Some("1280–65535"),
            Self::TunUdpTimeout => Some("300"),
            Self::TunRouteAddress => Some("例如 0.0.0.0/0"),
            Self::TunRouteExclude => Some("例如 10.0.0.0/8"),
            Self::TestUrl => Some("https://www.gstatic.com/generate_204"),
            Self::DelayTimeout => Some("500–60000"),
            Self::UserAgent => None,
            Self::DnsOverride(key) => match key {
                DnsOverrideKey::Nameserver => Some("https://doh.pub/dns-query"),
                DnsOverrideKey::Fallback => Some("例如 1.1.1.1"),
                DnsOverrideKey::ProxyServerNameserver => Some("例如 223.5.5.5"),
                DnsOverrideKey::FakeIpRange => Some("198.18.0.1/16"),
                DnsOverrideKey::FakeIpRange6 => Some("fdfe:dcba:9876::1/64"),
                DnsOverrideKey::FakeIpFilter => Some("*.local, localhost"),
                DnsOverrideKey::DefaultNameserver => Some("223.5.5.5"),
                DnsOverrideKey::NameserverPolicy => Some("example.com=1.1.1.1"),
                DnsOverrideKey::FakeIpTtl => Some("1"),
                DnsOverrideKey::CacheMaxSize => Some("4096"),
                DnsOverrideKey::Ipv6Timeout => Some("100"),
                DnsOverrideKey::FallbackFilterGeoipCode => Some("CN"),
                DnsOverrideKey::FallbackFilterGeosite => Some("cn"),
                DnsOverrideKey::FallbackFilterIpcidr => Some("203.0.113.0/24"),
                DnsOverrideKey::FallbackFilterDomain => Some("+.google.com"),
                _ => None,
            },
        }
    }

    fn input_type(self) -> Option<TextFieldInputType> {
        match self {
            Self::MixedPort | Self::ControllerPort | Self::GeoInterval | Self::DelayTimeout => {
                Some(TextFieldInputType::Number)
            }
            Self::TunMtu | Self::TunUdpTimeout => Some(TextFieldInputType::Number),
            Self::DnsOverride(key) => match key {
                DnsOverrideKey::FakeIpTtl
                | DnsOverrideKey::CacheMaxSize
                | DnsOverrideKey::Ipv6Timeout => Some(TextFieldInputType::Number),
                _ => None,
            },
            _ => None,
        }
    }

    fn input_id(self) -> &'static str {
        match self {
            Self::MixedPort => "mixed-port-dialog",
            Self::ControllerPort => "controller-port-dialog",
            Self::Secret => "controller-secret-dialog",
            Self::InterfaceName => "interface-name-dialog",
            Self::GeoInterval => "geo-interval-dialog",
            Self::ProxyBypass => "proxy-bypass-dialog",
            Self::Hosts => "dns-hosts-dialog",
            Self::DnsHijack => "tun-hijack-dialog",
            Self::TunMtu => "tun-mtu-dialog",
            Self::TunUdpTimeout => "tun-udp-timeout-dialog",
            Self::TunRouteAddress => "tun-route-address-dialog",
            Self::TunRouteExclude => "tun-route-exclude-dialog",
            Self::TestUrl => "test-url-dialog",
            Self::DelayTimeout => "test-timeout-dialog",
            Self::UserAgent => "user-agent-dialog",
            Self::DnsOverride(key) => match key {
                DnsOverrideKey::Nameserver => "dns-nameserver",
                DnsOverrideKey::Fallback => "dns-fallback",
                DnsOverrideKey::ProxyServerNameserver => "dns-proxy-ns",
                DnsOverrideKey::FakeIpRange => "dns-fake-range",
                DnsOverrideKey::FakeIpRange6 => "dns-fake-range6",
                DnsOverrideKey::FakeIpFilter => "dns-fake-filter",
                DnsOverrideKey::DefaultNameserver => "dns-default-nameserver",
                DnsOverrideKey::NameserverPolicy => "dns-nameserver-policy",
                DnsOverrideKey::FakeIpTtl => "dns-fake-ttl",
                DnsOverrideKey::CacheMaxSize => "dns-cache-max",
                DnsOverrideKey::Ipv6Timeout => "dns-ipv6-timeout",
                DnsOverrideKey::FallbackFilterGeoipCode => "dns-geoip-code",
                DnsOverrideKey::FallbackFilterGeosite => "dns-fallback-geosite",
                DnsOverrideKey::FallbackFilterIpcidr => "dns-fallback-ipcidr",
                DnsOverrideKey::FallbackFilterDomain => "dns-fallback-domain",
                _ => "dns-override-dialog",
            },
        }
    }

    fn context_menu_id(self) -> &'static str {
        match self {
            Self::MixedPort => "input-menu-mixed-port",
            Self::ControllerPort => "input-menu-controller-port",
            Self::Secret => "input-menu-secret",
            Self::InterfaceName => "input-menu-interface-name",
            Self::GeoInterval => "input-menu-geo-interval",
            Self::ProxyBypass => "input-menu-proxy-bypass",
            Self::Hosts => "input-menu-dns-hosts",
            Self::DnsHijack => "input-menu-tun-hijack",
            Self::TunMtu => "input-menu-tun-mtu",
            Self::TunUdpTimeout => "input-menu-tun-udp-timeout",
            Self::TunRouteAddress => "input-menu-tun-route-address",
            Self::TunRouteExclude => "input-menu-tun-route-exclude",
            Self::TestUrl => "input-menu-test-url",
            Self::DelayTimeout => "input-menu-test-timeout",
            Self::UserAgent => "input-menu-user-agent",
            Self::DnsOverride(key) => match key {
                DnsOverrideKey::Nameserver => "input-menu-dns-nameserver",
                DnsOverrideKey::Fallback => "input-menu-dns-fallback",
                DnsOverrideKey::ProxyServerNameserver => "input-menu-dns-proxy-ns",
                DnsOverrideKey::FakeIpRange => "input-menu-dns-fake-range",
                DnsOverrideKey::FakeIpRange6 => "input-menu-dns-fake-range6",
                DnsOverrideKey::FakeIpFilter => "input-menu-dns-fake-filter",
                DnsOverrideKey::DefaultNameserver => "input-menu-dns-default-nameserver",
                DnsOverrideKey::NameserverPolicy => "input-menu-dns-policy",
                DnsOverrideKey::FakeIpTtl => "input-menu-dns-fake-ttl",
                DnsOverrideKey::CacheMaxSize => "input-menu-dns-cache-max",
                DnsOverrideKey::Ipv6Timeout => "input-menu-dns-ipv6-timeout",
                DnsOverrideKey::FallbackFilterGeoipCode => "input-menu-dns-geoip-code",
                DnsOverrideKey::FallbackFilterGeosite => "input-menu-dns-geosite",
                DnsOverrideKey::FallbackFilterIpcidr => "input-menu-dns-ipcidr",
                DnsOverrideKey::FallbackFilterDomain => "input-menu-dns-domain",
                _ => "input-menu-dns-override",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsPane {
    Kernel,
    SystemIntegration,
    Dns,
    Network,
    Appearance,
    Startup,
    Traffic,
    Hotkeys,
    About,
}

impl SettingsPane {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Kernel => "内核",
            Self::SystemIntegration => "系统集成",
            Self::Dns => "DNS",
            Self::Network => "网络与测速",
            Self::Appearance => "外观与编辑",
            Self::Startup => "启动与窗口",
            Self::Traffic => "流量统计",
            Self::Hotkeys => "快捷键",
            Self::About => "关于更新与备份",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Kernel => "memory",
            Self::SystemIntegration => "public",
            Self::Dns => "dns",
            Self::Network => "speed",
            Self::Appearance => "palette",
            Self::Startup => "power_settings_new",
            Self::Traffic => "monitoring",
            Self::Hotkeys => "keyboard",
            Self::About => "info",
        }
    }

    pub(crate) fn tint(self) -> Tint {
        match self {
            Self::Kernel => Tint::Blue,
            Self::SystemIntegration => Tint::Teal,
            Self::Dns => Tint::Purple,
            Self::Network => Tint::Green,
            Self::Appearance => Tint::Orange,
            Self::Startup => Tint::Pink,
            Self::Traffic => Tint::Blue,
            Self::Hotkeys => Tint::Purple,
            Self::About => Tint::Amber,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProfilesView {
    List,
    Config(String),
    Runtime,
    ProviderConfig(ProviderConfigView),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProviderConfigView {
    pub(crate) name: String,
    /// 源文件相对 data_dir 的显示路径；无法解析时为 None。
    pub(crate) source: Option<String>,
    /// 解析或读取源文件失败时的提示。
    pub(crate) error: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsageChart {
    Main,
    Drilldown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UsageChartHover {
    pub chart: UsageChart,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UsageChartFocus {
    Hour(u8),
    Day(String),
}

/// One connection's throughput between consecutive polls of `/connections`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ConnSpeed {
    pub down: f64,
    pub up: f64,
    at: Option<Instant>,
    mark_down: u64,
    mark_up: u64,
}

impl ConnSpeed {
    #[cfg(test)]
    pub(crate) fn rates(down: f64, up: f64) -> Self {
        Self {
            down,
            up,
            ..Default::default()
        }
    }
}

pub(crate) const LOG_LIMIT_MIN: usize = 10;
pub(crate) const LOG_LIMIT_MAX: usize = 100_000;

/// Parses the retention field: a whole number in the accepted range.
pub(crate) fn parse_log_limit(text: &str) -> Result<usize, &'static str> {
    match text.trim().parse::<usize>() {
        Ok(value) if (LOG_LIMIT_MIN..=LOG_LIMIT_MAX).contains(&value) => Ok(value),
        _ => Err("请输入 10–100000 之间的整数"),
    }
}

#[derive(Default)]
pub(crate) struct Scrolls {    pub home: ScrollHandle,
    pub groups: ScrollHandle,
    pub groups_tabs: ScrollHandle,
    pub profiles: ScrollHandle,
    pub rules: ScrollHandle,
    pub rules_providers: ScrollHandle,
    pub connections: ScrollHandle,
    pub usage: ScrollHandle,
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

/// 清理连接详情选中文本中 wrap_value 插入的零宽断词提示。
pub(crate) fn clean_detail_selection(text: String) -> String {
    text.replace('\u{200B}', "")
}

/// 录制结果与其它动作冲突，等待用户选择替换或取消。
#[derive(Clone)]
pub(crate) struct HotkeyConflict {
    pub(crate) action: hotkeys::HotkeyAction,
    pub(crate) keys: String,
    pub(crate) others: Vec<hotkeys::HotkeyAction>,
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
    pub(crate) theme_menu_open: bool,

    pub(crate) core: Arc<Core>,
    task_tx: async_channel::Sender<TaskEvent>,
    pub(crate) settings: Settings,
    pub(crate) profiles: Vec<Profile>,
    pub(crate) profiles_view: ProfilesView,

    sub_url: Entity<InputState>,
    local_path: Entity<InputState>,
    pub(crate) editor_text: Entity<EditorState>,
    pub(crate) runtime_editor: Entity<EditorState>,
    /// The editor row under the latest right-click, shared across renders for
    /// the YAML fold context menu.
    pub(crate) editor_menu_row: EditorMenuRow,
    /// Whether the config editor currently has at least one folded node, which
    /// switches the header between `全部折叠` and `全部展开`.
    pub(crate) config_has_folds: bool,
    /// Same as `config_has_folds` for the runtime config editor.
    pub(crate) runtime_has_folds: bool,
    pub(crate) rules_query: Entity<InputState>,
    pub(crate) rule_providers_query: Entity<InputState>,
    pub(crate) proxies_query: Entity<InputState>,
    pub(crate) logs_query: Entity<InputState>,
    pub(crate) logs_hide_query: Entity<InputState>,
    logs_limit_input: Entity<InputState>,
    pub(crate) conns_query: Entity<InputState>,
    pub(crate) conns_hide_query: Entity<InputState>,
    pub(crate) conns_refresh_open: bool,
    pub(crate) conns_settings_open: bool,
    pub(crate) conns_detail_id: Option<String>,
    pub(crate) conns_list: ListState,
    pub(crate) conns_list_hints_pending: bool,
    pub(crate) conns_list_hints_requested: bool,
    pub(crate) conns_revision: u64,
    pub(crate) conns_rows_cache: Option<ConnRowsCache>,
    /// 详情抽屉最近一次右键时选中的文本，供右键菜单与 Ctrl+C 复制。
    pub(crate) conns_detail_selection: String,
    pub(crate) conns_sort_open: bool,
    pub(crate) group_options_open: bool,
    pub(crate) mixed_port_input: Entity<InputState>,
    pub(crate) controller_port_input: Entity<InputState>,
    /// 控制接口密钥输入框（与端口一起编辑）。
    pub(crate) secret_input: Entity<InputState>,
    pub(crate) test_url_input: Entity<InputState>,
    pub(crate) test_timeout_input: Entity<InputState>,
    pub(crate) log_level_open: bool,
    pub(crate) bypass_input: Entity<InputState>,
    pub(crate) tun_mtu_input: Entity<InputState>,
    pub(crate) tun_udp_timeout_input: Entity<InputState>,
    pub(crate) tun_dns_hijack_input: Entity<InputState>,
    pub(crate) tun_exclude_input: Entity<InputState>,
    pub(crate) tun_route_address_input: Entity<InputState>,
    pub(crate) interface_name_input: Entity<InputState>,
    pub(crate) dns_nameserver_input: Entity<InputState>,
    pub(crate) dns_fallback_input: Entity<InputState>,
    pub(crate) dns_proxy_ns_input: Entity<InputState>,
    pub(crate) dns_fake_ip_range_input: Entity<InputState>,
    pub(crate) dns_fake_ip_filter_input: Entity<InputState>,
    pub(crate) dns_default_nameserver_input: Entity<InputState>,
    pub(crate) dns_nameserver_policy_input: Entity<InputState>,
    pub(crate) dns_fake_ip_range6_input: Entity<InputState>,
    pub(crate) dns_fake_ip_ttl_input: Entity<InputState>,
    pub(crate) dns_cache_max_size_input: Entity<InputState>,
    pub(crate) dns_ipv6_timeout_input: Entity<InputState>,
    pub(crate) dns_geoip_code_input: Entity<InputState>,
    pub(crate) dns_fallback_geosite_input: Entity<InputState>,
    pub(crate) dns_fallback_ipcidr_input: Entity<InputState>,
    pub(crate) dns_fallback_domain_input: Entity<InputState>,
    pub(crate) hosts_input: Entity<InputState>,
    pub(crate) user_agent_input: Entity<InputState>,
    /// 是否打开“添加覆写项”侧边选择面板。
    dns_override_add_open: bool,
    /// 订阅自动更新设置对话框：正在编辑的订阅 id、草稿开关与间隔输入框。
    auto_update_dialog: Option<String>,
    auto_update_enabled: bool,
    auto_update_hours_input: Entity<InputState>,
    auto_update_error: Option<String>,
    /// 自动更新尝试时间，失败后避免每次检查都立刻重试。
    auto_update_attempts: HashMap<String, u64>,
    /// 地理数据下载地址输入框（按 GeoKind::index 排列），在地址对话框里编辑。
    geo_url_inputs: [Entity<InputState>; 3],
    /// 正在编辑下载地址的地理数据类型；None 时对话框关闭。
    geo_url_dialog: Option<GeoKind>,
    geo_url_error: Option<String>,
    pub(crate) geo_interval_input: Entity<InputState>,
    /// 正在下载的地理数据类型（按 GeoKind::index）；每种文件独立下载，互不阻塞。
    pub(crate) geo_updating: [bool; 3],
    /// 本地 GeoSite.dat 各分类的规则条目数（大写分类名为键），主页规则计数用。
    pub(crate) geosite_counts: HashMap<String, u64>,
    /// 地理数据更新尝试时间（按 GeoKind::index），失败后 5 分钟内不重试。
    geo_attempts: [u64; 3],
    pub(crate) dns_cache_busy: bool,
    pub(crate) fakeip_cache_busy: bool,
    pub(crate) backup_export_busy: bool,
    pub(crate) backup_import_busy: bool,
    confirm_restore: Option<BackupFile>,
    log_export_busy: bool,
    /// 当前打开的设置字段编辑对话框对应字段。
    pub(crate) setting_dialog: Option<SettingField>,
    setting_focus: bool,
    pub(crate) setting_error: Option<String>,
    /// Whether the import dialog is showing, and whether its field still
    /// needs the focus once the dialog is in the tree.
    import_open: bool,
    import_focus: bool,
    local_open: bool,
    local_focus: bool,
    local_importing: bool,
    /// 系统文件选择对话框正在后台线程中打开。
    local_browsing: bool,
    /// 对话框选中的路径，等下一帧拿到 window 后写进输入框。
    pending_local_path: Option<String>,
    local_error: Option<String>,

    config_text: String,
    pub(crate) config_editing: bool,
    config_focus: bool,
    pub(crate) config_saving: bool,
    pub(crate) config_error: Option<String>,
    pub(crate) runtime_error: Option<String>,

    pub(crate) kernel_running: bool,
    /// Between a start asked for and the kernel answering, or failing to.
    pub(crate) kernel_starting: bool,
    /// 窗口当前不可见（托盘隐藏或最小化）；驱动内核取数降频。
    window_hidden: bool,
    pub(crate) kernel_version: String,
    pub(crate) kernel_message: Option<String>,
    pub(crate) kernel_pid: u32,
    /// 本次内核进程的启动时刻；未运行或尚不知道时为 `None`。
    pub(crate) kernel_started_at: Option<Instant>,
    pub(crate) kernel_warnings: Vec<String>,
    pub(crate) helper_ready: bool,
    /// 已安装的 Helper 能响应，但其构建标识与当前应用不同，需要更新。
    pub(crate) helper_outdated: bool,
    pub(crate) helper_busy: bool,
    /// 当前内核会话的 TUN 运行态；`wanted` 镜像持久化的 `settings.tun`。
    pub(crate) tun: TunRuntime,

    pub(crate) update_state: UpdateState,
    /// 本次检查是否由用户手动触发；自动检查失败不弹提示条。
    update_manual: bool,

    pub(crate) proxies: HashMap<String, ProxyInfo>,
    pub(crate) proxies_loaded: bool,
    /// The groups in the order the subscription lists them.
    pub(crate) group_order: Vec<String>,
    /// Groups the user has unfolded on the proxy groups page. They start
    /// collapsed.
    pub(crate) expanded_groups: HashSet<String>,
    pub(crate) groups_tab: String,
    pub(crate) rules: Vec<RuleItem>,
    pub(crate) rules_loaded: bool,
    pub(crate) rules_providers_open: bool,
    /// The rule sets the rules refer to, in the order the rules first use them.
    pub(crate) rule_providers: Vec<RuleProvider>,
    rule_providers_loaded: bool,
    /// The proxy providers of the current config, in name order.
    pub(crate) proxy_providers: Vec<ProxyProvider>,
    pub(crate) proxy_providers_loaded: bool,
    pub(crate) proxy_provider_updating: HashSet<String>,
    pub(crate) rule_set_updating: HashSet<String>,
    pub(crate) conns: Connections,
    pub(crate) usage: TrafficUsage,
    /// 跟踪连接与内核累计流量，用于计算每次采样的流量增量。
    usage_tracker: usage::TrafficTracker,
    usage_dirty: bool,
    usage_saved_at: Instant,
    pub(crate) usage_query: Entity<InputState>,
    pub(crate) usage_range: usage::UsageRange,
    pub(crate) usage_dimension: usage::UsageDimension,
    pub(crate) usage_sort: usage::UsageSort,
    pub(crate) usage_sort_open: bool,
    pub(crate) usage_show_all: bool,
    pub(crate) usage_selected: Option<String>,
    pub(crate) usage_chart_focus: Option<UsageChartFocus>,
    pub(crate) usage_chart_hover: Option<UsageChartHover>,
    pub(crate) usage_export_busy: bool,
    pub(crate) confirm_clear_usage: bool,
    /// Per-connection throughput in bytes per second, keyed by connection id.
    pub(crate) conn_speeds: HashMap<String, ConnSpeed>,
    /// Throughput in bytes per second, smoothed over the last polls.
    pub(crate) rate_down: f64,
    pub(crate) rate_up: f64,
    /// 最近若干次轮询的下载速率（字节/秒），主页速率卡迷你图用。
    pub(crate) rate_history_down: VecDeque<f64>,
    /// 内核与界面进程的工作集内存（字节），最近一次采样。
    pub(crate) mem_kernel: Option<u64>,
    pub(crate) mem_self: Option<u64>,
    /// 正在拉取代理提供者流量的配置 ID；同一时刻只拉一个配置。
    provider_traffic_fetching: Option<String>,
    traffic_mark: Option<(Instant, u64, u64)>,
    pub(crate) logs: VecDeque<Rc<LogLine>>,
    /// 当前筛选条件对应的可见日志视图（新的在前）；日志到达或筛选变化时更新。
    pub(crate) logs_view: Rc<VecDeque<Rc<LogLine>>>,
    /// 构建 `logs_view` 所用的筛选条件与已编译匹配器。
    pub(crate) logs_filter: Option<LogFilter>,
    pub(crate) log_source_counts: HashMap<String, usize>,
    pub(crate) logs_list: ListState,
    /// 离开日志页期间可见视图有变化，列表需在下次进入时重建。
    pub(crate) logs_list_dirty: bool,
    /// 日志列表首次布局会丢弃行高提示，布局完成后需重新写入一次。
    pub(crate) logs_list_hints_pending: bool,
    /// 已为上述重写入请求过下一帧，避免零尺寸窗口反复重绘。
    pub(crate) logs_list_hints_requested: bool,
    pub(crate) log_filter: &'static str,
    pub(crate) log_settings_open: bool,
    pub(crate) log_source_open: bool,
    /// 日志页来源类型筛选；`None` 为全部。
    pub(crate) log_source: Option<String>,
    pub(crate) log_paused: bool,
    /// 最近一次在日志区右键时选中的文本，供右键菜单复制。
    pub(crate) log_context_selection: String,
    pub(crate) log_follow: bool,
    /// 下一条日志的稳定编号，用于日志行的按键状态与文本选择。
    logs_next_id: u64,
    /// 不在内核代理列表里的节点最近一次测速的延迟（毫秒）；0 表示超时或失败。
    pub(crate) delays: HashMap<String, u32>,
    /// 正在测速的代理组；全部测速时排队逐组进行。
    pub(crate) testing: HashSet<String>,
    pub(crate) testing_nodes: HashSet<String>,
    group_test_queue: Vec<String>,
    /// 本轮“全部测速”已经测过的叶子节点，避免同一节点被多个组重复测速。
    all_tested: HashSet<String>,

    importing: bool,
    pub(crate) updating_profile: Option<String>,
    profile_error: Option<String>,

    pub(crate) confirm_delete: Option<Profile>,
    pub(crate) confirm_uninstall_helper: bool,
    snackbar: Option<(String, u64)>,
    snackbar_seq: u64,

    pub(crate) settings_pane: SettingsPane,
    /// Whether a pane is open in the one-pane layout; the two-pane layout
    /// always shows the selected one.
    pub(crate) settings_pane_open: bool,
    /// The pane, if any, whose scroll position the page last showed.
    pub(crate) pane_shown: Option<SettingsPane>,
    pub(crate) hotkey_capture: Option<hotkeys::HotkeyAction>,
    pub(crate) hotkey_error: Option<String>,
    pub(crate) hotkey_conflict: Option<HotkeyConflict>,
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
        let mut settings = load_settings(&data_dir);
        if !CONN_REFRESH_OPTIONS
            .iter()
            .any(|(ms, _)| *ms == settings.conns_refresh_ms)
        {
            settings.conns_refresh_ms = DEFAULT_CONN_REFRESH_MS;
        }
        let profiles = load_profiles(&data_dir);
        let usage = load_usage(&data_dir);

        let sub_url = cx.new(|cx| InputState::new(window, cx));
        let local_path = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg!(windows) {
                r"C:\path\to\config.yaml"
            } else {
                "/path/to/config.yaml"
            })
        });
        let line_wrap = settings.editor_line_wrap;
        let editor_text = cx.new(|cx| yaml_editor_state(window, cx, line_wrap));
        let runtime_editor = cx.new(|cx| yaml_editor_state(window, cx, line_wrap));
        let rules_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索域名、类型或策略"));
        let rule_providers_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索规则提供者"));
        let proxies_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索代理组或节点"));
        let usage_query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称"));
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
        let secret_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.secret.clone())
        });
        let test_url_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.test_url.clone())
        });
        let test_timeout_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.delay_timeout_ms.to_string())
        });
        let conns_query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索目标、进程、规则或节点")
        });
        let conns_hide_query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("排除规则（正则）")
                .default_value(settings.conns_hide_regex.clone())
        });
        let bypass_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.system_proxy_bypass.clone())
        });
        let tun_mtu_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.tun_mtu.to_string())
        });
        let tun_udp_timeout_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.tun_udp_timeout.to_string())
        });
        let tun_dns_hijack_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.tun_dns_hijack.clone())
        });
        let tun_exclude_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.tun_route_exclude_address.clone())
        });
        let tun_route_address_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.tun_route_address.clone())
        });
        let interface_name_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.interface_name.clone())
        });
        let dns_nameserver_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_nameserver.clone())
        });
        let dns_fallback_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fallback.clone())
        });
        let dns_proxy_ns_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.dns_proxy_server_nameserver.clone())
        });
        let dns_fake_ip_range_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fake_ip_range.clone())
        });
        let dns_fake_ip_filter_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fake_ip_filter.clone())
        });
        let dns_default_nameserver_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_default_nameserver.clone())
        });
        let dns_nameserver_policy_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_nameserver_policy.clone())
        });
        let dns_fake_ip_range6_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fake_ip_range6.clone())
        });
        let dns_fake_ip_ttl_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fake_ip_ttl.to_string())
        });
        let dns_cache_max_size_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_cache_max_size.to_string())
        });
        let dns_ipv6_timeout_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_ipv6_timeout.to_string())
        });
        let dns_geoip_code_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.dns_fallback_filter_geoip_code.clone())
        });
        let dns_fallback_geosite_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.dns_fallback_filter_geosite.clone())
        });
        let dns_fallback_ipcidr_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fallback_filter_ipcidr.clone())
        });
        let dns_fallback_domain_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.dns_fallback_filter_domain.clone())
        });
        let hosts_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.hosts.clone())
        });
        let user_agent_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.user_agent.clone())
        });
        let auto_update_hours_input = cx.new(|cx| {
            InputState::new(window, cx).default_value("24")
        });
        let geo_url_inputs = GeoKind::ALL.map(|kind| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(settings.geo_data.get(kind).url.clone())
            })
        });
        let geo_interval_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.geo_data.interval_hours.to_string())
        });

        let (tx, rx) = async_channel::unbounded::<CoreEvent>();
        let core = Core::new(data_dir, tx);
        let (task_tx, task_rx) = async_channel::unbounded::<TaskEvent>();
        let geosite_counts = crate::backend::geo::geosite_rule_counts(&core.data_dir);
        core.set_conns_interval_ms(settings.conns_refresh_ms);
        let mut subs = vec![
            cx.observe(&rules_query, |_, _, cx| cx.notify()),
            cx.observe(&rule_providers_query, |_, _, cx| cx.notify()),
            cx.observe(&proxies_query, |_, _, cx| cx.notify()),
            cx.observe(&usage_query, |_, _, cx| cx.notify()),
            cx.observe(&editor_text, |this, state, cx| {
                let has_folds = !state.read(cx).display_map().folded_ranges().is_empty();
                if this.config_has_folds != has_folds {
                    this.config_has_folds = has_folds;
                    cx.notify();
                }
            }),
            cx.observe(&runtime_editor, |this, state, cx| {
                let has_folds = !state.read(cx).display_map().folded_ranges().is_empty();
                if this.runtime_has_folds != has_folds {
                    this.runtime_has_folds = has_folds;
                    cx.notify();
                }
            }),
            cx.observe(&logs_query, |this, _, cx| {
                if this.log_follow {
                    this.log_scroll_to_top();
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
                    this.log_scroll_to_top();
                }
                cx.notify();
            }),
            cx.observe(&logs_limit_input, |this, _, cx| {
                let value = this.logs_limit_input.read(cx).value().to_string();
                if let Ok(limit) = parse_log_limit(&value) {
                    if this.settings.log_limit != limit {
                        this.settings.log_limit = limit;
                        this.trim_logs(limit);
                        this.persist_settings();
                        if this.log_follow && !this.log_paused {
                            this.log_scroll_to_top();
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
            cx.observe(&conns_query, |_, _, cx| cx.notify()),
            cx.observe(&conns_hide_query, |this, _, cx| {
                let value = this.conns_hide_query.read(cx).value().to_string();
                if this.settings.conns_hide_regex != value {
                    this.settings.conns_hide_regex = value;
                    this.persist_settings();
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.settings.follow_system {
                    this.prepare_theme(window, cx);
                    cx.notify();
                }
            }),
        ];
        let hotkey_view = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, _window, cx| {
            let taken = hotkey_view
                .update(cx, |this, cx| this.hotkey_keystroke(&event.keystroke, cx))
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        }));

        let touch_hook = crate::backend::touch::attach(window, cx);
        let helper_probe = helper::probe();
        let tun_wanted = settings.tun;
        let log_filter = LogFilter::new(LogFilterSpec {
            query: String::new(),
            hide_query: settings.log_hide_regex.clone(),
            regex: settings.log_regex,
            hide_enabled: settings.log_hide_enabled,
            level: "all",
            source: None,
        });
        let mut this = Self {
            focus: cx.focus_handle(),
            page: "home",
            width: 0.,
            height: 0.,
            theme_frame_pending: false,
            rail_modal: false,
            theme_menu_open: false,
            core,
            task_tx,
            settings,
            profiles,
            profiles_view: ProfilesView::List,
            sub_url,
            local_path,
            editor_text,
            runtime_editor,
            editor_menu_row: Default::default(),
            config_has_folds: false,
            runtime_has_folds: false,
            rules_query,
            rule_providers_query,
            proxies_query,
            logs_query,
            logs_hide_query,
            logs_limit_input,
            conns_query,
            conns_hide_query,
            conns_refresh_open: false,
            conns_settings_open: false,
            conns_detail_id: None,
            conns_list: ListState::new(0, ListAlignment::Top, px(480.)),
            conns_list_hints_pending: false,
            conns_list_hints_requested: false,
            conns_revision: 0,
            conns_rows_cache: None,
            conns_detail_selection: String::new(),
            conns_sort_open: false,
            group_options_open: false,
            mixed_port_input,
            controller_port_input,
            secret_input,
            test_url_input,
            test_timeout_input,
            log_level_open: false,
            bypass_input,
            tun_mtu_input,
            tun_udp_timeout_input,
            tun_dns_hijack_input,
            tun_exclude_input,
            tun_route_address_input,
            interface_name_input,
            dns_nameserver_input,
            dns_fallback_input,
            dns_proxy_ns_input,
            dns_fake_ip_range_input,
            dns_fake_ip_filter_input,
            dns_default_nameserver_input,
            dns_nameserver_policy_input,
            dns_fake_ip_range6_input,
            dns_fake_ip_ttl_input,
            dns_cache_max_size_input,
            dns_ipv6_timeout_input,
            dns_geoip_code_input,
            dns_fallback_geosite_input,
            dns_fallback_ipcidr_input,
            dns_fallback_domain_input,
            hosts_input,
            user_agent_input,
            dns_override_add_open: false,
            auto_update_dialog: None,
            auto_update_enabled: false,
            auto_update_hours_input,
            auto_update_error: None,
            auto_update_attempts: HashMap::new(),
            geo_url_inputs,
            geo_url_dialog: None,
            geo_url_error: None,
            geo_interval_input,
            geo_updating: [false; 3],
            geosite_counts,
            geo_attempts: [0; 3],
            dns_cache_busy: false,
            fakeip_cache_busy: false,
            backup_export_busy: false,
            backup_import_busy: false,
            confirm_restore: None,
            log_export_busy: false,
            setting_dialog: None,
            setting_focus: false,
            setting_error: None,
            import_open: false,
            import_focus: false,
            local_open: false,
            local_focus: false,
            local_importing: false,
            local_browsing: false,
            pending_local_path: None,
            local_error: None,
            config_text: String::new(),
            config_editing: false,
            config_focus: false,
            config_saving: false,
            config_error: None,
            runtime_error: None,
            kernel_running: false,
            kernel_starting: false,
            window_hidden: false,
            kernel_version: String::new(),
            kernel_message: None,
            kernel_pid: 0,
            kernel_started_at: None,
            kernel_warnings: Vec::new(),
            helper_ready: helper_probe.ready,
            helper_outdated: helper_probe.ready && !helper_probe.current,
            helper_busy: false,
            tun: TunRuntime {
                wanted: tun_wanted,
                ..Default::default()
            },
            update_state: UpdateState::Idle,
            update_manual: false,
            proxies: HashMap::new(),
            proxies_loaded: false,
            group_order: Vec::new(),
            expanded_groups: HashSet::new(),
            groups_tab: String::new(),
            rules: Vec::new(),
            rules_loaded: false,
            rules_providers_open: false,
            rule_providers: Vec::new(),
            rule_providers_loaded: false,
            proxy_providers: Vec::new(),
            proxy_providers_loaded: false,
            proxy_provider_updating: HashSet::new(),
            rule_set_updating: HashSet::new(),
            conns: Connections::default(),
            usage,
            usage_tracker: usage::TrafficTracker::default(),
            usage_dirty: false,
            usage_saved_at: Instant::now(),
            usage_query,
            usage_range: usage::UsageRange::Today,
            usage_dimension: usage::UsageDimension::Nodes,
            usage_sort: usage::UsageSort::Total,
            usage_sort_open: false,
            usage_show_all: false,
            usage_selected: None,
            usage_chart_focus: None,
            usage_chart_hover: None,
            usage_export_busy: false,
            confirm_clear_usage: false,
            conn_speeds: HashMap::new(),
            rate_down: 0.,
            rate_up: 0.,
            rate_history_down: VecDeque::new(),
            mem_kernel: None,
            mem_self: None,
            provider_traffic_fetching: None,
            traffic_mark: None,
            logs: VecDeque::new(),
            logs_view: Rc::new(VecDeque::new()),
            logs_filter: Some(log_filter),
            log_source_counts: HashMap::new(),
            logs_list: ListState::new(0, ListAlignment::Top, px(480.)),
            logs_list_dirty: false,
            logs_list_hints_pending: false,
            logs_list_hints_requested: false,
            log_filter: "all",
            log_settings_open: false,
            log_source_open: false,
            log_source: None,
            log_paused: false,
            log_context_selection: String::new(),
            log_follow: true,
            logs_next_id: 0,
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
            hotkey_capture: None,
            hotkey_error: None,
            hotkey_conflict: None,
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
        let close_view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            close_request(&close_view, window, cx)
        });

        let tray_events = crate::backend::tray::start();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = tray_events.recv().await {
                if event == crate::backend::tray::TrayEvent::Quit {
                    let _ = cx.update(|window, app| {
                        let _ = this.update(app, |this, cx| {
                            this.remember_window_bounds(window, cx, true);
                            this.persist_settings();
                            this.flush_usage();
                        });
                        app.quit();
                    });
                    break;
                }
                let handled = cx.update(|window, app| {
                    this.update(app, |this, cx| {
                        this.handle_tray_event(event, window, cx);
                    })
                });
                if handled.map_or(true, |inner| inner.is_err()) {
                    break;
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

        cx.spawn(async move |this, cx| {
            while let Ok(event) = task_rx.recv().await {
                if this
                    .update(cx, |this, cx| this.handle_task(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        if this.settings.auto_launch {
            let _ = autolaunch::apply(true, this.settings.silent_launch);
        }
        if std::env::args().any(|arg| arg == "--silent")
            && crate::backend::tray::can_hide_to_tray()
        {
            crate::backend::tray::hide_window(window);
            this.window_hidden = true;
            this.core.set_fetch_suppressed(true);
            this.sync_tray();
        }

        let hotkey_events = hotkeys::start(
            this.settings.hotkeys_enabled,
            &this.settings.hotkey_overrides,
        );
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(action) = hotkey_events.recv().await {
                match action {
                    hotkeys::HotkeyAction::ToggleWindow => {
                        let handled = cx.update(|window, app| {
                            this.update(app, |this, cx| {
                                this.toggle_window_from_tray(window, cx)
                            })
                        });
                        if handled.map_or(true, |inner| inner.is_err()) {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::ToggleKernel => {
                        if this
                            .update(cx, |this, cx| {
                                if this.kernel_running {
                                    this.stop_kernel();
                                } else {
                                    this.start_kernel();
                                }
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::CycleMode => {
                        if this
                            .update(cx, |this, cx| {
                                let next = match this.settings.mode.as_str() {
                                    "rule" => "global",
                                    "global" => "direct",
                                    _ => "rule",
                                };
                                this.set_mode(next);
                                this.show_snackbar(format!("已切换到{}模式", mode_label(next)));
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::RuleMode
                    | hotkeys::HotkeyAction::GlobalMode
                    | hotkeys::HotkeyAction::DirectMode => {
                        if this
                            .update(cx, |this, cx| {
                                let mode = match action {
                                    hotkeys::HotkeyAction::RuleMode => "rule",
                                    hotkeys::HotkeyAction::GlobalMode => "global",
                                    _ => "direct",
                                };
                                this.set_mode(mode);
                                this.show_snackbar(format!("已切换到{}模式", mode_label(mode)));
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::ToggleTun => {
                        if this
                            .update(cx, |this, cx| {
                                let on = !this.settings.tun;
                                this.set_tun(on, cx);
                                this.show_snackbar(if on {
                                    "已开启 TUN 模式"
                                } else {
                                    "已关闭 TUN 模式"
                                });
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::ToggleSystemProxy => {
                        if this
                            .update(cx, |this, cx| {
                                this.set_system_proxy(!this.settings.system_proxy);
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::TestAll => {
                        if this
                            .update(cx, |this, cx| this.test_all_groups(cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::UpdateProfiles => {
                        if this
                            .update(cx, |this, cx| {
                                let index = this
                                    .settings
                                    .selected_profile
                                    .as_deref()
                                    .and_then(|id| {
                                        this.profiles.iter().position(|profile| profile.id == id)
                                    });
                                let Some(index) = index else {
                                    this.show_snackbar("未选择订阅");
                                    cx.notify();
                                    return;
                                };
                                if this.profiles[index].is_local() {
                                    this.show_snackbar("当前选择的是本地配置，无法更新订阅");
                                    cx.notify();
                                    return;
                                }
                                this.update_profile(index);
                                this.show_snackbar("正在更新订阅…");
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    hotkeys::HotkeyAction::Exit => {
                        let _ = cx.update(|window, app| {
                            let _ = this.update(app, |this, cx| {
                                this.remember_window_bounds(window, cx, true);
                                this.persist_settings();
                                this.flush_usage();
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
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            loop {
                if this
                    .update(cx, |this, cx| {
                        this.auto_update_tick(cx);
                        this.geo_update_tick(cx);
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(60))
                    .await;
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.kernel_running && this.page == "home" && !this.window_hidden {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            let _ = this.update(cx, |this, cx| this.update_check_tick(cx));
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

    pub(crate) fn target_scheme(&self, cx: &App) -> Scheme {
        let scheme = THEMES[self.theme_place()]
            .0
            .scheme(self.theme_mode(cx), Contrast::Standard);
        if self.settings.pure_black && self.theme_mode(cx) == ThemeMode::Dark {
            pure_black_scheme(scheme)
        } else {
            scheme
        }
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
        let hidden = window_is_hidden(window);
        if hidden != self.window_hidden {
            self.window_hidden = hidden;
            self.core.set_fetch_suppressed(hidden);
        }
        if hidden {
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
        let message = message.into();
        if self.window_hidden {
            crate::backend::tray::notify(&message);
        }
        self.snackbar_seq = self.snackbar_seq.wrapping_add(1);
        self.snackbar = Some((message, self.snackbar_seq));
    }

    fn selected_profile(&self) -> Option<Profile> {
        let id = self.settings.selected_profile.as_deref()?;
        self.profiles.iter().find(|p| p.id == id).cloned()
    }

    pub(crate) fn wide(&self, width: f32) -> bool {
        self.width >= width
    }

    pub(crate) fn go(&mut self, page: &'static str, cx: &mut Context<Self>) {
        if !PAGES.iter().any(|p| p.id == page) {
            return;
        }
        if self.hotkey_capture.is_some() {
            self.cancel_hotkey_capture(cx);
        }
        self.page = page;
        if page != "groups" {
            self.group_options_open = false;
        }
        if page != "logs" {
            self.log_settings_open = false;
            self.log_source_open = false;
        }
        if page != "connections" {
            self.conns_refresh_open = false;
            self.conns_settings_open = false;
            self.conns_detail_id = None;
            self.conns_sort_open = false;
        }
        if page != "usage" {
            self.usage_sort_open = false;
            self.usage_chart_hover = None;
        }
        if page == "profiles" {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
        if page == "logs" {
            if self.logs_list_dirty || self.logs_list.item_count() != self.logs_view.len() {
                self.reset_logs_list();
                self.logs_list_dirty = false;
            }
            self.log_scroll_to_top();
        }
        cx.notify();
    }

    fn tray_state(&self) -> crate::backend::tray::TrayState {
        crate::backend::tray::TrayState {
            kernel_running: self.kernel_running,
            kernel_starting: self.kernel_starting,
            mode: self.settings.mode.clone(),
            system_proxy: self.settings.system_proxy,
            tun: self.settings.tun,
            window_hidden: self.window_hidden,
        }
    }

    fn sync_tray(&self) {
        crate::backend::tray::set_state(self.tray_state());
    }

    fn show_window_from_tray(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        crate::backend::tray::show_window(window);
        self.window_hidden = false;
        self.core.set_fetch_suppressed(false);
        self.sync_tray();
    }

    fn hide_window_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_window_bounds(window, cx, true);
        self.persist_settings();
        self.window_hidden = true;
        self.core.set_fetch_suppressed(true);
        crate::backend::tray::hide_window(window);
        self.sync_tray();
    }

    fn toggle_window_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window_hidden || window_is_hidden(window) {
            self.show_window_from_tray(window, cx);
        } else {
            self.hide_window_to_tray(window, cx);
        }
    }

    fn handle_tray_event(
        &mut self,
        event: crate::backend::tray::TrayEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::backend::tray::TrayEvent;
        match event {
            TrayEvent::Show => {
                self.show_window_from_tray(window, cx);
                return;
            }
            TrayEvent::Hide => {
                self.hide_window_to_tray(window, cx);
                return;
            }
            TrayEvent::ToggleWindow => {
                self.toggle_window_from_tray(window, cx);
                return;
            }
            TrayEvent::ToggleKernel => {
                if !self.kernel_starting {
                    if self.kernel_running {
                        self.stop_kernel();
                    } else {
                        self.start_kernel();
                    }
                }
            }
            TrayEvent::RestartKernel => {
                if self.kernel_running && !self.kernel_starting {
                    self.restart_kernel();
                }
            }
            TrayEvent::SetMode(mode) => {
                if self.kernel_running {
                    self.set_mode(mode);
                    self.show_snackbar(format!("已切换到{}模式", mode_label(mode)));
                }
            }
            TrayEvent::ToggleSystemProxy => {
                if self.kernel_running {
                    self.set_system_proxy(!self.settings.system_proxy);
                }
            }
            TrayEvent::ToggleTun => {
                if self.kernel_running {
                    self.set_tun(!self.settings.tun, cx);
                }
            }
            TrayEvent::Quit => {}
        }
        self.sync_tray();
        cx.notify();
    }

    pub(crate) fn start_kernel(&mut self) {
        self.kernel_message = None;
        self.kernel_starting = true;
        self.sync_tray();
        let profile = self.selected_profile();
        self.core.start(self.settings.clone(), profile);
    }

    pub(crate) fn stop_kernel(&mut self) {
        self.core.stop();
    }

    pub(crate) fn restart_kernel(&mut self) {
        self.start_kernel();
    }

    /// 后台请求一次管理员授权（Windows UAC / Linux pkexec）安装或更新 Helper 服务 / TUN 权限；
    /// GUI 不退出、不重启。
    pub(crate) fn install_helper(&mut self, enable_tun: bool, cx: &mut Context<Self>) {
        if self.helper_busy {
            self.show_snackbar(format!(
                "正在等待管理员授权，请先确认{}",
                auth_prompt_label()
            ));
            cx.notify();
            return;
        }
        let probe = helper::probe();
        if probe.current {
            self.helper_ready = true;
            self.helper_outdated = false;
            let label = helper_label();
            if enable_tun {
                self.settings.tun = true;
                self.tun.wanted = true;
                self.persist_settings();
                if self.kernel_running {
                    if self.tun.owner == TunOwner::Helper {
                        self.tun.pending = Some(true);
                        self.tun.failure = None;
                        self.core
                            .apply_tun(self.settings.clone(), self.selected_profile(), true);
                    } else {
                        self.restart_for_tun_with_helper(cx);
                    }
                } else {
                    self.tun.failure = None;
                }
                self.show_snackbar(format!("{label}已就绪，TUN 模式已开启"));
            } else {
                self.show_snackbar(format!("{label}已就绪"));
            }
            cx.notify();
            return;
        }
        let updating = probe.ready;
        self.helper_busy = true;
        self.helper_ready = probe.ready;
        self.helper_outdated = probe.ready;
        let tx = self.task_tx.clone();
        let data_dir = self.core.data_dir.clone();
        std::thread::spawn(move || {
            let result = helper::authorize(&data_dir);
            match result {
                Ok(()) => send_task(
                    &tx,
                    TaskEvent::HelperResult {
                        ok: true,
                        message: None,
                        enable_tun,
                        updated: updating,
                    },
                ),
                Err(error) => send_task(
                    &tx,
                    TaskEvent::HelperResult {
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
            self.show_snackbar(format!(
                "正在等待管理员授权，请先确认{}",
                auth_prompt_label()
            ));
            cx.notify();
            return;
        }
        self.helper_busy = true;
        self.helper_outdated = false;
        self.settings.tun = false;
        self.persist_settings();
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let message = helper::uninstall().err();
            send_task(
                &tx,
                TaskEvent::HelperRemoved {
                    ok: message.is_none(),
                    message,
                },
            );
        });
        cx.notify();
    }

    /// 后台拉取一次内核数据，结果通过 `CoreEvent` 回到界面。
    fn spawn_api_task(
        &self,
        failure: &'static str,
        fetch: impl FnOnce(Api) -> Result<CoreEvent, String> + Send + 'static,
    ) {
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || match fetch(api) {
                Ok(event) => send_event(&tx, event),
                Err(e) => send_event(&tx, CoreEvent::Error(format!("{failure}：{e}"))),
            });
        }
    }

    pub(crate) fn refresh_configs(&self) {
        self.spawn_api_task("读取内核配置失败", |api| {
            api.configs().map(CoreEvent::Configs)
        });
    }

    pub(crate) fn refresh_proxies(&self) {
        self.spawn_api_task("获取代理列表失败", |api| {
            api.proxies().map(CoreEvent::Proxies)
        });
    }

    pub(crate) fn refresh_rules(&self) {
        self.spawn_api_task("获取规则失败", |api| api.rules().map(CoreEvent::Rules));
    }

    pub(crate) fn refresh_rule_providers(&self) {
        self.spawn_api_task("获取规则提供者失败", |api| {
            api.rule_providers().map(CoreEvent::RuleProviders)
        });
    }

    pub(crate) fn refresh_proxy_providers(&self) {
        self.spawn_api_task("获取代理提供者失败", |api| {
            api.proxy_providers().map(CoreEvent::ProxyProviders)
        });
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
            if let Ok(rules) = api.rules() {
                send_event(&tx, CoreEvent::Rules(rules));
            }
        });
    }

    /// Fetches a rule set again: from its URL, or from its file. Returns
    /// whether it started; each set updates at most once at a time.
    pub(crate) fn update_rule_set(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.rule_set_updating.contains(name) {
            return false;
        }
        let Some(api) = self.core.api() else {
            return false;
        };
        self.rule_set_updating.insert(name.to_owned());
        let tx = self.core.events.clone();
        let name = name.to_owned();
        std::thread::spawn(move || {
            let message = api.update_rule_provider(&name).err();
            send_event(&tx, CoreEvent::RuleSetUpdated { name, message });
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

    /// 重新拉取一个代理提供者：远程的重新下载，本地的重读文件。每个提供者单独更新。
    pub(crate) fn update_proxy_provider(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.proxy_provider_updating.contains(name) {
            return false;
        }
        let Some(api) = self.core.api() else {
            return false;
        };
        self.proxy_provider_updating.insert(name.to_owned());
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
        self.group_order = crate::backend::runtime_config::proxy_group_order(&self.core.data_dir);
    }

    pub(crate) fn set_mode(&mut self, mode: &str) {
        if self.settings.mode == mode {
            return;
        }
        self.settings.mode = mode.to_string();
        self.persist_settings();
        if self.kernel_running {
            self.core
                .patch_config(serde_json::json!({ "mode": mode }), "切换模式失败");
        }
        self.sync_tray();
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
            .unwrap_or_else(|| {
                let url = self.settings.test_url.trim();
                if url.is_empty() {
                    DEFAULT_TEST_URL.to_string()
                } else {
                    url.to_string()
                }
            })
    }

    fn delay_timeout_ms(&self) -> u32 {
        if self.settings.delay_timeout_ms == 0 {
            DEFAULT_DELAY_TIMEOUT_MS
        } else {
            self.settings.delay_timeout_ms
        }
    }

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
        let timeout = self.delay_timeout_ms();
        self.testing_nodes.insert(leaf.clone());
        let tx = self.core.events.clone();
        std::thread::spawn(move || {
            // 超时或失败记为 0：界面显示“超时”，隐藏超时开关据此过滤。
            let delay = api.proxy_delay(&target, &url, timeout).unwrap_or(0);
            send_event(&tx, CoreEvent::NodeDelay { name: leaf, delay });
        });
    }

    /// 测试一个代理组里所有可测的节点：逐个节点调用内核的延迟测试
    /// 接口，最多同时测 `GROUP_TEST_CONCURRENCY` 个，全部结束后一次回报。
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
        let timeout = self.delay_timeout_ms();
        let workers = targets.len().min(GROUP_TEST_CONCURRENCY);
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
                        let delay = api.proxy_delay(&name, &url, timeout).unwrap_or(0);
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
        let owner = crate::backend::window::hwnd(window);
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let path = file_dialog::pick_yaml_file(owner)
                .map(|path| path.to_string_lossy().to_string());
            send_task(&tx, TaskEvent::LocalFilePicked { path });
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
        self.local_open = false;
        let tx = self.task_tx.clone();
        let dir = self.core.data_dir.clone();
        std::thread::spawn(move || match import_local_file(&dir, &path) {
            Ok(profile) => send_task(
                &tx,
                TaskEvent::Imported {
                    profile,
                    activate: true,
                },
            ),
            Err(e) => send_task(&tx, TaskEvent::Error(e)),
        });
        cx.notify();
    }

    /// 打开某个订阅或本地配置的配置文件查看页；读取失败时留在列表并提示。
    pub(crate) fn open_profile_config(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let path = profile.yaml_path(&self.core.data_dir);
        match fs::read_to_string(&path) {
            Ok(text) => {
                self.config_text = text.clone();
                self.config_editing = false;
                self.config_error = None;
                self.config_saving = false;
                self.profiles_view = ProfilesView::Config(profile.id);
                self.editor_text
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
            Err(e) => self.show_snackbar(format!("读取配置文件失败：{e}")),
        }
        cx.notify();
    }

    /// 只读查看远程 http 代理提供者下载后的源配置文件；不重新下载。
    pub(crate) fn open_provider_config(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut source = None;
        let (text, error) = match self.selected_profile() {
            Some(profile) => match fs::read_to_string(profile.yaml_path(&self.core.data_dir)) {
                Ok(config) => match provider_source_path(&self.core.data_dir, &config, name) {
                    Some(path) => {
                        source = Some(
                            path.strip_prefix(&self.core.data_dir)
                                .unwrap_or(&path)
                                .to_string_lossy()
                                .to_string(),
                        );
                        match fs::read_to_string(&path) {
                            Ok(text) => (text, None),
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
                                String::new(),
                                Some(format!(
                                    "尚未下载代理提供者「{name}」的源配置文件，请先更新提供者。"
                                )),
                            ),
                            Err(e) => (
                                String::new(),
                                Some(format!("读取代理提供者源配置文件失败：{e}")),
                            ),
                        }
                    }
                    None => (
                        String::new(),
                        Some(format!("无法解析代理提供者「{name}」的源配置文件路径。")),
                    ),
                },
                Err(e) => (String::new(), Some(format!("读取当前配置失败：{e}"))),
            },
            None => (
                String::new(),
                Some("当前没有选中的订阅或本地配置。".into()),
            ),
        };
        self.editor_text
            .update(cx, |state, cx| state.set_value(text, window, cx));
        self.config_editing = false;
        self.config_error = None;
        self.profiles_view = ProfilesView::ProviderConfig(ProviderConfigView {
            name: name.to_string(),
            source,
            error,
        });
        cx.notify();
    }

    pub(crate) fn start_edit_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        if self.editor_text.read(cx).value().as_ref() != self.config_text.as_str() {
            let text = self.config_text.clone();
            self.editor_text
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
        self.config_editing = true;
        self.config_error = None;
        self.config_focus = true;
        cx.notify();
    }

    pub(crate) fn cancel_edit_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        self.config_editing = false;
        self.config_error = None;
        if self.editor_text.read(cx).value().as_ref() != self.config_text.as_str() {
            let text = self.config_text.clone();
            self.editor_text
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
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
    pub(crate) fn leave_profiles_subview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_saving {
            return;
        }
        if self.config_editing && matches!(self.profiles_view, ProfilesView::Config(_)) {
            self.config_editing = false;
            self.config_error = None;
            if self.editor_text.read(cx).value().as_ref() != self.config_text.as_str() {
                let text = self.config_text.clone();
                self.editor_text
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
        } else {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
        cx.notify();
    }

    fn load_runtime_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.core.data_dir.join("runtime.yaml");
        let (text, error) = match fs::read_to_string(&path) {
            Ok(text) => (text, None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
                String::new(),
                Some("尚未生成运行时配置：启动内核或切换订阅后会自动生成 runtime.yaml。".into()),
            ),
            Err(e) => (
                String::new(),
                Some(format!("读取运行时配置失败：{e}")),
            ),
        };
        self.runtime_error = error;
        self.runtime_editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    pub(crate) fn open_runtime_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_runtime_text(window, cx);
        self.profiles_view = ProfilesView::Runtime;
        cx.notify();
    }

    pub(crate) fn refresh_runtime_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_runtime_text(window, cx);
        cx.notify();
    }

    pub(crate) fn fold_all_config(&mut self, folded: bool, cx: &mut Context<Self>) {
        self.editor_text.update(cx, |state, cx| {
            if folded {
                state.fold_all(cx);
            } else {
                state.unfold_all(cx);
            }
        });
        self.config_has_folds = !self
            .editor_text
            .read(cx)
            .display_map()
            .folded_ranges()
            .is_empty();
        cx.notify();
    }

    pub(crate) fn fold_all_runtime(&mut self, folded: bool, cx: &mut Context<Self>) {
        self.runtime_editor.update(cx, |state, cx| {
            if folded {
                state.fold_all(cx);
            } else {
                state.unfold_all(cx);
            }
        });
        self.runtime_has_folds = !self
            .runtime_editor
            .read(cx)
            .display_map()
            .folded_ranges()
            .is_empty();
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
        self.import_open = false;
        let tx = self.task_tx.clone();
        let dir = self.core.data_dir.clone();
        let prefs = self.settings.download_prefs();
        std::thread::spawn(move || match download_profile(&dir, &url, None, &prefs) {
            Ok(profile) => send_task(
                &tx,
                TaskEvent::Imported {
                    profile,
                    activate: true,
                },
            ),
            Err(e) => send_task(&tx, TaskEvent::Error(e)),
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
                .reload_config(self.settings.clone(), Some(profile.clone()), false);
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
        let tx = self.task_tx.clone();
        let dir = self.core.data_dir.clone();
        let prefs = self.settings.download_prefs();
        std::thread::spawn(
            move || match download_profile(&dir, &profile.url, Some(&profile), &prefs) {
                Ok(updated) => send_task(&tx, TaskEvent::Updated { profile: updated }),
                Err(e) => send_task(&tx, TaskEvent::Error(format!("更新订阅失败：{e}"))),
            },
        );
    }

    /// 后台拉取一个配置的代理提供者流量并持久化到该配置上。
    /// 只在导入、订阅更新与提供者更新时调用，不在页面进入时拉取。
    pub(crate) fn fetch_provider_traffic_for(&mut self, profile: &Profile) {
        if profile.proxy_providers == 0
            || self.provider_traffic_fetching.as_deref() == Some(profile.id.as_str())
        {
            return;
        }
        self.provider_traffic_fetching = Some(profile.id.clone());
        let tx = self.task_tx.clone();
        let dir = self.core.data_dir.clone();
        let prefs = self.settings.download_prefs();
        let profile = profile.clone();
        let profile_id = profile.id.clone();
        std::thread::spawn(move || {
            let rows = fetch_provider_traffic(&dir, &profile, &prefs);
            send_task(
                &tx,
                TaskEvent::ProviderTraffic { profile_id, rows },
            );
        });
    }

    fn delete_profile(&mut self, profile: Profile) {
        if matches!(&self.profiles_view, ProfilesView::Config(id) if id == &profile.id) {
            self.profiles_view = ProfilesView::List;
            self.config_editing = false;
            self.config_error = None;
        }
        self.profiles.retain(|p| p.id != profile.id);
        self.auto_update_attempts.remove(&profile.id);
        if self.auto_update_dialog.as_deref() == Some(profile.id.as_str()) {
            self.auto_update_dialog = None;
            self.auto_update_error = None;
        }
        let _ = save_profiles(&self.core.data_dir, &self.profiles);
        let _ = fs::remove_file(profile.yaml_path(&self.core.data_dir));
        let was_selected = self.settings.selected_profile.as_deref() == Some(profile.id.as_str());
        if was_selected {
            self.settings.selected_profile = None;
            self.persist_settings();
            if self.kernel_running {
                self.core.reload_config(self.settings.clone(), None, false);
            }
        }
        self.show_snackbar(format!(
            "已删除{}「{}」",
            if profile.is_local() { "本地配置" } else { "订阅" },
            profile.name
        ));
    }

    fn setting_input(&self, field: SettingField) -> Entity<InputState> {
        match field {
            SettingField::MixedPort => self.mixed_port_input.clone(),
            SettingField::ControllerPort => self.controller_port_input.clone(),
            SettingField::Secret => self.secret_input.clone(),
            SettingField::InterfaceName => self.interface_name_input.clone(),
            SettingField::GeoInterval => self.geo_interval_input.clone(),
            SettingField::ProxyBypass => self.bypass_input.clone(),
            SettingField::Hosts => self.hosts_input.clone(),
            SettingField::DnsHijack => self.tun_dns_hijack_input.clone(),
            SettingField::TunMtu => self.tun_mtu_input.clone(),
            SettingField::TunUdpTimeout => self.tun_udp_timeout_input.clone(),
            SettingField::TunRouteAddress => self.tun_route_address_input.clone(),
            SettingField::TunRouteExclude => self.tun_exclude_input.clone(),
            SettingField::TestUrl => self.test_url_input.clone(),
            SettingField::DelayTimeout => self.test_timeout_input.clone(),
            SettingField::UserAgent => self.user_agent_input.clone(),
            SettingField::DnsOverride(key) => self.dns_override_input(key),
        }
    }

    fn dns_override_input(&self, key: DnsOverrideKey) -> Entity<InputState> {
        match key {
            DnsOverrideKey::Nameserver => self.dns_nameserver_input.clone(),
            DnsOverrideKey::Fallback => self.dns_fallback_input.clone(),
            DnsOverrideKey::ProxyServerNameserver => self.dns_proxy_ns_input.clone(),
            DnsOverrideKey::FakeIpRange => self.dns_fake_ip_range_input.clone(),
            DnsOverrideKey::FakeIpRange6 => self.dns_fake_ip_range6_input.clone(),
            DnsOverrideKey::FakeIpFilter => self.dns_fake_ip_filter_input.clone(),
            DnsOverrideKey::DefaultNameserver => self.dns_default_nameserver_input.clone(),
            DnsOverrideKey::NameserverPolicy => self.dns_nameserver_policy_input.clone(),
            DnsOverrideKey::FakeIpTtl => self.dns_fake_ip_ttl_input.clone(),
            DnsOverrideKey::CacheMaxSize => self.dns_cache_max_size_input.clone(),
            DnsOverrideKey::Ipv6Timeout => self.dns_ipv6_timeout_input.clone(),
            DnsOverrideKey::FallbackFilterGeoipCode => self.dns_geoip_code_input.clone(),
            DnsOverrideKey::FallbackFilterGeosite => self.dns_fallback_geosite_input.clone(),
            DnsOverrideKey::FallbackFilterIpcidr => self.dns_fallback_ipcidr_input.clone(),
            DnsOverrideKey::FallbackFilterDomain => self.dns_fallback_domain_input.clone(),
            _ => unreachable!("DNS 覆写开关与选项直接使用控件修改"),
        }
    }

    pub(crate) fn dns_override_value(&self, key: DnsOverrideKey) -> String {
        match key {
            DnsOverrideKey::Nameserver => self.settings.dns_nameserver.clone(),
            DnsOverrideKey::Fallback => self.settings.dns_fallback.clone(),
            DnsOverrideKey::ProxyServerNameserver => {
                self.settings.dns_proxy_server_nameserver.clone()
            }
            DnsOverrideKey::FakeIpRange => self.settings.dns_fake_ip_range.clone(),
            DnsOverrideKey::FakeIpRange6 => self.settings.dns_fake_ip_range6.clone(),
            DnsOverrideKey::FakeIpFilter => self.settings.dns_fake_ip_filter.clone(),
            DnsOverrideKey::DefaultNameserver => self.settings.dns_default_nameserver.clone(),
            DnsOverrideKey::NameserverPolicy => self.settings.dns_nameserver_policy.clone(),
            DnsOverrideKey::FakeIpTtl => self.settings.dns_fake_ip_ttl.to_string(),
            DnsOverrideKey::CacheMaxSize => self.settings.dns_cache_max_size.to_string(),
            DnsOverrideKey::Ipv6Timeout => self.settings.dns_ipv6_timeout.to_string(),
            DnsOverrideKey::FallbackFilterGeoipCode => {
                self.settings.dns_fallback_filter_geoip_code.clone()
            }
            DnsOverrideKey::FallbackFilterGeosite => {
                self.settings.dns_fallback_filter_geosite.clone()
            }
            DnsOverrideKey::FallbackFilterIpcidr => {
                self.settings.dns_fallback_filter_ipcidr.clone()
            }
            DnsOverrideKey::FallbackFilterDomain => {
                self.settings.dns_fallback_filter_domain.clone()
            }
            _ => unreachable!("DNS 覆写开关与选项不显示文本值"),
        }
    }

    fn reset_setting_input(
        &mut self,
        field: SettingField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = match field {
            SettingField::MixedPort => self.settings.mixed_port.to_string(),
            SettingField::ControllerPort => self.settings.controller_port.to_string(),
            SettingField::Secret => self.settings.secret.clone(),
            SettingField::InterfaceName => self.settings.interface_name.clone(),
            SettingField::GeoInterval => self.settings.geo_data.interval_hours.to_string(),
            SettingField::ProxyBypass => self.settings.system_proxy_bypass.clone(),
            SettingField::Hosts => self.settings.hosts.clone(),
            SettingField::DnsHijack => self.settings.tun_dns_hijack.clone(),
            SettingField::TunMtu => self.settings.tun_mtu.to_string(),
            SettingField::TunUdpTimeout => self.settings.tun_udp_timeout.to_string(),
            SettingField::TunRouteAddress => self.settings.tun_route_address.clone(),
            SettingField::TunRouteExclude => self.settings.tun_route_exclude_address.clone(),
            SettingField::TestUrl => self.settings.test_url.clone(),
            SettingField::DelayTimeout => self.settings.delay_timeout_ms.to_string(),
            SettingField::UserAgent => self.settings.user_agent.clone(),
            SettingField::DnsOverride(key) => self.dns_override_value(key),
        };
        let input = self.setting_input(field);
        input.update(cx, |input, cx| input.set_value(value, window, cx));
    }

    /// 打开单个设置字段的对话框：只重置并聚焦该字段的输入框。
    pub(crate) fn open_setting_dialog(
        &mut self,
        field: SettingField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_setting_input(field, window, cx);
        self.setting_dialog = Some(field);
        self.setting_focus = true;
        self.setting_error = None;
        cx.notify();
    }

    /// 关闭设置字段对话框，丢弃未保存的输入。
    pub(crate) fn close_setting_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.setting_dialog.take() {
            self.reset_setting_input(field, window, cx);
        }
        self.setting_error = None;
        cx.notify();
    }

    pub(crate) fn apply_setting_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.setting_dialog else {
            return;
        };
        match self.apply_setting_field(field, cx) {
            Ok(()) => {
                self.setting_dialog = None;
                self.setting_error = None;
            }
            Err(message) => {
                self.setting_error = Some(message.clone());
                self.show_snackbar(message);
            }
        }
        cx.notify();
    }

    /// 校验并保存对话框字段；失败返回给对话框顶部提示。
    fn apply_setting_field(
        &mut self,
        field: SettingField,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match field {
            SettingField::MixedPort => {
                let raw = self.mixed_port_input.read(cx).value().as_ref().to_string();
                let Some(port) = parse_port(&raw) else {
                    return Err("端口必须是 1024–65535 之间的数字".into());
                };
                if port == self.settings.controller_port {
                    return Err("混合代理端口与外部控制端口不能相同".into());
                }
                let changed = self.settings.mixed_port != port;
                self.settings.mixed_port = port;
                self.persist_settings();
                if self.kernel_running {
                    let mut proxy_error = None;
                    if changed {
                        self.core.patch_config(
                            serde_json::json!({ "mixed-port": port }),
                            "更新混合端口失败",
                        );
                        if self.settings.system_proxy {
                            if let Err(e) = system_proxy::apply(
                                true,
                                port,
                                &self.settings.system_proxy_bypass,
                            ) {
                                proxy_error = Some(e);
                            }
                        }
                    }
                    let message = if changed {
                        "混合代理端口已生效"
                    } else {
                        "混合代理端口已保存"
                    };
                    match proxy_error {
                        Some(e) => self.show_snackbar(format!(
                            "{message}，但更新系统代理端口失败：{e}"
                        )),
                        None => self.show_snackbar(message),
                    }
                } else {
                    self.show_snackbar("混合代理端口已保存，启动内核后生效");
                }
                Ok(())
            }
            SettingField::ControllerPort => {
                let raw = self
                    .controller_port_input
                    .read(cx)
                    .value()
                    .as_ref()
                    .to_string();
                let Some(port) = parse_port(&raw) else {
                    return Err("端口必须是 1024–65535 之间的数字".into());
                };
                if port == self.settings.mixed_port {
                    return Err("混合代理端口与外部控制端口不能相同".into());
                }
                self.settings.controller_port = port;
                self.persist_settings();
                self.show_snackbar(if self.kernel_running {
                    "外部控制端口已保存，重启内核后生效"
                } else {
                    "外部控制端口已保存，启动内核后生效"
                });
                Ok(())
            }
            SettingField::Secret => {
                let secret = self.secret_input.read(cx).value().trim().to_string();
                if secret.is_empty() || secret.chars().any(char::is_whitespace) {
                    return Err("控制密钥不能为空且不能包含空白字符".into());
                }
                self.settings.secret = secret;
                self.persist_settings();
                self.show_snackbar(if self.kernel_running {
                    "控制密钥已保存，重启内核后生效"
                } else {
                    "控制密钥已保存，启动内核后生效"
                });
                Ok(())
            }
            SettingField::InterfaceName => {
                let interface_name = self.interface_name_input.read(cx).value().trim().to_string();
                if self.settings.interface_name_mode == InterfaceNameMode::Custom
                    && interface_name.is_empty()
                {
                    return Err("自定义出站接口名不能为空".into());
                }
                self.settings.interface_name = interface_name;
                self.reload_tun_setting();
                self.show_snackbar("出站接口名已保存");
                Ok(())
            }
            SettingField::GeoInterval => {
                let raw = self.geo_interval_input.read(cx).value().trim().to_string();
                match raw.parse::<u32>() {
                    Ok(hours) if (1..=720).contains(&hours) => {
                        self.settings.geo_data.interval_hours = hours;
                        self.persist_settings();
                        self.show_snackbar(format!("地理数据将每 {hours} 小时检查一次更新"));
                        Ok(())
                    }
                    _ => Err("自动更新间隔必须是 1–720 之间的整数（小时）".into()),
                }
            }
            SettingField::ProxyBypass => {
                let raw = self.bypass_input.read(cx).value().trim().to_string();
                let items = split_list(&raw);
                if items.is_empty() {
                    return Err("排除域名不能为空；可填写默认列表".into());
                }
                let normalized = items.join(";");
                self.settings.system_proxy_bypass = normalized.clone();
                self.persist_settings();
                if self.settings.system_proxy {
                    match system_proxy::apply(true, self.settings.mixed_port, &normalized) {
                        Ok(()) => self.show_snackbar("系统代理排除域名已保存并应用"),
                        Err(error) => {
                            self.show_snackbar(format!("应用系统代理排除域名失败：{error}"))
                        }
                    }
                } else {
                    self.show_snackbar("系统代理排除域名已保存，开启系统代理时生效");
                }
                Ok(())
            }
            SettingField::Hosts => {
                let hosts = self.hosts_input.read(cx).value().trim().to_string();
                parse_hosts_entries(&hosts)?;
                self.settings.hosts = hosts;
                self.reload_kernel_setting();
                self.show_snackbar("Hosts 覆写已保存");
                Ok(())
            }
            SettingField::DnsHijack => {
                let raw = self.tun_dns_hijack_input.read(cx).value().trim().to_string();
                let hijack = split_list(&raw);
                if hijack.is_empty() {
                    return Err("DNS 劫持不能为空，例如 any:53".into());
                }
                self.settings.tun_dns_hijack = hijack.join(",");
                self.reload_tun_setting();
                self.show_snackbar("DNS 劫持已保存");
                Ok(())
            }
            SettingField::TunMtu => {
                let raw = self.tun_mtu_input.read(cx).value().trim().to_string();
                let Some(mtu) = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1280..=65535).contains(value))
                else {
                    return Err("MTU 必须是 1280–65535 之间的整数".into());
                };
                self.settings.tun_mtu = mtu;
                self.reload_tun_setting();
                self.show_snackbar("MTU 已保存");
                Ok(())
            }
            SettingField::TunUdpTimeout => {
                let raw = self
                    .tun_udp_timeout_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let Some(udp) = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1..=86_400).contains(value))
                else {
                    return Err("UDP 超时必须是 1–86400 之间的整数（秒）".into());
                };
                self.settings.tun_udp_timeout = udp;
                self.reload_tun_setting();
                self.show_snackbar("UDP 超时已保存");
                Ok(())
            }
            SettingField::TunRouteAddress => {
                let raw = self
                    .tun_route_address_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let route = split_list(&raw);
                if let Some(bad) = route.iter().find(|item| !valid_cidr(item)) {
                    return Err(format!("路由地址不是有效的 CIDR：{bad}"));
                }
                self.settings.tun_route_address = route.join(",");
                self.reload_tun_setting();
                self.show_snackbar("路由地址已保存");
                Ok(())
            }
            SettingField::TunRouteExclude => {
                let raw = self.tun_exclude_input.read(cx).value().trim().to_string();
                let exclude = split_list(&raw);
                if let Some(bad) = exclude.iter().find(|item| !valid_cidr(item)) {
                    return Err(format!("排除路由地址不是有效的 CIDR：{bad}"));
                }
                self.settings.tun_route_exclude_address = exclude.join(",");
                self.reload_tun_setting();
                self.show_snackbar("排除路由地址已保存");
                Ok(())
            }
            SettingField::TestUrl => {
                let url = self.test_url_input.read(cx).value().trim().to_string();
                let valid_url = reqwest::Url::parse(&url)
                    .ok()
                    .is_some_and(|url| matches!(url.scheme(), "http" | "https"));
                if !valid_url {
                    return Err("请输入有效的 http/https 测速链接".into());
                }
                self.settings.test_url = url;
                self.persist_settings();
                self.show_snackbar("测速链接已保存");
                Ok(())
            }
            SettingField::DelayTimeout => {
                let raw = self.test_timeout_input.read(cx).value().trim().to_string();
                let Some(timeout) = parse_delay_timeout(&raw) else {
                    return Err("超时必须是 500–60000 之间的整数（毫秒）".into());
                };
                self.settings.delay_timeout_ms = timeout;
                self.persist_settings();
                self.show_snackbar("延迟测试超时已保存");
                Ok(())
            }
            SettingField::UserAgent => {
                let user_agent = self.user_agent_input.read(cx).value().trim().to_string();
                if self.settings.user_agent != user_agent {
                    self.settings.user_agent = user_agent;
                    self.reload_kernel_setting();
                    self.show_snackbar("User-Agent 已保存");
                }
                Ok(())
            }
            SettingField::DnsOverride(key) => self.apply_dns_override_field(key, cx),
        }
    }

    /// 校验并保存单个 DNS 覆写文本项；空值沿用订阅原值。
    fn apply_dns_override_field(
        &mut self,
        key: DnsOverrideKey,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let input = self.dns_override_input(key);
        let raw = input.read(cx).value().trim().to_string();
        match key {
            DnsOverrideKey::Nameserver => self.settings.dns_nameserver = raw,
            DnsOverrideKey::Fallback => self.settings.dns_fallback = raw,
            DnsOverrideKey::ProxyServerNameserver => {
                self.settings.dns_proxy_server_nameserver = raw;
            }
            DnsOverrideKey::FakeIpRange => {
                if !raw.is_empty() && !valid_cidr(&raw) {
                    return Err("Fake-IP 范围不是有效的 CIDR，例如 198.18.0.1/16".into());
                }
                self.settings.dns_fake_ip_range = raw;
            }
            DnsOverrideKey::FakeIpRange6 => {
                if !raw.is_empty() && !valid_cidr(&raw) {
                    return Err(
                        "Fake-IP IPv6 范围不是有效的 CIDR，例如 fdfe:dcba:9876::1/64".into(),
                    );
                }
                self.settings.dns_fake_ip_range6 = raw;
            }
            DnsOverrideKey::FakeIpFilter => self.settings.dns_fake_ip_filter = raw,
            DnsOverrideKey::DefaultNameserver => self.settings.dns_default_nameserver = raw,
            DnsOverrideKey::NameserverPolicy => {
                parse_policy_entries(&raw)
                    .map_err(|error| format!("nameserver-policy 格式错误：{error}"))?;
                self.settings.dns_nameserver_policy = raw;
            }
            DnsOverrideKey::FakeIpTtl => {
                let value = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value <= 86_400)
                    .ok_or_else(|| "Fake-IP TTL 必须是 0–86400 之间的整数（秒）".to_string())?;
                self.settings.dns_fake_ip_ttl = value;
            }
            DnsOverrideKey::CacheMaxSize => {
                let value = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1..=1_000_000).contains(value))
                    .ok_or_else(|| "DNS 缓存上限必须是 1–1000000 之间的整数".to_string())?;
                self.settings.dns_cache_max_size = value;
            }
            DnsOverrideKey::Ipv6Timeout => {
                let value = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1..=60_000).contains(value))
                    .ok_or_else(|| "IPv6 DNS 超时必须是 1–60000 之间的整数".to_string())?;
                self.settings.dns_ipv6_timeout = value;
            }
            DnsOverrideKey::FallbackFilterGeoipCode => {
                self.settings.dns_fallback_filter_geoip_code = raw;
            }
            DnsOverrideKey::FallbackFilterGeosite => {
                self.settings.dns_fallback_filter_geosite = raw;
            }
            DnsOverrideKey::FallbackFilterIpcidr => {
                if let Some(bad) = split_list(&raw).iter().find(|item| !valid_cidr(item)) {
                    return Err(format!("fallback-filter.ipcidr 不是有效的 CIDR：{bad}"));
                }
                self.settings.dns_fallback_filter_ipcidr = raw;
            }
            DnsOverrideKey::FallbackFilterDomain => {
                self.settings.dns_fallback_filter_domain = raw;
            }
            _ => return Err("该项应直接使用开关或选项修改".into()),
        }
        self.reload_kernel_setting();
        self.show_snackbar("DNS 覆写已保存");
        Ok(())
    }

    /// 保存并在线 patch 运行中的内核；未运行时下次启动生效。
    fn patch_kernel_setting(&mut self, patch: serde_json::Value, failure: &'static str) {
        self.persist_settings();
        if self.kernel_running {
            self.core.patch_config(patch, failure);
        }
    }

    /// 保存并让运行中的内核重载完整配置；未运行时下次启动生效。
    pub(crate) fn reload_kernel_setting(&mut self) {
        self.persist_settings();
        if self.kernel_running {
            self.core
                .reload_config(self.settings.clone(), self.selected_profile(), true);
        }
    }

    /// TUN 参数只能在 TUN 运行时通过重载应用。
    fn reload_tun_setting(&mut self) {
        self.persist_settings();
        if self.kernel_running && self.settings.tun {
            self.core
                .reload_config(self.settings.clone(), self.selected_profile(), true);
        }
    }

    pub(crate) fn set_log_level(&mut self, value: &str) {
        let value = LOG_LEVELS
            .iter()
            .find(|(id, _)| *id == value)
            .map(|(id, _)| *id)
            .unwrap_or("info");
        if self.settings.log_level == value {
            return;
        }
        self.settings.log_level = value.to_string();
        self.patch_kernel_setting(
            serde_json::json!({ "log-level": value }),
            "更新日志等级失败",
        );
    }

    pub(crate) fn set_ipv6(&mut self, on: bool) {
        if self.settings.ipv6 == on {
            return;
        }
        self.settings.ipv6 = on;
        self.patch_kernel_setting(
            serde_json::json!({ "ipv6": on }),
            "更新 IPv6 设置失败",
        );
    }

    pub(crate) fn set_unified_delay(&mut self, on: bool) {
        if self.settings.unified_delay == on {
            return;
        }
        self.settings.unified_delay = on;
        self.reload_kernel_setting();
    }

    pub(crate) fn set_tcp_concurrent(&mut self, on: bool) {
        if self.settings.tcp_concurrent == on {
            return;
        }
        self.settings.tcp_concurrent = on;
        self.patch_kernel_setting(
            serde_json::json!({ "tcp-concurrent": on }),
            "更新 TCP 并发设置失败",
        );
    }

    pub(crate) fn set_find_process_mode(&mut self, mode: ProcessMatchMode) {
        if self.settings.find_process_mode == mode {
            return;
        }
        self.settings.find_process_mode = mode;
        self.patch_kernel_setting(
            serde_json::json!({ "find-process-mode": mode.as_str() }),
            "更新进程匹配设置失败",
        );
    }

    pub(crate) fn set_auto_launch(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.auto_launch == on {
            return;
        }
        match autolaunch::apply(on, self.settings.silent_launch) {
            Ok(()) => {
                self.settings.auto_launch = on;
                self.persist_settings();
                self.show_snackbar(if on {
                    "已开启开机自启动"
                } else {
                    "已关闭开机自启动"
                });
            }
            Err(error) => self.show_snackbar(format!("设置开机自启动失败：{error}")),
        }
        cx.notify();
    }

    pub(crate) fn set_silent_launch(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.silent_launch == on {
            return;
        }
        if self.settings.auto_launch {
            if let Err(error) = autolaunch::apply(true, on) {
                self.show_snackbar(format!("更新开机启动项失败：{error}"));
                cx.notify();
                return;
            }
        }
        self.settings.silent_launch = on;
        self.persist_settings();
        self.show_snackbar(if on {
            "已开启静默启动：开机后直接隐藏到托盘"
        } else {
            "已关闭静默启动"
        });
        cx.notify();
    }

    pub(crate) fn set_close_to_tray(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.close_to_tray == on {
            return;
        }
        self.settings.close_to_tray = on;
        self.persist_settings();
        self.show_snackbar(if on {
            "关闭按钮将隐藏到托盘"
        } else {
            "关闭按钮将退出应用"
        });
        cx.notify();
    }

    pub(crate) fn set_hotkeys_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.hotkeys_enabled == on {
            return;
        }
        match hotkeys::apply(on, &self.settings.hotkey_overrides) {
            Ok(()) => {
                self.hotkey_capture = None;
                self.hotkey_error = None;
                self.hotkey_conflict = None;
                self.settings.hotkeys_enabled = on;
                self.persist_settings();
                self.show_snackbar(if on {
                    "全局快捷键已开启"
                } else {
                    "全局快捷键已关闭"
                });
            }
            Err(error) => self.show_snackbar(format!("设置全局快捷键失败：{error}")),
        }
        cx.notify();
    }

    pub(crate) fn set_pure_black(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.pure_black == on {
            return;
        }
        self.settings.pure_black = on;
        self.retheme(window, cx);
    }

    pub(crate) fn set_editor_line_wrap(
        &mut self,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.editor_line_wrap == on {
            return;
        }
        self.settings.editor_line_wrap = on;
        self.persist_settings();
        self.editor_text
            .update(cx, |state, cx| state.set_soft_wrap(on, window, cx));
        self.runtime_editor
            .update(cx, |state, cx| state.set_soft_wrap(on, window, cx));
        cx.notify();
    }

    pub(crate) fn set_editor_font_size(&mut self, value: &str, cx: &mut Context<Self>) {
        let value = EDITOR_FONT_SIZES
            .iter()
            .find(|(id, ..)| *id == value)
            .map(|(id, ..)| *id)
            .unwrap_or("standard");
        if self.settings.editor_font_size == value {
            return;
        }
        self.settings.editor_font_size = value.to_string();
        self.persist_settings();
        cx.notify();
    }

    pub(crate) fn set_tun_strict_route(&mut self, on: bool) {
        if self.settings.tun_strict_route == on {
            return;
        }
        self.settings.tun_strict_route = on;
        self.reload_tun_setting();
    }

    pub(crate) fn set_interface_name_mode(&mut self, value: InterfaceNameMode) {
        if self.settings.interface_name_mode == value {
            return;
        }
        self.settings.interface_name_mode = value;
        self.reload_tun_setting();
    }

    pub(crate) fn set_tun_congestion_controller(&mut self, value: TunCongestionController) {
        if self.settings.tun_congestion_controller == value {
            return;
        }
        self.settings.tun_congestion_controller = value;
        self.reload_tun_setting();
    }

    pub(crate) fn set_tun_bypass_private_route(&mut self, on: bool) {
        if self.settings.tun_bypass_private_route == on {
            return;
        }
        self.settings.tun_bypass_private_route = on;
        self.reload_tun_setting();
    }

    pub(crate) fn set_tun_disable_icmp_forwarding(&mut self, on: bool) {
        if self.settings.tun_disable_icmp_forwarding == on {
            return;
        }
        self.settings.tun_disable_icmp_forwarding = on;
        self.reload_tun_setting();
    }

    pub(crate) fn open_dns_override_add(&mut self, cx: &mut Context<Self>) {
        if self.dns_override_add_open {
            return;
        }
        self.dns_override_add_open = true;
        cx.notify();
    }

    /// 添加一项 DNS 覆写：重置该项为默认值，写入运行时配置并保持选择面板打开。
    pub(crate) fn add_dns_override_key(
        &mut self,
        key: DnsOverrideKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.dns_override_keys.insert(key) {
            return;
        }
        reset_dns_setting(&mut self.settings, key);
        self.sync_setting_inputs(window, cx);
        self.reload_kernel_setting();
        cx.notify();
    }

    /// 移除一项 DNS 覆写：该项设置恢复默认值，不再写入运行时配置。
    pub(crate) fn remove_dns_override_key(
        &mut self,
        key: DnsOverrideKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.dns_override_keys.remove(&key) {
            return;
        }
        reset_dns_setting(&mut self.settings, key);
        self.sync_setting_inputs(window, cx);
        self.reload_kernel_setting();
        cx.notify();
    }

    pub(crate) fn set_dns_enhanced_mode(&mut self, value: DnsEnhancedMode) {
        if self.settings.dns_enhanced_mode == value {
            return;
        }
        self.settings.dns_enhanced_mode = value;
        self.reload_kernel_setting();
    }

    pub(crate) fn set_append_system_dns(&mut self, on: bool) {
        if self.settings.append_system_dns == on {
            return;
        }
        self.settings.append_system_dns = on;
        self.reload_kernel_setting();
    }

    /// 录制期间接管全部按键：窗口的按键拦截器在其它快捷键与控件处理之前调用它。
    pub(crate) fn hotkey_keystroke(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(action) = self.hotkey_capture else {
            return false;
        };
        if keystroke.key == "escape" && !keystroke.modifiers.modified() {
            self.cancel_hotkey_capture(cx);
            return true;
        }
        if keystroke.is_modifier_key() {
            return true;
        }
        if !hotkeys::accepts(keystroke) {
            self.hotkey_error = Some(
                "快捷键需要 Ctrl、Alt 或 Win/Super 之一，或单独使用 F1–F12；Esc 取消。".into(),
            );
            cx.notify();
            return true;
        }
        let os = hotkeys::host_os();
        let Some(keys) = hotkeys::normalize(&keystroke.unparse(os)) else {
            return true;
        };
        self.hotkey_capture = None;
        self.hotkey_error = None;
        let list = hotkeys::bindings(&self.settings.hotkey_overrides);
        let Some(ix) = list.iter().position(|binding| binding.action == action) else {
            return true;
        };
        let others: Vec<hotkeys::HotkeyAction> = hotkeys::conflicts(&list, ix, &keys)
            .into_iter()
            .map(|j| list[j].action)
            .collect();
        if others.is_empty() {
            let message = format!("{} 已设置为 {}", action.label(), hotkeys::display(&keys, os));
            self.commit_hotkey_change(
                |overrides, list| hotkeys::set(overrides, list, action, Some(keys)),
                Some(message),
                cx,
            );
        } else {
            // 冲突尚未解决：先按当前设置恢复全局热键，等用户选择替换或取消。
            if self.settings.hotkeys_enabled {
                let _ = hotkeys::apply(true, &self.settings.hotkey_overrides);
            }
            self.hotkey_conflict = Some(HotkeyConflict {
                action,
                keys,
                others,
            });
            cx.notify();
        }
        true
    }

    pub(crate) fn begin_hotkey_capture(
        &mut self,
        action: hotkeys::HotkeyAction,
        cx: &mut Context<Self>,
    ) {
        if self.hotkey_capture.is_none() && self.settings.hotkeys_enabled {
            let _ = hotkeys::apply(false, &self.settings.hotkey_overrides);
        }
        self.hotkey_capture = Some(action);
        self.hotkey_error = None;
        self.hotkey_conflict = None;
        cx.notify();
    }

    pub(crate) fn cancel_hotkey_capture(&mut self, cx: &mut Context<Self>) {
        if self.hotkey_capture.is_some() && self.settings.hotkeys_enabled {
            let _ = hotkeys::apply(true, &self.settings.hotkey_overrides);
        }
        self.hotkey_capture = None;
        self.hotkey_error = None;
        cx.notify();
    }

    pub(crate) fn clear_hotkey(
        &mut self,
        action: hotkeys::HotkeyAction,
        cx: &mut Context<Self>,
    ) {
        self.commit_hotkey_change(
            |overrides, list| hotkeys::set(overrides, list, action, None),
            Some(format!("已清除「{}」的快捷键", action.label())),
            cx,
        );
    }

    /// 单个动作恢复默认：删除它的覆盖项。
    pub(crate) fn reset_hotkey(
        &mut self,
        action: hotkeys::HotkeyAction,
        cx: &mut Context<Self>,
    ) {
        self.hotkey_conflict = None;
        self.commit_hotkey_change(
            |overrides, _| {
                overrides.remove(action.key());
            },
            Some(format!("已重置「{}」的快捷键", action.label())),
            cx,
        );
    }

    pub(crate) fn reset_hotkeys(&mut self, cx: &mut Context<Self>) {
        self.commit_hotkey_change(
            |overrides, _| overrides.clear(),
            Some("快捷键已恢复默认".into()),
            cx,
        );
    }

    pub(crate) fn replace_hotkey_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(conflict) = self.hotkey_conflict.clone() else {
            return;
        };
        let HotkeyConflict {
            action,
            keys,
            others,
        } = conflict;
        let message = format!(
            "{} 已设置为 {}",
            action.label(),
            hotkeys::display(&keys, hotkeys::host_os())
        );
        self.commit_hotkey_change(
            |overrides, list| {
                for other in &others {
                    hotkeys::set(overrides, list, *other, None);
                }
                hotkeys::set(overrides, list, action, Some(keys));
            },
            Some(message),
            cx,
        );
    }

    pub(crate) fn dismiss_hotkey_conflict(&mut self, cx: &mut Context<Self>) {
        self.hotkey_conflict = None;
        cx.notify();
    }

    /// 修改绑定、持久化并以新设置重新注册全局热键；注册失败时保持旧绑定。
    fn commit_hotkey_change(
        &mut self,
        change: impl FnOnce(&mut hotkeys::HotkeyOverrides, &[hotkeys::Binding]),
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut candidate = self.settings.hotkey_overrides.clone();
        let list = hotkeys::bindings(&candidate);
        change(&mut candidate, &list);
        let candidate = hotkeys::sanitize_overrides(&candidate);
        if self.settings.hotkeys_enabled
            && let Err(error) = hotkeys::apply(true, &candidate)
        {
            let _ = hotkeys::apply(true, &self.settings.hotkey_overrides);
            self.show_snackbar(format!("应用快捷键失败：{error}"));
            cx.notify();
            return;
        }
        self.settings.hotkey_overrides = candidate;
        self.hotkey_capture = None;
        self.hotkey_error = None;
        self.hotkey_conflict = None;
        self.persist_settings();
        if let Some(message) = message {
            self.show_snackbar(message);
        }
        cx.notify();
    }

    pub(crate) fn set_check_certificate(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.check_certificate == on {
            return;
        }
        self.settings.check_certificate = on;
        self.persist_settings();
        self.show_snackbar(if on {
            "订阅下载将校验 TLS 证书"
        } else {
            "订阅下载已关闭 TLS 证书校验"
        });
        cx.notify();
    }

    /// 把各输入框重置为已保存的设置（恢复备份后调用）。
    pub(crate) fn sync_setting_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let values = [
            (&self.mixed_port_input, self.settings.mixed_port.to_string()),
            (
                &self.controller_port_input,
                self.settings.controller_port.to_string(),
            ),
            (&self.secret_input, self.settings.secret.clone()),
            (&self.test_url_input, self.settings.test_url.clone()),
            (
                &self.test_timeout_input,
                self.settings.delay_timeout_ms.to_string(),
            ),
            (
                &self.bypass_input,
                self.settings.system_proxy_bypass.clone(),
            ),
            (&self.tun_mtu_input, self.settings.tun_mtu.to_string()),
            (
                &self.tun_udp_timeout_input,
                self.settings.tun_udp_timeout.to_string(),
            ),
            (
                &self.tun_dns_hijack_input,
                self.settings.tun_dns_hijack.clone(),
            ),
            (
                &self.tun_exclude_input,
                self.settings.tun_route_exclude_address.clone(),
            ),
            (
                &self.tun_route_address_input,
                self.settings.tun_route_address.clone(),
            ),
            (
                &self.interface_name_input,
                self.settings.interface_name.clone(),
            ),
            (
                &self.dns_nameserver_input,
                self.settings.dns_nameserver.clone(),
            ),
            (&self.dns_fallback_input, self.settings.dns_fallback.clone()),
            (
                &self.dns_proxy_ns_input,
                self.settings.dns_proxy_server_nameserver.clone(),
            ),
            (
                &self.dns_fake_ip_range_input,
                self.settings.dns_fake_ip_range.clone(),
            ),
            (
                &self.dns_fake_ip_filter_input,
                self.settings.dns_fake_ip_filter.clone(),
            ),
            (
                &self.dns_default_nameserver_input,
                self.settings.dns_default_nameserver.clone(),
            ),
            (
                &self.dns_nameserver_policy_input,
                self.settings.dns_nameserver_policy.clone(),
            ),
            (
                &self.dns_fake_ip_range6_input,
                self.settings.dns_fake_ip_range6.clone(),
            ),
            (
                &self.dns_fake_ip_ttl_input,
                self.settings.dns_fake_ip_ttl.to_string(),
            ),
            (
                &self.dns_cache_max_size_input,
                self.settings.dns_cache_max_size.to_string(),
            ),
            (
                &self.dns_ipv6_timeout_input,
                self.settings.dns_ipv6_timeout.to_string(),
            ),
            (
                &self.dns_geoip_code_input,
                self.settings.dns_fallback_filter_geoip_code.clone(),
            ),
            (
                &self.dns_fallback_geosite_input,
                self.settings.dns_fallback_filter_geosite.clone(),
            ),
            (
                &self.dns_fallback_ipcidr_input,
                self.settings.dns_fallback_filter_ipcidr.clone(),
            ),
            (
                &self.dns_fallback_domain_input,
                self.settings.dns_fallback_filter_domain.clone(),
            ),
            (&self.hosts_input, self.settings.hosts.clone()),
            (&self.user_agent_input, self.settings.user_agent.clone()),
            (
                &self.logs_hide_query,
                self.settings.log_hide_regex.clone(),
            ),
            (
                &self.conns_hide_query,
                self.settings.conns_hide_regex.clone(),
            ),
            (
                &self.logs_limit_input,
                self.settings.log_limit.to_string(),
            ),
        ];
        for (input, value) in values {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.editor_text.update(cx, |state, cx| {
            state.set_soft_wrap(self.settings.editor_line_wrap, window, cx)
        });
        self.runtime_editor.update(cx, |state, cx| {
            state.set_soft_wrap(self.settings.editor_line_wrap, window, cx)
        });
        self.setting_dialog = None;
        self.setting_error = None;
    }

    /// 切换外部控制：关闭时内核改用随机内部端点，运行中修改需重启内核生效。
    pub(crate) fn set_external_control(&mut self, on: bool) {
        if self.settings.external_control == on {
            return;
        }
        self.settings.external_control = on;
        self.persist_settings();
        let state = if on { "已开启" } else { "已关闭" };
        if self.kernel_running {
            self.show_snackbar(format!("外部控制{state}，重启内核后生效"));
        } else {
            self.show_snackbar(format!("外部控制{state}"));
        }
    }

    pub(crate) fn set_allow_lan(&mut self, on: bool) {
        if self.settings.allow_lan == on {
            return;
        }
        self.settings.allow_lan = on;
        let bind_address = if on { "*" } else { "127.0.0.1" };
        self.patch_kernel_setting(
            serde_json::json!({
                "allow-lan": on,
                "bind-address": bind_address,
            }),
            "更新局域网访问设置失败",
        );
    }

    fn restart_for_tun_with_helper(&mut self, cx: &mut Context<Self>) {
        self.kernel_message = None;
        self.tun.pending = Some(true);
        self.tun.failure = None;
        self.kernel_starting = true;
        self.sync_tray();
        self.core.start(self.settings.clone(), self.selected_profile());
        cx.notify();
    }

    /// 按当前 Helper 与内核状态应用开启 TUN 的意图；`set_tun(true)` 与
    /// 「重试」共用这一条判定路径。
    fn apply_tun_enable(&mut self, cx: &mut Context<Self>) {
        let probe = helper::probe();
        self.helper_ready = probe.ready;
        self.helper_outdated = probe.ready && !probe.current;
        match plan_tun_enable_action(
            current_platform(),
            self.kernel_running,
            self.tun.owner,
            probe,
        ) {
            TunEnableAction::SaveOnly => {
                self.tun.pending = None;
                self.tun.failure = None;
            }
            TunEnableAction::ApplyHot => {
                self.tun.pending = Some(true);
                self.tun.failure = None;
                self.core
                    .apply_tun(self.settings.clone(), self.selected_profile(), true);
            }
            TunEnableAction::RebuildSession => self.restart_for_tun_with_helper(cx),
            TunEnableAction::AuthorizeHelper { outdated } => {
                self.tun.pending = None;
                self.tun.effective = false;
                self.tun.failure = Some(if outdated {
                    TunFailure::HelperOutdated
                } else if cfg!(target_os = "linux") {
                    TunFailure::PermissionMissing
                } else {
                    TunFailure::HelperMissing
                });
                self.install_helper(true, cx);
            }
        }
    }

    pub(crate) fn set_tun(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.tun == on {
            self.sync_tray();
            return;
        }
        self.settings.tun = on;
        self.tun.wanted = on;
        self.persist_settings();
        if !on {
            self.tun.failure = None;
            if self.kernel_running {
                self.tun.pending = Some(false);
                self.core
                    .apply_tun(self.settings.clone(), self.selected_profile(), false);
            } else {
                self.tun.pending = None;
            }
            self.sync_tray();
            cx.notify();
            return;
        }
        self.apply_tun_enable(cx);
        self.sync_tray();
        cx.notify();
    }

    pub(crate) fn retry_tun(&mut self, cx: &mut Context<Self>) {
        if !self.settings.tun {
            return;
        }
        if !self.kernel_running {
            self.start_kernel();
            cx.notify();
            return;
        }
        self.apply_tun_enable(cx);
        cx.notify();
    }

    pub(crate) fn set_system_proxy(&mut self, on: bool) {
        match system_proxy::apply(on, self.settings.mixed_port, &self.settings.system_proxy_bypass) {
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
        self.sync_tray();
    }

    pub(crate) fn close_connection(&mut self, id: String) {
        self.conns.connections.retain(|c| c.id != id);
        self.conn_speeds.remove(&id);
        self.conns_revision = self.conns_revision.wrapping_add(1);
        if self.conns_detail_id.as_ref() == Some(&id) {
            self.conns_detail_id = None;
        }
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
        self.conn_speeds.clear();
        self.conns_revision = self.conns_revision.wrapping_add(1);
        self.conns_detail_id = None;
        if let Some(api) = self.core.api() {
            let tx = self.core.events.clone();
            std::thread::spawn(move || {
                if let Err(e) = api.close_all_connections() {
                    send_event(&tx, CoreEvent::Error(format!("关闭全部连接失败：{e}")));
                }
            });
        }
    }

    pub(crate) fn set_traffic_statistics(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.traffic_statistics == on {
            return;
        }
        self.settings.traffic_statistics = on;
        self.core.set_traffic_stats_enabled(on);
        self.persist_settings();
        if !on {
            self.flush_usage();
        }
        self.show_snackbar(if on {
            "流量统计已开启"
        } else {
            "流量统计已关闭"
        });
        cx.notify();
    }

    pub(crate) fn set_traffic_only_proxy(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.traffic_only_proxy == on {
            return;
        }
        self.settings.traffic_only_proxy = on;
        self.persist_settings();
        self.show_snackbar(if on {
            "仅统计代理流量已开启"
        } else {
            "仅统计代理流量已关闭"
        });
        cx.notify();
    }

    fn record_traffic_usage(&mut self, conns: &Connections) -> bool {
        let delta = self.usage_tracker.sample(conns);
        let changed = self.settings.traffic_statistics
            && (delta.total.total() > 0 || !delta.samples.is_empty());
        if changed {
            let (day, hour) = now_day_hour();
            self.usage.observe(&day, hour, &delta);
            self.usage_dirty = true;
        }
        if self.usage_dirty && self.usage_saved_at.elapsed() >= USAGE_FLUSH_INTERVAL {
            self.flush_usage();
        }
        changed
    }

    pub(crate) fn flush_usage(&mut self) {
        let (today, _) = now_day_hour();
        self.usage.retain_hour_breakdowns(&today);
        if !self.usage_dirty {
            return;
        }
        self.usage
            .prune(usage::MAX_USAGE_DAYS, usage::MAX_USAGE_ENTRIES);
        self.usage_saved_at = Instant::now();
        match save_usage(&self.core.data_dir, &mut self.usage) {
            Ok(()) => self.usage_dirty = false,
            Err(error) => self.show_snackbar(format!("保存流量统计失败：{error}")),
        }
    }

    pub(crate) fn clear_usage(&mut self, cx: &mut Context<Self>) {
        let old = std::mem::take(&mut self.usage);
        match save_usage(&self.core.data_dir, &mut self.usage) {
            Ok(()) => {
                self.usage_dirty = false;
                self.usage_saved_at = Instant::now();
                self.usage_show_all = false;
                self.usage_selected = None;
                self.usage_chart_focus = None;
                self.usage_chart_hover = None;
                self.show_snackbar("流量统计已清空");
            }
            Err(error) => {
                self.usage = old;
                self.show_snackbar(format!("清空流量统计失败：{error}"));
            }
        }
        cx.notify();
    }

    pub(crate) fn export_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.usage_export_busy {
            return;
        }
        let (today, _) = now_day_hour();
        let dates = usage::recent_dates(&today, self.usage_range);
        let filter = if self.settings.traffic_only_proxy {
            usage::UsageFilter::ProxyOnly
        } else {
            usage::UsageFilter::All
        };
        let text = usage::export_csv(&self.usage, &dates, filter);
        self.usage_export_busy = true;
        let owner = crate::backend::window::hwnd(window);
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let name = format!("myhomo-usage-{today}.csv");
            let Some(path) = file_dialog::save_usage_file(owner, &name) else {
                send_task(
                    &tx,
                    TaskEvent::UsageExported {
                        ok: false,
                        message: String::new(),
                    },
                );
                return;
            };
            match fs::write(&path, text) {
                Ok(()) => send_task(
                    &tx,
                    TaskEvent::UsageExported {
                        ok: true,
                        message: format!("已导出流量统计：{}", path.display()),
                    },
                ),
                Err(error) => send_task(
                    &tx,
                    TaskEvent::UsageExported {
                        ok: false,
                        message: format!("写入流量统计失败：{error}"),
                    },
                ),
            }
        });
        cx.notify();
    }

    pub(crate) fn clear_dns_cache(&mut self, cx: &mut Context<Self>) {
        if self.dns_cache_busy {
            return;
        }
        let Some(api) = self.core.api() else {
            self.show_snackbar("内核未运行，无法清空 DNS 缓存");
            cx.notify();
            return;
        };
        self.dns_cache_busy = true;
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let result = api.flush_dns_cache();
            send_task(
                &tx,
                TaskEvent::DnsCacheCleared {
                    message: result.err(),
                },
            );
        });
        cx.notify();
    }

    pub(crate) fn clear_fakeip_cache(&mut self, cx: &mut Context<Self>) {
        if self.fakeip_cache_busy {
            return;
        }
        let Some(api) = self.core.api() else {
            self.show_snackbar("内核未运行，无法清空 Fake-IP 缓存");
            cx.notify();
            return;
        };
        self.fakeip_cache_busy = true;
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let result = api.flush_fakeip_cache();
            send_task(
                &tx,
                TaskEvent::FakeIpCacheCleared {
                    message: result.err(),
                },
            );
        });
        cx.notify();
    }

    pub(crate) fn export_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup_export_busy || self.backup_import_busy {
            return;
        }
        let json = match backup_json(&self.core.data_dir, &self.settings, &self.profiles) {
            Ok(json) => json,
            Err(error) => {
                self.show_snackbar(error);
                cx.notify();
                return;
            }
        };
        self.backup_export_busy = true;
        let owner = crate::backend::window::hwnd(window);
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let name = format!("myhomo-backup-{}.json", now_unix());
            let Some(path) = file_dialog::save_backup_file(owner, &name) else {
                send_task(
                    &tx,
                    TaskEvent::BackupExported {
                        ok: false,
                        message: String::new(),
                    },
                );
                return;
            };
            match fs::write(&path, json) {
                Ok(()) => send_task(
                    &tx,
                    TaskEvent::BackupExported {
                        ok: true,
                        message: format!("已导出备份：{}", path.display()),
                    },
                ),
                Err(error) => send_task(
                    &tx,
                    TaskEvent::BackupExported {
                        ok: false,
                        message: format!("写入备份失败：{error}"),
                    },
                ),
            }
        });
        cx.notify();
    }

    pub(crate) fn pick_backup_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup_export_busy || self.backup_import_busy {
            return;
        }
        self.backup_import_busy = true;
        let owner = crate::backend::window::hwnd(window);
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let Some(path) = file_dialog::pick_backup_file(owner) else {
                send_task(
                    &tx,
                    TaskEvent::BackupImportReady {
                        backup: None,
                        error: None,
                    },
                );
                return;
            };
            let result = fs::read_to_string(&path)
                .map_err(|e| format!("读取备份文件失败：{e}"))
                .and_then(|text| parse_backup(&text));
            match result {
                Ok(backup) => send_task(
                    &tx,
                    TaskEvent::BackupImportReady {
                        backup: Some(backup),
                        error: None,
                    },
                ),
                Err(error) => send_task(
                    &tx,
                    TaskEvent::BackupImportReady {
                        backup: None,
                        error: Some(error),
                    },
                ),
            }
        });
        cx.notify();
    }

    pub(crate) fn restore_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backup) = self.confirm_restore.take() else {
            return;
        };
        if let Err(error) = apply_backup(&self.core.data_dir, &backup) {
            self.show_snackbar(format!("恢复备份失败：{error}"));
            cx.notify();
            return;
        }
        let previous_system_proxy = self.settings.system_proxy;
        self.settings = backup.settings.clone();
        self.profiles = backup.profiles.clone();
        if self
            .settings
            .selected_profile
            .as_deref()
            .is_some_and(|id| !self.profiles.iter().any(|p| p.id == id))
        {
            self.settings.selected_profile = None;
            self.persist_settings();
        }
        if matches!(&self.profiles_view, ProfilesView::Config(id) if !self.profiles.iter().any(|p| &p.id == id))
        {
            self.profiles_view = ProfilesView::List;
        }
        self.sync_setting_inputs(window, cx);
        if let Err(error) = autolaunch::apply(self.settings.auto_launch, self.settings.silent_launch) {
            self.show_snackbar(format!("备份已恢复，但更新开机启动项失败：{error}"));
        }
        if self.settings.system_proxy {
            if let Err(error) = system_proxy::apply(
                true,
                self.settings.mixed_port,
                &self.settings.system_proxy_bypass,
            ) {
                self.show_snackbar(format!("备份已恢复，但应用系统代理失败：{error}"));
            }
        } else if previous_system_proxy {
            if let Err(error) =
                system_proxy::apply(false, self.settings.mixed_port, &self.settings.system_proxy_bypass)
            {
                self.show_snackbar(format!("备份已恢复，但关闭系统代理失败：{error}"));
            }
        }
        self.settings.hotkey_overrides =
            hotkeys::sanitize_overrides(&self.settings.hotkey_overrides);
        let _ = hotkeys::apply(
            self.settings.hotkeys_enabled,
            &self.settings.hotkey_overrides,
        );
        self.prepare_theme(window, cx);
        self.proxies.clear();
        self.proxies_loaded = false;
        self.rules.clear();
        self.rules_loaded = false;
        self.rule_providers.clear();
        self.rule_providers_loaded = false;
        self.proxy_providers.clear();
        self.proxy_providers_loaded = false;
        self.delays.clear();
        self.auto_update_attempts.clear();
        self.auto_update_dialog = None;
        self.auto_update_error = None;
        self.update_state = UpdateState::Idle;
        self.update_manual = false;
        if self.kernel_running {
            self.start_kernel();
            self.show_snackbar("备份已恢复，正在按新设置重启内核…");
        } else {
            self.show_snackbar("备份已恢复");
        }
        cx.notify();
    }

    pub(crate) fn export_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.log_export_busy {
            return;
        }
        if self.logs.is_empty() {
            self.show_snackbar("暂无日志可导出");
            cx.notify();
            return;
        }
        let mut text = self
            .logs
            .iter()
            .rev()
            .map(|line| log_row_text(line))
            .collect::<Vec<_>>()
            .join("\r\n");
        text.push_str("\r\n");
        self.log_export_busy = true;
        let owner = crate::backend::window::hwnd(window);
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let name = format!("myhomo-log-{}.txt", now_unix());
            let Some(path) = file_dialog::save_log_file(owner, &name) else {
                send_task(
                    &tx,
                    TaskEvent::LogExported {
                        ok: false,
                        message: String::new(),
                    },
                );
                return;
            };
            match fs::write(&path, text) {
                Ok(()) => send_task(
                    &tx,
                    TaskEvent::LogExported {
                        ok: true,
                        message: format!("已导出日志：{}", path.display()),
                    },
                ),
                Err(error) => send_task(
                    &tx,
                    TaskEvent::LogExported {
                        ok: false,
                        message: format!("写入日志失败：{error}"),
                    },
                ),
            }
        });
        cx.notify();
    }

    pub(crate) fn open_auto_update_dialog(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        self.auto_update_dialog = Some(id.to_string());
        self.auto_update_enabled = profile.auto_update;
        self.auto_update_error = None;
        let hours = profile.auto_update_interval_hours.max(1).to_string();
        self.auto_update_hours_input
            .update(cx, |input, cx| input.set_value(hours, window, cx));
        cx.notify();
    }

    pub(crate) fn cancel_auto_update_dialog(&mut self, cx: &mut Context<Self>) {
        self.auto_update_dialog = None;
        self.auto_update_error = None;
        cx.notify();
    }

    pub(crate) fn save_auto_update_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.auto_update_dialog.clone() else {
            return;
        };
        let raw = self
            .auto_update_hours_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let hours = match raw.parse::<u32>() {
            Ok(hours) if (1..=720).contains(&hours) => hours,
            _ => {
                self.auto_update_error = Some("更新间隔必须是 1–720 之间的整数（小时）".into());
                cx.notify();
                return;
            }
        };
        let Some(index) = self.profiles.iter().position(|p| p.id == id) else {
            self.auto_update_dialog = None;
            cx.notify();
            return;
        };
        self.profiles[index].auto_update = self.auto_update_enabled;
        self.profiles[index].auto_update_interval_hours = hours;
        let name = self.profiles[index].name.clone();
        let enabled = self.auto_update_enabled;
        let _ = save_profiles(&self.core.data_dir, &self.profiles);
        self.auto_update_dialog = None;
        self.auto_update_error = None;
        self.auto_update_attempts.remove(&id);
        self.show_snackbar(if enabled {
            format!("「{name}」将每 {hours} 小时自动更新")
        } else {
            format!("已关闭「{name}」的自动更新")
        });
        cx.notify();
    }

    /// 每分钟检查一次开启了自动更新的远程订阅；到期的逐个排队更新。
    pub(crate) fn auto_update_tick(&mut self, cx: &mut Context<Self>) {
        if self.updating_profile.is_some() {
            return;
        }
        let now = now_unix();
        let mut due: Option<usize> = None;
        for (index, profile) in self.profiles.iter().enumerate() {
            if profile.is_local() || !profile.auto_update || profile.url.trim().is_empty() {
                continue;
            }
            let interval = u64::from(profile.auto_update_interval_hours.max(1)) * 3600;
            if profile.updated_at > 0 && now.saturating_sub(profile.updated_at) < interval {
                continue;
            }
            if self
                .auto_update_attempts
                .get(&profile.id)
                .is_some_and(|last| now.saturating_sub(*last) < 300)
            {
                continue;
            }
            due = Some(index);
            break;
        }
        if let Some(index) = due {
            let id = self.profiles[index].id.clone();
            self.auto_update_attempts.insert(id, now);
            self.update_profile(index);
            self.show_snackbar("正在自动更新订阅…");
            cx.notify();
        }
    }

    /// 启动后自动检查更新：开关开启，且距上次检查至少一天。
    pub(crate) fn update_check_tick(&mut self, cx: &mut Context<Self>) {
        if !self.settings.check_updates_on_startup
            || matches!(self.update_state, UpdateState::Checking)
        {
            return;
        }
        let now = now_unix();
        if self.settings.last_update_check > 0
            && now.saturating_sub(self.settings.last_update_check) < update::CHECK_INTERVAL_SECS
        {
            return;
        }
        self.check_update(false, cx);
    }

    /// 在后台检查更新，完成后通过 `TaskEvent::UpdateChecked` 回到界面。
    pub(crate) fn check_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(self.update_state, UpdateState::Checking) {
            return;
        }
        self.update_state = UpdateState::Checking;
        self.update_manual = manual;
        let now = now_unix();
        if self.settings.last_update_check != now {
            self.settings.last_update_check = now;
            self.persist_settings();
        }
        let tx = self.task_tx.clone();
        std::thread::spawn(move || {
            let result = update::check_for_update();
            send_task(&tx, TaskEvent::UpdateChecked { result });
        });
        cx.notify();
    }

    pub(crate) fn set_check_updates_on_startup(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.check_updates_on_startup == on {
            return;
        }
        self.settings.check_updates_on_startup = on;
        self.persist_settings();
        cx.notify();
    }

    /// 每分钟检查一次到期的地理数据文件；每种文件独立下载，失败后 5 分钟内不重试。
    pub(crate) fn geo_update_tick(&mut self, cx: &mut Context<Self>) {
        if !self.settings.geo_data.auto_update {
            return;
        }
        let now = now_unix();
        let interval = self.settings.geo_data.interval_hours;
        for kind in GeoKind::ALL {
            if self.geo_updating[kind.index()] {
                continue;
            }
            let cfg = self.settings.geo_data.get(kind);
            let status = crate::backend::geo::GeoFileStatus::stat(
                &self.core.data_dir,
                kind,
                cfg,
            );
            if !status.is_due(now, interval) {
                continue;
            }
            if self.geo_attempts[kind.index()] > 0
                && now.saturating_sub(self.geo_attempts[kind.index()]) < 300
            {
                continue;
            }
            self.update_geo_file(kind, false, cx);
        }
    }

    /// 下载一个地理数据文件，完成后通过 `TaskEvent::GeoFileUpdated` 回到界面。
    /// `manual` 表示用户点击了「更新」按钮；后台自动更新失败时不提示。
    pub(crate) fn update_geo_file(&mut self, kind: GeoKind, manual: bool, cx: &mut Context<Self>) {
        if self.geo_updating[kind.index()] {
            return;
        }
        let url = self
            .settings
            .geo_data
            .get(kind)
            .url_or_default(kind);
        self.geo_updating[kind.index()] = true;
        self.geo_attempts[kind.index()] = now_unix();
        let tx = self.task_tx.clone();
        let dir = self.core.data_dir.clone();
        let prefs = self.settings.download_prefs();
        std::thread::spawn(move || {
            let result = download_geo_file(&dir, kind, &url, &prefs);
            send_task(&tx, TaskEvent::GeoFileUpdated { kind, result, manual });
        });
        cx.notify();
    }

    pub(crate) fn set_geo_auto_update(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.geo_data.auto_update == on {
            return;
        }
        self.settings.geo_data.auto_update = on;
        self.persist_settings();
        cx.notify();
    }

    pub(crate) fn open_geo_url_dialog(&mut self, kind: GeoKind, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.settings.geo_data.get(kind).url_or_default(kind);
        self.geo_url_inputs[kind.index()].update(cx, |input, cx| {
            input.set_value(url, window, cx);
        });
        self.geo_url_dialog = Some(kind);
        self.geo_url_error = None;
        cx.notify();
    }

    pub(crate) fn cancel_geo_url_dialog(&mut self, cx: &mut Context<Self>) {
        self.geo_url_dialog = None;
        self.geo_url_error = None;
        cx.notify();
    }

    pub(crate) fn save_geo_url_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.geo_url_dialog else {
            return;
        };
        let raw = self.geo_url_inputs[kind.index()]
            .read(cx)
            .value()
            .trim()
            .to_string();
        match validate_geo_url(kind, &raw) {
            Ok(url) => {
                self.settings.geo_data.get_mut(kind).url = url;
                self.geo_url_dialog = None;
                self.geo_url_error = None;
                self.geo_attempts[kind.index()] = 0;
                self.persist_settings();
                self.show_snackbar(format!(
                    "{} 地址已保存，点击「更新」立即下载",
                    kind.label()
                ));
            }
            Err(e) => self.geo_url_error = Some(e),
        }
        cx.notify();
    }

    /// 对话框内恢复默认：只回填输入框，仍须点保存才落盘。
    pub(crate) fn restore_geo_url_default(&mut self, kind: GeoKind, window: &mut Window, cx: &mut Context<Self>) {
        self.geo_url_inputs[kind.index()].update(cx, |input, cx| {
            input.set_value(kind.default_url(), window, cx);
        });
        self.geo_url_error = None;
        cx.notify();
    }

    pub(crate) fn open_update_release(&mut self, url: &str, cx: &mut Context<Self>) {
        if !update::is_trusted_release_url(url) {
            self.show_snackbar("无效的发布页地址");
            cx.notify();
            return;
        }
        cx.open_url(url);
    }

    pub(crate) fn open_data_dir(&self) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe")
            .arg(&self.core.data_dir)
            .spawn();
        #[cfg(not(windows))]
        let _ = std::process::Command::new("xdg-open")
            .arg(&self.core.data_dir)
            .spawn();
    }

    fn measure_conn_speeds(&mut self, conns: &Connections) {
        let now = Instant::now();
        let mut speeds = HashMap::with_capacity(conns.connections.len());
        for conn in &conns.connections {
            let mut speed = self.conn_speeds.get(&conn.id).copied().unwrap_or_default();
            match speed.at {
                Some(at) => {
                    let seconds = now.saturating_duration_since(at).as_secs_f64();
                    if seconds > 0.2 {
                        let down =
                            conn.download.saturating_sub(speed.mark_down) as f64 / seconds;
                        let up = conn.upload.saturating_sub(speed.mark_up) as f64 / seconds;
                        speed.down = if speed.down > 0. {
                            speed.down * 0.35 + down * 0.65
                        } else {
                            down
                        };
                        speed.up = if speed.up > 0. {
                            speed.up * 0.35 + up * 0.65
                        } else {
                            up
                        };
                        speed.mark_down = conn.download;
                        speed.mark_up = conn.upload;
                        speed.at = Some(now);
                    }
                }
                None => {
                    speed.mark_down = conn.download;
                    speed.mark_up = conn.upload;
                    speed.at = Some(now);
                }
            }
            speeds.insert(conn.id.clone(), speed);
        }
        self.conn_speeds = speeds;
    }

    fn measure_traffic(&mut self, conns: &Connections) {
        let now = Instant::now();
        if let Some((at, down, up)) = self.traffic_mark {
            let seconds = now.duration_since(at).as_secs_f64();
            if seconds > 0.2 {
                let down = conns.download_total.saturating_sub(down) as f64 / seconds;
                let up = conns.upload_total.saturating_sub(up) as f64 / seconds;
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
        self.rate_history_down.push_back(self.rate_down);
        while self.rate_history_down.len() > 48 {
            self.rate_history_down.pop_front();
        }
        self.mem_kernel = process_memory_bytes(self.kernel_pid);
        self.mem_self = process_memory_bytes(std::process::id());
    }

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
                started_at,
            } => {
                self.kernel_running = true;
                self.kernel_starting = false;
                self.kernel_version = version;
                self.kernel_pid = pid;
                self.kernel_started_at = Some(started_at);
                self.kernel_warnings = warnings;
                self.kernel_message = None;
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.proxy_providers_loaded = false;
                self.traffic_mark = None;
                self.rate_down = 0.;
                self.rate_up = 0.;
                self.conn_speeds.clear();
                self.conns_revision = self.conns_revision.wrapping_add(1);
                self.conns_detail_id = None;
                self.usage_tracker.reset();
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.load_group_order();
                if self.settings.system_proxy {
                    if let Err(e) = system_proxy::apply(
                        true,
                        self.settings.mixed_port,
                        &self.settings.system_proxy_bypass,
                    ) {
                        self.kernel_message = Some(format!("重新应用系统代理失败：{e}"));
                    }
                }
                self.refresh_all();
            }
            CoreEvent::TunState { mut state } => {
                state.wanted = self.settings.tun;
                let failure_changed = state.failure != self.tun.failure;
                let reason = state.failure.as_ref().map(TunFailure::reason);
                self.tun = state;
                if failure_changed {
                    if let Some(reason) = reason {
                        self.show_snackbar(format!("TUN 模式本次运行未生效：{reason}"));
                    }
                }
            }
            CoreEvent::KernelFailed { message } => {
                self.kernel_running = false;
                self.kernel_starting = false;
                self.kernel_pid = 0;
                self.kernel_started_at = None;
                self.tun = TunRuntime {
                    wanted: self.settings.tun,
                    ..Default::default()
                };
                self.kernel_message = Some(message.clone());
                self.proxies.clear();
                self.rules.clear();
                self.proxy_providers.clear();
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating.clear();
                self.conns = Connections::default();
                self.usage_tracker.reset();
                self.flush_usage();
                self.conn_speeds.clear();
                self.conns_revision = self.conns_revision.wrapping_add(1);
                self.conns_detail_id = None;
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
                self.kernel_started_at = None;
                self.tun = TunRuntime {
                    wanted: self.settings.tun,
                    ..Default::default()
                };
                self.proxies.clear();
                self.rules.clear();
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.proxy_providers.clear();
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating.clear();
                self.conns = Connections::default();
                self.usage_tracker.reset();
                self.flush_usage();
                self.conn_speeds.clear();
                self.conns_revision = self.conns_revision.wrapping_add(1);
                self.conns_detail_id = None;
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.rate_down = 0.;
                self.rate_up = 0.;
                self.rate_history_down.clear();
                self.mem_kernel = None;
                self.mem_self = None;
                self.traffic_mark = None;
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
                let changed = !self.proxies_loaded || self.proxies != proxies;
                self.delays.retain(|name, _| !proxies.contains_key(name));
                self.proxies = proxies;
                self.proxies_loaded = true;
                notify = changed && matches!(self.page, "home" | "groups");
            }
            CoreEvent::Rules(rules) => {
                let changed = !self.rules_loaded || self.rules != rules;
                self.rules = rules;
                self.rules_loaded = true;
                notify = changed && matches!(self.page, "rules" | "home");
            }
            CoreEvent::RuleProviders(providers) => {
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
                let changed = !self.rule_providers_loaded || self.rule_providers != providers;
                self.rule_providers = providers;
                self.rule_providers_loaded = true;
                notify = changed && matches!(self.page, "rules" | "home");
            }
            CoreEvent::ProxyProviders(providers) => {
                let mut providers = providers;
                providers.sort_by(|a, b| natural_cmp(sort_name(&a.name), sort_name(&b.name)));
                let changed = !self.proxy_providers_loaded || self.proxy_providers != providers;
                self.proxy_providers = providers;
                self.proxy_providers_loaded = true;
                notify = changed && self.page == "profiles";
            }
            CoreEvent::RuleSetUpdated { name, message } => {
                self.rule_set_updating.remove(&name);
                match message {
                    Some(text) => self.show_snackbar(format!(
                        "更新规则提供者「{name}」失败：{}",
                        truncate(&text, 120)
                    )),
                    None => self.show_snackbar(format!("已更新规则提供者「{name}」")),
                }
            }
            CoreEvent::ProxyProviderUpdated { name, message } => {
                self.proxy_provider_updating.remove(&name);
                match message {
                    Some(text) => self.show_snackbar(format!(
                        "更新代理提供者「{name}」失败：{}",
                        truncate(&text, 120)
                    )),
                    None => {
                        self.show_snackbar(format!("已更新代理提供者「{name}」"));
                        if let Some(profile) = self.selected_profile() {
                            self.fetch_provider_traffic_for(&profile);
                        }
                    }
                }
                notify = self.page == "profiles";
            }
            CoreEvent::ProfileConfigSaved { profile, text } => {
                self.config_saving = false;
                self.config_editing = false;
                self.config_error = None;
                self.config_text = text;
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.show_snackbar(format!("已保存「{}」的配置", profile.name));
                if self.settings.selected_profile.as_deref() == Some(profile.id.as_str())
                    && self.kernel_running
                {
                    self.core
                        .reload_config(self.settings.clone(), Some(profile), false);
                }
            }
            CoreEvent::ProfileConfigFailed { message } => {
                self.config_saving = false;
                self.config_error = Some(message);
                notify = self.page == "profiles";
            }
            CoreEvent::Connections(mut conns) => {
                let unchanged = conns == self.conns;
                if self.window_hidden {
                    if !unchanged {
                        self.record_traffic_usage(&conns);
                    } else if self.usage_dirty
                        && self.usage_saved_at.elapsed() >= USAGE_FLUSH_INTERVAL
                    {
                        self.flush_usage();
                    }
                    notify = false;
                } else if unchanged {
                    if self.usage_dirty
                        && self.usage_saved_at.elapsed() >= USAGE_FLUSH_INTERVAL
                    {
                        self.flush_usage();
                    }
                    self.measure_traffic(&conns);
                    self.measure_conn_speeds(&conns);
                    if self.rate_down < 1.0 && self.rate_up < 1.0 {
                        notify = false;
                    } else {
                        self.conns = conns;
                        self.conns_revision = self.conns_revision.wrapping_add(1);
                        notify = matches!(self.page, "home" | "connections");
                    }
                } else {
                    let usage_changed = self.record_traffic_usage(&conns);
                    self.measure_traffic(&conns);
                    self.measure_conn_speeds(&conns);
                    conns.connections.sort_by(|a, b| b.start.cmp(&a.start));
                    self.conns = conns;
                    self.conns_revision = self.conns_revision.wrapping_add(1);
                    if self
                        .conns_detail_id
                        .as_ref()
                        .is_some_and(|id| !self.conns.connections.iter().any(|c| &c.id == id))
                    {
                        self.conns_detail_id = None;
                    }
                    notify = matches!(self.page, "home" | "connections")
                        || (self.page == "usage" && usage_changed);
                }
            }
            CoreEvent::Log(entry) => {
                if self.log_paused {
                    notify = false;
                } else {
                    let id = self.logs_next_id;
                    self.logs_next_id = self.logs_next_id.wrapping_add(1);
                    let line = Rc::new(LogLine {
                        id,
                        at: clock_text(),
                        entry,
                    });
                    let matched = self.push_log_line(line, self.settings.log_limit.max(1));
                    if self.page == "logs" {
                        if self.log_follow && matched {
                            self.log_scroll_to_top();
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
            CoreEvent::Reloaded { announce } => {
                self.proxies_loaded = false;
                self.rules_loaded = false;
                self.rule_providers_loaded = false;
                self.proxy_providers_loaded = false;
                self.proxy_provider_updating.clear();
                self.delays.clear();
                self.testing.clear();
                self.testing_nodes.clear();
                self.group_test_queue.clear();
                self.all_tested.clear();
                self.load_group_order();
                if announce {
                    self.show_snackbar("配置已重新加载");
                }
                self.refresh_all();
            }
            CoreEvent::Error(message) => self.handle_task_error(message),
        }
        self.sync_tray();
        if notify {
            cx.notify();
        }
    }

    fn handle_task(&mut self, event: TaskEvent, cx: &mut Context<Self>) {
        match event {
            TaskEvent::HelperResult {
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
                    let label = helper_label();
                    if enable_tun {
                        self.settings.tun = true;
                        self.tun.wanted = true;
                        self.persist_settings();
                    }
                    let message = if enable_tun {
                        if updated {
                            format!("{label}已更新，TUN 模式已开启")
                        } else {
                            format!("{label}已就绪，TUN 模式已开启")
                        }
                    } else if updated {
                        format!("{label}已更新到当前版本")
                    } else {
                        format!("{label}已就绪")
                    };
                    if should_rebuild_session_after_helper(
                        ok,
                        probe.current,
                        self.kernel_running,
                        self.settings.tun,
                    ) {
                        self.restart_for_tun_with_helper(cx);
                    } else if enable_tun {
                        self.tun.failure = None;
                    }
                    self.show_snackbar(message);
                } else {
                    let text = message.unwrap_or_else(|| "更新后版本仍不匹配".into());
                    if let Some(failure) = helper_auth_failure(enable_tun, &text) {
                        self.tun.failure = Some(failure);
                        self.tun.pending = None;
                    } else if !updated {
                        self.kernel_message = Some(format!("{}不可用：{text}", helper_label()));
                    }
                    self.show_snackbar(format!("授权失败：{}", truncate(&text, 120)));
                }
            }
            TaskEvent::HelperRemoved { ok, message } => {
                self.helper_busy = false;
                let probe = helper::probe();
                self.helper_ready = probe.ready;
                self.helper_outdated = probe.ready && !probe.current;
                if ok {
                    self.show_snackbar(if cfg!(target_os = "linux") {
                        "TUN 权限已撤销".to_string()
                    } else {
                        "Helper 服务已卸载".to_string()
                    });
                } else {
                    let text = message.unwrap_or_else(|| "未知错误".into());
                    self.show_snackbar(format!(
                        "移除 {} 失败：{}",
                        helper_label(),
                        truncate(&text, 120)
                    ));
                }
            }
            TaskEvent::Imported { profile, activate } => {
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
                self.fetch_provider_traffic_for(&profile);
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
                            .reload_config(self.settings.clone(), Some(profile), false);
                    } else {
                        self.show_snackbar(format!(
                            "已选择{}「{}」，启动内核后生效",
                            if profile.is_local() { "本地配置" } else { "订阅" },
                            profile.name
                        ));
                    }
                }
            }
            TaskEvent::Updated { profile } => {
                self.updating_profile = None;
                self.auto_update_attempts.remove(&profile.id);
                if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *existing = profile.clone();
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
                self.fetch_provider_traffic_for(&profile);
                self.show_snackbar(format!(
                    "订阅「{}」已更新（{}）",
                    profile.name,
                    profile.summary()
                ));
                if self.settings.selected_profile.as_deref() == Some(profile.id.as_str())
                    && self.kernel_running
                {
                    self.core
                        .reload_config(self.settings.clone(), Some(profile), false);
                }
            }
            TaskEvent::ProviderTraffic { profile_id, rows } => {
                self.provider_traffic_fetching = None;
                if let Some(existing) = self
                    .profiles
                    .iter_mut()
                    .find(|p| p.id == profile_id)
                {
                    existing.provider_traffic = rows;
                }
                let _ = save_profiles(&self.core.data_dir, &self.profiles);
            }
            TaskEvent::LocalFilePicked { path } => {
                self.local_browsing = false;
                if let Some(path) = path.filter(|_| self.local_open) {
                    self.pending_local_path = Some(path);
                    self.local_error = None;
                    self.local_focus = true;
                }
            }
            TaskEvent::DnsCacheCleared { message } => {
                self.dns_cache_busy = false;
                match message {
                    Some(error) => self.show_snackbar(format!(
                        "清空 DNS 缓存失败：{}",
                        truncate(&error, 120)
                    )),
                    None => self.show_snackbar("DNS 缓存已清空"),
                }
            }
            TaskEvent::FakeIpCacheCleared { message } => {
                self.fakeip_cache_busy = false;
                match message {
                    Some(error) => self.show_snackbar(format!(
                        "清空 Fake-IP 缓存失败：{}",
                        truncate(&error, 120)
                    )),
                    None => self.show_snackbar("Fake-IP 缓存已清空"),
                }
            }
            TaskEvent::BackupExported { ok, message } => {
                self.backup_export_busy = false;
                if ok || !message.is_empty() {
                    self.show_snackbar(message);
                }
            }
            TaskEvent::BackupImportReady { backup, error } => {
                self.backup_import_busy = false;
                if let Some(backup) = backup {
                    self.confirm_restore = Some(backup);
                }
                if let Some(error) = error {
                    self.show_snackbar(format!("读取备份失败：{}", truncate(&error, 120)));
                }
            }
            TaskEvent::LogExported { ok, message } => {
                self.log_export_busy = false;
                if ok || !message.is_empty() {
                    self.show_snackbar(message);
                }
            }
            TaskEvent::UsageExported { ok, message } => {
                self.usage_export_busy = false;
                if ok || !message.is_empty() {
                    self.show_snackbar(message);
                }
            }
            TaskEvent::GeoFileUpdated { kind, result, manual } => {
                self.geo_updating[kind.index()] = false;
                match result {
                    Ok(_) => {
                        self.geo_attempts[kind.index()] = 0;
                        if kind == GeoKind::Geosite {
                            self.geosite_counts =
                                crate::backend::geo::geosite_rule_counts(&self.core.data_dir);
                        }
                        if self.kernel_running {
                            self.core.reload_config(
                                self.settings.clone(),
                                self.selected_profile(),
                                false,
                            );
                        }
                    }
                    Err(e) => {
                        if manual {
                            self.show_snackbar(format!(
                                "更新{}失败：{}",
                                kind.label(),
                                truncate(&e, 120)
                            ));
                        }
                    }
                }
            }
            TaskEvent::UpdateChecked { result } => {
                let manual = std::mem::replace(&mut self.update_manual, false);
                match result {
                    Ok(info) => {
                        if info.is_newer {
                            let label = info.label();
                            self.update_state = UpdateState::Available(info);
                            if !manual {
                                self.show_snackbar(format!(
                                    "发现新版本 {label}，可在「设置 → 关于」查看"
                                ));
                            }
                        } else {
                            self.update_state = UpdateState::UpToDate;
                            if manual {
                                self.show_snackbar("已是最新版本");
                            }
                        }
                    }
                    Err(_) => {
                        self.update_state = UpdateState::Failed;
                        if manual {
                            self.show_snackbar("检查更新失败");
                        }
                    }
                }
            }
            TaskEvent::Error(message) => self.handle_task_error(message),
        }
        cx.notify();
    }

    fn handle_task_error(&mut self, message: String) {
        let import_failed = self.importing;
        let local_failed = self.local_importing;
        if local_failed {
            self.local_error = Some(message);
            self.local_open = true;
            self.local_focus = true;
        } else if import_failed {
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

    fn rail_docked(&self, window: f32) -> bool {
        window >= RAIL_DOCKS_AT && self.settings.rail_expanded
    }

    fn rail_extra(&self, window: f32) -> f32 {
        if self.rail_docked(window) {
            RAIL_EXPANDED_WIDTH - RAIL_WIDTH
        } else {
            0.
        }
    }

    fn render_rail(
        &mut self,
        viewport: Size<Pixels>,
        content_height: f32,
        radii: Corners<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if f32::from(viewport.width) >= RAIL_DOCKS_AT && self.rail_modal {
            self.rail_modal = false;
        }
        self.rail_column(false, viewport, content_height, radii, cx)
            .into_any_element()
    }

    fn render_floating_rail(
        &self,
        viewport: Size<Pixels>,
        content_height: f32,
        radii: Corners<Pixels>,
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
                        .child(self.rail_column(true, viewport, content_height, radii, cx)),
                )
                .into_any_element(),
        )
    }

    /// One rail, in a column that scrolls when its destinations do not fit
    /// (the kit's rail clips them).
    fn rail_column(
        &self,
        floating: bool,
        viewport: Size<Pixels>,
        content_height: f32,
        radii: Corners<Pixels>,
        cx: &mut Context<Self>,
    ) -> Div {
        let window_width = f32::from(viewport.width);
        let docks = window_width >= RAIL_DOCKS_AT;
        let expanded = floating || self.rail_docked(window_width);
        let connections = self.visible_connection_count();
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
        // The kit's geometry: its top inset (44), the Small IconButton menu (40),
        // the gap (4), the regular FAB (56), the header gap (40), the destinations
        // with their 4px gaps, and the bottom inset (20). The rail lives inside the
        // client frame after the title bar, so exclude the frame padding/border
        // rather than using the raw window viewport height.
        let item_height = if expanded { 56. } else { 64. };
        let item_gaps = items.len().saturating_sub(1) as f32 * RAIL_DESTINATION_GAP;
        let need = RAIL_TOP_INSET
            + RAIL_MENU_SIZE
            + RAIL_MENU_GAP
            + RAIL_FAB_SIZE
            + RAIL_HEADER_GAP
            + items.len() as f32 * item_height
            + item_gaps
            + RAIL_BOTTOM_INSET;
        let room = content_height - TITLE_BAR_HEIGHT;
        let (lift, drop) = if need > room {
            (RAIL_OVERFLOW_LIFT, RAIL_OVERFLOW_DROP)
        } else {
            (0., 0.)
        };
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
        .corner_radii(radii)
        .menu(self.rail_menu(
            expanded,
            docks,
            if floating { "modal-rail-menu" } else { "rail-menu" },
            cx,
        ))
        .fab(self.power_fab(expanded, floating, cx))
        .on_change(cx.listener(|this, value: &SharedString, window, cx| {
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
            latin(div().absolute().inset_0())
                .child(
                    Snackbar::new(("myhomo-snackbar", *seq), message.clone())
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

    fn render_log_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.log_settings_open {
            return None;
        }
        let hide_value = self.logs_hide_query.read(cx).value().to_string();
        let hide_error = hide_rule_error(&hide_value);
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
                            .when(!supporting.is_empty(), |d| {
                                d.child(text(
                                    TypeRole::BodySmall,
                                    ColorRole::ON_SURFACE_VARIANT,
                                    supporting,
                                ))
                            }),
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
                    this.log_scroll_to_top();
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
                hide_error.unwrap_or_else(|| "空格分隔多个正则，全部命中时隐藏。".into()),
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
                    .unwrap_or_else(|| "超出后丢弃最早的日志".into()),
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
                        "多个词全部命中；词前加减号排除。",
                    ))
                    .child(switch_row(
                        "正则搜索",
                        "",
                        regex_switch.into_any_element(),
                    ))
                    .child(switch_row(
                        "排除匹配",
                        "",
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
                    .child(text(TypeRole::TitleSmall, ColorRole::ON_SURFACE, "导出"))
                    .child(text(
                        TypeRole::BodySmall,
                        ColorRole::ON_SURFACE_VARIANT,
                        "导出全部保留日志（从早到晚），不受搜索与筛选影响。",
                    ))
                    .child(
                        busy_button(
                            "export-logs",
                            ButtonVariant::Outlined,
                            icon("cloud_download", 18., ColorRole::PRIMARY),
                            "导出日志",
                            self.log_export_busy,
                            cx,
                        )
                        .disabled(self.log_export_busy || self.logs.is_empty())
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.export_logs(window, cx);
                        })),
                    ),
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

    fn render_dns_override_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dns_override_add_open {
            return None;
        }
        let keys = &self.settings.dns_override_keys;
        let dismiss = {
            let view = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.dns_override_add_open = false;
                    cx.notify();
                });
            }
        };
        let mut sections: Vec<AnyElement> = Vec::new();
        for group_name in DnsOverrideKey::GROUPS {
            let rows: Vec<ListItem> = DnsOverrideKey::ALL
                .iter()
                .copied()
                .filter(|key| !keys.contains(key) && key.group() == group_name)
                .map(|key| {
                    ListItem::new(
                        format!("dns-override-add-{}", key.as_str()),
                        key.label(),
                    )
                    .container(ColorRole::SURFACE_CONTAINER_HIGH)
                    .density(ListDensity::Compact)
                    .expressive(true)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.add_dns_override_key(key, window, cx);
                    }))
                })
                .collect();
            if !rows.is_empty() {
                sections.push(
                    section(group_name).child(segmented_list(rows)).into_any_element(),
                );
            }
        }
        let body = if sections.is_empty() {
            div().px(rem(24.)).py(rem(16.)).child(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                "已添加全部 DNS 覆写项",
            ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(rem(16.))
                .px(rem(16.))
                .py(rem(16.))
                .children(sections)
        };
        let content = div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(body);
        Some(
            MaterialSideSheet::new("dns-override-add-sheet")
                .open(true)
                .modal(true)
                .contained(true)
                .headline("添加覆写项")
                .close_button("关闭")
                .width(rem(380.))
                .on_dismiss(dismiss)
                .child(content)
                .into_any_element(),
        )
    }

    fn render_dialogs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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
                        this.auto_update_dialog = None;
                        this.auto_update_error = None;
                        this.geo_url_dialog = None;
                        this.geo_url_error = None;
                        this.setting_dialog = None;
                        this.setting_error = None;
                        this.confirm_restore = None;
                        this.confirm_clear_usage = false;
                        this.usage_selected = None;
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
                                "仅支持 Concord 可加载的 YAML 订阅；导入后自动选中。",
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
                                "仅支持 Concord 可加载的 YAML 配置；导入后复制到数据目录并选中。",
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
        } else if let Some(id) = self.auto_update_dialog.clone() {
            let Some(profile) = self.profiles.iter().find(|p| p.id == id).cloned() else {
                return None;
            };
            let enable = MaterialSwitch::new("auto-update-enabled", "自动更新")
                .icons(SwitchIcons::Both)
                .checked(self.auto_update_enabled)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.auto_update_enabled = *on;
                    this.auto_update_error = None;
                    cx.notify();
                }));
            let hours_field = TextField::new("auto-update-hours", &self.auto_update_hours_input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label("更新间隔（小时）")
                .input_type(TextFieldInputType::Number)
                .error(self.auto_update_error.is_some())
                .supporting_text(
                    self.auto_update_error
                        .clone()
                        .unwrap_or_else(|| "1–720 小时；按上次更新时间计算。".into()),
                )
                .w_full();
            framed(
                MaterialDialog::new("auto-update-dialog")
                    .icon(icon("sync", 24., ColorRole::PRIMARY))
                    .headline(format!("自动更新 · {}", profile.name))
                    .width(480.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .flex()
                            .flex_col()
                            .gap(rem(14.))
                            .child(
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
                                                "启用自动更新",
                                            ))
                                            .child(text(
                                                TypeRole::BodySmall,
                                                ColorRole::ON_SURFACE_VARIANT,
                                                "到期自动重新拉取；失败约 5 分钟后重试。",
                                            )),
                                    )
                                    .child(enable),
                            )
                            .child(input_context_menu(
                                "input-menu-auto-update-hours",
                                self.auto_update_hours_input.clone(),
                                hours_field,
                            )),
                    )
                    .action(
                        material_button("auto-update-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.cancel_auto_update_dialog(cx);
                            })),
                    )
                    .action(
                        material_button("auto-update-save", ButtonVariant::Filled)
                            .label("保存")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.save_auto_update_dialog(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if let Some(kind) = self.geo_url_dialog {
            let icon_name = match kind {
                GeoKind::Geoip => "location_on",
                GeoKind::Geosite => "language",
                GeoKind::Mmdb => "database",
            };
            let field = TextField::new("geo-url", &self.geo_url_inputs[kind.index()])
                .variant(TextFieldVariant::Outlined)
                .label("下载地址")
                .placeholder(kind.default_url())
                .input_type(TextFieldInputType::Url)
                .leading_icon(icon("link", 20., ColorRole::ON_SURFACE_VARIANT))
                .error(self.geo_url_error.is_some())
                .supporting_text(
                    self.geo_url_error
                        .clone()
                        .unwrap_or_else(|| "留空保存将恢复默认地址。".into()),
                )
                .w_full();
            framed(
                MaterialDialog::new("geo-url-dialog")
                    .icon(icon(icon_name, 24., ColorRole::PRIMARY))
                    .headline(format!("{} 下载地址", kind.label()))
                    .width(480.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .child(input_context_menu(
                                "input-menu-geo-url",
                                self.geo_url_inputs[kind.index()].clone(),
                                field,
                            )),
                    )
                    .action(
                        material_button("geo-url-restore", ButtonVariant::Text)
                            .label("恢复默认")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.restore_geo_url_default(kind, window, cx);
                            })),
                    )
                    .action(
                        material_button("geo-url-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.cancel_geo_url_dialog(cx);
                            })),
                    )
                    .action(
                        material_button("geo-url-save", ButtonVariant::Filled)
                            .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                            .label("保存")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.save_geo_url_dialog(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if let Some(field) = self.setting_dialog {
            let input = self.setting_input(field);
            let mut text_field = TextField::new(field.input_id(), &input)
                .variant(TextFieldVariant::Outlined)
                .density(TextFieldDensity::Compact)
                .label(field.title())
                .supporting_text(field.dialog_supporting())
                .w_full();
            if let Some(placeholder) = field.placeholder() {
                text_field = text_field.placeholder(placeholder);
            }
            if let Some(input_type) = field.input_type() {
                text_field = text_field.input_type(input_type);
            }
            let field_element = input_context_menu(
                field.context_menu_id(),
                input,
                text_field,
            )
            .into_any_element();
            framed(
                MaterialDialog::new("setting-dialog")
                    .icon(icon(field.icon_name(), 24., ColorRole::PRIMARY))
                    .headline(field.title())
                    .width(480.)
                    .content(
                        div()
                            .px(rem(24.))
                            .pt(rem(8.))
                            .flex()
                            .flex_col()
                            .gap(rem(12.))
                            .when_some(self.setting_error.clone(), |d, error| {
                                d.child(notice_banner(
                                    "setting-dialog-error",
                                    NoticeKind::Danger,
                                    error,
                                ))
                            })
                            .child(field_element),
                    )
                    .action(
                        material_button("setting-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.close_setting_dialog(window, cx);
                            })),
                    )
                    .action(
                        material_button("setting-save", ButtonVariant::Filled)
                            .icon(icon("check", 18., ColorRole::ON_PRIMARY))
                            .label("保存")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.apply_setting_dialog(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if let Some(backup) = self.confirm_restore.clone() {
            let local_files = backup
                .profiles
                .iter()
                .filter(|profile| profile.is_local())
                .count();
            let detail = format!(
                "将用备份覆盖当前设置、订阅列表与本地配置文件（{} 个订阅、{} 个本地配置），并立即作用于内核；此操作不可撤销。",
                backup.profiles.len(),
                local_files
            );
            framed(
                MaterialDialog::new("restore-backup-dialog")
                    .icon(icon("restart_alt", 24., ColorRole::ERROR))
                    .headline("恢复备份？")
                    .supporting_text(detail)
                    .width(460.)
                    .action(
                        material_button("restore-backup-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_restore = None;
                                cx.notify();
                            })),
                    )
                    .action(
                        material_button("restore-backup-confirm", ButtonVariant::Filled)
                            .tone(ButtonTone::Danger)
                            .label("恢复")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.restore_backup(window, cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if self.confirm_uninstall_helper {
            let linux_tun = cfg!(target_os = "linux");
            framed(
                MaterialDialog::new("uninstall-helper-dialog")
                    .icon(icon("delete", 24., ColorRole::ERROR))
                    .headline(if linux_tun {
                        "撤销 TUN 权限？"
                    } else {
                        "卸载 Helper 服务？"
                    })
                    .supporting_text(if linux_tun {
                        "将移除内核文件能力并关闭 TUN，可稍后重新授权。"
                    } else {
                        "将关闭 TUN 并停止托管的内核，可稍后重新安装。"
                    })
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
                            .label(if linux_tun { "撤销授权" } else { "卸载" })
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_uninstall_helper = false;
                                this.uninstall_helper(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if self.confirm_clear_usage {
            let detail = if self.settings.traffic_statistics {
                "将永久删除本机 usage.json 中的全部流量统计，此操作不可撤销；流量统计仍保持开启，之后的流量会继续记录。"
            } else {
                "将永久删除本机 usage.json 中的全部流量统计，此操作不可撤销；流量统计当前已关闭。"
            };
            framed(
                MaterialDialog::new("clear-usage-dialog")
                    .icon(icon("delete", 24., ColorRole::ERROR))
                    .headline("清除流量统计？")
                    .supporting_text(detail)
                    .width(440.)
                    .action(
                        material_button("clear-usage-cancel", ButtonVariant::Text)
                            .label("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_clear_usage = false;
                                cx.notify();
                            })),
                    )
                    .action(
                        material_button("clear-usage-confirm", ButtonVariant::Filled)
                            .tone(ButtonTone::Danger)
                            .label("清除")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.confirm_clear_usage = false;
                                this.clear_usage(cx);
                            })),
                    ),
            )
            .into_any_element()
        } else if let Some(dialog) = self.usage_trend_dialog(cx) {
            framed(dialog).into_any_element()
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
            "usage" => self.page_usage(cx),
            "logs" => self.page_logs(cx),
            "settings" => self.page_settings(cx),
            _ => self.page_home(cx),
        }
    }
}

fn parse_port(value: &str) -> Option<u16> {
    value.trim().parse::<u16>().ok().filter(|p| *p >= 1024)
}

fn parse_delay_timeout(value: &str) -> Option<u32> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|ms| (500..=60_000).contains(ms))
}

fn valid_cidr(value: &str) -> bool {
    let Some((address, prefix)) = value.trim().split_once('/') else {
        return false;
    };
    let Ok(address) = address.parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    match address {
        std::net::IpAddr::V4(_) => prefix <= 32,
        std::net::IpAddr::V6(_) => prefix <= 128,
    }
}

/// 深色模式下的纯黑配色：只覆盖背景类角色，前景色与强调色保持主题原样。
pub(crate) fn pure_black_scheme(scheme: Scheme) -> Scheme {
    use gpui_kit_material::color::Color;
    scheme
        .with_role(ColorRole::SURFACE, Color::hex(0x000000))
        .with_role(ColorRole::SURFACE_CONTAINER, Color::hex(0x000000))
        .with_role(ColorRole::SURFACE_CONTAINER_LOWEST, Color::hex(0x080808))
        .with_role(ColorRole::SURFACE_CONTAINER_LOW, Color::hex(0x0d0d0d))
        .with_role(ColorRole::SURFACE_CONTAINER_HIGH, Color::hex(0x141414))
        .with_role(ColorRole::SURFACE_CONTAINER_HIGHEST, Color::hex(0x1c1c1c))
}

fn helper_label() -> &'static str {
    if cfg!(target_os = "linux") {
        "TUN 权限"
    } else {
        "Helper 服务"
    }
}

fn auth_prompt_label() -> &'static str {
    if cfg!(target_os = "linux") {
        " polkit/pkexec 提示"
    } else {
        " UAC 提示"
    }
}

/// 窗口是否对用户隐藏：不可见、最小化，或在 Linux 上主动隐藏到托盘。
fn window_is_hidden(window: &Window) -> bool {
    !window.is_visible()
        || crate::backend::window::is_minimized(window)
        || crate::backend::tray::is_hidden_to_tray()
}

/// 客户端装饰框架下，页面内容可用高度：扣除 WindowBorder 的阴影内边距与 1px 边框。
fn window_content_height(window: &Window) -> f32 {
    let paddings = gpui_kit::component::window_paddings(window);
    let border = match window.window_decorations() {
        Decorations::Client { tiling } => {
            (if tiling.top { 0. } else { 1. }) + (if tiling.bottom { 0. } else { 1. })
        }
        Decorations::Server => 0.,
    };
    f32::from(window.viewport_size().height)
        - f32::from(paddings.top)
        - f32::from(paddings.bottom)
        - border
}

/// 系统关闭事件与 Linux 自绘关闭按钮共用的关闭处理：托盘可用且用户开启
/// “关闭到托盘”时隐藏（Linux 上最小化到托盘），否则退出应用。
fn close_request(view: &WeakEntity<Myhomo>, window: &mut Window, cx: &mut App) -> bool {
    let hide = view
        .update(cx, |this, cx| {
            this.remember_window_bounds(window, cx, true);
            this.persist_settings();
            this.flush_usage();
            let hide =
                this.settings.close_to_tray && crate::backend::tray::can_hide_to_tray();
            if hide {
                this.window_hidden = true;
                this.core.set_fetch_suppressed(true);
            }
            this.sync_tray();
            hide
        })
        .unwrap_or(false);
    if hide {
        crate::backend::tray::hide_window(window);
        false
    } else {
        cx.quit();
        true
    }
}

/// Linux 自绘最小化按钮的最小化处理：托盘可用且用户开启“关闭到托盘”时隐藏到托盘，
/// 否则交给窗口执行默认最小化。
fn minimize_request(view: &WeakEntity<Myhomo>, window: &mut Window, cx: &mut App) -> bool {
    view.update(cx, |this, cx| {
        if this.settings.close_to_tray && crate::backend::tray::can_hide_to_tray() {
            this.hide_window_to_tray(window, cx);
            false
        } else {
            true
        }
    })
    .unwrap_or(true)
}

impl Render for Myhomo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hidden = window_is_hidden(window);
        if hidden != self.window_hidden {
            self.window_hidden = hidden;
            self.core.set_fetch_suppressed(hidden);
        }
        self.sync_tray();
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
        if self.setting_focus {
            self.setting_focus = false;
            if let Some(field) = self.setting_dialog {
                let input = self.setting_input(field);
                window.on_next_frame(move |window, cx| {
                    input.update(cx, |state, cx| state.focus(window, cx));
                });
            }
        }
        let page = self.render_current_page(cx);
        let content_height = window_content_height(window);
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let rail = self.render_rail(viewport, content_height, radii, cx);
        let floating_rail = self.render_floating_rail(viewport, content_height, radii, cx);
        let snackbar = self.render_snackbar(cx);
        let dialog = self.render_dialogs(cx);
        let sheet = self
            .render_log_sheet(cx)
            .or_else(|| self.render_conns_sheet(cx))
            .or_else(|| self.render_dns_override_sheet(cx));
        let sheet_open = sheet.is_some();
        let over_dialog = dialog.is_some();
        let close_view = cx.weak_entity();
        let minimize_view = cx.weak_entity();
        let titlebar = if sheet_open {
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(TITLE_BAR_HEIGHT))
                .px(rem(16.))
                .rounded_tl(radii.top_left)
                .rounded_tr(radii.top_right)
                .bg(color(ColorRole::SURFACE_CONTAINER))
                .child(text(
                    TypeRole::TitleSmall,
                    ColorRole::ON_SURFACE_VARIANT,
                    "myhomo",
                ))
                .into_any_element()
        } else {
            TitleBar::new("app-titlebar", px(TITLE_BAR_HEIGHT), caption_labels())
                .on_close(move |window, cx| close_request(&close_view, window, cx))
                .on_minimize(move |window, cx| minimize_request(&minimize_view, window, cx))
                .rounded_tl(radii.top_left)
                .rounded_tr(radii.top_right)
                .bg(color(ColorRole::SURFACE_CONTAINER))
                .child(
                    text(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, "myhomo").flex_1(),
                )
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(
                |this, _: &gpui_kit::base::input::Copy, window, cx| {
                    if this.conns_detail_id.is_none() {
                        cx.propagate();
                        return;
                    }
                    let text = clean_detail_selection(TextSelection::selected_text(window, cx))
                        .trim()
                        .to_string();
                    if text.is_empty() {
                        cx.propagate();
                    } else {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                },
            ))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(font_family())
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(
                div()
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
