use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

pub const EMBEDDED_KERNEL_VERSION: &str = "v0.1.0";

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
    /// 代理组页节点排序：`default`、`delay` 或 `name`。
    pub group_sort: String,
    /// 代理组页隐藏测速超时的节点。
    pub hide_timeout: bool,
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
            group_sort: "default".into(),
            hide_timeout: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub url: String,
    pub proxies: usize,
    pub updated_at: u64,
}

impl Profile {
    pub fn yaml_path(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("profiles").join(format!("{}.yaml", self.id))
    }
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
    let yaml: Value = serde_yaml::from_str(&text).map_err(|e| format!("订阅不是有效的 YAML：{e}"))?;
    let map = yaml
        .as_mapping()
        .ok_or("订阅不是有效的 Concord 配置（顶层应为映射）")?;
    let proxies = map
        .get("proxies")
        .and_then(Value::as_sequence)
        .map(|items| items.len())
        .unwrap_or(0);
    let has_providers = map.get("proxy-providers").is_some() || map.get("proxy-groups").is_some();
    if proxies == 0 && !has_providers {
        return Err("订阅中没有 proxies 或 proxy-providers".into());
    }
    let yaml_name = map.get("name").and_then(Value::as_str).map(str::to_string);
    let id = existing
        .map(|p| p.id.clone())
        .unwrap_or_else(|| format!("p{:x}", now_millis()));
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
    fs::write(dir.join(format!("{id}.yaml")), &text).map_err(|e| format!("保存订阅文件失败：{e}"))?;
    Ok(Profile {
        id,
        name,
        url: url.to_string(),
        proxies,
        updated_at: now_unix(),
    })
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
        match serde_yaml::from_str::<Value>(&text) {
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

    let yaml = serde_yaml::to_string(&Value::Mapping(map))
        .map_err(|e| format!("序列化运行配置失败：{e}"))?;
    let text = format!("# 由 myhomo 自动生成，修改会在下次生成时被覆盖。\n{yaml}");
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let path = data_dir.join("runtime.yaml");
    fs::write(&path, text).map_err(|e| format!("写入运行配置失败：{e}"))?;
    Ok(path)
}
