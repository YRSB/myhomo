//! 订阅与本地配置：Profile 模型、解析统计、订阅下载与更新、代理提供者流量。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping, Value};

use super::net::{build_client, DownloadPrefs, HttpClientConfig};

use crate::domain::time::{now_millis, now_unix};

string_enum!(ProfileKind {
    Remote => "remote",
    Local => "local",
} default Remote);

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

fn http_client(prefs: &DownloadPrefs, timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    build_client(
        &HttpClientConfig::download(prefs, Duration::from_secs(timeout_secs)),
        "创建下载客户端失败",
    )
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

/// 解析 `proxy-providers` 中名为 `name` 的条目对应的本地源配置文件路径。
///
/// 条目写了非空 `path` 时取 `data_dir.join(path)`（绝对路径按 join 语义直接生效）；
/// 否则按内核缓存规则取 `data_dir/proxies/<md5(url)>`。哈希输入是 YAML 中解析出的
/// `url` 原值（不 trim、含 query），与提供者名称无关，不要自行规范化。
/// 无效 YAML、找不到条目、或既无 `path` 又无 `url` 时返回 None。
pub fn provider_source_path(data_dir: &Path, text: &str, name: &str) -> Option<PathBuf> {
    let yaml: Value = yaml_serde::from_str(text).ok()?;
    let entry = yaml
        .as_mapping()?
        .get("proxy-providers")?
        .as_mapping()?
        .get(name)?
        .as_mapping()?;
    if let Some(path) = entry.get("path").and_then(Value::as_str) {
        if !path.is_empty() {
            return Some(data_dir.join(path));
        }
    }
    let url = entry.get("url").and_then(Value::as_str)?;
    if url.is_empty() {
        return None;
    }
    let digest = Md5::digest(url.as_bytes());
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(data_dir.join("proxies").join(hash))
}

/// 逐个拉取本地配置中 http 代理提供者的流量头。
/// 没有返回流量头、总量为零或请求失败的提供者不出现在结果中。
pub fn fetch_provider_traffic(
    data_dir: &Path,
    profile: &Profile,
    prefs: &DownloadPrefs,
) -> Vec<ProviderTraffic> {
    let text = fs::read_to_string(profile.yaml_path(data_dir)).unwrap_or_default();
    let urls = provider_urls(&text);
    if urls.is_empty() {
        return Vec::new();
    }
    let Ok(client) = http_client(prefs, 10) else {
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

/// 下载 Concord 可加载的 YAML 订阅并写入 `<data_dir>/profiles/<id>.yaml`。
/// `existing` 存在时沿用其 id 与显示名，用于“更新订阅”。
pub fn download_profile(
    data_dir: &Path,
    url: &str,
    existing: Option<&Profile>,
    prefs: &DownloadPrefs,
) -> Result<Profile, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("订阅链接为空".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("无效的订阅链接：{e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅链接必须使用 http 或 https".into());
    }
    let client = http_client(prefs, 30)?;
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
