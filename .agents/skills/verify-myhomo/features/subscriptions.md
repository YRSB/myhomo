# Subscriptions

Subscriptions are remote links or local YAML config files imported into the
app. Each profile is stored under the verification data directory, can be
applied as the active config, edited or updated, and can be viewed alongside
the generated runtime config.

## Sub-features

- `subs-empty` shows `还没有订阅或本地配置` / `无配置时内核以直连运行。`.
- `subs-import-remote` opens the 导入订阅 dialog (`订阅链接`, `取消`, `导入`).
- `subs-import-local` opens the 导入本地配置 dialog (`配置文件路径`, `浏览`,
  `取消`, `导入`), copies a valid local YAML and adds a `本地配置` entry.
- `subs-apply` selects an entry for use (`应用` on a non-active entry and the
  active marker once selected).
- `subs-view-edit` opens `查看与编辑配置` with a YAML editor (`编辑`, `保存`,
  `取消`, `返回订阅`).
- `subs-update` refreshes a remote subscription (`更新订阅`).
- `subs-delete` removes a profile after confirmation (`删除本地配置` /
  `删除订阅`).
- `subs-providers` opens `配置提供者` listing proxy providers only.
  Rule providers moved to the `提供者` sub-page of the rules page
  (`rules-providers-tab` in `rules.md`); they no longer appear here.
- `subs-runtime` opens `运行时配置` showing the generated runtime YAML.

## How to get to it (user POV)

- Choose `订阅` in the main navigation rail.
- Top-right buttons: `导入订阅`, `导入本地配置`.
- Row actions: `查看与编辑配置`, `自动更新设置`, `更新订阅` (remote only),
  `删除本地配置`/`删除订阅`, and `应用` when the row is not active.
- Bottom list entries under `配置与提供者`: `配置提供者`, `运行时配置`.

## Driving it with winapp ui

Preconditions:

- Baseline instance launched and doctor passed; no profiles exist.
- The fixture `.agents/skills/verify-myhomo/fixtures/sample-local.yaml` is a
  valid single-proxy config with one proxy group and one `MATCH` rule.
  `fixtures/sample-rule-provider.yaml` adds an http `rule-providers` entry
  (`verify-block`, loopback URL served from `fixtures/verify-block.yaml` on
  port 38912) for the rules-page providers tab journey; see `rules.md` for
  the server and proxy-env caveats.

- **Open Subscriptions.** Run `winapp ui invoke "订阅" -a $AppPid`; then
  `winapp ui wait-for "导入本地配置" -a $AppPid --timeout 5000`.
  `winapp ui inspect -a $AppPid --interactive` shows `导入订阅`,
  `导入本地配置`, `配置提供者` and `运行时配置`.
- **Import a local config.** Run `winapp ui invoke "导入本地配置" -a $AppPid`,
  `winapp ui wait-for "配置文件路径" -a $AppPid --timeout 5000`, and
  `winapp ui set-value "配置文件路径" "<repo>\\.agents\\skills\\verify-myhomo\\fixtures\\sample-local.yaml" -a $AppPid`.
  Then run `winapp ui invoke "导入" -a $AppPid` and wait for the dialog to close.
  Observable result: the profile row exposes `查看与编辑配置` and
  `删除本地配置`; `<runDir>\appdata\myhomo\profiles.json` contains an entry
  with `"kind": "local"`, `"name": "sample-local"`, `"url": ""`,
  `"proxies": 1`, `"auto_update": false`, and the copied file exists at
  `<runDir>\appdata\myhomo\profiles\<id>.yaml`. Capture a screenshot and a
  copy of `profiles.json` plus the copied YAML as evidence.
- **Open the editor.** Run `winapp ui click "查看与编辑配置" -a $AppPid`; wait for
  the view whose code editor is labelled `配置文件内容（YAML）` and whose
  actions include `编辑` / `返回订阅`. Click `编辑` to make the YAML editable;
  `保存` writes the edited text back and refreshes stats, `取消` discards the
  edit. A red validation message appears for invalid YAML or a config with no
  proxies/providers/groups.
- **Delete the profile.** Run `winapp ui click "删除本地配置" -a $AppPid`; inspect
  the confirmation dialog headed `删除本地配置？` and containing `取消` and
  `删除`. Click `取消` to back out; click `删除` only in a journey that intends
  deletion, then verify the row is gone and the matching YAML file was removed
  from `profiles/`.
- **Open 配置提供者.** Run `winapp ui click "配置提供者" -a $AppPid`; the view is
  headed `配置提供者`, subtitled `proxy-providers`, and lists only the
  proxy-provider section (`代理提供者 · N 个` with `更新` buttons, or the
  empty state `没有配置提供者` / the footnote
  `当前配置没有代理提供者（proxy-providers）。`). No rule-provider section
  and no `规则提供者` heading appear here anymore; rule providers live on
  the rules page. Return with `winapp ui click "返回订阅" -a $AppPid`.
- **Open 运行时配置.** Run `winapp ui click "运行时配置" -a $AppPid`; the view is
  headed `运行时配置`, has `重新读取运行时配置`, and shows `runtime.yaml` when
  it exists. Immediately after import no runtime file exists, so expect
  `尚未生成运行时配置：启动内核或切换订阅后会自动生成 runtime.yaml。` until
  a kernel starts or a config reload runs.
- **Import a remote subscription (network).** Run
  `winapp ui invoke "导入订阅" -a $AppPid`, wait for `订阅链接`, fill it with
  `winapp ui set-value "订阅链接" "<https url>" -a $AppPid`, and invoke `导入`.
  Only use a disposable test URL; a failure is shown inside the dialog and
  must be reported, not treated as a pass.

## Gotchas

- The `浏览` button opens a native Windows file dialog. Prefer typing an
  absolute path into `配置文件路径` and invoking `导入`; do not automate the
  native dialog for ordinary local-import journeys.
- The imported fixture name is the file stem (`sample-local`); the id is
  generated with a timestamp (`p<hex>`), so do not hardcode the id. Read
  `profiles.json` to get it.
- Import generates `profiles/<id>.yaml` and `profiles.json`; it does not
  generate `runtime.yaml` until the kernel starts or config reloads.
- Remote import/update and `自动更新设置` need working network access and may
  hit real hosts. Use a local HTTP fixture only if the journey names one;
  never put personal subscription URLs in artifacts.
- Passing `proxies: []` alone still needs a valid top-level mapping; the
  fixture includes `proxy-groups` so it is accepted by
  `parse_profile_text` (`proxies`, `proxy-providers` or `proxy-groups`).
- Tab/pane transitions redraw asynchronously: always `wait-for` the page's
  unique control (`导入本地配置`, `刷新规则`, `日志设置`, etc.) before the
  next action.
- The row's `应用` button appears only when another profile is active; after
  the first import the new row is already active and shows the view/delete
  actions instead. Use two fixtures to verify switching.
