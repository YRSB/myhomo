//! 单实例控制：确保同一用户会话只运行一个 myhomo。
//! 第二次启动时唤起已有实例的主窗口，随后第二个进程退出。

/// 尝试成为主实例。
///
/// 返回 `true` 表示当前进程是主实例；返回 `false` 表示已有实例在运行
/// （非静默启动时已尝试唤起旧实例），调用方应直接退出。
pub fn acquire(silent: bool) -> bool {
    #[cfg(windows)]
    {
        windows_impl(silent)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl(silent)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = silent;
        true
    }
}

#[cfg(windows)]
fn windows_impl(silent: bool) -> bool {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    static HANDLE: AtomicIsize = AtomicIsize::new(0);

    let name: Vec<u16> = "Local\\myhomo-single-instance\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        // 创建互斥量失败时宽容放行，避免因系统异常完全无法启动。
        return true;
    }
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        unsafe { CloseHandle(handle) };
        if !silent {
            for attempt in 0..40 {
                if crate::backend::tray::activate_existing() {
                    break;
                }
                if attempt < 39 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
        false
    } else {
        // 句柄一直持有到进程退出，由系统释放。
        HANDLE.store(handle as isize, Ordering::SeqCst);
        true
    }
}

#[cfg(target_os = "linux")]
fn linux_impl(silent: bool) -> bool {
    use std::io::{BufRead, BufReader, Write};
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

    fn address() -> Option<SocketAddr> {
        let name = format!("myhomo-instance-{}", unsafe { libc::geteuid() });
        SocketAddr::from_abstract_name(name.as_bytes()).ok()
    }

    let Some(addr) = address() else {
        return true;
    };
    match UnixListener::bind_addr(&addr) {
        Ok(listener) => {
            let _ = std::thread::Builder::new()
                .name("myhomo-single-instance".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_ok() && line.trim() == "show" {
                            crate::backend::tray::request_show_from_ipc();
                        }
                    }
                });
            true
        }
        Err(_) => {
            if !silent
                && let Ok(mut stream) = UnixStream::connect_addr(&addr)
            {
                let _ = stream.write_all(b"show\n");
            }
            false
        }
    }
}
