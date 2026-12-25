# Connections

The Connections page shows active kernel connections with traffic and process
details, supports multi-term search with exclusions, sorting, closing
connections, a connection detail side sheet, and a settings side sheet for
refresh cadence and exclude rules.

## Sub-features

- `conns-empty` shows `内核未运行` when no kernel is running, or
  `当前没有活动连接` / `新连接会在下次刷新时出现。` for a running kernel with
  zero connections.
- `conns-live` polls the kernel `/connections` endpoint at the configured
  interval and lists rows with target, process, rule and traffic.
- `conns-search` filters over target/process/rule/chains/address using
  space-separated terms; a leading `-` excludes.
- `conns-sort` opens the sort menu (`排序：开始时间` default) and
  `切换排序方向`.
- `conns-close` closes one connection or all connections (`关闭全部`,
  disabled with no active rows).
- `conns-detail` clicks a connection row to open the `连接详情` side sheet with
  live traffic and speeds, metadata, addresses, inbound, process and chains; it
  closes itself when that connection leaves the kernel list, and its text can
  be drag-selected and copied with Ctrl+C or `复制选中文本`.
- `conns-settings` toggles `连接设置` and opens the side sheet with `刷新频率`,
  `排除连接`, `排除规则`, `清空 DNS 缓存` and `清空 Fake-IP`.
- `conns-refresh` persists the selected refresh interval (`1 秒`, `1.5 秒`,
  `2 秒`, `5 秒`).

## How to get to it (user POV)

- Choose `连接` in the main navigation rail.
- Top bar: search field `搜索目标、进程、规则或节点`, sort trigger
  `排序：开始时间` (or current field), `切换排序方向`, `连接设置` and
  `关闭全部`.
- Click a connection row to open `连接详情`; the sheet's `关闭` button dismisses
  only the sheet.
- Side sheet from `连接设置`: `刷新频率` dropdown, `排除连接` switch,
  `排除规则` edit, `清空 DNS 缓存`, `清空 Fake-IP`.

## Driving it with winapp ui

Preconditions:

- Baseline instance launched and doctor passed.
- Read guest settings through `capture`; `settings.json` below is the captured
  guest copy.
- Live connection/search/sort proofs require a running isolated kernel and at
  least one active connection; complete kernel-start preconditions from
  `settings.md` first. Without a kernel, control presence and persisted
  settings are still checkable.

- **Open Connections.** Run `winapp ui invoke "连接" --on sandbox -a $AppPid` and
  `winapp ui wait-for "连接设置" --on sandbox -a $AppPid --timeout 5000`. Inspect with
  `winapp ui inspect --on sandbox -a $AppPid --interactive`: the tree shows the search edit
  `搜索目标、进程、规则或节点`, `排序：开始时间`, `切换排序方向`,
  `连接设置` `[off]` and `关闭全部` `[disabled]` with no kernel.
- **Open 连接设置.** Run `winapp ui invoke "连接设置" --on sandbox -a $AppPid`; wait for
  `winapp ui wait-for "刷新频率" --on sandbox -a $AppPid --timeout 5000`. Inspect shows the
  `刷新频率` combo (`1.5 秒` initially), `排除连接` `[off]`, `排除规则` edit,
  and `清空 DNS 缓存`/`清空 Fake-IP` `[disabled]` when no kernel runs.
- **Persist exclusion.** Toggle `winapp ui invoke "排除连接" --on sandbox -a $AppPid`; wait for
  `conns_hide_enabled` in `settings.json` to change. Set the rule with
  `winapp ui set-value "排除规则" "127.0.0.1" --on sandbox -a $AppPid`; wait for
  `"conns_hide_regex": "127.0.0.1"`.
- **Change refresh interval.** Click the `刷新频率` combo
  (`winapp ui click "刷新频率" --on sandbox -a $AppPid`), inspect the opened list and select
  one of `1 秒`, `1.5 秒`, `2 秒`, `5 秒` (for example `winapp ui click "2 秒" --on sandbox -a $AppPid`).
  Verify `"conns_refresh_ms": 2000` in `settings.json` (`1000`, `1500`, `2000`,
  `5000` for the four labels).
- **Search and sort (live data).** With connections visible, run
  `winapp ui set-value "搜索目标、进程、规则或节点" "<term>" --on sandbox -a $AppPid`; the row
  list narrows and the empty state becomes `当前没有活动连接` if nothing
  matches. Click `排序：开始时间` (label follows the current field), inspect the
  menu for fields such as `目标`, `进程`, `规则`, `代理链`, `网络类型`,
  `源地址`, `速度`, `总流量`, choose one, then toggle `切换排序方向` and observe
  row order change.
- **Close a connection (live data).** Each live row exposes a close control;
  `winapp ui inspect --on sandbox -a $AppPid --interactive` lists it. Invoke/click it and wait
  for the row/count to drop. `关闭全部` becomes enabled when rows exist; click
  it and verify the list reaches the empty state.
- **Open connection detail (live data).** With rows visible, click the row
  (`查看连接详情 <target>` in UIA) and wait for `连接详情`. The sheet shows the
  current traffic and smoothed speeds and refreshes on later polls. Click the
  sheet's `关闭` button: the sheet dismisses and the row stays. Click a row's
  `关闭连接` button: the connection disappears and no detail sheet opens. With a
  detail sheet open, remove that connection at the kernel; on the next poll the
  sheet closes itself.
- **Select and copy detail text.** Drag across a section title, row label or
  value to select it, then press Ctrl+C or right-click and choose
  `复制选中文本`; read the clipboard to verify the copied value (wrapped values
  copy without zero-width break hints).
- **Clear caches (live kernel).** With the kernel running, `清空 DNS 缓存` and
  `清空 Fake-IP` become enabled; click them and verify the controls return to
  their normal state. These require a live kernel; without one they stay
  disabled.
- **Evidence.** Capture UIA tree + screenshot, and for settings proof
  capture/diff `settings.json` for `conns_hide_enabled`, `conns_hide_regex` and
  `conns_refresh_ms`. Record whether a kernel was running for live assertions.

## Gotchas

- Without a running kernel there is no live list; all content-dependent steps
  (search results, sort outcome, close row, cache clearing) are unreachable.
  Report the unmet precondition rather than claiming a pass from the empty UI.
- The sort button label reflects the current field (`排序：开始时间` etc.);
  re-inspect before clicking after changing the sort field. `切换排序方向`
  toggles ascending/descending.
- Search tokens are split on whitespace and lower-cased; terms match across
  target, IP/port, process, network, kind, rule, rule payload and chains; a
  leading `-` excludes matches. Empty query shows all connections.
- `连接设置` is a side sheet over the window. Switching tabs closes it and
  resets transient `conns_refresh_open` state; finish sheet interactions before
  navigating away.
- `排除规则` is active only when `排除连接` is on and the regex is valid;
  invalid regexes do not filter and are reported in the UI.
- Refresh interval changes take effect on the monitor thread at its next
  interval check; verify via `settings.json` and the combo label, not by
  timing a poll by hand.
- The search/sort/close rows are drawn as custom list rows; only controls with
  accessible names are reachable by plain-text selectors. Use `inspect` to get
  fresh slugs for row buttons and the close control.
- Connection rows expose `查看连接详情 <target>`; the detail text is painted
  `SelectableText` and is not exposed to UIA, so prove selection and copy with
  mouse drag, clipboard read, and a screenshot. The detail sheet is a modal
  contained sheet and covers the list while open.
