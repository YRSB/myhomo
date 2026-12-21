use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping, Value};

/// 当前内嵌内核的版本（如 `v0.1.1`），由 `build.rs` 根据 fetch 脚本写入的
/// `resources/kernel-release.txt` 生成。
pub const EMBEDDED_KERNEL_VERSION: &str = env!("MYHOMO_KERNEL_VERSION");

/// 上游 release 的完整标签（如 `v0.1.1+3`），用于关于页展示。
pub const EMBEDDED_KERNEL_RELEASE: &str = env!("MYHOMO_KERNEL_RELEASE");

/// 内嵌内核的构建指纹，由 `build.rs` 根据 `resources/bin/concord.exe` 计算。
/// 文件按指纹命名，升级应用后无需依赖大小判断即可刷新到新内核。
pub const EMBEDDED_KERNEL_FINGERPRINT: &str = env!("MYHOMO_KERNEL_FINGERPRINT");

/// Helper 服务的构建标识。应用升级后若已安装的 Helper 标识不同，会自动请求
/// 一次 UAC 将其更新到当前版本，避免旧服务继续托管旧内核。
pub const HELPER_IDENTITY: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    "/",
    env!("MYHOMO_KERNEL_FINGERPRINT")
);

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
    pub tun: bool,
    pub system_proxy: bool,
    pub dark: bool,
    /// 深浅色跟随系统，此时不使用 `dark`。
    pub follow_system: bool,
    pub theme: usize,
    pub selected_profile: Option<String>,
    pub auto_start: bool,
    /// 导航栏在宽窗口中展开显示文字。
    pub rail_expanded: bool,
    /// 代理组页显示形式：`list`（手风琴列表）或 `tab`（分组标签分页）。
    pub group_view: String,
    /// 代理组页节点排序：`default`、`delay` 或 `name`。
    pub group_sort: String,
    /// 代理组页隐藏测速超时的节点。
    pub hide_timeout: bool,
    /// 代理组页显示配置里标记为 hidden 的代理组。
    pub show_hidden_groups: bool,
    /// 日志页搜索是否按正则表达式匹配。
    pub log_regex: bool,
    /// 日志页“排除匹配”规则（空格分隔的正则词，全部命中则隐藏该行）。
    pub log_hide_regex: String,
    /// 日志页是否启用排除规则。
    pub log_hide_enabled: bool,
    /// 日志页保留的日志条数上限，超出后丢弃最早的日志。
    pub log_limit: usize,
    /// 上次窗口的位置与大小（逻辑像素）；缺少时居中打开。
    pub window_x: Option<f32>,
    pub window_y: Option<f32>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    /// 上次窗口是否最大化。
    pub window_maximized: bool,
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
            tun: false,
            system_proxy: false,
            dark: false,
            follow_system: false,
            theme: 0,
            selected_profile: None,
            auto_start: true,
            rail_expanded: false,
            group_view: "list".into(),
            group_sort: "default".into(),
            hide_timeout: false,
            show_hidden_groups: false,
            log_regex: false,
            log_hide_regex: String::new(),
            log_hide_enabled: false,
            log_limit: 600,
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            window_maximized: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// `remote`（远程订阅）或 `local`（本地配置文件）；旧版本没有这个字段，按远程订阅处理。
    #[serde(default)]
    pub kind: String,
    pub url: String,
    pub proxies: usize,
    /// `proxy-providers` 的条数。
    #[serde(default)]
    pub proxy_providers: usize,
    /// `rule-providers` 的条数。
    #[serde(default)]
    pub rule_providers: usize,
    pub updated_at: u64,
}

impl Profile {
    pub fn yaml_path(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("profiles").join(format!("{}.yaml", self.id))
    }

    pub fn is_local(&self) -> bool {
        self.kind == "local"
    }

    /// What the profile holds, in words: nodes and the providers it names.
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

/// 一份配置里直接列出的节点，以及两类提供者的条数。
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

pub fn data_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("myhomo")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".config").join("myhomo")
    } else {
        std::env::temp_dir().join("myhomo")
    }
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

pub fn load_settings(data_dir: &Path) -> Settings {
    fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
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
    // 小数秒可省略；时区为 Z 或 ±HH:MM。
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
    // 公历日期转自 1970-01-01 的天数。
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second - offset).ok()
}

/// `text[from..to]` 处的十进制整数。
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

/// 下载 Concord 可加载的 YAML 订阅并写入 `<data_dir>/profiles/<id>.yaml`。
/// `existing` 存在时沿用其 id 与显示名，用于“更新订阅”。
pub fn download_profile(
    data_dir: &Path,
    url: &str,
    existing: Option<&Profile>,
) -> Result<Profile, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("订阅链接为空".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("无效的订阅链接：{e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅链接必须使用 http 或 https".into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("clash.meta (Concord; myhomo)")
        .build()
        .map_err(|e| format!("创建下载客户端失败：{e}"))?;
    let resp = client
        .get(url)
        .header("User-Agent", "clash.meta")
        .send()
        .map_err(|e| format!("下载订阅失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载订阅失败：HTTP {}", resp.status().as_u16()));
    }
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
        kind: "remote".into(),
        url: url.to_string(),
        proxies: stats.proxies,
        proxy_providers: stats.proxy_providers,
        rule_providers: stats.rule_providers,
        updated_at: now_unix(),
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
        kind: "local".into(),
        url: String::new(),
        proxies: stats.proxies,
        proxy_providers: stats.proxy_providers,
        rule_providers: stats.rule_providers,
        updated_at: now_unix(),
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
    map.insert("log-level".into(), Value::from(settings.log_level.as_str()));
    map.insert("ipv6".into(), Value::from(settings.ipv6));
    map.insert(
        "external-controller".into(),
        Value::from(format!("127.0.0.1:{}", settings.controller_port)),
    );
    map.insert("secret".into(), Value::from(settings.secret.as_str()));
    map.insert("unified-delay".into(), Value::from(true));
    map.insert("tcp-concurrent".into(), Value::from(true));

    let mut profile_map = map
        .get("profile")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    profile_map.insert("store-selected".into(), Value::from(true));
    profile_map.insert("store-fake-ip".into(), Value::from(true));
    map.insert("profile".into(), Value::Mapping(profile_map));

    let mut tun_map = Mapping::new();
    tun_map.insert("enable".into(), Value::from(settings.tun));
    if settings.tun {
        tun_map.insert("auto-route".into(), Value::from(true));
        tun_map.insert("auto-detect-interface".into(), Value::from(true));
        tun_map.insert(
            "dns-hijack".into(),
            Value::Sequence(vec![Value::from("any:53")]),
        );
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
        // 编辑已有配置时只要求是映射，不要求一定带节点。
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
    }

    #[test]
    fn summary_names_providers_when_present() {
        let profile = Profile {
            id: "p1".into(),
            name: "配置".into(),
            kind: "local".into(),
            url: String::new(),
            proxies: 0,
            proxy_providers: 2,
            rule_providers: 1,
            updated_at: 0,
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
        // 更新文件内容并保存会刷新统计。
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
}
