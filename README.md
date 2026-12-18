# MyHomo

基于 GPUI 与 gpui-kit-material 0.7 的 mihomo 桌面控制台，类似 flclash / clash-verge，内核内嵌。

## 功能

- 内核内嵌：编译时通过 `include_bytes!` 嵌入 mihomo v1.19.32（windows amd64，with_gvisor），首次启动释放到数据目录 `bin/mihomo.exe` 后作为本地子进程运行，通过本机 external-controller REST API 控制。
- 自绘标题栏：通过 gpui-kit-material `title_bar_window_options` 隐藏系统标题栏，使用 `TitleBar` 绘制应用标题、内核状态、主题与深浅色按钮及最小化/最大化/关闭按钮；支持拖动、双击最大化、贴边缩放。
- 代理：模式切换（规则/全局/直连）、代理组与节点展示、手动选节点、节点/组延迟测试（gstatic 204，5 秒超时）。
- 订阅：订阅链接导入、更新、切换、删除（带确认对话框）；自动融合进生成的运行配置。
- 规则：规则总数与关键词搜索。
- 连接：轮询 `/connections`，关闭单条或全部连接。
- 日志：websocket `/logs` 实时流，按全部/信息/警告/错误过滤，保留最近 500 条。
- 设置：混合端口、控制器端口（保存后重启内核生效）、允许局域网、TUN 模式（需要管理员权限）、系统代理（当前用户 Windows 代理设置）、启动应用时自动启动内核、深色模式、6 套主题配色。
- 退出清理：正常退出和强制结束都会终止内核（Windows Job Object KILL_ON_JOB_CLOSE）；正常退出时，如果本应用开启过系统代理会将其关闭。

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
| `config.yaml` | 每次由应用生成的 mihomo 运行配置（勿手改） |
| `bin/mihomo.exe` | 从内嵌二进制释放的内核 |
| `mihomo.log` / `cache.db` | 内核日志与缓存 |

没有订阅时运行配置回退为 `MATCH,DIRECT`，仅开启本地混合端口，方便先验证连通性。

## 注意

- TUN 模式需要管理员权限，否则内核启动会报错并在界面提示。
- 系统代理仅修改 `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride` 并通知 WinINet 刷新；退出应用时若由本应用开启则自动关闭。
- 订阅需为标准 Clash / mihomo YAML（含 `proxies` 或 `proxy-providers`）；订阅列表里的节点数量取自 `proxies` 字段。
