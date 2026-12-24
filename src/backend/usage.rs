//! 本地流量统计：按本地日期与小时汇总总流量、节点、应用与域名用量。
//! 只写入 `<data_dir>/usage.json`，不上传任何数据。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::api::{ConnMetadata, Connection, Connections};

/// 当前 `usage.json` 的结构版本。
pub const USAGE_SCHEMA_VERSION: u32 = 3;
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

    pub fn add(&mut self, download: u64, upload: u64) {
        self.download = self.download.saturating_add(download);
        self.upload = self.upload.saturating_add(upload);
    }

    pub fn add_amount(&mut self, other: &TrafficAmount) {
        self.add(other.download, other.upload);
    }

    pub fn sub_amount(&mut self, other: &TrafficAmount) {
        self.download = self.download.saturating_sub(other.download);
        self.upload = self.upload.saturating_sub(other.upload);
    }
}

fn sub_amounts(a: &TrafficAmount, b: &TrafficAmount) -> TrafficAmount {
    TrafficAmount {
        download: a.download.saturating_sub(b.download),
        upload: a.upload.saturating_sub(b.upload),
    }
}

/// 一个时间段（整日或小时）的流量，包含其中的直连子集。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficHour {
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub direct_download: u64,
    #[serde(default)]
    pub direct_upload: u64,
    #[serde(default)]
    pub nodes: Breakdown,
    #[serde(default)]
    pub apps: Breakdown,
    #[serde(default)]
    pub domains: Breakdown,
}

impl TrafficHour {
    pub fn total(&self) -> u64 {
        self.download.saturating_add(self.upload)
    }

    pub fn breakdown(&self, dim: UsageDimension) -> &Breakdown {
        match dim {
            UsageDimension::Nodes => &self.nodes,
            UsageDimension::Apps => &self.apps,
            UsageDimension::Domains => &self.domains,
        }
    }
}

/// 一次采样得到的连接增量。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficSample {
    pub node: String,
    pub app: String,
    pub domain: String,
    pub download: u64,
    pub upload: u64,
    pub direct: bool,
}

/// 单次采样相对上次的增量：内核累计差值与各连接增量。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrafficDelta {
    pub total: TrafficAmount,
    pub samples: Vec<TrafficSample>,
}

/// 单个维度的拆分明细。未归入任何条目的流量进入 `other`。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Breakdown {
    pub entries: BTreeMap<String, TrafficAmount>,
    pub direct: BTreeMap<String, TrafficAmount>,
    pub other: TrafficAmount,
    pub other_direct: TrafficAmount,
}

impl Breakdown {
    pub fn entries_view(&self, filter: UsageFilter) -> Vec<(String, TrafficAmount)> {
        let mut rows = Vec::with_capacity(self.entries.len());
        for (key, amount) in &self.entries {
            let view = match filter {
                UsageFilter::All => amount.clone(),
                UsageFilter::ProxyOnly => match self.direct.get(key) {
                    Some(direct) => sub_amounts(amount, direct),
                    None => amount.clone(),
                },
            };
            if filter == UsageFilter::ProxyOnly && view.total() == 0 {
                continue;
            }
            rows.push((key.clone(), view));
        }
        rows
    }

    pub fn other_view(&self, filter: UsageFilter) -> TrafficAmount {
        match filter {
            UsageFilter::All => self.other.clone(),
            UsageFilter::ProxyOnly => {
                let mut view = self.other.clone();
                view.sub_amount(&self.other_direct);
                view
            }
        }
    }

    pub fn total_view(&self, filter: UsageFilter) -> TrafficAmount {
        let mut total = self.other_view(filter);
        for (_, amount) in self.entries_view(filter) {
            total.add_amount(&amount);
        }
        total
    }

    pub fn entry_amount(&self, key: &str, filter: UsageFilter) -> TrafficAmount {
        let Some(amount) = self.entries.get(key) else {
            return TrafficAmount::default();
        };
        match filter {
            UsageFilter::All => amount.clone(),
            UsageFilter::ProxyOnly => match self.direct.get(key) {
                Some(direct) => sub_amounts(amount, direct),
                None => amount.clone(),
            },
        }
    }

    fn prune(&mut self, max_entries: usize) {
        if self.entries.len() <= max_entries {
            return;
        }
        let mut ranked: Vec<(String, u64)> = self
            .entries
            .iter()
            .map(|(key, amount)| (key.clone(), amount.total()))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let keep: HashSet<String> = ranked
            .into_iter()
            .take(max_entries)
            .map(|(key, _)| key)
            .collect();
        let dropped: Vec<String> = self
            .entries
            .keys()
            .filter(|key| !keep.contains(*key))
            .cloned()
            .collect();
        for key in dropped {
            if let Some(amount) = self.entries.remove(&key) {
                self.other.add_amount(&amount);
            }
            if let Some(direct) = self.direct.remove(&key) {
                self.other_direct.add_amount(&direct);
            }
        }
    }
}

impl<'de> Deserialize<'de> for Breakdown {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let value = serde_json::Value::deserialize(deserializer)?;
        let Some(object) = value.as_object() else {
            return Err(D::Error::custom("breakdown must be an object"));
        };
        let is_current = ["entries", "direct", "other", "other_direct"]
            .iter()
            .any(|key| object.contains_key(*key));
        if is_current {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct RawBreakdown {
                entries: BTreeMap<String, TrafficAmount>,
                direct: BTreeMap<String, TrafficAmount>,
                other: TrafficAmount,
                other_direct: TrafficAmount,
            }
            let raw: RawBreakdown =
                serde_json::from_value(value).map_err(D::Error::custom)?;
            Ok(Breakdown {
                entries: raw.entries,
                direct: raw.direct,
                other: raw.other,
                other_direct: raw.other_direct,
            })
        } else {
            let entries: BTreeMap<String, TrafficAmount> =
                serde_json::from_value(value).map_err(D::Error::custom)?;
            Ok(Breakdown {
                entries,
                ..Default::default()
            })
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficDay {
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub hours: BTreeMap<u8, TrafficHour>,
    #[serde(default)]
    pub nodes: Breakdown,
    #[serde(default)]
    pub apps: Breakdown,
    #[serde(default)]
    pub domains: Breakdown,
    #[serde(default)]
    pub legacy: bool,
}

impl TrafficDay {
    pub fn total(&self) -> u64 {
        self.download.saturating_add(self.upload)
    }

    pub fn amount(&self) -> TrafficAmount {
        TrafficAmount {
            download: self.download,
            upload: self.upload,
        }
    }

    pub fn view_amount(&self, filter: UsageFilter) -> TrafficAmount {
        self.nodes.total_view(filter)
    }

    pub fn breakdown(&self, dim: UsageDimension) -> &Breakdown {
        match dim {
            UsageDimension::Nodes => &self.nodes,
            UsageDimension::Apps => &self.apps,
            UsageDimension::Domains => &self.domains,
        }
    }

    pub fn hour_breakdown_available(&self, hour: u8, filter: UsageFilter) -> bool {
        let Some(bucket) = self.hours.get(&hour) else {
            return true;
        };
        if bucket.total() == 0 {
            return true;
        }
        let expected = self.hour_amount(hour, filter).total();
        expected == 0
            || bucket.nodes.total_view(filter).total() == expected
    }

    pub fn hour_amount(&self, hour: u8, filter: UsageFilter) -> TrafficAmount {
        let Some(bucket) = self.hours.get(&hour) else {
            return TrafficAmount::default();
        };
        match filter {
            UsageFilter::All => TrafficAmount {
                download: bucket.download,
                upload: bucket.upload,
            },
            UsageFilter::ProxyOnly => TrafficAmount {
                download: bucket.download.saturating_sub(bucket.direct_download),
                upload: bucket.upload.saturating_sub(bucket.direct_upload),
            },
        }
    }

}

fn add_sample(
    breakdown: &mut Breakdown,
    key: &str,
    download: u64,
    upload: u64,
    direct: bool,
) {
    let entry = breakdown.entries.entry(key.to_string()).or_default();
    entry.add(download, upload);
    if direct {
        let direct_entry = breakdown.direct.entry(key.to_string()).or_default();
        direct_entry.add(download, upload);
    }
}

fn fill_legacy_other(breakdown: &mut Breakdown, total: &TrafficAmount) {
    let mut sum = TrafficAmount::default();
    for amount in breakdown.entries.values() {
        sum.add_amount(amount);
    }
    breakdown.other = sub_amounts(total, &sum);
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficUsage {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub days: BTreeMap<String, TrafficDay>,
}

impl TrafficUsage {
    /// 记录一次采样的权威总量；内核总量大于连接采样之和时，差额进入 `other`。
    pub fn observe(&mut self, day: &str, hour: u8, delta: &TrafficDelta) {
        let observed_download = delta
            .samples
            .iter()
            .fold(0u64, |sum, sample| sum.saturating_add(sample.download));
        let observed_upload = delta
            .samples
            .iter()
            .fold(0u64, |sum, sample| sum.saturating_add(sample.upload));
        let total = TrafficAmount {
            download: delta.total.download.max(observed_download),
            upload: delta.total.upload.max(observed_upload),
        };
        let direct_download = delta
            .samples
            .iter()
            .filter(|sample| sample.direct)
            .fold(0u64, |sum, sample| sum.saturating_add(sample.download));
        let direct_upload = delta
            .samples
            .iter()
            .filter(|sample| sample.direct)
            .fold(0u64, |sum, sample| sum.saturating_add(sample.upload));

        let day_entry = self.days.entry(day.to_string()).or_default();
        day_entry.download = day_entry.download.saturating_add(total.download);
        day_entry.upload = day_entry.upload.saturating_add(total.upload);

        let TrafficDay {
            hours,
            nodes,
            apps,
            domains,
            ..
        } = day_entry;
        let hour_bucket = hours.entry(hour).or_default();
        hour_bucket.download = hour_bucket.download.saturating_add(total.download);
        hour_bucket.upload = hour_bucket.upload.saturating_add(total.upload);
        hour_bucket.direct_download =
            hour_bucket.direct_download.saturating_add(direct_download);
        hour_bucket.direct_upload = hour_bucket.direct_upload.saturating_add(direct_upload);
        for sample in &delta.samples {
            add_sample(
                &mut hour_bucket.nodes,
                &sample.node,
                sample.download,
                sample.upload,
                sample.direct,
            );
            add_sample(
                &mut hour_bucket.apps,
                &sample.app,
                sample.download,
                sample.upload,
                sample.direct,
            );
            add_sample(
                &mut hour_bucket.domains,
                &sample.domain,
                sample.download,
                sample.upload,
                sample.direct,
            );
        }

        let missing = TrafficAmount {
            download: total.download.saturating_sub(observed_download),
            upload: total.upload.saturating_sub(observed_upload),
        };
        hour_bucket.nodes.other.add_amount(&missing);
        hour_bucket.apps.other.add_amount(&missing);
        hour_bucket.domains.other.add_amount(&missing);

        for sample in &delta.samples {
            add_sample(
                nodes,
                &sample.node,
                sample.download,
                sample.upload,
                sample.direct,
            );
            add_sample(
                apps,
                &sample.app,
                sample.download,
                sample.upload,
                sample.direct,
            );
            add_sample(
                domains,
                &sample.domain,
                sample.download,
                sample.upload,
                sample.direct,
            );
        }
        nodes.other.add_amount(&missing);
        apps.other.add_amount(&missing);
        domains.other.add_amount(&missing);
    }

    pub fn total(&self) -> TrafficAmount {
        let mut total = TrafficAmount::default();
        for day in self.days.values() {
            total.add(day.download, day.upload);
        }
        total
    }

    /// 丢弃超出保留范围和条目上限的数据；被丢弃的条目累加到各自维度的 `other`。
    pub fn prune(&mut self, max_days: usize, max_entries: usize) {
        while self.days.len() > max_days {
            let Some(oldest) = self.days.keys().next().cloned() else {
                break;
            };
            self.days.remove(&oldest);
        }
        for day in self.days.values_mut() {
            day.nodes.prune(max_entries);
            day.apps.prune(max_entries);
            day.domains.prune(max_entries);
            for hour in day.hours.values_mut() {
                hour.nodes.prune(max_entries);
                hour.apps.prune(max_entries);
                hour.domains.prune(max_entries);
            }
        }
    }

    /// 旧日只展示每日维度明细；保留 `keep_day` 的小时维度明细，避免文件无限增长。
    pub fn retain_hour_breakdowns(&mut self, keep_day: &str) {
        for (date, day) in self.days.iter_mut() {
            if date == keep_day {
                continue;
            }
            for hour in day.hours.values_mut() {
                hour.nodes = Breakdown::default();
                hour.apps = Breakdown::default();
                hour.domains = Breakdown::default();
            }
        }
    }

    /// 将 v1 数据标记为 legacy，并补齐各维度的 `other`；幂等。
    pub fn migrate(&mut self) {
        if self.version >= USAGE_SCHEMA_VERSION {
            return;
        }
        if self.version < 2 {
            for day in self.days.values_mut() {
                day.legacy = true;
                let total = day.amount();
                fill_legacy_other(&mut day.nodes, &total);
                fill_legacy_other(&mut day.apps, &total);
                fill_legacy_other(&mut day.domains, &total);
            }
        }
        self.version = USAGE_SCHEMA_VERSION;
    }
}

pub fn load_usage(data_dir: &Path) -> TrafficUsage {
    let mut usage: TrafficUsage = fs::read_to_string(data_dir.join("usage.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    usage.migrate();
    usage.prune(MAX_USAGE_DAYS, MAX_USAGE_ENTRIES);
    usage
}

pub fn save_usage(data_dir: &Path, usage: &TrafficUsage) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|error| format!("创建数据目录失败：{error}"))?;
    let mut current = usage.clone();
    current.version = USAGE_SCHEMA_VERSION;
    let text = serde_json::to_string(&current)
        .map_err(|error| format!("序列化流量统计失败：{error}"))?;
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

/// 跟踪连接与内核累计流量，输出两次采样之间的增量。
#[derive(Clone, Debug, Default)]
pub struct TrafficTracker {
    marks: HashMap<String, (u64, u64)>,
    totals: Option<(u64, u64)>,
}

impl TrafficTracker {
    pub fn reset(&mut self) {
        self.marks.clear();
        self.totals = None;
    }

    pub fn sample(&mut self, conns: &Connections) -> TrafficDelta {
        let current = (conns.download_total, conns.upload_total);
        let total = match self.totals {
            Some((last_download, last_upload))
                if current.0 >= last_download && current.1 >= last_upload =>
            {
                TrafficAmount {
                    download: current.0 - last_download,
                    upload: current.1 - last_upload,
                }
            }
            _ => TrafficAmount {
                download: current.0,
                upload: current.1,
            },
        };
        self.totals = Some(current);

        let mut marks = HashMap::with_capacity(conns.connections.len());
        let mut samples = Vec::new();
        for conn in &conns.connections {
            let (download, upload) = match self.marks.get(&conn.id).copied() {
                Some((last_download, last_upload))
                    if conn.download >= last_download && conn.upload >= last_upload =>
                {
                    (
                        conn.download - last_download,
                        conn.upload - last_upload,
                    )
                }
                _ => (conn.download, conn.upload),
            };
            marks.insert(conn.id.clone(), (conn.download, conn.upload));
            if download == 0 && upload == 0 {
                continue;
            }
            let node = connection_node(conn);
            let direct = is_direct_node(&node);
            samples.push(TrafficSample {
                node,
                app: connection_app(&conn.metadata),
                domain: connection_domain(&conn.metadata),
                download,
                upload,
                direct,
            });
        }
        self.marks = marks;
        TrafficDelta { total, samples }
    }
}

/// 当前本地日期与小时。
pub fn now_day_hour() -> (String, u8) {
    local_now().unwrap_or_else(fallback_utc_now)
}

#[cfg(windows)]
fn local_now() -> Option<(String, u8)> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut now) };
    if now.wYear == 0 {
        return None;
    }
    Some((
        format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay),
        now.wHour as u8,
    ))
}

#[cfg(target_os = "linux")]
fn local_now() -> Option<(String, u8)> {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return None;
    }
    Some((
        format!(
            "{:04}-{:02}-{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        ),
        tm.tm_hour as u8,
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn local_now() -> Option<(String, u8)> {
    None
}

fn fallback_utc_now() -> (String, u8) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let hour = ((seconds % 86_400) / 3_600) as u8;
    let (year, month, day) = civil_from_days(days);
    (format!("{year:04}-{month:02}-{day:02}"), hour)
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

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = month as i64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_date(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageRange {
    Today,
    Last7,
    Last30,
}

impl UsageRange {
    pub fn day_count(self) -> usize {
        match self {
            UsageRange::Today => 1,
            UsageRange::Last7 => 7,
            UsageRange::Last30 => 30,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UsageRange::Today => "今日",
            UsageRange::Last7 => "近 7 天",
            UsageRange::Last30 => "近 30 天",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageFilter {
    All,
    ProxyOnly,
}

impl UsageFilter {
    pub fn label(self) -> &'static str {
        match self {
            UsageFilter::All => "全部流量",
            UsageFilter::ProxyOnly => "仅代理",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageDimension {
    Nodes,
    Apps,
    Domains,
}

impl UsageDimension {
    pub fn label(self) -> &'static str {
        match self {
            UsageDimension::Nodes => "节点",
            UsageDimension::Apps => "应用",
            UsageDimension::Domains => "域名",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageSort {
    Total,
    Download,
    Upload,
    Name,
}

impl UsageSort {
    pub fn label(self) -> &'static str {
        match self {
            UsageSort::Total => "总流量",
            UsageSort::Download => "下载",
            UsageSort::Upload => "上传",
            UsageSort::Name => "名称",
        }
    }
}

pub fn recent_dates(today: &str, range: UsageRange) -> Vec<String> {
    let Some(today_days) = parse_date(today) else {
        return vec![today.to_string()];
    };
    let count = range.day_count() as i64;
    ((today_days - count + 1)..=today_days)
        .map(format_date)
        .collect()
}

pub fn previous_dates(today: &str, range: UsageRange) -> Option<Vec<String>> {
    if range == UsageRange::Last30 {
        return None;
    }
    let today_days = parse_date(today)?;
    match range {
        UsageRange::Today => Some(vec![format_date(today_days - 1)]),
        UsageRange::Last7 => Some(
            ((today_days - 13)..=(today_days - 7))
                .map(format_date)
                .collect(),
        ),
        UsageRange::Last30 => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeTotal {
    pub amount: TrafficAmount,
    pub previous: Option<TrafficAmount>,
    pub previous_label: &'static str,
    pub active_days: usize,
}

fn sum_dates(
    usage: &TrafficUsage,
    dates: &[String],
    filter: UsageFilter,
) -> TrafficAmount {
    let mut total = TrafficAmount::default();
    for date in dates {
        if let Some(day) = usage.days.get(date) {
            total.add_amount(&day.view_amount(filter));
        }
    }
    total
}

fn day_hourly_complete(day: &TrafficDay) -> bool {
    !day.legacy && (day.total() == 0 || !day.hours.is_empty())
}

pub fn range_total(
    usage: &TrafficUsage,
    range: UsageRange,
    filter: UsageFilter,
    today: &str,
    now_hour: u8,
) -> RangeTotal {
    let dates = recent_dates(today, range);
    let amount = sum_dates(usage, &dates, filter);
    let active_days = dates
        .iter()
        .filter(|date| {
            usage
                .days
                .get(*date)
                .is_some_and(|day| day.view_amount(filter).total() > 0)
        })
        .count();

    let (previous, previous_label) = match range {
        UsageRange::Today => {
            let label = "昨日同时段";
            let yesterday = previous_dates(today, range)
                .and_then(|dates| dates.into_iter().next());
            let previous = (|| {
                let today_day = usage.days.get(today)?;
                let yesterday_date = yesterday?;
                let yesterday_day = usage.days.get(&yesterday_date)?;
                if !day_hourly_complete(today_day) || !day_hourly_complete(yesterday_day) {
                    return None;
                }
                let mut total = TrafficAmount::default();
                for hour in 0..=now_hour.min(23) {
                    total.add_amount(&yesterday_day.hour_amount(hour, filter));
                }
                Some(total)
            })();
            (previous, label)
        }
        UsageRange::Last7 => {
            let previous = previous_dates(today, range)
                .map(|dates| sum_dates(usage, &dates, filter));
            (previous, "前 7 天")
        }
        UsageRange::Last30 => (None, ""),
    };

    RangeTotal {
        amount,
        previous,
        previous_label,
        active_days,
    }
}

pub fn daily_points(
    usage: &TrafficUsage,
    dates: &[String],
    filter: UsageFilter,
) -> Vec<(String, TrafficAmount)> {
    dates
        .iter()
        .map(|date| {
            let amount = usage
                .days
                .get(date)
                .map(|day| day.view_amount(filter))
                .unwrap_or_default();
            (date.clone(), amount)
        })
        .collect()
}

pub fn hourly_points(
    usage: &TrafficUsage,
    day: &str,
    filter: UsageFilter,
) -> Vec<(String, TrafficAmount)> {
    let day_entry = usage.days.get(day);
    (0u8..24)
        .map(|hour| {
            let amount = day_entry
                .map(|entry| entry.hour_amount(hour, filter))
                .unwrap_or_default();
            (format!("{hour:02}:00"), amount)
        })
        .collect()
}

pub fn peak(points: &[(String, TrafficAmount)]) -> Option<(usize, TrafficAmount)> {
    let mut best: Option<(usize, u64)> = None;
    for (index, (_, amount)) in points.iter().enumerate() {
        let total = amount.total();
        if total == 0 {
            continue;
        }
        if best.is_none_or(|(_, best_total)| total > best_total) {
            best = Some((index, total));
        }
    }
    best.map(|(index, _)| (index, points[index].1.clone()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreakdownView {
    pub entries: Vec<(String, TrafficAmount)>,
    pub other: TrafficAmount,
    pub total: TrafficAmount,
}

pub fn breakdown_view(
    usage: &TrafficUsage,
    dates: &[String],
    filter: UsageFilter,
    dim: UsageDimension,
) -> BreakdownView {
    let mut entries: BTreeMap<String, TrafficAmount> = BTreeMap::new();
    let mut other = TrafficAmount::default();
    for date in dates {
        let Some(day) = usage.days.get(date) else {
            continue;
        };
        let breakdown = day.breakdown(dim);
        for (key, amount) in breakdown.entries_view(filter) {
            entries.entry(key).or_default().add_amount(&amount);
        }
        other.add_amount(&breakdown.other_view(filter));
    }
    let entries: Vec<(String, TrafficAmount)> = entries
        .into_iter()
        .filter(|(_, amount)| amount.total() > 0)
        .collect();
    let mut total = other.clone();
    for (_, amount) in &entries {
        total.add_amount(amount);
    }
    BreakdownView {
        entries,
        other,
        total,
    }
}

pub fn hour_breakdown_view(
    usage: &TrafficUsage,
    day: &str,
    hour: u8,
    filter: UsageFilter,
    dim: UsageDimension,
) -> BreakdownView {
    let Some(day_entry) = usage.days.get(day) else {
        return BreakdownView::default();
    };
    let Some(hour_entry) = day_entry.hours.get(&hour) else {
        return BreakdownView::default();
    };
    let breakdown = hour_entry.breakdown(dim);
    let entries: Vec<(String, TrafficAmount)> = breakdown
        .entries_view(filter)
        .into_iter()
        .filter(|(_, amount)| amount.total() > 0)
        .collect();
    let other = breakdown.other_view(filter);
    let mut total = other.clone();
    for (_, amount) in &entries {
        total.add_amount(amount);
    }
    BreakdownView {
        entries,
        other,
        total,
    }
}

fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

pub fn sort_breakdown(rows: &mut Vec<(String, TrafficAmount)>, sort: UsageSort) {
    match sort {
        UsageSort::Total => rows.sort_by(|a, b| {
            b.1.total()
                .cmp(&a.1.total())
                .then_with(|| compare_names(&a.0, &b.0))
        }),
        UsageSort::Download => rows.sort_by(|a, b| {
            b.1.download
                .cmp(&a.1.download)
                .then_with(|| compare_names(&a.0, &b.0))
        }),
        UsageSort::Upload => rows.sort_by(|a, b| {
            b.1.upload
                .cmp(&a.1.upload)
                .then_with(|| compare_names(&a.0, &b.0))
        }),
        UsageSort::Name => rows.sort_by(|a, b| compare_names(&a.0, &b.0)),
    }
}

pub fn entity_series(
    usage: &TrafficUsage,
    dates: &[String],
    filter: UsageFilter,
    dim: UsageDimension,
    key: &str,
) -> Vec<(String, TrafficAmount)> {
    dates
        .iter()
        .map(|date| {
            let amount = usage
                .days
                .get(date)
                .map(|day| day.breakdown(dim).entry_amount(key, filter))
                .unwrap_or_default();
            (date.clone(), amount)
        })
        .collect()
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\r', '\n']) {
        let mut escaped = String::with_capacity(field.len() + 2);
        escaped.push('"');
        for ch in field.chars() {
            if ch == '"' {
                escaped.push('"');
            }
            escaped.push(ch);
        }
        escaped.push('"');
        escaped
    } else {
        field.to_string()
    }
}

fn push_csv_row(out: &mut String, fields: &[String]) {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&csv_escape(field));
    }
    out.push_str("\r\n");
}

pub fn export_csv(usage: &TrafficUsage, dates: &[String], filter: UsageFilter) -> String {
    let mut out = String::new();
    push_csv_row(
        &mut out,
        &[
            "日期".into(),
            "小时".into(),
            "类别".into(),
            "名称".into(),
            "下载字节".into(),
            "上传字节".into(),
        ],
    );
    for date in dates {
        let Some(day) = usage.days.get(date) else {
            continue;
        };
        if !day.hours.is_empty() {
            for &hour in day.hours.keys() {
                let amount = day.hour_amount(hour, filter);
                let label = format!("{hour:02}:00");
                push_csv_row(
                    &mut out,
                    &[
                        date.clone(),
                        hour.to_string(),
                        "时段".into(),
                        label,
                        amount.download.to_string(),
                        amount.upload.to_string(),
                    ],
                );
            }
        }
        let total = day.view_amount(filter);
        push_csv_row(
            &mut out,
            &[
                date.clone(),
                String::new(),
                "合计".into(),
                String::new(),
                total.download.to_string(),
                total.upload.to_string(),
            ],
        );
        for dim in [
            UsageDimension::Nodes,
            UsageDimension::Apps,
            UsageDimension::Domains,
        ] {
            let view = breakdown_view(usage, std::slice::from_ref(date), filter, dim);
            for (name, amount) in &view.entries {
                push_csv_row(
                    &mut out,
                    &[
                        date.clone(),
                        String::new(),
                        dim.label().into(),
                        name.clone(),
                        amount.download.to_string(),
                        amount.upload.to_string(),
                    ],
                );
            }
            if view.other.total() > 0 {
                push_csv_row(
                    &mut out,
                    &[
                        date.clone(),
                        String::new(),
                        dim.label().into(),
                        "其他".into(),
                        view.other.download.to_string(),
                        view.other.upload.to_string(),
                    ],
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    fn sample(
        node: &str,
        app: &str,
        domain: &str,
        download: u64,
        upload: u64,
        direct: bool,
    ) -> TrafficSample {
        TrafficSample {
            node: node.into(),
            app: app.into(),
            domain: domain.into(),
            download,
            upload,
            direct,
        }
    }

    fn delta(total_download: u64, total_upload: u64, samples: Vec<TrafficSample>) -> TrafficDelta {
        TrafficDelta {
            total: TrafficAmount {
                download: total_download,
                upload: total_upload,
            },
            samples,
        }
    }

    fn hourly_sum(day: &TrafficDay, filter: UsageFilter) -> TrafficAmount {
        let mut total = TrafficAmount::default();
        for hour in 0..24 {
            total.add_amount(&day.hour_amount(hour, filter));
        }
        total
    }

    #[test]
    fn observe_keeps_day_hours_and_breakdowns_in_sync() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-23",
            9,
            &delta(
                150,
                30,
                vec![sample("HK 01", "chrome.exe", "example.com", 100, 20, false)],
            ),
        );
        usage.observe(
            "2026-12-23",
            9,
            &delta(
                50,
                10,
                vec![sample("HK 01", "chrome.exe", "other.com", 50, 10, false)],
            ),
        );
        let day = &usage.days["2026-12-23"];
        assert_eq!((day.download, day.upload), (200, 40));
        assert_eq!(day.total(), 240);
        assert_eq!(day.nodes.total_view(UsageFilter::All).total(), 240);
        assert_eq!(day.apps.total_view(UsageFilter::All).total(), 240);
        assert_eq!(day.domains.total_view(UsageFilter::All).total(), 240);
        assert_eq!(hourly_sum(day, UsageFilter::All).total(), 240);
        assert_eq!(day.domains.entry_amount("example.com", UsageFilter::All).total(), 120);
        assert_eq!(usage.total().total(), 240);
    }

    #[test]
    fn kernel_total_above_observed_fills_other_in_all_dimensions() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-23",
            10,
            &delta(
                1000,
                200,
                vec![sample("HK 01", "chrome.exe", "example.com", 300, 50, false)],
            ),
        );
        let day = &usage.days["2026-12-23"];
        let expected_other = TrafficAmount {
            download: 700,
            upload: 150,
        };
        for breakdown in [&day.nodes, &day.apps, &day.domains] {
            assert_eq!(breakdown.other, expected_other);
            assert_eq!(
                breakdown.total_view(UsageFilter::All),
                day.amount()
            );
            assert_eq!(
                breakdown.other_view(UsageFilter::All),
                expected_other
            );
        }
        assert_eq!(day.hours[&10].download, 1000);
        assert_eq!(day.hours[&10].upload, 200);
        assert_eq!(hourly_sum(day, UsageFilter::All), day.amount());
    }

    #[test]
    fn all_missed_poll_is_recorded_from_kernel_totals() {
        let mut usage = TrafficUsage::default();
        usage.observe("2026-12-23", 11, &delta(4096, 1024, Vec::new()));
        let day = &usage.days["2026-12-23"];
        assert_eq!(day.amount().total(), 5120);
        assert_eq!(day.nodes.other.total(), 5120);
        assert_eq!(day.apps.other.total(), 5120);
        assert_eq!(day.domains.other.total(), 5120);
        assert_eq!(day.nodes.entries.len(), 0);
        assert_eq!(day.hours[&11].download, 4096);
    }

    #[test]
    fn observed_above_kernel_total_uses_observed_and_never_underflows() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-23",
            12,
            &delta(
                10,
                5,
                vec![sample("HK 01", "app.exe", "host", 80, 20, false)],
            ),
        );
        let day = &usage.days["2026-12-23"];
        assert_eq!(day.download, 80);
        assert_eq!(day.upload, 20);
        assert_eq!(day.nodes.other.total(), 0);
        assert_eq!(day.nodes.total_view(UsageFilter::All).total(), 100);
        assert_eq!(day.hours[&12].download, 80);
    }

    #[test]
    fn tracker_reports_deltas_and_handles_restart_and_reset() {
        let mut tracker = TrafficTracker::default();
        let conn = Connection {
            id: "a".into(),
            download: 100,
            upload: 10,
            chains: vec!["HK 01".into()],
            metadata: ConnMetadata {
                process: "C:\\Apps\\chrome.exe".into(),
                host: "example.com".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut conns = Connections {
            download_total: 1000,
            upload_total: 100,
            connections: vec![conn],
        };
        let first = tracker.sample(&conns);
        assert_eq!(first.total.total(), 1100);
        assert_eq!(first.samples.len(), 1);
        assert_eq!(first.samples[0].download, 100);
        assert_eq!(first.samples[0].node, "HK 01");
        assert!(!first.samples[0].direct);

        conns.download_total = 1500;
        conns.upload_total = 130;
        conns.connections[0].download = 250;
        conns.connections[0].upload = 20;
        let second = tracker.sample(&conns);
        assert_eq!(second.total.download, 500);
        assert_eq!(second.total.upload, 30);
        assert_eq!(second.samples[0].download, 150);
        assert_eq!(second.samples[0].upload, 10);

        // A shrink means the kernel restarted; the new total is used as-is.
        conns.download_total = 50;
        conns.upload_total = 5;
        conns.connections[0].download = 30;
        conns.connections[0].upload = 2;
        let restarted = tracker.sample(&conns);
        assert_eq!(restarted.total.download, 50);
        assert_eq!(restarted.total.upload, 5);
        assert_eq!(restarted.samples[0].download, 30);

        // No change still advances marks and yields no samples.
        let idle = tracker.sample(&conns);
        assert_eq!(idle.total.total(), 0);
        assert!(idle.samples.is_empty());

        tracker.reset();
        let after_reset = tracker.sample(&conns);
        assert_eq!(after_reset.total.download, 50);
        assert_eq!(after_reset.samples[0].download, 30);
    }

    #[test]
    fn prune_moves_dropped_entries_and_direct_into_other_preserving_invariants() {
        let mut usage = TrafficUsage::default();
        let samples = vec![
            sample("node-a", "app", "host-a", 10, 0, false),
            sample("DIRECT", "app", "host-b", 5, 0, true),
            sample("node-b", "app", "host-c", 30, 0, false),
        ];
        usage.observe("2026-12-23", 8, &delta(45, 0, samples));
        usage.observe(
            "2026-12-23",
            9,
            &delta(
                7,
                0,
                vec![sample("DIRECT", "app", "host-d", 7, 0, true)],
            ),
        );
        let all_before = usage.days["2026-12-23"].nodes.total_view(UsageFilter::All);
        let proxy_before =
            usage.days["2026-12-23"].nodes.total_view(UsageFilter::ProxyOnly);
        usage.prune(30, 1);
        let day = &usage.days["2026-12-23"];
        assert_eq!(day.nodes.entries.len(), 1);
        assert!(day.nodes.entries.contains_key("node-b"));
        assert_eq!(day.nodes.other.total(), 15 + 7);
        assert_eq!(day.nodes.other_direct.total(), 5 + 7);
        assert_eq!(day.nodes.total_view(UsageFilter::All), all_before);
        assert_eq!(day.nodes.total_view(UsageFilter::ProxyOnly), proxy_before);
        assert_eq!(day.nodes.total_view(UsageFilter::All), day.amount());
        assert_eq!(
            day.nodes.total_view(UsageFilter::ProxyOnly),
            day.view_amount(UsageFilter::ProxyOnly)
        );
    }

    #[test]
    fn prune_keeps_newest_days_and_largest_entries() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-01-01",
            0,
            &delta(2, 2, vec![sample("old", "app", "host", 1, 1, false)]),
        );
        usage.observe(
            "2026-01-02",
            0,
            &delta(4, 4, vec![sample("new", "app", "host", 2, 2, false)]),
        );
        for index in 0..5 {
            usage.observe(
                "2026-01-03",
                index as u8,
                &delta(
                    (index + 1) as u64,
                    0,
                    vec![sample(
                        &format!("node-{index}"),
                        "app",
                        "host",
                        index + 1,
                        0,
                        false,
                    )],
                ),
            );
        }
        usage.prune(2, 2);
        assert!(!usage.days.contains_key("2026-01-01"));
        assert!(usage.days.contains_key("2026-01-03"));
        let day = &usage.days["2026-01-03"];
        assert_eq!(day.nodes.entries.len(), 2);
        assert!(day.nodes.entries.contains_key("node-4"));
        assert!(day.nodes.entries.contains_key("node-3"));
        assert_eq!(day.nodes.other.download, 1 + 2 + 3);
    }

    #[test]
    fn legacy_migration_and_reload_do_not_double_count() {
        let legacy_json = r#"{
            "days": {
                "2026-12-20": {
                    "download": 1000,
                    "upload": 200,
                    "nodes": {"HK 01": {"download": 600, "upload": 100}},
                    "apps": {"chrome.exe": {"download": 900, "upload": 200}},
                    "domains": {"a.com": {"download": 1000, "upload": 200}}
                }
            }
        }"#;
        let mut usage: TrafficUsage = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(usage.version, 0);
        usage.migrate();
        assert_eq!(usage.version, USAGE_SCHEMA_VERSION);
        let day = &usage.days["2026-12-20"];
        assert!(day.legacy);
        assert_eq!(day.nodes.other, TrafficAmount { download: 400, upload: 100 });
        assert_eq!(day.apps.other, TrafficAmount { download: 100, upload: 0 });
        assert_eq!(day.domains.other, TrafficAmount::default());
        for breakdown in [&day.nodes, &day.apps, &day.domains] {
            assert_eq!(
                breakdown.total_view(UsageFilter::All),
                TrafficAmount { download: 1000, upload: 200 }
            );
        }

        let dir = std::env::temp_dir().join(format!(
            "myhomo-usage-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        save_usage(&dir, &usage).unwrap();
        let saved = fs::read_to_string(dir.join("usage.json")).unwrap();
        assert!(saved.contains(&format!("\"version\":{USAGE_SCHEMA_VERSION}")));
        let reloaded = load_usage(&dir);
        let day = &reloaded.days["2026-12-20"];
        assert!(day.legacy);
        assert_eq!(day.amount(), TrafficAmount { download: 1000, upload: 200 });
        assert_eq!(day.nodes.other, TrafficAmount { download: 400, upload: 100 });
        assert_eq!(reloaded.total(), TrafficAmount { download: 1000, upload: 200 });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn date_math_handles_month_and_leap_boundaries() {
        assert_eq!(
            recent_dates("2024-03-01", UsageRange::Today),
            vec!["2024-03-01"]
        );
        assert_eq!(
            recent_dates("2024-03-01", UsageRange::Last7),
            vec![
                "2024-02-24",
                "2024-02-25",
                "2024-02-26",
                "2024-02-27",
                "2024-02-28",
                "2024-02-29",
                "2024-03-01",
            ]
        );
        assert_eq!(
            previous_dates("2024-03-01", UsageRange::Today),
            Some(vec!["2024-02-29".to_string()])
        );
        assert_eq!(
            recent_dates("2023-03-01", UsageRange::Last7)[0],
            "2023-02-23"
        );
        assert_eq!(previous_dates("2026-12-24", UsageRange::Last30), None);
        let prev7 = previous_dates("2026-12-24", UsageRange::Last7).unwrap();
        assert_eq!(prev7.len(), 7);
        assert_eq!(prev7.first().unwrap(), "2026-12-11");
        assert_eq!(prev7.last().unwrap(), "2026-12-17");
        assert_eq!(recent_dates("2026-12-24", UsageRange::Last30).len(), 30);
    }

    #[test]
    fn range_total_compares_previous_periods_and_respects_legacy() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-23",
            8,
            &delta(100, 0, vec![sample("HK", "app", "a.com", 100, 0, false)]),
        );
        usage.observe(
            "2026-12-23",
            9,
            &delta(300, 0, vec![sample("HK", "app", "a.com", 300, 0, false)]),
        );
        usage.observe(
            "2026-12-24",
            8,
            &delta(200, 0, vec![sample("HK", "app", "a.com", 200, 0, false)]),
        );
        let today = range_total(
            &usage,
            UsageRange::Today,
            UsageFilter::All,
            "2026-12-24",
            9,
        );
        assert_eq!(today.amount.total(), 200);
        assert_eq!(today.previous.unwrap().total(), 400);
        assert_eq!(today.previous_label, "昨日同时段");
        assert_eq!(today.active_days, 1);

        // Yesterday legacy makes the same-slot comparison unavailable.
        usage.days.get_mut("2026-12-23").unwrap().legacy = true;
        let legacy = range_total(
            &usage,
            UsageRange::Today,
            UsageFilter::All,
            "2026-12-24",
            9,
        );
        assert!(legacy.previous.is_none());
        assert_eq!(legacy.amount.total(), 200);

        let week = range_total(
            &usage,
            UsageRange::Last7,
            UsageFilter::All,
            "2026-12-24",
            9,
        );
        assert_eq!(week.amount.total(), 600);
        assert_eq!(week.previous.unwrap().total(), 0);
        assert_eq!(week.previous_label, "前 7 天");
        assert_eq!(week.active_days, 2);

        let month = range_total(
            &usage,
            UsageRange::Last30,
            UsageFilter::All,
            "2026-12-24",
            9,
        );
        assert!(month.previous.is_none());
        assert_eq!(month.previous_label, "");
    }

    #[test]
    fn proxy_views_subtract_direct_per_key_and_in_hours() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-24",
            8,
            &delta(
                100,
                20,
                vec![
                    sample("HK", "app", "a.com", 60, 10, false),
                    sample("HK", "app", "a.com", 20, 4, false),
                    sample("DIRECT", "app", "a.com", 20, 6, true),
                ],
            ),
        );
        let day = &usage.days["2026-12-24"];
        let proxy = day.view_amount(UsageFilter::ProxyOnly);
        assert_eq!(proxy, TrafficAmount { download: 80, upload: 14 });
        for dim in [
            UsageDimension::Nodes,
            UsageDimension::Apps,
            UsageDimension::Domains,
        ] {
            assert_eq!(
                day.breakdown(dim).total_view(UsageFilter::ProxyOnly),
                proxy
            );
        }
        assert_eq!(
            day.nodes.entry_amount("DIRECT", UsageFilter::ProxyOnly),
            TrafficAmount::default()
        );
        assert_eq!(
            day.domains.entry_amount("a.com", UsageFilter::ProxyOnly),
            proxy
        );
        assert_eq!(
            day.hour_amount(8, UsageFilter::ProxyOnly),
            proxy
        );
        assert_eq!(hourly_sum(day, UsageFilter::ProxyOnly), proxy);
        assert_eq!(day.hours[&8].direct_download, 20);
        assert_eq!(day.hours[&8].direct_upload, 6);

        let points = hourly_points(&usage, "2026-12-24", UsageFilter::ProxyOnly);
        assert_eq!(points.len(), 24);
        assert_eq!(points[8].0, "08:00");
        assert_eq!(points[8].1, proxy);
        let peak = peak(&points).unwrap();
        assert_eq!(peak.0, 8);
        assert_eq!(peak.1, proxy);
    }

    #[test]
    fn breakdown_view_and_entity_series_aggregate_dates() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-23",
            8,
            &delta(
                100,
                0,
                vec![
                    sample("HK", "app", "a.com", 70, 0, false),
                    sample("DIRECT", "app", "b.com", 30, 0, true),
                ],
            ),
        );
        usage.observe(
            "2026-12-24",
            8,
            &delta(
                50,
                0,
                vec![sample("HK", "app", "a.com", 50, 0, false)],
            ),
        );
        let dates = vec!["2026-12-23".to_string(), "2026-12-24".to_string()];
        let view = breakdown_view(
            &usage,
            &dates,
            UsageFilter::ProxyOnly,
            UsageDimension::Domains,
        );
        assert_eq!(view.entries.len(), 1);
        assert_eq!(view.entries[0].0, "a.com");
        assert_eq!(view.entries[0].1.total(), 120);
        assert_eq!(view.other.total(), 0);
        assert_eq!(view.total.total(), 120);

        let series = entity_series(
            &usage,
            &dates,
            UsageFilter::ProxyOnly,
            UsageDimension::Domains,
            "a.com",
        );
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].0, "2026-12-23");
        assert_eq!(series[0].1.total(), 70);
        assert_eq!(series[1].1.total(), 50);

        let points = daily_points(&usage, &dates, UsageFilter::All);
        assert_eq!(points[0].1.total(), 100);
        assert_eq!(points[1].1.total(), 50);
        let zero = daily_points(
            &usage,
            &["2026-12-25".to_string()],
            UsageFilter::All,
        );
        assert_eq!(zero[0].1.total(), 0);
    }

    #[test]
    fn sort_breakdown_orders_by_amount_and_case_insensitive_name() {
        let mut rows = vec![
            ("beta".to_string(), TrafficAmount { download: 10, upload: 20 }),
            ("Alpha".to_string(), TrafficAmount { download: 10, upload: 20 }),
            ("gamma".to_string(), TrafficAmount { download: 100, upload: 0 }),
        ];
        sort_breakdown(&mut rows, UsageSort::Total);
        assert_eq!(rows[0].0, "gamma");
        assert_eq!(rows[1].0, "Alpha");
        assert_eq!(rows[2].0, "beta");
        sort_breakdown(&mut rows, UsageSort::Name);
        assert_eq!(rows[0].0, "Alpha");
        assert_eq!(rows[1].0, "beta");
        assert_eq!(rows[2].0, "gamma");
        sort_breakdown(&mut rows, UsageSort::Download);
        assert_eq!(rows[0].0, "gamma");
        sort_breakdown(&mut rows, UsageSort::Upload);
        assert_eq!(rows[0].0, "Alpha");
    }

    #[test]
    fn observe_records_hour_breakdowns_with_proxy_and_other_invariants() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-24",
            8,
            &delta(
                100,
                20,
                vec![
                    sample("HK", "app", "a.com", 60, 10, false),
                    sample("HK", "app", "b.com", 20, 4, false),
                    sample("DIRECT", "app", "a.com", 20, 6, true),
                ],
            ),
        );
        usage.observe(
            "2026-12-24",
            9,
            &delta(
                50,
                5,
                vec![sample("HK", "app", "c.com", 20, 0, false)],
            ),
        );
        let day = &usage.days["2026-12-24"];
        let hour8 = &day.hours[&8];
        assert_eq!(hour8.total(), 120);
        for dim in [
            UsageDimension::Nodes,
            UsageDimension::Apps,
            UsageDimension::Domains,
        ] {
            assert_eq!(
                hour8.breakdown(dim).total_view(UsageFilter::All),
                TrafficAmount { download: 100, upload: 20 }
            );
            assert_eq!(
                hour8.breakdown(dim).total_view(UsageFilter::ProxyOnly),
                day.hour_amount(8, UsageFilter::ProxyOnly)
            );
            assert_eq!(
                day.breakdown(dim).total_view(UsageFilter::All),
                day.amount()
            );
        }
        assert_eq!(
            hour8.domains.entry_amount("a.com", UsageFilter::ProxyOnly),
            TrafficAmount { download: 60, upload: 10 }
        );
        assert_eq!(
            hour8.nodes.entry_amount("DIRECT", UsageFilter::ProxyOnly),
            TrafficAmount::default()
        );
        assert!(day.hour_breakdown_available(8, UsageFilter::All));
        assert!(day.hour_breakdown_available(8, UsageFilter::ProxyOnly));

        let hour9 = &day.hours[&9];
        assert_eq!(hour9.nodes.other, TrafficAmount { download: 30, upload: 5 });
        assert_eq!(hour9.nodes.total_view(UsageFilter::All), day.hour_amount(9, UsageFilter::All));
        assert!(day.hour_breakdown_available(9, UsageFilter::All));
    }

    #[test]
    fn hour_breakdown_view_limits_rows_to_the_selected_hour() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-24",
            8,
            &delta(
                60,
                0,
                vec![
                    sample("HK", "chrome.exe", "a.com", 40, 0, false),
                    sample("DIRECT", "code.exe", "b.com", 20, 0, true),
                ],
            ),
        );
        usage.observe(
            "2026-12-24",
            9,
            &delta(
                30,
                0,
                vec![sample("HK", "other.exe", "c.com", 30, 0, false)],
            ),
        );
        let view = hour_breakdown_view(
            &usage,
            "2026-12-24",
            8,
            UsageFilter::All,
            UsageDimension::Apps,
        );
        assert_eq!(view.entries.len(), 2);
        assert!(view.entries.iter().all(|(name, _)| name != "other.exe"));
        assert_eq!(view.total.total(), 60);
        let proxy = hour_breakdown_view(
            &usage,
            "2026-12-24",
            8,
            UsageFilter::ProxyOnly,
            UsageDimension::Apps,
        );
        assert_eq!(proxy.entries.len(), 1);
        assert_eq!(proxy.entries[0].0, "chrome.exe");
        assert_eq!(proxy.total.total(), 40);
        let missing = hour_breakdown_view(
            &usage,
            "2026-12-24",
            10,
            UsageFilter::All,
            UsageDimension::Apps,
        );
        assert_eq!(missing.total.total(), 0);
    }

    #[test]
    fn prune_keeps_hour_breakdown_invariants_with_other() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-24",
            8,
            &delta(
                45,
                0,
                vec![
                    sample("node-a", "app", "host-a", 10, 0, false),
                    sample("DIRECT", "app", "host-b", 5, 0, true),
                    sample("node-b", "app", "host-c", 30, 0, false),
                ],
            ),
        );
        usage.observe(
            "2026-12-24",
            9,
            &delta(
                7,
                0,
                vec![sample("DIRECT", "app", "host-d", 7, 0, true)],
            ),
        );
        let all_before = usage.days["2026-12-24"].hours[&8].nodes.total_view(UsageFilter::All);
        let proxy_before = usage.days["2026-12-24"].hours[&8].nodes.total_view(UsageFilter::ProxyOnly);
        usage.prune(30, 1);
        let day = &usage.days["2026-12-24"];
        let hour8 = &day.hours[&8];
        assert_eq!(hour8.nodes.entries.len(), 1);
        assert_eq!(hour8.nodes.other.total(), 15);
        assert_eq!(hour8.nodes.other_direct.total(), 5);
        assert_eq!(hour8.nodes.total_view(UsageFilter::All), all_before);
        assert_eq!(hour8.nodes.total_view(UsageFilter::ProxyOnly), proxy_before);
        assert_eq!(
            hour8.nodes.total_view(UsageFilter::All),
            day.hour_amount(8, UsageFilter::All)
        );
        assert_eq!(
            hour8.nodes.total_view(UsageFilter::ProxyOnly),
            day.hour_amount(8, UsageFilter::ProxyOnly)
        );
        assert!(day.hour_breakdown_available(8, UsageFilter::All));
    }

    #[test]
    fn v2_data_migrates_without_legacy_marking_or_hour_breakdowns() {
        let v2_json = r#"{
            "version": 2,
            "days": {
                "2026-12-20": {
                    "download": 1000,
                    "upload": 200,
                    "hours": {
                        "8": {
                            "download": 400,
                            "upload": 80,
                            "direct_download": 100,
                            "direct_upload": 20
                        }
                    },
                    "nodes": {
                        "entries": {"HK": {"download": 600, "upload": 100}},
                        "direct": {},
                        "other": {"download": 400, "upload": 100},
                        "other_direct": {"download": 0, "upload": 0}
                    },
                    "apps": {
                        "entries": {"chrome.exe": {"download": 1000, "upload": 200}},
                        "direct": {},
                        "other": {"download": 0, "upload": 0},
                        "other_direct": {"download": 0, "upload": 0}
                    },
                    "domains": {
                        "entries": {"a.com": {"download": 1000, "upload": 200}},
                        "direct": {},
                        "other": {"download": 0, "upload": 0},
                        "other_direct": {"download": 0, "upload": 0}
                    }
                }
            }
        }"#;
        let mut usage: TrafficUsage = serde_json::from_str(v2_json).unwrap();
        usage.migrate();
        assert_eq!(usage.version, USAGE_SCHEMA_VERSION);
        let day = &usage.days["2026-12-20"];
        assert!(!day.legacy);
        assert_eq!(day.nodes.entry_amount("HK", UsageFilter::All).total(), 700);
        assert_eq!(day.hour_amount(8, UsageFilter::All).total(), 480);
        assert!(!day.hour_breakdown_available(8, UsageFilter::All));
        assert_eq!(
            hour_breakdown_view(
                &usage,
                "2026-12-20",
                8,
                UsageFilter::All,
                UsageDimension::Nodes,
            )
            .total
            .total(),
            0
        );
    }

    #[test]
    fn retain_hour_breakdowns_keeps_only_current_day_details() {
        let mut usage = TrafficUsage::default();
        for day in ["2026-12-23", "2026-12-24"] {
            usage.observe(
                day,
                8,
                &delta(10, 0, vec![sample("HK", "app", "a.com", 10, 0, false)]),
            );
        }
        usage.retain_hour_breakdowns("2026-12-24");
        for (date, keep) in [("2026-12-23", false), ("2026-12-24", true)] {
            let day = &usage.days[date];
            let hour = &day.hours[&8];
            assert_eq!(day.hour_amount(8, UsageFilter::All).total(), 10);
            assert_eq!(
                hour.nodes.total_view(UsageFilter::All).total(),
                if keep { 10 } else { 0 }
            );
            assert_eq!(day.nodes.total_view(UsageFilter::All).total(), 10);
        }
    }

    #[test]
    fn export_csv_escapes_fields_and_includes_other() {
        let mut usage = TrafficUsage::default();
        usage.observe(
            "2026-12-24",
            7,
            &delta(
                50,
                5,
                vec![sample(
                    "HK, \"01\"",
                    "app",
                    "a.com",
                    20,
                    0,
                    false,
                )],
            ),
        );
        let csv = export_csv(
            &usage,
            &["2026-12-24".to_string()],
            UsageFilter::All,
        );
        assert!(csv.starts_with("日期,小时,类别,名称,下载字节,上传字节\r\n"));
        assert!(csv.ends_with("\r\n"));
        assert!(csv.contains("2026-12-24,7,时段,07:00,50,5\r\n"));
        assert!(csv.contains("2026-12-24,,合计,,50,5\r\n"));
        assert!(csv.contains("\"HK, \"\"01\"\"\""));
        assert!(csv.contains(",其他,30,5\r\n"));
        let lines: Vec<&str> = csv.trim_end_matches("\r\n").split("\r\n").collect();
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| !line.is_empty()));
    }
}
