use std::path::Path;

use serde::{Deserialize, Serialize};

pub const SERVICE_NAME: &str = "MyHomoHelperService";

#[derive(Clone, Copy, Debug, Default)]
pub struct HelperStatus {
    pub running: bool,
    pub pid: u32,
}

/// 已安装 Helper 的探测结果：`ready` 表示已注册的服务可响应或可启动，
/// `current` 表示其构建标识与当前应用一致。
#[derive(Clone, Copy, Debug, Default)]
pub struct HelperProbe {
    pub ready: bool,
    pub current: bool,
}

#[derive(Serialize, Deserialize)]
struct HelperRequest {
    cmd: String,
}

#[derive(Serialize, Deserialize, Default)]
struct HelperResponse {
    ok: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    running: bool,
    #[serde(default)]
    pid: u32,
    /// 当前服务构建的标识；旧版本 Helper 不返回该字段，按空值视为过旧。
    #[serde(default)]
    identity: String,
}

/// 处理 Helper 相关命令行模式（服务安装/卸载、SCM 服务入口）。
/// 返回 `Some(exit_code)` 表示当前进程只应执行 Helper 任务并退出，不启动 GUI。
pub fn try_run_cli() -> Option<i32> {
    imp::try_run_cli()
}

/// 检查已安装的 Helper 服务是否可用（运行中或已注册可按需启动）。
pub fn is_ready() -> bool {
    probe().ready
}

/// 探测已安装 Helper 的就绪与版本匹配状态：优先 ping 命名管道，服务按需
/// 停止时回退到服务注册信息校验。
pub fn probe() -> HelperProbe {
    imp::probe()
}

/// 确保 Helper 服务可用：未注册时以一次 UAC 注册指向安装目录固定文件的服务，
/// GUI 本身不重启；运行时不会复制自身或释放可执行文件。
pub fn authorize(data_dir: &Path) -> Result<(), String> {
    imp::authorize(data_dir)
}

/// 卸载 Helper 服务注册：先结束它托管的内核，再以一次 UAC 移除服务；安装包
/// 放置的 Helper 与内核文件由安装器/卸载器管理，不在这里删除。
pub fn uninstall() -> Result<(), String> {
    imp::uninstall()
}

pub fn start_kernel() -> Result<u32, String> {
    imp::start_kernel()
}

pub fn stop_kernel() -> Result<(), String> {
    imp::stop_kernel()
}

pub fn status() -> Result<HelperStatus, String> {
    imp::status()
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::fs::{self, OpenOptions};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::path::{Component, Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::ptr::null;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use super::{HelperProbe, HelperRequest, HelperResponse, HelperStatus, SERVICE_NAME};
    use super::super::build_info::{
        HELPER_EXE_FILENAME, HELPER_IDENTITY, bundled_kernel_size, kernel_sidecar_filename,
    };
    use windows_service::service::{
        Service, ServiceAccess, ServiceControlAccept, ServiceErrorControl, ServiceExitCode, ServiceInfo,
        ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_FILE_NOT_FOUND, ERROR_PIPE_CONNECTED, GENERIC_READ,
        GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Services::SetServiceObjectSecurity;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken, WaitForSingleObject,
        CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    const DISPLAY_NAME: &str = "MyHomo Helper Service";
    const PIPE_NAME: &str = r"\\.\pipe\myhomo-helper";
    const ERROR_CANCELLED: u32 = 1223;
    const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;

    static RUNTIME: OnceLock<Arc<HelperRuntime>> = OnceLock::new();

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn program_data_dir() -> PathBuf {
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
    }

    fn helper_log_path() -> PathBuf {
        program_data_dir().join("MyHomo").join("helper.log")
    }

    fn helper_log(message: &str) {
        let path = helper_log_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or_default();
            let _ = writeln!(file, "[{stamp}] pid={} {message}", std::process::id());
        }
    }

    fn log_tail(path: &Path, max_chars: usize) -> String {
        let Ok(text) = fs::read_to_string(path) else {
            return String::new();
        };
        let total = text.chars().count();
        let tail: String = if total > max_chars {
            text.chars().skip(total - max_chars).collect()
        } else {
            text
        };
        tail.trim().replace(['\r', '\n'], " | ")
    }

    fn arg_value(args: &[String], key: &str) -> Option<String> {
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            if arg == key {
                return args.get(index + 1).cloned();
            }
            if let Some(rest) = arg.strip_prefix(&format!("{key}=")) {
                return Some(rest.to_string());
            }
            index += 1;
        }
        None
    }

    fn quote_arg(value: &OsStr) -> String {
        let text = value.to_string_lossy();
        let mut quoted = String::with_capacity(text.len() + 2);
        quoted.push('"');
        let mut backslashes = 0usize;
        for ch in text.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
                quoted.push('"');
                backslashes = 0;
            } else {
                if backslashes > 0 {
                    quoted.extend(std::iter::repeat_n('\\', backslashes));
                    backslashes = 0;
                }
                quoted.push(ch);
            }
        }
        quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
        quoted.push('"');
        quoted
    }

    fn current_user_sid() -> Result<String, String> {
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(format!("打开当前进程令牌失败（错误 {}）", GetLastError()));
            }
            let result = token_user_sid(token);
            CloseHandle(token);
            result
        }
    }

    fn process_user_sid(pid: u32) -> Result<String, String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return Err(format!("打开进程 {pid} 失败（错误 {}）", GetLastError()));
            }
            let mut token: HANDLE = std::ptr::null_mut();
            let ok = OpenProcessToken(process, TOKEN_QUERY, &mut token);
            let open_error = GetLastError();
            CloseHandle(process);
            if ok == 0 {
                return Err(format!("打开进程令牌失败（错误 {open_error}）"));
            }
            let result = token_user_sid(token);
            CloseHandle(token);
            result
        }
    }

    unsafe fn token_user_sid(token: HANDLE) -> Result<String, String> {
        let mut needed = 0u32;
        unsafe {
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        }
        if needed == 0 {
            return Err(format!("读取令牌用户 SID 失败（错误 {}）", unsafe { GetLastError() }));
        }
        let mut buffer = vec![0u8; needed as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(format!("读取令牌用户 SID 失败（错误 {}）", unsafe { GetLastError() }));
        }
        let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
        sid_to_string(user.User.Sid)
    }

    fn sid_to_string(sid: PSID) -> Result<String, String> {
        let mut raw: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(sid, &mut raw) } == 0 {
            return Err(format!("转换 SID 失败（错误 {}）", unsafe { GetLastError() }));
        }
        let mut len = 0usize;
        unsafe {
            while *raw.add(len) != 0 {
                len += 1;
            }
        }
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, len) });
        unsafe {
            LocalFree(raw.cast());
        }
        Ok(text)
    }

    fn normalized_components(path: &Path) -> Vec<String> {
        path.components()
            .filter_map(|component| match component {
                Component::Prefix(prefix) => Some(
                    prefix
                        .as_os_str()
                        .to_string_lossy()
                        .trim_start_matches(r"\\?\")
                        .to_lowercase(),
                ),
                Component::RootDir => Some("\\".to_string()),
                Component::Normal(part) => Some(part.to_string_lossy().to_lowercase()),
                Component::CurDir | Component::ParentDir => None,
            })
            .collect()
    }

    fn path_starts_with(path: &Path, parent: &Path) -> bool {
        let path = normalized_components(path);
        let parent = normalized_components(parent);
        !parent.is_empty() && path.len() >= parent.len() && path[..parent.len()] == parent[..]
    }

    fn user_profile_dir() -> Option<PathBuf> {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let path = PathBuf::from(profile);
            if path.is_dir() {
                return Some(path);
            }
        }
        let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
        appdata.parent()?.parent().map(Path::to_path_buf)
    }

    fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
        let text = path.as_os_str().to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{rest}"))
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            PathBuf::from(rest)
        } else {
            path
        }
    }

    fn validated_data_dir(data_dir: &Path) -> Result<PathBuf, String> {
        let canonical_data = fs::canonicalize(data_dir)
            .map_err(|e| format!("无法解析数据目录 {}：{e}", data_dir.display()))?;
        let Some(profile) = user_profile_dir() else {
            return Err("无法确定当前用户配置文件目录".into());
        };
        let canonical_profile = fs::canonicalize(&profile).unwrap_or(profile);
        if !path_starts_with(&canonical_data, &canonical_profile) {
            return Err(format!(
                "数据目录必须位于当前用户配置文件目录内：{}",
                canonical_data.display()
            ));
        }
        Ok(strip_verbatim_prefix(canonical_data))
    }

    fn attach_kill_on_close_job(child: &Child) -> Option<OwnedHandle> {
        use std::ffi::c_void;
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            let assigned = AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
            if configured == 0 || assigned == 0 {
                CloseHandle(job);
                return None;
            }
            Some(OwnedHandle::from_raw_handle(job as _))
        }
    }

    /// Locates and validates the kernel sidecar placed by the installer.
    /// Both the service and the GUI only read this file; nothing is copied or
    /// extracted at runtime.
    fn locate_helper_kernel(install_dir: &Path) -> Result<PathBuf, String> {
        let path = install_dir.join("bin").join(kernel_sidecar_filename());
        let expected_size = bundled_kernel_size();
        let valid = fs::metadata(&path)
            .map(|meta| expected_size > 0 && meta.len() == expected_size)
            .unwrap_or(false);
        if !valid {
            return Err(format!(
                "Helper 内核文件缺失或与当前版本不匹配：{}（请重新安装 myhomo 或更新 Helper 服务）",
                path.display()
            ));
        }
        Ok(path)
    }

    fn remove_sidecar_with_retry(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while path.exists() && Instant::now() < deadline {
            match fs::remove_file(path) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Removes older installer-managed Helper and kernel files after the old
    /// service has been stopped. Files still locked after a short wait are
    /// left behind and cleaned up by a later update or the uninstaller.
    fn cleanup_old_sidecars(install_dir: &Path) {
        let current_helper = install_dir.join(HELPER_EXE_FILENAME);
        if let Ok(entries) = fs::read_dir(install_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path == current_helper {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                let old_helper = name == "myhomo-helper.exe"
                    || (name.starts_with("myhomo-helper-") && name.ends_with(".exe"));
                if old_helper {
                    remove_sidecar_with_retry(&path);
                }
            }
        }
        let bin = install_dir.join("bin");
        let current_kernel = kernel_sidecar_filename();
        if let Ok(entries) = fs::read_dir(&bin) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let old_kernel =
                    name == "concord.exe" || (name.starts_with("concord-") && name.ends_with(".exe"));
                if old_kernel && name != current_kernel {
                    remove_sidecar_with_retry(&entry.path());
                }
            }
        }
    }

    struct RunningKernel {
        child: Child,
        _job: Option<OwnedHandle>,
    }

    struct HelperRuntime {
        owner_sid: String,
        data_dir: PathBuf,
        kernel_exe: PathBuf,
        kernel: Mutex<Option<RunningKernel>>,
        kernel_owner: Mutex<Option<u32>>,
    }

    impl HelperRuntime {
        fn new(owner_sid: String, data_dir: PathBuf) -> Result<Self, String> {
            let exe = std::env::current_exe().map_err(|e| format!("读取 Helper 程序路径失败：{e}"))?;
            let install_dir = exe
                .parent()
                .ok_or_else(|| "无法确定 Helper 安装目录".to_string())?;
            let kernel_exe = locate_helper_kernel(install_dir)?;
            Ok(Self {
                owner_sid,
                data_dir,
                kernel_exe,
                kernel: Mutex::new(None),
                kernel_owner: Mutex::new(None),
            })
        }

        fn start_kernel(&self, owner_pid: u32) -> Result<u32, String> {
            let mut slot = self.kernel.lock().unwrap_or_else(|e| e.into_inner());
            stop_running(&mut slot);
            let config = self.data_dir.join("runtime.yaml");
            if !config.exists() {
                return Err(format!(
                    "未找到运行配置：{}（请先在 myhomo 中配置订阅）",
                    config.display()
                ));
            }
            let log_path = self.data_dir.join("concord.log");
            let log = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&log_path)
                .map_err(|e| format!("无法打开内核日志文件：{e}"))?;
            let log_err = log.try_clone().map_err(|e| format!("无法复制日志句柄：{e}"))?;
            let mut command = Command::new(&self.kernel_exe);
            command
                .arg("run")
                .arg("-d")
                .arg(&self.data_dir)
                .arg("-f")
                .arg(&config)
                .stdin(Stdio::null())
                .stdout(Stdio::from(log))
                .stderr(Stdio::from(log_err))
                .creation_flags(CREATE_NO_WINDOW);
            let child = command
                .spawn()
                .map_err(|e| format!("启动 Concord 内核失败：{e}"))?;
            let pid = child.id();
            let job = attach_kill_on_close_job(&child);
            *slot = Some(RunningKernel { child, _job: job });
            if let Ok(mut owner) = self.kernel_owner.lock() {
                *owner = Some(owner_pid);
            }
            Ok(pid)
        }

        fn stop_kernel(&self) {
            let mut slot = self.kernel.lock().unwrap_or_else(|e| e.into_inner());
            stop_running(&mut slot);
            if let Ok(mut owner) = self.kernel_owner.lock() {
                *owner = None;
            }
        }

        fn current_owner(&self) -> Option<u32> {
            self.kernel_owner.lock().ok().and_then(|owner| *owner)
        }

        fn status(&self) -> HelperStatus {
            let mut slot = self.kernel.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_mut() {
                Some(running) => match running.child.try_wait() {
                    Ok(Some(_)) | Err(_) => {
                        slot.take();
                        if let Ok(mut owner) = self.kernel_owner.lock() {
                            *owner = None;
                        }
                        HelperStatus::default()
                    }
                    Ok(None) => HelperStatus {
                        running: true,
                        pid: running.child.id(),
                    },
                },
                None => HelperStatus::default(),
            }
        }
    }

    fn stop_running(slot: &mut Option<RunningKernel>) {
        if let Some(mut running) = slot.take() {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
    }

    fn handle_request(runtime: &HelperRuntime, request: HelperRequest, client_pid: u32) -> HelperResponse {
        match request.cmd.as_str() {
            "ping" => {
                let status = runtime.status();
                HelperResponse {
                    ok: true,
                    message: "pong".into(),
                    running: status.running,
                    pid: status.pid,
                    identity: HELPER_IDENTITY.to_string(),
                }
            }
            "start" => match runtime.start_kernel(client_pid) {
                Ok(pid) => HelperResponse {
                    ok: true,
                    message: String::new(),
                    running: true,
                    pid,
                    identity: HELPER_IDENTITY.to_string(),
                },
                Err(message) => HelperResponse {
                    ok: false,
                    message,
                    running: false,
                    pid: 0,
                    identity: HELPER_IDENTITY.to_string(),
                },
            },
            "stop" => {
                runtime.stop_kernel();
                HelperResponse {
                    ok: true,
                    message: String::new(),
                    running: false,
                    pid: 0,
                    identity: HELPER_IDENTITY.to_string(),
                }
            }
            "status" => {
                let status = runtime.status();
                HelperResponse {
                    ok: true,
                    message: String::new(),
                    running: status.running,
                    pid: status.pid,
                    identity: HELPER_IDENTITY.to_string(),
                }
            }
            other => HelperResponse {
                ok: false,
                message: format!("未知 Helper 指令：{other}"),
                running: false,
                pid: 0,
                identity: HELPER_IDENTITY.to_string(),
            },
        }
    }

    fn read_pipe_request(pipe: HANDLE) -> Option<String> {
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    pipe,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read as usize]);
            if request.contains(&b'\n') || request.len() > 64 * 1024 {
                break;
            }
        }
        String::from_utf8(request).ok()
    }

    fn write_pipe_response(pipe: HANDLE, response: &HelperResponse) -> bool {
        let Ok(mut payload) = serde_json::to_string(response) else {
            return false;
        };
        payload.push('\n');
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                pipe,
                payload.as_ptr(),
                payload.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        unsafe {
            FlushFileBuffers(pipe);
        }
        ok != 0 && written as usize == payload.len()
    }

    fn pipe_server_loop(runtime: Arc<HelperRuntime>) -> Result<(), String> {
        let sddl = wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)");
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut descriptor_size = 0u32;
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                &mut descriptor_size,
            )
        };
        if ok == 0 {
            return Err(format!("创建管道安全描述符失败（错误 {}）", unsafe { GetLastError() }));
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let name = wide(PIPE_NAME);
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                &attributes,
            )
        };
        let create_error = unsafe { GetLastError() };
        unsafe {
            LocalFree(descriptor.cast());
        }
        if pipe == INVALID_HANDLE_VALUE {
            return Err(format!("创建 Helper 命名管道失败（错误 {create_error}）"));
        }
        loop {
            let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) };
            if connected == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_PIPE_CONNECTED {
                    helper_log(&format!("ConnectNamedPipe failed: {error}"));
                    unsafe {
                        CloseHandle(pipe);
                    }
                    return Err(format!("等待 Helper 客户端连接失败（错误 {error}）"));
                }
            }
            let mut client_pid = 0u32;
            let allowed = unsafe { GetNamedPipeClientProcessId(pipe, &mut client_pid) } != 0
                && process_user_sid(client_pid)
                    .map(|sid| sid == runtime.owner_sid)
                    .unwrap_or(false);
            if allowed {
                if let Some(line) = read_pipe_request(pipe) {
                    let request = serde_json::from_str::<HelperRequest>(line.trim()).unwrap_or(HelperRequest {
                        cmd: String::new(),
                    });
                    let response = handle_request(&runtime, request, client_pid);
                    write_pipe_response(pipe, &response);
                }
            }
            unsafe {
                DisconnectNamedPipe(pipe);
            }
        }
    }

    define_windows_service!(ffi_service_main, service_main);

    fn service_main(_arguments: Vec<OsString>) {
        if let Err(error) = run_service() {
            helper_log(&format!("service stopped with error: {error}"));
        }
    }

    fn run_service() -> windows_service::Result<()> {
        let Some(runtime) = RUNTIME.get().cloned() else {
            helper_log("service runtime missing");
            return Ok(());
        };
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let owner_stop_tx = stop_tx.clone();
        let event_handler = move |event| match event {
            windows_service::service::ServiceControl::Stop
            | windows_service::service::ServiceControl::Shutdown => {
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            windows_service::service::ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        };
        let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)?;
        let pipe_runtime = runtime.clone();
        std::thread::spawn(move || {
            if let Err(error) = pipe_server_loop(pipe_runtime) {
                helper_log(&format!("pipe server ended: {error}"));
            }
        });
        let watch_runtime = runtime.clone();
        std::thread::spawn(move || owner_watch_loop(watch_runtime, owner_stop_tx));
        status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Running,
            controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        })?;
        helper_log("service running");
        let _ = stop_rx.recv();
        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::StopPending,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 1,
            wait_hint: Duration::from_secs(5),
            process_id: None,
        });
        runtime.stop_kernel();
        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Stopped,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
        helper_log("service stopped");
        Ok(())
    }

    fn process_alive(pid: u32) -> bool {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = unsafe { GetExitCodeProcess(process, &mut code) };
        unsafe {
            CloseHandle(process);
        }
        ok != 0 && code == STILL_ACTIVE as u32
    }

    fn owner_watch_loop(runtime: Arc<HelperRuntime>, stop_tx: std::sync::mpsc::Sender<()>) {
        let mut idle_since: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            match runtime.current_owner() {
                Some(owner) => {
                    idle_since = None;
                    if !process_alive(owner) {
                        helper_log("owner GUI exited; stopping helper kernel and service");
                        runtime.stop_kernel();
                        let _ = stop_tx.send(());
                        break;
                    }
                }
                None => {
                    let since = *idle_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_secs(15) {
                        helper_log("helper service idle; stopping on-demand service");
                        let _ = stop_tx.send(());
                        break;
                    }
                }
            }
        }
    }

    fn remove_service(manager: &ServiceManager) -> Result<(), String> {
        let service = match manager.open_service(
            SERVICE_NAME,
            ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE,
        ) {
            Ok(service) => service,
            Err(_) => return Ok(()),
        };
        let _ = service.stop();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match service.query_status() {
                Ok(status) if status.current_state == ServiceState::Stopped => break,
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        service
            .delete()
            .map_err(|e| format!("删除旧的 Helper 服务失败：{e}"))?;
        drop(service);
        for _ in 0..30 {
            if manager
                .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)
                .is_err()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn stop_service_handle(service: &Service) {
        if service.stop().is_err() {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match service.query_status() {
                Ok(status) if status.current_state == ServiceState::Stopped => break,
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn stop_service_if_running() {
        let Ok(manager) =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        else {
            return;
        };
        let Ok(service) = manager.open_service(
            SERVICE_NAME,
            ServiceAccess::STOP | ServiceAccess::QUERY_STATUS,
        ) else {
            return;
        };
        if matches!(
            service.query_status(),
            Ok(status) if status.current_state == ServiceState::Running
        ) {
            stop_service_handle(&service);
        }
    }

    fn expected_helper_exe() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        Some(dir.join(HELPER_EXE_FILENAME))
    }

    /// `QueryServiceConfig` returns the full quoted command line, including
    /// arguments; split it into tokens without interpreting shell syntax.
    fn split_command_line(command: &Path) -> Vec<String> {
        let raw = command.as_os_str().to_string_lossy();
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        let mut has_token = false;
        for ch in raw.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    has_token = true;
                }
                ch if ch.is_whitespace() && !in_quotes => {
                    if has_token {
                        tokens.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                ch => {
                    current.push(ch);
                    has_token = true;
                }
            }
        }
        if has_token {
            tokens.push(current);
        }
        tokens
    }

    /// 从已注册服务的命令行继承 `--owner-sid` 与 `--data-dir`，供安装器
    /// 升级 Helper 时沿用原本授权的账户与数据目录。
    pub(super) fn service_launch_params(command: &Path) -> Option<(String, PathBuf)> {
        let tokens = split_command_line(command);
        let value_after = |key: &str| {
            tokens
                .iter()
                .position(|token| token == key)
                .and_then(|index| tokens.get(index + 1))
        };
        let owner_sid = value_after("--owner-sid")
            .filter(|value| !value.is_empty())?
            .clone();
        let data_dir = value_after("--data-dir")
            .filter(|value| !value.is_empty())?;
        Some((owner_sid, PathBuf::from(data_dir)))
    }

    /// `QueryServiceConfig` returns the full quoted command line, including
    /// arguments; extract the executable path and compare it to our sidecar.
    pub(super) fn service_command_matches(command: &Path, expected: &Path) -> bool {
        let raw = command.as_os_str().to_string_lossy();
        let trimmed = raw.trim();
        let program = if let Some(rest) = trimmed.strip_prefix('"') {
            rest.split('"').next().unwrap_or("").to_string()
        } else {
            let expected_text = expected.as_os_str().to_string_lossy();
            if let Some(rest) = trimmed.strip_prefix(expected_text.as_ref()) {
                if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                    expected_text.to_string()
                } else {
                    trimmed.split_whitespace().next().unwrap_or("").to_string()
                }
            } else {
                trimmed.split_whitespace().next().unwrap_or("").to_string()
            }
        };
        normalized_components(Path::new(&program)) == normalized_components(expected)
    }

    /// Returns whether the registered service points at the sidecar Helper
    /// installed beside this app. Works even while the on-demand service is
    /// stopped, so the UI and startup path do not mistake it for missing.
    fn service_path_matches_current() -> Option<bool> {
        let manager =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).ok()?;
        let service = manager
            .open_service(
                SERVICE_NAME,
                ServiceAccess::QUERY_STATUS | ServiceAccess::QUERY_CONFIG,
            )
            .ok()?;
        let config = service.query_config().ok()?;
        let expected = expected_helper_exe()?;
        if !service_command_matches(&config.executable_path, &expected) {
            return Some(false);
        }
        let Some(install_dir) = expected.parent() else {
            return Some(false);
        };
        Some(expected.is_file() && locate_helper_kernel(install_dir).is_ok())
    }

    fn ensure_service_running() -> Result<(), String> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
            .map_err(|e| format!("打开服务管理器失败：{e}"))?;
        let service = manager
            .open_service(
                SERVICE_NAME,
                ServiceAccess::START | ServiceAccess::QUERY_STATUS,
            )
            .map_err(|e| format!("Helper 服务未安装或无法访问：{e}"))?;
        let mut start_requested = false;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let status = service
                .query_status()
                .map_err(|e| format!("查询 Helper 服务状态失败：{e}"))?;
            match status.current_state {
                ServiceState::Running => return Ok(()),
                ServiceState::Stopped => {
                    if start_requested {
                        return Err(format!(
                            "Helper 服务启动后立即停止：{}",
                            log_tail(&helper_log_path(), 500)
                        ));
                    }
                    service
                        .start::<&OsStr>(&[])
                        .map_err(|e| format!("启动 Helper 服务失败：{e}"))?;
                    start_requested = true;
                }
                ServiceState::StartPending => {}
                ServiceState::StopPending => {
                    start_requested = false;
                }
                other => return Err(format!("Helper 服务状态异常：{other:?}")),
            }
            if Instant::now() >= deadline {
                return Err("Helper 服务启动超时".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Grants the installing user permission to start, stop and query the
    /// on-demand service without another UAC prompt, while keeping service
    /// configuration and deletion admin-only.
    fn set_service_dacl(service: &Service, owner_sid: &str) -> Result<(), String> {
        let sddl = format!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;CCLCRPWPLORC;;;{owner_sid})");
        let sddl_wide = wide(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut descriptor_size = 0u32;
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                &mut descriptor_size,
            )
        };
        if ok == 0 {
            return Err(format!(
                "创建 Helper 服务安全描述符失败（错误 {}）",
                unsafe { GetLastError() }
            ));
        }
        let ok = unsafe { SetServiceObjectSecurity(service.raw_handle(), DACL_SECURITY_INFORMATION, descriptor) };
        let error = unsafe { GetLastError() };
        unsafe {
            LocalFree(descriptor.cast());
        }
        if ok == 0 {
            return Err(format!("设置 Helper 服务访问权限失败（错误 {error}）"));
        }
        Ok(())
    }

    /// 创建并校验按需 Helper 服务：指向当前安装目录按构建身份命名的 Helper 文件，
    /// 授予安装账户最小权限 DACL，启动一次确认能加载旁路内核后恢复停止状态。
    fn configure_helper_service(
        manager: &ServiceManager,
        helper_exe: &Path,
        owner_sid: &str,
        data_dir: &Path,
    ) -> Result<(), String> {
        let launch_arguments = vec![
            OsString::from("--helper-service"),
            OsString::from("--owner-sid"),
            OsString::from(owner_sid),
            OsString::from("--data-dir"),
            data_dir.as_os_str().to_os_string(),
        ];
        let info = ServiceInfo {
            name: OsString::from(SERVICE_NAME),
            display_name: OsString::from(DISPLAY_NAME),
            service_type: ServiceType::OWN_PROCESS,
            // 仅按需运行：由应用在启动 Helper 托管的内核前拉起，停止内核或
            // 应用退出后随之停止，不再是开机常驻的 SYSTEM 服务。
            start_type: ServiceStartType::OnDemand,
            error_control: ServiceErrorControl::Normal,
            executable_path: helper_exe.to_path_buf(),
            launch_arguments,
            dependencies: Vec::new(),
            account_name: None,
            account_password: None,
        };
        let service = manager
            .create_service(
                &info,
                ServiceAccess::START
                    | ServiceAccess::QUERY_STATUS
                    | ServiceAccess::STOP
                    | ServiceAccess::WRITE_DAC,
            )
            .map_err(|e| format!("注册 Helper 服务失败：{e}"))?;
        set_service_dacl(&service, owner_sid)?;
        // Start once to verify the service runtime finds the sidecar kernel
        // and binds its pipe, then return to the stopped on-demand state.
        service
            .start::<&OsStr>(&[])
            .map_err(|e| format!("启动 Helper 服务失败：{e}"))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match service.query_status() {
                Ok(status) if status.current_state == ServiceState::Running => break,
                Ok(status) if status.current_state == ServiceState::Stopped => {
                    return Err(format!(
                        "Helper 服务启动后立即停止：{}",
                        log_tail(&helper_log_path(), 500)
                    ));
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err("Helper 服务启动超时".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        stop_service_handle(&service);
        Ok(())
    }

    fn install_helper(owner_pid: u32, data_dir: &Path) -> Result<(), String> {
        let owner_sid = process_user_sid(owner_pid).map_err(|e| format!("读取请求账户失败：{e}"))?;
        let my_sid = current_user_sid()?;
        if owner_sid != my_sid {
            return Err("请求账户与安装账户不一致".into());
        }
        let data_dir = validated_data_dir(data_dir)?;
        let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
        let install_dir = exe
            .parent()
            .ok_or_else(|| "无法确定安装目录".to_string())?
            .to_path_buf();
        let helper_exe = install_dir.join(HELPER_EXE_FILENAME);
        if !helper_exe.is_file() {
            return Err(format!(
                "未找到安装目录中的 Helper 组件：{}（请使用安装包安装 myhomo 后再启用 TUN）",
                helper_exe.display()
            ));
        }
        locate_helper_kernel(&install_dir)?;
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(|e| format!("打开服务管理器失败：{e}"))?;
        remove_service(&manager)?;
        cleanup_old_sidecars(&install_dir);
        configure_helper_service(&manager, &helper_exe, &owner_sid, &data_dir)?;
        helper_log("helper installed; service configured for on-demand use");
        Ok(())
    }

    pub(super) enum ServiceSyncPlan {
        NoService,
        Current,
        Recreate {
            owner_sid: String,
            data_dir: PathBuf,
        },
    }

    /// 纯函数决定安装器同步动作：未注册时保持首次启用 TUN 的显式授权流程；
    /// 已指向当前 Helper 时不动服务，避免打断正在运行的 TUN；否则继承旧服务
    /// 的账户与数据目录并重建服务。
    pub(super) fn plan_service_sync(
        existing_command: Option<&Path>,
        expected_helper: &Path,
    ) -> Result<ServiceSyncPlan, String> {
        let Some(existing_command) = existing_command else {
            return Ok(ServiceSyncPlan::NoService);
        };
        if service_command_matches(existing_command, expected_helper) {
            return Ok(ServiceSyncPlan::Current);
        }
        let (owner_sid, data_dir) = service_launch_params(existing_command)
            .ok_or_else(|| "无法从现有 Helper 服务配置读取账户与数据目录".to_string())?;
        Ok(ServiceSyncPlan::Recreate { owner_sid, data_dir })
    }

    fn sync_helper_service() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
        let install_dir = exe
            .parent()
            .ok_or_else(|| "无法确定安装目录".to_string())?
            .to_path_buf();
        let helper_exe = install_dir.join(HELPER_EXE_FILENAME);
        if !helper_exe.is_file() {
            return Err(format!(
                "未找到安装目录中的 Helper 组件：{}",
                helper_exe.display()
            ));
        }
        locate_helper_kernel(&install_dir)?;
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(|e| format!("打开服务管理器失败：{e}"))?;
        let existing_command = match manager.open_service(
            SERVICE_NAME,
            ServiceAccess::QUERY_STATUS | ServiceAccess::QUERY_CONFIG,
        ) {
            Ok(service) => Some(
                service
                    .query_config()
                    .map_err(|e| format!("读取 Helper 服务配置失败：{e}"))?
                    .executable_path,
            ),
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) =>
            {
                None
            }
            Err(error) => return Err(format!("打开 Helper 服务失败：{error}")),
        };
        match plan_service_sync(existing_command.as_deref(), &helper_exe)? {
            ServiceSyncPlan::NoService | ServiceSyncPlan::Current => Ok(()),
            ServiceSyncPlan::Recreate { owner_sid, data_dir } => {
                remove_service(&manager)?;
                cleanup_old_sidecars(&install_dir);
                configure_helper_service(&manager, &helper_exe, &owner_sid, &data_dir)?;
                helper_log("helper service synchronized after install");
                Ok(())
            }
        }
    }

    fn uninstall_helper() -> Result<(), String> {
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(|e| format!("打开服务管理器失败：{e}"))?;
        remove_service(&manager)?;
        Ok(())
    }

    fn run_elevated_installer(data_dir: &Path, action: &str) -> Result<(), String> {
        let params = format!(
            "--install-helper --owner-pid {} --data-dir {}",
            std::process::id(),
            quote_arg(data_dir.as_os_str())
        );
        run_elevated(params, action)
    }

    fn run_elevated_uninstaller() -> Result<(), String> {
        run_elevated("--uninstall-helper".to_owned(), "卸载")
    }

    /// 以管理员身份运行本程序执行一条 Helper 命令，等待它结束并报告退出码。
    fn run_elevated(params: String, action: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let parameters = wide(&params);
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = parameters.as_ptr();
        info.nShow = SW_HIDE;
        let started = unsafe { ShellExecuteExW(&mut info) };
        if started == 0 {
            let error = unsafe { GetLastError() };
            if error == ERROR_CANCELLED {
                return Err("已取消管理员授权".into());
            }
            return Err(format!("请求管理员授权失败（错误 {error}）"));
        }
        if info.hProcess.is_null() {
            return Ok(());
        }
        let process = info.hProcess;
        let wait = unsafe { WaitForSingleObject(process, 20_000) };
        let mut code = 0u32;
        unsafe {
            GetExitCodeProcess(process, &mut code);
            CloseHandle(process);
        }
        if wait == WAIT_TIMEOUT {
            return Err(format!("等待 Helper {action}超时"));
        }
        if code != 0 {
            let tail = log_tail(&helper_log_path(), 500);
            return Err(if tail.is_empty() {
                format!("{action} Helper 失败（退出码 {code}）")
            } else {
                format!("{action} Helper 失败（退出码 {code}）：{tail}")
            });
        }
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        // 服务会连带结束它托管的内核；先正常停止，让界面与内核状态一致。
        let _ = stop_kernel();
        run_elevated_uninstaller()?;
        if probe().ready {
            return Err("Helper 服务仍在运行".into());
        }
        Ok(())
    }

    fn request_pipe(request: &HelperRequest, wait_ms: u32) -> Result<HelperResponse, String> {
        request_pipe_with_retry(request, wait_ms, 3, 20)
    }

    fn request_pipe_with_retry(
        request: &HelperRequest,
        wait_ms: u32,
        max_attempts: u32,
        retry_delay_ms: u64,
    ) -> Result<HelperResponse, String> {
        let name = wide(PIPE_NAME);
        let mut handle = INVALID_HANDLE_VALUE;
        for attempt in 0..max_attempts {
            let connected = unsafe { windows_sys::Win32::System::Pipes::WaitNamedPipeW(name.as_ptr(), wait_ms) };
            if connected == 0 {
                let error = unsafe { GetLastError() };
                if error == ERROR_FILE_NOT_FOUND && attempt + 1 < max_attempts {
                    std::thread::sleep(Duration::from_millis(retry_delay_ms));
                    continue;
                }
                return Err(if error == ERROR_FILE_NOT_FOUND {
                    "Helper 服务未安装".into()
                } else {
                    format!("Helper 服务未就绪（{error}）")
                });
            }
            let candidate = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if candidate == INVALID_HANDLE_VALUE {
                let error = unsafe { GetLastError() };
                if attempt + 1 < max_attempts {
                    std::thread::sleep(Duration::from_millis(retry_delay_ms));
                    continue;
                }
                return Err(format!("连接 Helper 服务失败（{error}）"));
            }
            handle = candidate;
            break;
        }
        let result = (|| {
            let mut payload = serde_json::to_string(request).map_err(|e| e.to_string())?;
            payload.push('\n');
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    handle,
                    payload.as_ptr(),
                    payload.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || written as usize != payload.len() {
                return Err("向 Helper 发送请求失败".to_string());
            }
            let mut response = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let mut read = 0u32;
                let ok = unsafe {
                    ReadFile(
                        handle,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut read,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 || read == 0 {
                    break;
                }
                response.extend_from_slice(&buffer[..read as usize]);
                if response.contains(&b'\n') {
                    break;
                }
            }
            if response.is_empty() {
                return Err("Helper 未返回响应".into());
            }
            serde_json::from_slice::<HelperResponse>(&response)
                .map_err(|e| format!("解析 Helper 响应失败：{e}"))
        })();
        unsafe {
            CloseHandle(handle);
        }
        result
    }

    pub fn probe() -> HelperProbe {
        if let Ok(response) = request_pipe(
            &HelperRequest {
                cmd: "ping".into(),
            },
            300,
        ) {
            if response.ok {
                return HelperProbe {
                    ready: true,
                    current: response.identity == HELPER_IDENTITY,
                };
            }
        }
        match service_path_matches_current() {
            Some(current) => HelperProbe {
                ready: true,
                current,
            },
            None => HelperProbe::default(),
        }
    }

    pub fn authorize(data_dir: &Path) -> Result<(), String> {
        let initial = probe();
        if initial.current {
            return Ok(());
        }
        run_elevated_installer(data_dir, if initial.ready { "更新" } else { "安装" })?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if probe().current {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let tail = log_tail(&helper_log_path(), 500);
                return Err(if tail.is_empty() {
                    "Helper 服务安装后未就绪或版本未更新".into()
                } else {
                    format!("Helper 服务安装后未就绪或版本未更新：{tail}")
                });
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn start_kernel() -> Result<u32, String> {
        ensure_service_running()?;
        match request_pipe_with_retry(
            &HelperRequest {
                cmd: "start".into(),
            },
            2000,
            20,
            100,
        ) {
            Ok(response) if response.ok => Ok(response.pid),
            Ok(response) => {
                stop_service_if_running();
                Err(response.message)
            }
            Err(error) => {
                stop_service_if_running();
                Err(error)
            }
        }
    }

    pub fn stop_kernel() -> Result<(), String> {
        let result = request_pipe(
            &HelperRequest {
                cmd: "stop".into(),
            },
            2000,
        )
        .and_then(|response| {
            if response.ok {
                Ok(())
            } else {
                Err(response.message)
            }
        });
        stop_service_if_running();
        result
    }

    pub fn status() -> Result<HelperStatus, String> {
        let response = request_pipe(
            &HelperRequest {
                cmd: "status".into(),
            },
            800,
        )?;
        if response.ok {
            Ok(HelperStatus {
                running: response.running,
                pid: response.pid,
            })
        } else {
            Err(response.message)
        }
    }

    pub fn try_run_cli() -> Option<i32> {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|arg| arg == "--install-helper") {
            let result = (|| {
                let owner_pid = arg_value(&args, "--owner-pid")
                    .and_then(|value| value.parse::<u32>().ok())
                    .ok_or_else(|| "缺少 --owner-pid".to_string())?;
                let data_dir = arg_value(&args, "--data-dir").ok_or_else(|| "缺少 --data-dir".to_string())?;
                install_helper(owner_pid, Path::new(&data_dir))
            })();
            if let Err(error) = &result {
                helper_log(&format!("install failed: {error}"));
            }
            return Some(if result.is_ok() { 0 } else { 1 });
        }
        if args.iter().any(|arg| arg == "--sync-helper-service") {
            let result = sync_helper_service();
            if let Err(error) = &result {
                helper_log(&format!("sync failed: {error}"));
            }
            return Some(if result.is_ok() { 0 } else { 1 });
        }
        if args.iter().any(|arg| arg == "--uninstall-helper") {
            let result = uninstall_helper();
            if let Err(error) = &result {
                helper_log(&format!("uninstall failed: {error}"));
            }
            return Some(if result.is_ok() { 0 } else { 1 });
        }
        if args.iter().any(|arg| arg == "--helper-service") {
            let result = (|| {
                let owner_sid = arg_value(&args, "--owner-sid").ok_or_else(|| "缺少 --owner-sid".to_string())?;
                let data_dir = arg_value(&args, "--data-dir").ok_or_else(|| "缺少 --data-dir".to_string())?;
                let runtime = HelperRuntime::new(owner_sid, PathBuf::from(data_dir))?;
                let _ = RUNTIME.set(Arc::new(runtime));
                service_dispatcher::start(SERVICE_NAME, ffi_service_main)
                    .map_err(|e| format!("启动服务分发器失败：{e}"))
            })();
            if let Err(error) = result {
                helper_log(&format!("helper service failed: {error}"));
                return Some(1);
            }
            return Some(0);
        }
        None
    }

}

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::super::build_info::{data_dir, kernel_sidecar_filename};
    use super::{HelperProbe, HelperStatus};

    /// CAP_NET_ADMIN：创建 TUN 网卡与修改路由所需的能力位。
    const CAP_NET_ADMIN_BIT: u32 = 12;
    const CAP_SPEC: &str = "cap_net_admin,cap_net_raw+ep";

    fn kernel_path(data_dir_override: Option<&Path>) -> Result<PathBuf, String> {
        let file_name = kernel_sidecar_filename();
        let mut candidates = Vec::with_capacity(3);
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("bin").join(&file_name));
            }
        }
        if let Some(dir) = data_dir_override {
            candidates.push(dir.join("bin").join(&file_name));
        }
        let fallback = data_dir().join("bin").join(&file_name);
        if !candidates.contains(&fallback) {
            candidates.push(fallback);
        }
        candidates
            .into_iter()
            .find(|path| path.is_file())
            .ok_or_else(|| {
                format!(
                    "未找到内核文件 bin/{file_name}；请先启动一次内核或使用完整安装包"
                )
            })
    }

    fn has_tun_caps(path: &Path) -> bool {
        let Ok(path_c) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        let Ok(name) = CString::new("security.capability") else {
            return false;
        };
        let mut buf = [0u8; 24];
        let len = unsafe {
            libc::getxattr(
                path_c.as_ptr(),
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        if len < 8 {
            return false;
        }
        let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let revision = magic & 0xff00_0000;
        if !matches!(revision, 0x0100_0000 | 0x0200_0000 | 0x0300_0000) {
            return false;
        }
        let effective = magic & 1 != 0;
        if !effective {
            return false;
        }
        let permitted = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        permitted & (1 << CAP_NET_ADMIN_BIT) != 0
    }

    fn find_program(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    }

    fn setcap(path: &Path, remove: bool) -> Result<(), String> {
        let tool = find_program("setcap").ok_or_else(|| {
            format!(
                "未找到 setcap（请安装 libcap），或手动执行：sudo setcap {CAP_SPEC} {}",
                path.display()
            )
        })?;
        let mut args: Vec<String> = vec![tool.to_string_lossy().into_owned()];
        if remove {
            args.push("-r".into());
        } else {
            args.push(CAP_SPEC.into());
        }
        args.push(path.to_string_lossy().into_owned());
        let output = Command::new("pkexec")
            .args(&args)
            .output()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    format!(
                        "未找到 pkexec（请安装 polkit），或手动执行：sudo setcap {CAP_SPEC} {}",
                        path.display()
                    )
                } else {
                    format!("调用 pkexec 失败：{error}")
                }
            })?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            Err(format!(
                "pkexec setcap 失败（{}）{}",
                output.status,
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ))
        }
    }

    pub fn try_run_cli() -> Option<i32> {
        None
    }

    pub fn probe() -> HelperProbe {
        let ready = kernel_path(None)
            .map(|path| has_tun_caps(&path))
            .unwrap_or(false);
        HelperProbe {
            ready,
            current: ready,
        }
    }

    pub fn authorize(data_dir: &Path) -> Result<(), String> {
        let path = kernel_path(Some(data_dir))?;
        setcap(&path, false)?;
        if has_tun_caps(&path) {
            Ok(())
        } else {
            Err(format!(
                "授权后仍未检测到内核 TUN 权限：{}（请确认文件能力已写入）",
                path.display()
            ))
        }
    }

    pub fn uninstall() -> Result<(), String> {
        let Ok(path) = kernel_path(None) else {
            return Ok(());
        };
        if !has_tun_caps(&path) {
            return Ok(());
        }
        setcap(&path, true)?;
        if has_tun_caps(&path) {
            Err("移除内核 TUN 权限失败".into())
        } else {
            Ok(())
        }
    }

    pub fn start_kernel() -> Result<u32, String> {
        Err("Linux 下内核由应用直接启动".into())
    }

    pub fn stop_kernel() -> Result<(), String> {
        Err("Linux 下内核由应用直接启动".into())
    }

    pub fn status() -> Result<HelperStatus, String> {
        Err("Linux 下没有独立的 Helper 服务".into())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use std::path::Path;

    use super::{HelperProbe, HelperStatus};

    pub fn try_run_cli() -> Option<i32> {
        None
    }

    pub fn probe() -> HelperProbe {
        HelperProbe::default()
    }

    pub fn authorize(_data_dir: &Path) -> Result<(), String> {
        Err("当前平台不支持 TUN Helper".into())
    }

    pub fn uninstall() -> Result<(), String> {
        Err("当前平台不支持 TUN Helper".into())
    }

    pub fn start_kernel() -> Result<u32, String> {
        Err("当前平台不支持 TUN Helper".into())
    }

    pub fn stop_kernel() -> Result<(), String> {
        Err("当前平台不支持 TUN Helper".into())
    }

    pub fn status() -> Result<HelperStatus, String> {
        Err("当前平台不支持 TUN Helper".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_helper_ping_response_has_empty_identity() {
        let response: HelperResponse =
            serde_json::from_str(r#"{"ok":true,"message":"pong","running":false,"pid":0}"#).unwrap();
        assert!(response.ok);
        assert!(response.identity.is_empty());
    }

    #[test]
    fn helper_identity_tracks_kernel_fingerprint() {
        use super::super::build_info::{EMBEDDED_KERNEL_FINGERPRINT, HELPER_IDENTITY};
        assert!(HELPER_IDENTITY.contains(EMBEDDED_KERNEL_FINGERPRINT));
    }

    #[test]
    fn helper_filename_and_sidecar_track_build() {
        use super::super::build_info::{
            EMBEDDED_KERNEL_FINGERPRINT, HELPER_EXE_FILENAME, HELPER_IDENTITY, bundled_kernel_size,
            kernel_sidecar_filename,
        };
        assert!(HELPER_EXE_FILENAME.starts_with("myhomo-helper-"));
        if cfg!(windows) {
            assert!(HELPER_EXE_FILENAME.ends_with(".exe"));
        } else {
            assert!(!HELPER_EXE_FILENAME.ends_with(".exe"));
        }
        assert!(HELPER_EXE_FILENAME.contains(&EMBEDDED_KERNEL_FINGERPRINT[..12]));
        assert!(HELPER_IDENTITY.ends_with(EMBEDDED_KERNEL_FINGERPRINT));
        assert!(!HELPER_EXE_FILENAME.contains(env!("CARGO_PKG_VERSION")));
        assert!(!HELPER_IDENTITY.contains(env!("CARGO_PKG_VERSION")));
        assert!(kernel_sidecar_filename().contains(EMBEDDED_KERNEL_FINGERPRINT));
        assert!(bundled_kernel_size() > 0);
    }

    #[cfg(windows)]
    #[test]
    fn service_sync_plan_skips_missing_or_current_service() {
        use std::path::{Path, PathBuf};
        let expected = PathBuf::from(r"C:\Program Files\myhomo")
            .join(super::super::build_info::HELPER_EXE_FILENAME);
        assert!(matches!(
            super::imp::plan_service_sync(None, &expected).unwrap(),
            super::imp::ServiceSyncPlan::NoService
        ));
        let current = format!(
            r#""{}" --helper-service --owner-sid S-1-5-21-1-2-3-1001 --data-dir C:\Users\nobody\AppData\Roaming\myhomo"#,
            expected.display()
        );
        assert!(matches!(
            super::imp::plan_service_sync(Some(Path::new(&current)), &expected).unwrap(),
            super::imp::ServiceSyncPlan::Current
        ));
        let old = Path::new(
            r#""C:\Program Files\myhomo\myhomo-helper-legacy.exe" --helper-service --owner-sid S-1-5-21-1-2-3-1001 --data-dir C:\Users\nobody\AppData\Roaming\myhomo"#,
        );
        match super::imp::plan_service_sync(Some(old), &expected).unwrap() {
            super::imp::ServiceSyncPlan::Recreate { owner_sid, data_dir } => {
                assert_eq!(owner_sid, "S-1-5-21-1-2-3-1001");
                assert_eq!(data_dir, std::path::PathBuf::from(r"C:\Users\nobody\AppData\Roaming\myhomo"));
            }
            _ => panic!("expected recreate plan for stale helper path"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn service_launch_params_inherits_owner_and_data_dir() {
        use std::path::{Path, PathBuf};
        let command = Path::new(
            r#""C:\Program Files\myhomo\myhomo-helper-9a90fdc87e07-abcdef123456.exe" --helper-service --owner-sid S-1-5-21-1-2-3-1001 --data-dir "C:\Users\Some One\AppData\Roaming\myhomo""#,
        );
        let (owner_sid, data_dir) = super::imp::service_launch_params(command).unwrap();
        assert_eq!(owner_sid, "S-1-5-21-1-2-3-1001");
        assert_eq!(
            data_dir,
            PathBuf::from(r"C:\Users\Some One\AppData\Roaming\myhomo")
        );
        assert!(super::imp::service_launch_params(Path::new(r"C:\x\helper.exe --helper-service")).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn service_command_matches_quoted_and_unquoted_paths() {
        use std::path::Path;
        let expected = Path::new(r"C:\Program Files\myhomo\myhomo-helper-0.1.2-abcdef123456.exe");
        assert!(super::imp::service_command_matches(
            Path::new(r#""C:\Program Files\myhomo\myhomo-helper-0.1.2-abcdef123456.exe" --helper-service"#),
            expected
        ));
        assert!(super::imp::service_command_matches(
            Path::new(r"C:\Program Files\myhomo\myhomo-helper-0.1.2-abcdef123456.exe --helper-service"),
            expected
        ));
        assert!(!super::imp::service_command_matches(
            Path::new(r#""C:\Program Files\myhomo\myhomo-helper.exe" --helper-service"#),
            expected
        ));
    }
}
