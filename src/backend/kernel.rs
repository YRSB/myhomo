use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use async_channel::Sender;

use serde::Deserialize;

use super::api::{
    Api, Configs, Connections, LogEntry, ProxyInfo, ProxyProvider, RuleItem, RuleProvider,
};
use super::build_info::{bundled_kernel_size, kernel_sidecar_filename};
use super::config::Settings;
#[cfg(debug_assertions)]
use super::build_info::EMBEDDED_KERNEL_FINGERPRINT;
use super::helper;
use super::profile::Profile;
use super::runtime_config::{ControlEndpoint, write_runtime_config};

#[cfg(all(debug_assertions, windows))]
const EMBEDDED_KERNEL: &[u8] = include_bytes!("../../resources/bin/concord.exe");

#[cfg(all(debug_assertions, not(windows)))]
const EMBEDDED_KERNEL: &[u8] = include_bytes!("../../resources/bin/concord");

#[cfg(windows)]
type JobHandle = std::os::windows::io::OwnedHandle;
#[cfg(not(windows))]
type JobHandle = ();


/// Linux 的 `PR_SET_PDEATHSIG` 绑定的是创建子进程的*线程*而不是整个进程：
/// `run_start` 运行在短生命周期线程上，直接在其中 spawn 会让内核随该线程结束
/// 立即收到 SIGKILL。这里用一个常驻线程负责 spawn，使内核在应用进程退出/崩溃时
/// 才被系统终止。
#[cfg(target_os = "linux")]
fn spawn_kernel_process(command: Command) -> std::io::Result<Child> {
    use std::process::Child;
    use std::sync::{LazyLock, Mutex, mpsc};

    type SpawnJob = (Command, mpsc::Sender<std::io::Result<Child>>);

    static SPAWNER: LazyLock<Mutex<mpsc::Sender<SpawnJob>>> = LazyLock::new(|| {
        let (sender, receiver) = mpsc::channel::<SpawnJob>();
        std::thread::Builder::new()
            .name("myhomo-kernel-spawner".into())
            .spawn(move || {
                while let Ok((mut command, reply)) = receiver.recv() {
                    let _ = reply.send(command.spawn());
                }
            })
            .expect("启动内核进程线程失败");
        Mutex::new(sender)
    });

    let (reply_tx, reply_rx) = mpsc::channel();
    let sender = SPAWNER
        .lock()
        .map_err(|_| std::io::Error::other("内核启动线程锁已损坏"))?;
    sender
        .send((command, reply_tx))
        .map_err(|_| std::io::Error::other("内核启动线程已退出"))?;
    drop(sender);
    reply_rx
        .recv()
        .map_err(|_| std::io::Error::other("内核启动线程已退出"))?
}

static GLOBAL_CORE: LazyLock<Mutex<Option<Weak<Core>>>> = LazyLock::new(|| Mutex::new(None));

pub fn stop_global() {
    let weak = GLOBAL_CORE.lock().ok().and_then(|guard| guard.clone());
    if let Some(core) = weak.and_then(|weak| weak.upgrade()) {
        core.stop_now();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TunOwner {
    #[default]
    Direct,
    Helper,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunFailure {
    HelperMissing,
    HelperOutdated,
    HelperStartFailed(String),
    HelperAuthFailed(String),
    PermissionMissing,
    KernelRejected(String),
    Runtime(String),
    Timeout,
}

impl TunFailure {
    pub fn reason(&self) -> String {
        match self {
            TunFailure::HelperMissing => "Helper 服务未安装或未授权".into(),
            TunFailure::HelperOutdated => "Helper 服务版本过旧，需要更新".into(),
            TunFailure::HelperStartFailed(error) => format!("Helper 服务启动失败：{error}"),
            TunFailure::HelperAuthFailed(error) => format!("Helper 授权失败：{error}"),
            TunFailure::PermissionMissing => "缺少 TUN 权限，请先授权".into(),
            TunFailure::KernelRejected(error) => format!("内核拒绝 TUN 配置：{error}"),
            TunFailure::Runtime(error) => format!("内核 TUN 失败：{error}"),
            TunFailure::Timeout => "等待 TUN 就绪超时".into(),
        }
    }

    /// 可由 Helper 授权流程修复的失败返回对应操作文案。
    pub fn helper_action_label(&self) -> Option<&'static str> {
        match self {
            TunFailure::HelperMissing | TunFailure::HelperAuthFailed(_) => Some("安装并授权"),
            TunFailure::HelperOutdated | TunFailure::HelperStartFailed(_) => Some("更新 Helper"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TunRuntime {
    pub wanted: bool,
    pub effective: bool,
    pub pending: Option<bool>,
    pub owner: TunOwner,
    pub failure: Option<TunFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TunApplyOutcome {
    Enabled,
    Disabled,
    EnableFailed(String),
    EnableTimeout,
    DisableFailed(String),
    ReloadFailed(String),
    Rejected(TunFailure),
}

fn apply_tun_outcome(state: &mut TunRuntime, outcome: TunApplyOutcome) {
    state.pending = None;
    match outcome {
        TunApplyOutcome::Enabled => {
            state.effective = true;
            state.failure = None;
        }
        TunApplyOutcome::Disabled => {
            state.effective = false;
            state.failure = None;
        }
        TunApplyOutcome::EnableFailed(reason) => {
            state.effective = false;
            state.failure = Some(TunFailure::Runtime(reason));
        }
        TunApplyOutcome::EnableTimeout => {
            state.effective = false;
            state.failure = Some(TunFailure::Timeout);
        }
        TunApplyOutcome::DisableFailed(reason) => {
            state.failure = Some(TunFailure::Runtime(reason));
        }
        TunApplyOutcome::ReloadFailed(reason) => {
            state.failure = Some(TunFailure::KernelRejected(reason));
        }
        TunApplyOutcome::Rejected(failure) => {
            state.failure = Some(failure);
        }
    }
}

fn apply_tun_outcome_if_active(
    session: SessionToken,
    sessions: &Session,
    state: &mut TunRuntime,
    outcome: TunApplyOutcome,
) -> bool {
    if !sessions.is_active(session) {
        return false;
    }
    apply_tun_outcome(state, outcome);
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TunLogEvent {
    Success,
    Failure(String),
}

const TUN_LISTENING_MARKER: &str = "Tun adapter listening at:";
const TUN_ERROR_MARKER: &str = "Start TUN listening error:";
const TUN_UNKNOWN_REASON: &str = "内核未提供 TUN 失败详情";

fn parse_tun_log(payload: &str) -> Option<TunLogEvent> {
    if let Some(index) = payload.find(TUN_ERROR_MARKER) {
        let reason = payload[index + TUN_ERROR_MARKER.len()..].trim();
        return Some(TunLogEvent::Failure(if reason.is_empty() {
            TUN_UNKNOWN_REASON.into()
        } else {
            reason.to_string()
        }));
    }
    payload
        .contains(TUN_LISTENING_MARKER)
        .then_some(TunLogEvent::Success)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchPlatform {
    Windows,
    Linux,
}

pub(crate) fn current_platform() -> LaunchPlatform {
    if cfg!(windows) {
        LaunchPlatform::Windows
    } else {
        LaunchPlatform::Linux
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunEnableAction {
    SaveOnly,
    ApplyHot,
    RebuildSession,
    AuthorizeHelper { outdated: bool },
}

pub(crate) fn plan_tun_enable_action(
    platform: LaunchPlatform,
    kernel_running: bool,
    owner: TunOwner,
    probe: helper::HelperProbe,
) -> TunEnableAction {
    if !kernel_running {
        return TunEnableAction::SaveOnly;
    }
    match platform {
        LaunchPlatform::Windows => {
            if probe.current {
                if owner == TunOwner::Helper {
                    TunEnableAction::ApplyHot
                } else {
                    TunEnableAction::RebuildSession
                }
            } else {
                TunEnableAction::AuthorizeHelper {
                    outdated: probe.ready,
                }
            }
        }
        LaunchPlatform::Linux => {
            if probe.ready {
                TunEnableAction::ApplyHot
            } else {
                TunEnableAction::AuthorizeHelper { outdated: false }
            }
        }
    }
}

pub fn should_rebuild_session_after_helper(
    ok: bool,
    helper_current: bool,
    kernel_running: bool,
    tun_wanted: bool,
) -> bool {
    ok && helper_current && kernel_running && tun_wanted
}

pub fn helper_auth_failure(enable_tun: bool, message: &str) -> Option<TunFailure> {
    enable_tun.then(|| TunFailure::HelperAuthFailed(message.to_string()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LaunchPlan {
    owner: TunOwner,
    effective_tun: bool,
    failure: Option<TunFailure>,
}

fn plan_launch(
    platform: LaunchPlatform,
    tun_wanted: bool,
    probe: helper::HelperProbe,
) -> LaunchPlan {
    match platform {
        LaunchPlatform::Windows => {
            if probe.current {
                LaunchPlan {
                    owner: TunOwner::Helper,
                    effective_tun: tun_wanted,
                    failure: None,
                }
            } else {
                let failure = tun_wanted.then(|| {
                    if probe.ready {
                        TunFailure::HelperOutdated
                    } else {
                        TunFailure::HelperMissing
                    }
                });
                LaunchPlan {
                    owner: TunOwner::Direct,
                    effective_tun: false,
                    failure,
                }
            }
        }
        LaunchPlatform::Linux => {
            let effective_tun = tun_wanted && probe.ready;
            LaunchPlan {
                owner: TunOwner::Direct,
                effective_tun,
                failure: (tun_wanted && !probe.ready).then_some(TunFailure::PermissionMissing),
            }
        }
    }
}

fn helper_start_failure(error: String) -> LaunchPlan {
    LaunchPlan {
        owner: TunOwner::Direct,
        effective_tun: false,
        failure: Some(TunFailure::HelperStartFailed(error)),
    }
}

fn runtime_settings_for(settings: &Settings, effective_tun: bool) -> Settings {
    let mut runtime = settings.clone();
    runtime.tun = effective_tun;
    runtime
}

pub enum CoreEvent {
    KernelStarted {
        version: String,
        pid: u32,
        warnings: Vec<String>,
        started_at: Instant,
    },
    TunState {
        state: TunRuntime,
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
    RuleProviders(Vec<RuleProvider>),
    /// 代理提供者列表，不含内核内置的 default。
    ProxyProviders(Vec<ProxyProvider>),
    /// 一次规则集更新的结束；`message` 有值即失败原因。
    RuleSetUpdated {
        name: String,
        message: Option<String>,
    },
    /// 一次代理提供者更新的结束；`message` 有值即失败原因。
    ProxyProviderUpdated {
        name: String,
        message: Option<String>,
    },
    ProfileConfigSaved {
        profile: Profile,
        text: String,
    },
    ProfileConfigFailed {
        message: String,
    },
    Connections(Connections),
    Log(LogEntry),
    /// 单个节点延迟测试的结果：`delay` 为 0 表示超时或失败。
    NodeDelay {
        name: String,
        delay: u32,
    },
    /// 一个代理组延迟测试结束：`results` 以节点名为键，
    /// 包含组内每个被测节点，超时或失败为 0。
    GroupTested {
        group: String,
        results: HashMap<String, u32>,
    },
    Reloaded {
        announce: bool,
    },
    Error(String),
}

pub fn send_event(tx: &Sender<CoreEvent>, event: CoreEvent) {
    let _ = tx.send_blocking(event);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SessionToken(u64);

struct Session(AtomicU64);

impl Session {
    fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    fn begin(&self) -> SessionToken {
        SessionToken(self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn current(&self) -> SessionToken {
        SessionToken(self.0.load(Ordering::SeqCst))
    }

    fn invalidate(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn is_active(&self, token: SessionToken) -> bool {
        self.0.load(Ordering::SeqCst) == token.0
    }

    fn claim_exit(&self, token: SessionToken) -> bool {
        self.0
            .compare_exchange(
                token.0,
                token.0.wrapping_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
    }
}

/// 管理内嵌 Concord 进程、当前 API 客户端与流式后台线程。
/// Windows 上 Helper 服务可用时，内核由 SYSTEM Helper 托管，GUI 保持普通权限；
/// 否则在无 TUN 需求时以当前用户直接启动内核。
pub struct Core {
    pub data_dir: PathBuf,
    pub events: Sender<CoreEvent>,
    api: RwLock<Option<Api>>,
    /// 当前内核会话的控制端点；内核未运行时为 None。
    control: RwLock<Option<ControlEndpoint>>,
    session: Session,
    kernel: Mutex<Option<Child>>,
    job: Mutex<Option<JobHandle>>,
    op_lock: Mutex<()>,
    use_helper: AtomicBool,
    tun: Mutex<TunRuntime>,
    /// 连接页自动轮询 `/connections` 的间隔（毫秒）；0 表示暂停自动轮询。
    conns_interval_ms: AtomicU64,
    /// 窗口隐藏（托盘/最小化）时置位：目录取数始终暂停；连接取数仅在流量统计关闭时暂停，恢复显示立即补取。
    fetch_suppressed: AtomicBool,
    /// 镜像 `settings.traffic_statistics`：开启时隐藏窗口仍继续轮询 `/connections`，关闭时随隐藏暂停。
    traffic_stats_enabled: AtomicBool,
    pub pid: AtomicU32,
}

impl Core {
    pub fn new(data_dir: PathBuf, events: Sender<CoreEvent>) -> Arc<Self> {
        let core = Arc::new(Self {
            data_dir,
            events,
            api: RwLock::new(None),
            control: RwLock::new(None),
            session: Session::new(),
            kernel: Mutex::new(None),
            job: Mutex::new(None),
            op_lock: Mutex::new(()),
            use_helper: AtomicBool::new(false),
            tun: Mutex::new(TunRuntime::default()),
            conns_interval_ms: AtomicU64::new(1500),
            fetch_suppressed: AtomicBool::new(false),
            traffic_stats_enabled: AtomicBool::new(false),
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

    fn control_endpoint(&self) -> Option<ControlEndpoint> {
        self.control.read().ok().and_then(|guard| guard.clone())
    }

    fn set_control(&self, endpoint: Option<ControlEndpoint>) {
        if let Ok(mut slot) = self.control.write() {
            *slot = endpoint;
        }
    }

    pub fn emit(&self, event: CoreEvent) {
        send_event(&self.events, event);
    }

    fn disable_tun_best_effort(api: &Api) {
        let _ = api.patch_configs(serde_json::json!({ "tun": { "enable": false } }));
    }

    fn handle_tun_log(&self, session: SessionToken, api: &Api, event: TunLogEvent) {
        if !self.session.is_active(session) {
            return;
        }
        let next = {
            let mut slot = self.tun.lock().unwrap_or_else(|e| e.into_inner());
            if slot.pending == Some(false) {
                return;
            }
            match event {
                TunLogEvent::Success => {
                    if !(slot.effective || slot.pending == Some(true)) {
                        return;
                    }
                    apply_tun_outcome(&mut slot, TunApplyOutcome::Enabled);
                    Some(slot.clone())
                }
                TunLogEvent::Failure(reason) => {
                    if !(slot.effective || slot.pending == Some(true)) {
                        return;
                    }
                    apply_tun_outcome(&mut slot, TunApplyOutcome::EnableFailed(reason));
                    Some(slot.clone())
                }
            }
        };
        let Some(state) = next else { return };
        let failed = !state.effective && state.failure.is_some();
        if self.session.is_active(session) {
            self.emit(CoreEvent::TunState { state });
        }
        if failed && self.session.is_active(session) {
            Self::disable_tun_best_effort(api);
        }
    }

    fn finish_tun_apply(&self, session: SessionToken, outcome: TunApplyOutcome) -> Option<TunRuntime> {
        let state = {
            let mut slot = self.tun.lock().unwrap_or_else(|e| e.into_inner());
            if !apply_tun_outcome_if_active(session, &self.session, &mut slot, outcome) {
                return None;
            }
            slot.clone()
        };
        if self.session.is_active(session) {
            self.emit(CoreEvent::TunState {
                state: state.clone(),
            });
        }
        Some(state)
    }

    /// 在同一内核会话内热应用 TUN 开关。权限不足时只更新失败状态，不重启内核。
    pub fn apply_tun(
        self: &Arc<Self>,
        settings: Settings,
        profile: Option<Profile>,
        enable: bool,
    ) {
        let core = self.clone();
        std::thread::spawn(move || core.run_apply_tun(settings, profile, enable));
    }

    fn run_apply_tun(
        self: &Arc<Self>,
        settings: Settings,
        profile: Option<Profile>,
        enable: bool,
    ) {
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        let session = self.session.current();
        if !self.session.is_active(session) {
            return;
        }
        let Some(api) = self.api() else {
            self.finish_tun_apply(session, TunApplyOutcome::ReloadFailed("内核未运行".into()));
            return;
        };
        let Some(control) = self.control_endpoint() else {
            self.finish_tun_apply(session, TunApplyOutcome::ReloadFailed("内核未运行".into()));
            return;
        };
        if enable {
            let allowed = if cfg!(windows) {
                self.use_helper.load(Ordering::SeqCst) && helper::probe().current
            } else if cfg!(target_os = "linux") {
                helper::probe().ready
            } else {
                false
            };
            if !allowed {
                let failure = if cfg!(windows) {
                    let probe = helper::probe();
                    if probe.current {
                        TunFailure::KernelRejected("当前内核未由 Helper 托管".into())
                    } else if probe.ready {
                        TunFailure::HelperOutdated
                    } else {
                        TunFailure::HelperMissing
                    }
                } else if cfg!(target_os = "linux") {
                    TunFailure::PermissionMissing
                } else {
                    TunFailure::KernelRejected("当前平台不支持 TUN".into())
                };
                self.finish_tun_apply(session, TunApplyOutcome::Rejected(failure));
                return;
            }
        }
        let pending_state = {
            let mut slot = self.tun.lock().unwrap_or_else(|e| e.into_inner());
            if !self.session.is_active(session) {
                return;
            }
            slot.pending = Some(enable);
            slot.wanted = enable;
            slot.failure = None;
            slot.clone()
        };
        self.emit(CoreEvent::TunState {
            state: pending_state,
        });
        let mut runtime_settings = settings;
        runtime_settings.tun = enable;
        let path = match write_runtime_config(
            &self.data_dir,
            &runtime_settings,
            profile.as_ref(),
            &control,
        ) {
            Ok(path) => path,
            Err(e) => {
                self.finish_tun_apply(session, TunApplyOutcome::ReloadFailed(e));
                return;
            }
        };
        if !self.session.is_active(session) {
            return;
        }
        if let Err(e) = api.reload_config(&path.to_string_lossy()) {
            self.finish_tun_apply(session, TunApplyOutcome::ReloadFailed(e));
            return;
        }
        if enable {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if !self.session.is_active(session) {
                    return;
                }
                let pending = self
                    .tun
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pending;
                if pending.is_none() {
                    return;
                }
                if Instant::now() >= deadline {
                    let state = self.finish_tun_apply(session, TunApplyOutcome::EnableTimeout);
                    if state.is_some_and(|state| state.failure.is_some()) {
                        Self::disable_tun_best_effort(&api);
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        } else {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut last_error = String::new();
            loop {
                if !self.session.is_active(session) {
                    return;
                }
                match api.configs() {
                    Ok(configs) if !configs.tun.enable => {
                        self.finish_tun_apply(session, TunApplyOutcome::Disabled);
                        return;
                    }
                    Ok(_) => {}
                    Err(e) => last_error = e,
                }
                if Instant::now() >= deadline {
                    let reason = if last_error.is_empty() {
                        "等待内核关闭 TUN 超时".into()
                    } else {
                        last_error
                    };
                    self.finish_tun_apply(session, TunApplyOutcome::DisableFailed(reason));
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// 调整连接轮询间隔；已有监控线程会在下一个检查点按新间隔生效。
    pub fn set_conns_interval_ms(&self, millis: u64) {
        self.conns_interval_ms.store(millis, Ordering::Relaxed);
    }

    /// 镜像 `settings.traffic_statistics`，控制隐藏窗口时是否继续轮询连接。
    pub fn set_traffic_stats_enabled(&self, enabled: bool) {
        self.traffic_stats_enabled.store(enabled, Ordering::Relaxed);
    }

    /// 标记窗口隐藏（托盘/最小化）：目录取数始终暂停，连接取数仅在流量统计关闭时暂停。
    pub fn set_fetch_suppressed(&self, suppressed: bool) {
        self.fetch_suppressed.store(suppressed, Ordering::SeqCst);
    }

    pub fn start(self: &Arc<Self>, settings: Settings, profile: Option<Profile>) {
        self.set_traffic_stats_enabled(settings.traffic_statistics);
        let session = self.session.begin();
        let core = self.clone();
        std::thread::spawn(move || core.run_start(session, settings, profile));
    }

    pub fn stop(self: &Arc<Self>) {
        self.session.invalidate();
        let core = self.clone();
        std::thread::spawn(move || core.run_stop());
    }

    pub fn stop_now(&self) {
        self.session.invalidate();
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        self.set_control(None);
        self.pid.store(0, Ordering::SeqCst);
    }

    /// 重载配置；`announce` 为 `false` 时成功后不提示“配置已重新加载”，
    /// 用于已有自身反馈的动作或后台自动触发的重载。
    pub fn reload_config(
        self: &Arc<Self>,
        settings: Settings,
        profile: Option<Profile>,
        announce: bool,
    ) {
        self.spawn_reload(settings, profile, announce, false);
    }

    /// 重载配置并在成功后让内核重新拉取远程代理提供者订阅，
    /// 使提供者节点与其 `subscriptionInfo` 流量头一起刷新。
    pub fn reload_config_refreshing_providers(
        self: &Arc<Self>,
        settings: Settings,
        profile: Option<Profile>,
        announce: bool,
    ) {
        self.spawn_reload(settings, profile, announce, true);
    }

    fn spawn_reload(
        self: &Arc<Self>,
        settings: Settings,
        profile: Option<Profile>,
        announce: bool,
        refresh_providers: bool,
    ) {
        let core = self.clone();
        std::thread::spawn(move || {
            let guard = core.op_lock.lock().unwrap_or_else(|e| e.into_inner());
            let Some(control) = core.control_endpoint() else {
                core.emit(CoreEvent::Error("内核未运行，无法重载配置".into()));
                return;
            };
            let path = match write_runtime_config(&core.data_dir, &settings, profile.as_ref(), &control) {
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
                Ok(()) => {
                    drop(guard);
                    core.emit(CoreEvent::Reloaded { announce });
                    if refresh_providers {
                        core.refresh_remote_providers();
                    }
                }
                Err(e) => core.emit(CoreEvent::Error(format!("重载配置失败：{e}"))),
            }
        });
    }

    /// 让内核重新拉取所有远程代理提供者，随后广播最新的提供者与节点列表。
    fn refresh_remote_providers(self: &Arc<Self>) {
        let Some(api) = self.api() else {
            return;
        };
        let core = self.clone();
        std::thread::spawn(move || {
            let Ok(providers) = api.proxy_providers() else {
                return;
            };
            for provider in providers.iter().filter(|provider| provider.is_remote()) {
                let _ = api.update_proxy_provider(&provider.name);
            }
            if let Ok(providers) = api.proxy_providers() {
                core.emit(CoreEvent::ProxyProviders(providers));
            }
            if let Ok(proxies) = api.proxies() {
                core.emit(CoreEvent::Proxies(proxies));
            }
        });
    }

    /// 在线 patch 运行中的内核。内核会静默忽略不支持的键，
    /// 新增字段前先用 `/configs` 的 PATCH 验证。
    pub fn patch_config(self: &Arc<Self>, patch: serde_json::Value, failure: &'static str) {
        let core = self.clone();
        std::thread::spawn(move || {
            let _guard = core.op_lock.lock().unwrap_or_else(|e| e.into_inner());
            let Some(api) = core.api() else {
                return;
            };
            if let Err(e) = api.patch_configs(patch) {
                core.emit(CoreEvent::Error(format!("{failure}：{e}")));
            }
        });
    }

    fn fail(&self, message: String) {
        self.set_control(None);
        self.emit(CoreEvent::KernelFailed { message });
    }

    fn kill_child(&self) {
        let child = self.kernel.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
        if self.use_helper.swap(false, Ordering::SeqCst) {
            let _ = helper::stop_kernel();
        }
        if let Ok(mut job) = self.job.lock() {
            *job = None;
        }
    }

    fn spawn_direct(&self, exe: &Path, config_path: &Path, log_path: &Path) -> Result<u32, String> {
        self.use_helper.store(false, Ordering::SeqCst);
        let log = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(log_path)
            .map_err(|e| format!("无法打开内核日志文件：{e}"))?;
        let log_err = log
            .try_clone()
            .map_err(|e| format!("无法复制日志句柄：{e}"))?;
        let mut cmd = Command::new(exe);
        cmd.arg("run")
            .arg("-d")
            .arg(&self.data_dir)
            .arg("-f")
            .arg(config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // 应用退出或崩溃时内核随父进程一起终止，近似 Windows 的
            // KILL_ON_JOB_CLOSE。
            unsafe {
                cmd.pre_exec(|| {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        #[cfg(target_os = "linux")]
        let spawn_result = spawn_kernel_process(cmd);
        #[cfg(not(target_os = "linux"))]
        let spawn_result = cmd.spawn();
        let child = spawn_result.map_err(|e| format!("启动 Concord 内核失败：{e}"))?;
        let pid = child.id();
        self.pid.store(pid, Ordering::SeqCst);
        let job = super::win_util::attach_kill_on_close_job(&child);
        if let Ok(mut slot) = self.kernel.lock() {
            *slot = Some(child);
        }
        if let Ok(mut slot) = self.job.lock() {
            *slot = job;
        }
        Ok(pid)
    }

    fn run_start(
        self: &Arc<Self>,
        session: SessionToken,
        settings: Settings,
        profile: Option<Profile>,
    ) {
        let guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.session.is_active(session) {
            return;
        }
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        let control = ControlEndpoint::for_settings(&settings);
        self.set_control(Some(control.clone()));
        let exe = match ensure_kernel(&self.data_dir) {
            Ok(path) => path,
            Err(e) => {
                self.fail(format!("定位内核失败：{e}"));
                return;
            }
        };
        let plan = plan_launch(
            if cfg!(windows) {
                LaunchPlatform::Windows
            } else {
                LaunchPlatform::Linux
            },
            settings.tun,
            helper::probe(),
        );
        let mut runtime_settings = runtime_settings_for(&settings, plan.effective_tun);
        let mut config_path = match write_runtime_config(
            &self.data_dir,
            &runtime_settings,
            profile.as_ref(),
            &control,
        ) {
            Ok(path) => path,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        if !self.session.is_active(session) {
            return;
        }
        let warnings = match validate_profile(&exe, &self.data_dir, &config_path) {
            Ok(warnings) => warnings,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let log_path = self.data_dir.join("concord.log");
        let probe_api = Api::with_connect_timeout(
            control.port,
            &control.secret,
            Duration::from_millis(15),
        );
        let mut via_helper = plan.owner == TunOwner::Helper;
        let mut tun_effective = plan.effective_tun;
        let mut tun_failure = plan.failure;
        let pid = if via_helper {
            self.use_helper.store(true, Ordering::SeqCst);
            match helper::start_kernel() {
                Ok(pid) => {
                    self.pid.store(pid, Ordering::SeqCst);
                    pid
                }
                Err(e) => {
                    self.use_helper.store(false, Ordering::SeqCst);
                    let fallback = helper_start_failure(e);
                    via_helper = false;
                    tun_effective = fallback.effective_tun;
                    tun_failure = fallback.failure;
                    runtime_settings.tun = fallback.effective_tun;
                    config_path = match write_runtime_config(
                        &self.data_dir,
                        &runtime_settings,
                        profile.as_ref(),
                        &control,
                    ) {
                        Ok(path) => path,
                        Err(e) => {
                            self.fail(e);
                            return;
                        }
                    };
                    match self.spawn_direct(&exe, &config_path, &log_path) {
                        Ok(pid) => pid,
                        Err(e) => {
                            self.fail(e);
                            return;
                        }
                    }
                }
            }
        } else {
            match self.spawn_direct(&exe, &config_path, &log_path) {
                Ok(pid) => pid,
                Err(e) => {
                    self.fail(e);
                    return;
                }
            }
        };

        let started_at = Instant::now();
        let mut version = None;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            if !self.session.is_active(session) {
                self.kill_child();
                self.pid.store(0, Ordering::SeqCst);
                return;
            }
            if let Ok(info) = probe_api.version() {
                version = Some(info.version);
                break;
            }
            let exited = if via_helper {
                match helper::status() {
                    Ok(status) => !status.running,
                    Err(_) => true,
                }
            } else {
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
                    "Concord 已退出（端口可能被占用，或配置无效）".into()
                } else {
                    format!("Concord 启动失败：{tail}")
                });
                return;
            }
        }
        let Some(version) = version else {
            self.kill_child();
            self.pid.store(0, Ordering::SeqCst);
            let tail = tail_text(&log_path, 1200);
            self.fail(format!("Concord 内核启动超时：{tail}"));
            return;
        };
        let api = Api::new(control.port, &control.secret);
        if let Ok(mut slot) = self.api.write() {
            *slot = Some(api.clone());
        }
        let mut tun_state = TunRuntime {
            wanted: settings.tun,
            effective: tun_effective,
            pending: None,
            owner: if via_helper {
                TunOwner::Helper
            } else {
                TunOwner::Direct
            },
            failure: tun_failure,
        };
        let mut runtime_tun_failed = false;
        if tun_state.effective {
            match last_tun_log(&log_path) {
                Some(TunLogEvent::Success) => {}
                Some(TunLogEvent::Failure(reason)) => {
                    tun_state.effective = false;
                    tun_state.failure = Some(TunFailure::Runtime(reason));
                    runtime_tun_failed = true;
                }
                None => {}
            }
        }
        if let Ok(mut slot) = self.tun.lock() {
            *slot = tun_state.clone();
        }
        self.emit(CoreEvent::KernelStarted {
            version,
            pid,
            warnings,
            started_at,
        });
        self.emit(CoreEvent::TunState { state: tun_state });
        if runtime_tun_failed {
            Self::disable_tun_best_effort(&api);
        }
        drop(guard);

        spawn_logs(self.clone(), session, api.clone());
        spawn_monitor(self.clone(), session, api.clone());
        spawn_catalog_monitor(self.clone(), session, api);
        spawn_watchdog(self.clone(), session);
    }

    fn run_stop(self: &Arc<Self>) {
        let _guard = self.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.kill_child();
        if let Ok(mut api) = self.api.write() {
            *api = None;
        }
        self.set_control(None);
        self.pid.store(0, Ordering::SeqCst);
        if let Ok(mut slot) = self.tun.lock() {
            slot.effective = false;
            slot.pending = None;
            slot.failure = None;
            slot.owner = TunOwner::Direct;
        }
        self.emit(CoreEvent::KernelStopped {
            message: String::new(),
        });
    }
}

fn spawn_logs(core: Arc<Core>, session: SessionToken, api: Api) {
    std::thread::spawn(move || {
        use std::io::BufRead;
        while core.session.is_active(session) {
            if let Ok(resp) = api.logs("info") {
                let reader = std::io::BufReader::new(resp);
                for line in reader.lines() {
                    if !core.session.is_active(session) {
                        return;
                    }
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Ok(entry) = serde_json::from_str::<LogEntry>(line) {
                        if let Some(event) = parse_tun_log(&entry.payload) {
                            core.handle_tun_log(session, &api, event);
                        }
                        core.emit(CoreEvent::Log(entry));
                    }
                }
            }
            if !core.session.is_active(session) {
                return;
            }
            std::thread::sleep(Duration::from_millis(600));
        }
    });
}

fn spawn_monitor(core: Arc<Core>, session: SessionToken, api: Api) {
    std::thread::spawn(move || {
        let mut last: Option<Instant> = None;
        while core.session.is_active(session) {
            if core.fetch_suppressed.load(Ordering::SeqCst)
                && !core.traffic_stats_enabled.load(Ordering::Relaxed)
            {
                last = None;
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            let interval = core.conns_interval_ms.load(Ordering::Relaxed);
            let due = match last {
                Some(at) => interval > 0 && at.elapsed() >= Duration::from_millis(interval),
                None => interval > 0,
            };
            if due {
                if let Ok(conns) = api.connections() {
                    core.emit(CoreEvent::Connections(conns));
                }
                last = Some(Instant::now());
            } else if interval == 0 {
                last = None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
}

/// 定期读取 `/proxies` 与 `/rules`，让界面跟上内核自动测速组（如按 `interval`
/// 定时测速的 url-test）更新后的延迟历史和当前节点以及规则命中次数；同时读取
/// 提供者列表，内核的远程 provider 在启动或重载后异步拉取，首次界面拉取可能只看到空壳。
fn spawn_catalog_monitor(core: Arc<Core>, session: SessionToken, api: Api) {
    std::thread::spawn(move || {
        while core.session.is_active(session) {
            for _ in 0..12 {
                if !core.session.is_active(session) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            if core.fetch_suppressed.load(Ordering::SeqCst) {
                continue;
            }
            if let Ok(proxies) = api.proxies() {
                if !core.session.is_active(session) {
                    return;
                }
                core.emit(CoreEvent::Proxies(proxies));
            }
            if let Ok(providers) = api.proxy_providers() {
                if !core.session.is_active(session) {
                    return;
                }
                core.emit(CoreEvent::ProxyProviders(providers));
            }
            if let Ok(rules) = api.rules() {
                if !core.session.is_active(session) {
                    return;
                }
                core.emit(CoreEvent::Rules(rules));
            }
            if let Ok(providers) = api.rule_providers() {
                if !core.session.is_active(session) {
                    return;
                }
                core.emit(CoreEvent::RuleProviders(providers));
            }
        }
    });
}

fn spawn_watchdog(core: Arc<Core>, session: SessionToken) {
    let mut helper_errors = 0u32;
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(800));
        if !core.session.is_active(session) {
            break;
        }
        let via_helper = core.use_helper.load(Ordering::SeqCst);
        let helper_exit = if via_helper {
            match helper::status() {
                Ok(status) if status.running => {
                    helper_errors = 0;
                    None
                }
                Ok(_) => Some("Helper 内核已退出".to_string()),
                Err(e) => {
                    helper_errors += 1;
                    if helper_errors >= 3 {
                        Some(format!("Helper 服务不可用：{e}"))
                    } else {
                        None
                    }
                }
            }
        } else {
            None
        };
        let _guard = core.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !core.session.is_active(session) {
            break;
        }
        let exited = if via_helper {
            helper_exit
        } else {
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
            if !core.session.claim_exit(session) {
                break;
            }
            if via_helper {
                core.use_helper.store(false, Ordering::SeqCst);
            }
            core.pid.store(0, Ordering::SeqCst);
            if let Ok(mut slot) = core.api.write() {
                *slot = None;
            }
            core.set_control(None);
            let tail = tail_text(&core.data_dir.join("concord.log"), 800);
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

fn sidecar_kernel_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "无法确定应用目录".to_string())?;
    Ok(dir.join("bin").join(kernel_sidecar_filename()))
}

/// 优先使用安装包放在应用目录 `bin` 下的内核文件，校验其大小。
/// 正式构建不会在运行时释放任何可执行文件；调试构建在没有旁路内核时仍可
/// 使用内嵌内核回退到数据目录，方便本地 `cargo run`。
fn ensure_kernel(data_dir: &Path) -> Result<PathBuf, String> {
    let sidecar = sidecar_kernel_path()?;
    let expected_size = bundled_kernel_size();
    match fs::metadata(&sidecar) {
        Ok(meta) if meta.len() == expected_size && expected_size > 0 => return Ok(sidecar),
        Ok(meta) => {
            return Err(format!(
                "内核文件大小不匹配：{}（期望 {} 字节，实际 {} 字节；请重新安装 myhomo）",
                sidecar.display(),
                expected_size,
                meta.len()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!("读取内核文件失败 {}：{error}", sidecar.display()));
        }
    }
    #[cfg(debug_assertions)]
    {
        ensure_embedded_kernel(data_dir)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = data_dir;
        Err(format!(
            "未找到内核文件：{}（请使用安装包安装 myhomo）",
            sidecar.display()
        ))
    }
}

#[cfg(debug_assertions)]
fn ensure_embedded_kernel(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("bin");
    fs::create_dir_all(&dir).map_err(|e| format!("创建内核目录失败：{e}"))?;
    let file_name = kernel_sidecar_filename();
    let path = dir.join(file_name);
    let up_to_date = fs::metadata(&path)
        .map(|meta| meta.len() == EMBEDDED_KERNEL.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        let tmp = dir.join(format!("concord-{EMBEDDED_KERNEL_FINGERPRINT}.extracting"));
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
    }
    cleanup_stale_kernels(&dir, &path);
    Ok(path)
}

/// Removes previously extracted kernel files and half-written temporaries.
/// Files still held by an old kernel process are left alone; a later start
/// cleans them up.
#[cfg(debug_assertions)]
fn cleanup_stale_kernels(dir: &Path, current: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let old_kernel = name == "concord.exe"
            || (!cfg!(windows) && name == "concord")
            || (name.starts_with("concord-")
                && (name.ends_with(".exe") || (!cfg!(windows) && !name.contains('.'))));
        let temporary =
            name == "concord.extracting" || (name.starts_with("concord-") && name.ends_with(".extracting"));
        if old_kernel || temporary {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Deserialize)]
struct PreflightReport {
    #[serde(default)]
    warnings: Vec<PreflightWarning>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct PreflightWarning {
    #[serde(default)]
    level: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

fn validate_profile(exe: &Path, data_dir: &Path, config_path: &Path) -> Result<Vec<String>, String> {
    let mut cmd = Command::new(exe);
    cmd.arg("-t")
        .arg("-c")
        .arg(config_path)
        .current_dir(data_dir)
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("启动 Concord 配置校验失败：{e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        if output.status.success() {
            return Ok(Vec::new());
        }
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("Concord 配置校验失败（退出码 {:?}）", output.status.code())
        } else {
            format!("Concord 配置校验失败：{detail}")
        });
    }
    let report: PreflightReport = serde_json::from_str(trimmed).map_err(|e| {
        if output.status.success() {
            format!("解析 Concord 配置校验结果失败：{e}")
        } else {
            format!(
                "Concord 配置校验失败：{}",
                if stderr.trim().is_empty() {
                    trimmed.to_string()
                } else {
                    stderr.trim().to_string()
                }
            )
        }
    })?;
    if let Some(error) = report.error {
        return Err(format!("配置无法被 Concord 加载：{error}"));
    }
    if !output.status.success() {
        return Err(format!(
            "Concord 配置校验失败：{}",
            if stderr.trim().is_empty() {
                trimmed.to_string()
            } else {
                stderr.trim().to_string()
            }
        ));
    }
    Ok(report
        .warnings
        .into_iter()
        .filter(|warning| warning.level == "warning")
        .map(|warning| {
            if warning.code.is_empty() {
                warning.message
            } else {
                format!("[{}] {}", warning.code, warning.message)
            }
        })
        .collect())
}

/// 用 Concord 预检一份配置文本（编辑保存前调用）：失败返回原因，成功返回告警。
pub fn validate_config_text(data_dir: &Path, text: &str) -> Result<Vec<String>, String> {
    let exe = ensure_kernel(data_dir)?;
    let dir = data_dir.join("profiles");
    fs::create_dir_all(&dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".check-{}-{stamp}.yaml", std::process::id()));
    fs::write(&tmp, text).map_err(|e| format!("写入临时配置失败：{e}"))?;
    let result = validate_profile(&exe, data_dir, &tmp);
    let _ = fs::remove_file(&tmp);
    result
}

fn read_tail_text(path: &Path, max_bytes: usize) -> String {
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
    String::from_utf8_lossy(&buf).into_owned()
}

fn last_tun_log(path: &Path) -> Option<TunLogEvent> {
    read_tail_text(path, 4096)
        .lines()
        .filter_map(parse_tun_log)
        .last()
}

fn tail_text(path: &Path, max_bytes: usize) -> String {
    let text = read_tail_text(path, max_bytes);
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = compact.chars().collect();
    if chars.len() > 600 {
        format!("…{}", chars[chars.len() - 600..].iter().collect::<String>())
    } else {
        compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(ready: bool, current: bool) -> helper::HelperProbe {
        helper::HelperProbe { ready, current }
    }

    #[test]
    fn plan_launch_uses_helper_only_when_usable() {
        let current = plan_launch(LaunchPlatform::Windows, true, probe(true, true));
        assert_eq!(current.owner, TunOwner::Helper);
        assert!(current.effective_tun);
        assert_eq!(current.failure, None);

        let off = plan_launch(LaunchPlatform::Windows, false, probe(true, true));
        assert_eq!(off.owner, TunOwner::Helper);
        assert!(!off.effective_tun);
        assert_eq!(off.failure, None);
    }

    #[test]
    fn plan_launch_starts_direct_when_helper_is_missing_or_outdated() {
        let missing = plan_launch(LaunchPlatform::Windows, true, probe(false, false));
        assert_eq!(missing.owner, TunOwner::Direct);
        assert!(!missing.effective_tun);
        assert_eq!(missing.failure, Some(TunFailure::HelperMissing));

        let outdated = plan_launch(LaunchPlatform::Windows, true, probe(true, false));
        assert_eq!(outdated.owner, TunOwner::Direct);
        assert!(!outdated.effective_tun);
        assert_eq!(outdated.failure, Some(TunFailure::HelperOutdated));

        let tun_off = plan_launch(LaunchPlatform::Windows, false, probe(false, false));
        assert_eq!(tun_off.owner, TunOwner::Direct);
        assert!(!tun_off.effective_tun);
        assert_eq!(tun_off.failure, None);
    }

    #[test]
    fn plan_launch_requires_tun_permission_on_linux() {
        let ready = plan_launch(LaunchPlatform::Linux, true, probe(true, true));
        assert_eq!(ready.owner, TunOwner::Direct);
        assert!(ready.effective_tun);
        assert_eq!(ready.failure, None);

        let missing = plan_launch(LaunchPlatform::Linux, true, probe(false, false));
        assert_eq!(missing.owner, TunOwner::Direct);
        assert!(!missing.effective_tun);
        assert_eq!(missing.failure, Some(TunFailure::PermissionMissing));
    }

    #[test]
    fn helper_start_failure_falls_back_to_direct_without_tun() {
        let fallback = helper_start_failure("service failed".into());
        assert_eq!(fallback.owner, TunOwner::Direct);
        assert!(!fallback.effective_tun);
        assert_eq!(
            fallback.failure,
            Some(TunFailure::HelperStartFailed("service failed".into()))
        );
    }

    #[test]
    fn runtime_settings_override_only_tun() {
        let settings = Settings {
            tun: true,
            mixed_port: 43210,
            ..Default::default()
        };
        let runtime = runtime_settings_for(&settings, false);
        assert!(!runtime.tun);
        assert_eq!(runtime.mixed_port, 43210);
        assert!(settings.tun);
    }

    #[test]
    fn parse_tun_log_recognizes_real_concord_lines() {
        assert_eq!(
            parse_tun_log("[TUN] Tun adapter listening at: 127.0.0.1"),
            Some(TunLogEvent::Success)
        );
        assert_eq!(
            parse_tun_log(
                "[ERROR] Start TUN listening error: tun start failed at tun device: 拒绝访问。 (os error 5)"
            ),
            Some(TunLogEvent::Failure(
                "tun start failed at tun device: 拒绝访问。 (os error 5)".into()
            ))
        );
    }

    #[test]
    fn parse_tun_log_handles_empty_reason_and_unrelated_errors() {
        assert_eq!(
            parse_tun_log("[ERROR] Start TUN listening error:   "),
            Some(TunLogEvent::Failure(TUN_UNKNOWN_REASON.into()))
        );
        assert_eq!(parse_tun_log("[ERROR] failed to load config: bad yaml"), None);
        assert_eq!(parse_tun_log("normal log line"), None);
    }

    fn pending_tun(effective: bool, pending: Option<bool>) -> TunRuntime {
        TunRuntime {
            wanted: pending.unwrap_or(effective),
            effective,
            pending,
            owner: TunOwner::Helper,
            failure: None,
        }
    }

    #[test]
    fn apply_tun_outcome_enable_transitions() {
        let mut success = pending_tun(false, Some(true));
        apply_tun_outcome(&mut success, TunApplyOutcome::Enabled);
        assert!(success.effective);
        assert_eq!(success.pending, None);
        assert_eq!(success.failure, None);

        let mut failed = pending_tun(false, Some(true));
        apply_tun_outcome(&mut failed, TunApplyOutcome::EnableFailed("access denied".into()));
        assert!(!failed.effective);
        assert_eq!(failed.pending, None);
        assert_eq!(failed.failure, Some(TunFailure::Runtime("access denied".into())));

        let mut timeout = pending_tun(false, Some(true));
        apply_tun_outcome(&mut timeout, TunApplyOutcome::EnableTimeout);
        assert!(!timeout.effective);
        assert_eq!(timeout.pending, None);
        assert_eq!(timeout.failure, Some(TunFailure::Timeout));
    }

    #[test]
    fn apply_tun_outcome_disable_transitions() {
        let mut success = pending_tun(true, Some(false));
        apply_tun_outcome(&mut success, TunApplyOutcome::Disabled);
        assert!(!success.effective);
        assert_eq!(success.pending, None);
        assert_eq!(success.failure, None);

        let mut failed = pending_tun(true, Some(false));
        apply_tun_outcome(&mut failed, TunApplyOutcome::DisableFailed("still enabled".into()));
        assert!(failed.effective);
        assert_eq!(failed.pending, None);
        assert_eq!(failed.failure, Some(TunFailure::Runtime("still enabled".into())));
    }

    #[test]
    fn apply_tun_outcome_reload_failure_keeps_effective_state() {
        let mut state = pending_tun(true, Some(false));
        apply_tun_outcome(&mut state, TunApplyOutcome::ReloadFailed("bad config".into()));
        assert!(state.effective);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.failure,
            Some(TunFailure::KernelRejected("bad config".into()))
        );
    }

    #[test]
    fn stale_session_tun_outcome_is_discarded() {
        let sessions = Session::new();
        let old = sessions.begin();
        sessions.invalidate();
        let mut state = pending_tun(false, Some(true));
        assert!(!apply_tun_outcome_if_active(
            old,
            &sessions,
            &mut state,
            TunApplyOutcome::Enabled
        ));
        assert!(!state.effective);
        assert_eq!(state.pending, Some(true));
    }

    #[test]
    fn plan_tun_enable_action_selects_hot_rebuild_or_auth() {
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Windows,
                false,
                TunOwner::Direct,
                probe(true, true)
            ),
            TunEnableAction::SaveOnly
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Windows,
                true,
                TunOwner::Helper,
                probe(true, true)
            ),
            TunEnableAction::ApplyHot
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Windows,
                true,
                TunOwner::Direct,
                probe(true, true)
            ),
            TunEnableAction::RebuildSession
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Windows,
                true,
                TunOwner::Direct,
                probe(true, false)
            ),
            TunEnableAction::AuthorizeHelper { outdated: true }
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Windows,
                true,
                TunOwner::Direct,
                probe(false, false)
            ),
            TunEnableAction::AuthorizeHelper { outdated: false }
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Linux,
                true,
                TunOwner::Direct,
                probe(true, true)
            ),
            TunEnableAction::ApplyHot
        );
        assert_eq!(
            plan_tun_enable_action(
                LaunchPlatform::Linux,
                true,
                TunOwner::Direct,
                probe(false, false)
            ),
            TunEnableAction::AuthorizeHelper { outdated: false }
        );
    }

    #[test]
    fn helper_result_rebuild_and_auth_failure_rules() {
        assert!(should_rebuild_session_after_helper(true, true, true, true));
        assert!(!should_rebuild_session_after_helper(true, true, false, true));
        assert!(!should_rebuild_session_after_helper(true, true, true, false));
        assert!(!should_rebuild_session_after_helper(false, true, true, true));
        assert!(!should_rebuild_session_after_helper(true, false, true, true));

        let failure = helper_auth_failure(true, "user cancelled").unwrap();
        assert_eq!(failure, TunFailure::HelperAuthFailed("user cancelled".into()));
        assert!(failure.reason().contains("user cancelled"));
        assert_eq!(helper_auth_failure(false, "user cancelled"), None);
    }
}
