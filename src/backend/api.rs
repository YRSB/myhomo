use std::collections::HashMap;
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Deserializer};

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
pub struct Configs {
    #[serde(rename = "mixed-port")]
    pub mixed_port: u16,
    pub mode: String,
    #[serde(rename = "log-level")]
    pub log_level: String,
    #[serde(rename = "allow-lan")]
    pub allow_lan: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct DelayHistory {
    pub delay: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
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
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ProxiesResp {
    pub proxies: HashMap<String, ProxyInfo>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RuleItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RulesResp {
    pub rules: Vec<RuleItem>,
}

#[derive(Debug, Clone, Deserialize, Default)]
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

#[derive(Debug, Clone, Deserialize, Default)]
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

#[derive(Debug, Clone, Deserialize, Default)]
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
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(3))
            .no_proxy()
            .build()
            .expect("build http client");
        let stream_client = reqwest::blocking::Client::builder()
            .timeout(None)
            .connect_timeout(Duration::from_secs(3))
            .no_proxy()
            .build()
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
        let body = body.trim();
        if body.is_empty() {
            Err(format!("HTTP {}", status.as_u16()))
        } else {
            Err(format!("HTTP {}：{}", status.as_u16(), body))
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

    pub fn select_proxy(&self, group: &str, name: &str) -> Result<(), String> {
        let req = self
            .client
            .put(format!("{}/proxies/{}", self.base, Self::encode(group)))
            .json(&serde_json::json!({ "name": name }));
        Self::check(self.auth(req).send().map_err(|e| format!("请求内核失败：{e}"))?).map(|_| ())
    }

    pub fn group_delay(
        &self,
        group: &str,
        url: &str,
        timeout_ms: u32,
    ) -> Result<HashMap<String, u32>, String> {
        let path = format!(
            "/group/{}/delay?url={}&timeout={}",
            Self::encode(group),
            Self::encode(url),
            timeout_ms
        );
        let resp = self.get(&path)?;
        let text = resp.text().map_err(|e| format!("读取测速响应失败：{e}"))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("解析测速响应失败：{e}"))?;
        let obj = value
            .as_object()
            .ok_or_else(|| format!("测速响应格式异常：{}", text.trim()))?;
        let mut delays = HashMap::new();
        for (name, v) in obj {
            let delay = v
                .as_u64()
                .or_else(|| v.get("delay").and_then(|d| d.as_u64()));
            if let Some(d) = delay {
                delays.insert(name.clone(), d.min(u32::MAX as u64) as u32);
            }
        }
        Ok(delays)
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
