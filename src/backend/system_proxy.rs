use std::sync::atomic::{AtomicBool, Ordering};

use super::config::{DEFAULT_PROXY_BYPASS, split_list};

static APPLIED: AtomicBool = AtomicBool::new(false);

/// 把用户填写的排除域名规整成 Windows ProxyOverride 的半角分号分隔形式；
/// 为空时回退为默认排除列表。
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

#[cfg(not(windows))]
pub fn apply(_enable: bool, _port: u16, _bypass: &str) -> Result<(), String> {
    Err("当前平台不支持系统代理设置".into())
}
