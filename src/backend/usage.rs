//! 本地流量统计：按本地日期汇总总流量、节点、应用与域名用量。
//! 只写入 `<data_dir>/usage.json`，不上传任何数据。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::api::{ConnMetadata, Connection};

/// 保留最近多少天的统计。
pub const MAX_USAGE_DAYS: usize = 30;
/// 每个维度每天保留的最大条目数，超出时保留流量最大的条目。
pub const MAX_USAGE_ENTRIES: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficAmount {
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub upload: u64,
}

impl TrafficAmount {
    pub fn total(&self) -> u64 {
        self.download.saturating_add(self.upload)
    }

    fn add(&mut self, download: u64, upload: u64) {
        self.download = self.download.saturating_add(download);
        self.upload = self.upload.saturating_add(upload);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficDay {
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub nodes: BTreeMap<String, TrafficAmount>,
    #[serde(default)]
    pub apps: BTreeMap<String, TrafficAmount>,
    #[serde(default)]
    pub domains: BTreeMap<String, TrafficAmount>,
}

impl TrafficDay {
    pub fn total(&self) -> u64 {
        self.download.saturating_add(self.upload)
    }

    pub fn record(
        &mut self,
        node: &str,
        app: &str,
        domain: &str,
        download: u64,
        upload: u64,
    ) {
        self.download = self.download.saturating_add(download);
        self.upload = self.upload.saturating_add(upload);
        add_entry(&mut self.nodes, node, download, upload);
        add_entry(&mut self.apps, app, download, upload);
        add_entry(&mut self.domains, domain, download, upload);
    }
}

fn add_entry(
    map: &mut BTreeMap<String, TrafficAmount>,
    key: &str,
    download: u64,
    upload: u64,
) {
    map.entry(key.to_string())
        .or_default()
        .add(download, upload);
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficUsage {
    #[serde(default)]
    pub days: BTreeMap<String, TrafficDay>,
}

impl TrafficUsage {
    pub fn record(
        &mut self,
        day: &str,
        node: &str,
        app: &str,
        domain: &str,
        download: u64,
        upload: u64,
    ) {
        self.days
            .entry(day.to_string())
            .or_default()
            .record(node, app, domain, download, upload);
    }

    pub fn total(&self) -> TrafficAmount {
        let mut total = TrafficAmount::default();
        for day in self.days.values() {
            total.download = total.download.saturating_add(day.download);
            total.upload = total.upload.saturating_add(day.upload);
        }
        total
    }

    /// 丢弃超出保留范围和条目上限的数据。
    pub fn prune(&mut self, max_days: usize, max_entries: usize) {
        while self.days.len() > max_days {
            let Some(oldest) = self.days.keys().next().cloned() else {
                break;
            };
            self.days.remove(&oldest);
        }
        for day in self.days.values_mut() {
            prune_entries(&mut day.nodes, max_entries);
            prune_entries(&mut day.apps, max_entries);
            prune_entries(&mut day.domains, max_entries);
        }
    }
}

fn prune_entries(map: &mut BTreeMap<String, TrafficAmount>, max_entries: usize) {
    if map.len() <= max_entries {
        return;
    }
    let mut entries: Vec<(String, u64)> = map
        .iter()
        .map(|(key, amount)| (key.clone(), amount.total()))
        .collect();
    entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let keep: HashSet<String> = entries
        .into_iter()
        .take(max_entries)
        .map(|(key, _)| key)
        .collect();
    map.retain(|key, _| keep.contains(key));
}

/// 按总流量从高到低取前 `limit` 项。
pub fn top_entries(
    map: &BTreeMap<String, TrafficAmount>,
    limit: usize,
) -> Vec<(&str, &TrafficAmount)> {
    let mut entries: Vec<(&str, &TrafficAmount)> = map
        .iter()
        .map(|(key, amount)| (key.as_str(), amount))
        .collect();
    entries.sort_by(|a, b| {
        b.1.total()
            .cmp(&a.1.total())
            .then_with(|| a.0.cmp(b.0))
    });
    entries.truncate(limit);
    entries
}

pub fn load_usage(data_dir: &Path) -> TrafficUsage {
    let mut usage: TrafficUsage = fs::read_to_string(data_dir.join("usage.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    usage.prune(MAX_USAGE_DAYS, MAX_USAGE_ENTRIES);
    usage
}

pub fn save_usage(data_dir: &Path, usage: &TrafficUsage) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|error| format!("创建数据目录失败：{error}"))?;
    let text = serde_json::to_string(usage).map_err(|error| format!("序列化流量统计失败：{error}"))?;
    fs::write(data_dir.join("usage.json"), text)
        .map_err(|error| format!("写入流量统计失败：{error}"))
}

pub fn connection_node(conn: &Connection) -> String {
    conn.chains
        .first()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("未知节点")
        .to_string()
}

pub fn connection_app(meta: &ConnMetadata) -> String {
    let name = meta.process.rsplit(['\\', '/']).next().unwrap_or("").trim();
    if name.is_empty() {
        "未知应用".to_string()
    } else {
        name.to_string()
    }
}

pub fn connection_domain(meta: &ConnMetadata) -> String {
    let host = meta.host.trim();
    if !host.is_empty() {
        return host.to_string();
    }
    let ip = meta.destination_ip.trim();
    if !ip.is_empty() {
        return ip.to_string();
    }
    "未知目标".to_string()
}

/// 直连、拒绝或无法判断路由的连接不计入“仅统计代理流量”。
pub fn is_direct_node(node: &str) -> bool {
    node == "未知节点"
        || ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "PASSRULE"]
            .iter()
            .any(|name| node.eq_ignore_ascii_case(name))
}

/// 当前本地日期，格式 `YYYY-MM-DD`，用作每天的统计键。
pub fn today_key() -> String {
    local_date().unwrap_or_else(fallback_utc_date)
}

#[cfg(windows)]
fn local_date() -> Option<String> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut now) };
    if now.wYear == 0 {
        return None;
    }
    Some(format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay))
}

#[cfg(target_os = "linux")]
fn local_date() -> Option<String> {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn local_date() -> Option<String> {
    None
}

fn fallback_utc_date() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| (duration.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        year + i64::from(month <= 2),
        month as u32,
        day as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn record_keeps_day_and_breakdowns_in_sync() {
        let mut usage = TrafficUsage::default();
        usage.record("2026-12-23", "HK 01", "chrome.exe", "example.com", 100, 20);
        usage.record("2026-12-23", "HK 01", "chrome.exe", "other.com", 50, 10);
        let day = &usage.days["2026-12-23"];
        assert_eq!((day.download, day.upload), (150, 30));
        assert_eq!(day.nodes["HK 01"].total(), 180);
        assert_eq!(day.apps["chrome.exe"].total(), 180);
        assert_eq!(day.domains["example.com"].total(), 120);
        assert_eq!(usage.total().total(), 180);
    }

    #[test]
    fn prune_keeps_newest_days_and_largest_entries() {
        let mut usage = TrafficUsage::default();
        usage.record("2026-01-01", "old", "app", "host", 1, 1);
        usage.record("2026-01-02", "new", "app", "host", 2, 2);
        for index in 0..5 {
            usage.record(
                "2026-01-03",
                &format!("node-{index}"),
                "app",
                "host",
                index + 1,
                0,
            );
        }
        usage.prune(2, 2);
        assert!(!usage.days.contains_key("2026-01-01"));
        assert!(usage.days.contains_key("2026-01-03"));
        let day = &usage.days["2026-01-03"];
        assert_eq!(day.nodes.len(), 2);
        assert!(day.nodes.contains_key("node-4"));
        assert!(day.nodes.contains_key("node-3"));
        assert_eq!(top_entries(&day.nodes, 1)[0].0, "node-4");
    }
}
