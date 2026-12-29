# Traffic usage

The Traffic usage page (`流量统计`) summarizes locally recorded traffic for the
current day or the last 7/30 days, with hourly and daily trends, per-node/app/
domain breakdowns, search and sorting, a 7-day drilldown for a selected entry,
CSV export and local data clearing. It is useful empty, with historical data
after the statistic was turned off, and while recording.

## Sub-features

- `usage-open` opens `流量统计` with the hero total, range selector, single
  `总流量` trend line with byte-scale Y-axis ticks (`0`, midpoint, peak) and a
  matching legend, breakdown controls and export/clear/settings actions.
- `usage-chart-hover` highlights the hovered chart column, dims the other
  columns, and shows a rich tooltip with its label, download, upload and total
  without a show/hide delay; the same behavior applies to hourly, daily and
  drilldown charts. Columns with zero traffic stay connected on the baseline
  and show `无流量`. For daily ranges that contain any data, every date in the
  window is plotted, so leading or missing days sit on the baseline as zero; a
  range with no data at all renders the page empty state instead of a chart.
  Today columns after the current hour break the line and show `暂无记录`.
- `usage-chart-select` clicks a main-chart column in the line chart to scope
  `流量明细` to that hour or date; clicking another column switches scope,
  clicking the same column again or `查看全部` restores the whole range. The
  selected column stays emphasized and the other data stays dimmed after the
  pointer leaves; hover previews another column while over it. Hour scoping
  uses per-hour breakdowns (schema v3); older v2
  hours show `该时段暂无明细` instead of fake rows.
- `usage-range` switches `今日` / `近 7 天` / `近 30 天`; the last 7/30 days also
  show `每日趋势` and `日均`, while `今日` compares `昨日同时段`.
- `usage-dimension` switches `节点` / `应用` / `域名` in the breakdown.
- `usage-search` filters breakdown rows by the `搜索名称` field (case-insensitive;
  searching `其他` also reveals the `其他` bucket).
- `usage-sort` changes row order through the `排序` dropdown: `总流量`, `下载`,
  `上传`, `名称`.
- `usage-drilldown` opens `「{name}」近 7 天` from a row's `趋势` button and
  closes it with `取消选择`. The dialog pads content 24dp and renders the
  total-traffic line with X-axis labels but without Y-axis tick labels.
- `usage-expand` shows the first 12 rows by default; a residual `其余 N 项` row
  exposes `展开全部`.
- `usage-compare` shows `较昨日同时段` / `较前 7 天` changes on the hero and a
  per-row `较前 7 天` change in the `近 7 天` view.
- `usage-empty` shows honest empty states for disabled statistics, proxy-only
  filtering that hides direct traffic, or no recorded traffic yet.
- `usage-disabled` keeps historical data visible with a `统计已关闭` status and
  a disabled banner when recording is turned off.
- `usage-legacy` shows an info notice when the selected range contains legacy
  data without hourly or direct/proxy detail.
- `usage-export` exports the selected range as CSV through the `导出 CSV`
  button (disabled with zero range traffic; opens a native save dialog).
- `usage-clear` opens `清除流量统计？` and deletes local `usage.json` through
  `清除数据`.

## How to get to it (user POV)

- Choose `流量` in the main navigation rail.
- Top of the page: `导出 CSV`, `清除数据` and the icon-only `设置` button
  (opens Settings at the `流量统计` pane; its tooltip reads `设置`).
- Page body: summary hero and status line (`正在记录` / `统计已关闭`), range
  selector `统计范围` (`今日` default, `近 7 天`, `近 30 天`), trend card, and
  `流量明细` breakdown with `统计维度`, `搜索名称`, `排序`.
- Each named breakdown row has a `趋势` button; the drilldown shows
  `「{name}」近 7 天` with `近 7 天走势`, a 7-point line chart, total, peak and
  `取消选择`.
- Settings → `流量统计` contains `记录流量统计` and
  `仅统计代理流量` switches.

## Driving it with winapp ui

Preconditions:

- Baseline instance launched by `verify-myhomo.ps1 launch` and passing
  `doctor`; `$AppPid` and `run.json` loaded as in `README.md`.
- Fresh seed has recording enabled (`traffic_statistics=true`), proxy-only off
  (`traffic_only_proxy=false`) and no `usage.json` yet, so the page starts
  empty; verify populated journeys with recorded traffic or a prepared guest
  `usage.json`. Capture guest `%APPDATA%\myhomo\usage.json` with `capture`;
  never seed the host's real `%APPDATA%\myhomo`.

- **Open usage.** Run `winapp ui invoke "流量" --on sandbox -a $AppPid` and
  `winapp ui wait-for "流量统计" --on sandbox -a $AppPid --timeout 5000`. Inspect with
  `winapp ui inspect --on sandbox -a $AppPid --interactive`: the page shows `导出 CSV`
  `[disabled]`, `清除数据` `[disabled]`, `设置`, status `正在记录`, range
  choices `今日`/`近 7 天`/`近 30 天` with `今日` selected, and the empty state
  `今日暂无流量记录` / `运行内核并产生流量后，会按节点、应用与域名汇总到本机。`
  Capture a screenshot and the inspect JSON.
- **Switch range.** With traffic present, run
  `winapp ui invoke "近 7 天" --on sandbox -a $AppPid` (fall back to `click` if the radio
  has no invoke pattern). The headline becomes `近 7 天 <bytes>`, the trend
  title becomes `每日趋势`, the x-axis labels are dates (`MM-DD`), and the hero
  adds `日均`. Run `winapp ui invoke "近 30 天" --on sandbox -a $AppPid`: headline is
  `近 30 天 <bytes>` and no comparison text is shown. Return to `今日`:
  trend title returns to `时段分布` and x labels are hours
  (`00:00`/`06:00`/`12:00`/`18:00`/`23:00`). Switching range clears any selected
  drilldown and collapsed/expanded row state.
- **Switch dimension.** In `流量明细`, run `winapp ui invoke "应用" --on sandbox -a $AppPid`
  then `winapp ui invoke "域名" --on sandbox -a $AppPid` (or `click` if needed). Row names
  and `其他` availability change for the chosen dimension; `节点` restores
  node names. Capture a screenshot when the selected radio state matters,
  because the inspect JSON may not expose it.
- **Search.** Run `winapp ui set-value "搜索名称" "<term>" --on sandbox -a $AppPid`; matching
  rows narrow by name (case-insensitive). The footnote reads
  `匹配 <n> 项 · 合计 <bytes>`. Search a nonsense term and verify the empty
  state `没有匹配的条目` / `调整搜索关键词或切换维度。`; clear the field to
  restore the default rows. Searching `其他` reveals the `其他` row when that
  bucket has traffic.
- **Sort.** The dropdown is visibly labelled `排序` and exposes the `排序`
  combo box. Click it (`winapp ui click "排序" --on sandbox -a $AppPid`), then choose
  `下载`, `上传`, `名称` or `总流量`. Observe row order and re-inspect
  the dropdown value; for `名称` rows are sorted case-insensitively. The menu
  closes on selection and also closes when navigating away.
- **Filter by column.** Click a nonzero column in the main line chart (use the
  column bounds from `winapp ui inspect --json --depth 18 --on sandbox -a $AppPid` or a known screenshot
  point). Verify `已筛选：时段 HH:00` or `已筛选：日期 YYYY-MM-DD` and
  `查看全部` appear above the breakdown, and row amounts re-scope. Click
  another column: the label and rows switch. Click the same column again: the
  filter row disappears and full-range rows return. Switching range clears the
  filter. Hover a column and verify other data fades and the tooltip appears
  after a short dwell; moving off the chart removes the tooltip and restores
  the chart.
- **Drilldown.** On a named row click its `趋势` button (locate the row's button
  by fresh slug from `winapp ui inspect --on sandbox -a $AppPid --interactive` when several
  rows share the label). Verify a section `「<name>」近 7 天` appears with
  `近 7 天走势`, a 7-point line chart, `合计 <bytes>` and `峰值 <MM-DD> · <bytes>` regardless
  of the selected range. Click `取消选择` and verify the section disappears.
- **Expand all.** With more than 12 named entries and the query empty, the list
  shows a residual row `其余 <n> 项` with `展开全部`. Click `展开全部`; the
  residual row disappears and all entries are listed, with `其他` still last
  when present. Changing range resets the list to collapsed.
- **Export CSV.** With nonzero range traffic, `导出 CSV` is enabled. Click it
  (`winapp ui click "导出 CSV" --on sandbox -a $AppPid`); it opens a native Windows save
  dialog prefilled `myhomo-usage-<YYYY-MM-DD>.csv`. Do not automate the native
  dialog unless the journey explicitly covers export; otherwise report it as
  opened and not completed. With zero range traffic the button is disabled.
- **Clear data.** With any recorded traffic, click `清除数据`; a modal
  `清除流量统计？` appears with `取消` and `清除`. Click `取消`: the dialog
  closes and `usage.json` plus the page totals are unchanged. Open it again and
  click `清除`: the page returns to the empty state, `usage.json` no longer
  holds old days, snackbar `流量统计已清空` appears, `清除数据` becomes
  disabled and `导出 CSV` is disabled. Recording stays enabled, so new traffic
  can still be recorded afterwards. Capture guest `usage.json` with `capture`
  and read the host artifact; never read or write data outside the Sandbox
  guest scratch.
- **Proxy-only view and disabled banner.** In Settings → `流量统计` toggle
  `仅统计代理流量` on with `winapp ui invoke "仅统计代理流量" --on sandbox -a $AppPid`; wait
  for `"traffic_only_proxy": true` in `settings.json`. Return to `流量`: the
  hero lede shows `· 仅代理`; if all traffic in range was direct or
  unrecognized, the page shows the empty state detail
  `当前范围内流量均来自直连或未识别连接；可在设置中关闭「仅统计代理流量」查看全部。`
  while the all-traffic history still exists in `usage.json`. Turn the switch
  back off to restore. Toggle `记录流量统计` off: wait for
  `"traffic_statistics": false`; the page shows status `统计已关闭` and the
  banner `流量统计已关闭，开启后开始记录新的流量；此前数据仍保留。` Historical
  days remain visible. Toggle back on before leaving the journey.
- **Disabled empty state.** With recording off and no recorded traffic, the
  page shows `今日暂无流量记录` with detail
  `可在设置 → 流量统计中开启流量统计。` plus the disabled banner.
- **Legacy notice.** With a legacy day (schema v1 migrated data) in the
  selected range, the page shows the info banner
  `所选范围包含旧版数据：旧版按当时开关记录，未记录小时分布，也无法重新区分直连与代理。`
  In `今日`, legacy data with no hourly buckets shows
  `该日数据来自旧版本，未记录小时分布。` instead of the trend chart.
- **Evidence.** Capture UIA inspect JSON + screenshot for each state, capture
  `usage.json` from guest appdata for clear/export proof, and capture/diff
  `settings.json` for `traffic_only_proxy` and `traffic_statistics`. Finish the
  sequence with `winapp ui yield --on sandbox`.

## Gotchas

- The seed starts with no traffic; populated states (trend lines, breakdown
  rows, `趋势`, `展开全部`, `导出 CSV`, `清除数据`) require recorded data or a
  prepared guest `usage.json`. Do not fabricate UI proof from the empty
  state.
- `导出 CSV` and `清除数据` are intentionally disabled when their relevant
  totals are zero. Restore a populated isolated run or record traffic before
  claiming those controls are unreachable.
- `导出 CSV` opens a native Windows save dialog; automate it only in a journey
  that owns the dialog and verifies the written CSV, otherwise report the
  button as opening the dialog and stop there.
- `清除数据` is irreversible for guest `usage.json`; it does not reset the
  live tracking baseline, so new traffic continues to record when
  `记录流量统计` is on. Confirm the dialog copy `清除流量统计？` and use the
  isolated guest run only.
- `统计已关闭` does not hide history: disabled days remain visible and the
  disabled banner stays above them. The `近 7 天` comparison needs yesterday's
  hourly data, so legacy or missing prior days show `暂无数据` / `无可比数据`
  rather than a percentage.
- The breakdown row buttons share the accessible label `趋势`; disambiguate
  row buttons from a fresh `inspect` snapshot instead of assuming the first
  match. The `其他` row and `其余 N 项` row do not have `趋势`.
- Range selection resets both `展开全部` and the drilldown; dimension changes
  may make an existing selection unresolvable so its drilldown disappears
  without clearing immediately.
- GPUI redraws asynchronously; after invoking a range/dimension/sort/search
  control run `winapp ui wait-for <label> --on sandbox -a $AppPid` for a
  resulting label (for example `每日趋势`, `时段分布`, or `没有匹配的条目`)
  before inspecting or capturing.
- UIA may accept `invoke` on a control that is scrolled outside the window
  (for example `仅统计代理流量`, `展开全部`, or a range radio) and return success
  without changing state. Scroll the page first with
  `winapp ui scroll "搜索名称" --wheel -N --on sandbox -a $AppPid` (positive `N` moves up) until the
  control's bounds are inside the window, then invoke it and check the visible
  result.
- In the proxy-only view, `其他` contains traffic whose direct/proxy origin was
  not sampled. It remains in the total and is called out by a footnote; the
  proxy-only empty state only appears when that range total is exactly zero.
