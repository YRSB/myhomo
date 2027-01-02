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
- `settings-kernel-status` shows 运行状态 and the kernel version/status; 启动/停止/重启
  live on the Home page's top-right actions.
- `settings-kernel-ports` shows 端口与密钥 in the order 混合代理端口, 外部控制
  switch (default off), 外部控制端口, 控制密钥. The three value rows are fully
  clickable and have no trailing edit icon; clicking one opens a dialog for
  that single field only (混合代理端口, 外部控制端口 or 控制密钥). 外部控制 on
  exposes the kernel REST API at `127.0.0.1:<controller_port>` with the
  configured secret; off (default) makes the kernel listen on a random loopback
  endpoint and random 32-hex secret kept for myhomo itself.
- `settings-kernel-delay` edits 测速链接 and 延迟测试超时 on the 网络与测速
  pane; each is a fully clickable row with no trailing edit icon that opens a
  single-field dialog (取消/保存).
- `settings-kernel-startup` toggles 允许局域网连接 and the kernel options
  (日志等级, IPv6, 统一延迟, TCP 并发, 进程匹配模式) on the 内核 pane; the
  出站接口模式 selector and the fully clickable 出站接口名 row (opens a
  single-field dialog) also live there.
- `settings-geo-data` manages the GeoIP, GeoSite and MMDB data files on the
  内核 pane: last updated time and file size per file, an edit pencil (opens
  a dialog to set the download address; the address is never shown on the
  row) beside independent per-file 更新 buttons, one global 自动更新 switch
  row, and a fully clickable 自动更新间隔 row in hours below it (no trailing
  edit icon; clicking opens a single-field dialog).
- `settings-startup` toggles 启动应用时自动启动内核, 开机自启动, 静默启动
  and 关闭按钮最小化到托盘 on the 启动与窗口 pane.
- `settings-network` shows 测速 (测速链接, 延迟测试超时) and 订阅与请求
  (User-Agent, 校验 TLS 证书) on the 网络与测速 pane. 测速链接, 延迟测试超时
  and User-Agent are fully clickable rows that each open a single-field
  dialog (取消/保存); long scalar values truncate on one line and show the
  full value in a hover tooltip.
- `settings-traffic` toggles 记录流量统计 and 仅统计代理流量 on the
  流量统计 pane.
- `settings-hotkeys` shows 启用全局快捷键, three action groups (应用控制,
  模式切换, 订阅与测速) with clickable key chips (`更改「<动作>」的快捷键：<按键>`
  or `…：未设置`), per-row 清除「<动作>」的快捷键 (only while bound) and
  重置「<动作>」的快捷键 (only while changed), and 恢复默认 (disabled until
  `hotkey_overrides` is non-empty). Recording a row shows
  按下新的快捷键…, a banner 正在设置「<动作>」快捷键：录制期间全局快捷键暂停生效，Esc 取消。,
  and rejects unsafe keystrokes with 快捷键需要 Ctrl、Alt 或 Win/Super 之一，或单独使用 F1–F12；Esc 取消。
  Recording keys already bound to another action shows
  `<keys> 已被「<动作>」使用` with 取消/替换; 替换 clears the other binding and
  saves the new one.
- `settings-system` shows 系统代理 with a fully clickable 排除域名 row
  (opens a single-field dialog; its tail summarizes multiple entries as
  `<first> 等 N 项` and the hover tooltip shows the full list), TUN mode with
  Helper status/更新/卸载, and
  advanced TUN fields (MTU, UDP 超时, 路由地址, 排除路由地址) with their
  single 保存 on the 系统集成 pane. DNS 劫持 lives on the DNS pane and
  出站接口名 on the 内核 pane, each a fully clickable row opening a
  single-field dialog.
- `settings-dns` shows the DNS overrides: 8 switch/choice controls stay inline
  (DNS 模式, Fake-IP 过滤模式, DNS 缓存算法, 使用 Hosts, 使用系统 Hosts,
  DNS 连接遵守路由规则, 优先 HTTP/3, Fallback GeoIP 过滤), while the 15
  text/number items (名称服务器, 回退 DNS, 代理节点 DNS, Fake-IP 范围,
  Fake-IP IPv6 范围, Fake-IP 过滤, 引导 DNS, 域名 DNS 策略, Fake-IP TTL,
  DNS 缓存上限, IPv6 DNS 超时, Fallback GeoIP 国家代码, Fallback GeoSite,
  Fallback IP-CIDR, Fallback 域名) are fully clickable rows showing the saved
  value or list summary (`<first> 等 N 项`, `未设置`) with the full value in
  a hover tooltip, and opening a single-field dialog (取消/保存). Each row
  keeps its remove button. The pane also shows a fully clickable Hosts 覆写
  row (opens a dialog; list summary and full-value tooltip apply too),
  追加系统 DNS, and a fully clickable DNS 劫持 row (opens a dialog).
- `settings-about` shows app/kernel versions, 打开数据目录, 检查更新,
  启动时检查更新, 导出备份 and 导入备份.

## How to get to it (user POV)

- Choose `设置` in the main navigation rail.
- Choose a pane from the Settings sidebar: `内核`, `系统集成`, `DNS`,
  `网络与测速`, `外观`, `启动与窗口`, `流量统计`, `快捷键`,
  `关于`.
- On the Home page the top-right actions expose `启动内核`/`停止内核` and
  `重启内核`; the navigation rail has no power button.

## Driving it with winapp ui

Preconditions:

- A baseline instance launched by `verify-myhomo.ps1 launch` and passing
  `doctor`; `$AppPid` and `run.json` are loaded as in `README.md`.
- Read guest appdata through `capture`; `settings.json`, `runtime.yaml`, and
  `concord.log` below are guest `%APPDATA%\myhomo` files captured to host
  `artifacts\`.
- The initial seed has `follow_system=false`, `dark=false`, `theme=0`,
  `pure_black=false`, `editor_line_wrap=true`, `editor_font_size="standard"`.
- For any journey that starts a kernel, first read the kernel-start gotchas.

- **Open Settings and 外观.** If `展开导航栏` is present, run
  `winapp ui invoke "展开导航栏" --on sandbox -a $AppPid`. Then run
  `winapp ui invoke "设置" --on sandbox -a $AppPid`, and
  `winapp ui wait-for "外观" --on sandbox -a $AppPid --timeout 5000`. Click the pane with
  `winapp ui click "外观" --on sandbox -a $AppPid`; if the host desktop is
  locked, use `winapp ui send-keys enter --target "外观" --on sandbox -a $AppPid`.
  `winapp ui inspect --on sandbox -a $AppPid --interactive` shows
  跟随系统/浅色/深色, 纯黑模式, the 强调色 trigger (default `Baseline`),
  自动换行 and 小/标准/大/超大.
- **Choose 深色.** Capture the guest settings before the action:
  `pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 capture -RunDir <runDir> -File settings.json -Out settings-before.json`,
  then run `winapp ui invoke "深色" --on sandbox -a $AppPid`. Capture the after
  state to `artifacts\settings-after.json` once `"dark": true` and
  `"follow_system": false` appear; the window repaints dark and a screenshot
  under `artifacts\` shows the dark theme with 深色 selected.
- **Choose 浅色 or 跟随系统.** Run `winapp ui invoke "浅色" --on sandbox -a $AppPid` and wait
  for `"dark": false, "follow_system": false`; then
  `winapp ui invoke "跟随系统" --on sandbox -a $AppPid` and wait for
  `"follow_system": true`.
- **Toggle 纯黑模式.** First select 深色, then run
  `winapp ui invoke "纯黑模式" --on sandbox -a $AppPid`; `settings.json` flips
  `pure_black` and the dark background changes to pure black. Invoke it again
  to restore.
- **Toggle 自动换行.** Run `winapp ui invoke "自动换行" --on sandbox -a $AppPid`; wait for
  `editor_line_wrap` to flip in `settings.json` (`true` → `false`).
- **Pick 编辑器字号.** Run `winapp ui invoke "大" --on sandbox -a $AppPid`; wait for
  `"editor_font_size": "large"` in `settings.json`. The radio labels map to
  `小`/`标准`/`大`/`超大` and stored values `small`/`standard`/`large`/`xlarge`.
- **Open the theme menu.** Run `winapp ui click "Baseline" --on sandbox -a $AppPid` (the
  current theme label); `winapp ui inspect --on sandbox -a $AppPid --interactive` shows a
  `Menu` with items including `Monochrome`, `Neutral`, `Ocean`, `Baseline`
  and `Rainbow`. Choose one with `winapp ui invoke "Ocean" --on sandbox -a $AppPid` (fall back
  to `click` if the item has no invoke pattern) and verify `settings.theme`
  changes and the trigger label updates. Press `esc` to close the menu without
  choosing if it stays open.
- **Open kernel dialogs.** Click `winapp ui click "内核" --on sandbox -a $AppPid`; verify the
  UIA tree shows `运行状态`, `端口与密钥`, 外部控制
  (`[off]` in a fresh seed), the clickable rows `混合代理端口`, `外部控制端口`,
  `控制密钥`, 允许局域网连接, the kernel options, 出站接口模式 and the
  clickable `出站接口名` row. Each clickable row has no trailing edit icon and
  opens its own single-field dialog: clicking `混合代理端口` shows only the
  labeled edit `混合代理端口` (seed `38910`), `外部控制端口` shows only
  `外部控制端口` (`38911`), `控制密钥` shows only `控制密钥` (`verify-secret`);
  each dialog has `取消` and `保存`. Click
  `取消` to close without writing. Toggle the `外部控制` switch and confirm
  `settings.json` flips `external_control` (`true` → `false`); when a kernel is
  running, the snackbar says it takes effect after restarting the kernel. On
  the `网络与测速` pane, 测速链接 shows the saved URL and 延迟测试超时 the saved
  milliseconds; each row opens its own single-field dialog with 取消/保存.
- **Open the other panes.** `winapp ui click "系统集成" --on sandbox -a $AppPid` shows 系统代理
  `[off]`, the clickable 排除域名 row, TUN 模式 `[off]` with Helper status buttons
  (`更新`/`卸载` when installed), 严格路由, 拥塞控制, MTU, UDP 超时（秒）,
  路由地址， 排除路由地址 and 保存. `winapp ui click "DNS" --on sandbox -a $AppPid` shows
  the DNS overrides added from 添加覆写项: switch/choice controls such as
  DNS 模式 (`Fake-IP` initially), 使用 Hosts and Fallback GeoIP 过滤 stay
  inline, while text/number items such as 名称服务器, Fake-IP 范围 and
  Fallback IP-CIDR render as clickable rows with their saved value and open
  single-field dialogs with 取消/保存. The pane also shows the clickable
  Hosts 覆写 row, 追加系统 DNS, and the clickable DNS 劫持 row.
  `winapp ui click "网络与测速" --on sandbox -a $AppPid` shows the clickable
  测速链接, 延迟测试超时 and User-Agent rows plus 校验 TLS 证书. `winapp ui click "启动与窗口" --on sandbox -a $AppPid`
  shows 启动应用时自动启动内核 `[off]`, 开机自启动, 静默启动 and
  关闭按钮最小化到托盘 `[off]`. `winapp ui click "流量统计" --on sandbox -a $AppPid` shows
  记录流量统计 and 仅统计代理流量. `winapp ui click "快捷键" --on sandbox -a $AppPid` shows
  启用全局快捷键 `[off]`, 应用控制/模式切换/订阅与测速 groups with key chips
  (应用控制 holds 显示/隐藏窗口 `Ctrl+Alt+Shift+H`, 启动/停止内核
  `Ctrl+Alt+Shift+P`, 退出应用 `未设置`; 订阅与测速 holds 全部测速
  `Ctrl+Alt+Shift+D` and 更新当前订阅 `未设置`), 清除 buttons on bound rows and
  恢复默认 `[disabled]`.
  `winapp ui click "关于" --on sandbox -a $AppPid` shows 打开数据目录, 检查更新,
  启动时检查更新 `[off]`, 导出备份 and 导入备份.
- **Rebind global hotkeys.** On the `快捷键` pane capture `settings.json` to
  `artifacts\settings-hotkeys-before.json` (fresh seed:
  `"hotkey_overrides": {}`). Click the 显示/隐藏窗口 key chip
  `更改「显示/隐藏窗口」的快捷键：Ctrl+Alt+Shift+H`, wait for the banner
  `正在设置「显示/隐藏窗口」快捷键：录制期间全局快捷键暂停生效，Esc 取消。`, then
  send `ctrl+alt+k` with
  `winapp ui send-keys "ctrl+alt+k" --on sandbox -a $AppPid --via send-input`.
  The chip name becomes `更改「显示/隐藏窗口」的快捷键：Ctrl+Alt+K`, the row
  gains `清除「显示/隐藏窗口」的快捷键` and `重置「显示/隐藏窗口」的快捷键`, and
  captured `settings.json` has `"toggle_window": "ctrl-alt-k"` under
  `hotkey_overrides`. Click `更改「切换到规则模式」的快捷键：未设置`, send
  `ctrl+alt+k` again: the row shows
  `Ctrl+Alt+K 已被「显示/隐藏窗口」使用` with 取消/替换; 取消 leaves
  `hotkey_overrides` at only `toggle_window`. Repeat the recording and click
  替换: captured `settings.json` has `"toggle_window": ""` and
  `"rule_mode": "ctrl-alt-k"`. Click `重置「切换到规则模式」的快捷键` to drop
  that override (`hotkey_overrides` keeps only `"toggle_window": ""`). Scroll
  the pane down with
  `winapp ui scroll "更改「全部测速」的快捷键：Ctrl+Alt+Shift+D" --on sandbox -a $AppPid --wheel -12`
  (below-fold rows report unscrolled coordinates and ignore `invoke` until
  visible): click `清除「全部测速」的快捷键` so `hotkey_overrides` gains
  `"test_all": ""`, click `重置「全部测速」的快捷键` to drop it, then click
  恢复默认: `hotkey_overrides` returns to `{}` and the button is `[disabled]`.
  Scroll back up (same selector, `--wheel 12`). Click
  `更改「显示/隐藏窗口」的快捷键：Ctrl+Alt+Shift+H`, send `shift+k`: the banner
  adds `快捷键需要 Ctrl、Alt 或 Win/Super 之一，或单独使用 F1–F12；Esc 取消。`
  and captured settings stay unchanged; sending `esc` ends the recording and
  the banner. Invoke 启用全局快捷键: `settings.json` flips `hotkeys_enabled` to
  `true` with no failure snackbar. With it still on, click
  `更改「启动/停止内核」的快捷键：Ctrl+Alt+Shift+P` and send `ctrl+alt+j`:
  captured `settings.json` has `"toggle_kernel": "ctrl-alt-j"` and the chip
  reads `…：Ctrl+Alt+J`; click `重置「启动/停止内核」的快捷键` so
  `hotkey_overrides` clears again.
- **Manage 地理数据.** On the `内核` pane, scroll to the `地理数据` section:
  each of `GeoIP`, `GeoSite` and `MMDB` shows its file name with either
  `尚未下载` or `· <size> · 更新于 <ago>` — never the download address —
  with an `编辑下载地址` pencil immediately left of an `更新` button at the
  row's trailing edge; below the three rows sits one global `自动更新`
  switch row and, under it, `自动更新间隔` as a fully clickable `<n> 小时`
  row (no interval input exists until the row is clicked).
  Capture `settings.json` before, click `更新` on a row (custom GPUI button:
  `winapp ui click`, guest network required); success is silent (no
  snackbar), so prove it by the row's refreshed `更新于` text plus
  `capture -File geoip.dat` (or `GeoSite.dat` / `geoip.metadb`). Buttons are
  independent: clicking one file's `更新` leaves the other rows clickable.
  Click `编辑下载地址` to open the `<kind> 下载地址` dialog, `set-value`
  its `下载地址` field, click `保存`; captured `settings.json` shows the new
  `geo_data` url. In the dialog, `恢复默认` refills the default jsdelivr
  meta-rules-dat address (persisted only after `保存`). Toggle the global
  `自动更新` switch and click the `自动更新间隔` row to save a new interval;
  captured `settings.json` shows `geo_data.auto_update` and
  `geo_data.interval_hours` changed, with no per-file `auto_update` keys left.
- **Start/stop the kernel (only after preconditions).** In the guest, confirm
  ports `38910`/`38911` are free (`winapp target exec sandbox -- netstat.exe -ano`
  has no listener on those ports) and that a Helper service, if present, is
  not current (see Gotchas): the `系统集成` pane must show `需更新`, not
  `已就绪`. On the Home page click `winapp ui click "启动内核" --on sandbox -a $AppPid`;
  wait for the status text `内核运行中`. Verify inside the guest that a
  `concord*` child runs under `$AppPid` (guest `Win32_Process`
  `ParentProcessId=$AppPid`) and that `runtime.yaml` and `concord.log` exist
  via `capture`. Click `winapp ui click "停止内核" --on sandbox -a $AppPid`; wait for
  `内核未运行` and confirm the child process is gone in the guest.

### Linux drive (appearance mode)

Preconditions: a Linux run launched and passed `doctor` per `features/README.md`
(`RUN_DIR` held by `RUN`), and `H=.agents/skills/verify-myhomo/scripts/verify-myhomo-linux.py`.
The seed has `follow_system=false`, `dark=false`, and the nav rail collapsed.

- Open Settings and 外观: `$H drive -RunDir "$RUN" -Selector "展开导航栏"`,
  then `$H drive -RunDir "$RUN" -Selector "设置" -Role "page tab"`, then
  `$H wait-for -RunDir "$RUN" -Selector "外观" -Role button`, then
  `$H drive -RunDir "$RUN" -Selector "外观" -Role button`. The AT-SPI
  tree then exposes the `外观` section with radio buttons `跟随系统`, `浅色` (selected),
  `深色`, plus `纯黑模式`, `Baseline`, `自动换行`, and the `编辑器字号` group.
- Choose 深色: capture the isolated settings first with
  `$H capture -RunDir "$RUN" -File settings.json -Out settings-before.json`,
  snapshot the tree with `$H inspect -RunDir "$RUN" -Out settings-before.a11y.json`,
  then `$H drive -RunDir "$RUN" -Selector "深色" -Role "radio button"`. Capture
  `settings-after.json` once `"dark": true` and `"follow_system": false`
  appear; take `$H screenshot -RunDir "$RUN" -Out settings-dark.png` showing
  the dark theme with 深色 selected, save the tree as
  `settings-dark.a11y.json`, then `$H seal -RunDir "$RUN"`. Do not assert on
  window geometry fields, which the app rewrites itself.
- The selected radio (`浅色` in the seed) exposes no `click` action in AT-SPI;
  pick an unselected value when proving a switch.

## Gotchas

- `winapp ui invoke` fails on the Settings sidebar rows (`内核`, `系统集成`,
  `DNS`, `网络与测速`, `外观`, `启动与窗口`, `流量统计`, `快捷键`,
  `关于`) with "does not support any invoke pattern"; use
  `winapp ui click` for them. Top-level tab `设置`, the appearance radios and
  the switches use `SelectionItemPattern`/`TogglePattern` and accept `invoke`.
- GPUI redraws asynchronously. Run `winapp ui wait-for` for a control that only
  exists on the target pane before the next action; an immediate inspect or
  `invoke` can still hit the previous page.
- Each setting dialog carries the label of the edited field (`混合代理端口`,
  `外部控制端口`, `控制密钥`, `出站接口名`, `自动更新间隔`, `排除域名`,
  `Hosts 覆写`, `DNS 劫持`, `测速链接`, `延迟测试超时`, `User-Agent` or a
  DNS override label such as `名称服务器`, `Fake-IP 范围`, `Fake-IP TTL` or
  `Fallback IP-CIDR`); re-inspect after opening to get its fresh slug.
  Validation errors stay in the dialog with `取消`/`保存` visible. The secret
  field is not masked in the UIA value.
- With `external_control` off (the default), `runtime.yaml` must not contain the
  configured controller port or secret: its `external-controller` is a random
  loopback port and its `secret` is a 32-hex random string, while the
  configured port refuses connections from an external client. Only with
  `external_control` on does `runtime.yaml` use `127.0.0.1:<controller_port>`
  and the configured secret.
- `关闭按钮最小化到托盘` is seeded `[off]`. Turning it on makes the window
  hide instead of exit on close; `stop` handles that by recorded PID, but do
  not leave it on without intent.
- Do not click `系统代理`, `TUN 模式`, `开机自启动`, `静默启动`, `更新`,
  `卸载`, `检查更新`, `打开数据目录`, `导出备份` or `导入备份` in an isolation
  smoke run: they write real registry/system proxy/TUN/autostart state, need
  UAC, touch the network, or open native file dialogs. Test them only with a
  journey that states how it restores the OS and verifies the side effect.
- `自动启动内核` in UI settings is a saved preference in guest appdata; a new
  `launch` replaces guest appdata from the seed, but toggling it on during a
  run makes any app restart in that guest start a kernel. Re-enable only with
  intent.
- Starting a kernel writes `runtime.yaml` and may extract the debug fallback
  kernel to guest `%APPDATA%\myhomo\bin`; the seed ports keep it away from the
  host's real kernel on 7890/19090. Never start it while the Helper is
  current (`系统集成` shows `已就绪`): `run_start` then routes the kernel
  through the real service. When the pane shows `需更新` instead, the probe
  is ready-but-not-current and the kernel starts as a direct child in the
  guest scratch data dir; confirm the seeded ports are free, TUN stays off, and
  the `concord` child's parent is `$AppPid` in the guest before driving further.
- Window geometry fields in `settings.json` change on close and during runs;
  diff only the fields owned by the journey.
