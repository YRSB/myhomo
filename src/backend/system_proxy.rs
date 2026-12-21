use std::sync::atomic::{AtomicBool, Ordering};

use super::config::{DEFAULT_PROXY_BYPASS, split_list};

static APPLIED: AtomicBool = AtomicBool::new(false);

/// 把用户填写的排除域名规整成半角分号分隔的存储形式；为空时回退为默认排除列表。
pub fn normalize_bypass(bypass: &str) -> String {
    let items = split_list(bypass);
    if items.is_empty() {
        DEFAULT_PROXY_BYPASS.to_string()
    } else {
        items.join(";")
    }
}

/// 退出应用时，仅当本应用开启过系统代理才将其关闭，避免把指向已停止内核的代理遗留给系统。
pub fn restore_if_applied() {
    if APPLIED.swap(false, Ordering::SeqCst) {
        let _ = apply(false, 0, DEFAULT_PROXY_BYPASS);
    }
}

#[cfg(windows)]
pub fn apply(enable: bool, port: u16, bypass: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";

    let run = |args: &[&str]| -> Result<(), String> {
        let status = Command::new("reg.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(args)
            .status()
            .map_err(|e| format!("调用 reg.exe 失败：{e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("reg.exe 返回失败：{status}"))
        }
    };

    if enable {
        run(&["add", KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "1", "/f"])?;
        let server = format!("127.0.0.1:{port}");
        run(&["add", KEY, "/v", "ProxyServer", "/t", "REG_SZ", "/d", &server, "/f"])?;
        let bypass = normalize_bypass(bypass);
        run(&[
            "add",
            KEY,
            "/v",
            "ProxyOverride",
            "/t",
            "REG_SZ",
            "/d",
            &bypass,
            "/f",
        ])?;
    } else {
        run(&["add", KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "0", "/f"])?;
    }

    unsafe {
        use windows_sys::Win32::Networking::WinInet::{
            INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
        };
        InternetSetOptionW(
            std::ptr::null(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
    }
    APPLIED.store(enable, Ordering::SeqCst);
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn apply(enable: bool, port: u16, bypass: &str) -> Result<(), String> {
    let bypass = normalize_bypass(bypass);
    let result = if desktop_prefers_kde() {
        apply_kde(enable, port, &bypass).or_else(|kde_error| {
            apply_gnome(enable, port, &bypass)
                .map_err(|gnome_error| format!("KDE 设置失败：{kde_error}；GNOME 设置失败：{gnome_error}"))
        })
    } else {
        apply_gnome(enable, port, &bypass).or_else(|gnome_error| {
            apply_kde(enable, port, &bypass)
                .map_err(|kde_error| format!("GNOME 设置失败：{gnome_error}；KDE 设置失败：{kde_error}"))
        })
    };
    match result {
        Ok(()) => {
            APPLIED.store(enable, Ordering::SeqCst);
            Ok(())
        }
        Err(error) => Err(format!(
            "未找到可用的桌面代理配置工具（需要 gsettings 或 kwriteconfig6/5）：{error}"
        )),
    }
}

#[cfg(target_os = "linux")]
fn desktop_prefers_kde() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase();
    let session = std::env::var("DESKTOP_SESSION")
        .unwrap_or_default()
        .to_lowercase();
    desktop.contains("kde") || desktop.contains("plasma") || session.contains("kde") || session.contains("plasma")
}

#[cfg(target_os = "linux")]
fn linux_bypass_items(bypass: &str) -> Vec<String> {
    split_list(bypass)
        .into_iter()
        .map(|item| match item.as_str() {
            "<local>" => "*.local".to_string(),
            "127.*" => "127.0.0.0/8".to_string(),
            "10.*" => "10.0.0.0/8".to_string(),
            "172.16.*" => "172.16.0.0/12".to_string(),
            "192.168.*" => "192.168.0.0/16".to_string(),
            other => other.strip_suffix(".*").map(str::to_string).unwrap_or_else(|| item.clone()),
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn run_tool(program: &str, args: &[&str]) -> Result<(), String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("无法执行 {program}：{error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        Err(format!(
            "{program} 返回失败（{}）{}",
            output.status,
            if detail.is_empty() {
                String::new()
            } else {
                format!("：{detail}")
            }
        ))
    }
}

#[cfg(target_os = "linux")]
fn apply_gnome(enable: bool, port: u16, bypass: &str) -> Result<(), String> {
    const MODE_SCHEMA: &str = "org.gnome.system.proxy";
    if !enable {
        return run_tool("gsettings", &["set", MODE_SCHEMA, "mode", "none"]);
    }
    run_tool("gsettings", &["set", MODE_SCHEMA, "mode", "manual"])?;
    let port_text = port.to_string();
    for schema in [
        "org.gnome.system.proxy.http",
        "org.gnome.system.proxy.https",
        "org.gnome.system.proxy.socks",
    ] {
        run_tool("gsettings", &["set", schema, "host", "127.0.0.1"])?;
        run_tool("gsettings", &["set", schema, "port", &port_text])?;
    }
    let ignore = linux_bypass_items(bypass)
        .into_iter()
        .map(|item| format!("'{}'", item.replace('\'', "\\'")))
        .collect::<Vec<_>>()
        .join(", ");
    run_tool(
        "gsettings",
        &["set", MODE_SCHEMA, "ignore-hosts", &format!("[{ignore}]")],
    )
}

#[cfg(target_os = "linux")]
fn apply_kde(enable: bool, port: u16, bypass: &str) -> Result<(), String> {
    let tool = if std::process::Command::new("kwriteconfig6")
        .arg("--version")
        .output()
        .is_ok()
    {
        "kwriteconfig6"
    } else if std::process::Command::new("kwriteconfig5")
        .arg("--version")
        .output()
        .is_ok()
    {
        "kwriteconfig5"
    } else {
        return Err("kwriteconfig6/5 不可用".into());
    };
    let set = |key: &str, value: &str| -> Result<(), String> {
        run_tool(
            tool,
            &["--file", "kioslaverc", "--group", "Proxy Settings", "--key", key, value],
        )
    };
    if !enable {
        return set("ProxyType", "0");
    }
    set("ProxyType", "1")?;
    let http = format!("http://127.0.0.1:{port}");
    let socks = format!("socks://127.0.0.1:{port}");
    set("httpProxy", &http)?;
    set("httpsProxy", &http)?;
    set("socksProxy", &socks)?;
    set("NoProxyFor", &linux_bypass_items(bypass).join(","))?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn apply(_enable: bool, _port: u16, _bypass: &str) -> Result<(), String> {
    Err("当前平台不支持系统代理设置".into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn linux_bypass_maps_windows_wildcards() {
        assert_eq!(
            super::linux_bypass_items("localhost;127.*;172.16.*;192.168.*;<local>"),
            vec![
                "localhost",
                "127.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "*.local"
            ]
        );
    }
}
