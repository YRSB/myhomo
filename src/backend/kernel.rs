use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use std::time::Duration;

use async_channel::Sender;

use super::api::{Api, Configs, Connections, LogEntry, ProxyInfo, RuleItem};
use super::config::{Profile, Settings, write_runtime_config};

const EMBEDDED_KERNEL: &[u8] = include_bytes!("../../resources/bin/mihomo.exe");

#[cfg(windows)]
type JobHandle = std::os::windows::io::OwnedHandle;
#[cfg(not(windows))]
type JobHandle = ();

/// 把子进程放进 KILL_ON_JOB_CLOSE 的 Job，使主程序无论正常退出还是崩溃/被强杀时，
/// 系统都会随进程句柄关闭一并终止内核，避免遗留监听端口的孤儿 mihomo。
#[cfg(windows)]
fn attach_kill_on_close_job(child: &Child) -> Option<JobHandle> {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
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

#[cfg(not(windows))]
fn attach_kill_on_close_job(_child: &Child) -> Option<JobHandle> {
    None
}

static GLOBAL_CORE: LazyLock<Mutex<Option<Weak<Core>>>> = LazyLock::new(|| Mutex::new(None));

pub fn stop_global() {
    let weak = GLOBAL_CORE.lock().ok().and_then(|guard| guard.clone());
    if let Some(core) = weak.and_then(|weak| weak.upgrade()) {
        core.stop_now();
    }
}

/// 后台线程发回 UI 的所有事件。
pub enum CoreEvent {
    KernelStarted {
        version: String,
        pid: u32,
    },
    KernelFailed {
        message: String,
    },
    KernelStopped {
        message: String,
    },
    Configs(Configs),
    Proxies(HashMap<String, ProxyInfo>),
    Rules(Vec<RuleItem>),
    Connections(Connections),
    Log(LogEntry),
    Delay {
        group: String,
        delays: HashMap<String, u32>,
    },
    DelayFailed {
        group: String,
        message: String,
    },
    Reloaded,
    Error(String),
    Imported {
        profile: Profile,
        activate: bool,
    },
    Updated {
        profile: Profile,
    },
    ProxySelected {
        group: String,
        name: String,
    },
}

pub fn send_event(tx: &Sender<CoreEvent>, event: CoreEvent) {
    let _ = tx.send_blocking(event);
}

/// 管理内嵌 mihomo 进程、当前 API 客户端与流式后台线程。
/// `session` 每次启动/停止都会递增，旧会话的日志、监控与看门狗线程据此自行退出。
pub struct Core {
    pub data_dir: PathBuf,
    pub events: Sender<CoreEvent>,
    api: RwLock<Option<Api>>,
    session: AtomicU64,
    kernel: Mutex<Option<Child>>,
    job: Mutex<Option<JobHandle>>,
    op_lock: Mutex<()>,
    pub pid: AtomicU32,
}

impl Core {
    pub fn new(data_dir: PathBuf, events: Sender<CoreEvent>) -> Arc<Self> {
        let core = Arc::new(Self {
            data_dir,
            events,
            api: RwLock::new(None),
            session: AtomicU64::new(0),
            kernel: Mutex::new(None),
            job: Mutex::new(None),
            op_lock: Mutex::new(()),
            pid: AtomicU32::new(0),
        });
        if let Ok(mut slot) = GLOBAL_CORE.lock() {
            *slot = Some(Arc::downgrade(&core));
        }
        core
    }

    pub fn api(&self) -> Option<Api> {
        self.api.read().ok().and_then(|guard| guard.clone())
    }

    pub fn emit(&self, event: CoreEvent) {
        send_event(&self.events, event);
    }

    pub fn start(self: &Arc<Self>, settings: Settings, profile: Option<Profile>) {
        let session = self.session.fetch_add(1, Ordering::SeqCst) + 1;
        let core = self.clone();
        std::thread::spawn(move || core.run_start(session, settings, profile));
    }

    pub fn stop(self: &Arc<Self>) {
        self.session.fetch_add(1, Ordering::SeqCst);
        let core = self.clone();
        std::thread::spawn(move || core.run_stop());
    }

    pub fn stop_now(&self) {
        self.session.fetch_add(1, Ordering::SeqCst);
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        self.pid.store(0, Ordering::SeqCst);
    }

    pub fn reload_config(self: &Arc<Self>, settings: Settings, profile: Option<Profile>) {
        let core = self.clone();
        std::thread::spawn(move || {
            let _guard = core.op_lock.lock().unwrap_or_else(|e| e.into_inner());
            let path = match write_runtime_config(&core.data_dir, &settings, profile.as_ref()) {
                Ok(path) => path,
                Err(e) => {
                    core.emit(CoreEvent::Error(e));
                    return;
                }
            };
            let Some(api) = core.api() else {
                core.emit(CoreEvent::Error("内核未运行，无法重载配置".into()));
                return;
            };
            match api.reload_config(&path.to_string_lossy()) {
                Ok(()) => core.emit(CoreEvent::Reloaded),
                Err(e) => core.emit(CoreEvent::Error(format!("重载配置失败：{e}"))),
            }
        });
    }

    fn fail(&self, message: String) {
        self.emit(CoreEvent::KernelFailed { message });
    }

    fn kill_child(&self) {
        let child = self.kernel.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Ok(mut job) = self.job.lock() {
            *job = None;
        }
    }

    fn run_start(
        self: &Arc<Self>,
        session: u64,
        settings: Settings,
        profile: Option<Profile>,
    ) {
        let guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.session.load(Ordering::SeqCst) != session {
            return;
        }
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        let exe = match ensure_kernel(&self.data_dir) {
            Ok(path) => path,
            Err(e) => {
                self.fail(format!("释放内嵌内核失败：{e}"));
                return;
            }
        };
        let config_path = match write_runtime_config(&self.data_dir, &settings, profile.as_ref()) {
            Ok(path) => path,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        if self.session.load(Ordering::SeqCst) != session {
            return;
        }
        let log_path = self.data_dir.join("mihomo.log");
        let log = match OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log_path)
        {
            Ok(file) => file,
            Err(e) => {
                self.fail(format!("无法打开内核日志文件：{e}"));
                return;
            }
        };
        let log_err = match log.try_clone() {
            Ok(file) => file,
            Err(e) => {
                self.fail(format!("无法复制日志句柄：{e}"));
                return;
            }
        };
        let mut cmd = Command::new(&exe);
        cmd.arg("-d")
            .arg(&self.data_dir)
            .arg("-f")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                self.fail(format!("启动内嵌内核失败：{e}"));
                return;
            }
        };
        let pid = child.id();
        self.pid.store(pid, Ordering::SeqCst);
        let job = attach_kill_on_close_job(&child);
        if let Ok(mut slot) = self.kernel.lock() {
            *slot = Some(child);
        }
        if let Ok(mut slot) = self.job.lock() {
            *slot = job;
        }
        let api = Api::new(settings.controller_port, &settings.secret);

        let mut version = None;
        for _ in 0..80 {
            if self.session.load(Ordering::SeqCst) != session {
                self.kill_child();
                self.pid.store(0, Ordering::SeqCst);
                return;
            }
            if let Ok(info) = api.version() {
                version = Some(info.version);
                break;
            }
            let exited = {
                let mut slot = self.kernel.lock().unwrap_or_else(|e| e.into_inner());
                let mut exited = false;
                if let Some(child) = slot.as_mut() {
                    if let Ok(Some(_status)) = child.try_wait() {
                        slot.take();
                        exited = true;
                    }
                }
                exited
            };
            if exited {
                let tail = tail_text(&log_path, 1200);
                self.pid.store(0, Ordering::SeqCst);
                self.fail(if tail.is_empty() {
                    "mihomo 已退出（端口可能被占用，或配置无效）".into()
                } else {
                    format!("mihomo 启动失败：{tail}")
                });
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let Some(version) = version else {
            self.kill_child();
            self.pid.store(0, Ordering::SeqCst);
            let tail = tail_text(&log_path, 1200);
            self.fail(format!("内核启动超时：{tail}"));
            return;
        };
        if let Ok(mut slot) = self.api.write() {
            *slot = Some(api.clone());
        }
        self.emit(CoreEvent::KernelStarted { version, pid });
        drop(guard);

        spawn_logs(self.clone(), session, api.clone());
        spawn_monitor(self.clone(), session, api);
        spawn_watchdog(self.clone(), session);
    }

    fn run_stop(self: &Arc<Self>) {
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        self.pid.store(0, Ordering::SeqCst);
        self.emit(CoreEvent::KernelStopped {
            message: String::new(),
        });
    }
}

fn spawn_logs(core: Arc<Core>, session: u64, api: Api) {
    std::thread::spawn(move || {
        use std::io::BufRead;
        while core.session.load(Ordering::SeqCst) == session {
            if let Ok(resp) = api.logs("info") {
                let reader = std::io::BufReader::new(resp);
                for line in reader.lines() {
                    if core.session.load(Ordering::SeqCst) != session {
                        return;
                    }
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Ok(entry) = serde_json::from_str::<LogEntry>(line) {
                        core.emit(CoreEvent::Log(entry));
                    }
                }
            }
            if core.session.load(Ordering::SeqCst) != session {
                return;
            }
            std::thread::sleep(Duration::from_millis(600));
        }
    });
}

fn spawn_monitor(core: Arc<Core>, session: u64, api: Api) {
    std::thread::spawn(move || {
        while core.session.load(Ordering::SeqCst) == session {
            if let Ok(conns) = api.connections() {
                core.emit(CoreEvent::Connections(conns));
            }
            for _ in 0..6 {
                if core.session.load(Ordering::SeqCst) != session {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    });
}

fn spawn_watchdog(core: Arc<Core>, session: u64) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(800));
        if core.session.load(Ordering::SeqCst) != session {
            break;
        }
        let exited = {
            let mut slot = core.kernel.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => {
                        slot.take();
                        Some(format!("{status}"))
                    }
                    Ok(None) => None,
                    Err(_) => {
                        slot.take();
                        Some("未知状态".into())
                    }
                },
                None => break,
            }
        };
        if let Some(status) = exited {
            core.pid.store(0, Ordering::SeqCst);
            let _ = core.session.compare_exchange(
                session,
                session.wrapping_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            if let Ok(mut slot) = core.api.write() {
                *slot = None;
            }
            let tail = tail_text(&core.data_dir.join("mihomo.log"), 800);
            core.emit(CoreEvent::KernelStopped {
                message: if tail.is_empty() {
                    format!("内核已退出（{status}）")
                } else {
                    format!("内核已退出（{status}）：{tail}")
                },
            });
            break;
        }
    });
}

fn ensure_kernel(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("bin");
    fs::create_dir_all(&dir).map_err(|e| format!("创建内核目录失败：{e}"))?;
    let path = dir.join(if cfg!(windows) { "mihomo.exe" } else { "mihomo" });
    let up_to_date = fs::metadata(&path)
        .map(|meta| meta.len() == EMBEDDED_KERNEL.len() as u64)
        .unwrap_or(false);
    if up_to_date {
        return Ok(path);
    }
    let tmp = dir.join("mihomo.extracting");
    fs::write(&tmp, EMBEDDED_KERNEL).map_err(|e| format!("写入内核文件失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|e| format!("替换内核文件失败：{e}"))?;
    }
    Ok(path)
}

fn tail_text(path: &Path, max_bytes: usize) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    if len > max_bytes as u64 {
        let _ = file.seek(SeekFrom::Start(len - max_bytes as u64));
    }
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = compact.chars().collect();
    if chars.len() > 600 {
        format!("…{}", chars[chars.len() - 600..].iter().collect::<String>())
    } else {
        compact
    }
}
