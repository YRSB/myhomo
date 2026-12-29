# 模块边界归位实施计划（方案一）

## 目标

按方案一落地边界归位与去重，零行为变化。`Myhomo` 仍是单一应用实体，页面仍是 `impl Myhomo`，界面与持久化格式不变。每一步单独提交，并用 `/skill:verify-myhomo` 在 Windows Sandbox 里验证对应用户路径。

## 行为契约

改动结构前固定以下契约，整个重构期间断言不变：

1. `cargo test --locked` 全绿。基线：myhomo 119 个测试通过，myhomo-helper 6 个测试通过。
2. 特性测试断言：
   - `config`：字节与速率格式化文本（`split_bytes`、`format_speed`、`split_speed`、`format_amount`）、`ago_text` 时间分桶、`expire_date_text` 本地日期、`runtime_config` 保留 `proxy-groups` 声明顺序、DNS 覆写与运行配置生成。
   - `geo`：下载请求使用 `settings.user_agent`，空值回退 `clash.meta`；原子替换与 HTTP 错误保留旧文件。
   - `usage`：日期换算、时段汇总、CSV 导出。
   - `kernel`：启动计划、Helper 回退、TUN 状态迁移与日志解析。
   - `logs`/`connections`：搜索、排除、高亮区间、连接排序。
   - `api`：规则计数展开、进程内存采样、内核响应解析。
3. UI 契约由每步的 verify-myhomo run 证明，证据保存在 `target-aux/verify-runs/`，不删除。

## 步骤

1. 契约：补测试并跑基线 verify-myhomo（首页、流量页、设置关于 pane）。
2. 时间与格式化：新建 `domain/time.rs`、`domain/format.rs`，合并两份 `days_from_civil`、平台取时与 `bytes_text`，删除 `config` 对 `usage::civil_from_days` 的借用。验证首页、流量页、设置页。
3. 网络边界：新建 `backend/net.rs` 收敛 HTTP 客户端构造与 `DownloadPrefs`，geo 与 profile 下载只接收 `DownloadPrefs`，打破 `config<->geo` 循环。验证设置页 Geo 数据与检查更新。
4. 业务归位：移 `QueryMatcher` 等查询代码到 `domain/query.rs`，移 `effective_rule_count` 到 `domain/rules.rs`，移 `process_memory_bytes` 到 `backend/sysinfo.rs`；从 `config` 拆出 `runtime_config` 与 `profile`；`app::load_group_order` 改用 `runtime_config`。验证日志、连接、规则、订阅页。
5. 平台工具：合并 Job Object、`wide`、`window_hwnd` 到 `backend/win_util.rs` 与 `backend/window.rs`。验证设置页系统集成与启动窗口 pane。helper 服务端运行时（命名管道服务与内核托管）移入只由 `myhomo-helper` 编译的 `backend/helper_service.rs`；GUI 仍保留自提权使用的 `--install-helper`/`--sync-helper-service`/`--uninstall-helper` 客户端与安装 CLI，`--helper-service` 只由 helper 二进制处理。
6. 事件与 TUN：`CoreEvent` 只保留内核事件，其余任务结果改走独立类型；合并 `set_tun`/`retry_tun` 判定与 `refresh_*` 模板。验证设置、备份与导出路径。
7. 反向依赖与可见性：`THEMES` 移入 `ui`；`ConnRowsCache`、`LogFilter`、`UsageBarFocus` 等归位，`app` 不再引用 `pages` 内部类型；按页面引用收窄 `Myhomo` 字段可见性。全页面冒烟。

每步顺序：改结构，迁移全部调用方并删旧入口；`cargo test --locked`；verify-myhomo launch、drive、capture、seal、stop；提交。
