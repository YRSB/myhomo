use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

pub const EMBEDDED_KERNEL_VERSION: &str = "v1.19.32";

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
    pub theme: usize,
    pub selected_profile: Option<String>,
    pub auto_start: bool,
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
            theme: 0,
            selected_profile: None,
            auto_start: true,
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

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 下载 Clash/mihomo YAML 订阅并写入 `<data_dir>/profiles/<id>.yaml`。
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
        .user_agent("clash.meta (mihomo; myhomo)")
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
        .ok_or("订阅不是有效的 Clash/mihomo 配置（顶层应为映射）")?;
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
];

/// 将订阅 YAML 与应用的端口、控制接口、模式等设置合并生成 mihomo 运行配置。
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

    let mut tun_map = map
        .get("tun")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    tun_map.insert("enable".into(), Value::from(settings.tun));
    if settings.tun {
        tun_map.insert("stack".into(), Value::from("gvisor"));
        tun_map.insert("auto-route".into(), Value::from(true));
        tun_map.insert("auto-detect-interface".into(), Value::from(true));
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
    let text = format!("# 由 MyHomo 自动生成，修改会在下次生成时被覆盖。\n{yaml}");
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let path = data_dir.join("config.yaml");
    fs::write(&path, text).map_err(|e| format!("写入运行配置失败：{e}"))?;
    Ok(path)
}
