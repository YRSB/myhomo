# 架构与注意事项

## 内核与旁路文件

官方 Concord（Windows x86_64）由安装包直接放在应用目录的 `bin/concord-<指纹>.exe`，`build.rs` 计算内核指纹、文件大小与版本号。正式构建不内嵌内核，也不会在运行时复制或释放任何可执行文件；启动前校验旁路内核大小并执行 `concord -t` 预检。调试构建缺少旁路内核时仍可回退使用内嵌内核（写入数据目录 `bin/`，方便本地 `cargo run`）。Helper 服务未就绪或与当前构建不匹配时作为本地子进程运行，已就绪且构建身份一致时改为经由 Helper 启动；始终通过 external-controller REST API 控制。

## TUN 与 Helper 服务

应用始终以普通权限运行。安装包直接把 `myhomo.exe`、独立的小型 Helper 程序（按 Helper 构建身份命名的 `myhomo-helper-<内核指纹前12位>-<Helper构建哈希前12位>.exe`）与 `bin/concord-<指纹>.exe` 安装到 `C:\Program Files\myhomo`；首次开启 TUN 或点击“安装并授权 Helper”时仅弹出一次 UAC，只注册按需启动的 Windows 服务并校验它能运行，GUI 不重启。Helper 构建身份只由 Helper 源码与内置内核指纹决定，与应用版本无关；安装器升级时会以管理员身份静默同步已有服务注册并清理旧旁路文件，因此后续应用更新启动时不请求 UAC，原 TUN 配置开箱即用。

服务启动类型为手动（按需），不随系统开机常驻：只有应用要经由 Helper 启动内核时才拉起服务，停止内核、退出应用或空闲超时后服务随之停止；同时为该服务设置最小权限 DACL，仅允许安装者账户启动/停止/查询，配置修改与删除仍限管理员。Helper 以 LocalSystem 运行，通过命名管道（校验调用方 SID 等于安装时记录的 owner SID）托管 Concord 内核与 TUN，内核随所有者 GUI 进程退出或崩溃而停止，并由 Job Object 兜底。

Helper 会报告自身的构建标识：应用升级后若服务仍指向旧构建，安装器会在升级阶段静默重建服务注册并清理旧版 Helper 与内核文件；应用启动时发现服务不匹配不会自动请求 UAC，非 TUN 模式回退本地内核，TUN 模式提示到设置页手动更新（设置页显示「需更新」与「更新」按钮）。TUN 配置会自动补齐 `auto-route`、`auto-detect-interface`、`dns-hijack: any:53` 与 `fake-ip` DNS 基线，并经过 Concord 预检后才会启动内核。

Helper 服务注册为 Windows 服务 `MyHomoHelperService`（LocalSystem，手动启动/按需启动），仅在应用需要托管内核与 TUN 时短暂运行；停止内核、GUI 退出或崩溃、或空闲 15 秒后服务自动停止。安装包中的内核由安装器提供，应用运行时只校验并执行已有旁路文件。首次安装取消授权会恢复 TUN 关闭状态并继续以普通权限运行。

## 升级行为

安装新版 myhomo 后会安装新的指纹内核与按构建身份命名的 Helper 文件。纯应用更新不改变 Helper 构建身份，已安装的 Helper 服务无需变更；内核或 Helper 源码更新时，安装器在升级阶段静默重建服务注册并清理旧版 Helper/内核文件，无需额外 UAC。应用启动时不自动请求 UAC 更新 Helper：服务与当前构建不匹配时，非 TUN 模式回退本地新内核启动，TUN 模式提示到「设置 → 系统设置」手动更新 Helper。

## 退出清理

内核由 Helper 以 Job Object（`KILL_ON_JOB_CLOSE`）托管，并监控所有者 GUI 进程，GUI 正常退出或崩溃后停止内核与按需 Helper 服务；未使用 Helper 时内核直接放入当前进程的 Job Object。正常退出（含托盘菜单「退出」）时会移除托盘图标、停止内核，如果本应用开启过系统代理会将其关闭。

## 数据目录

Windows：`%APPDATA%\myhomo`；Linux：`$XDG_CONFIG_HOME/myhomo`（未设置时 `~/.config/myhomo`）。

| 文件 | 说明 |
| --- | --- |
| `settings.json` | 应用设置 |
| `profiles.json` | 订阅元数据 |
| `profiles/*.yaml` | 订阅原文缓存 |
| `runtime.yaml` | 每次由应用生成的 Concord 运行配置（勿手改） |
| `config.yaml` | Concord 运行时在数据目录中维护的配置副本 |
| `bin/concord-<指纹>[.exe]` | 仅调试构建在缺少安装旁路内核时，从内嵌回退释放的内核；正式安装包使用应用目录下的旁路内核（Windows 带 `.exe` 后缀） |
| `concord.log` / `cache.db` | 内核日志与缓存 |

没有订阅时运行配置回退为 `MATCH,DIRECT`，仅开启本地混合端口，方便先验证连通性。

## 系统集成

- 系统代理仅修改 `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride` 并通知 WinINet 刷新；退出应用时若由本应用开启则自动关闭。
- 开机自启动仅写入当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `myhomo` 值（路径加 `--silent` 参数），不注册系统服务也不触发 UAC；应用启动时若已开启会按当前可执行文件路径刷新该值。全局快捷键通过 Windows `RegisterHotKey` 注册，若组合键已被其他程序占用则不会生效，退出应用时自动注销。
- 应用内检查更新只请求本仓库 GitHub Releases 的清单/API，校验发布地址属于 `https://github.com/YRSB/myhomo/releases` 后才允许打开；当前版本只提供检查与打开发布页，不会自动下载或运行安装包。

## 注意事项

- 备份文件为 JSON（含设置、订阅元数据与配置文件原文），可能包含订阅链接、节点信息与控制密钥，请妥善保管；恢复备份不会删除备份之外多出的本地配置文件，但会以备份中的订阅列表为准。
- 订阅需为 Concord 可加载的 YAML（含 `proxies` 或 `proxy-providers`）；订阅列表里的节点数量取自 `proxies` 字段。
- 随包内核仅包含 Concord，不包含其他内核实现；界面标题和关于信息均指向 Concord。
- Helper 服务就绪且其构建身份与当前内核及 Helper 源码一致时，内核经由 Helper 启动，而 Helper 使用安装时记录的数据目录（通常就是安装者当时的 `%APPDATA%\myhomo`）：应用若以别的数据目录启动，「启动内核」仍会让 Helper 用其自身数据目录的 `runtime.yaml` 与端口拉起内核。
- 卸载 Helper：在「设置 → 系统设置 → Helper 服务」点「卸载」并确认（会再弹一次 UAC），仅停止并移除 Helper 服务注册，安装包安装的 Helper 与内核旁路文件仍由安装器/卸载器管理；卸载 myhomo 时会自动删除这些文件。也可以管理员终端执行 `<应用路径>\myhomo.exe --uninstall-helper`，或手工执行 `sc stop MyHomoHelperService`、`sc delete MyHomoHelperService`。通过安装包卸载时会自动执行该清理。
