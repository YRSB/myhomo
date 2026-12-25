# Logs

The Logs page shows kernel and app log lines (newest at the top), supports
searching and level/source filtering, and opens a settings sheet for regex
search, exclusion matching, retention size and export. It is useful both empty
(no kernel) and streaming live while a kernel runs.

## Sub-features

- `logs-empty` shows `暂无日志` / `启动内核后可用。` and `清空日志` disabled
  when no lines exist.
- `logs-live` streams lines from the running kernel's `/logs` websocket.
- `logs-search` filters by the `搜索日志` field; multiple words all match and a
  leading `-` excludes.
- `logs-level` filters by `全部` / `信息` / `警告` / `错误` / `调试`.
- `logs-source` filters by the `来源` dropdown (`全部` initially).
- `logs-pause` toggles `暂停日志` to stop/resume incoming lines.
- `logs-clear` clears the visible log list with `清空日志`.
- `logs-settings` opens the `日志设置` side sheet with `正则搜索`,
  `排除匹配`, `排除规则`, `日志保留条数` and `导出日志`.
- `logs-order` keeps newest lines at the top and preserves the count label
  (`0 条` when empty).

## How to get to it (user POV)

- Choose `日志` in the main navigation rail.
- Top bar: `来源`, `搜索日志`, level radios, `暂停日志`, `日志设置`.
- Side sheet opened by `日志设置`: switches and fields listed above plus
  `导出日志`.

## Driving it with winapp ui

Preconditions:

- Baseline instance launched and doctor passed; `PID`/`run.json` loaded.
- Empty-state and settings-persistence checks work with no kernel.
- Live log checks require a running isolated kernel and some log output.

- **Open Logs.** Run `winapp ui invoke "日志" --on sandbox -a $AppPid` and
  `winapp ui wait-for "日志设置" --on sandbox -a $AppPid --timeout 5000`. Inspect with
  `winapp ui inspect --on sandbox -a $AppPid --interactive`: the page shows the `来源`
  combo with value `全部`, the `搜索日志` edit, level radios `全部/信息/警告/错误/调试`,
  `暂停日志` `[off]`, `日志设置` `[off]` and `清空日志` `[disabled]`.
- **Change level filter.** Run `winapp ui invoke "错误" --on sandbox -a $AppPid` (and back to
  `winapp ui invoke "全部" --on sandbox -a $AppPid`). With live logs the visible lines/count
  change; without logs the empty state remains. Capture a screenshot when the
  selected state matters, because the UIA JSON does not expose the radio
  selection bit.
- **Search logs.** With live lines, run
  `winapp ui set-value "搜索日志" "<term>" --on sandbox -a $AppPid`; wait for the list/count to
  update. Multiple words are ANDed; prefix a word with `-` to exclude lines
  containing it. Without live logs the empty state stays.
- **Pause and resume.** Run `winapp ui invoke "暂停日志" --on sandbox -a $AppPid`; the button
  reports `[on]` and new live lines stop appearing. Invoke it again to resume.
- **Open 日志设置.** Run `winapp ui invoke "日志设置" --on sandbox -a $AppPid`; wait for
  `winapp ui wait-for "正则搜索" --on sandbox -a $AppPid --timeout 5000`. Just after switching
  the toggle shows `[on]`; the sheet exposes `正则搜索`, `排除匹配`,
  `排除规则`, `日志保留条数` (seed value `600`) and `导出日志`.
- **Persist regex search.** Run `winapp ui invoke "正则搜索" --on sandbox -a $AppPid`; wait
  until captured `settings.json` flips `"log_regex"` (seed `false` → `true`;
  capture with `capture -RunDir <runDir> -File settings.json -Out settings-after.json`).
  Toggle back to restore if the journey needs it.
- **Persist exclusion settings.** Run `winapp ui invoke "排除匹配" --on sandbox -a $AppPid`
  and wait for `"log_hide_enabled"` to change. Then run
  `winapp ui set-value "排除规则" "debug" --on sandbox -a $AppPid` and wait for
  `"log_hide_regex": "debug"` in `settings.json`.
- **Change retention size.** Run
  `winapp ui set-value "日志保留条数" "1200" --on sandbox -a $AppPid` and wait for
  `"log_limit": 1200`. A value outside `10–100000` is rejected with the
  message `请输入 10–100000 之间的整数` and does not change the setting.
- **Clear logs.** With lines present, click `winapp ui click "清空日志" --on sandbox -a $AppPid`;
  the list becomes empty and the count returns to `0 条`/`暂无日志`. With no
  lines the button is disabled.
- **Export logs.** Needs lines present; click `winapp ui click "导出日志" --on sandbox -a $AppPid`,
  which opens a native save dialog. Do not automate the dialog unless the
  journey is specifically about export; otherwise report it as not exercised.
- **Evidence.** Capture the UIA tree and screenshot for the visible state, and
  capture/diff `settings.json` for persisted settings. For live log assertions
  include the kernel-running precondition and screenshot showing the count.

## Gotchas

- Without a running kernel no lines arrive (`暂无日志` / `启动内核后可用。`);
  `清空日志`, `导出日志` and the `清空 DNS`/Fake-IP buttons are disabled and
  the search/level/source filters have nothing to act on.
- `日志设置` and its toggles use UIA TogglePattern (`[off]`/`[on]`), not a
  radio; `日志设置` closes on tab switch (`go` resets side-sheet flags).
- The regex/search distinction matters: `正则搜索` switches normal token
  search to regex for the search field; `排除匹配` enables the exclude field.
  Invalid regexes are reported inline and the previous matching behavior is
  kept; wait for either the error text or the settings change.
- The side-sheet `导出日志` opens a Windows file dialog and an empty list
  shows `暂无日志可导出`. Prefer skipping this button in UI smoke runs.
- A retention value is only persisted once it parses within 10–100000; typing
  an invalid value followed by blur may show an error without changing
  `settings.json`.
- Live logs arrive over the kernel websocket and may include interleaved
  app-side messages; assert on the presence/absence of specific terms or the
  level/source filter state, not on exact line ordering beyond newest-first.
- Wait for the page-specific control (`日志设置`) after navigating; GPUI
  redraw is asynchronous.
