//! 界面后台任务的结果事件：下载、导入导出、更新与 Helper 操作的结果走这条
//! 通道，与内核生命周期事件 `CoreEvent` 分开。

use async_channel::Sender;

use crate::backend::config::BackupFile;
use crate::backend::geo::GeoKind;
use crate::backend::profile::{Profile, ProviderTraffic};
use crate::backend::update::UpdateInfo;

pub enum TaskEvent {
    HelperResult {
        ok: bool,
        message: Option<String>,
        enable_tun: bool,
        updated: bool,
    },
    /// Helper 服务卸载的结果；`message` 有值即失败原因。
    HelperRemoved {
        ok: bool,
        message: Option<String>,
    },
    /// 系统文件选择对话框关闭：选中的路径，取消时为 `None`。
    LocalFilePicked {
        path: Option<String>,
    },
    Imported {
        profile: Profile,
        activate: bool,
    },
    Updated {
        profile: Profile,
    },
    /// 本地配置各 http 代理提供者的流量头拉取结果。
    ProviderTraffic {
        profile_id: String,
        rows: Vec<ProviderTraffic>,
    },
    /// 清空 DNS 缓存请求结束；`message` 有值即失败原因。
    DnsCacheCleared {
        message: Option<String>,
    },
    /// 清空 Fake-IP 映射缓存请求结束；`message` 有值即失败原因。
    FakeIpCacheCleared {
        message: Option<String>,
    },
    /// 备份导出结束；`message` 为空且 `ok` 为假表示用户取消。
    BackupExported {
        ok: bool,
        message: String,
    },
    /// 备份文件已读取并解析，等待用户确认覆盖；或解析失败。
    BackupImportReady {
        backup: Option<BackupFile>,
        error: Option<String>,
    },
    /// 日志导出结束；`message` 为空且 `ok` 为假表示用户取消。
    LogExported {
        ok: bool,
        message: String,
    },
    /// 流量统计导出结束；`message` 为空且 `ok` 为假表示用户取消。
    UsageExported {
        ok: bool,
        message: String,
    },
    /// 检查更新结束；失败时携带原因。
    UpdateChecked {
        result: Result<UpdateInfo, String>,
    },
    /// 地理数据文件更新结束；成功带新文件大小，失败带原因。
    /// `manual` 为真表示用户点击了「更新」按钮，否则是后台自动更新。
    GeoFileUpdated {
        kind: GeoKind,
        result: Result<u64, String>,
        manual: bool,
    },
    Error(String),
}

pub fn send_task(tx: &Sender<TaskEvent>, event: TaskEvent) {
    let _ = tx.send_blocking(event);
}
