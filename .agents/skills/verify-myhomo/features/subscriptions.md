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
- `subs-config-fold` folds and unfolds YAML nodes by hierarchy in the config
  view/edit panel and in `运行时配置`: the header shows one mutually exclusive
  toggle, `全部折叠` while all YAML is expanded and `全部展开` once any node is
  folded; gutter chevrons sit on every foldable node, and the editor
  right-click menu offers `折叠此节点` / `展开此节点` plus the same mutually
  exclusive `全部折叠` or `全部展开`. Folding only changes what is shown; the
  editor text stays complete and `保存` without edits writes the original bytes
  unchanged.
- `subs-update` refreshes a remote subscription (`更新订阅`).
- `subs-delete` removes a profile after confirmation (`删除本地配置` /
  `删除订阅`).
- `subs-providers` shows the proxy-provider section (label `代理提供者`)
  inline on the subscriptions page itself, below the profile table, only
  when a profile exists, the kernel is running, and the current config has
  proxy-providers (or is still loading them); otherwise the whole section,
  including the `代理提供者` heading text, is absent. No `配置提供者`
  sub-page or list row remains. Rule providers live on the rules page
  (`rules-providers-tab` in `rules.md`); they are not shown here.
- `subs-provider-view` adds a `查看` action on remote HTTP proxy provider
  rows only (not on `File` providers). It opens a read-only YAML view of that
  provider's downloaded source config with the same fold controls as the
  config editor; no edit, save or re-download action is offered. When the
  source file has not been downloaded yet, the view shows a notice instead of
  the editor.
- `subs-runtime` opens `运行时配置` showing the generated runtime YAML,
  from the standalone `运行时配置` icon at the far end of the subscriptions
  title bar.

## How to get to it (user POV)

- Choose `订阅` in the main navigation rail.
- Top-right buttons: `导入订阅`, `导入本地配置`, then the `运行时配置`
  icon button at the far end of the title bar.
- Row actions: `查看与编辑配置`, `自动更新设置`, `更新订阅` (remote only),
  `删除本地配置`/`删除订阅`, and `应用` when the row is not active.
- Below the profile table, the inline `代理提供者` section.
- In the config view/edit panel and `运行时配置`: a single header toggle that
  reads `全部折叠` while everything is expanded and `全部展开` once any node is
  folded, gutter fold chevrons on foldable node lines, and the editor
  right-click menu (`折叠此节点` / `展开此节点` plus one of `全部折叠` /
  `全部展开` matching the current fold state).

## Driving it with winapp ui

Preconditions:

- Baseline instance launched and doctor passed; no profiles exist.
- Fixtures are pushed to the guest under `$run.guestFixtures`.
  `sample-local.yaml` is a valid single-proxy config with one proxy group and
  one `MATCH` rule. `sample-rule-provider.yaml` adds an http `rule-providers`
  entry (`verify-block`, loopback URL served from guest `verify-block.yaml` on
  port 38912) for the rules-page providers tab journey; see `rules.md` for
  the server and proxy-env caveats. `sample-proxy-provider.yaml` adds an http
  `proxy-providers` entry (`verify-proxy`, loopback URL
  `http://127.0.0.1:38912/verify-proxy.yaml` served from guest
  `verify-proxy.yaml`) plus a `select` group using it and one `MATCH` rule,
  for the inline proxy-providers journey below. Serve the guest fixtures
  directory inside the guest; the host's loopback is not the app's loopback.

- **Open Subscriptions.** Run `winapp ui invoke "订阅" --on sandbox -a $AppPid`; then
  `winapp ui wait-for "导入本地配置" --on sandbox -a $AppPid --timeout 5000`.
  `winapp ui inspect --on sandbox -a $AppPid --interactive` shows `导入订阅`,
  `导入本地配置` and `运行时配置`, and no `代理提供者`
  section at all: with no profiles the text `代理提供者` itself is absent.
- **Import a local config.** Run `winapp ui invoke "导入本地配置" --on sandbox -a $AppPid`,
  `winapp ui wait-for "配置文件路径" --on sandbox -a $AppPid --timeout 5000`, and
  `winapp ui set-value "配置文件路径" "<guestFixtures>\sample-local.yaml" --on sandbox -a $AppPid`.
  Then run `winapp ui invoke "导入" --on sandbox -a $AppPid` and wait for the dialog to close.
  Observable result: the profile row exposes `查看与编辑配置` and
  `删除本地配置`; capture guest `profiles.json` with
  `capture -RunDir <runDir> -File profiles.json -Out profiles-after.json` and
  the generated YAML with `capture -RunDir <runDir> -File profiles/<id>.yaml`.
  The captured `profiles.json` contains an entry with `"kind": "local"`,
  `"name": "sample-local"`, `"url": ""`, `"proxies": 1`,
  `"auto_update": false`, and the captured `profiles/<id>.yaml` exists.
  Capture a screenshot and these host artifact copies as evidence.
- **Open the editor.** Run `winapp ui click "查看与编辑配置" --on sandbox -a $AppPid`; wait for
  the view whose code editor is labelled `配置文件内容（YAML）` and whose
  actions include `编辑` / `返回订阅`. Click `编辑` to make the YAML editable;
  `保存` writes the edited text back and refreshes stats, `取消` discards the
  edit. A red validation message appears for invalid YAML or a config with no
  proxies/providers/groups.
- **Fold and unfold YAML (`subs-config-fold`).** Open `查看与编辑配置` for an
  imported `sample-local.yaml`. Opening loads the file with no folds, so the
  header shows `全部折叠` only and no `全部展开` (check the `Button` names from
  `winapp ui inspect --json`). The gutter shows unnamed `Button` chevrons
  (bounds from the same JSON; the first sits on the `proxies:` line);
  `winapp ui click --at <gutter-x>,<line-y>` on that chevron hides lines 3–8
  (`type`..`password`) and jumps line numbers 2 → 9. A partial fold already
  flips the header: `全部展开` appears and `全部折叠` is gone. Clicking
  `全部展开` restores every line and brings back `全部折叠`. Clicking header
  `全部折叠` folds every node (visible rows 1, 2, 9, 13, 15) and the header
  swaps to `全部展开` only. While folded,
  `winapp ui get-value "配置文件内容（YAML）"` still returns all 14 lines of
  YAML. Click `编辑`, then right-click on the `proxies:` text (`winapp ui click
  --at <text-x>,<line-y> --right`): while expanded the menu lists `折叠此节点`,
  `展开此节点`, and `全部折叠` but not `全部展开`. Clicking the menu's
  `全部折叠` (use its `MenuItem` center from the UIA JSON so it is the menu
  item, not the header button) folds everything and the header shows
  `全部展开` only. Reopening the menu now lists `全部展开` and not `全部折叠`;
  clicking it restores all lines and the header returns to `全部折叠`.
  `折叠此节点` / `展开此节点` still target the right-clicked line, and gutter
  chevrons fold/unfold in edit mode too. Save proof: with the text unedited,
  `winapp ui invoke "保存"` returns to view mode; capture
  `profiles/<id>.yaml` before and after with `capture` and compare sha256
  (byte-identical). `profiles.json` changes only `updated_at`. On
  `运行时配置`, the header likewise shows only `全部折叠` while nothing is
  folded.
- **Delete the profile.** Run `winapp ui click "删除本地配置" --on sandbox -a $AppPid`; inspect
  the confirmation dialog headed `删除本地配置？` and containing `取消` and
  `删除`. Click `取消` to back out; click `删除` only in a journey that intends
  deletion, then verify the row is gone and the matching YAML file was removed
  from `profiles/`.
- **Proxy providers inline.** The section under the profile table is absent
  entirely, heading text included, when there is no profile, when the kernel
  is stopped, or when the loaded current config has no proxy-providers:
  `代理提供者` does not appear on the page. While the running kernel is
  still loading providers it shows the `代理提供者` label with the footnote
  `正在加载提供者…`. No `配置提供者` row or
  sub-page exists, and no `规则提供者` heading appears here; rule providers
  live on the rules page. With a kernel already
  running, import `<guestFixtures>\sample-proxy-provider.yaml` (serve the
  guest fixtures directory inside the guest on port 38912 first, same server
  caveat as `rules.md`), apply it, and wait
  on the subscriptions page: the section reads `代理提供者` with a
  `verify-proxy` row and an `更新` button. If the kernel's loopback fetch
  is routed through a proxy from the environment and fails, the provider
  still registers and lists here with `0 个节点`, and an `更新` click then
  ends in a failure toast. Set `NO_PROXY` to include `127.0.0.1` before
  launching the app so the fetch stays direct; `更新` then succeeds and the
  row reads `1 个节点 · 更新于 刚刚`.
- **View a proxy provider's source (`subs-provider-view`).** With the
  applied config listing a remote HTTP provider, its row exposes a `查看`
  eye icon button alongside `更新`; a `File` provider row has no `查看`
  button. Before the kernel has fetched the provider, clicking `查看` opens a
  view headed with the provider
  name and the `只读` marker, showing `尚未下载代理提供者…的源配置文件，请先更新提供者。`
  rather than the editor. After `更新` succeeds, `查看` shows the downloaded
  YAML read-only (label `代理提供者源配置内容（YAML）`), with `全部折叠` /
  `全部展开` toggling to match the fold state and no `编辑` or `保存`. Clicking
  `返回订阅` returns to the subscriptions page.
- **Open 运行时配置.** Run `winapp ui invoke "运行时配置" --on sandbox -a $AppPid` (fall
  back to `click`); the icon sits at the far end of the subscriptions title
  bar and its UIA name is `运行时配置`. The view is
  headed `运行时配置`, has `重新读取运行时配置`, and shows `runtime.yaml` when
  it exists. Immediately after import no runtime file exists, so expect
  `尚未生成运行时配置：启动内核或切换订阅后会自动生成 runtime.yaml。` until
  a kernel starts or a config reload runs.
- **Import a remote subscription (network).** Run
  `winapp ui invoke "导入订阅" --on sandbox -a $AppPid`, wait for `订阅链接`, fill it with
  `winapp ui set-value "订阅链接" "<https url>" --on sandbox -a $AppPid`, and invoke `导入`.
  Only use a disposable test URL; a failure is shown inside the dialog and
  must be reported, not treated as a pass.

## Gotchas

- The `浏览` button opens a native Windows file dialog. Prefer typing the
  guest absolute path (`$run.guestFixtures\sample-local.yaml`) into
  `配置文件路径` and invoking `导入`; do not automate the native dialog for
  ordinary local-import journeys. Host paths are not visible in the guest.
- The imported fixture name is the file stem (`sample-local`); the id is
  generated with a timestamp (`p<hex>`), so do not hardcode the id. Capture
  `profiles.json` to read it.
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
- `保存` validates the config by running the embedded Concord kernel extracted
  to guest `%APPDATA%\myhomo\bin`; the Sandbox image lacks the MSVC runtime.
  Current `launch` stages the full set (`vcruntime140.dll`,
  `vcruntime140_1.dll`, `msvcp140.dll`, `msvcp140_1.dll`) into that guest
  `bin\` automatically — no manual `robocopy` step. (Runs launched before
  that staging existed needed the manual copy; without the DLLs validation
  hangs or reports `Concord 配置校验失败（退出码 Some(1)）`.)
- The header toggle and the open right-click menu carry the same label at the
  same time: both read `全部折叠` while expanded, both read `全部展开` once any
  node is folded. A selector click on that label can hit either one; take the
  `MenuItem` center from `inspect --json` to prove the menu item. The
  `折叠此节点` / `展开此节点` items target the right-clicked line, not the
  caret line.
- Gutter fold chevrons are unnamed `Button` elements in UIA; get their bounds
  from `inspect --json` or use the named header and menu controls.
