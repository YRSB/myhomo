# TUN 体验对齐 FlClash：多阶段实施计划

## 目标

让 myhomo 的 TUN 行为对齐 FlClash：

1. 内核运行中切换 TUN，无需用户手动重启内核。
2. Helper 缺失、过旧或损坏时，内核仍能启动并运行。
3. TUN 失败时，用户能看到具体原因，内核不会因此被标记为启动失败。

最小满足路径：把“Helper 是否决定内核能否启动”改为“Helper 只决定 TUN 权限”；复用同一内核进程的配置热重载来应用 TUN 开关；把 TUN 运行态和失败原因集中到一份模型里，并在设置页与首页展示。

## 已确认事实

以下结果来自对仓库内 `resources/bin/concord.exe` 的本地探测，不是推测：

- `GET /configs` 返回 `tun.enable`，可用于读回当前 TUN 开关状态。
- `PATCH /configs` 只接受 `tun.enable`、`tun.device`、`tun.auto-route`；`tun.mtu`、`tun.strict-route`、`tun.udp-timeout`、`tun.route-address`、`tun.congestion-controller`、`tun.dns-hijack` 等返回 `400`，消息为 `cannot be changed by Concord: tun.X`。
- `PATCH` 开启 TUN 返回 `204` 时，TUN 仍可能异步启动失败；失败日志为
  `[ERROR] Start TUN listening error: tun start failed at tun device: 拒绝访问。 (os error 5)`，
  之后 `GET /configs` 会把 `tun.enable` 回滚为 `false`。
- `PUT /configs?force=true` 传绝对路径可热应用完整 TUN/DNS 配置，返回 `204`；TUN 失败时日志同样出现上面的 `Start TUN listening error:`，但 `GET /configs` 仍可能显示 `tun.enable: true`。因此 TUN 成败不能只看 HTTP 状态或配置回读，必须看 TUN 日志。
- TUN 成功日志为 `[TUN] Tun adapter listening at: ...`。
- REST 没有 `/engine/status`、`/status`（均 `404`），所以失败原因取自内核日志流和 `concord.log` 尾部，而不是结构化 EngineStatus。

## 现状缺口

- `src/app.rs:3309` 的 `set_tun` 在 Helper 缺失/过旧时直接阻止切换；成功保存后调用 `restart_required_setting`（`src/app.rs:2546`），只持久化，不应用。
- `src/backend/kernel.rs:444` 和 `:453` 在 TUN 开启且 Helper/权限缺失时直接 `fail`，内核无法启动。
- `src/backend/kernel.rs:467` 在 Helper 启动失败时直接失败内核，不回退直启。
- `src/backend/config.rs:1473` 只在 `settings.tun` 为真时写入完整 TUN 字段；当前 TUN 参数的在线重载只发生在 `settings.tun` 为真时（`src/app.rs:2538`）。
- 设置页 `tun_switch_disabled = !helper_ready || self.helper_busy`，Helper 不可用时开关直接禁用，用户无法触发授权或看到原因。

## 目标数据形状

所有决策先落到数据结构，避免在 `app.rs`、`kernel.rs`、`settings.rs` 重复散落 Helper/TUN 判断：

```rust
enum TunOwner {
    Direct,
    Helper,
}

enum TunFailure {
    HelperMissing,
    HelperOutdated,
    HelperStartFailed(String),
    PermissionMissing,
    KernelRejected(String),
    Runtime(String),
    Timeout,
}

struct LaunchPlan {
    owner: TunOwner,
    effective_tun: bool,
    failure: Option<TunFailure>,
}

struct TunRuntime {
    wanted: bool,            // settings.tun，持久化的用户意愿
    effective: bool,         // 当前会话已确认生效的 TUN
    pending: Option<bool>,   // 正在应用的目标状态
    owner: TunOwner,
    failure: Option<TunFailure>, // 本次运行失败原因，不写回 settings.json
}
```

规则：

- `plan_launch` 是启动路径的唯一决策点。
  - Windows：Helper 可用且版本匹配时用 `Helper`；否则用 `Direct`。Helper 不可用但用户开启了 TUN 时，`effective_tun = false` 并带 `failure`；内核照常启动。
  - Helper 启动失败时回退 `Direct`，`effective_tun = false`，带 `HelperStartFailed`；内核照常启动。
  - Linux：始终 `Direct`；TUN 权限不可用时 `effective_tun = false` 并带 `PermissionMissing`。
- `Core` 持有 `TunRuntime`，`app` 通过 `CoreEvent::TunState` 镜像到 UI。失败只改变本次运行状态，不篡改用户保存的 `settings.tun`。
- UI 的开关不再由 `helper_ready` 决定禁用，只在 `pending` 或 Helper 授权进行中禁用。

## PR 列表与落地顺序

| PR | 标题 | 依赖 | 基线分支 | 主要文件 | 需要 review gate |
|---|---|---|---|---|---|
| PR-01 | 一次性 Windows TUN 验证脚本与基线 | 无 | trunk | `scripts/verify-tun-windows.ps1` | 否 |
| PR-02 | Helper 不再阻断内核启动 | PR-01 | PR-01 后 trunk | `src/backend/kernel.rs`、`src/backend/helper.rs`、`src/backend/config.rs`、`src/app.rs` | 是 |
| PR-03 | TUN 失败可见原因 | PR-02 | PR-02 后 trunk | `src/backend/kernel.rs`、`src/backend/api.rs`、`src/app.rs`、`src/pages/settings.rs`、`src/pages/home.rs` | 是 |
| PR-04 | 运行中热切换 TUN | PR-03 | PR-03 后 trunk | `src/backend/kernel.rs`、`src/app.rs`、`src/pages/settings.rs` | 是 |
| PR-05 | Helper 授权后自动切换会话 | PR-02、PR-04 | PR-04 后 trunk | `src/app.rs`、`src/backend/kernel.rs`、`src/backend/helper.rs`、`src/pages/settings.rs` | 是 |

依赖关系：

- PR-01 先合入，建立一次性环境和性能基线。
- PR-02 是 PR-03、PR-04、PR-05 的公共前置。
- PR-03 是 PR-04 的前置，因为切换失败必须可见。
- PR-05 依赖 PR-04 的热切换路径和 PR-02 的启动策略。
- PR-02 之后所有 PR 都修改 `src/app.rs` 与 `src/backend/kernel.rs`（PR-03/04/05 还共同修改 `src/pages/settings.rs`），必须按上表顺序堆叠，不并行改这些文件。

## 验证环境约定

- 所有真实 TUN、Helper 注册/卸载、Wintun 网卡与路由检查只在一次性 Windows 虚拟机或快照中执行。
- 脚本必须显式检查 `MYHOMO_TUN_VERIFY=1`；未设置时拒绝执行并退出 1，不触碰系统服务。
- 使用 `verify-myhomo.ps1` 的 APPDATA 隔离启动，绝不复用真实 `%APPDATA%\myhomo` 或用户桌面上的服务。
- 一次性环境中先构建 `myhomo.exe`、`myhomo-helper.exe`、`resources/bin/concord.exe`，再按安装包布局暂存：
  - `<stage>\myhomo.exe`
  - `<stage>\<target/debug/myhomo-helper-filename.txt 中的文件名>`
  - `<stage>\bin\<concord 指纹文件名>`
- Helper 服务是全局的 `MyHomoHelperService`，所以脚本开始前必须确认它是本脚本创建或不存在；结束按明确文件和服务名清理，不做递归删除。
- 证据统一放在 `<run>/artifacts/tun/`：截图、UIA JSON、`settings.json`、`runtime.yaml`、`concord.log`、`helper.log`、`Get-NetAdapter`/`Get-NetRoute` JSON、`api-configs.json`、`timings.json`、`baseline.json`。默认 `<run>` 位于 `%USERPROFILE%\myhomo-verify-runs\`，因为 Helper 要求 TUN 数据目录位于当前用户配置目录内。
- 所有 PowerShell 命令只用 `pwsh`，不调用 Windows PowerShell 5。

## PR-01：一次性 Windows TUN 验证脚本与基线

**一句话变更**：新增一个只在一次性 Windows 环境运行的验证脚本，驱动真实 `myhomo.exe`、Helper、内核和网卡，并记录 trunk 基线。

### 依赖与文件

- [ ] 无代码依赖，从 trunk 分支。
- [ ] 新增 `scripts/verify-tun-windows.ps1`，复用 `.agents/skills/verify-myhomo/scripts/verify-myhomo.ps1` 的 launch/stop。
- [ ] 不修改应用源码。

### 变更内容

- 提供子命令：`stage`、`smoke`、`baseline`（后续 PR 在同一脚本中增加场景子命令）。
- `stage` 按安装包布局暂存构建产物，生成 Helper 文件名和内核旁路文件名。
- `smoke` 验证脚本能：检查一次性环境守卫、启动隔离实例、查询内核 `/version` 和 `/configs`、读取 Helper 服务和网卡状态、停止实例并保留证据。
- `baseline` 在 trunk 上记录：
  - `cold_start_direct_ms`：Helper 不存在、TUN 关闭时，从启动应用到内核 `/version` 可用的时间。
  - `tun_ready_ms`：Helper 已安装、TUN 开启时，从点击启动到 TUN 网卡出现的时间。
  - `notification_ms`：现有 snackbar/banner 从触发到 UIA 可见的时间，作为后续失败提示延迟基线。
- 同时记录 trunk 的已知失败事实：TUN + 缺 Helper 时内核启动失败；运行中切换 TUN 后必须手动重启；TUN 失败没有专用原因 banner。

### 结果

一次性环境中一条命令产出可重复的基线证据；后续每个 PR 只需增加自己的场景并与 `baseline.json` 对比。

### 验证

- [ ] 静态：脚本在未设置 `MYHOMO_TUN_VERIFY=1` 时退出 1，且不创建服务、不改网卡/路由。
- [ ] 单元/脚本检查：`pwsh -NoProfile -Command "[scriptblock]::Create((Get-Content -Raw scripts/verify-tun-windows.ps1)) | Out-Null"` 通过；`pwsh -NoProfile -File scripts/verify-tun-windows.ps1 smoke` 退出 0。
- [ ] Live（一次性 Windows）：`pwsh -NoProfile -File scripts/verify-tun-windows.ps1 baseline` 退出 0；生成的 `baseline.json` 包含三个非零时间；证据包含 `concord.log`、`helper.log`、`api-configs.json`、`adapters.json` 和截图。
- [ ] 失败判据：无法暂存安装包布局、无法隔离启动、无法查询内核接口、无法识别 Helper/网卡状态，或产生非空系统修改但未清理，均判失败。
- [ ] Perf：本 PR 只建立基线，不设新阈值；所有时间必须来自一次性环境的实测值，不能手填。
- [ ] Proof：`%USERPROFILE%\myhomo-verify-runs\tun-baseline-<stamp>\artifacts\tun\baseline.json` 与同目录原始证据（一次性环境内生成）。
- [ ] Review gate：否。

## PR-02：Helper 不再阻断内核启动

**一句话变更**：启动决策与 TUN 权限解耦；Helper 不可用或启动失败时直启内核，TUN 本次不生效并记录失败原因。

### 依赖与文件

- [ ] 依赖 PR-01（基线脚本已存在）。
- [ ] 修改 `src/backend/kernel.rs`：`Core::run_start`、`Core` 字段与 `CoreEvent`。
- [ ] 修改 `src/backend/helper.rs`：保留并在需要时细化启动失败信息，不改变服务安装协议。
- [ ] 修改 `src/backend/config.rs`：提供按有效 TUN 状态生成运行配置的入口。
- [ ] 修改 `src/app.rs`：接收并保存 `TunState`，暂不改变页面渲染。

### 变更内容

- 新增 `LaunchPlan`、`TunOwner`、`TunFailure` 和 `plan_launch`，作为启动路径唯一决策点。
- 删除 `run_start` 中“TUN 开启且 Helper/权限缺失就 `fail`”的分支（`src/backend/kernel.rs:444-459`）。
- Windows：
  - Helper 探测为可用且匹配时，仍由 Helper 启动内核。
  - Helper 未安装/过旧时直接启动内核；运行配置写入 `effective_tun = false`，记录 `HelperMissing`/`HelperOutdated`。
  - Helper 启动返回错误时，回退直接启动；在直启前用 `effective_tun = false` 重写运行配置，记录 `HelperStartFailed`。
- Linux：始终直启；文件能力缺失时 `effective_tun = false` 并记录 `PermissionMissing`。
- 内核启动成功后发出 `CoreEvent::TunState`（或等价事件），包含 `effective` 和 `failure`。内核状态仍是运行中，不把 TUN 失败写进 `kernel_message`。
- 不修改用户保存的 `settings.tun`。

### 结果

Helper 不存在、过旧或服务启动失败时，myhomo 仍能启动内核并通过代理工作；TUN 本次不生效，失败原因已进入运行态，等待 PR-03 展示。

### 验证

- [ ] 单元：`cargo test --locked` 通过。新增纯函数表测试覆盖：Windows Helper 匹配/缺失/过旧 × TUN 开/关；Helper 启动失败回退；Linux 有能力/无能力；运行配置的 `tun.enable` 等于 `effective_tun`。
- [ ] 形式化：按 `verify-kernel-session` 更新模型并运行：
  `pwsh -NoProfile -Command 'New-Item -ItemType Directory -Force target-aux/verify-kernel-session | Out-Null; rustc -O --edition 2021 .agents/skills/verify-kernel-session/model/session_check.rs -o target-aux/verify-kernel-session/session_check.exe; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; & target-aux/verify-kernel-session/session_check.exe'`
  退出 0；若模型未覆盖 Helper 分支需在文档中保持“未覆盖”说明。
- [ ] Live（一次性 Windows，缺 Helper）：卸载/删除 `MyHomoHelperService`，种子 `tun: true`，启动应用。通过条件：内核运行中，`/version` 成功，`/configs` 的 `tun.enable == false`，没有 `KernelFailed`，运行态记录 `HelperMissing`；截图显示内核运行中。失败：内核退出或启动失败。
- [ ] Live（一次性 Windows，坏 Helper）：注册服务指向暂存的 Helper 文件后重命名该文件，种子 `tun: true`，启动应用。通过条件：服务启动失败后回退直启，内核运行中，`tun.enable == false`，运行态记录 `HelperStartFailed`；`helper.log` 有服务启动失败证据。失败：内核被 Helper 失败阻断。
- [ ] Perf：探针为 `pwsh -NoProfile -File scripts/verify-tun-windows.ps1 scenario launch-missing-helper` 与 `launch-broken-helper` 记录的启动就绪时间；基数为 `baseline.cold_start_direct_ms`；失败阈值：缺 Helper 超过基线 `+1000 ms`，坏 Helper 超过基线 `+3000 ms`。
- [ ] Proof：`timings.json`、`api-configs.json`、`settings.json`、`runtime.yaml`、`concord.log`、`helper.log`、UIA 截图。
- [ ] Review gate：是。

## PR-03：TUN 失败显示可见原因

**一句话变更**：TUN 失败从“无提示/只当内核失败”变为“内核继续运行，设置页和首页显示本次运行未生效及具体原因”。

### 依赖与文件

- [ ] 依赖 PR-02（已有 `TunFailure` 和 `TunState` 事件）。
- [ ] 修改 `src/backend/kernel.rs`：解析 TUN 日志、启动后检查日志尾部、发出状态事件。
- [ ] 修改 `src/backend/api.rs`：`Configs` 增加 `tun.enable` 反序列化，供确认与验证使用。
- [ ] 修改 `src/app.rs`：保存 `TunRuntime` 镜像、处理失败与重试动作。
- [ ] 修改 `src/pages/settings.rs`：TUN 失败 banner、开关可用性、失败状态文案。
- [ ] 修改 `src/pages/home.rs`：内核运行中时的 TUN 失败 banner。

### 变更内容

- 新增纯解析函数，从日志 payload 中识别：
  - 成功：`Tun adapter listening at:`
  - 失败：`Start TUN listening error:`，提取冒号后的原因文本；空原因回退为“内核未提供 TUN 失败详情”。
- `spawn_logs` 收到 TUN 失败日志且当前有效 TUN 为开/正在开启时：
  - 将 `TunRuntime.effective` 置为 `false`，写入失败原因。
  - 尽力调用 `PATCH /configs` 将 `tun.enable` 置为 `false`，避免内核配置停在过期的 true；不因该清理失败掩盖原始原因。
  - 发出 `TunState` 事件，不发出 `KernelFailed`。
- 启动路径在写入 `effective_tun = true` 时，内核启动后读取 `concord.log` 尾部寻找上述成功/失败行；启动前已有失败行时立即转入失败态，覆盖 Helper 权限错误和网卡创建失败。
- `app` 不把 TUN 失败写入 `kernel_message`；`settings.tun` 保持用户选择，UI 明确显示“本次运行未生效”。
- 设置页：
  - TUN 开关只在 `helper_busy` 或 `tun_pending` 时禁用，不再因 `!helper_ready` 禁用。
  - TUN 区块显示持久化 banner，内容包含原因；Helper 缺失时提供“安装并授权/更新 Helper”，其他原因提供“重试”。
  - 删除“重启内核后生效”的 TUN 切换提示。
- 首页在内核运行且 `tun.failure` 存在时显示同一原因的 Danger banner；snackbar 仅作为补充，不能作为唯一提示。

### 结果

缺 Helper、坏 Helper、内核创建 TUN 失败等场景下，内核继续运行；设置页和首页都显示“本次运行未生效：<原因>”，用户可安装/更新 Helper 或重试。

### 验证

- [ ] 单元：`cargo test --locked` 通过。解析测试必须使用真实探测日志字符串：
  `Start TUN listening error: tun start failed at tun device: 拒绝访问。 (os error 5)` 与
  `[TUN] Tun adapter listening at: 127.0.0.1`；另测空原因回退、非 TUN 错误不误报、`Configs` 解析 `tun.enable`。
- [ ] Live（一次性 Windows，缺 Helper）：种子 `tun: true`，启动。通过条件：内核保持运行；设置页和首页在失败事件后 2 秒内出现包含“Helper/未安装/未授权”等具体原因的 banner；开关可点击；UIA JSON 可检索到原因文本；截图可见。失败：无 banner、只显示内核启动失败、内核退出。
- [ ] Live（一次性 Windows，坏 Helper）：注册后重命名 Helper 文件，启动。通过条件：内核运行，banner 显示 Helper 启动失败原因，`helper.log` 与 banner 对应。失败：内核失败或原因只进日志。
- [ ] Perf：探针为从错误事件写入 `TunState` 到 winapp UIA 可读到 banner 的时间；基数为 `baseline.notification_ms`；失败阈值：超过 `max(2 s, baseline.notification_ms + 1 s)`。
- [ ] Proof：UIA `settings-tun-failure.uia.json`、`home-tun-failure.uia.json`、截图、`concord.log`、`helper.log`、`state-events.jsonl`。
- [ ] Review gate：是，交互变更需操作者查看失败态界面后再合并。

## PR-04：运行中热切换 TUN

**一句话变更**：内核运行中切换 TUN 时，通过同一内核进程的配置热重载应用开关，等待内核报告 TUN 真正就绪后更新状态，不再要求手动重启。

### 依赖与文件

- [ ] 依赖 PR-03（失败原因与状态事件已可用）。
- [ ] 修改 `src/backend/kernel.rs`：新增 `Core::apply_tun` 及 TUN 应用等待逻辑。
- [ ] 修改 `src/app.rs`：`set_tun` 接入热切换、`pending` 状态、成功/失败/回滚处理。
- [ ] 修改 `src/pages/settings.rs`：切换中的禁用与文案，移除“重启内核后生效”。

### 变更内容

- 用 `Core::apply_tun(settings, profile, enable)` 替换 `restart_required_setting` 的 TUN 路径：
  - 持有 `op_lock`，捕获当前 `SessionToken`；重写 `runtime.yaml` 后调用 `reload_config`，不重启内核进程。
  - 应用前把 `TunRuntime.pending = Some(enable)`；应用中被新操作或会话切换打断时，旧结果因会话 token 不匹配被丢弃。
  - 开启时等待日志 `Tun adapter listening at:` 或 `Start TUN listening error:`，超时时间 5 秒；只在成功行到达后置 `effective = true`，失败行到达走 PR-03 失败态，超时记 `Timeout`。
  - 关闭时等待热重载成功并读回 `GET /configs` 的 `tun.enable == false`；成功后置 `effective = false`，清除旧失败；失败则保持原有效状态并显示原因。
  - 热重载 HTTP 失败立即回滚本次 `pending`，保留原 `effective`，显示失败原因。
- 权限允许时使用热切换：
  - Windows：内核当前由 Helper 托管且 Helper 仍匹配。
  - Linux：内核文件具备 TUN 能力。
- 权限不够时不在当前内核上尝试开启 TUN：
  - 内核为直启且 Helper 可用：交由 PR-05 自动替换为 Helper 会话。
  - Helper/权限缺失：直接记录 PR-03 的失败原因，不重启内核。
- 关闭 TUN 始终允许热应用，即使 Helper 已不可用。
- 选择 `PUT /configs?force=true` 而不是 `PATCH` 的原因：探测确认 `PATCH` 只接受 `tun.enable`、`tun.device`、`tun.auto-route`，无法应用 MTU、路由、DNS 劫持等字段；完整热重载能在同一进程内一次应用全部设置和 TUN 所需 DNS 基线。

### 结果

Helper 已就绪且内核运行中时，切换 TUN 在同一 PID 内完成：开启后网卡出现、`tun.enable` 为真；关闭后网卡消失、`tun.enable` 为假；失败显示原因而非静默无效。

- Helper 托管会话的生命周期边界：停止或更新 Helper 服务会结束托管内核，用户需重新启动内核；本 PR 不实现 Helper 停止后的内核保活或自动重建。

### 验证

- [ ] 单元：`cargo test --locked` 通过。测试覆盖 `TunRuntime` 状态迁移：开启成功、开启失败、开启超时、关闭成功、关闭失败回滚、会话 token 变化丢弃旧结果。
- [ ] 形式化：运行 `verify-kernel-session`，退出 0；若 `run_start`/session 交互有变，先同步模型再跑。
- [ ] Live（一次性 Windows，Helper 已注册且可用）：
  1. 启动内核，TUN 关闭，记录 PID。
  2. 在设置页点击 TUN 开关一次。通过条件：5 秒内 `GET /configs` 为 `tun.enable == true`，`concord.log` 出现 `Tun adapter listening at:`，`Get-NetAdapter` 可见 Wintun/Concord 网卡，内核 PID 不变，未点击手动重启；UIA 截图显示开关与无失败 banner。
  3. 再点击关闭。通过条件：2 秒内 `tun.enable == false`，网卡消失，PID 不变，设置页无失败 banner。
  4. 连续开关 3 次，每次结果一致。失败：任一循环需要手动重启、PID 改变、网卡与状态不一致、或失败无原因。
- [ ] Live（一次性 Windows，Helper 托管内核运行中停止 Helper 服务）：已接受的边界是停止服务会结束托管内核，用户需要重新启动内核，不要求内核保持运行或自动重启。通过条件：服务停止后内核 PID 退出、REST API 不可达、Wintun 网卡消失；失败：服务停止后内核或网卡残留，或停止流程挂起。
- [ ] Live（一次性 Windows，直启内核运行中 Helper 不可用）：保持直启内核运行，点击关闭 TUN 必须成功且 PID 不变；点击开启必须显示 Helper 失败原因且内核保持运行。失败：关闭被 Helper 阻断或内核退出。
- [ ] Perf：探针为从 UIA 点击开关到 `[TUN]` 日志与网卡同时就绪的时间；基数为 `baseline.tun_ready_ms`；失败阈值：开启超过 `max(2 s, baseline.tun_ready_ms + 1 s)`，关闭超过 `2 s`，或任一循环导致内核 PID 变化。
- [ ] Proof：`timings.json`、`pid-timeline.json`、`api-configs.json`、`adapters.json`、`routes.json`、`concord.log`、前后 UIA/截图。
- [ ] Review gate：是，交互变更需操作者确认热切换与失败回滚表现。

## PR-05：Helper 授权后自动切换会话

**一句话变更**：内核运行中但当前会话没有 TUN 权限时，完成 Helper 授权后自动用 Helper 重建内核会话并启用 TUN，用户不需要再点一次“重启内核”。

### 依赖与文件

- [ ] 依赖 PR-02（启动策略）与 PR-04（热切换与状态模型）。
- [ ] 修改 `src/app.rs`：`set_tun`、`install_helper`、`HelperResult` 处理。
- [ ] 修改 `src/backend/kernel.rs`：启动策略支持按当前期望 TUN 状态重新规划会话。
- [ ] 修改 `src/backend/helper.rs`：仅在需要时细化授权失败信息。
- [ ] 修改 `src/pages/settings.rs`：替换“重启内核后生效”提示为自动切换说明；失败时展示原因。

### 变更内容

- 用户在运行中切换 TUN 到开启：
  - 若内核为 Helper 托管：走 PR-04 热切换。
  - 若内核为直启且 Helper 当前可用：设置 `tun_pending`，自动调用 `core.start(带 TUN 的设置, 当前配置)`，让 PR-02 的 `plan_launch` 选择 Helper；旧会话按现有 session token 失效，新会话启动后由 PR-03/04 确认 TUN 状态。整个过程不需要用户点击重启。
  - 若 Helper 缺失或过旧：发起既有 `install_helper(true, cx)` 授权/更新流程。成功后的 `HelperResult` 若发现内核运行且 `settings.tun == true`，自动执行上面的会话重建；内核未运行时只保存设置。
  - 授权取消或失败：保留用户保存的 TUN 偏好，记录 PR-03 失败原因，内核保持当前直启会话运行，不退出、不重启。
- 删除 `HelperResult` 与 `install_helper` 中“重启内核后生效”的 TUN 文案。
- 自动重建使用现有 `Core::start` 的会话隔离与 `op_lock` 序列化，确保旧会话的 watchdog/结果不会清除新会话的 API 客户端或 PID。

### 结果

直启内核运行中，Helper 从未安装变为可用后，点一次 TUN 开关（或完成一次 Helper 安装授权）就自动切换到 Helper 会话并启用 TUN；失败时内核继续运行并显示原因。

### 验证

- [ ] 单元：`cargo test --locked` 通过。覆盖：直启 + Helper 可用 + TUN 开启 → 自动重建；Helper 缺失/过旧 → 触发授权且不提前宣告生效；`HelperResult` 成功且内核运行/TUN 期望开启 → 重建一次；内核未运行 → 不重建；授权失败 → 内核不变且记录原因。
- [ ] 形式化：运行 `verify-kernel-session`，退出 0；若新增的自动重建改变了 session 转换，先更新模型并保留反例回归说明。
- [ ] Live（一次性 Windows，自动升级）：
  1. 确保无 Helper 服务，启动应用和内核（直启），TUN 关闭，记录旧 PID 和 Helper 状态。
  2. 在一次性环境提升权限，按安装包布局注册 `MyHomoHelperService` 指向暂存 Helper，不重启应用。
  3. 在设置页点击 TUN 开关一次。通过条件：10 秒内应用探测到 Helper，旧内核 PID 退出，新内核由 Helper 托管运行，`GET /configs` 为 `tun.enable == true`，Wintun 网卡出现，未点击“重启内核”按钮；`helper.log` 有新会话启动记录。失败：仍需第二次点击、旧 PID 残留、旧 watchdog 清掉新会话状态、或 TUN 未生效。
- [ ] Live（一次性 Windows，授权失败路径）：无 Helper 时内核运行中点击 TUN 开启；若弹出 UAC 则取消。通过条件：内核 PID 不变且继续运行，设置页/首页显示授权失败原因，未把内核标记为失败。失败：内核退出或被重启成失败状态。
- [ ] Live（一次性 Windows，完整验收矩阵）：连续执行 PR-02 缺/坏 Helper 启动、PR-03 失败 banner、PR-04 热开关、PR-05 自动升级四个场景，全部通过。失败：任一场景需要手动重启、内核被 Helper 阻断、或失败原因不可见。
- [ ] Perf：探针为从点击开关（Helper 已可用的自动升级场景）到新会话 TUN 就绪的时间；基数为 `baseline.cold_start_direct_ms + baseline.tun_ready_ms`；失败阈值：超过基线 `+ 3 s`，或出现一次额外点击/手动重启。
- [ ] Proof：`pid-timeline.json`、`helper-state.json`、`api-configs.json`、`adapters.json`、`concord.log`、`helper.log`、前后 UIA/截图、总体验收矩阵报告。
- [ ] Review gate：是，涉及自动重建内核会话和 UI 文案变化。

## 明确未证明与边界

- Linux 的真实 TUN 与 UI 路径没有自动化环境，本计划只保证 `cargo test --locked` 与静态/编译覆盖；Linux 实机 TUN 未验证。
- 有 Helper 权限时内核侧真实 TUN 创建失败（如网卡/路由冲突）难以在一次性环境稳定诱发；该分支用真实内核日志样本做单元测试，实机验证覆盖 Helper 缺失/损坏与授权失败路径。
- Helper 在会话中途被杀死导致 Helper 托管的 Core 一并退出，沿用现有崩溃报告，不做自动直启恢复；本计划覆盖“启动时缺失/损坏 Helper 不阻断内核”，不改变运行中 Helper 死亡的处理。
- Helper 安装的 UAC 交互流程只在一次性环境手动/脚本可执行时验证；自动化主路径通过提升权限脚本直接注册服务来验证自动会话切换，不把 UAC 对话框本身算作已自动验证。
