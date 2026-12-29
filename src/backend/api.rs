use std::collections::HashMap;
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Deserializer};

use super::net::{build_client, HttpClientConfig};

/// 进程工作集内存（字节）。进程不存在或平台不支持时为 `None`。
/// Windows 下 OpenProcess 被拒（Helper 以 SYSTEM 启动的内核）时回退系统进程快照。
pub fn process_memory_bytes(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::ProcessStatus::{PROCESS_MEMORY_COUNTERS, GetProcessMemoryInfo};
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return process_memory_fallback(pid);
        }
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = unsafe {
            GetProcessMemoryInfo(
                handle,
                &mut counters,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            return Some(counters.WorkingSetSize as u64);
        }
        return process_memory_fallback(pid);
    }
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        return None;
    }
    #[allow(unreachable_code)]
    None
}

/// TUN 模式下内核由 Helper 服务以 SYSTEM 启动，界面进程无权打开其句柄，
/// 只能从系统进程快照读工作集。
#[cfg(all(windows, target_pointer_width = "64"))]
fn process_memory_fallback(pid: u32) -> Option<u64> {
    process_memory_snapshot(pid)
}

#[cfg(all(windows, not(target_pointer_width = "64")))]
fn process_memory_fallback(_pid: u32) -> Option<u64> {
    None
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn process_memory_snapshot(pid: u32) -> Option<u64> {
    use std::ffi::c_void;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            buffer: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    // SystemProcessInformation
    const SYSTEM_PROCESS_INFORMATION: u32 = 5;
    let mut buf = vec![0u8; 512 * 1024];
    loop {
        let mut returned: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
            )
        };
        if status == 0 {
            return working_set_in_snapshot(&buf, pid);
        }
        let needed = (returned as usize).max(buf.len() * 2);
        if needed <= buf.len() || needed > 64 * 1024 * 1024 {
            return None;
        }
        buf.resize(needed, 0);
    }
}

/// 在 SystemProcessInformation 快照中按 pid 找工作集（64 位布局）：
/// NextEntryOffset @0、UniqueProcessId @80、WorkingSetSize @144。
#[cfg(all(windows, target_pointer_width = "64"))]
fn working_set_in_snapshot(buf: &[u8], pid: u32) -> Option<u64> {
    fn read_u64(buf: &[u8], offset: usize) -> Option<u64> {
        buf.get(offset..offset + 8)
            .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    }
    let mut offset = 0usize;
    loop {
        let next = buf
            .get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))? as usize;
        if read_u64(buf, offset + 80) == Some(pid as u64) {
            return read_u64(buf, offset + 144);
        }
        if next == 0 {
            return None;
        }
        offset += next;
    }
}

/// Concord 外部控制 REST API 的同步客户端。只监听 127.0.0.1，且显式禁用系统代理，
/// 避免开启系统代理后控制请求回环进入代理。
#[derive(Clone)]
pub struct Api {
    client: reqwest::blocking::Client,
    stream_client: reqwest::blocking::Client,
    base: String,
    secret: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct VersionInfo {
    pub version: String,
    pub meta: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct TunConfig {
    pub enable: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Configs {
    #[serde(rename = "mixed-port")]
    pub mixed_port: u16,
    pub mode: String,
    #[serde(rename = "log-level")]
    pub log_level: String,
    #[serde(rename = "allow-lan")]
    pub allow_lan: bool,
    pub tun: TunConfig,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DelayHistory {
    pub delay: u32,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ProxyInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub now: Option<String>,
    pub all: Option<Vec<String>>,
    pub history: Vec<DelayHistory>,
    pub alive: Option<bool>,
    pub udp: Option<bool>,
    #[serde(rename = "testUrl")]
    pub test_url: Option<String>,
    /// 只有可固定选择的组（URLTest、Fallback、Smart）才有这个字段：
    /// 空字符串表示未固定，否则是首选的节点名。
    pub fixed: Option<String>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ProxiesResp {
    pub proxies: HashMap<String, ProxyInfo>,
}

#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RuleExtra {
    /// 已被临时停用，内核重新加载配置后恢复。
    pub disabled: bool,
    #[serde(rename = "hitCount")]
    pub hit_count: u64,
    #[serde(rename = "missCount")]
    pub miss_count: u64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RuleItem {
    /// 规则在列表中的序号，停用规则时用它指定规则。
    pub index: usize,
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
    pub extra: RuleExtra,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RulesResp {
    pub rules: Vec<RuleItem>,
}

/// 规则集：规则以 `RULE-SET` 引用它，来源是本地文件或网络。
#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleProvider {
    pub name: String,
    /// `Domain`、`IPCIDR`、`Classical` 或 `Unknown`。
    pub behavior: String,
    /// `YamlRule`、`TextRule`、`MrsRule` 或 `Unknown`。
    pub format: String,
    pub rule_count: u64,
    /// `File`、`HTTP` 或 `Inline`。
    pub vehicle_type: String,
    /// RFC 3339 时间；首次加载前为零值。
    pub updated_at: String,
}

impl RuleProvider {
    pub fn is_remote(&self) -> bool {
        self.vehicle_type.eq_ignore_ascii_case("http")
    }
}

/// 生效的分流规则总数：启用的普通规则各计 1；启用的规则集引用按规则集内部条目数
/// 计入；启用的 GeoSite 规则按本地 GeoSite.dat 中对应分类的条目数计入。
/// 停用的规则不计入；引用了不存在的提供者或分类时按 1 计。
pub fn effective_rule_count(
    rules: &[RuleItem],
    providers: &[RuleProvider],
    geosite: &std::collections::HashMap<String, u64>,
) -> u64 {
    rules
        .iter()
        .filter(|r| !r.extra.disabled)
        .map(|r| {
            if r.kind == "RuleSet" {
                providers
                    .iter()
                    .find(|p| p.name == r.payload)
                    .map(|p| p.rule_count)
                    .unwrap_or(1)
            } else if r.kind == "GeoSite" {
                geosite
                    .get(&r.payload.trim().to_uppercase())
                    .copied()
                    .unwrap_or(1)
            } else {
                1
            }
        })
        .sum()
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RuleProvidersResp {
    pub providers: HashMap<String, RuleProvider>,
}

/// 代理提供者：`proxy-providers` 里的一项，节点由内核加载后列在 `proxies`。
#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct ProxyProvider {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// `File`、`HTTP` 或 `Compatible`（内核内置的 default 提供者）。
    pub vehicle_type: String,
    pub proxies: Vec<ProxyInfo>,
    pub test_url: String,
    pub expected_status: String,
    /// RFC 3339 时间；首次加载前为零值。
    pub updated_at: String,
}

impl ProxyProvider {
    pub fn is_remote(&self) -> bool {
        self.vehicle_type.eq_ignore_ascii_case("http")
    }

    /// 内核列出的内置 `default` 提供者不是配置里的 provider。
    pub fn is_builtin(&self) -> bool {
        self.name == "default" || self.vehicle_type.eq_ignore_ascii_case("compatible")
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ProxyProvidersResp {
    pub providers: HashMap<String, ProxyProvider>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ConnMetadata {
    pub network: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub host: String,
    #[serde(rename = "destinationIP")]
    pub destination_ip: String,
    #[serde(rename = "destinationPort")]
    pub destination_port: String,
    #[serde(rename = "sourceIP")]
    pub source_ip: String,
    #[serde(rename = "sourcePort")]
    pub source_port: String,
    pub process: String,
    #[serde(rename = "sniffHost")]
    pub sniff_host: String,
    #[serde(rename = "dnsMode")]
    pub dns_mode: String,
    #[serde(rename = "inboundName")]
    pub inbound_name: String,
    #[serde(rename = "inboundIP")]
    pub inbound_ip: String,
    #[serde(rename = "inboundPort")]
    pub inbound_port: String,
    #[serde(rename = "inboundUser")]
    pub inbound_user: String,
    #[serde(rename = "remoteDestination")]
    pub remote_destination: String,
    #[serde(rename = "processPath")]
    pub process_path: String,
    /// 内核发数字（本机为 0）或字符串，统一收成字符串；缺失/null 为空串。
    #[serde(default, deserialize_with = "string_or_number")]
    pub uid: String,
    #[serde(rename = "specialProxy")]
    pub special_proxy: String,
    #[serde(rename = "specialRules")]
    pub special_rules: String,
}

fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(text) => text,
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    })
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Connection {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    pub upload: u64,
    pub download: u64,
    pub start: String,
    pub chains: Vec<String>,
    pub rule: String,
    #[serde(rename = "rulePayload")]
    pub rule_payload: String,
    pub metadata: ConnMetadata,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Connections {
    #[serde(rename = "downloadTotal")]
    pub download_total: u64,
    #[serde(rename = "uploadTotal")]
    pub upload_total: u64,
    pub connections: Vec<Connection>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct LogEntry {
    #[serde(rename = "type")]
    pub level: String,
    pub payload: String,
}

impl Api {
    pub fn new(port: u16, secret: &str) -> Self {
        Self::with_connect_timeout(port, secret, Duration::from_secs(3))
    }

    pub fn with_connect_timeout(port: u16, secret: &str, connect_timeout: Duration) -> Self {
        let client = build_client(
            &HttpClientConfig {
                user_agent: None,
                timeout: Some(Duration::from_secs(8)),
                connect_timeout,
                accept_invalid_certs: false,
                no_proxy: true,
            },
            "创建内核客户端失败",
        )
        .expect("build http client");
        let stream_client = build_client(
            &HttpClientConfig {
                user_agent: None,
                timeout: None,
                connect_timeout: Duration::from_secs(3),
                accept_invalid_certs: false,
                no_proxy: true,
            },
            "创建流式客户端失败",
        )
        .expect("build stream client");
        Self {
            client,
            stream_client,
            base: format!("http://127.0.0.1:{port}"),
            secret: secret.to_string(),
        }
    }

    fn encode(segment: &str) -> String {
        utf8_percent_encode(segment, NON_ALPHANUMERIC).to_string()
    }

    fn auth(&self, req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        req.header("Authorization", format!("Bearer {}", self.secret))
    }

    fn check(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response, String> {
        if resp.status().is_success() {
            return Ok(resp);
        }
        let status = resp.status();
        let body = resp.text().unwrap_or_default();
        // 内核用 JSON 的 `message` 说明原因，只显示它，不显示外层花括号。
        let message = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| body.trim().to_owned());
        if message.is_empty() {
            Err(format!("HTTP {}", status.as_u16()))
        } else {
            Err(format!("HTTP {}：{}", status.as_u16(), message))
        }
    }

    fn get(&self, path: &str) -> Result<reqwest::blocking::Response, String> {
        let req = self.client.get(format!("{}{}", self.base, path));
        let resp = self
            .auth(req)
            .send()
            .map_err(|e| format!("请求内核失败：{e}"))?;
        Self::check(resp)
    }

    fn parse<T: for<'de> Deserialize<'de>>(resp: reqwest::blocking::Response) -> Result<T, String> {
        resp.json::<T>().map_err(|e| format!("解析内核响应失败：{e}"))
    }

    pub fn version(&self) -> Result<VersionInfo, String> {
        Self::parse(self.get("/version")?)
    }

    pub fn configs(&self) -> Result<Configs, String> {
        Self::parse(self.get("/configs")?)
    }

    pub fn patch_configs(&self, body: serde_json::Value) -> Result<(), String> {
        let req = self.client.patch(format!("{}/configs", self.base)).json(&body);
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn reload_config(&self, path: &str) -> Result<(), String> {
        let req = self
            .client
            .put(format!("{}/configs?force=true", self.base))
            .json(&serde_json::json!({ "path": path }));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn proxies(&self) -> Result<HashMap<String, ProxyInfo>, String> {
        let resp: ProxiesResp = Self::parse(self.get("/proxies")?)?;
        Ok(resp.proxies)
    }

    pub fn rules(&self) -> Result<Vec<RuleItem>, String> {
        let resp: RulesResp = Self::parse(self.get("/rules")?)?;
        Ok(resp.rules)
    }

    pub fn rule_providers(&self) -> Result<Vec<RuleProvider>, String> {
        let resp: RuleProvidersResp = Self::parse(self.get("/providers/rules")?)?;
        Ok(resp.providers.into_values().collect())
    }

    /// 重新拉取规则集：远程的从 URL 下载，本地的重读文件。
    pub fn update_rule_provider(&self, name: &str) -> Result<(), String> {
        let req = self
            .client
            .put(format!("{}/providers/rules/{}", self.base, Self::encode(name)));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    /// 代理提供者列表，不含内核内置的 `default`。
    pub fn proxy_providers(&self) -> Result<Vec<ProxyProvider>, String> {
        let resp: ProxyProvidersResp = Self::parse(self.get("/providers/proxies")?)?;
        Ok(resp
            .providers
            .into_values()
            .filter(|provider| !provider.is_builtin())
            .collect())
    }

    /// 重新拉取代理提供者：远程的从 URL 下载，本地的重读文件。
    pub fn update_proxy_provider(&self, name: &str) -> Result<(), String> {
        let req = self
            .client
            .put(format!("{}/providers/proxies/{}", self.base, Self::encode(name)));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    /// 临时停用或恢复规则，内核重新加载配置后失效：每项是规则序号和新的停用状态。
    pub fn set_rules_disabled(&self, changes: &[(usize, bool)]) -> Result<(), String> {
        let body: serde_json::Map<String, serde_json::Value> = changes
            .iter()
            .map(|(index, disabled)| (index.to_string(), serde_json::Value::Bool(*disabled)))
            .collect();
        let req = self
            .client
            .patch(format!("{}/rules/disable", self.base))
            .json(&body);
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn connections(&self) -> Result<Connections, String> {
        Self::parse(self.get("/connections")?)
    }

    pub fn close_connection(&self, id: &str) -> Result<(), String> {
        let req = self
            .client
            .delete(format!("{}/connections/{}", self.base, Self::encode(id)));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn close_all_connections(&self) -> Result<(), String> {
        let req = self.client.delete(format!("{}/connections", self.base));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn flush_dns_cache(&self) -> Result<(), String> {
        let req = self.client.post(format!("{}/cache/dns/flush", self.base));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn flush_fakeip_cache(&self) -> Result<(), String> {
        let req = self.client.post(format!("{}/cache/fakeip/flush", self.base));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn select_proxy(&self, group: &str, name: &str) -> Result<(), String> {
        let req = self
            .client
            .put(format!("{}/proxies/{}", self.base, Self::encode(group)))
            .json(&serde_json::json!({ "name": name }));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    /// 取消可固定选择的组（URLTest、Fallback、Smart）的首选节点，恢复自动选择。
    pub fn unfix_proxy(&self, group: &str) -> Result<(), String> {
        let req = self
            .client
            .delete(format!("{}/proxies/{}", self.base, Self::encode(group)));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    /// 测试单个节点的延迟：成功返回毫秒数，超时或失败返回错误。
    pub fn proxy_delay(&self, name: &str, url: &str, timeout_ms: u32) -> Result<u32, String> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            Self::encode(name),
            Self::encode(url),
            timeout_ms
        );
        let resp = self.get(&path)?;
        let text = resp.text().map_err(|e| format!("读取测速响应失败：{e}"))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("解析测速响应失败：{e}"))?;
        Ok(value
            .get("delay")
            .and_then(|delay| delay.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32)
    }

    pub fn logs(&self, level: &str) -> Result<reqwest::blocking::Response, String> {
        let req = self
            .stream_client
            .get(format!("{}/logs?level={}", self.base, Self::encode(level)));
        let resp = self
            .auth(req)
            .send()
            .map_err(|e| format!("连接日志流失败：{e}"))?;
        Self::check(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: &str, payload: &str, disabled: bool) -> RuleItem {
        RuleItem {
            kind: kind.to_string(),
            payload: payload.to_string(),
            extra: RuleExtra {
                disabled,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn effective_rules_expand_rulesets_and_skip_disabled() {
        let rules = vec![
            rule("Domain", "example.com", false),
            rule("RuleSet", "reject_domainset", false),
            rule("MATCH", "", false),
            rule("Domain", "off.example.com", true),
            rule("RuleSet", "reject_domainset", true),
        ];
        let providers = vec![RuleProvider {
            name: "reject_domainset".to_string(),
            rule_count: 152_683,
            ..Default::default()
        }];
        let no_geo = std::collections::HashMap::new();
        assert_eq!(effective_rule_count(&rules, &providers, &no_geo), 152_685);
        assert_eq!(
            effective_rule_count(&[rule("RuleSet", "missing", false)], &[], &no_geo),
            1
        );
        assert_eq!(effective_rule_count(&[], &[], &no_geo), 0);
        let geosite = std::collections::HashMap::from([("CN".to_string(), 100)]);
        let geo_rules = vec![
            rule("GeoSite", "cn", false),
            rule("GeoSite", "unknown", false),
            rule("GeoSite", "CN", true),
        ];
        assert_eq!(effective_rule_count(&geo_rules, &[], &geosite), 101);
    }

    #[test]
    fn conn_metadata_parses_kernel_payload() {
        // 内联真实 /connections 载荷形态（uid 为 JSON 数字）。
        let conn: Connection = serde_json::from_str(
            r#"{"id":"1","metadata":{"network":"tcp","type":"HTTP","sourceIP":"127.0.0.1","destinationIP":"127.0.0.1","sourcePort":"50964","destinationPort":"18083","inboundIP":"127.0.0.1","inboundPort":"38910","inboundName":"DEFAULT-MIXED","inboundUser":"alice","host":"example.com","dnsMode":"normal","uid":0,"process":"python.exe","processPath":"C:\\Users\\nobody\\AppData\\Local\\Programs\\Python\\Python312\\python.exe","specialProxy":"Proxy","specialRules":"Match","remoteDestination":"127.0.0.1","sniffHost":"sniffed.example.com"},"upload":47,"download":123013,"start":"2026-12-25T08:39:34.406Z","chains":["DIRECT"],"rule":"Match","rulePayload":""}"#,
        )
        .unwrap();
        let meta = &conn.metadata;
        assert_eq!(meta.uid, "0");
        assert_eq!(meta.process, "python.exe");
        assert_eq!(
            meta.process_path,
            "C:\\Users\\nobody\\AppData\\Local\\Programs\\Python\\Python312\\python.exe"
        );
        assert_eq!(meta.sniff_host, "sniffed.example.com");
        assert_eq!(meta.dns_mode, "normal");
        assert_eq!(meta.inbound_name, "DEFAULT-MIXED");
        assert_eq!(meta.inbound_ip, "127.0.0.1");
        assert_eq!(meta.inbound_port, "38910");
        assert_eq!(meta.inbound_user, "alice");
        assert_eq!(meta.remote_destination, "127.0.0.1");
        assert_eq!(meta.special_proxy, "Proxy");
        assert_eq!(meta.special_rules, "Match");
        assert_eq!(meta.kind, "HTTP");

        // uid 也可能以字符串出现；缺失或 null 时为空串。
        let string_uid: Connection =
            serde_json::from_str(r#"{"id":"2","metadata":{"uid":"4242"}}"#).unwrap();
        assert_eq!(string_uid.metadata.uid, "4242");
        let missing_uid: Connection =
            serde_json::from_str(r#"{"id":"3","metadata":{"uid":null}}"#).unwrap();
        assert_eq!(missing_uid.metadata.uid, "");
        let absent_uid: Connection =
            serde_json::from_str(r#"{"id":"4","metadata":{}}"#).unwrap();
        assert_eq!(absent_uid.metadata.uid, "");
    }

    #[test]
    fn configs_parses_tun_enable() {
        let configs: Configs = serde_json::from_str(
            r#"{"mixed-port":7890,"mode":"rule","tun":{"enable":true,"auto-route":true}}"#,
        )
        .unwrap();
        assert!(configs.tun.enable);

        let disabled: Configs = serde_json::from_str(r#"{"tun":{"enable":false}}"#).unwrap();
        assert!(!disabled.tun.enable);
    }

    #[test]
    fn process_memory_reads_current_process() {
        assert_eq!(process_memory_bytes(0), None);
        let bytes = process_memory_bytes(std::process::id()).expect("当前进程应可采样");
        assert!(bytes > 0);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn working_set_snapshot_walks_entries() {
        // 两条目快照，间隔 160 字节；次条目 NextEntryOffset 为 0 表示结束。
        let mut buf = vec![0u8; 320];
        let put = |buf: &mut [u8], off: usize, val: u64| {
            buf[off..off + 8].copy_from_slice(&val.to_le_bytes())
        };
        buf[0..4].copy_from_slice(&160u32.to_le_bytes());
        put(&mut buf, 80, 111);
        put(&mut buf, 144, 222_000);
        put(&mut buf, 160 + 80, 333);
        put(&mut buf, 160 + 144, 444_000);
        assert_eq!(working_set_in_snapshot(&buf, 111), Some(222_000));
        assert_eq!(working_set_in_snapshot(&buf, 333), Some(444_000));
        assert_eq!(working_set_in_snapshot(&buf, 999), None);
        assert_eq!(working_set_in_snapshot(&buf[..100], 111), None);
    }
}
