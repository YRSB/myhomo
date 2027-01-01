//! 地理数据文件（GeoIP / GeoSite / MMDB）的设置、状态与下载。
//!
//! 文件落在数据目录根部，使用 Concord 内核实际读取的名字：`geoip.dat`、
//! `GeoSite.dat`、`geoip.metadb`（内核下载 MMDB 的目标名）。下载方只有一个：
//! 本模块，运行配置里把内核自带的 `geo-auto-update` 关闭，避免双写。
//! 更新时间与大小以文件本身为准（`fs::metadata`），不在设置里重复存一份。

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::net::{build_client, DownloadPrefs, HttpClientConfig};

/// 地理数据的三种类型；`as_str` 同时是 `geox-url` 的键名。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeoKind {
    Geoip,
    Geosite,
    Mmdb,
}

impl GeoKind {
    pub const ALL: [Self; 3] = [Self::Geoip, Self::Geosite, Self::Mmdb];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Geoip => "geoip",
            Self::Geosite => "geosite",
            Self::Mmdb => "mmdb",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Geoip => "GeoIP",
            Self::Geosite => "GeoSite",
            Self::Mmdb => "MMDB",
        }
    }

    /// 数据目录里的文件名（内核实际读取的名字）。
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Geoip => "geoip.dat",
            Self::Geosite => "GeoSite.dat",
            Self::Mmdb => "geoip.metadb",
        }
    }

    pub fn default_url(self) -> &'static str {
        match self {
            Self::Geoip => {
                "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.dat"
            }
            Self::Geosite => {
                "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geosite.dat"
            }
            Self::Mmdb => {
                "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb"
            }
        }
    }

    /// 在按类型索引的数组中的位置。
    pub fn index(self) -> usize {
        match self {
            Self::Geoip => 0,
            Self::Geosite => 1,
            Self::Mmdb => 2,
        }
    }

    pub fn file_path(self, data_dir: &Path) -> PathBuf {
        data_dir.join(self.file_name())
    }
}

/// 一种地理数据文件的设置：下载地址。是否自动更新由 [`GeoDataSettings`] 全局控制。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeoFileSettings {
    pub url: String,
}

impl GeoFileSettings {
    pub fn for_kind(kind: GeoKind) -> Self {
        Self {
            url: kind.default_url().to_string(),
        }
    }

    /// 地址为空时回退到默认地址，保证下发给内核的 `geox-url` 永远可下载。
    pub fn url_or_default(&self, kind: GeoKind) -> String {
        let url = self.url.trim();
        if url.is_empty() {
            kind.default_url().to_string()
        } else {
            url.to_string()
        }
    }
}

impl Default for GeoFileSettings {
    fn default() -> Self {
        Self::for_kind(GeoKind::Geoip)
    }
}

/// 全部地理数据设置：三种文件各一份，外加共同的自动更新开关与间隔（小时）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeoDataSettings {
    pub geoip: GeoFileSettings,
    pub geosite: GeoFileSettings,
    pub mmdb: GeoFileSettings,
    pub auto_update: bool,
    pub interval_hours: u32,
}

impl Default for GeoDataSettings {
    fn default() -> Self {
        Self {
            geoip: GeoFileSettings::for_kind(GeoKind::Geoip),
            geosite: GeoFileSettings::for_kind(GeoKind::Geosite),
            mmdb: GeoFileSettings::for_kind(GeoKind::Mmdb),
            auto_update: true,
            interval_hours: 24,
        }
    }
}

impl GeoDataSettings {
    pub fn get(&self, kind: GeoKind) -> &GeoFileSettings {
        match kind {
            GeoKind::Geoip => &self.geoip,
            GeoKind::Geosite => &self.geosite,
            GeoKind::Mmdb => &self.mmdb,
        }
    }

    pub fn get_mut(&mut self, kind: GeoKind) -> &mut GeoFileSettings {
        match kind {
            GeoKind::Geoip => &mut self.geoip,
            GeoKind::Geosite => &mut self.geosite,
            GeoKind::Mmdb => &mut self.mmdb,
        }
    }

    /// 旧设置缺字段时补齐：空地址回默认，间隔至少 1 小时。
    pub fn normalize(&mut self) {
        for kind in GeoKind::ALL {
            let file = self.get_mut(kind);
            let url = file.url.trim().to_string();
            file.url = if url.is_empty() {
                file.url_or_default(kind)
            } else {
                url
            };
        }
        if self.interval_hours == 0 {
            self.interval_hours = 24;
        }
    }
}

/// 一种地理数据文件当前在磁盘上的状态，界面直接展示这份数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeoFileStatus {
    pub kind: GeoKind,
    pub url: String,
    /// 文件大小（字节）；文件不存在时为 `None`。
    pub size: Option<u64>,
    /// 上次更新时间（Unix 秒，取文件修改时间）；不存在时为 `None`。
    pub modified_at: Option<u64>,
}

impl GeoFileStatus {
    pub fn stat(data_dir: &Path, kind: GeoKind, settings: &GeoFileSettings) -> Self {
        let (size, modified_at) = match fs::metadata(kind.file_path(data_dir)) {
            Ok(meta) if meta.is_file() => (
                Some(meta.len()),
                meta.modified()
                    .ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
            ),
            _ => (None, None),
        };
        Self {
            kind,
            url: settings.url_or_default(kind),
            size,
            modified_at,
        }
    }

    /// 是否到期：文件缺失，或距上次更新已超过间隔。自动更新总开关由调用方判断。
    pub fn is_due(&self, now: u64, interval_hours: u32) -> bool {
        match self.modified_at {
            None => true,
            Some(at) => now.saturating_sub(at) >= u64::from(interval_hours.max(1)) * 3600,
        }
    }
}

/// 校验用户填写的下载地址，返回规整后的地址。空地址恢复默认地址。
pub fn validate_geo_url(kind: GeoKind, raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(kind.default_url().to_string());
    }
    let parsed =
        reqwest::Url::parse(url).map_err(|e| format!("{} 地址无效：{e}", kind.label()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("{} 地址必须使用 http 或 https", kind.label()));
    }
    if parsed.host_str().is_none() {
        return Err(format!("{} 地址缺主机名", kind.label()));
    }
    Ok(url.to_string())
}

/// 下载一种地理数据文件并原子替换到数据目录，返回新文件大小。
/// 先写同目录临时文件再改名：中断不会留下半截文件，下次下载直接覆盖临时文件。
pub fn download_geo_file(
    data_dir: &Path,
    kind: GeoKind,
    url: &str,
    prefs: &DownloadPrefs,
) -> Result<u64, String> {
    let url = validate_geo_url(kind, url)?;
    let client = build_client(
        &HttpClientConfig::download(prefs, Duration::from_secs(120)),
        "创建下载客户端失败",
    )?;
    let mut resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("下载{}失败：{e}", kind.label()))?;
    if !resp.status().is_success() {
        return Err(format!(
            "下载{}失败：HTTP {}",
            kind.label(),
            resp.status().as_u16()
        ));
    }
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    if let Some(len) = resp.content_length()
        && (len == 0 || len > MAX_BYTES)
    {
        return Err(format!("下载的{}文件大小异常", kind.label()));
    }
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let target = kind.file_path(data_dir);
    let tmp = data_dir.join(format!(".{}.download", kind.file_name()));
    // 直接按块写进临时文件，不把整个文件读进内存。
    let size = stream_response_to_file(&mut resp, &tmp, kind)?;
    if fs::rename(&tmp, &target).is_err() {
        // Windows 下目标被占用（如内核正映射着 MMDB）时先删目标再改名；
        // 删不掉就如实报错，临时文件留待下次覆盖。
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target)
            .map_err(|e| format!("替换{}文件失败：{e}（内核运行中可能占用了该文件）", kind.label()))?;
    }
    Ok(size)
}

/// 把响应正文分块写入 `tmp`，返回字节数；空响应或超过上限时删除临时文件。
fn stream_response_to_file(
    resp: &mut reqwest::blocking::Response,
    tmp: &Path,
    kind: GeoKind,
) -> Result<u64, String> {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    const CHUNK: usize = 64 * 1024;
    let mut file = fs::File::create(tmp)
        .map_err(|e| format!("写入{}临时文件失败：{e}", kind.label()))?;
    let mut buf = [0u8; CHUNK];
    let mut size: u64 = 0;
    loop {
        let read = match resp.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => {
                drop(file);
                let _ = fs::remove_file(tmp);
                return Err(format!("读取{}内容失败：{error}", kind.label()));
            }
        };
        size += read as u64;
        if size > MAX_BYTES {
            drop(file);
            let _ = fs::remove_file(tmp);
            return Err(format!("下载的{}文件大小异常", kind.label()));
        }
        if let Err(error) = file.write_all(&buf[..read]) {
            drop(file);
            let _ = fs::remove_file(tmp);
            return Err(format!("写入{}临时文件失败：{error}", kind.label()));
        }
    }
    drop(file);
    if size == 0 {
        let _ = fs::remove_file(tmp);
        return Err(format!("下载的{}文件大小异常", kind.label()));
    }
    Ok(size)
}

/// 读取数据目录的 GeoSite.dat，按分类统计条目数（键为大写分类名）。
/// 文件缺失或损坏时返回空表。内核启动时加载同一文件，口径与内核一致。
pub fn geosite_rule_counts(data_dir: &Path) -> HashMap<String, u64> {
    match fs::read(GeoKind::Geosite.file_path(data_dir)) {
        Ok(bytes) => parse_geosite_counts(&bytes),
        Err(_) => HashMap::new(),
    }
}

/// 解析 GeoSite 数据的 protobuf 线格式：`GeoSiteList` 的每个 `entry` 是一个
/// 分类，其 `domain` 字段出现次数即该分类的规则条目数。损坏的尾部直接停下。
pub fn parse_geosite_counts(bytes: &[u8]) -> HashMap<String, u64> {
    let mut counts = HashMap::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let Some((field, wire, next)) = read_field_header(bytes, pos) else {
            break;
        };
        if field == 1 && wire == 2 {
            let Some((payload, after)) = read_len_delimited(bytes, next) else {
                break;
            };
            if let Some((code, count)) = parse_geosite_entry(payload) {
                counts.insert(code, count);
            }
            pos = after;
        } else {
            let Some(after) = skip_field(bytes, next, wire) else {
                break;
            };
            pos = after;
        }
    }
    counts
}

fn parse_geosite_entry(bytes: &[u8]) -> Option<(String, u64)> {
    let mut code: Option<String> = None;
    let mut count: u64 = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        let (field, wire, next) = read_field_header(bytes, pos)?;
        match (field, wire) {
            (1, 2) => {
                let (payload, after) = read_len_delimited(bytes, next)?;
                code = Some(String::from_utf8_lossy(payload).trim().to_uppercase());
                pos = after;
            }
            (2, 2) => {
                let (_, after) = read_len_delimited(bytes, next)?;
                count += 1;
                pos = after;
            }
            _ => pos = skip_field(bytes, next, wire)?,
        }
    }
    code.map(|code| (code, count))
}

fn read_varint(bytes: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(pos)?;
        pos += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some((value, pos));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

fn read_field_header(bytes: &[u8], pos: usize) -> Option<(u64, u64, usize)> {
    let (key, next) = read_varint(bytes, pos)?;
    Some((key >> 3, key & 0x7, next))
}

fn read_len_delimited(bytes: &[u8], pos: usize) -> Option<(&[u8], usize)> {
    let (len, next) = read_varint(bytes, pos)?;
    let end = next.checked_add(len as usize)?;
    Some((bytes.get(next..end)?, end))
}

fn skip_field(bytes: &[u8], pos: usize, wire: u64) -> Option<usize> {
    match wire {
        0 => read_varint(bytes, pos).map(|(_, next)| next),
        1 => bytes.get(pos..pos + 8).map(|_| pos + 8),
        2 => read_len_delimited(bytes, pos).map(|(_, next)| next),
        5 => bytes.get(pos..pos + 4).map(|_| pos + 4),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::UNIX_EPOCH;

    fn temp_data_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "myhomo-geo-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn len_field(field: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![(field << 3) | 2];
        let mut len = payload.len() as u64;
        loop {
            let mut byte = (len & 0x7f) as u8;
            len >>= 7;
            if len > 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if len == 0 {
                break;
            }
        }
        out.extend_from_slice(payload);
        out
    }

    fn geosite_entry(code: &str, domains: &[&str]) -> Vec<u8> {
        let mut entry = len_field(1, code.as_bytes());
        for domain in domains {
            entry.extend(len_field(2, &len_field(2, domain.as_bytes())));
        }
        entry
    }

    #[test]
    fn geosite_counts_parse_categories() {
        let mut bytes = len_field(
            1,
            &geosite_entry("CN", &["example.com", "example.org", "example.net"]),
        );
        bytes.extend(len_field(1, &geosite_entry("us", &["example.com"])));
        let counts = parse_geosite_counts(&bytes);
        assert_eq!(counts.get("CN"), Some(&3));
        assert_eq!(counts.get("US"), Some(&1));
        assert_eq!(counts.len(), 2);
    }

    #[test]
    fn geosite_counts_survive_garbage() {
        assert!(parse_geosite_counts(&[]).is_empty());
        assert!(parse_geosite_counts(&[0xff, 0xff, 0xff]).is_empty());
        let mut truncated = len_field(1, &geosite_entry("CN", &["example.com"]));
        truncated.truncate(truncated.len() - 3);
        assert!(parse_geosite_counts(&truncated).is_empty());
    }

    #[test]
    fn kinds_have_kernel_file_names_and_default_urls() {
        assert_eq!(GeoKind::Geoip.file_name(), "geoip.dat");
        assert_eq!(GeoKind::Geosite.file_name(), "GeoSite.dat");
        assert_eq!(GeoKind::Mmdb.file_name(), "geoip.metadb");
        assert_eq!(
            GeoKind::Geoip.default_url(),
            "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.dat"
        );
        assert_eq!(
            GeoKind::Mmdb.default_url(),
            "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb"
        );
        let defaults = GeoDataSettings::default();
        for kind in GeoKind::ALL {
            assert_eq!(defaults.get(kind).url, kind.default_url());
        }
        assert!(defaults.auto_update);
        assert_eq!(defaults.interval_hours, 24);
    }

    #[test]
    fn due_only_when_enabled_and_stale_or_missing() {
        let now = 200_000;
        let settings = GeoFileSettings {
            url: "https://example.com/geoip.dat".into(),
        };
        let missing = GeoFileStatus {
            kind: GeoKind::Geoip,
            url: settings.url.clone(),
            size: None,
            modified_at: None,
        };
        assert!(missing.is_due(now, 24));
        let fresh = GeoFileStatus {
            modified_at: Some(now - 3600),
            size: Some(10),
            ..missing.clone()
        };
        assert!(!fresh.is_due(now, 24));
        let stale = GeoFileStatus {
            modified_at: Some(now - 25 * 3600),
            ..fresh.clone()
        };
        assert!(stale.is_due(now, 24));
    }

    #[test]
    fn bad_urls_are_rejected_without_touching_disk() {
        assert_eq!(
            validate_geo_url(GeoKind::Geoip, " ").unwrap(),
            GeoKind::Geoip.default_url()
        );
        assert!(validate_geo_url(GeoKind::Geoip, "ftp://example.com/x.dat").is_err());
        assert!(validate_geo_url(GeoKind::Mmdb, "not a url").is_err());
        assert!(validate_geo_url(GeoKind::Geosite, "https://").is_err());
    }

    fn serve_once(status: u16, body: Vec<u8>) -> String {
        serve_once_capturing(status, body).0
    }

    fn serve_once_capturing(
        status: u16,
        body: Vec<u8>,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let read = stream.read(&mut buf).unwrap_or(0);
            let _ = tx.send(String::from_utf8_lossy(&buf[..read]).into_owned());
            let head = format!(
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        (format!("http://{addr}/data"), rx)
    }

    fn default_prefs() -> DownloadPrefs {
        DownloadPrefs::new("", true)
    }

    #[test]
    fn download_writes_file_atomically_and_replaces() {
        let data = temp_data_dir("download");
        let prefs = default_prefs();
        let url = serve_once(200, b"geo-bytes-v1".to_vec());
        let size = download_geo_file(&data, GeoKind::Geoip, &url, &prefs).unwrap();
        assert_eq!(size, 12);
        let target = GeoKind::Geoip.file_path(&data);
        assert_eq!(fs::read(&target).unwrap(), b"geo-bytes-v1");
        assert!(
            !data.join(".geoip.dat.download").exists(),
            "临时文件已改名走"
        );
        let status = GeoFileStatus::stat(&data, GeoKind::Geoip, &GeoFileSettings::for_kind(GeoKind::Geoip));
        assert_eq!(status.size, Some(12));
        assert!(status.modified_at.is_some());

        let url2 = serve_once(200, b"v2".to_vec());
        download_geo_file(&data, GeoKind::Geoip, &url2, &prefs).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"v2");
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn http_error_leaves_existing_file_untouched() {
        let data = temp_data_dir("httperror");
        let prefs = default_prefs();
        let target = GeoKind::Mmdb.file_path(&data);
        fs::write(&target, b"old").unwrap();
        let url = serve_once(500, b"boom".to_vec());
        assert!(download_geo_file(&data, GeoKind::Mmdb, &url, &prefs).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn download_streams_bodies_larger_than_one_chunk() {
        let data = temp_data_dir("stream-large");
        let body = vec![b'x'; 200 * 1024];
        let url = serve_once(200, body.clone());
        let size = download_geo_file(&data, GeoKind::Geoip, &url, &default_prefs()).unwrap();
        assert_eq!(size as usize, body.len());
        let saved = fs::read(GeoKind::Geoip.file_path(&data)).unwrap();
        assert_eq!(saved, body);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn download_sends_configured_user_agent() {
        let data = temp_data_dir("user-agent");
        let (url, head) = serve_once_capturing(200, b"ok".to_vec());
        download_geo_file(&data, GeoKind::Geoip, &url, &default_prefs()).unwrap();
        let head = head.recv().unwrap().to_ascii_lowercase();
        assert!(head.contains("user-agent: clash.meta"), "{head}");

        let custom = DownloadPrefs::new("my-agent/1.0", true);
        let (url, head) = serve_once_capturing(200, b"ok".to_vec());
        download_geo_file(&data, GeoKind::Geoip, &url, &custom).unwrap();
        let head = head.recv().unwrap().to_ascii_lowercase();
        assert!(head.contains("user-agent: my-agent/1.0"), "{head}");
        let _ = fs::remove_dir_all(&data);
    }
}
