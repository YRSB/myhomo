---
name: verify-myhomo
description: "Launch myhomo (GPUI Windows desktop app) under an isolated APPDATA profile and drive it like a user through winapp UI Automation, prove mapped features with UI plus on-disk evidence, and clean up. Use when asked to verify a change in this repo, prove UI behavior, run /verify-myhomo, or exercise a feature from features/."
---

# Verify myhomo

This skill runs the real `myhomo.exe` desktop app, drives it through Windows UI
Automation with the `winapp ui` CLI, and keeps proof artifacts under
`target/verify-runs/<run>/artifacts/`. It never drives the user's installed
copy in `C:\Program Files\myhomo` and never uses the real `%APPDATA%\myhomo`.

The primary surface is the GPUI desktop window. The repo also builds a Linux
binary, but the harness below is Windows-only (verified with PowerShell 7.7,
`winapp` 0.9.0, Rust 1.100.1). The repo's existing unit tests live in
`src/**/mod tests` and run with `cargo test --locked`; they are not a substitute
for driving the UI.

## Launch

Run from the repository root with PowerShell 7:

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch
```

The helper:

1. Runs `cargo build --locked --bin myhomo` (about a minute on a cold debug
   build; pass `-SkipBuild` only when `target\debug\myhomo.exe` is already fresh
   for the current source).
2. Creates `target/verify-runs/<yyyyMMdd-HHmmss>/` (or `-RunDir <path>`), with
   `artifacts/`, `pid.txt`, `run.json`, and `appdata/myhomo/settings.json`.
3. Starts `target\debug\myhomo.exe` with `APPDATA=<runDir>\appdata`, waits for
   the main window titled `myhomo`, and prints:

```text
RUN_DIR=<runDir>
PID=<pid>
APPDATA=<runDir>\appdata
ARTIFACTS=<runDir>\artifacts
```

Why the seed file exists: a first launch with default settings would start the
Concord kernel (`auto_start: true`), check GitHub for updates, register global
hotkeys, keep a tray icon, and hide on close. Verification scaffolding seeds
`settings.json` with:

```json
{
  "auto_start": false,
  "check_updates_on_startup": false,
  "auto_launch": false,
  "silent_launch": false,
  "hotkeys_enabled": false,
  "system_proxy": false,
  "tun": false,
  "close_to_tray": false,
  "follow_system": false,
  "dark": false,
  "pure_black": false,
  "theme": 0,
  "rail_expanded": false,
  "mixed_port": 38910,
  "controller_port": 38911,
  "secret": "verify-secret",
  "selected_profile": null
}
```

The nonstandard `38910`/`38911` ports keep an isolated kernel away from the
real app's defaults (`7890`/`19090`). `close_to_tray: false` makes closing the
window exit cleanly. The app has no single-instance lock, so several isolated
instances can coexist; always target the recorded PID.

Never launch `myhomo.exe` without the `APPDATA` override for verification. Do
not run the installed binary.

## Doctor

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 doctor -RunDir <runDir>
```

Read-only check that answers whether the instance is worth driving. It checks
`run.json` ownership, that the recorded PID exists and still points at the
launched executable, that the executable SHA-256 matches launch time, that the
window title is `myhomo`, that the process answers, that `winapp ui status -a
<AppPid>` connects, that the isolated `settings.json` exists, and reports any
`concord` child process. Run it before the first drive and again after any
surprising failure or failed drive. It exits nonzero with `FAIL:` lines when the
instance is stale or broken.

## Drive

Load the recorded identity once per shell:

```powershell
$run = Get-Content <runDir>\run.json -Raw | ConvertFrom-Json
$AppPid = $run.pid
$env:WINAPP_UI_WORKFLOW_ID = $run.workflowId
```

In Git Bash:

```bash
RUN_DIR=<runDir>
AppPid=$(tr -d '\r\n' < "$RUN_DIR/pid.txt")
export WINAPP_UI_WORKFLOW_ID="verify-myhomo-$AppPid"
```

Examples call the recorded app PID `$AppPid` because `$PID` is a read-only
automatic variable in PowerShell. Always pass `-a $AppPid` (not `-a myhomo`).
Commands:

- Read-only discovery: `winapp ui inspect -a $AppPid --interactive`,
  `winapp ui search <text> -a $AppPid`, `winapp ui list-windows -a $AppPid`,
  `winapp ui status -a $AppPid`. These do not wait for the desktop.
- Drive: `winapp ui invoke <selector> -a $AppPid` uses the control's UIA pattern
  (TabItems and radios use SelectionItemPattern; switches use TogglePattern;
  some buttons use InvokePattern). Use `winapp ui click <selector> -a $AppPid`
  when a custom GPUI button exposes no invoke pattern (the settings pane
  buttons `内核`/`系统集成`/`DNS`/`网络与测速`/`外观与编辑`/`启动与窗口`/`流量统计`/`快捷键`/`关于更新与备份` are like this).
- Text entry: `winapp ui set-value "<accessible name>" "<text>" -a $AppPid` for
  labeled edits; re-inspect if an edit has no name (port and delay dialogs).
- `winapp ui wait-for <selector> -a $AppPid --timeout 5000` after switching a
  top-level tab or opening a pane; GPUI redraws asynchronously and an immediate
  inspect can still show the previous page.
- Finish each logical UI sequence with `winapp ui yield`.

Before mutating anything, read the matching feature file in
`features/README.md`. Drive from the feature file's user path, not by writing
application state or calling internal helpers.

## Evidence

Every run keeps its artifacts in `<runDir>\artifacts\`. A proof needs the user
action, the visible result, and the on-disk side effect:

```powershell
# Before an action
winapp ui inspect -a $AppPid --json | Set-Content "<runDir>\artifacts\<feature>-before.uia.json" -Encoding utf8
Copy-Item $run.settings "<runDir>\artifacts\settings-before.json"
# Action
winapp ui invoke "深色" -a $AppPid
# After the action
winapp ui inspect -a $AppPid --json | Set-Content "<runDir>\artifacts\<feature>-after.uia.json" -Encoding utf8
winapp ui screenshot -a $AppPid --output "<runDir>\artifacts\<feature>-after.png"
Copy-Item $run.settings "<runDir>\artifacts\settings-after.json"
```

Proof standards:

- Exercise the real user path (button, radio, switch, dialog, typed input).
  Do not write `settings.json` or `profiles.json` after launch and call that a
  UI proof; only the initial launch seed is written outside the UI.
- Capture the action and the resulting state. A screenshot shows identity and
  visual change; a UIA snapshot/inspect output identifies controls and labels;
  a settings/`profiles.json` copy or diff proves persistence.
- Compare only the fields the journey owns. Window geometry writes
  `window_x`/`window_y`/`window_width`/`window_height` on close and can move
  during a run.
- If a journey's precondition is unreachable (missing kernel, offline network,
  Helper conflict), report it with the attempted command and unmet
  precondition. Never report a skipped path as verified through another path.
- Do not delete or overwrite proof artifacts during cleanup.

## Cleanup

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 stop -RunDir <runDir>
```

The helper closes the recorded window gracefully (`CloseMainWindow`, which
exits because `close_to_tray` is seeded false). If the window is hidden to the
tray or unresponsive after 6 seconds, it force-stops only the recorded PID and
reports the method. It snapshots children of that app PID before stopping and
force-stops only leftover `concord*` children of that PID. It then removes the
scratch `appdata` tree file by file and removes empty directories from the
deepest level up without recursive deletion. It never kills by process name,
never touches the real installed instance, and never deletes `artifacts/` or
`run.json`. After cleanup, verify:

```powershell
if (Get-Process -Id $AppPid -ErrorAction SilentlyContinue) { 'instance still alive' }
Get-ChildItem "<runDir>\artifacts"
```

## Helper script

`.agents/skills/verify-myhomo/scripts/verify-myhomo.ps1` is the only helper.
Its three subcommands are shown above (`launch`, `doctor`, `stop`); additional
parameters are `-RunDir <path>`, `-Exe <path>` and `-SkipBuild` on `launch`. A
valid local-import fixture is at `fixtures/sample-local.yaml`.

## Feature map

The maintained verification map is `features/README.md`:

- `features/settings.md` covers setting panes, appearance, kernel settings,
  system settings, DNS and about.
- `features/subscriptions.md` covers remote/local imports, applying, editing,
  deleting, providers, runtime config.
- `features/rules.md` covers the rules list, search, refresh and toggles.
- `features/logs.md` covers live logs, filters, search and log settings.
- `features/connections.md` covers live connections, sorting, search and
  connection settings.

## Limits

- This harness drives Windows only. On Linux the app supports X11/Wayland, but
  the repo has no automation harness and this skill has no Linux driver yet;
  report Linux UI verification as blocked rather than improvising.
- `launch` disables automatic kernel start, update checks, tray-on-close,
  global hotkeys, system proxy, TUN and startup registration. Journeys that
  need a running kernel must first satisfy the kernel-specific preconditions in
  `features/settings.md` (free private ports, no conflicting Helper service,
  and explicit teardown). TUN, system-proxy and Helper-install flows require
  administrator/UAC or change real OS state and are out of bounds for an
  isolated smoke run.
- Other running instances (including the user's installed `myhomo.exe`) and
  the real `%APPDATA%\myhomo` are not touched by the helper; leave them alone.
