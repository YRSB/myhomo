# Settings and appearance

The Settings page owns app-wide preferences. Its sidebar switches between
nine panes: kernel, system integration, DNS, network & speed test,
appearance & editor, startup & window, traffic statistics, hotkeys, and
about/update/backup. The appearance pane changes the live theme and persists
the choice to `settings.json`; kernel controls configure ports, secrets and
outbound interface, while delay tests, request settings and startup behavior
live on their own panes.

## Sub-features

- `settings-open` opens the Settings page and its nine panes.
- `settings-appearance-mode` switches 深浅色 between 跟随系统, 浅色 and 深色.
- `settings-appearance-pure-black` toggles 纯黑模式 for dark mode.
- `settings-theme-accent` picks a Material accent theme from the 强调色 menu.
- `settings-editor` toggles 自动换行 and picks 编辑器字号 (小/标准/大/超大).
- `settings-kernel-status` shows 运行状态 and exposes 启动/重启/停止.
- `settings-kernel-ports` edits 端口与密钥 (mixed port, controller port, secret).
- `settings-kernel-delay` edits 测速设置 (test URL and timeout) on the
  网络与测速 pane.
- `settings-kernel-startup` toggles 允许局域网连接 and the kernel options
  (日志等级, IPv6, 统一延迟, TCP 并发, 进程匹配模式) on the 内核 pane; the
  出站接口模式/出站接口名 row with its own 保存 also lives there.
- `settings-startup` toggles 启动应用时自动启动内核, 开机自启动, 静默启动
  and 关闭按钮最小化到托盘 on the 启动与窗口 pane.
- `settings-network` shows 测速 (测速链接, 延迟测试超时) and 订阅与请求
  (User-Agent, 校验 TLS 证书) on the 网络与测速 pane.
- `settings-traffic` toggles 记录流量统计 and 仅统计代理流量 on the
  流量统计 pane.
- `settings-hotkeys` shows 启用全局快捷键, the ten action bindings, the
  capture card and 恢复默认 on the 快捷键 pane.
- `settings-system` shows 系统代理 with 排除域名/保存, TUN mode with Helper
  status/更新/卸载, and advanced TUN fields (MTU, UDP 超时, 路由地址,
  排除路由地址) with their single 保存 on the 系统集成 pane. DNS 劫持 moved
  to the DNS pane and 出站接口名 to the 内核 pane, each with its own 保存.
- `settings-dns` shows the DNS overrides, Hosts 覆写 with 保存 Hosts,
  追加系统 DNS, and DNS 劫持 with its own 保存 on the DNS pane.
- `settings-about` shows app/kernel versions, 打开数据目录, 检查更新,
  启动时检查更新, 导出备份 and 导入备份.

## How to get to it (user POV)

- Choose `设置` in the main navigation rail.
- Choose a pane from the Settings sidebar: `内核`, `系统集成`, `DNS`,
  `网络与测速`, `外观与编辑`, `启动与窗口`, `流量统计`, `快捷键`,
  `关于更新与备份`.
- When the Settings page is open, hover the rail's power button for
  `启动内核`/`停止内核`.

## Driving it with winapp ui

Preconditions:

- A baseline instance launched by `verify-myhomo.ps1 launch` and passing
  `doctor`; `PID` and `run.json` are loaded as in `README.md`.
- The initial seed has `follow_system=false`, `dark=false`, `theme=0`,
  `pure_black=false`, `editor_line_wrap=true`, `editor_font_size="standard"`.
- For any journey that starts a kernel, first read the kernel-start gotchas.

- **Open Settings and 外观与编辑.** Run `winapp ui invoke "设置" -a $AppPid`, then
  `winapp ui wait-for "外观与编辑" -a $AppPid --timeout 5000`. Click the pane with
  `winapp ui click "外观与编辑" -a $AppPid`; `winapp ui inspect -a $AppPid --interactive`
  shows 跟随系统/浅色/深色, 纯黑模式, the 强调色 trigger (default `Baseline`),
  自动换行 and 小/标准/大/超大.
- **Choose 深色.** Snapshot `<runDir>\appdata\myhomo\settings.json` to
  `artifacts\settings-before.json`, then run
  `winapp ui invoke "深色" -a $AppPid`. Wait until `settings.json` contains
  `"dark": true` and `"follow_system": false`; the window repaints dark and a
  screenshot under `artifacts\` shows the dark theme with 深色 selected.
- **Choose 浅色 or 跟随系统.** Run `winapp ui invoke "浅色" -a $AppPid` and wait
  for `"dark": false, "follow_system": false`; then
  `winapp ui invoke "跟随系统" -a $AppPid` and wait for
  `"follow_system": true`.
- **Toggle 纯黑模式.** First select 深色, then run
  `winapp ui invoke "纯黑模式" -a $AppPid`; `settings.json` flips
  `pure_black` and the dark background changes to pure black. Invoke it again
  to restore.
- **Toggle 自动换行.** Run `winapp ui invoke "自动换行" -a $AppPid`; wait for
  `editor_line_wrap` to flip in `settings.json` (`true` → `false`).
- **Pick 编辑器字号.** Run `winapp ui invoke "大" -a $AppPid`; wait for
  `"editor_font_size": "large"` in `settings.json`. The radio labels map to
  `小`/`标准`/`大`/`超大` and stored values `small`/`standard`/`large`/`xlarge`.
- **Open the theme menu.** Run `winapp ui click "Baseline" -a $AppPid` (the
  current theme label); `winapp ui inspect -a $AppPid --interactive` shows a
  `Menu` with items including `Monochrome`, `Neutral`, `Ocean`, `Baseline`
  and `Rainbow`. Choose one with `winapp ui invoke "Ocean" -a $AppPid` (fall back
  to `click` if the item has no invoke pattern) and verify `settings.theme`
  changes and the trigger label updates. Press `esc` to close the menu without
  choosing if it stays open.
- **Open kernel dialogs.** Click `winapp ui click "内核" -a $AppPid`; verify the
  UIA tree shows `运行状态`, `启动`, `重启`, `端口与密钥`, 允许局域网连接,
  the kernel options and 出站接口模式/出站接口名 with 保存. Click
  `winapp ui click "编辑端口与密钥" -a $AppPid`: the dialog shows
  three value-only `Edit` controls carrying the current mixed port, controller
  port and secret (seed values `38910`, `38911`, `verify-secret`) plus `取消`
  and `保存`. Click `取消` to close without writing. On the `网络与测速`
  pane, `编辑测速设置` opens a dialog with two value-only edits (test URL and
  timeout milliseconds) and the same buttons.
- **Open the other panes.** `winapp ui click "系统集成" -a $AppPid` shows 系统代理
  `[off]`, 排除域名 edit, 保存, TUN 模式 `[off]` with Helper status buttons
  (`更新`/`卸载` when installed), 严格路由, 拥塞控制, MTU, UDP 超时（秒）,
  路由地址， 排除路由地址 and 保存. `winapp ui click "DNS" -a $AppPid` shows
  启用 DNS 覆盖 `[off]`, DNS 模式 (`Fake-IP` initially), the nameserver,
  fallback, proxy nameserver, Fake-IP range/filter edits, 保存 DNS 覆盖,
  Hosts 覆写 edit with 保存 Hosts, 追加系统 DNS, and DNS 劫持 edit with 保存.
  `winapp ui click "网络与测速" -a $AppPid` shows 测速链接, 延迟测试超时,
  User-Agent edit with 保存 and 校验 TLS 证书. `winapp ui click "启动与窗口" -a $AppPid`
  shows 启动应用时自动启动内核 `[off]`, 开机自启动, 静默启动 and
  关闭按钮最小化到托盘 `[off]`. `winapp ui click "流量统计" -a $AppPid` shows
  记录流量统计 and 仅统计代理流量. `winapp ui click "快捷键" -a $AppPid` shows
  启用全局快捷键 `[off]`, the action bindings and 恢复默认快捷键.
  `winapp ui click "关于更新与备份" -a $AppPid` shows 打开数据目录, 检查更新,
  启动时检查更新 `[off]`, 导出备份 and 导入备份.
- **Start/stop the kernel (only after preconditions).** Confirm ports
  `38910`/`38911` are free
  (`Get-NetTCPConnection -LocalPort 38910,38911 -State Listen` is empty) and
  that a Helper service, if present, is not current (see Gotchas): the
  `系统集成` pane must show `需更新`, not `已就绪`. On
  the `内核` pane click `winapp ui click "启动" -a $AppPid`; wait for the status
  text `内核运行中`. Verify with `Get-CimInstance Win32_Process` that a
  `concord*` child exists under `$AppPid` and that
  `<runDir>\appdata\myhomo\runtime.yaml` and `concord.log` exist. Click
  `winapp ui click "停止" -a $AppPid`; wait for `内核已停止` and confirm the child
  process is gone.

## Gotchas

- `winapp ui invoke` fails on the Settings sidebar rows (`内核`, `系统集成`,
  `DNS`, `网络与测速`, `外观与编辑`, `启动与窗口`, `流量统计`, `快捷键`,
  `关于更新与备份`) with "does not support any invoke pattern"; use
  `winapp ui click` for them. Top-level tab `设置`, the appearance radios and
  the switches use `SelectionItemPattern`/`TogglePattern` and accept `invoke`.
- GPUI redraws asynchronously. Run `winapp ui wait-for` for a control that only
  exists on the target pane before the next action; an immediate inspect or
  `invoke` can still hit the previous page.
- The port/secret and delay-test dialog edits have no accessible label; their
  UIA names are empty. Re-inspect to get the fresh slug, disambiguate by the
  displayed value (38910, 38911, verify-secret), and use `set-value` on that
  slug. The secret field is not masked in the UIA value.
- `关闭按钮最小化到托盘` is seeded `[off]`. Turning it on makes the window
  hide instead of exit on close; `stop` handles that by recorded PID, but do
  not leave it on without intent.
- Do not click `系统代理`, `TUN 模式`, `开机自启动`, `静默启动`, `更新`,
  `卸载`, `检查更新`, `打开数据目录`, `导出备份` or `导入备份` in an isolation
  smoke run: they write real registry/system proxy/TUN/autostart state, need
  UAC, touch the network, or open native file dialogs. Test them only with a
  journey that states how it restores the OS and verifies the side effect.
- `自动启动内核` in UI settings is a saved preference; if toggled on in the
  temp data directory, a relaunch of that same run directory would start a
  kernel. The helper's seed file is restored only on a fresh run.
- Starting a kernel writes `runtime.yaml` and may extract the debug fallback
  kernel to `<runDir>\appdata\myhomo\bin`; the seed ports keep it away from the
  user's real kernel on 7890/19090. Never start it while the Helper is
  current (`系统集成` shows `已就绪`): `run_start` then routes the kernel
  through the real service. When the pane shows `需更新` instead, the probe
  is ready-but-not-current and the kernel starts as a direct child in the
  isolated data dir; confirm the seeded ports are free, TUN stays off, and
  the `concord` child's parent is the isolated PID before driving further.
- Window geometry fields in `settings.json` change on close and during runs;
  diff only the fields owned by the journey.
