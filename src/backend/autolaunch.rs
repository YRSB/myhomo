//! Windows 当前用户开机自启动（`HKCU\...\Run`）的读写。
//!
//! 只写入当前用户的 Run 项，不需要管理员权限，也不触碰系统级服务：
//! 开机后 myhomo 以普通权限启动，Helper 服务仍为按需启动，不会触发 UAC。

#[cfg(windows)]
pub fn apply(enabled: bool, silent: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "myhomo";

    let run = |args: &[&str]| -> (bool, String) {
        match Command::new("reg.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(args)
            .output()
        {
            Ok(output) => (
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).to_string(),
            ),
            Err(error) => (false, error.to_string()),
        }
    };

    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
        let mut command = format!("\"{}\"", exe.display());
        if silent {
            command.push_str(" --silent");
        }
        let (ok, output) = run(&["add", KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &command, "/f"]);
        if ok {
            Ok(())
        } else {
            Err(format!("写入开机启动项失败：{}", output.trim()))
        }
    } else {
        let (exists, _) = run(&["query", KEY, "/v", VALUE]);
        if !exists {
            return Ok(());
        }
        let (ok, output) = run(&["delete", KEY, "/v", VALUE, "/f"]);
        if ok {
            Ok(())
        } else {
            Err(format!("移除开机启动项失败：{}", output.trim()))
        }
    }
}

#[cfg(not(windows))]
pub fn apply(enabled: bool, _silent: bool) -> Result<(), String> {
    if enabled {
        Err("当前平台不支持开机自启动设置".into())
    } else {
        Ok(())
    }
}
