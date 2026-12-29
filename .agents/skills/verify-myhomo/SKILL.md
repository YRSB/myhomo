---
name: verify-myhomo
description: "Launch myhomo (GPUI Windows desktop app) in Windows Sandbox with winapp, drive it like a user through winapp UI Automation with --on sandbox, prove mapped features with UI plus on-disk evidence pulled to the host, and clean up. Use when asked to verify a change in this repo, prove UI behavior, run /verify-myhomo, or exercise a feature from features/."
---

# Verify myhomo

This skill builds `myhomo.exe` on the host, deploys it into Windows Sandbox
through `winapp run --on sandbox`, drives the guest app from the host with
`winapp ui --on sandbox -a <guest pid>`, and keeps proof artifacts under the
host's `target-aux/verify-runs/<run>/artifacts/`. It never drives the user's
installed copy in `C:\Program Files\myhomo` and never uses the host's real
`%APPDATA%\myhomo`.

The primary surface is the GPUI desktop window. The repo also builds a Linux
binary, but this harness is Windows-only (verified with PowerShell 7.7,
`winapp` 0.9.0, Rust 1.100.1). The repo's existing unit tests live in
`src/**/mod tests` and run with `cargo test --locked`; they are not a substitute
for driving the UI.

## Sandbox rules and prerequisites

- Windows 11 24H2 or newer, hardware virtualization, and the Windows Sandbox
  feature/client ready. `winapp target snapshot sandbox --json` reports host
  prerequisites without creating a Sandbox.
- Never enable Windows features, restart Windows, or stop an existing Sandbox
  automatically. On a prerequisite error, report winapp's error and ask before
  elevation or restarting.
- One Windows Sandbox is shared by all apps and workflows. The helper reuses a
  running Sandbox and never stops it. Run one active myhomo verification at a
  time; `launch` refuses while another `myhomo` process is running in the guest.
- winapp's Sandbox channel is local loopback gRPC. If `HTTP_PROXY` or
  `HTTPS_PROXY` is set on the host, a bare `winapp target snapshot sandbox`
  fails with `sandbox_start_failed` even though the Sandbox itself is fine.
  Never diagnose the channel with a bare snapshot: run
  `verify-myhomo.ps1 preflight` first (exit 0 = ready, 2 = not started yet,
  where `sandbox_target_stale` simply means launch has not started it).
  The script merges `localhost,127.0.0.1,::1` into `NO_PROXY` for every
  subcommand; shells that call `winapp ui` directly must do the same merge.
- Builds remain on the host. Do not treat Windows Sandbox as build isolation.

## Launch

Run from the repository root with PowerShell 7:

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch
```

The helper:

1. Runs `cargo build --locked --bin myhomo` on the host (pass `-SkipBuild` only
   when `target\debug\myhomo.exe` is fresh for the current source; a custom
   `-Exe` skips the build).
2. Stages a loose-layout package under `target-aux\verify-sandbox\stage`:
   `myhomo.exe` plus the full MSVC set (`vcruntime140.dll`,
   `vcruntime140_1.dll`, `msvcp140.dll`, `msvcp140_1.dll`) copied from the
   host's `System32` (the Sandbox image does not ship the MSVC runtime) into
   the stage root and `stage\bin\`. The same four DLLs are pushed to the
   guest run dir and copied by guest `prepare` into guest
   `%APPDATA%\myhomo\bin\`, beside the embedded Concord the app extracts
   there — `msvcp140*` beside `myhomo.exe` alone is not enough for the
   settings-save validation path. A generated `Package.appxmanifest` when
   missing.
3. Runs `winapp run <stage> --on sandbox --no-launch --json` to reuse or start
   the Sandbox and deploy the package, then reads the guest `workRoot`. It
   pushes the guest helper, settings seed, and `.agents/skills/verify-myhomo/fixtures/`
   under `<workRoot>\verify-myhomo\<runId>\`, replaces guest
   `%APPDATA%\myhomo` from the seed (refusing if another `myhomo` is running),
   and runs `winapp run <stage> --on sandbox --detach --json`.
4. Waits up to 20 seconds for the guest `winapp ui status --on sandbox -a <pid>`
   to report a main window titled `myhomo`.
5. Creates the host run directory under `target-aux/verify-runs/<timestamp>/` (or
   `-RunDir <path>`) with `seed\myhomo\settings.json`, `artifacts\`,
   `run.json`, and `pid.txt`, then prints:

```text
RUN_DIR=<runDir>
PID=<guest pid>
WORKFLOW_ID=verify-myhomo-<guest pid>
UI_TARGET=--on sandbox -a <guest pid>
ARTIFACTS=<runDir>\artifacts
GUEST_APPDATA=<guest appdata path>
GUEST_FIXTURES=<guest fixtures path>
```

`run.json` records host paths (`runDir`, `artifacts`, `exe`, `exeSha256`,
`gitHead`, `stageDir`), the guest PID (`pid`), `workflowId`, `uiTargetArgs`, and
the guest paths (`guestWorkRoot`, `guestRunDir`, `guestFixtures`,
`guestAppdata`, `guestSettings`).

Why the seed file exists: a first launch with default settings would start the
Concord kernel (`auto_start: true`), check GitHub for updates, register global
hotkeys, keep a tray icon, and hide on close. Launch seeds the guest's
`%APPDATA%\myhomo\settings.json` with:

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
window exit cleanly. The guest `%APPDATA%\myhomo` is scratch state shared by
everything in this Sandbox: launch replaces it from the seed, and stop clears
it. Never launch the host's installed `myhomo.exe` for verification.

## Doctor

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 doctor -RunDir <runDir>
```

Answers whether the instance is worth driving. It checks the host metadata and
artifact directory, the host executable hash, that the Sandbox is running and
attached, that `winapp ui status --on sandbox -a <pid>` sees the titled main
window, that the guest helper sees a valid `settings.json` (rejecting
host-default ports 7890/19090, which mean guest state leaked from the host),
that the recorded guest PID exists, and warns about baseline flags or other
`myhomo` processes. Run it before the first drive and after any surprising
failure or failed drive. It exits nonzero with `FAIL:` lines when the instance
is stale or broken.

Snapshot input/capture flags are not the capability truth: the snapshot can
report ready while real `click` fails on a locked desktop, and can report
`sandbox_no_interactive_session` while UIA inspect/invoke and screenshots
still work. Doctor therefore probes for real and writes
`<runDir>\capabilities.json` with `uiInspect`, `pointerClick` (a
`winapp ui focus --on sandbox -a <pid>` probe), `capture` (a real probe
screenshot to `artifacts\doctor-probe.png`), `foreground`, `inputMode`
(`pointer` / `uia-only` / `none`), and the snapshot values for reference.
Desktop snapshot flags alone no longer fail doctor; `uiInspect=false` does.
A journey that needs real pointer input must check
`capabilities.pointerClick=true`; a `uia-only` run must say so in its proof
and never claim real clicks.

## Drive

Load the recorded identity once per shell:

```powershell
$run = Get-Content <runDir>\run.json -Raw | ConvertFrom-Json
$AppPid = $run.pid
$env:WINAPP_UI_WORKFLOW_ID = $run.workflowId
# Only needed when HTTP_PROXY/HTTPS_PROXY are set:
# $env:NO_PROXY = (@($env:NO_PROXY -split ',') + 'localhost','127.0.0.1','::1' | Where-Object { $_ } | Select-Object -Unique) -join ','
```

In Git Bash:

```bash
RUN_DIR=<runDir>
AppPid=$(tr -d '\r\n' < "$RUN_DIR/pid.txt")
export WINAPP_UI_WORKFLOW_ID="verify-myhomo-$AppPid"
```

Examples call the guest app PID `$AppPid`; always pass
`--on sandbox -a $AppPid` (never `-a myhomo`). `$AppPid` is a guest PID: never
use host `Get-Process`, `Stop-Process`, `Get-CimInstance Win32_Process`,
`CloseMainWindow`, or host `taskkill` on it. Use `winapp ui --on sandbox`,
`winapp target exec sandbox`, or the guest helper for guest operations.

Commands:

- Prefer the harness `drive` subcommand for every action:
  `verify-myhomo.ps1 drive -RunDir <runDir> -Selector <name-or-slug> [-UiAction auto|invoke|click|send-keys] [-ExpectText <text>] [-ResolveOnly]`.
  It resolves the selector against a fresh inspect, refuses zero or multiple
  matches (listing candidate slugs instead of guessing), scrolls into view
  and refuses still-offscreen targets, dispatches invoke for pattern-bearing
  controls and click/send-keys fallbacks for custom GPUI buttons, records
  the actual mode in   `DRIVE_RESULT=...` JSON, then `wait-for`s
  `-ExpectText` and re-inspects before succeeding. `-ResolveOnly` exercises
  resolution and visibility without acting. Raw `winapp ui` remains for
  read-only discovery and screenshot/inspect evidence capture.
- Scrolling GPUI pages: the containers expose no UIA ScrollItemPattern, so
  `--direction`/`scroll-into-view`/`drive` scrolling silently do nothing.
  Synthesized wheel only lands when targeted at an element whose bounds are
  inside the window; below-fold elements report unscrolled coordinates, so
  the wheel is delivered outside the window. Use a visible element's slug
  (for example the hero mode radio): `winapp ui scroll <slug> --on sandbox
  -a $AppPid --wheel -12`. Negative wheel counts scroll down; positive
  scrolls up and is a no-op at the top, which looks like failure. Verify by
  comparing a below-fold element's bounds before and after.
- Read-only discovery: `winapp ui inspect --on sandbox -a $AppPid --interactive`,
  `winapp ui search <text> --on sandbox -a $AppPid`,
  `winapp ui list-windows --on sandbox -a $AppPid`,
  `winapp ui status --on sandbox -a $AppPid`. These do not wait for the
  desktop.
- The seed starts with the navigation rail collapsed. If `展开导航栏` is
  present, invoke it before switching top-level tabs; invoking `设置` while the
  rail stayed collapsed did not navigate.
- Drive: `winapp ui invoke <selector> --on sandbox -a $AppPid` uses the
  control's UIA pattern (TabItems and radios use SelectionItemPattern; switches
  use TogglePattern; some buttons use InvokePattern). Use
  `winapp ui click <selector> --on sandbox -a $AppPid` when a custom GPUI
  button exposes no invoke pattern (the settings pane buttons
  `内核`/`系统集成`/`DNS`/`网络与测速`/`外观与编辑`/`启动与窗口`/`流量统计`/`快捷键`/`关于更新与备份`
  are like this).
- If the host desktop is locked, `winapp ui click`/`focus` fail with "No
  interactive desktop is available"; trust doctor's probed
  `capabilities.pointerClick=false` / `inputMode=uia-only`, not snapshot
  flags (they can report ready in this state). UIA inspect/invoke and window
  screenshots still work, and `winapp ui send-keys enter --target "<custom button>" --on sandbox -a $AppPid`
  (default post-message transport) can activate a custom GPUI row. State in
  the proof that pointer input was unavailable; do not claim real pointer
  input.
- Text entry: `winapp ui set-value "<accessible name>" "<text>" --on sandbox -a $AppPid`
  for labeled edits; re-inspect if an edit has no name (port and delay
  dialogs).
- `winapp ui wait-for <selector> --on sandbox -a $AppPid --timeout 5000` after
  switching a top-level tab or opening a pane; GPUI redraws asynchronously and
  an immediate inspect can still show the previous page.
- Finish each logical UI sequence with `winapp ui yield --on sandbox`.

Before mutating anything, read the matching feature file in
`features/README.md`. Drive from the feature file's user path, not by writing
application state or calling internal helpers. Fixtures are available to the
guest under `$run.guestFixtures`; host paths are not visible to the guest app.
A loopback fixture server (port 38912) must run inside the guest, not on the
host.

## Evidence

Every run keeps its artifacts in the host's `<runDir>\artifacts\`. A proof needs
the user action, the visible result, and the on-disk side effect. Screenshots
and UIA snapshots written by host `winapp ui` land directly in `artifacts\`;
guest appdata files must be pulled with `capture`:

```powershell
$run = Get-Content <runDir>\run.json -Raw | ConvertFrom-Json
$AppPid = $run.pid
$env:WINAPP_UI_WORKFLOW_ID = $run.workflowId

# Before an action
winapp ui inspect --on sandbox -a $AppPid --json | Set-Content "<runDir>\artifacts\<feature>-before.uia.json" -Encoding utf8
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 capture -RunDir <runDir> -File settings.json -Out settings-before.json

# Action (after navigating to the control)
winapp ui invoke "<selector>" --on sandbox -a $AppPid

# After the action
winapp ui inspect --on sandbox -a $AppPid --json | Set-Content "<runDir>\artifacts\<feature>-after.uia.json" -Encoding utf8
winapp ui screenshot --on sandbox -a $AppPid -o "<runDir>\artifacts\<feature>-after.png"
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 capture -RunDir <runDir> -File settings.json -Out settings-after.json
```

`capture` copies a guest file or directory relative to guest
`%APPDATA%\myhomo` (`settings.json`, `profiles.json`, `profiles/<id>.yaml`,
`runtime.yaml`, `concord.log`, ...) to `<runDir>\artifacts\<Out>`; `-Out`
defaults to `-File`, and both must be relative paths without `..`. It is the
only supported way to read guest appdata from the host.

Proof standards:

- Exercise the real user path (button, radio, switch, dialog, typed input).
  Do not write guest `settings.json` or `profiles.json` after launch and call
  that a UI proof; only the launch seed is written outside the UI.
- Capture the action and the resulting state. A screenshot shows identity and
  visual change; a UIA snapshot/inspect output identifies controls and labels;
  a captured `settings.json`/`profiles.json` copy or diff proves persistence.
- Compare only the fields the journey owns. Window geometry writes
  `window_x`/`window_y`/`window_width`/`window_height` on close and can move
  during a run.
- If a journey's precondition is unreachable (missing kernel, offline network,
  Helper conflict, guest-only fixture server absent), report it with the
  attempted command and unmet precondition. Never report a skipped path as
  verified through another path.
- `verify-myhomo.ps1 seal -RunDir <runDir>` writes `<runDir>\proof.json`
  (artifact inventory, counts, `inputMode` from capabilities) and requires
  at least one screenshot, one `*.uia.json`, and one non-UIA capture JSON in
  `artifacts\`. It exits nonzero naming what is missing. `stop` runs the
  same assessment non-fatally and records `proofComplete`/`proofMissing` in
  `run.json`; never report a run with `proofComplete=false` as verified.
- Do not delete or overwrite proof artifacts during cleanup.

## Cleanup

```powershell
pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 stop -RunDir <runDir>
```

The helper first reads `winapp target snapshot sandbox --json` so it does not
start a stopped Sandbox. If the Sandbox is attached, it pushes the guest helper
and:

- closes the recorded guest process gracefully (`CloseMainWindow` inside the
  guest), waits up to 6 seconds, and force-kills only the recorded guest PID if
  needed;
- snapshots children of that guest PID before closing and force-kills only
  leftover `concord*` children; other children are reported and left alone;
- removes guest `%APPDATA%\myhomo` only when no other `myhomo` process remains;
  otherwise it warns and keeps the shared appdata;
- updates `run.json` with `stoppedAt`, `stopMethod`,
  `killedLeftoverChildren`, `childWarnings`, `remainingMyhomoPids`, and
  `guestAppdataCleaned`.

It never stops the Windows Sandbox, never kills by process name, and never
touches the host's installed copy or real host `%APPDATA%\myhomo`. It does not
delete `artifacts/` or `run.json`. After cleanup, verify in the guest and on
the host:

```powershell
$env:NO_PROXY = (@($env:NO_PROXY -split ',') + 'localhost','127.0.0.1','::1' | Where-Object { $_ } | Select-Object -Unique) -join ','
winapp target exec sandbox -- tasklist.exe /FI "IMAGENAME eq myhomo.exe" /FO CSV
Get-ChildItem "<runDir>\artifacts"
```

Require the recorded guest PID to be gone; if another `myhomo` process exists,
it belongs to another instance and stop leaves it alone. `stop` leaves the
development package from `target-aux\verify-sandbox\stage` registered in the
Sandbox; remove it explicitly with
`winapp unregister target-aux\verify-sandbox\stage --on sandbox` only when you need
the registration gone. The guest work directory
`<workRoot>\verify-myhomo\<runId>` is left in the Sandbox.

## Helper scripts

`.agents/skills/verify-myhomo/scripts/verify-myhomo.ps1` is the host helper with
eight subcommands: `preflight` (proxy-merged Sandbox channel + MSVC
prerequisites, exit 0 ready / 2 not-started / 1 channel failure), `launch`,
`doctor` (writes `capabilities.json`), `drive` (unique-selector UIA actions
with recorded mode), `fixture -RunDir <runDir> -FixtureFile <name>
[-FixturePort 38912]` (starts the loopback fixture server inside the guest
and self-checks it; the URL is guest-loopback only), `seal` (proof
completeness, see Evidence), `stop`, and
`capture -RunDir <runDir> [-File settings.json] [-Out <name>]`. Launch
parameters are `-RunDir <path>`, `-Exe <path>`, `-SkipBuild`, and `-SeedTun`. A
valid local-import fixture is at `fixtures/sample-local.yaml`; launch pushes the
fixtures directory to `$run.guestFixtures`.

`.agents/skills/verify-myhomo/scripts/verify-myhomo-guest.ps1` is pushed into
the Sandbox and invoked through `winapp target exec sandbox -- powershell.exe`
(the guest has Windows PowerShell 5, not `pwsh`). It implements guest-side
seed/reset, capture copy-out, process status, graceful stop, and cleanup.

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
- `features/usage.md` covers the traffic dashboard and usage journeys.

## Limits

- This harness requires Windows Sandbox on the host and drives only the
  Sandbox app. On Linux the app supports X11/Wayland, but the repo has no
  automation harness and this skill has no Linux driver yet; report Linux UI
  verification as blocked rather than improvising.
- The Sandbox is one shared environment: one user, desktop, appdata, and
  network share. Parallel myhomo verification runs are unsupported. The guest
  `%APPDATA%\myhomo` is scratch; another running `myhomo` blocks launch.
- The unpacked MSVC debug build needs the full VC runtime set
  (`vcruntime140*` and `msvcp140*`) in the guest; launch stages all four
  files from the host's `System32` beside the executable, in `stage\bin\`,
  and in the guest appdata `bin\` next to Concord. If the host lacks any of
  them, `preflight`/`launch` fails naming the file instead of trying to
  install anything in the guest.
- `launch` disables automatic kernel start, update checks, tray-on-close,
  global hotkeys, system proxy, TUN, and startup registration. Journeys that
  need a running kernel must first satisfy the kernel-specific preconditions in
  `features/settings.md` inside the guest (free private ports, no conflicting
  Helper service, and explicit teardown). TUN, system-proxy and Helper-install
  flows require elevation or change real OS state and are out of bounds for an
  isolated smoke run.
- Loopback fixture servers and other guest-side services must be run inside the
  guest; the host's loopback is not the app's loopback. Use the `fixture`
  subcommand instead of hand-starting a server: it runs the server in the
  guest, verifies a guest-loopback GET (bytes + SHA-256), and `stop`/
  `cleanup` terminate only that recorded server PID.
- `winapp target snapshot sandbox` is read-only. The helper never enables
  Windows features, restarts Windows, or ends a Sandbox. Existing Sandbox state
  and unrelated apps are reused and left in place.
