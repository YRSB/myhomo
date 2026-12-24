# myhomo verification map

This directory is the maintained source for verifying the user-facing behavior
of myhomo. Read this index before driving the app, then use the matching
feature file as the recipe.

## Baseline preconditions

- Launch with `.agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch`.
- Every run gets its own `target/verify-runs/<run>/` and isolated
  `%APPDATA%` at `<runDir>\appdata`; never drive the real installed app or the
  real `%APPDATA%\myhomo`.
- `launch` seeds `settings.json` with `auto_start=false`,
  `check_updates_on_startup=false`, `auto_launch=false`,
  `silent_launch=false`, `hotkeys_enabled=false`, `system_proxy=false`,
  `tun=false`, `close_to_tray=false`, fixed light theme, and private ports
  `38910`/`38911`.
- Run `doctor -RunDir <runDir>` and require `DOCTOR OK`.
- Load the recorded app PID as `$AppPid` (`$run.pid` in PowerShell,
  `AppPid=$(tr -d '\r\n' < <runDir>/pid.txt)` in Git Bash) and target commands
  with `-a $AppPid`, never `-a myhomo`. Do not name it `$PID` in PowerShell:
  `$PID` is a read-only automatic variable there.
- Put proof artifacts under `<runDir>\artifacts\`; cleanup keeps them.

## Driving conventions

- Start every recipe from the baseline state unless its preconditions say
  otherwise.
- Use `winapp ui invoke` for controls that expose a UIA pattern (top-level
  navigation TabItems, radio buttons, switches, labeled primary buttons) and
  `winapp ui click` for custom GPUI buttons that report no invoke pattern
  (settings pane rows such as `外观与编辑`, and some toolbars).
- Use `winapp ui wait-for` after a tab or pane change before the next action;
  GPUI redraws asynchronously.
- Run terminal/file checks through the recorded `<runDir>` and isolated
  `appdata`; never inspect or modify the user's real data directory.
- Set `WINAPP_UI_WORKFLOW_ID` from `run.json` (`verify-myhomo-<AppPid>`) and finish
  each sequence with `winapp ui yield`.
- Restore any mutated setting through the UI or use a fresh run. Do not remove
  proof artifacts during cleanup.

## Proof and skip reporting

- Capture the user action and the resulting state, not only the final screen.
- UI proof includes a UIA snapshot (`winapp ui inspect --json`) and a
  screenshot with the app identity visible.
- Persisted-setting proof includes a copy of `settings.json` (or
  `profiles.json` / copied profile files) and a diff of the fields the journey
  owns. Window geometry fields can change on close.
- File/mutation proof includes a read-only second view of the stored value
  (for example `profiles.json` plus `profiles/<id>.yaml`).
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
   bullets that pair each user action with an exact command and observable
   result.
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
- [Rules](./rules.md) covers the rules list, search, refresh and per-rule
  toggles.
- [Logs](./logs.md) covers the log stream, search, level/source filters, log
  settings and export.
- [Connections](./connections.md) covers the connection list, search, sorting,
  closing connections and connection settings.
- [Traffic usage](./usage.md) covers the traffic dashboard, range and dimension
  switches, search/sort, drilldown, CSV export, clearing and traffic settings.
