# myhomo

基于 GPUI 与 gpui-kit-material 0.7 的 Concord 桌面控制台，内核由安装包随应用提供。

## 功能

- 内核与旁路文件：官方 Concord（Windows x86_64）由安装包直接放在应用目录的 `bin/concord-<指纹>.exe`，`build.rs` 计算内核指纹、文件大小与版本号。正式构建不再内嵌内核，也不会在运行时复制或释放任何可执行文件；启动前校验旁路内核大小并执行 `concord -t` 预检。调试构建缺少旁路内核时仍可回退使用内嵌内核（写入数据目录 `bin/`，方便本地 `cargo run`）。Helper 服务未就绪或与当前构建不匹配时作为本地子进程运行，已就绪且构建身份一致时改为经由 Helper 启动；始终通过 external-controller REST API 控制。
- TUN 与 Helper 服务：应用始终以普通权限运行。安装包直接把 `myhomo.exe`、独立的小型 Helper 程序（按 Helper 构建身份命名的 `myhomo-helper-<内核指纹前12位>-<Helper构建哈希前12位>.exe`）与 `bin/concord-<指纹>.exe` 安装到 `C:\Program Files\myhomo`；首次开启 TUN 或点击“安装并授权 Helper”时仅弹出一次 UAC，只注册按需启动的 Windows 服务并校验它能运行，GUI 不重启。Helper 构建身份只由 Helper 源码与内置内核指纹决定，与应用版本无关；安装器升级时会以管理员身份静默同步已有服务注册并清理旧旁路文件，因此后续应用更新启动时不再请求 UAC，原 TUN 配置开箱即用。服务启动类型为手动（按需），不随系统开机常驻：只有应用要经由 Helper 启动内核时才拉起服务，停止内核、退出应用或空闲超时后服务随之停止；同时为该服务设置最小权限 DACL，仅允许安装者账户启动/停止/查询，配置修改与删除仍限管理员。Helper 以 LocalSystem 运行，通过命名管道（校验调用方 SID 等于安装时记录的 owner SID）托管 Concord 内核与 TUN，内核随所有者 GUI 进程退出或崩溃而停止，并由 Job Object 兜底。Helper 会报告自身的构建标识：应用升级后若服务仍指向旧构建，安装器会在升级阶段静默重建服务注册并清理旧版 Helper 与内核文件；应用启动时发现服务不匹配不会自动请求 UAC，非 TUN 模式回退本地内核，TUN 模式提示到设置页手动更新（设置页显示「需更新」与「更新」按钮）。TUN 配置会自动补齐 `auto-route`、`auto-detect-interface`、`dns-hijack: any:53` 与 `fake-ip` DNS 基线，并经过 Concord 预检后才会启动内核。
- 窗口：通过 gpui-kit-material `title_bar_window_options` 隐藏系统标题栏，自绘标题栏（应用名与最小化/最大化/关闭；支持拖动、双击最大化、贴边缩放）。内容位于窗口内的圆角面板中，排版沿用 Material 3 Expressive（参考同库作者的桌面客户端 gdirect）：导航栏、大标题、色调状态卡、分段列表与描边表格。导航栏顶部有菜单按钮：窗口足够宽时展开/收起为带文字的侧栏并记住选择；较窄时展开为浮在内容上的临时侧栏（点遮罩、按 Esc 或选定页面后关闭）。其下的内核按钮停止时显示播放图标、运行时显示停止图标，悬停提示「启动内核」/「停止内核」。提示条数秒后自动消失。窗口位置、大小与最大化状态在移动/缩放及关闭时保存，下次启动恢复（若保存的位置已不在任何显示器可见范围内，会收回到最近的显示器中）。触屏与手写笔可拖动页面滚动（点按等同鼠标单击，松手带惯性，列表、表格与代理组标签条都支持）。应用内文本输入框的右键菜单使用应用内 Material 菜单（剪切、复制、粘贴、全选，按可用状态禁用，弹出菜单时保留已选中文本的高亮），不再弹出系统菜单。关闭按钮与 Alt+F4 默认把窗口隐藏到系统托盘而不是退出（可在设置页关闭「关闭按钮最小化到托盘」，改为直接退出应用），最小化则保持普通最小化到任务栏；托盘菜单「退出」才会真正退出：托盘图标（悬停提示 myhomo）左键点击恢复并激活主窗口（普通最小化的窗口也可恢复），右键菜单提供「显示主窗口」与「退出」；「退出」会移除托盘图标并执行退出清理。窗口较窄时表格自动收起次要列、设置页变为单栏。
- 首页与代理组：首页显示内核状态卡（运行状态、当前订阅、实时上下行速率，可直接切换出站模式“规则/全局/直连”）与“运行概况”分段列表（代理组与节点数、规则数、活动连接数、当前订阅，点击各行进入对应页面）。导航栏的“代理组”页按订阅顺序排列代理组（参考 FlClash 的列表布局）：每组默认折叠为一张圆角组头条，点击后向下展开（卡片带描边和浅色底，组头与网格之间有分隔线）：组头含类型图标与标签（手动选择、自动测速、智能选择、故障转移、负载均衡等）、当前线路或首选摘要与对应延迟（按快慢着色）、定位到当前节点、按组测速（闪电）与折叠按钮；展开后卡片在同一框体内向下铺开节点网格（上下留白一致），并随窗口宽度自动重排为紧凑卡片（每张卡片显示节点名（最多两行），右上角为勾选（使用中）或图钉（首选）图标，底部显示协议或组类型（英文短名 Auto/Select/Smart/Fallback/LoadBalance/Relay）、按快慢着色的延迟以及单独测速按钮（闪电；组类型卡片也可直接测速），点击卡片即切换该组当前节点）；折叠后只剩组头条。“选项 → 显示形式”可在“列表”与“分页”两种布局间切换（保存在设置中，默认列表）：分页布局参考 FlClash 的标签页视图，顶部是单行横向排列、可左右滚动的分组标签（鼠标滚轮在标签上滚动即横向移动，左右两侧带向左/向右滚动箭头按钮可用左键点击翻动，选中项以主色高亮），右侧是定位当前节点与测试当前组的图标按钮，下方只显示所选组的节点卡片网格，切换标签后回到网格顶部。支持按组名或节点名搜索（附无匹配空态）；“选项”菜单可切换排序（默认顺序、按延迟、按名称）与筛选：“隐藏超时代理”（当前节点、无法测速的内置节点及整组都会超时的情形不会被隐藏）和“显示隐藏代理组”（默认隐藏配置里标记为 `hidden: true` 的代理组，开启后列表与分页两种形式都会显示它们；内核的 `GLOBAL` 全局选择组常驻显示，不受 hidden 与开关影响）；手动选择组点击即选中，URLTest/Smart/Fallback 等可固定首选的组点击节点会设为首选、再点一次取消固定，不可选中的组（如负载均衡）点击时提示“当前代理组无法选中”。测速可单节点、按组或“全部测速”（按当前搜索过滤出的组排队逐组进行，同一叶子节点在一轮全部测速中只测一次，多个组共享同一节点时不会重复测速），请求内核 `/proxies/{节点}/delay`（测速链接与延迟超时可在设置页修改，默认 `https://www.gstatic.com/generate_204`、5 秒超时，超时或失败记为 0）；测速期间按钮与对应节点卡片显示加载态，单组测速用 8 个工作线程并行探测组内节点。界面约每 3 秒读取一次内核 `/proxies`，因此配置中按 `interval` 定时测速的代理组由内核自动刷新后，延迟数值与当前节点也会同步更新。
- 订阅：支持远程订阅链接与本地 YAML 配置文件。远程订阅在对话框中粘贴链接导入（回车提交，失败原因显示在对话框内）；本地配置在对话框中输入路径或点「浏览」用系统文件对话框选择，复制到数据目录后导入并自动选中。列表区分「远程」「本地」标签，显示节点与提供者数量，支持切换、远程更新、删除（带确认对话框）；导入的配置自动融合进生成的运行配置，切换或保存编辑后会触发热重载。每个配置都可查看与编辑：只读代码视图带行号与 YAML 语法高亮，点「编辑」进入同样带行号与语法高亮的代码编辑器（支持拖选与右键剪切/复制/粘贴/全选；自动换行与字号可在设置页调整），保存前用 Concord 预检，失败时保留编辑内容并显示原因，成功后写回并在使用中且内核运行时热重载。远程订阅行尾的计时器按钮可设置自动更新（开关与 1–720 小时间隔）；应用运行期间每分钟检查一次，到期后自动重新拉取并保留自动更新配置，失败约 5 分钟后重试。订阅页底部的「配置与提供者」提供两个入口：「配置提供者」列出当前内核加载的 proxy-providers（来源、节点数、更新时间）与 rule-providers（行为、格式、条数、更新时间），可逐项「更新」让内核重新拉取远程资源或重读本地文件；「运行时配置」只读查看 myhomo 生成的 `runtime.yaml`。
- 规则：只列当前生效的分流规则（规则集等 provider 统一在「订阅 → 配置提供者」查看和更新）。规则以分段列表呈现：左侧序号（圆形底），主行是规则（`类型,内容`，如 `DOMAIN-SUFFIX,example.com`），副行是出站策略与命中次数；行本身不可点，只有行尾的开关调用 `/rules/disable` 临时停用/恢复该规则（重载配置后恢复）。支持关键词搜索与刷新，规则较多时只画前 200 条。
- 连接：轮询 `/connections`，汇总下载/上传总量与实时速率，可逐条或全部关闭；导航栏连接图标显示活动连接数。连接以分段列表呈现：主行是目标（`主机:端口`，附 TCP/UDP 标签），副行是进程（或地址）、命中的规则与出站链条，右侧为流量信息区（`↓ 下载速度 · ↑ 上传速度` 一行、累计流量一行，用细分隔线与内容分开，并以主色突出当前速度）和关闭按钮。页面顶部支持搜索筛选（覆盖目标、主机/IP、端口、进程、规则、出站节点链与网络类型；空格分隔多个词全部命中，词前加减号排除，并显示匹配计数与无匹配空态，命中的关键词在目标、规则链与网络标签中高亮显示，与日志页搜索高亮一致）、排序菜单（按开始时间、目标、进程、规则、代理链、网络类型、源地址、速度或总流量排序，并可切换正序/倒序，默认按开始时间倒序，排序设置同样持久化）以及设置按钮；设置按钮打开「连接设置」Side sheet，内含「刷新频率」下拉（1 秒、1.5 秒、2 秒、5 秒，选择会调整 `/connections` 轮询间隔并持久化）、「排除连接」开关与「排除规则」输入框（空格分隔多个正则，全部命中时隐藏，如 `DIRECT` 排除直连；规则无效时不生效并提示错误）以及「清空 DNS 缓存」（调用 `/cache/dns/flush`）、「清空 Fake-IP」（调用 `/cache/fakeip/flush`）按钮。
- 日志：websocket `/logs` 实时流，最新日志在上方追加、旧日志向下排列，每行带到达时间，按时间、级别、内容三列等宽排版（仅内容列自动换行，长串连续字符也会先填满当前行再断开，级别标签不换行、行悬停高亮），日志文本可拖选并按 `Ctrl+C` 复制，选中后右键可弹出菜单（复制选中文本）；支持按全部/信息/警告/错误/调试过滤、来源 Select（按日志首词如 `[TCP]`、`[Provider]`、`fetch`）和匹配计数/无结果空态。搜索框直接支持组合筛选：多个词用空格分隔且全部命中，词前加减号表示排除，例如 `TCP -HK`、`DNS blog.me`，搜索覆盖时间、级别、来源与内容并高亮命中；右上角暂停按钮可暂停/继续日志输出（替代原自动滚动按钮），并保留清空日志。漏斗/设置按钮打开「日志设置」Side sheet：可切换正则搜索、排除匹配开关与排除规则（正则，空格分隔多个条件），以及调整日志保留条数（范围 10–100000，默认 600，超出后自动丢弃最早日志）；这些设置会持久化。Side sheet 底部还可将当前保留的全部日志按时间从早到晚导出为文本文件（不受搜索与排除规则影响）。
- 设置：索引分「代理」（内核、系统设置、DNS，三张卡片连成一组分段列表）与「通用」（外观、关于），各组带小标题，每项副标题是功能说明而非实时状态。内核页含启停与重启、端口与密钥分段列表（常态显示当前混合代理端口、控制端口与控制密钥，点击行尾编辑按钮进入编辑模式后显示三个输入框，并出现带取消/保存按钮的「保存端口与密钥」行；保存后重启内核生效）、测速分段列表（只读显示测速链接与延迟超时，点编辑后可修改 http/https 链接与 500–60000 ms 超时）、启动与访问（应用启动时自动启动内核、允许局域网、开机自启动（写入当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，无需管理员权限）、静默启动（开机自启动时直接隐藏到托盘，支持 `--silent` 参数）、关闭按钮最小化到托盘）以及内核选项（日志等级 silent/error/warning/info/debug、IPv6、统一延迟 `unified-delay`、TCP 并发 `tcp-concurrent`、始终查找进程 `find-process-mode: always`；这些内核选项修改后重启内核生效）。系统设置页含系统代理（当前用户 Windows 代理设置与 ProxyOverride 排除域名，逗号或分号分隔并持久化）、TUN 模式与 Helper 服务（Helper 未安装时禁用 TUN 开关，安装并授权后才能开启；未启用时「安装并授权」；已就绪时显示「已就绪」与「卸载」；检测到旧版服务时显示「需更新」「更新」与「卸载」；Helper 服务为按需启动，卸载前弹出确认对话框，会关闭 TUN 并停止 Helper 托管的内核）、高级 TUN（严格路由 `strict-route`、MTU 1280–65535、UDP 超时 1–86400 秒、DNS 劫持列表如 `any:53`、排除路由地址 CIDR 列表，保存后重启内核）与全局快捷键（开启后注册 `Ctrl+Alt+Shift+H` 显示/隐藏窗口、`P` 启动/停止内核、`M` 切换规则/全局/直连模式、`D` 全部测速，窗口隐藏时同样生效）。DNS 页提供「DNS 覆盖」：开启后用 DNS 模式（Fake-IP/Redir-Host）、名称服务器、回退 DNS、代理节点 DNS、Fake-IP 范围与 Fake-IP 过滤覆盖订阅同名项（输入框留空沿用订阅；关闭覆盖时完全使用订阅里的 DNS，仅在 TUN 模式缺少 DNS 时补基线）。外观页的深浅色可选「跟随系统」/「浅色」/「深色」（跟随系统时随 Windows 应用模式切换），可开启深色模式下的「纯黑模式」（只替换背景类颜色为纯黑/近黑，前景与强调色保持主题原样），强调色以下拉菜单列出全部 20 套 Material 3 预设配色，按强调色色系（中性、棕色、暖色、绿色、青色、蓝色、紫色）分组并带色点，切换即时生效并保存；下方「编辑器」可设置代码查看/编辑器的自动换行与字号（小/标准/大/超大）。关于页显示版本、Concord 内核版本与数据目录，并提供「检查更新」（读取 GitHub Releases 的 `latest.json`，缺失时回退 GitHub API；发现新版本后可打开本仓库发布页，不在应用内下载或执行安装包）与「启动时检查更新」开关（默认开启，启动后每天最多检查一次）；同时提供备份导出/导入：导出的 JSON 包含设置、订阅列表与本地配置文件，导入时先校验并弹出确认，确认后覆盖当前设置、订阅列表与本地配置文件并作用于内核/主题/开机启动/快捷键。
- 退出清理：内核由 Helper 以 Job Object（`KILL_ON_JOB_CLOSE`）托管，并监控所有者 GUI 进程，GUI 正常退出或崩溃后停止内核与按需 Helper 服务；未使用 Helper 时内核直接放入当前进程的 Job Object。正常退出（含托盘菜单「退出」）时会移除托盘图标、停止内核，如果本应用开启过系统代理会将其关闭。

## 运行

要求 Rust 1.100+（edition 2024）。提供 Windows x64 与 Linux x64 构建；Windows 下以 GUI 子系统构建，启动时不显示控制台窗口。

源码仓库不跟踪 `resources/bin/concord(.exe)` 与 `resources/kernel-release.txt`。推荐先运行抓取脚本自动抓取上游最新 Concord 对应平台可执行文件、校验 `SHA256SUMS` 并写入版本标签；`build.rs` 会据此生成内核指纹、旁路文件名与关于页版本文案：

- Windows：`scripts/fetch-concord.ps1` → `resources/bin/concord.exe`
- Linux：`scripts/fetch-concord.sh` → `resources/bin/concord`（默认抓取 `x86_64-unknown-linux-gnu` glibc 构建；Alpine 等 musl 系统可设 `TARGET=x86_64-unknown-linux-musl`）

调试构建保留内嵌内核回退，方便直接运行：

```bash
cargo build
# Windows
./target/debug/myhomo.exe
# Linux
./target/debug/myhomo
```

正式构建不再内嵌内核，`cargo build --release` 会生成 GUI `target/release/myhomo.exe`（Linux 为 `target/release/myhomo`）与独立的小型 `target/release/myhomo-helper.exe`（仅 Windows）。Windows 安装包会携带 `bin/concord-<指纹>.exe`，Linux Arch 包会携带 `/opt/myhomo/bin/concord-<指纹>` 旁路文件；直接运行构建产物时需要把它放到可执行文件旁的 `bin/` 中，因此日常测试请使用 `cargo run`（调试构建）或运行安装包/Arch 包。

Linux 桌面依赖：编译器（如 `gcc`/`clang`）、`pkg-config`、`libxkbcommon`、`libxkbcommon-x11`、`libwayland-client`、`libx11`、`libxcb`、`fontconfig`、`freetype2`、`openssl`、`zlib`、`zstd`、`brotli`；图形初始化需要 Wayland 或 X11（含 XWayland）以及可用的 Vulkan/OpenGL 驱动。Arch 可安装 `base-devel rust libxkbcommon libxkbcommon-x11 wayland libx11 libxcb fontconfig freetype2 openssl zlib zstd brotli vulkan-icd-loader`。仓库通过 `[patch.crates-io]` 引用 `vendor/gpui-platform-linux`（Wayland 关闭到托盘的隐藏/重映射逻辑）与 `vendor/gpui-kit-material`（`NavigationRail` 支持按窗口圆角绘制容器背景）。

### 升级 Concord 内核

- 本地开发：运行以下脚本即可从上游最新 release 下载 Windows x64 内核（资产名形如 `concord-v<版本>-x86_64-pc-windows-msvc.exe`）到 `resources/bin/concord.exe`，校验 `SHA256SUMS`，并把 release 标签写入 `resources/kernel-release.txt`（两者均不提交）：

  ```powershell
  pwsh -NoProfile -File ./scripts/fetch-concord.ps1
  # 或使用 Windows PowerShell 5.1：
  powershell -NoProfile -ExecutionPolicy Bypass -File ./scripts/fetch-concord.ps1
  ```

  Linux 上运行：

  ```bash
  ./scripts/fetch-concord.sh
  ```

  可通过 `TARGET=x86_64-unknown-linux-musl` 等覆盖上游三元组（上游 musl 产物是动态链接到 `/lib/ld-musl`，glibc 发行版请使用默认的 gnu 构建）。`build.rs` 会自动计算内核指纹并生成关于页版本号，无需再手动修改源码中的版本文案；随后运行 `cargo test` / `cargo build --release`。

- 发布 CI：`.github/workflows/release.yml` 在推送 `v*` 标签时并行构建 Windows x64 与 Linux Arch x64 Release。Windows 用 Inno Setup 生成安装包；Linux 任务在 `archlinux:base-devel` 容器中运行测试和 `cargo build --release --locked`，再用 `packaging/arch/PKGBUILD` 通过 `makepkg` 生成 Arch Linux 软件包，并在 `publish` 任务中合并 `latest.json`。发布资产包含 Windows 安装包 `myhomo-setup-<版本>-windows-x64.exe`、Arch Linux 安装包 `myhomo-<版本>-1-x86_64.pkg.tar.zst`（安装 `/usr/bin/myhomo`、`/opt/myhomo/myhomo`、`/opt/myhomo/bin/concord-<指纹>`、桌面入口与图标）、各自的 SHA256 文件以及供应用内检查更新使用的 `latest.json` 清单；`workflow_dispatch` 可手动触发构建并上传 artifact（不发布 Release）。本地打包可先运行 `scripts/fetch-concord.sh` 与 `cargo build --release --locked`，再执行 `./scripts/package-arch.sh`。发布示例：`git tag v0.1.6 && git push origin main && git push origin v0.1.6`。

- 安装包：使用 Inno Setup，默认安装到 `C:\Program Files\myhomo`，直接安装 `myhomo.exe`、按 Helper 构建身份命名的 Helper 程序与 `bin/concord-<指纹>.exe` 旁路内核，创建开始菜单快捷方式与可选桌面快捷方式，并提供标准卸载器；安装/升级时会关闭正在运行的旧进程；按构建身份命名的文件名避免升级时被运行中的旧 Helper/内核锁定。安装结束时以已提权的安装器调用 `myhomo.exe --sync-helper-service` 静默同步已有 Helper 服务注册（未安装时跳过，已指向当前 Helper 时直接返回），并清理旧旁路文件。卸载时会自动执行 `myhomo.exe --uninstall-helper` 停止并移除 Helper 服务，再删除应用、Helper 与内核文件。

- 用户侧：安装新版 myhomo 后会安装新的指纹内核与按构建身份命名的 Helper 文件。纯应用更新不改变 Helper 构建身份，已安装的 Helper 服务无需变更；内核或 Helper 源码更新时，安装器在升级阶段静默重建服务注册并清理旧版 Helper/内核文件，无需额外 UAC。应用启动时不再自动请求 UAC 更新 Helper：服务与当前构建不匹配时，非 TUN 模式回退本地新内核启动，TUN 模式提示到「设置 → 系统设置」手动更新 Helper。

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

## Linux 适配

- 窗口与托盘：Linux 默认使用 X11（通常是 XWayland）后端，以便保存并恢复窗口位置和大小；若当前会话没有 `DISPLAY` 会回退到原生 Wayland，也可设置 `MYHOMO_BACKEND=wayland` 强制使用原生 Wayland（原生 Wayland 的 `xdg-shell` 不允许客户端恢复窗口位置，只能恢复尺寸）。自绘标题栏在客户端装饰下显示 Linux 圆角按钮；窗口圆角半径由 `gpui-component` 的 `window_radius` 控制，根容器、标题栏与左侧导航栏都会按 `window_corner_radii` 圆角，避免在窗口边缘出现直角缺口。托盘通过 StatusNotifierItem（D-Bus）实现，需要桌面提供托盘宿主（如 KDE 面板或 GNOME 的 AppIndicator 扩展）；没有托盘时关闭按钮直接退出，`--silent` 也不会隐藏窗口。关闭到托盘在 Linux 上通过 `vendor/gpui-platform-linux` 补丁实现：X11/XWayland 使用最小化 + 托盘激活恢复；Wayland 的 xdg-shell 没有 unminimize 请求，因此关闭到托盘时解除 surface 绑定（attach NULL + commit）隐藏窗口并停止渲染，托盘点击时通过新的 configure 周期重新 attach 缓冲恢复显示（与 FlClash 在 GTK 下 hide/show 的思路一致，避免 xdg_toplevel.set_minimized 后无法从托盘恢复）。标题栏的最小化按钮仍调用 xdg_toplevel.set_minimized，不受此补丁影响。
- 文件对话框：优先通过 xdg-desktop-portal 的 FileChooser 接口打开，失败时回退 `zenity` / `kdialog`。
- 开机自启动：写入 `$XDG_CONFIG_HOME/autostart/myhomo.desktop`（未设置时 `~/.config/autostart/myhomo.desktop`），关闭时删除该文件。
- 系统代理：GNOME 系使用 `gsettings`（`org.gnome.system.proxy`），KDE 使用 `kwriteconfig6`/`kwriteconfig5`（`kioslaverc` 的 `Proxy Settings`）；需要安装对应工具，退出应用时若由本应用开启会自动关闭。
- 全局快捷键：Linux 仅支持 X11/XWayland（`global-hotkey` 的 XGrabKey）；纯 Wayland 会话会提示暂不支持。
- TUN：应用仍以普通权限运行；在「设置 → 系统设置 → TUN 权限」通过 `pkexec setcap cap_net_admin,cap_net_raw+ep` 给旁路内核授予文件能力，需要安装 `polkit`（`pkexec`）与 `libcap`（`setcap`），且 `/dev/net/tun` 可用。升级或移动内核文件后需要重新授权；撤销授权同样通过 `pkexec setcap -r`。没有 Helper 服务。
- 内核进程：Linux 下直接启动旁路内核，并通过 `PR_SET_PDEATHSIG` 让内核随应用退出（正常停止仍发送终止信号）。

## 注意

- TUN 模式与 Helper 服务：首次开启 TUN 或点击安装时弹出 UAC 仅用于注册指向安装目录按构建身份命名的 Helper 文件的按需 Helper 服务（不复制或释放可执行文件）；通过安装包升级时由已提权的安装器静默同步已有服务注册，应用启动时不再自动请求 UAC 更新 Helper。若服务与当前构建不匹配（例如未通过安装包覆盖应用），启动时非 TUN 模式回退本地新内核、不弹 UAC，TUN 模式提示在「设置 → 系统设置」手动点击更新；首次安装取消授权会恢复 TUN 关闭状态并继续以普通权限运行。
- 按需 Helper 服务注册为 Windows 服务 `MyHomoHelperService`（LocalSystem，手动启动/按需启动），仅在应用需要托管内核与 TUN 时短暂运行；停止内核、GUI 退出或崩溃、或空闲 15 秒后服务自动停止，不再随系统开机常驻。安装包中的内核由安装器提供，应用运行时只校验并执行已有旁路文件。
- 系统代理仅修改 `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride` 并通知 WinINet 刷新；退出应用时若由本应用开启则自动关闭。
- 开机自启动仅写入当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `myhomo` 值（路径加 `--silent` 参数），不注册系统服务也不触发 UAC；应用启动时若已开启会按当前可执行文件路径刷新该值。全局快捷键通过 Windows `RegisterHotKey` 注册，若组合键已被其他程序占用则不会生效，退出应用时自动注销。
- 应用内检查更新只请求本仓库 GitHub Releases 的清单/API，校验发布地址属于 `https://github.com/YRSB/myhomo/releases` 后才允许打开；当前版本只提供检查与打开发布页，不会自动下载或运行安装包。
- 备份文件为 JSON（含设置、订阅元数据与配置文件原文），可能包含订阅链接、节点信息与控制密钥，请妥善保管；恢复备份不会删除备份之外多出的本地配置文件，但会以备份中的订阅列表为准。
- 订阅需为 Concord 可加载的 YAML（含 `proxies` 或 `proxy-providers`）；订阅列表里的节点数量取自 `proxies` 字段。
- 随包内核仅包含 Concord，不包含其他内核实现；界面标题和关于信息均指向 Concord。
- Helper 服务就绪且其构建身份与当前内核及 Helper 源码一致时，内核经由 Helper 启动，而 Helper 使用安装时记录的数据目录（通常就是安装者当时的 `%APPDATA%\myhomo`）：应用若以别的数据目录启动，「启动内核」仍会让 Helper 用其自身数据目录的 `runtime.yaml` 与端口拉起内核。
- 卸载 Helper：在「设置 → 系统设置 → Helper 服务」点「卸载」并确认（会再弹一次 UAC），仅停止并移除 Helper 服务注册，安装包安装的 Helper 与内核旁路文件仍由安装器/卸载器管理；卸载 myhomo 时会自动删除这些文件。也可以管理员终端执行 `<应用路径>\myhomo.exe --uninstall-helper`，或手工执行 `sc stop MyHomoHelperService`、`sc delete MyHomoHelperService`。通过安装包卸载时会自动执行该清理。
