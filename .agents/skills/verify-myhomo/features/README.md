# myhomo verification map

This directory is the maintained source for verifying the user-facing behavior
of myhomo. Read this index before driving the app, then use the matching
feature file as the recipe.

## Baseline preconditions

- Launch inside Windows Sandbox with
  `.agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch`.
- Every run gets its own host `target-aux/verify-runs/<run>/` with `artifacts/`
  and a seed; the app uses the Sandbox guest `%APPDATA%\myhomo`, which `launch`
  replaces from the seed and `stop` clears. Never drive the host's installed
  app or the real host `%APPDATA%\myhomo`.
- `launch` seeds `settings.json` with `auto_start=false`,
  `check_updates_on_startup=false`, `auto_launch=false`,
  `silent_launch=false`, `hotkeys_enabled=false`, `system_proxy=false`,
  `tun=false`, `close_to_tray=false`, fixed light theme, and private ports
  `38910`/`38911`.
- Run `preflight` before diagnosing the Sandbox channel (bare
  `winapp target snapshot` fails under `HTTP_PROXY` with
  `sandbox_start_failed`; `sandbox_target_stale` just means not started).
  Run `doctor -RunDir <runDir>` and require `DOCTOR OK` plus
  `capabilities.json` with `uiInspect=true`. Snapshot input/capture flags
  are reference only: doctor probes real focus and a real screenshot.
  Pointer journeys additionally require `pointerClick=true`; otherwise the
  run is `inputMode=uia-only` and must be reported as such.
- Load the recorded guest PID as `$AppPid` (`$run.pid` in PowerShell,
  `AppPid=$(tr -d '\r\n' < <runDir>/pid.txt)` in Git Bash) and target commands
  with `--on sandbox -a $AppPid`, never `-a myhomo`. `$AppPid` is a guest PID:
  never use host `Get-Process`, `Stop-Process`, `Get-CimInstance Win32_Process`,
  or host `taskkill` on it. Do not name it `$PID` in PowerShell: `$PID` is a
  read-only automatic variable there.
- If `HTTP_PROXY`/`HTTPS_PROXY` are set, add `localhost,127.0.0.1,::1` to
  `NO_PROXY` in shells that call `winapp` directly; every helper subcommand
  (preflight/launch/doctor/drive/fixture/seal/stop/capture) merges those
  values itself. Guest identity comes only from `run.json`/`pid.txt`
  (doctor rejects mismatches and host-default ports 7890/19090 in guest
  settings); never hand-assemble a guest PID.
- Put proof artifacts under host `<runDir>\artifacts\`; cleanup keeps them.
  Guest appdata is read with `capture` below, not host filesystem paths.
- Fixtures are available to the guest app under `$run.guestFixtures`; host
  paths are not visible inside the Sandbox.

## Driving conventions

- Start every recipe from the baseline state unless its preconditions say
  otherwise.
- Every `winapp ui` command in a recipe runs in the Sandbox; always pass
  `--on sandbox -a $AppPid` (the commands below include it).
- The seed starts with the nav rail collapsed. If `展开导航栏` is present,
  invoke it before switching top-level tabs; `设置` invoked while collapsed did
  not navigate in the Sandbox.
- Prefer `verify-myhomo.ps1 drive -RunDir <runDir> -Selector <name-or-slug>`
  for actions: it refuses ambiguous (multi-match) and still-offscreen
  selectors instead of guessing, dispatches invoke vs click/send-keys by
  the control's UIA pattern, records the mode in `DRIVE_RESULT`, and with
  `-ExpectText` waits for the async redraw before reporting success. The
  invoke/click recipes below describe the same user paths; when a recipe
  says `invoke`/`click` for a selector, the equivalent `drive` call is the
  supported spelling.
- Use `winapp ui invoke --on sandbox -a $AppPid` for controls that expose a
  UIA pattern (top-level navigation TabItems, radio buttons, switches, labeled
  primary buttons) and `winapp ui click --on sandbox -a $AppPid` for custom GPUI
  buttons that report no invoke pattern (settings pane rows such as
  `外观与编辑`, and some toolbars).
- If the host desktop is locked, `click`/`focus` fail with "No interactive
  desktop is available"; doctor's `capabilities.pointerClick` probe reports
  this truthfully (`inputMode=uia-only`) regardless of snapshot flags. UIA
  inspect/invoke, window screenshots, and
  `winapp ui send-keys enter --target "<custom button>" --on sandbox -a $AppPid`
  (post-message) can still drive the UI; record that pointer input was
  unavailable.
- Use `winapp ui wait-for --on sandbox -a $AppPid` after a tab or pane change
  before the next action; GPUI redraws asynchronously.
- Check guest settings/profiles with
  `verify-myhomo.ps1 capture -RunDir <runDir> -File <name> [-Out <artifact>]`
  and read the host copy under `<runDir>\artifacts\`; never inspect or modify
  the host's real data directory. Loopback fixture servers must run in the
  guest: start them with
  `verify-myhomo.ps1 fixture -RunDir <runDir> -FixtureFile <name>`, which
  serves the guest fixtures dir on 127.0.0.1:38912 inside the Sandbox and
  self-checks the GET. Never start a fixture server on the host loopback
  for the guest app.
- Set `WINAPP_UI_WORKFLOW_ID` from `run.json` (`verify-myhomo-<AppPid>`) and finish
  each sequence with `winapp ui yield --on sandbox`.
- Restore any mutated setting through the UI or use a fresh run. Do not remove
  proof artifacts during cleanup.

## Proof and skip reporting

- Capture the user action and the resulting state, not only the final screen.
- UI proof includes a UIA snapshot
  (`winapp ui inspect --on sandbox -a $AppPid --json`) and a screenshot with
  the app identity visible.
- Persisted-setting proof includes a host copy of `settings.json` (or
  `profiles.json` / copied profile files) captured before and after, and a diff
  of the fields the journey owns. Window geometry fields can change on close.
- File/mutation proof includes a read-only second view of the stored value
  (for example `profiles.json` plus `profiles/<id>.yaml`), both captured from
  the guest.
- Finish with `verify-myhomo.ps1 seal -RunDir <runDir>`: it writes
  `proof.json` and requires screenshot + `*.uia.json` + capture JSON in
  `artifacts\`, exiting nonzero naming anything missing. `stop` records
  `proofComplete` in `run.json`; a run with `proofComplete=false` (e.g. a
  lone data file or screenshots only) is not verified, whatever its
  screenshots show.
- Record the feature ID and entry point used with every artifact.
- Report an unreachable path with the attempted command and the unmet
  precondition.
- Do not report a skipped entry point as verified through a different path.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the
user-visible behavior. It then uses exactly four H2 sections in this order.

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with winapp ui` starts with `Preconditions:` and uses labeled
   bullets that pair each user action with an exact command (with
   `--on sandbox -a $AppPid`) and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

Keep implementation details out of the map. Name only user paths, stable
handles, required state, commands, and observable proof.

## Features

- [Settings and appearance](./settings.md) covers the nine settings panes
  (kernel, system integration, DNS, network & speed test, appearance &
  editor, startup & window, traffic statistics, hotkeys, about/update/backup)
  and theme switching.
- [Subscriptions](./subscriptions.md) covers importing remote/local configs,
  applying, viewing/editing, deleting, providers and runtime config.
- [Rules](./rules.md) covers the rules list, auto-synced hit counts, rule
  providers, search, refresh and per-rule toggles.
- [Logs](./logs.md) covers the log stream, search, level/source filters, log
  settings and export.
- [Connections](./connections.md) covers the connection list, search, sorting,
  closing connections and connection settings.
- [Traffic usage](./usage.md) covers the traffic dashboard, range and dimension
  switches, search/sort, drilldown, CSV export, clearing and traffic settings.
