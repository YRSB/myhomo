use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping, Value};

use super::hotkeys::HotkeyBinding;

pub use super::build_info::{
    EMBEDDED_KERNEL_RELEASE, EMBEDDED_KERNEL_VERSION, bundled_kernel_size, data_dir,
    kernel_platform_label, kernel_sidecar_filename,
};

/// 系统代理默认排除的地址（Windows ProxyOverride 格式）。
pub const DEFAULT_PROXY_BYPASS: &str = "localhost;127.*;10.*;172.16.*;192.168.*;<local>";

pub const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
pub const DEFAULT_DELAY_TIMEOUT_MS: u32 = 5000;

macro_rules! string_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? } default $default:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Ok(match value.as_str() {
                    $($text => Self::$variant),+,
                    _ => Self::default(),
                })
            }
        }
    };
}

/// 进程匹配模式（find-process-mode）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessMatchMode {
    Strict,
    Always,
    Off,
}

impl ProcessMatchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Always => "always",
            Self::Off => "off",
        }
    }
}

impl Default for ProcessMatchMode {
    fn default() -> Self {
        Self::Strict
    }
}

impl Serialize for ProcessMatchMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ProcessMatchMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Text(String),
            Flag(bool),
        }

        Ok(match Repr::deserialize(deserializer)? {
            Repr::Text(text) => match text.as_str() {
                "always" => Self::Always,
                "off" => Self::Off,
                _ => Self::Strict,
            },
            Repr::Flag(true) => Self::Always,
            Repr::Flag(false) => Self::Strict,
        })
    }
}

string_enum!(DnsEnhancedMode {
    FakeIp => "fake-ip",
    RedirHost => "redir-host",
} default FakeIp);

string_enum!(DnsCacheAlgorithm {
    Lru => "lru",
    Arc => "arc",
} default Lru);

string_enum!(DnsFakeIpFilterMode {
    Blacklist => "blacklist",
    Whitelist => "whitelist",
    Rule => "rule",
} default Blacklist);

/// 可单独覆写订阅 DNS 段的配置项，字符串值与生成的 `dns.*` 字段路径一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DnsOverrideKey {
    EnhancedMode,
    FakeIpFilterMode,
    CacheAlgorithm,
    UseHosts,
    UseSystemHosts,
    RespectRules,
    PreferH3,
    FallbackFilterGeoip,
    Nameserver,
    Fallback,
    ProxyServerNameserver,
    FakeIpRange,
    FakeIpRange6,
    FakeIpFilter,
    DefaultNameserver,
    NameserverPolicy,
    FakeIpTtl,
    CacheMaxSize,
    Ipv6Timeout,
    FallbackFilterGeoipCode,
    FallbackFilterGeosite,
    FallbackFilterIpcidr,
    FallbackFilterDomain,
}

impl DnsOverrideKey {
    pub const ALL: [Self; 23] = [
        Self::EnhancedMode,
        Self::FakeIpFilterMode,
        Self::CacheAlgorithm,
        Self::UseHosts,
        Self::UseSystemHosts,
        Self::RespectRules,
        Self::PreferH3,
        Self::FallbackFilterGeoip,
        Self::Nameserver,
        Self::Fallback,
        Self::ProxyServerNameserver,
        Self::FakeIpRange,
        Self::FakeIpRange6,
        Self::FakeIpFilter,
        Self::DefaultNameserver,
        Self::NameserverPolicy,
        Self::FakeIpTtl,
        Self::CacheMaxSize,
        Self::Ipv6Timeout,
        Self::FallbackFilterGeoipCode,
        Self::FallbackFilterGeosite,
        Self::FallbackFilterIpcidr,
        Self::FallbackFilterDomain,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnhancedMode => "enhanced-mode",
            Self::FakeIpFilterMode => "fake-ip-filter-mode",
            Self::CacheAlgorithm => "cache-algorithm",
            Self::UseHosts => "use-hosts",
            Self::UseSystemHosts => "use-system-hosts",
            Self::RespectRules => "respect-rules",
            Self::PreferH3 => "prefer-h3",
            Self::FallbackFilterGeoip => "fallback-filter.geoip",
            Self::Nameserver => "nameserver",
            Self::Fallback => "fallback",
            Self::ProxyServerNameserver => "proxy-server-nameserver",
            Self::FakeIpRange => "fake-ip-range",
            Self::FakeIpRange6 => "fake-ip-range6",
            Self::FakeIpFilter => "fake-ip-filter",
            Self::DefaultNameserver => "default-nameserver",
            Self::NameserverPolicy => "nameserver-policy",
            Self::FakeIpTtl => "fake-ip-ttl",
            Self::CacheMaxSize => "cache-max-size",
            Self::Ipv6Timeout => "ipv6-timeout",
            Self::FallbackFilterGeoipCode => "fallback-filter.geoip-code",
            Self::FallbackFilterGeosite => "fallback-filter.geosite",
            Self::FallbackFilterIpcidr => "fallback-filter.ipcidr",
            Self::FallbackFilterDomain => "fallback-filter.domain",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.as_str() == text)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EnhancedMode => "DNS 模式",
            Self::FakeIpFilterMode => "Fake-IP 过滤模式",
            Self::CacheAlgorithm => "DNS 缓存算法",
            Self::UseHosts => "使用 Hosts",
            Self::UseSystemHosts => "使用系统 Hosts",
            Self::RespectRules => "DNS 连接遵守路由规则",
            Self::PreferH3 => "优先 HTTP/3",
            Self::FallbackFilterGeoip => "Fallback GeoIP 过滤",
            Self::Nameserver => "名称服务器",
            Self::Fallback => "回退 DNS",
            Self::ProxyServerNameserver => "代理节点 DNS",
            Self::FakeIpRange => "Fake-IP 范围",
            Self::FakeIpRange6 => "Fake-IP IPv6 范围",
            Self::FakeIpFilter => "Fake-IP 过滤",
            Self::DefaultNameserver => "引导 DNS",
            Self::NameserverPolicy => "域名 DNS 策略",
            Self::FakeIpTtl => "Fake-IP TTL",
            Self::CacheMaxSize => "DNS 缓存上限",
            Self::Ipv6Timeout => "IPv6 DNS 超时",
            Self::FallbackFilterGeoipCode => "Fallback GeoIP 国家代码",
            Self::FallbackFilterGeosite => "Fallback GeoSite",
            Self::FallbackFilterIpcidr => "Fallback IP-CIDR",
            Self::FallbackFilterDomain => "Fallback 域名",
        }
    }

    /// 设置页与添加表单的分组顺序。
    pub const GROUPS: [&'static str; 4] = ["选项", "Fake-IP", "Nameserver", "Fallback Filter"];

    pub fn group(self) -> &'static str {
        match self {
            Self::EnhancedMode
            | Self::CacheAlgorithm
            | Self::UseHosts
            | Self::UseSystemHosts
            | Self::RespectRules
            | Self::PreferH3
            | Self::CacheMaxSize
            | Self::Ipv6Timeout => Self::GROUPS[0],
            Self::FakeIpFilterMode
            | Self::FakeIpRange
            | Self::FakeIpRange6
            | Self::FakeIpFilter
            | Self::FakeIpTtl => Self::GROUPS[1],
            Self::Nameserver
            | Self::Fallback
            | Self::ProxyServerNameserver
            | Self::DefaultNameserver
            | Self::NameserverPolicy => Self::GROUPS[2],
            Self::FallbackFilterGeoip
            | Self::FallbackFilterGeoipCode
            | Self::FallbackFilterGeosite
            | Self::FallbackFilterIpcidr
            | Self::FallbackFilterDomain => Self::GROUPS[3],
        }
    }
}

impl Serialize for DnsOverrideKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

string_enum!(InterfaceNameMode {
    Clear => "clear",
    Follow => "follow",
    Custom => "custom",
} default Follow);

string_enum!(TunCongestionController {
    Cubic => "cubic",
    Reno => "reno",
    Bbr => "bbr",
} default Cubic);

/// FlClash 在“绕过私有路由”时附加到 route-exclude-address 的私有网段。
pub const PRIVATE_ROUTE_ADDRESSES: [&str; 11] = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "255.255.255.255/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

string_enum!(GroupView {
    List => "list",
    Tab => "tab",
} default List);

string_enum!(GroupSort {
    Default => "default",
    Delay => "delay",
    Name => "name",
} default Default);

string_enum!(ConnsSort {
    Start => "start",
    Host => "host",
    Process => "process",
    Rule => "rule",
    Chains => "chains",
    Network => "network",
    Source => "source",
    Speed => "speed",
    Total => "total",
} default Start);

string_enum!(ProfileKind {
    Remote => "remote",
    Local => "local",
} default Remote);

/// 编辑器字号档位：值、标签与像素大小。
pub const EDITOR_FONT_SIZES: [(&str, &str, f32); 4] = [
    ("small", "小", 12.),
    ("standard", "标准", 13.),
    ("large", "大", 15.),
    ("xlarge", "超大", 17.),
];

pub fn editor_font_size_px(value: &str) -> f32 {
    EDITOR_FONT_SIZES
        .iter()
        .find(|(id, ..)| *id == value)
        .map(|(_, _, px)| *px)
        .unwrap_or(13.)
}

/// 按换行、逗号、分号或空白拆分一个列表输入，丢弃空项。
pub fn split_list(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 拆分 `域名=服务器` 形式的 DNS 策略映射，逐项校验格式。
pub fn parse_policy_entries(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut entries = Vec::new();
    for (index, raw) in text
        .split(|c: char| c == '\n' || c == '\r' || c == ';' || c == ',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .enumerate()
    {
        let Some((domain, server)) = raw.split_once('=') else {
            return Err(format!("第 {} 项应为 域名=服务器：{raw}", index + 1));
        };
        let (domain, server) = (domain.trim(), server.trim());
        if domain.is_empty() || server.is_empty() {
            return Err(format!("第 {} 项应为 域名=服务器：{raw}", index + 1));
        }
        entries.push((domain.to_string(), server.to_string()));
    }
    Ok(entries)
}

/// 拆分 `域名=地址` 形式的 Hosts 覆写，逐项校验格式。
pub fn parse_hosts_entries(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut entries = Vec::new();
    for (index, raw) in text
        .split(|c: char| c == '\n' || c == '\r' || c == ';' || c == ',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .enumerate()
    {
        let Some((domain, address)) = raw.split_once('=') else {
            return Err(format!("第 {} 项应为 域名=地址：{raw}", index + 1));
        };
        let (domain, address) = (domain.trim(), address.trim());
        if domain.is_empty() || address.is_empty() {
            return Err(format!("第 {} 项应为 域名=地址：{raw}", index + 1));
        }
        entries.push((domain.to_string(), address.to_string()));
    }
    Ok(entries)
}

/// 持久化的应用设置。所有字段都有默认值，旧版本设置文件缺字段时按默认补齐。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mixed_port: u16,
    pub controller_port: u16,
    pub secret: String,
    pub allow_lan: bool,
    pub mode: String,
    pub log_level: String,
    pub ipv6: bool,
    pub unified_delay: bool,
    pub tcp_concurrent: bool,
    /// 进程匹配模式（find-process-mode），兼容旧布尔设置。
    #[serde(alias = "find_process_mode_always")]
    pub find_process_mode: ProcessMatchMode,
    pub tun: bool,
    pub tun_mtu: u32,
    pub tun_strict_route: bool,
    pub tun_route_address: String,
    pub tun_bypass_private_route: bool,
    pub tun_congestion_controller: TunCongestionController,
    pub tun_disable_icmp_forwarding: bool,
    pub interface_name_mode: InterfaceNameMode,
    pub interface_name: String,
    /// TUN 排除路由地址，逗号/换行分隔的 CIDR。
    pub tun_route_exclude_address: String,
    /// TUN DNS 劫持规则，逗号/换行分隔，如 `any:53`。
    pub tun_dns_hijack: String,
    /// TUN UDP 超时（秒）。
    pub tun_udp_timeout: u32,
    /// 逐项覆写订阅 DNS 段的配置项。
    #[serde(deserialize_with = "deserialize_dns_override_keys")]
    pub dns_override_keys: BTreeSet<DnsOverrideKey>,
    pub dns_enhanced_mode: DnsEnhancedMode,
    pub dns_nameserver: String,
    pub dns_fallback: String,
    pub dns_proxy_server_nameserver: String,
    pub dns_fake_ip_range: String,
    pub dns_fake_ip_filter: String,
    pub dns_default_nameserver: String,
    /// `域名=服务器` 形式的 nameserver-policy，分号或换行分隔。
    pub dns_nameserver_policy: String,
    pub dns_fake_ip_range6: String,
    pub dns_fake_ip_filter_mode: DnsFakeIpFilterMode,
    pub dns_fake_ip_ttl: u32,
    pub dns_use_hosts: bool,
    pub dns_use_system_hosts: bool,
    pub dns_respect_rules: bool,
    pub dns_prefer_h3: bool,
    pub dns_cache_algorithm: DnsCacheAlgorithm,
    pub dns_cache_max_size: u32,
    pub dns_ipv6_timeout: u32,
    pub dns_fallback_filter_geoip: bool,
    pub dns_fallback_filter_geoip_code: String,
    pub dns_fallback_filter_geosite: String,
    pub dns_fallback_filter_ipcidr: String,
    pub dns_fallback_filter_domain: String,
    /// 追加系统 DNS（system://）到启用了 DNS 的 nameserver。
    pub append_system_dns: bool,
    /// `域名=地址` 形式的 Hosts 覆写，分号或换行分隔。
    pub hosts: String,
    /// 全局 User-Agent；留空使用默认值。
    pub user_agent: String,
    /// 应用发起订阅下载时校验 TLS 证书。
    pub check_certificate: bool,
    pub system_proxy: bool,
    /// 系统代理排除的地址，分号/换行分隔。
    pub system_proxy_bypass: String,
    /// 延迟测试地址与超时（毫秒）。
    pub test_url: String,
    pub delay_timeout_ms: u32,
    pub dark: bool,
    /// 深浅色跟随系统，此时不使用 `dark`。
    pub follow_system: bool,
    pub pure_black: bool,
    pub theme: usize,
    pub selected_profile: Option<String>,
    pub auto_start: bool,
    /// 开机自启动（Windows 当前用户 Run 项）。
    pub auto_launch: bool,
    pub silent_launch: bool,
    /// 点击关闭按钮与 Alt+F4 时隐藏到托盘；关闭后从托盘菜单退出。
    pub close_to_tray: bool,
    pub hotkeys_enabled: bool,
    #[serde(default = "default_hotkey_bindings")]
    pub hotkey_bindings: Vec<HotkeyBinding>,
    /// 记录本机流量统计（按日、节点、应用与域名）。
    pub traffic_statistics: bool,
    /// 仅统计代理连接，跳过直连与拒绝连接。
    pub traffic_only_proxy: bool,
    pub check_updates_on_startup: bool,
    /// 上次检查应用更新的时间（Unix 秒）；自动检查按此限制为每天最多一次。
    pub last_update_check: u64,
    pub editor_line_wrap: bool,
    /// 代码编辑器字号档位，见 [`EDITOR_FONT_SIZES`]。
    pub editor_font_size: String,
    pub rail_expanded: bool,
    pub group_view: GroupView,
    pub group_sort: GroupSort,
    pub hide_timeout: bool,
    pub show_hidden_groups: bool,
    pub log_regex: bool,
    /// 日志页“排除匹配”规则（空格分隔的正则词，全部命中则隐藏该行）。
    pub log_hide_regex: String,
    pub log_hide_enabled: bool,
    pub log_limit: usize,
    /// 连接页“排除连接”规则（空格分隔的正则词，全部命中时隐藏）。
    pub conns_hide_regex: String,
    pub conns_hide_enabled: bool,
    pub conns_refresh_ms: u64,
    pub conns_sort: ConnsSort,
    pub conns_sort_desc: bool,
    /// 上次窗口的位置与大小（逻辑像素）；缺少时居中打开。
    pub window_x: Option<f32>,
    pub window_y: Option<f32>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub window_maximized: bool,
    /// GeoIP / GeoSite / MMDB 数据文件的下载地址与自动更新设置。
    pub geo_data: super::geo::GeoDataSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mixed_port: 7890,
            controller_port: 19090,
            secret: "myhomo".into(),
            allow_lan: false,
            mode: "rule".into(),
            log_level: "info".into(),
            ipv6: false,
            unified_delay: true,
            tcp_concurrent: true,
            find_process_mode: ProcessMatchMode::Strict,
            tun: false,
            tun_mtu: 9000,
            tun_strict_route: false,
            tun_route_address: String::new(),
            tun_bypass_private_route: false,
            tun_congestion_controller: TunCongestionController::Cubic,
            tun_disable_icmp_forwarding: false,
            interface_name_mode: InterfaceNameMode::Follow,
            interface_name: String::new(),
            tun_route_exclude_address: String::new(),
            tun_dns_hijack: "any:53".into(),
            tun_udp_timeout: 300,
            dns_override_keys: BTreeSet::new(),
            dns_enhanced_mode: DnsEnhancedMode::FakeIp,
            dns_nameserver: String::new(),
            dns_fallback: String::new(),
            dns_proxy_server_nameserver: String::new(),
            dns_fake_ip_range: "198.18.0.1/16".into(),
            dns_fake_ip_filter: String::new(),
            dns_default_nameserver: String::new(),
            dns_nameserver_policy: String::new(),
            dns_fake_ip_range6: String::new(),
            dns_fake_ip_filter_mode: DnsFakeIpFilterMode::Blacklist,
            dns_fake_ip_ttl: 1,
            dns_use_hosts: true,
            dns_use_system_hosts: true,
            dns_respect_rules: false,
            dns_prefer_h3: false,
            dns_cache_algorithm: DnsCacheAlgorithm::Lru,
            dns_cache_max_size: 4096,
            dns_ipv6_timeout: 100,
            dns_fallback_filter_geoip: false,
            dns_fallback_filter_geoip_code: String::new(),
            dns_fallback_filter_geosite: String::new(),
            dns_fallback_filter_ipcidr: String::new(),
            dns_fallback_filter_domain: String::new(),
            append_system_dns: false,
            hosts: String::new(),
            user_agent: String::new(),
            check_certificate: true,
            system_proxy: false,
            system_proxy_bypass: DEFAULT_PROXY_BYPASS.into(),
            test_url: DEFAULT_TEST_URL.into(),
            delay_timeout_ms: DEFAULT_DELAY_TIMEOUT_MS,
            dark: false,
            follow_system: false,
            pure_black: false,
            theme: 0,
            selected_profile: None,
            auto_start: true,
            auto_launch: false,
            silent_launch: false,
            close_to_tray: true,
            hotkeys_enabled: false,
            hotkey_bindings: default_hotkey_bindings(),
            traffic_statistics: true,
            traffic_only_proxy: false,
            check_updates_on_startup: true,
            last_update_check: 0,
            editor_line_wrap: true,
            editor_font_size: "standard".into(),
            rail_expanded: false,
            group_view: GroupView::List,
            group_sort: GroupSort::Default,
            hide_timeout: false,
            show_hidden_groups: false,
            log_regex: false,
            log_hide_regex: String::new(),
            log_hide_enabled: false,
            log_limit: 600,
            conns_hide_regex: String::new(),
            conns_hide_enabled: false,
            conns_refresh_ms: 1500,
            conns_sort: ConnsSort::Start,
            conns_sort_desc: true,
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            window_maximized: false,
            geo_data: super::geo::GeoDataSettings::default(),
        }
    }
}

/// 把某个 DNS 覆写项对应的设置恢复为默认值（添加或移除覆写项时）。
pub fn reset_dns_setting(settings: &mut Settings, key: DnsOverrideKey) {
    let defaults = Settings::default();
    match key {
        DnsOverrideKey::EnhancedMode => settings.dns_enhanced_mode = defaults.dns_enhanced_mode,
        DnsOverrideKey::FakeIpFilterMode => {
            settings.dns_fake_ip_filter_mode = defaults.dns_fake_ip_filter_mode
        }
        DnsOverrideKey::CacheAlgorithm => settings.dns_cache_algorithm = defaults.dns_cache_algorithm,
        DnsOverrideKey::UseHosts => settings.dns_use_hosts = defaults.dns_use_hosts,
        DnsOverrideKey::UseSystemHosts => {
            settings.dns_use_system_hosts = defaults.dns_use_system_hosts
        }
        DnsOverrideKey::RespectRules => settings.dns_respect_rules = defaults.dns_respect_rules,
        DnsOverrideKey::PreferH3 => settings.dns_prefer_h3 = defaults.dns_prefer_h3,
        DnsOverrideKey::FallbackFilterGeoip => {
            settings.dns_fallback_filter_geoip = defaults.dns_fallback_filter_geoip
        }
        DnsOverrideKey::Nameserver => settings.dns_nameserver = defaults.dns_nameserver.clone(),
        DnsOverrideKey::Fallback => settings.dns_fallback = defaults.dns_fallback.clone(),
        DnsOverrideKey::ProxyServerNameserver => {
            settings.dns_proxy_server_nameserver = defaults.dns_proxy_server_nameserver.clone()
        }
        DnsOverrideKey::FakeIpRange => settings.dns_fake_ip_range = defaults.dns_fake_ip_range.clone(),
        DnsOverrideKey::FakeIpRange6 => {
            settings.dns_fake_ip_range6 = defaults.dns_fake_ip_range6.clone()
        }
        DnsOverrideKey::FakeIpFilter => {
            settings.dns_fake_ip_filter = defaults.dns_fake_ip_filter.clone()
        }
        DnsOverrideKey::DefaultNameserver => {
            settings.dns_default_nameserver = defaults.dns_default_nameserver.clone()
        }
        DnsOverrideKey::NameserverPolicy => {
            settings.dns_nameserver_policy = defaults.dns_nameserver_policy.clone()
        }
        DnsOverrideKey::FakeIpTtl => settings.dns_fake_ip_ttl = defaults.dns_fake_ip_ttl,
        DnsOverrideKey::CacheMaxSize => settings.dns_cache_max_size = defaults.dns_cache_max_size,
        DnsOverrideKey::Ipv6Timeout => settings.dns_ipv6_timeout = defaults.dns_ipv6_timeout,
        DnsOverrideKey::FallbackFilterGeoipCode => {
            settings.dns_fallback_filter_geoip_code =
                defaults.dns_fallback_filter_geoip_code.clone()
        }
        DnsOverrideKey::FallbackFilterGeosite => {
            settings.dns_fallback_filter_geosite = defaults.dns_fallback_filter_geosite.clone()
        }
        DnsOverrideKey::FallbackFilterIpcidr => {
            settings.dns_fallback_filter_ipcidr = defaults.dns_fallback_filter_ipcidr.clone()
        }
        DnsOverrideKey::FallbackFilterDomain => {
            settings.dns_fallback_filter_domain = defaults.dns_fallback_filter_domain.clone()
        }
    }
}

/// 订阅的流量与到期信息，来自下载响应的 `subscription-userinfo` 头。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubscriptionTraffic {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    /// 到期 Unix 秒；0 表示未知。
    pub expire: i64,
}

impl SubscriptionTraffic {
    pub fn used(&self) -> u64 {
        self.upload.saturating_add(self.download)
    }

    pub fn remaining(&self) -> u64 {
        self.total.saturating_sub(self.used())
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.
        } else {
            (self.used() as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }

}

/// 解析 `subscription-userinfo` 头（`upload=..; download=..; total=..; expire=..`）。
/// 无法解析的字段保持为 0。
pub fn parse_subscription_userinfo(header: &str) -> SubscriptionTraffic {
    let mut traffic = SubscriptionTraffic::default();
    for part in header.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let Ok(value) = value.trim().parse::<i64>() else {
            continue;
        };
        match key.trim() {
            "upload" if value >= 0 => traffic.upload = value as u64,
            "download" if value >= 0 => traffic.download = value as u64,
            "total" if value >= 0 => traffic.total = value as u64,
            "expire" => traffic.expire = value,
            _ => {}
        }
    }
    traffic
}

/// 一个 http 代理提供者的流量（来自其订阅响应头）。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderTraffic {
    pub name: String,
    pub traffic: SubscriptionTraffic,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: ProfileKind,
    pub url: String,
    pub proxies: usize,
    #[serde(default)]
    pub proxy_providers: usize,
    #[serde(default)]
    pub rule_providers: usize,
    pub updated_at: u64,
    #[serde(default)]
    pub auto_update: bool,
    /// 自动更新间隔（小时），默认 24。
    #[serde(default = "default_auto_update_hours")]
    pub auto_update_interval_hours: u32,
    /// 最近一次下载捕获的流量与到期信息；本地配置恒为空。
    #[serde(default)]
    pub traffic: SubscriptionTraffic,
    /// 代理提供者流量快照，随订阅更新时同步并持久化。
    #[serde(default)]
    pub provider_traffic: Vec<ProviderTraffic>,
}

fn default_auto_update_hours() -> u32 {
    24
}

fn default_hotkey_bindings() -> Vec<HotkeyBinding> {
    super::hotkeys::default_bindings()
}

impl Profile {
    pub fn yaml_path(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("profiles").join(format!("{}.yaml", self.id))
    }

    pub fn is_local(&self) -> bool {
        self.kind == ProfileKind::Local
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.proxies > 0 {
            parts.push(format!("{} 个节点", self.proxies));
        }
        if self.proxy_providers > 0 {
            parts.push(format!("{} 个代理提供者", self.proxy_providers));
        }
        if self.rule_providers > 0 {
            parts.push(format!("{} 个规则提供者", self.rule_providers));
        }
        if parts.is_empty() {
            "没有节点".into()
        } else {
            parts.join(" · ")
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileStats {
    pub proxies: usize,
    pub proxy_providers: usize,
    pub rule_providers: usize,
}

impl ProfileStats {
    fn from_map(map: &Mapping) -> Self {
        let count = |key: &str| {
            map.get(key)
                .and_then(Value::as_mapping)
                .map(|items| items.len())
                .unwrap_or(0)
        };
        Self {
            proxies: map
                .get("proxies")
                .and_then(Value::as_sequence)
                .map(|items| items.len())
                .unwrap_or(0),
            proxy_providers: count("proxy-providers"),
            rule_providers: count("rule-providers"),
        }
    }
}

/// 解析一份订阅或本地配置：必须是顶层映射，并带有节点、代理提供者或代理组。
/// 返回统计与配置里可选的 `name`。
pub fn parse_profile_text(text: &str) -> Result<(ProfileStats, Option<String>), String> {
    let yaml: Value =
        yaml_serde::from_str(text).map_err(|e| format!("配置不是有效的 YAML：{e}"))?;
    let map = yaml
        .as_mapping()
        .ok_or("配置不是有效的 Concord 配置（顶层应为映射）")?;
    let stats = ProfileStats::from_map(map);
    let has_groups = map.get("proxy-groups").is_some();
    if stats.proxies == 0 && stats.proxy_providers == 0 && !has_groups {
        return Err("配置中没有 proxies 或 proxy-providers".into());
    }
    let name = map.get("name").and_then(Value::as_str).map(str::to_string);
    Ok((stats, name))
}

/// 统计一份已有配置，不要求它含有节点（编辑保存时使用）。
pub fn profile_stats(text: &str) -> Result<ProfileStats, String> {
    let yaml: Value =
        yaml_serde::from_str(text).map_err(|e| format!("配置不是有效的 YAML：{e}"))?;
    let map = yaml
        .as_mapping()
        .ok_or("配置不是有效的 Concord 配置（顶层应为映射）")?;
    Ok(ProfileStats::from_map(map))
}

fn new_profile_id() -> String {
    format!("p{:x}", now_millis())
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn deserialize_dns_override_keys<'de, D>(
    deserializer: D,
) -> Result<BTreeSet<DnsOverrideKey>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let values = Vec::<String>::deserialize(deserializer)?;
    Ok(values
        .iter()
        .filter_map(|text| DnsOverrideKey::parse(text))
        .collect())
}

/// 把旧版 `dns_override: bool` 迁移为逐项覆写集合，未知旧字段一律丢弃。
fn migrate_settings_json(value: &mut serde_json::Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    // 旧版每文件 auto_update 迁移为全局开关：任一文件关闭则全局关闭。
    if let Some(geo) = object.get_mut("geo_data").and_then(|v| v.as_object_mut())
        && !geo.contains_key("auto_update")
    {
        let all = ["geoip", "geosite", "mmdb"].iter().all(|kind| {
            geo.get(*kind)
                .and_then(|file| file.get("auto_update"))
                .and_then(|value| value.as_bool())
                .unwrap_or(true)
        });
        geo.insert("auto_update".into(), serde_json::Value::from(all));
    }
    let legacy = object.remove("dns_override");
    if object.contains_key("dns_override_keys") {
        return;
    }
    if legacy.and_then(|value| value.as_bool()).unwrap_or(false) {
        object.insert(
            "dns_override_keys".into(),
            serde_json::Value::Array(
                DnsOverrideKey::ALL
                    .iter()
                    .map(|key| serde_json::Value::from(key.as_str()))
                    .collect(),
            ),
        );
    }
}

pub fn load_settings(data_dir: &Path) -> Settings {
    let mut settings: Settings = fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|mut value| {
            migrate_settings_json(&mut value);
            serde_json::from_value(value).ok()
        })
        .unwrap_or_default();
    settings.hotkey_bindings = super::hotkeys::normalize_bindings(&settings.hotkey_bindings);
    settings.geo_data.normalize();
    settings
}

pub fn save_settings(data_dir: &Path, settings: &Settings) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(settings).map_err(|e| format!("序列化设置失败：{e}"))?;
    fs::write(data_dir.join("settings.json"), text).map_err(|e| format!("保存设置失败：{e}"))
}

pub fn load_profiles(data_dir: &Path) -> Vec<Profile> {
    fs::read_to_string(data_dir.join("profiles.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_profiles(data_dir: &Path, profiles: &[Profile]) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(profiles).map_err(|e| format!("序列化订阅列表失败：{e}"))?;
    fs::write(data_dir.join("profiles.json"), text).map_err(|e| format!("保存订阅列表失败：{e}"))
}

/// 本地备份文件：设置、订阅元数据与各配置的 YAML 原文。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile {
    pub version: u32,
    pub exported_at: u64,
    pub settings: Settings,
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub files: HashMap<String, String>,
}

/// 生成备份 JSON：包含 `settings`、订阅列表以及数据目录 `profiles/*.yaml` 的原文。
pub fn backup_json(
    data_dir: &Path,
    settings: &Settings,
    profiles: &[Profile],
) -> Result<String, String> {
    let mut files = HashMap::new();
    for profile in profiles {
        if let Ok(text) = fs::read_to_string(profile.yaml_path(data_dir)) {
            files.insert(profile.id.clone(), text);
        }
    }
    let backup = BackupFile {
        version: 1,
        exported_at: now_unix(),
        settings: settings.clone(),
        profiles: profiles.to_vec(),
        files,
    };
    serde_json::to_string_pretty(&backup).map_err(|e| format!("序列化备份失败：{e}"))
}

fn valid_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn validate_backup(backup: &BackupFile) -> Result<(), String> {
    if backup.version != 1 {
        return Err(format!("不支持的备份版本：{}", backup.version));
    }
    for profile in &backup.profiles {
        if !valid_profile_id(&profile.id) {
            return Err(format!("备份中包含无效的配置标识：{}", profile.id));
        }
    }
    for id in backup.files.keys() {
        if !valid_profile_id(id) {
            return Err(format!("备份中包含无效的配置标识：{id}"));
        }
    }
    Ok(())
}

/// 解析并校验备份 JSON；版本不支持或格式有误时返回原因。
pub fn parse_backup(text: &str) -> Result<BackupFile, String> {
    let mut value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("备份文件不是有效的 myhomo 备份：{e}"))?;
    if let Some(settings) = value.get_mut("settings") {
        migrate_settings_json(settings);
    }
    let backup: BackupFile = serde_json::from_value(value)
        .map_err(|e| format!("备份文件不是有效的 myhomo 备份：{e}"))?;
    validate_backup(&backup)?;
    Ok(backup)
}

/// 应用备份：写回设置、订阅列表与各配置 YAML 文件。旧的多余配置 YAML 不会被删除。
pub fn apply_backup(data_dir: &Path, backup: &BackupFile) -> Result<(), String> {
    validate_backup(backup)?;
    let dir = data_dir.join("profiles");
    fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    for (id, text) in &backup.files {
        fs::write(dir.join(format!("{id}.yaml")), text)
            .map_err(|e| format!("写入配置「{id}」失败：{e}"))?;
    }
    save_settings(data_dir, &backup.settings)?;
    save_profiles(data_dir, &backup.profiles)?;
    Ok(())
}

pub fn ago_text(ts: u64) -> String {
    let now = now_unix();
    if ts == 0 || ts > now {
        return "刚刚".into();
    }
    let delta = now - ts;
    if delta < 60 {
        "刚刚".into()
    } else if delta < 3600 {
        format!("{} 分钟前", delta / 60)
    } else if delta < 86_400 {
        format!("{} 小时前", delta / 3600)
    } else {
        format!("{} 天前", delta / 86_400)
    }
}

/// RFC 3339 时间（内核给出的 `2026-12-19T08:01:02Z`，可带小数秒与时区）转为 Unix 秒。
/// 无法解析，或时间早于 1970 年（如 Go 的零值时间）时返回 `None`。
pub fn rfc3339_to_unix(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let (year, month, day) = (digits(text, 0, 4)?, digits(text, 5, 7)?, digits(text, 8, 10)?);
    let (hour, minute, second) = (
        digits(text, 11, 13)?,
        digits(text, 14, 16)?,
        digits(text, 17, 19)?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut zone = &text[19..];
    if let Some(rest) = zone.strip_prefix('.') {
        let len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if len == 0 {
            return None;
        }
        zone = &rest[len..];
    }
    let offset = match zone.as_bytes() {
        [b'Z'] | [b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let sign = if *sign == b'+' { 1 } else { -1 };
            sign * (digits(zone, 1, 3)? * 3600 + digits(zone, 4, 6)? * 60)
        }
        _ => return None,
    };
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second - offset).ok()
}

fn digits(text: &str, from: usize, to: usize) -> Option<i64> {
    let part = text.get(from..to)?;
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// A throughput in bytes per second, as "1.2 MB/s".
pub fn format_speed(bytes_per_sec: f64) -> String {
    format!("{}/s", format_amount(bytes_per_sec))
}

/// An amount of bytes split into its figure and unit, for a figure set large
/// beside a small unit.
pub fn split_bytes(bytes: u64) -> (String, &'static str) {
    split_amount(bytes as f64)
}

/// A throughput split into its figure and unit ("MB/s").
pub fn split_speed(bytes_per_sec: f64) -> (String, String) {
    let (value, unit) = split_amount(bytes_per_sec);
    (value, format!("{unit}/s"))
}

const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

fn split_amount(bytes: f64) -> (String, &'static str) {
    let mut value = bytes;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < BYTE_UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if unit == 0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    (text, BYTE_UNITS[unit])
}

fn format_amount(bytes: f64) -> String {
    let (value, unit) = split_amount(bytes);
    format!("{value} {unit}")
}

fn http_client(settings: &Settings, timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    let user_agent = settings.user_agent.trim();
    let user_agent = if user_agent.is_empty() {
        "clash.meta"
    } else {
        user_agent
    };
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(user_agent)
        .danger_accept_invalid_certs(!settings.check_certificate)
        .build()
        .map_err(|e| format!("创建下载客户端失败：{e}"))
}

/// 配置文本中带 `url` 的代理提供者（http 型），按 YAML 中的顺序返回（名称、地址）。
pub fn provider_urls(text: &str) -> Vec<(String, String)> {
    let Ok(yaml) = yaml_serde::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(providers) = yaml
        .as_mapping()
        .and_then(|map| map.get("proxy-providers"))
        .and_then(Value::as_mapping)
    else {
        return Vec::new();
    };
    let mut urls = Vec::new();
    for (name, entry) in providers {
        let Some(name) = name.as_str() else { continue };
        let url = entry
            .as_mapping()
            .and_then(|entry| entry.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !url.is_empty() {
            urls.push((name.to_string(), url.to_string()));
        }
    }
    urls
}

/// 逐个拉取本地配置中 http 代理提供者的流量头。
/// 没有返回流量头、总量为零或请求失败的提供者不出现在结果中。
pub fn fetch_provider_traffic(
    data_dir: &Path,
    profile: &Profile,
    settings: &Settings,
) -> Vec<ProviderTraffic> {
    let text = fs::read_to_string(profile.yaml_path(data_dir)).unwrap_or_default();
    let urls = provider_urls(&text);
    if urls.is_empty() {
        return Vec::new();
    }
    let Ok(client) = http_client(settings, 10) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (name, url) in urls {
        let Ok(resp) = client.get(&url).send() else {
            continue;
        };
        let traffic = resp
            .headers()
            .get("subscription-userinfo")
            .and_then(|value| value.to_str().ok())
            .map(parse_subscription_userinfo)
            .unwrap_or_default();
        if traffic.total > 0 {
            rows.push(ProviderTraffic { name, traffic });
        }
    }
    rows
}

/// 把到期 Unix 秒格式化为本地日期，如「2027 年 3 月 15 日」。
pub fn expire_date_text(expire_unix: i64) -> String {
    format_local_date(expire_unix + tz_offset_seconds())
}

fn format_local_date(local_unix: i64) -> String {
    let (year, month, day) = super::usage::civil_from_days(local_unix.div_euclid(86_400));
    format!("{year} 年 {month} 月 {day} 日")
}

/// 当前时区相对 UTC 的偏移秒数（按此刻计算）。
fn tz_offset_seconds() -> i64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
        fn to_unix(time: &SYSTEMTIME) -> i64 {
            days_from_civil(time.wYear as i64, time.wMonth as u32, time.wDay as u32) * 86_400
                + time.wHour as i64 * 3_600
                + time.wMinute as i64 * 60
                + time.wSecond as i64
        }
        let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe {
            GetLocalTime(&mut local);
            GetSystemTime(&mut utc);
        }
        if local.wYear == 0 || utc.wYear == 0 {
            return 0;
        }
        return to_unix(&local) - to_unix(&utc);
    }
    #[cfg(target_os = "linux")]
    {
        fn to_unix(time: &libc::tm) -> i64 {
            days_from_civil(time.tm_year as i64 + 1900, (time.tm_mon + 1) as u32, time.tm_mday as u32)
                * 86_400
                + time.tm_hour as i64 * 3_600
                + time.tm_min as i64 * 60
                + time.tm_sec as i64
        }
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        let mut utc: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&now, &mut local) }.is_null()
            || unsafe { libc::gmtime_r(&now, &mut utc) }.is_null()
        {
            return 0;
        }
        return to_unix(&local) - to_unix(&utc);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        0
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 下载 Concord 可加载的 YAML 订阅并写入 `<data_dir>/profiles/<id>.yaml`。
/// `existing` 存在时沿用其 id 与显示名，用于“更新订阅”。
pub fn download_profile(
    data_dir: &Path,
    url: &str,
    existing: Option<&Profile>,
    settings: &Settings,
) -> Result<Profile, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("订阅链接为空".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("无效的订阅链接：{e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅链接必须使用 http 或 https".into());
    }
    let client = http_client(settings, 30)?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("下载订阅失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载订阅失败：HTTP {}", resp.status().as_u16()));
    }
    let traffic = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(parse_subscription_userinfo)
        .unwrap_or_default();
    let text = resp.text().map_err(|e| format!("读取订阅内容失败：{e}"))?;
    let (stats, yaml_name) = parse_profile_text(&text)?;
    let id = existing
        .map(|p| p.id.clone())
        .unwrap_or_else(new_profile_id);
    let name = existing
        .map(|p| p.name.clone())
        .or(yaml_name)
        .unwrap_or_else(|| {
            parsed
                .host_str()
                .map(str::to_string)
                .unwrap_or_else(|| "订阅".into())
        });
    let dir = data_dir.join("profiles");
    fs::create_dir_all(&dir).map_err(|e| format!("创建订阅目录失败：{e}"))?;
    fs::write(dir.join(format!("{id}.yaml")), &text)
        .map_err(|e| format!("保存订阅文件失败：{e}"))?;
    Ok(Profile {
        id,
        name,
        kind: ProfileKind::Remote,
        url: url.to_string(),
        proxies: stats.proxies,
        proxy_providers: stats.proxy_providers,
        rule_providers: stats.rule_providers,
        updated_at: now_unix(),
        auto_update: existing.is_some_and(|p| p.auto_update),
        auto_update_interval_hours: existing
            .map(|p| p.auto_update_interval_hours.max(1))
            .unwrap_or_else(default_auto_update_hours),
        traffic,
        provider_traffic: Vec::new(),
    })
}

/// 把本地 YAML 配置文件复制为 profile：名称取文件名，不带订阅链接。
pub fn import_local_profile(data_dir: &Path, source: &str) -> Result<Profile, String> {
    let source = source.trim().trim_matches('"');
    if source.is_empty() {
        return Err("请输入本地配置文件路径".into());
    }
    let path = Path::new(source);
    let meta = fs::metadata(path).map_err(|e| format!("无法读取本地配置文件：{e}"))?;
    if !meta.is_file() {
        return Err("所选的路径不是文件".into());
    }
    if meta.len() > 16 * 1024 * 1024 {
        return Err("本地配置文件过大（超过 16 MB）".into());
    }
    let text =
        fs::read_to_string(path).map_err(|e| format!("读取本地配置文件失败：{e}"))?;
    let (stats, _) = parse_profile_text(&text)?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::trim)
        .filter(|stem| !stem.is_empty())
        .unwrap_or("本地配置")
        .to_string();
    let id = new_profile_id();
    let dir = data_dir.join("profiles");
    fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    fs::write(dir.join(format!("{id}.yaml")), &text)
        .map_err(|e| format!("保存本地配置文件失败：{e}"))?;
    Ok(Profile {
        id,
        name,
        kind: ProfileKind::Local,
        url: String::new(),
        proxies: stats.proxies,
        proxy_providers: stats.proxy_providers,
        rule_providers: stats.rule_providers,
        updated_at: now_unix(),
        auto_update: false,
        auto_update_interval_hours: default_auto_update_hours(),
        traffic: SubscriptionTraffic::default(),
        provider_traffic: Vec::new(),
    })
}

/// 把编辑后的配置文本写回 profile，并更新它的统计与时间。
pub fn save_profile_text(data_dir: &Path, mut profile: Profile, text: &str) -> Result<Profile, String> {
    let stats = profile_stats(text)?;
    let dir = data_dir.join("profiles");
    fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    fs::write(profile.yaml_path(data_dir), text).map_err(|e| format!("保存配置失败：{e}"))?;
    profile.proxies = stats.proxies;
    profile.proxy_providers = stats.proxy_providers;
    profile.rule_providers = stats.rule_providers;
    profile.updated_at = now_unix();
    Ok(profile)
}

const DROP_KEYS: &[&str] = &[
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "mixed-port",
    "external-controller",
    "external-controller-tls",
    "external-controller-unix",
    "external-controller-pipe",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "external-doh-server",
    "secret",
    "allow-lan",
    "bind-address",
    "mode",
    "log-level",
    "ipv6",
    "tun",
    "profile",
    "listeners",
    "external-controller-cors",
    "tunnels",
    "ss-config",
    "vmess-config",
    "tuic-server",
    "iptables",
    "ntp",
];

fn set_dns_list(dns_map: &mut Mapping, key: &str, value: &str) {
    let items = split_list(value);
    if !items.is_empty() {
        dns_map.insert(
            key.into(),
            Value::Sequence(items.into_iter().map(Value::from).collect()),
        );
    }
}

/// 把选中的 DNS 覆写项合并进订阅原有的 `dns` 段，未选中的项保留订阅原值。
fn apply_dns_overrides(map: &mut Mapping, settings: &Settings) -> Result<(), String> {
    if settings.dns_override_keys.is_empty() {
        return Ok(());
    }
    let mut dns_map = map
        .get("dns")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    dns_map.insert("enable".into(), Value::from(true));
    let mut fallback_filter = dns_map
        .get("fallback-filter")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    let mut fallback_filter_touched = false;
    for key in &settings.dns_override_keys {
        match key {
            DnsOverrideKey::EnhancedMode => {
                dns_map.insert(
                    "enhanced-mode".into(),
                    Value::from(settings.dns_enhanced_mode.as_str()),
                );
            }
            DnsOverrideKey::FakeIpFilterMode => {
                dns_map.insert(
                    "fake-ip-filter-mode".into(),
                    Value::from(settings.dns_fake_ip_filter_mode.as_str()),
                );
            }
            DnsOverrideKey::CacheAlgorithm => {
                dns_map.insert(
                    "cache-algorithm".into(),
                    Value::from(settings.dns_cache_algorithm.as_str()),
                );
            }
            DnsOverrideKey::UseHosts => {
                dns_map.insert("use-hosts".into(), Value::from(settings.dns_use_hosts));
            }
            DnsOverrideKey::UseSystemHosts => {
                dns_map.insert(
                    "use-system-hosts".into(),
                    Value::from(settings.dns_use_system_hosts),
                );
            }
            DnsOverrideKey::RespectRules => {
                dns_map.insert(
                    "respect-rules".into(),
                    Value::from(settings.dns_respect_rules),
                );
            }
            DnsOverrideKey::PreferH3 => {
                dns_map.insert("prefer-h3".into(), Value::from(settings.dns_prefer_h3));
            }
            DnsOverrideKey::FallbackFilterGeoip => {
                fallback_filter.insert(
                    "geoip".into(),
                    Value::from(settings.dns_fallback_filter_geoip),
                );
                fallback_filter_touched = true;
            }
            DnsOverrideKey::Nameserver => {
                set_dns_list(&mut dns_map, "nameserver", &settings.dns_nameserver);
            }
            DnsOverrideKey::Fallback => {
                set_dns_list(&mut dns_map, "fallback", &settings.dns_fallback);
            }
            DnsOverrideKey::ProxyServerNameserver => {
                set_dns_list(
                    &mut dns_map,
                    "proxy-server-nameserver",
                    &settings.dns_proxy_server_nameserver,
                );
            }
            DnsOverrideKey::FakeIpRange => {
                let range = settings.dns_fake_ip_range.trim();
                if !range.is_empty() {
                    dns_map.insert("fake-ip-range".into(), Value::from(range));
                }
            }
            DnsOverrideKey::FakeIpRange6 => {
                let range6 = settings.dns_fake_ip_range6.trim();
                if !range6.is_empty() {
                    dns_map.insert("fake-ip-range6".into(), Value::from(range6));
                }
            }
            DnsOverrideKey::FakeIpFilter => {
                set_dns_list(&mut dns_map, "fake-ip-filter", &settings.dns_fake_ip_filter);
            }
            DnsOverrideKey::DefaultNameserver => {
                set_dns_list(
                    &mut dns_map,
                    "default-nameserver",
                    &settings.dns_default_nameserver,
                );
            }
            DnsOverrideKey::NameserverPolicy => {
                let policy = parse_policy_entries(&settings.dns_nameserver_policy)
                    .map_err(|e| format!("nameserver-policy 格式错误：{e}"))?;
                if !policy.is_empty() {
                    let mut policy_map = Mapping::new();
                    for (domain, server) in policy {
                        policy_map.insert(domain.into(), Value::from(server));
                    }
                    dns_map.insert("nameserver-policy".into(), Value::Mapping(policy_map));
                }
            }
            DnsOverrideKey::FakeIpTtl => {
                dns_map.insert("fake-ip-ttl".into(), Value::from(settings.dns_fake_ip_ttl));
            }
            DnsOverrideKey::CacheMaxSize => {
                dns_map.insert(
                    "cache-max-size".into(),
                    Value::from(settings.dns_cache_max_size),
                );
            }
            DnsOverrideKey::Ipv6Timeout => {
                dns_map.insert(
                    "ipv6-timeout".into(),
                    Value::from(settings.dns_ipv6_timeout),
                );
            }
            DnsOverrideKey::FallbackFilterGeoipCode => {
                let code = settings.dns_fallback_filter_geoip_code.trim();
                if !code.is_empty() {
                    fallback_filter.insert("geoip-code".into(), Value::from(code));
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterGeosite => {
                let items = split_list(&settings.dns_fallback_filter_geosite);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "geosite".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterIpcidr => {
                let items = split_list(&settings.dns_fallback_filter_ipcidr);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "ipcidr".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterDomain => {
                let items = split_list(&settings.dns_fallback_filter_domain);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "domain".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
        }
    }
    if fallback_filter_touched {
        dns_map.insert("fallback-filter".into(), Value::Mapping(fallback_filter));
    }
    map.insert("dns".into(), Value::Mapping(dns_map));
    Ok(())
}

/// 将订阅 YAML 与应用的端口、控制接口、模式等设置合并生成 Concord 运行配置。
/// 订阅自带的 port/external-controller 等键会被移除，防止额外暴露监听端口。
pub fn write_runtime_config(
    data_dir: &Path,
    settings: &Settings,
    profile: Option<&Profile>,
) -> Result<PathBuf, String> {
    let mut map = Mapping::new();
    if let Some(profile) = profile {
        let path = profile.yaml_path(data_dir);
        let text = fs::read_to_string(&path).map_err(|e| format!("读取订阅文件失败：{e}"))?;
        match yaml_serde::from_str::<Value>(&text) {
            Ok(Value::Mapping(existing)) => map = existing,
            Ok(_) => {}
            Err(e) => return Err(format!("订阅配置不是有效的 YAML：{e}")),
        }
    }
    map.retain(|k, _| !matches!(k.as_str(), Some(key) if DROP_KEYS.contains(&key)));

    let mode = match settings.mode.as_str() {
        "global" | "direct" => settings.mode.as_str(),
        _ => "rule",
    };
    map.insert("mixed-port".into(), Value::from(settings.mixed_port));
    map.insert("allow-lan".into(), Value::from(settings.allow_lan));
    map.insert(
        "bind-address".into(),
        Value::from(if settings.allow_lan { "*" } else { "127.0.0.1" }),
    );
    map.insert("mode".into(), Value::from(mode));
    let user_agent = settings.user_agent.trim();
    if !user_agent.is_empty() {
        map.insert("global-ua".into(), Value::from(user_agent));
    }
    match settings.interface_name_mode {
        InterfaceNameMode::Clear => {
            map.insert("interface-name".into(), Value::from(""));
        }
        InterfaceNameMode::Follow => {}
        InterfaceNameMode::Custom => {
            let name = settings.interface_name.trim();
            map.insert("interface-name".into(), Value::from(name));
        }
    }
    map.insert("log-level".into(), Value::from(settings.log_level.as_str()));
    map.insert("ipv6".into(), Value::from(settings.ipv6));
    map.insert(
        "external-controller".into(),
        Value::from(format!("127.0.0.1:{}", settings.controller_port)),
    );
    map.insert("secret".into(), Value::from(settings.secret.as_str()));
    map.insert("unified-delay".into(), Value::from(settings.unified_delay));
    map.insert("tcp-concurrent".into(), Value::from(settings.tcp_concurrent));
    map.insert(
        "find-process-mode".into(),
        Value::from(settings.find_process_mode.as_str()),
    );

    let mut profile_map = map
        .get("profile")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    profile_map.insert("store-selected".into(), Value::from(true));
    profile_map.insert("store-fake-ip".into(), Value::from(true));
    map.insert("profile".into(), Value::Mapping(profile_map));

    // 地理数据由应用统一下载（见 backend::geo），内核只读本地文件；
    // geox-url 仍下发用户地址，文件缺失时内核回退下载也走同一地址。
    let mut geox_url = Mapping::new();
    for kind in super::geo::GeoKind::ALL {
        geox_url.insert(
            kind.as_str().into(),
            Value::from(settings.geo_data.get(kind).url_or_default(kind)),
        );
    }
    map.insert("geox-url".into(), Value::Mapping(geox_url));
    map.insert("geo-auto-update".into(), Value::from(false));

    apply_dns_overrides(&mut map, settings)?;

    let mut tun_map = Mapping::new();
    tun_map.insert("enable".into(), Value::from(settings.tun));
    if settings.tun {
        tun_map.insert("auto-route".into(), Value::from(true));
        tun_map.insert("auto-detect-interface".into(), Value::from(true));
        let hijack = split_list(&settings.tun_dns_hijack);
        let hijack = if hijack.is_empty() {
            vec!["any:53".to_string()]
        } else {
            hijack
        };
        tun_map.insert(
            "dns-hijack".into(),
            Value::Sequence(hijack.into_iter().map(Value::from).collect()),
        );
        tun_map.insert("mtu".into(), Value::from(settings.tun_mtu.clamp(1280, 65535)));
        tun_map.insert("strict-route".into(), Value::from(settings.tun_strict_route));
        tun_map.insert(
            "udp-timeout".into(),
            Value::from(settings.tun_udp_timeout.clamp(1, 86_400)),
        );
        let route = split_list(&settings.tun_route_address);
        if !route.is_empty() {
            tun_map.insert(
                "route-address".into(),
                Value::Sequence(route.into_iter().map(Value::from).collect()),
            );
        }
        let mut exclude = split_list(&settings.tun_route_exclude_address);
        if settings.tun_bypass_private_route {
            for cidr in PRIVATE_ROUTE_ADDRESSES {
                if !exclude.iter().any(|item| item == cidr) {
                    exclude.push(cidr.to_string());
                }
            }
        }
        if !exclude.is_empty() {
            tun_map.insert(
                "route-exclude-address".into(),
                Value::Sequence(exclude.into_iter().map(Value::from).collect()),
            );
        }
        if settings.tun_congestion_controller != TunCongestionController::Cubic {
            tun_map.insert(
                "congestion-controller".into(),
                Value::from(settings.tun_congestion_controller.as_str()),
            );
        }
        if settings.tun_disable_icmp_forwarding {
            tun_map.insert("disable-icmp-forwarding".into(), Value::from(true));
        }
        // Concord 的 TUN 不提供 gvisor/mips 选择，固定使用 sing-tun；开启 TUN 时
        // 若订阅没有可用 DNS，则补一份 fake-ip 基线，避免系统 DNS 查询落到本地失败。
        let mut dns_map = map
            .get("dns")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        dns_map.insert("enable".into(), Value::from(true));
        if !dns_map.contains_key("enhanced-mode") {
            dns_map.insert("enhanced-mode".into(), Value::from("fake-ip"));
        }
        if !dns_map.contains_key("fake-ip-range") {
            dns_map.insert("fake-ip-range".into(), Value::from("198.18.0.1/16"));
        }
        if !dns_map.contains_key("nameserver") {
            dns_map.insert(
                "nameserver".into(),
                Value::Sequence(vec![
                    Value::from("223.5.5.5"),
                    Value::from("119.29.29.29"),
                ]),
            );
        }
        map.insert("dns".into(), Value::Mapping(dns_map));
    }
    map.insert("tun".into(), Value::Mapping(tun_map));

    if settings.append_system_dns {
        let mut dns_map = map
            .get("dns")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        if dns_map.get("enable").and_then(Value::as_bool) == Some(true) {
            let mut nameservers = dns_map
                .get("nameserver")
                .and_then(Value::as_sequence)
                .cloned()
                .unwrap_or_default();
            if !nameservers
                .iter()
                .any(|item| item.as_str() == Some("system://"))
            {
                nameservers.push(Value::from("system://"));
            }
            dns_map.insert("nameserver".into(), Value::Sequence(nameservers));
            map.insert("dns".into(), Value::Mapping(dns_map));
        }
    }

    let hosts = parse_hosts_entries(&settings.hosts)
        .map_err(|e| format!("Hosts 格式错误：{e}"))?;
    if !hosts.is_empty() {
        let mut hosts_map = map
            .get("hosts")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        for (domain, address) in hosts {
            hosts_map.insert(domain.into(), Value::from(address));
        }
        map.insert("hosts".into(), Value::Mapping(hosts_map));
    }

    let has_rules = map
        .get("rules")
        .and_then(Value::as_sequence)
        .map(|rules| !rules.is_empty())
        .unwrap_or(false);
    if !has_rules {
        map.insert(
            "rules".into(),
            Value::Sequence(vec![Value::from("MATCH,DIRECT")]),
        );
    }

    let yaml = yaml_serde::to_string(&Value::Mapping(map))
        .map_err(|e| format!("序列化运行配置失败：{e}"))?;
    let text = format!("# 由 myhomo 自动生成，修改会在下次生成时被覆盖。\n{yaml}");
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let path = data_dir.join("runtime.yaml");
    fs::write(&path, text).map_err(|e| format!("写入运行配置失败：{e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    const SAMPLE: &str = r#"
proxies:
  - name: "香港 01"
    type: ss
    server: 127.0.0.1
    port: 1234
    cipher: aes-128-gcm
    password: test
proxy-providers:
  remote:
    type: http
    url: "https://example.com/providers/remote.yaml"
    interval: 3600
    path: ./providers/remote.yaml
  local:
    type: file
    path: ./providers/local.yaml
rule-providers:
  ads:
    type: file
    behavior: classical
    format: text
    path: ./providers/ads.txt
proxy-groups:
  - name: PROXY
    type: select
    proxies: ["香港 01"]
rules:
  - MATCH,PROXY
"#;

    #[test]
    fn profile_stats_count_nodes_and_providers() {
        let (stats, _) = parse_profile_text(SAMPLE).expect("sample parses");
        assert_eq!(
            stats,
            ProfileStats {
                proxies: 1,
                proxy_providers: 2,
                rule_providers: 1,
            }
        );
        assert_eq!(profile_stats(SAMPLE).unwrap(), stats);
    }

    #[test]
    fn profile_text_without_sources_is_rejected() {
        assert!(parse_profile_text("rules:
  - MATCH,DIRECT
").is_err());
        assert!(parse_profile_text("not yaml: [").is_err());
        assert_eq!(profile_stats("rules: [MATCH,DIRECT]").unwrap(), ProfileStats::default());
    }

    #[test]
    fn old_profile_records_load_as_remote() {
        let profile: Profile = serde_json::from_str(
            r#"{"id":"p1","name":"旧订阅","url":"https://example.com/sub","proxies":3,"updated_at":10}"#,
        )
        .expect("old record parses");
        assert!(!profile.is_local());
        assert_eq!(profile.proxy_providers, 0);
        assert_eq!(profile.rule_providers, 0);
        assert_eq!(profile.summary(), "3 个节点");
        assert!(!profile.auto_update);
        assert_eq!(profile.auto_update_interval_hours, 24);
    }

    #[test]
    fn old_settings_get_update_check_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"mixed_port":7891}"#).unwrap();
        assert_eq!(settings.mixed_port, 7891);
        assert!(settings.check_updates_on_startup);
        assert_eq!(settings.last_update_check, 0);
    }

    #[test]
    fn old_settings_get_geo_data_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"mixed_port":7891}"#).unwrap();
        for kind in super::super::geo::GeoKind::ALL {
            assert_eq!(settings.geo_data.get(kind).url, kind.default_url());
        }
        assert!(settings.geo_data.auto_update);
        assert_eq!(settings.geo_data.interval_hours, 24);
    }

    #[test]
    fn per_file_auto_update_migrates_to_global_switch() {
        let data = std::env::temp_dir().join(format!("myhomo-geo-migrate-{}", now_millis()));
        fs::create_dir_all(&data).unwrap();
        fs::write(
            data.join("settings.json"),
            r#"{"geo_data":{"geoip":{"url":"https://example.com/g.dat","auto_update":true},"geosite":{"url":"https://example.com/s.dat","auto_update":false},"mmdb":{"url":"https://example.com/c.mmdb","auto_update":true},"interval_hours":12}}"#,
        )
        .unwrap();
        let settings = load_settings(&data);
        assert!(!settings.geo_data.auto_update);
        assert_eq!(settings.geo_data.geoip.url, "https://example.com/g.dat");
        assert_eq!(settings.geo_data.interval_hours, 12);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn runtime_config_carries_geox_url_and_disables_kernel_auto_update() {
        let data = std::env::temp_dir().join(format!("myhomo-geox-test-{}", now_millis()));
        fs::create_dir_all(&data).unwrap();
        let mut settings = Settings::default();
        settings.geo_data.geoip.url = "https://example.com/my-geoip.dat".into();
        settings.geo_data.auto_update = false;
        let path = write_runtime_config(&data, &settings, None).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("geox-url:"), "{text}");
        assert!(text.contains("https://example.com/my-geoip.dat"), "{text}");
        assert!(text.contains("geoip.metadb"), "{text}");
        assert!(text.contains("geo-auto-update: false"), "{text}");
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn process_match_mode_reads_values_and_legacy_boolean() {
        for (input, expected) in [
            (r#"{"find_process_mode":"strict"}"#, ProcessMatchMode::Strict),
            (r#"{"find_process_mode":"always"}"#, ProcessMatchMode::Always),
            (r#"{"find_process_mode":"off"}"#, ProcessMatchMode::Off),
            (r#"{"find_process_mode_always":true}"#, ProcessMatchMode::Always),
            (r#"{"find_process_mode_always":false}"#, ProcessMatchMode::Strict),
        ] {
            let settings: Settings = serde_json::from_str(input).unwrap();
            assert_eq!(settings.find_process_mode, expected, "{input}");
        }
    }

    #[test]
    fn split_list_handles_mixed_separators() {
        assert_eq!(
            split_list("223.5.5.5\n119.29.29.29, https://doh.pub/dns-query;"),
            vec![
                "223.5.5.5".to_string(),
                "119.29.29.29".to_string(),
                "https://doh.pub/dns-query".to_string()
            ]
        );
        assert!(split_list("  \n , ; ").is_empty());
        assert_eq!(editor_font_size_px("large"), 15.);
        assert_eq!(editor_font_size_px("unknown"), 13.);
    }

    #[test]
    fn runtime_config_applies_advanced_settings() {
        let data = std::env::temp_dir().join(format!("myhomo-runtime-test-{}", now_millis()));
        fs::create_dir_all(&data).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "测试".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::create_dir_all(data.join("profiles")).unwrap();
        fs::write(profile.yaml_path(&data), "proxies: []\n").unwrap();

        let mut settings = Settings {
            tun: true,
            tun_mtu: 8500,
            tun_strict_route: true,
            tun_route_exclude_address: "10.0.0.0/8, 192.168.0.0/16".into(),
            tun_dns_hijack: "any:53, tcp://any:53".into(),
            tun_udp_timeout: 120,
            dns_override_keys: DnsOverrideKey::ALL.into_iter().collect(),
            dns_enhanced_mode: DnsEnhancedMode::RedirHost,
            dns_nameserver: "https://doh.pub/dns-query\n223.5.5.5".into(),
            dns_fallback: "8.8.8.8".into(),
            dns_proxy_server_nameserver: "1.1.1.1".into(),
            dns_fake_ip_range: "198.19.0.1/16".into(),
            dns_fake_ip_filter: "*.local\nlocalhost".into(),
            unified_delay: false,
            tcp_concurrent: false,
            find_process_mode: ProcessMatchMode::Always,
            ..Default::default()
        };
        settings.secret = "s3cret".into();
        let path = write_runtime_config(&data, &settings, Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let map = value.as_mapping().unwrap();
        assert_eq!(map.get("secret").and_then(Value::as_str), Some("s3cret"));
        assert_eq!(map.get("unified-delay").and_then(Value::as_bool), Some(false));
        assert_eq!(map.get("tcp-concurrent").and_then(Value::as_bool), Some(false));
        assert_eq!(
            map.get("find-process-mode").and_then(Value::as_str),
            Some("always")
        );
        let tun = map.get("tun").and_then(Value::as_mapping).unwrap();
        assert_eq!(tun.get("enable").and_then(Value::as_bool), Some(true));
        assert_eq!(tun.get("mtu").and_then(Value::as_i64), Some(8500));
        assert_eq!(tun.get("strict-route").and_then(Value::as_bool), Some(true));
        assert_eq!(tun.get("udp-timeout").and_then(Value::as_i64), Some(120));
        let hijack = tun
            .get("dns-hijack")
            .and_then(Value::as_sequence)
            .unwrap();
        assert_eq!(hijack.len(), 2);
        assert_eq!(hijack[1].as_str(), Some("tcp://any:53"));
        let exclude = tun
            .get("route-exclude-address")
            .and_then(Value::as_sequence)
            .unwrap();
        assert_eq!(exclude.len(), 2);
        let dns = map.get("dns").and_then(Value::as_mapping).unwrap();
        assert_eq!(dns.get("enable").and_then(Value::as_bool), Some(true));
        assert_eq!(
            dns.get("enhanced-mode").and_then(Value::as_str),
            Some("redir-host")
        );
        assert_eq!(
            dns.get("fake-ip-range").and_then(Value::as_str),
            Some("198.19.0.1/16")
        );
        let nameservers = dns.get("nameserver").and_then(Value::as_sequence).unwrap();
        assert_eq!(nameservers.len(), 2);
        assert_eq!(nameservers[0].as_str(), Some("https://doh.pub/dns-query"));
        assert_eq!(dns.get("fallback").and_then(Value::as_sequence).unwrap().len(), 1);
        assert_eq!(
            dns.get("proxy-server-nameserver")
                .and_then(Value::as_sequence)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(dns.get("fake-ip-filter").and_then(Value::as_sequence).unwrap().len(), 2);

        let defaults = Settings::default();
        write_runtime_config(&data, &defaults, Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let map = value.as_mapping().unwrap();
        assert_eq!(map.get("unified-delay").and_then(Value::as_bool), Some(true));
        assert_eq!(map.get("tcp-concurrent").and_then(Value::as_bool), Some(true));
        assert_eq!(
            map.get("find-process-mode").and_then(Value::as_str),
            Some("strict")
        );
        let tun = map.get("tun").and_then(Value::as_mapping).unwrap();
        assert_eq!(tun.get("enable").and_then(Value::as_bool), Some(false));
        assert!(tun.get("mtu").is_none());

        let _ = fs::remove_file(profile.yaml_path(&data));
        let _ = fs::remove_dir(data.join("profiles"));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn runtime_config_applies_extended_settings() {
        let data = std::env::temp_dir().join(format!("myhomo-runtime-ext-{}", now_millis()));
        fs::create_dir_all(&data).unwrap();
        let settings = Settings {
            tun: true,
            tun_route_address: "0.0.0.0/0".into(),
            tun_bypass_private_route: true,
            tun_congestion_controller: TunCongestionController::Reno,
            tun_disable_icmp_forwarding: true,
            interface_name_mode: InterfaceNameMode::Custom,
            interface_name: "myhomo0".into(),
            dns_override_keys: DnsOverrideKey::ALL.into_iter().collect(),
            dns_default_nameserver: "223.5.5.5".into(),
            dns_nameserver_policy: "example.com=1.1.1.1".into(),
            dns_fake_ip_filter_mode: DnsFakeIpFilterMode::Whitelist,
            dns_fake_ip_ttl: 120,
            dns_use_hosts: false,
            dns_cache_algorithm: DnsCacheAlgorithm::Arc,
            dns_cache_max_size: 2048,
            dns_ipv6_timeout: 250,
            dns_fallback_filter_geoip: true,
            dns_fallback_filter_geoip_code: "CN".into(),
            dns_fallback_filter_ipcidr: "10.0.0.0/8".into(),
            append_system_dns: true,
            hosts: "example.com=1.2.3.4".into(),
            user_agent: "myhomo-test".into(),
            ..Default::default()
        };
        let path = write_runtime_config(&data, &settings, None).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let map = value.as_mapping().unwrap();
        assert_eq!(map.get("global-ua").and_then(Value::as_str), Some("myhomo-test"));
        assert_eq!(map.get("interface-name").and_then(Value::as_str), Some("myhomo0"));
        assert_eq!(
            map.get("hosts")
                .and_then(Value::as_mapping)
                .and_then(|hosts| hosts.get("example.com"))
                .and_then(Value::as_str),
            Some("1.2.3.4")
        );

        let tun = map.get("tun").and_then(Value::as_mapping).unwrap();
        assert_eq!(
            tun.get("congestion-controller").and_then(Value::as_str),
            Some("reno")
        );
        assert_eq!(
            tun.get("disable-icmp-forwarding").and_then(Value::as_bool),
            Some(true)
        );
        let route = tun.get("route-address").and_then(Value::as_sequence).unwrap();
        assert_eq!(route[0].as_str(), Some("0.0.0.0/0"));
        let exclude = tun
            .get("route-exclude-address")
            .and_then(Value::as_sequence)
            .unwrap();
        assert!(exclude.iter().any(|item| item.as_str() == Some("10.0.0.0/8")));

        let dns = map.get("dns").and_then(Value::as_mapping).unwrap();
        let nameservers = dns.get("nameserver").and_then(Value::as_sequence).unwrap();
        assert_eq!(nameservers.last().and_then(Value::as_str), Some("system://"));
        assert_eq!(
            dns.get("fake-ip-filter-mode").and_then(Value::as_str),
            Some("whitelist")
        );
        assert_eq!(dns.get("use-hosts").and_then(Value::as_bool), Some(false));
        assert_eq!(dns.get("cache-algorithm").and_then(Value::as_str), Some("arc"));
        assert_eq!(dns.get("fake-ip-ttl").and_then(Value::as_i64), Some(120));
        assert_eq!(dns.get("cache-max-size").and_then(Value::as_i64), Some(2048));
        assert_eq!(dns.get("ipv6-timeout").and_then(Value::as_i64), Some(250));
        assert_eq!(
            dns.get("nameserver-policy")
                .and_then(Value::as_mapping)
                .and_then(|policy| policy.get("example.com"))
                .and_then(Value::as_str),
            Some("1.1.1.1")
        );
        let fallback = dns.get("fallback-filter").and_then(Value::as_mapping).unwrap();
        assert_eq!(fallback.get("geoip").and_then(Value::as_bool), Some(true));
        assert_eq!(fallback.get("geoip-code").and_then(Value::as_str), Some("CN"));

        let mut invalid = settings.clone();
        invalid.hosts = "not-a-host-entry".into();
        assert!(write_runtime_config(&data, &invalid, None).is_err());

        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn backup_roundtrip_and_rejects_unsafe_ids() {
        let source = std::env::temp_dir().join(format!("myhomo-backup-src-{}", now_millis()));
        let target = std::env::temp_dir().join(format!("myhomo-backup-dst-{}", now_millis()));
        fs::create_dir_all(source.join("profiles")).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "备份测试".into(),
            kind: ProfileKind::Remote,
            url: "https://example.invalid/sub".into(),
            proxies: 1,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 123,
            auto_update: true,
            auto_update_interval_hours: 6,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::write(profile.yaml_path(&source), SAMPLE).unwrap();
        let mut settings = Settings::default();
        settings.secret = "backup-secret".into();
        settings.pure_black = true;
        let json = backup_json(&source, &settings, &[profile.clone()]).unwrap();
        let parsed = parse_backup(&json).unwrap();
        assert_eq!(parsed.files.len(), 1);
        assert_eq!(parsed.profiles[0].auto_update_interval_hours, 6);
        apply_backup(&target, &parsed).unwrap();
        assert_eq!(load_settings(&target).secret, "backup-secret");
        assert!(load_settings(&target).pure_black);
        assert_eq!(load_profiles(&target).len(), 1);
        assert_eq!(
            fs::read_to_string(target.join("profiles").join("p1.yaml")).unwrap(),
            SAMPLE
        );

        let mut unsafe_profile = parsed.clone();
        unsafe_profile.profiles[0].id = "../evil".into();
        assert!(apply_backup(&target, &unsafe_profile).is_err());
        let mut unsafe_file = parsed.clone();
        unsafe_file.files.insert("../evil".into(), "x".into());
        assert!(serde_json::from_str::<BackupFile>(&serde_json::to_string(&unsafe_file).unwrap())
            .map(|backup| parse_backup(&serde_json::to_string(&backup).unwrap()).is_err())
            .unwrap());
        let mut wrong_version = parsed.clone();
        wrong_version.version = 2;
        assert!(parse_backup(&serde_json::to_string(&wrong_version).unwrap()).is_err());

        let _ = fs::remove_file(target.join("profiles").join("p1.yaml"));
        let _ = fs::remove_file(target.join("settings.json"));
        let _ = fs::remove_file(target.join("profiles.json"));
        let _ = fs::remove_dir(target.join("profiles"));
        let _ = fs::remove_dir(&target);
        let _ = fs::remove_file(profile.yaml_path(&source));
        let _ = fs::remove_dir(source.join("profiles"));
        let _ = fs::remove_dir(&source);
    }

    #[test]
    fn summary_names_providers_when_present() {
        let profile = Profile {
            id: "p1".into(),
            name: "配置".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 2,
            rule_providers: 1,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        assert!(profile.is_local());
        assert_eq!(profile.summary(), "2 个代理提供者 · 1 个规则提供者");
    }

    #[test]
    fn local_profile_accepts_only_existing_yaml_files() {
        let data = std::env::temp_dir().join(format!("myhomo-config-test-{}", now_millis()));
        let source_dir = data.join("source");
        fs::create_dir_all(&source_dir).unwrap();
        let source = source_dir.join("本地测试.yaml");
        fs::write(&source, SAMPLE).unwrap();
        let profile = import_local_profile(&data, &source.to_string_lossy()).unwrap();
        assert!(profile.is_local());
        assert_eq!(profile.name, "本地测试");
        assert_eq!(profile.proxies, 1);
        assert_eq!(profile.proxy_providers, 2);
        assert_eq!(profile.rule_providers, 1);
        assert_eq!(
            fs::read_to_string(profile.yaml_path(&data)).unwrap(),
            SAMPLE
        );
        let edited = SAMPLE.replace("香港 01", "香港 02").replace("  - MATCH,PROXY", "  - MATCH,DIRECT");
        let saved = save_profile_text(&data, profile.clone(), &edited).unwrap();
        assert_eq!(saved.proxies, 1);
        assert_eq!(fs::read_to_string(profile.yaml_path(&data)).unwrap(), edited);
        assert!(import_local_profile(&data, "  ").is_err());
        assert!(import_local_profile(&data, &source_dir.to_string_lossy()).is_err());

        let _ = fs::remove_file(profile.yaml_path(&data));
        let _ = fs::remove_dir(data.join("profiles"));
        let _ = fs::remove_file(&source);
        let _ = fs::remove_dir(&source_dir);
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn dns_overrides_apply_only_picked_keys() {
        let data = std::env::temp_dir().join(format!("myhomo-dns-picked-{}", now_millis()));
        fs::create_dir_all(data.join("profiles")).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "测试".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::write(
            profile.yaml_path(&data),
            "dns:\n  nameserver:\n    - 9.9.9.9\n  use-hosts: false\n  fake-ip-range: 198.20.0.1/16\n  fallback-filter:\n    geoip: true\n    geoip-code: JP\nproxies: []\n",
        )
        .unwrap();
        let settings = Settings {
            dns_override_keys: [DnsOverrideKey::Nameserver, DnsOverrideKey::UseHosts]
                .into_iter()
                .collect(),
            dns_nameserver: "1.1.1.1".into(),
            dns_use_hosts: true,
            dns_fake_ip_range: "198.19.0.1/16".into(),
            dns_fallback_filter_geoip_code: "CN".into(),
            dns_cache_max_size: 2048,
            dns_nameserver_policy: "not-a-policy".into(),
            ..Default::default()
        };
        let path = write_runtime_config(&data, &settings, Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let dns = value
            .as_mapping()
            .unwrap()
            .get("dns")
            .and_then(Value::as_mapping)
            .unwrap();
        assert_eq!(dns.get("enable").and_then(Value::as_bool), Some(true));
        let nameservers = dns.get("nameserver").and_then(Value::as_sequence).unwrap();
        assert_eq!(nameservers.len(), 1);
        assert_eq!(nameservers[0].as_str(), Some("1.1.1.1"));
        assert_eq!(dns.get("use-hosts").and_then(Value::as_bool), Some(true));
        assert_eq!(
            dns.get("fake-ip-range").and_then(Value::as_str),
            Some("198.20.0.1/16")
        );
        let filter = dns
            .get("fallback-filter")
            .and_then(Value::as_mapping)
            .unwrap();
        assert_eq!(filter.get("geoip").and_then(Value::as_bool), Some(true));
        assert_eq!(filter.get("geoip-code").and_then(Value::as_str), Some("JP"));
        assert!(dns.get("cache-max-size").is_none());
        assert!(dns.get("nameserver-policy").is_none());

        let _ = fs::remove_file(profile.yaml_path(&data));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(data.join("profiles"));
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn empty_dns_override_keys_leave_subscription_dns_untouched() {
        let data = std::env::temp_dir().join(format!("myhomo-dns-empty-{}", now_millis()));
        fs::create_dir_all(data.join("profiles")).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "测试".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::write(
            profile.yaml_path(&data),
            "dns:\n  nameserver:\n    - 9.9.9.9\n  use-hosts: false\nproxies: []\n",
        )
        .unwrap();
        let settings = Settings {
            dns_nameserver: "1.1.1.1".into(),
            dns_use_hosts: true,
            ..Default::default()
        };
        let path = write_runtime_config(&data, &settings, Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let dns = value
            .as_mapping()
            .unwrap()
            .get("dns")
            .and_then(Value::as_mapping)
            .unwrap();
        let nameservers = dns.get("nameserver").and_then(Value::as_sequence).unwrap();
        assert_eq!(nameservers[0].as_str(), Some("9.9.9.9"));
        assert_eq!(dns.get("use-hosts").and_then(Value::as_bool), Some(false));
        assert!(dns.get("enable").is_none());

        let path = write_runtime_config(&data, &settings, None).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(value.as_mapping().unwrap().get("dns").is_none());

        let _ = fs::remove_file(profile.yaml_path(&data));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(data.join("profiles"));
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn fallback_filter_merges_picked_subkeys_into_subscription() {
        let data = std::env::temp_dir().join(format!("myhomo-dns-filter-{}", now_millis()));
        fs::create_dir_all(data.join("profiles")).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "测试".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::write(
            profile.yaml_path(&data),
            "dns:\n  fallback-filter:\n    geoip: true\n    domain:\n      - '+.example.com'\nproxies: []\n",
        )
        .unwrap();
        let settings = Settings {
            dns_override_keys: [DnsOverrideKey::FallbackFilterGeoipCode]
                .into_iter()
                .collect(),
            dns_fallback_filter_geoip: false,
            dns_fallback_filter_geoip_code: "CN".into(),
            dns_fallback_filter_geosite: "geosite:cn".into(),
            ..Default::default()
        };
        let path = write_runtime_config(&data, &settings, Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let dns = value
            .as_mapping()
            .unwrap()
            .get("dns")
            .and_then(Value::as_mapping)
            .unwrap();
        let filter = dns
            .get("fallback-filter")
            .and_then(Value::as_mapping)
            .unwrap();
        assert_eq!(filter.get("geoip").and_then(Value::as_bool), Some(true));
        assert_eq!(filter.get("geoip-code").and_then(Value::as_str), Some("CN"));
        let domains = filter.get("domain").and_then(Value::as_sequence).unwrap();
        assert_eq!(domains[0].as_str(), Some("+.example.com"));
        assert!(filter.get("geosite").is_none());

        let _ = fs::remove_file(profile.yaml_path(&data));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(data.join("profiles"));
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn legacy_dns_override_settings_migrate_to_keys() {
        let data = std::env::temp_dir().join(format!("myhomo-dns-migrate-{}", now_millis()));
        fs::create_dir_all(&data).unwrap();
        let path = data.join("settings.json");

        fs::write(&path, r#"{"mixed_port":7891,"dns_override":true}"#).unwrap();
        let settings = load_settings(&data);
        assert_eq!(settings.mixed_port, 7891);
        assert_eq!(
            settings.dns_override_keys,
            DnsOverrideKey::ALL.into_iter().collect()
        );

        fs::write(&path, r#"{"dns_override":false}"#).unwrap();
        assert!(load_settings(&data).dns_override_keys.is_empty());

        fs::write(
            &path,
            r#"{"dns_override_keys":["nameserver","unknown-key"]}"#,
        )
        .unwrap();
        assert_eq!(
            load_settings(&data).dns_override_keys,
            [DnsOverrideKey::Nameserver].into_iter().collect()
        );

        fs::write(
            &path,
            r#"{"dns_override":true,"dns_override_keys":["fallback"]}"#,
        )
        .unwrap();
        assert_eq!(
            load_settings(&data).dns_override_keys,
            [DnsOverrideKey::Fallback].into_iter().collect()
        );

        let mut settings = Settings::default();
        settings
            .dns_override_keys
            .insert(DnsOverrideKey::UseSystemHosts);
        save_settings(&data, &settings).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"dns_override_keys\""));
        assert!(!saved.contains("\"dns_override\""));
        assert_eq!(
            load_settings(&data).dns_override_keys,
            [DnsOverrideKey::UseSystemHosts].into_iter().collect()
        );

        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&data);
    }

    #[test]
    fn backup_migrates_legacy_dns_override_and_keeps_keys() {
        let legacy = r#"{
            "version": 1,
            "exported_at": 0,
            "settings": {"dns_override": true},
            "profiles": [],
            "files": {}
        }"#;
        let parsed = parse_backup(legacy).unwrap();
        assert_eq!(
            parsed.settings.dns_override_keys,
            DnsOverrideKey::ALL.into_iter().collect()
        );

        let settings = Settings {
            dns_override_keys: [DnsOverrideKey::Nameserver, DnsOverrideKey::UseHosts]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let backup = BackupFile {
            version: 1,
            exported_at: 0,
            settings,
            profiles: Vec::new(),
            files: HashMap::new(),
        };
        let text = serde_json::to_string(&backup).unwrap();
        let parsed = parse_backup(&text).unwrap();
        assert_eq!(
            parsed.settings.dns_override_keys,
            [DnsOverrideKey::Nameserver, DnsOverrideKey::UseHosts]
                .into_iter()
                .collect()
        );
    }

    #[test]
    fn reset_dns_setting_restores_only_its_item_default() {
        let mut settings = Settings {
            dns_nameserver: "1.1.1.1".into(),
            dns_use_hosts: false,
            dns_fake_ip_ttl: 120,
            ..Default::default()
        };
        reset_dns_setting(&mut settings, DnsOverrideKey::Nameserver);
        assert_eq!(settings.dns_nameserver, "");
        assert!(!settings.dns_use_hosts);
        assert_eq!(settings.dns_fake_ip_ttl, 120);

        reset_dns_setting(&mut settings, DnsOverrideKey::FakeIpTtl);
        assert_eq!(settings.dns_fake_ip_ttl, 1);
    }

    #[test]
    fn subscription_userinfo_parses_all_fields() {
        let traffic = parse_subscription_userinfo(
            "upload=1073741824; download=2147483648; total=107374182400; expire=1800000000",
        );
        assert_eq!(traffic.upload, 1_073_741_824);
        assert_eq!(traffic.download, 2_147_483_648);
        assert_eq!(traffic.total, 107_374_182_400);
        assert_eq!(traffic.expire, 1_800_000_000);
        assert_eq!(traffic.used(), 3_221_225_472);
        assert_eq!(traffic.remaining(), 107_374_182_400 - 3_221_225_472);
    }

    #[test]
    fn subscription_userinfo_ignores_garbage() {
        assert_eq!(
            parse_subscription_userinfo(""), SubscriptionTraffic::default());
        assert_eq!(
            parse_subscription_userinfo("upload=abc; total=-1; expire=12.5"),
            SubscriptionTraffic::default()
        );
        let only_expire = parse_subscription_userinfo("expire=1800000000");
        assert_eq!(only_expire.expire, 1_800_000_000);
        assert_eq!(only_expire.total, 0);
    }

    #[test]
    fn provider_urls_only_http_entries_in_order() {
        let text = "proxy-providers:\n  a:\n    type: http\n    url: https://example.com/a.yaml\n  b:\n    type: file\n    path: ./b.yaml\n  c:\n    type: http\n    url: https://example.com/c.yaml\n";
        assert_eq!(
            provider_urls(text),
            vec![
                ("a".to_string(), "https://example.com/a.yaml".to_string()),
                ("c".to_string(), "https://example.com/c.yaml".to_string()),
            ]
        );
        assert!(provider_urls("proxies: []").is_empty());
        assert!(provider_urls(":::").is_empty());
    }

    #[test]
    fn local_date_formats_known_timestamps() {
        assert_eq!(format_local_date(0), "1970 年 1 月 1 日");
        assert_eq!(format_local_date(1_700_000_000), "2023 年 11 月 14 日");
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2023, 11, 14), 1_700_000_000 / 86_400);
    }

    #[test]
    fn expire_date_text_formats_local_calendar_date() {
        let text = expire_date_text(1_800_000_000);
        assert!(text.starts_with("2027 年 1 月 1"), "{text}");
        assert!(text.ends_with('日'), "{text}");
    }

    #[test]
    fn byte_and_speed_formatting_contract() {
        assert_eq!(split_bytes(0), ("0".to_string(), "B"));
        assert_eq!(split_bytes(1023), ("1023".to_string(), "B"));
        assert_eq!(split_bytes(1024), ("1.0".to_string(), "KB"));
        assert_eq!(split_bytes(1536), ("1.5".to_string(), "KB"));
        assert_eq!(split_bytes(3 * 1024u64.pow(4)), ("3.0".to_string(), "TB"));
        assert_eq!(format_speed(1024.0), "1.0 KB/s");
        assert_eq!(
            split_speed(1_048_576.0),
            ("1.0".to_string(), "MB/s".to_string())
        );
        assert_eq!(format_amount(0.0), "0 B");
        assert_eq!(format_amount(1536.0), "1.5 KB");
    }

    #[test]
    fn ago_text_reports_age_buckets() {
        let now = now_unix();
        assert_eq!(ago_text(0), "刚刚");
        assert_eq!(ago_text(now + 3600), "刚刚");
        assert_eq!(ago_text(now - 90), "1 分钟前");
        assert_eq!(ago_text(now - 7_200), "2 小时前");
        assert_eq!(ago_text(now - 3 * 86_400), "3 天前");
    }

    #[test]
    fn runtime_config_preserves_proxy_group_order() {
        let data = std::env::temp_dir().join(format!("myhomo-runtime-groups-{}", now_millis()));
        fs::create_dir_all(data.join("profiles")).unwrap();
        let profile = Profile {
            id: "p1".into(),
            name: "测试".into(),
            kind: ProfileKind::Local,
            url: String::new(),
            proxies: 0,
            proxy_providers: 0,
            rule_providers: 0,
            updated_at: 0,
            auto_update: false,
            auto_update_interval_hours: 24,
            traffic: SubscriptionTraffic::default(),
            provider_traffic: Vec::new(),
        };
        fs::write(
            profile.yaml_path(&data),
            "proxy-groups:\n  - name: ZETA\n    type: select\n    proxies: [DIRECT]\n  - name: ALPHA\n    type: select\n    proxies: [DIRECT]\n  - name: MID\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,ZETA\n",
        )
        .unwrap();
        let path = write_runtime_config(&data, &Settings::default(), Some(&profile)).unwrap();
        let value: Value = yaml_serde::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let names: Vec<&str> = value
            .as_mapping()
            .unwrap()
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(|group| group.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, ["ZETA", "ALPHA", "MID"]);
        let _ = fs::remove_dir_all(&data);
    }
}
