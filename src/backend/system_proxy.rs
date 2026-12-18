use std::sync::atomic::{AtomicBool, Ordering};

static APPLIED: AtomicBool = AtomicBool::new(false);

/// 退出应用时，仅当本应用开启过系统代理才将其关闭，避免把指向已停止内核的代理遗留给系统。
pub fn restore_if_applied() {
    if APPLIED.swap(false, Ordering::SeqCst) {
        let _ = apply(false, 0);
    }
}

#[cfg(windows)]
pub fn apply(enable: bool, port: u16) -> Result<(), String> {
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
        run(&[
            "add",
            KEY,
            "/v",
            "ProxyOverride",
            "/t",
            "REG_SZ",
            "/d",
            "localhost;127.*;10.*;172.16.*;192.168.*;<local>",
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
pub fn apply(_enable: bool, _port: u16) -> Result<(), String> {
    Err("当前平台不支持系统代理设置".into())
}
