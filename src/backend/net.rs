//! 网络客户端构造：reqwest 客户端统一在这里按调用点的策略建立。
//! 调用点只决定超时、User-Agent、证书校验与代理开关。

use std::time::Duration;

use reqwest::blocking::Client;

/// 下载类请求（订阅、代理提供者与地理数据）共用的网络偏好。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadPrefs {
    pub user_agent: String,
    pub check_certificate: bool,
}

impl DownloadPrefs {
    pub fn new(user_agent: &str, check_certificate: bool) -> Self {
        Self {
            user_agent: user_agent.to_string(),
            check_certificate,
        }
    }

    /// 请求使用的 User-Agent；用户没有填写时使用内核默认标识。
    pub fn user_agent(&self) -> &str {
        let user_agent = self.user_agent.trim();
        if user_agent.is_empty() {
            "clash.meta"
        } else {
            user_agent
        }
    }
}

/// 一个 HTTP 客户端的构造参数。
pub struct HttpClientConfig {
    pub user_agent: Option<String>,
    pub timeout: Option<Duration>,
    pub connect_timeout: Duration,
    pub accept_invalid_certs: bool,
    pub no_proxy: bool,
}

impl HttpClientConfig {
    /// 下载类请求：10 秒连接超时，请求超时由调用点给出。
    pub fn download(prefs: &DownloadPrefs, timeout: Duration) -> Self {
        Self {
            user_agent: Some(prefs.user_agent().to_string()),
            timeout: Some(timeout),
            connect_timeout: Duration::from_secs(10),
            accept_invalid_certs: !prefs.check_certificate,
            no_proxy: false,
        }
    }
}

/// 按配置构造 blocking 客户端；失败文本带上调用点的说明。
pub fn build_client(config: &HttpClientConfig, failure: &str) -> Result<Client, String> {
    let mut builder = Client::builder()
        .timeout(config.timeout)
        .connect_timeout(config.connect_timeout)
        .danger_accept_invalid_certs(config.accept_invalid_certs);
    if config.no_proxy {
        builder = builder.no_proxy();
    }
    if let Some(user_agent) = &config.user_agent {
        builder = builder.user_agent(user_agent);
    }
    builder
        .build()
        .map_err(|error| format!("{failure}：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn download_user_agent_falls_back_to_kernel_default() {
        assert_eq!(DownloadPrefs::new("", true).user_agent(), "clash.meta");
        assert_eq!(DownloadPrefs::new("  ", true).user_agent(), "clash.meta");
        assert_eq!(
            DownloadPrefs::new(" my-agent/1 ", true).user_agent(),
            "my-agent/1"
        );
    }

    #[test]
    fn download_config_follows_prefs_and_fixed_timeouts() {
        let verified = HttpClientConfig::download(
            &DownloadPrefs::new("agent/2", true),
            Duration::from_secs(30),
        );
        assert_eq!(verified.user_agent.as_deref(), Some("agent/2"));
        assert_eq!(verified.timeout, Some(Duration::from_secs(30)));
        assert_eq!(verified.connect_timeout, Duration::from_secs(10));
        assert!(!verified.accept_invalid_certs);
        assert!(!verified.no_proxy);

        let insecure = HttpClientConfig::download(
            &DownloadPrefs::new("", false),
            Duration::from_secs(120),
        );
        assert_eq!(insecure.user_agent.as_deref(), Some("clash.meta"));
        assert_eq!(insecure.timeout, Some(Duration::from_secs(120)));
        assert!(insecure.accept_invalid_certs);

        assert!(
            build_client(&insecure, "创建下载客户端失败").is_ok(),
            "下载客户端按配置构造成功"
        );
    }
}
