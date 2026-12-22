//! 应用内检查更新：读取 GitHub Release 的 `latest.json`，读取失败时回退到
//! GitHub Releases API。只负责检查与打开发布页，不在应用内下载或执行安装包。

use std::cmp::Ordering;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;

pub const LATEST_MANIFEST_URL: &str =
    "https://github.com/YRSB/myhomo/releases/latest/download/latest.json";
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/YRSB/myhomo/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/YRSB/myhomo/releases";

/// 自动检查更新的最小间隔：启动后每天最多请求一次。
pub const CHECK_INTERVAL_SECS: u64 = 86_400;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct PlatformAssets {
    #[serde(default)]
    installer: Option<ReleaseAsset>,
    #[serde(default)]
    portable: Option<ReleaseAsset>,
}

#[derive(Clone, Debug, Deserialize)]
struct UpdateManifest {
    version: String,
    #[serde(default)]
    tag: String,
    release_url: String,
    #[serde(default)]
    installer: Option<ReleaseAsset>,
    #[serde(default)]
    portable: Option<ReleaseAsset>,
    #[serde(default)]
    linux: Option<PlatformAssets>,
}

#[derive(Clone, Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub latest: String,
    pub tag: String,
    pub is_newer: bool,
    pub release_url: String,
    /// 预留给后续应用内下载：安装包文件名与 SHA-256。
    #[allow(dead_code)]
    pub installer: Option<ReleaseAsset>,
    /// 预留给后续应用内下载：便携包文件名与 SHA-256。
    #[allow(dead_code)]
    pub portable: Option<ReleaseAsset>,
}

impl UpdateInfo {
    /// 用于界面展示的版本标签，优先使用发布标签（如 `v0.1.5`）。
    pub fn label(&self) -> String {
        let tag = self.tag.trim();
        if tag.is_empty() {
            format!("v{}", self.latest)
        } else {
            tag.to_string()
        }
    }
}

fn http_client(current_version: &str) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .user_agent(format!("myhomo/{current_version}"))
        .build()
        .map_err(|error| format!("创建更新客户端失败：{error}"))
}

/// 检查是否有比当前版本更新的正式版。清单不存在或不可用时自动尝试 GitHub API。
pub fn check_for_update() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = http_client(current)?;
    check_with_client(&client, LATEST_MANIFEST_URL, LATEST_RELEASE_API_URL, current)
}

fn check_with_client(
    client: &reqwest::blocking::Client,
    manifest_url: &str,
    api_url: &str,
    current: &str,
) -> Result<UpdateInfo, String> {
    let manifest_error = match fetch_json::<UpdateManifest>(client, manifest_url, "更新清单")
        .and_then(|manifest| info_from_manifest(manifest, current))
    {
        Ok(info) => return Ok(info),
        Err(error) => error,
    };
    match fetch_json::<ApiRelease>(client, api_url, "GitHub API")
        .and_then(|release| info_from_api(release, current))
    {
        Ok(info) => Ok(info),
        Err(api_error) => Err(format!("{manifest_error}；回退 API 失败：{api_error}")),
    }
}

fn fetch_json<T: DeserializeOwned>(
    client: &reqwest::blocking::Client,
    url: &str,
    what: &str,
) -> Result<T, String> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .map_err(|error| request_error(what, error))?;
    if !response.status().is_success() {
        return Err(format!("{what}返回 HTTP {}", response.status().as_u16()));
    }
    let text = response
        .text()
        .map_err(|error| format!("读取{what}失败：{error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("解析{what}失败：{error}"))
}

/// 面向界面的简短网络错误，避免把 reqwest 的完整 URL 与错误链直接铺在设置页里。
fn request_error(what: &str, error: reqwest::Error) -> String {
    if error.is_timeout() {
        format!("{what}请求超时")
    } else if error.is_connect() {
        format!("{what}无法连接")
    } else {
        format!("{what}请求失败")
    }
}

fn platform_assets(
    manifest: &UpdateManifest,
    target_os: &str,
) -> (Option<ReleaseAsset>, Option<ReleaseAsset>) {
    if target_os == "linux" {
        if let Some(linux) = manifest.linux.as_ref() {
            return (linux.installer.clone(), linux.portable.clone());
        }
    }
    (manifest.installer.clone(), manifest.portable.clone())
}

fn info_from_manifest(manifest: UpdateManifest, current: &str) -> Result<UpdateInfo, String> {
    let latest = normalize_version(&manifest.version)
        .ok_or_else(|| format!("更新清单中的版本号无效：{}", manifest.version.trim()))?;
    let current = normalize_version(current)
        .ok_or_else(|| format!("当前版本号无效：{}", current.trim()))?;
    let release_url = manifest.release_url.trim().to_string();
    if !is_trusted_release_url(&release_url) {
        return Err("更新清单中的发布地址无效".into());
    }
    let target_os = if cfg!(target_os = "linux") {
        "linux"
    } else {
        "windows"
    };
    let (installer, portable) = platform_assets(&manifest, target_os);
    validate_asset(installer.as_ref(), "安装包")?;
    validate_asset(portable.as_ref(), "便携包")?;
    let is_newer = compare_versions(&latest, &current) == Some(Ordering::Greater);
    let tag = manifest.tag.trim();
    Ok(UpdateInfo {
        latest,
        tag: if tag.is_empty() {
            String::new()
        } else {
            tag.to_string()
        },
        is_newer,
        release_url,
        installer,
        portable,
    })
}

fn info_from_api(release: ApiRelease, current: &str) -> Result<UpdateInfo, String> {
    if release.draft || release.prerelease {
        return Err("最新发布不是正式版".into());
    }
    let latest = normalize_version(&release.tag_name)
        .ok_or_else(|| format!("发布标签无效：{}", release.tag_name.trim()))?;
    let current = normalize_version(current)
        .ok_or_else(|| format!("当前版本号无效：{}", current.trim()))?;
    let release_url = release.html_url.trim().to_string();
    if !is_trusted_release_url(&release_url) {
        return Err("发布地址无效".into());
    }
    let is_newer = compare_versions(&latest, &current) == Some(Ordering::Greater);
    Ok(UpdateInfo {
        latest,
        tag: release.tag_name.trim().to_string(),
        is_newer,
        release_url,
        installer: None,
        portable: None,
    })
}

fn validate_asset(asset: Option<&ReleaseAsset>, label: &str) -> Result<(), String> {
    let Some(asset) = asset else {
        return Ok(());
    };
    let name = asset.name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
    {
        return Err(format!("更新清单中的{label}文件名无效"));
    }
    let hash = asset.sha256.trim();
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("更新清单中的{label} SHA-256 无效"));
    }
    Ok(())
}

/// 去掉前缀 `v` 并确认版本号由 1–4 段十进制数字组成。
fn normalize_version(text: &str) -> Option<String> {
    parse_version(text)?;
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Some(trimmed.to_string())
}

fn parse_version(text: &str) -> Option<[u64; 4]> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let mut parts = trimmed.split('.');
    let mut values = [0u64; 4];
    let mut count = 0;
    for part in parts.by_ref() {
        if count >= values.len()
            || part.is_empty()
            || !part.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        values[count] = part.parse().ok()?;
        count += 1;
    }
    (count > 0).then_some(values)
}

fn compare_versions(latest: &str, current: &str) -> Option<Ordering> {
    Some(parse_version(latest)?.cmp(&parse_version(current)?))
}

/// 只允许打开本仓库 GitHub Releases 下的 https 地址。
pub fn is_trusted_release_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    let path = parsed.path();
    path == "/YRSB/myhomo/releases" || path.starts_with("/YRSB/myhomo/releases/")
}

/// 用系统默认浏览器打开发布页地址。
pub fn open_url(url: &str) -> Result<(), String> {
    if !is_trusted_release_url(url) {
        return Err("无效的发布页地址".into());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as usize > 32 {
            Ok(())
        } else {
            Err(format!("打开浏览器失败（错误 {}）", result as usize))
        }
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("打开浏览器失败：{error}"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::Arc;
    use std::thread;

    use super::*;

    fn serve(responses: Vec<(u16, String)>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let responses = Arc::new(responses);
        let index = Arc::new(AtomicUsize::new(0));
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(responses.len()) {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let at = index.fetch_add(1, AtomicOrdering::SeqCst);
                let (status, body) = &responses[at];
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (format!("http://{addr}"), handle)
    }

    fn test_client() -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }

    #[test]
    fn version_comparison_is_numeric_and_tolerates_v_prefix() {
        assert_eq!(normalize_version("v0.1.10"), Some("0.1.10".into()));
        assert_eq!(normalize_version(" 0.1.3 "), Some("0.1.3".into()));
        assert_eq!(compare_versions("0.1.10", "0.1.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("v0.2.0", "0.1.99"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.1.3", "0.1.3"), Some(Ordering::Equal));
        assert_eq!(compare_versions("0.1.2", "0.1.3"), Some(Ordering::Less));
        assert_eq!(normalize_version("0.1"), Some("0.1".into()));
        assert_eq!(parse_version("0.1.3"), Some([0, 1, 3, 0]));
        for invalid in ["", "v", "0.1.x", "0.1.", ".1", "0.1.2-beta", "1.2.3.4.5", "１.0"] {
            assert_eq!(parse_version(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn manifest_builds_update_info_and_validates_fields() {
        let manifest = UpdateManifest {
            version: "0.2.0".into(),
            tag: "v0.2.0".into(),
            release_url: "https://github.com/YRSB/myhomo/releases/tag/v0.2.0".into(),
            installer: Some(ReleaseAsset {
                name: "myhomo-setup-0.2.0-windows-x64.exe".into(),
                sha256: "a".repeat(64),
            }),
            portable: None,
            linux: None,
        };
        let info = info_from_manifest(manifest, "0.1.3").unwrap();
        assert!(info.is_newer);
        assert_eq!(info.label(), "v0.2.0");
        assert_eq!(info.installer.unwrap().name, "myhomo-setup-0.2.0-windows-x64.exe");

        let same = UpdateManifest {
            version: "0.1.3".into(),
            tag: String::new(),
            release_url: "https://github.com/YRSB/myhomo/releases".into(),
            installer: None,
            portable: None,
            linux: None,
        };
        let info = info_from_manifest(same, "0.1.3").unwrap();
        assert!(!info.is_newer);
        assert_eq!(info.label(), "v0.1.3");

        let bad_url = UpdateManifest {
            version: "0.2.0".into(),
            tag: "v0.2.0".into(),
            release_url: "https://example.com/release".into(),
            installer: None,
            portable: None,
            linux: None,
        };
        assert!(info_from_manifest(bad_url, "0.1.3").is_err());

        let bad_hash = UpdateManifest {
            version: "0.2.0".into(),
            tag: "v0.2.0".into(),
            release_url: "https://github.com/YRSB/myhomo/releases/tag/v0.2.0".into(),
            installer: Some(ReleaseAsset {
                name: "setup.exe".into(),
                sha256: "xyz".into(),
            }),
            portable: None,
            linux: None,
        };
        assert!(info_from_manifest(bad_hash, "0.1.3").is_err());

        let manifest = UpdateManifest {
            version: "0.2.0".into(),
            tag: "v0.2.0".into(),
            release_url: "https://github.com/YRSB/myhomo/releases/tag/v0.2.0".into(),
            installer: None,
            portable: None,
            linux: Some(PlatformAssets {
                installer: None,
                portable: Some(ReleaseAsset {
                    name: "myhomo-portable-0.2.0-linux-x64.tar.gz".into(),
                    sha256: "b".repeat(64),
                }),
            }),
        };
        let (_, linux_portable) = platform_assets(&manifest, "linux");
        assert_eq!(
            linux_portable.unwrap().name,
            "myhomo-portable-0.2.0-linux-x64.tar.gz"
        );
        let (_, windows_portable) = platform_assets(&manifest, "windows");
        assert!(windows_portable.is_none());
    }

    #[test]
    fn release_urls_are_restricted_to_repository_releases() {
        assert!(is_trusted_release_url(
            "https://github.com/YRSB/myhomo/releases"
        ));
        assert!(is_trusted_release_url(
            "https://github.com/YRSB/myhomo/releases/tag/v0.2.0"
        ));
        assert!(!is_trusted_release_url(
            "http://github.com/YRSB/myhomo/releases"
        ));
        assert!(!is_trusted_release_url(
            "https://github.com/YRSB/other/releases"
        ));
        assert!(!is_trusted_release_url(
            "https://github.com/YRSB/myhomo/releasesfoo"
        ));
        assert!(!is_trusted_release_url(
            "https://user:pass@github.com/YRSB/myhomo/releases"
        ));
    }

    #[test]
    fn manifest_preferred_and_api_fallback_works() {
        let manifest = serde_json::json!({
            "version": "0.2.0",
            "tag": "v0.2.0",
            "release_url": "https://github.com/YRSB/myhomo/releases/tag/v0.2.0",
            "installer": {
                "name": "myhomo-setup-0.2.0-windows-x64.exe",
                "sha256": "0".repeat(64)
            }
        })
        .to_string();
        let (base, handle) = serve(vec![(200, manifest)]);
        let info = check_with_client(
            &test_client(),
            &format!("{base}/manifest"),
            &format!("{base}/api"),
            "0.1.3",
        )
        .unwrap();
        assert!(info.is_newer);
        assert_eq!(info.latest, "0.2.0");
        handle.join().unwrap();

        let api = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/YRSB/myhomo/releases/tag/v0.2.0",
            "draft": false,
            "prerelease": false
        })
        .to_string();
        let (base, handle) = serve(vec![
            (404, "not found".into()),
            (200, api),
        ]);
        let info = check_with_client(
            &test_client(),
            &format!("{base}/manifest"),
            &format!("{base}/api"),
            "0.1.3",
        )
        .unwrap();
        assert!(info.is_newer);
        assert_eq!(info.label(), "v0.2.0");
        assert!(info.installer.is_none());
        handle.join().unwrap();
    }
}
