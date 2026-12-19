# myhomo

基于 GPUI 与 gpui-kit-material 0.7 的 Concord 桌面控制台，内核内嵌。

## 功能

- 内核内嵌：编译时通过 `include_bytes!` 嵌入官方 Concord v0.1.0+3（Windows x86_64）。首次启动释放到数据目录 `bin/concord.exe`，启动前执行 `concord -t` 预检，随后作为本地子进程运行，通过 external-controller REST API 控制。
- TUN 与 Helper 服务：应用始终以普通权限运行。首次开启 TUN 或点击“安装并授权 Helper”时仅弹出一次 UAC，将 Helper 安装为 Windows 服务；GUI 不重启。Helper 安装到 `C:\Program Files\MyHomo\myhomo-helper.exe`，以 LocalSystem 运行，通过命名管道（校验调用方 SID 等于安装时记录的 owner SID）托管 Concord 内核与 TUN；内核随所有者 GUI 进程退出或崩溃而停止，并由 Job Object 兜底。TUN 配置会自动补齐 `auto-route`、`auto-detect-interface`、`dns-hijack: any:53` 与 `fake-ip` DNS 基线，并经过 Concord 预检后才会启动内核。
- 窗口：通过 gpui-kit-material `title_bar_window_options` 隐藏系统标题栏，自绘标题栏（应用名与最小化/最大化/关闭；支持拖动、双击最大化、贴边缩放）。内容位于窗口内的圆角面板中，排版沿用 Material 3 Expressive（参考同库作者的桌面客户端 gdirect）：图标导航栏、大标题、色调状态卡与描边表格；导航栏顶部的电源按钮可在任意页面启停内核，窗口较窄时表格自动收起次要列、设置页变为单栏。
- 代理：状态卡显示内核状态、当前订阅与实时上下行速率，可直接切换出站模式（规则/全局/直连）；代理组按订阅中的顺序排列，可折叠、可按名称搜索节点；手动选节点、按组测速（gstatic 204，5 秒超时），延迟条按快慢着色。
- 订阅：在对话框中粘贴链接导入（回车提交，失败原因显示在对话框内），列表中切换、更新、删除（带确认对话框）；订阅自动融合进生成的运行配置，切换订阅会触发热重载。
- 规则：按序号、类型、内容、策略列出，含总数统计与关键词搜索。
- 连接：轮询 `/connections`，汇总下载/上传总量与实时速率，可逐条或全部关闭；导航栏图标显示活动连接数。
- 日志：websocket `/logs` 实时流，每行带到达时间，按全部/信息/警告/错误过滤，自动滚动到最新（可关闭），保留最近 600 条。
- 设置：分为「内核」「系统设置」「外观」「关于」四类。内核页含启停与重启、混合端口与控制器端口（保存后重启内核生效）、允许局域网、启动应用时自动启动内核；系统设置页含系统代理（当前用户 Windows 代理设置）、TUN 模式与 Helper 服务状态及安装授权；外观页含深浅色与 6 套主题配色，切换即时生效。
- 退出清理：内核由 Helper 以 Job Object（`KILL_ON_JOB_CLOSE`）托管，并监控所有者 GUI 进程，GUI 正常退出或崩溃后停止内核；未使用 Helper 时内核直接放入当前进程的 Job Object。正常退出时，如果本应用开启过系统代理会将其关闭。

## 运行

要求 Rust 1.100+（edition 2024）。仅提供 Windows x64 内嵌内核。Windows 下以 GUI 子系统构建，启动时不显示控制台窗口。

```bash
cargo run --release
```

调试构建：

```bash
cargo build
./target/debug/myhomo.exe
```

## 数据目录

`%APPDATA%\myhomo`

| 文件 | 说明 |
| --- | --- |
| `settings.json` | 应用设置 |
| `profiles.json` | 订阅元数据 |
| `profiles/*.yaml` | 订阅原文缓存 |
| `runtime.yaml` | 每次由应用生成的 Concord 运行配置（勿手改） |
| `config.yaml` | Concord 运行时在数据目录中维护的配置副本 |
| `bin/concord.exe` | 从内嵌二进制释放的 Concord 内核 |
| `concord.log` / `cache.db` | 内核日志与缓存 |

没有订阅时运行配置回退为 `MATCH,DIRECT`，仅开启本地混合端口，方便先验证连通性。

## 注意

- TUN 模式与 Helper 服务：首次安装或启用 TUN 时会弹出 UAC 授权窗口，仅用于安装 Helper 服务；取消授权会恢复 TUN 关闭状态并继续以普通权限运行。
- 首次授权后会安装并启动常驻 Windows 服务 `MyHomoHelperService`（LocalSystem，自动启动），仅用于以 SYSTEM 权限托管内核/TUN；GUI 退出或崩溃后 Helper 会停止内核。
- 系统代理仅修改 `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride` 并通知 WinINet 刷新；退出应用时若由本应用开启则自动关闭。
- 订阅需为 Concord 可加载的 YAML（含 `proxies` 或 `proxy-providers`）；订阅列表里的节点数量取自 `proxies` 字段。
- 内嵌内核仅包含 Concord，不包含其他内核实现；界面标题和关于信息均指向 Concord。
- 卸载 Helper：以管理员终端执行 `<应用路径>\myhomo.exe --uninstall-helper`（停止并删除服务与安装目录文件），或手工执行 `sc stop MyHomoHelperService`、`sc delete MyHomoHelperService` 并删除 `C:\Program Files\MyHomo`。
