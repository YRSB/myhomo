# myhomo

基于 GPUI 与 gpui-kit-material 0.7 的 Concord 桌面控制台，内核内嵌。

## 功能

- 内核内嵌：编译时通过 `include_bytes!` 嵌入官方 Concord v0.1.0+3（Windows x86_64）。首次启动释放到数据目录 `bin/concord.exe`，启动前执行 `concord -t` 预检；Helper 服务未就绪时作为本地子进程运行，已就绪时改为经由 Helper 启动；始终通过 external-controller REST API 控制。
- TUN 与 Helper 服务：应用始终以普通权限运行。首次开启 TUN 或点击“安装并授权 Helper”时仅弹出一次 UAC，将 Helper 安装为 Windows 服务；GUI 不重启。Helper 安装到 `C:\Program Files\MyHomo\myhomo-helper.exe`，以 LocalSystem 运行，通过命名管道（校验调用方 SID 等于安装时记录的 owner SID）托管 Concord 内核与 TUN；内核随所有者 GUI 进程退出或崩溃而停止，并由 Job Object 兜底。TUN 配置会自动补齐 `auto-route`、`auto-detect-interface`、`dns-hijack: any:53` 与 `fake-ip` DNS 基线，并经过 Concord 预检后才会启动内核。
- 窗口：通过 gpui-kit-material `title_bar_window_options` 隐藏系统标题栏，自绘标题栏（应用名与最小化/最大化/关闭；支持拖动、双击最大化、贴边缩放）。内容位于窗口内的圆角面板中，排版沿用 Material 3 Expressive（参考同库作者的桌面客户端 gdirect）：导航栏、大标题、色调状态卡、分段列表与描边表格。导航栏顶部有菜单按钮：窗口足够宽时展开/收起为带文字的侧栏并记住选择；较窄时展开为浮在内容上的临时侧栏（点遮罩、按 Esc 或选定页面后关闭）。其下的内核按钮停止时显示播放图标、运行时显示停止图标，悬停提示「启动内核」/「停止内核」。提示条数秒后自动消失。窗口较窄时表格自动收起次要列、设置页变为单栏。
- 首页与代理组：首页显示内核状态卡（运行状态、当前订阅、实时上下行速率，可直接切换出站模式“规则/全局/直连”）与“运行概况”分段列表（代理组与节点数、规则数、活动连接数、当前订阅，点击各行进入对应页面）。导航栏的“代理组”页按订阅顺序列出代理组卡片：组头含类型图标与标签（手动选择、自动测速、智能选择、故障转移、负载均衡等）、当前线路或首选摘要、定位到当前节点、按组测速与折叠按钮；节点行显示协议、延迟条（按快慢着色）与单独测速按钮（闪电），点击行即切换该组当前节点。支持按组名或节点名搜索（附无匹配空态）；“选项”菜单可切换排序（默认顺序、按延迟、按名称）与“隐藏超时代理”（当前节点、无法测速的内置节点及整组都会超时的情形不会被隐藏）；手动选择组点击即选中，URLTest/Smart/Fallback 等可固定首选的组点击节点会设为首选、再点一次取消固定，不可选中的组（如负载均衡）点击时提示“当前代理组无法选中”。测速可单节点、按组或“全部测速”（按当前搜索过滤出的组排队逐组进行），请求内核 `/proxies/{节点}/delay`（默认 `https://www.gstatic.com/generate_204`，5 秒超时，超时或失败记为 0）；测速期间按钮与对应节点行显示加载态，单组测速用 8 个工作线程并行探测组内节点。
- 订阅：支持远程订阅链接与本地 YAML 配置文件。远程订阅在对话框中粘贴链接导入（回车提交，失败原因显示在对话框内）；本地配置在对话框中输入路径或点「浏览」用系统文件对话框选择，复制到数据目录后导入并自动选中。列表区分「远程」「本地」标签，显示节点与提供者数量，支持切换、远程更新、删除（带确认对话框）；导入的配置自动融合进生成的运行配置，切换或保存编辑后会触发热重载。每个配置都可查看与编辑：只读代码视图带行号，点「编辑」进入多行 YAML 编辑器，保存前用内嵌内核预检，失败时保留编辑内容并显示原因，成功后写回并在使用中且内核运行时热重载。订阅页底部的「配置与提供者」提供两个入口：「配置提供者」列出当前内核加载的 proxy-providers（来源、节点数、更新时间）与 rule-providers（行为、格式、条数、更新时间），可逐项「更新」让内核重新拉取远程资源或重读本地文件；「运行时配置」只读查看 myhomo 生成的 `runtime.yaml`。
- 规则：只列当前生效的分流规则（规则集等 provider 统一在「订阅 → 配置提供者」查看和更新）。规则以分段列表呈现：左侧序号（圆形底），主行是规则（`类型,内容`，如 `DOMAIN-SUFFIX,example.com`），副行是出站策略与命中次数；行本身不可点，只有行尾的开关调用 `/rules/disable` 临时停用/恢复该规则（重载配置后恢复）。支持关键词搜索与刷新，规则较多时只画前 200 条。
- 连接：轮询 `/connections`，汇总下载/上传总量与实时速率，可逐条或全部关闭；导航栏连接图标显示活动连接数。连接以分段列表呈现：左侧图标（DNS 查询为绿色，其余为蓝色），主行是目标（`主机:端口`，附 TCP/UDP 标签），副行是进程（或地址）、命中的规则与出站链条，右侧为两行上下行流量和关闭按钮。
- 日志：websocket `/logs` 实时流，每行带到达时间，按全部/信息/警告/错误过滤，自动滚动到最新（可关闭），保留最近 600 条。
- 设置：索引分「代理」（内核、系统设置，两张卡片连成一组分段列表）与「通用」（外观、关于），各组带小标题，每项副标题是功能说明而非实时状态。内核页含启停与重启、混合端口与控制器端口（各占一行分段列表，行尾为输入框，保存后重启内核生效）、允许局域网、启动应用时自动启动内核；系统设置页含系统代理（当前用户 Windows 代理设置）、TUN 模式与 Helper 服务（未安装时「安装并授权」；已就绪时显示「已就绪」与「卸载」，卸载前弹出确认对话框，会关闭 TUN 并停止 Helper 托管的内核）；外观页的深浅色可选「跟随系统」/「浅色」/「深色」（跟随系统时随 Windows 应用模式切换），强调色以下拉菜单列出全部 20 套 Material 3 预设配色，按强调色色系（中性、棕色、暖色、绿色、青色、蓝色、紫色）分组并带色点，切换即时生效并保存。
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
- Helper 服务一旦就绪，内核一律经由 Helper 启动，而 Helper 使用安装时记录的数据目录（通常就是安装者当时的 `%APPDATA%\myhomo`）：应用若以别的数据目录启动，「启动内核」仍会让 Helper 用其自身数据目录的 `runtime.yaml` 与端口拉起内核。
- 卸载 Helper：在「设置 → 系统设置 → Helper 服务」点「卸载」并确认（会再弹一次 UAC）；或以管理员终端执行 `<应用路径>\myhomo.exe --uninstall-helper`（停止并删除服务与安装目录文件），或手工执行 `sc stop MyHomoHelperService`、`sc delete MyHomoHelperService` 并删除 `C:\Program Files\MyHomo`。
