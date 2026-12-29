//! `myhomo-helper` 二进制的 Windows 服务运行时：命名管道服务与内核托管。
//! 只编入 myhomo-helper，不进入桌面主程序。

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    STILL_ACTIVE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::build_info::HELPER_IDENTITY;
use crate::helper::imp::{
    arg_value, helper_log, locate_helper_kernel, process_user_sid, PIPE_NAME,
};
use crate::helper::{HelperRequest, HelperResponse, HelperStatus, SERVICE_NAME};
use crate::win_util::{attach_kill_on_close_job, wide};

static RUNTIME: OnceLock<Arc<HelperRuntime>> = OnceLock::new();

struct RunningKernel {
    child: Child,
    _job: Option<std::os::windows::io::OwnedHandle>,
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

/// 处理 `--helper-service` 命令行模式：注册 SCM 服务分发器并运行管道服务。
/// 只有 myhomo-helper 二进制编译这个入口。
pub fn try_run_service() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|arg| arg == "--helper-service") {
        return None;
    }
    let result = (|| {
        let owner_sid =
            arg_value(&args, "--owner-sid").ok_or_else(|| "缺少 --owner-sid".to_string())?;
        let data_dir =
            arg_value(&args, "--data-dir").ok_or_else(|| "缺少 --data-dir".to_string())?;
        let runtime = HelperRuntime::new(owner_sid, PathBuf::from(data_dir))?;
        let _ = RUNTIME.set(Arc::new(runtime));
        service_dispatcher::start(SERVICE_NAME, ffi_service_main)
            .map_err(|e| format!("启动服务分发器失败：{e}"))
    })();
    if let Err(error) = result {
        helper_log(&format!("helper service failed: {error}"));
        return Some(1);
    }
    Some(0)
}
