//! 当前用户开机自启动：Windows 写 `HKCU\...\Run`，Linux 写
//! `$XDG_CONFIG_HOME/autostart/myhomo.desktop`。两者都不需要管理员权限。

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

#[cfg(all(not(windows), unix))]
pub fn apply(enabled: bool, silent: bool) -> Result<(), String> {
    use std::fs;

    let dir = super::build_info::config_dir().join("autostart");
    let file = dir.join("myhomo.desktop");
    if !enabled {
        return match fs::remove_file(&file) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("移除开机启动项失败：{error}")),
        };
    }
    let exe = std::env::current_exe().map_err(|error| format!("读取程序路径失败：{error}"))?;
    fs::create_dir_all(&dir).map_err(|error| format!("创建自启动目录失败：{error}"))?;
    let mut exec = desktop_exec_quote(&exe);
    if silent {
        exec.push_str(" --silent");
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=myhomo\nComment=Concord 桌面控制台\nExec={exec}\nTerminal=false\nCategories=Network;\nX-GNOME-Autostart-enabled=true\n"
    );
    fs::write(&file, entry).map_err(|error| format!("写入开机启动项失败：{error}"))
}

#[cfg(all(not(windows), unix))]
fn desktop_exec_quote(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    let needs_quote = text
        .chars()
        .any(|c| c.is_whitespace() || "\"'\\><~|&;$*?#()`.«»".contains(c));
    if !needs_quote {
        return text.into_owned();
    }
    let mut escaped = String::with_capacity(text.len() + 2);
    escaped.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.push('"');
    escaped
}

#[cfg(not(any(windows, unix)))]
pub fn apply(enabled: bool, _silent: bool) -> Result<(), String> {
    if enabled {
        Err("当前平台不支持开机自启动设置".into())
    } else {
        Ok(())
    }
}

#[cfg(all(test, not(windows), unix))]
mod tests {
    use std::path::Path;

    #[test]
    fn desktop_exec_quotes_paths_with_spaces_and_specials() {
        assert_eq!(
            super::desktop_exec_quote(Path::new("/usr/bin/myhomo")),
            "/usr/bin/myhomo"
        );
        assert_eq!(
            super::desktop_exec_quote(Path::new("/opt/my homo/myhomo")),
            "\"/opt/my homo/myhomo\""
        );
        assert_eq!(
            super::desktop_exec_quote(Path::new("/opt/a\"b$c/myhomo")),
            "\"/opt/a\\\"b\\$c/myhomo\""
        );
    }
}
