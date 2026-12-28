# Rules

The Rules page lists the active routing rules loaded by a running kernel.
Users search rules or rule providers, refresh them, and temporarily disable
individual rules with the switch at the end of each row.

## Sub-features

- `rules-empty` shows `规则尚未加载` / `启动内核后可用。` when no kernel is
  running.
- `rules-list` renders `规则 · 共 N 条` with each rule's type/content, policy
  and hit count when the running config has no rule-providers. When it has
  rule-providers, the count text is replaced by a connected button group:
  `规则` plus `提供者`.
- `rules-auto-sync` keeps each rule row's `命中 N 次` text in step with the
  running kernel without pressing `刷新规则`; hit count changes appear within
  a few seconds while the kernel runs.
- `rules-providers-tab` switches the page body to the rule-provider list
  without a count heading; each row shows the provider's name,
  behavior/format/rule count and an `更新` button for non-inline providers.
  `规则` switches back. The group and the `提供者` sub-page exist only while
  the kernel reports loaded rule-providers for the running config.
- `rules-search` filters rules by 域名、类型或策略 and shows
  `规则 · 匹配 N / M 条` (without rule-providers) or a `匹配 N / M 条`
  caption next to the button group (with rule-providers), or
  `没有匹配的规则`. On the `提供者` sub-page, the search field placeholder
  is `搜索规则提供者`, filters providers by name/behavior/format/source, and
  shows `没有匹配的规则提供者` when none match.
- `rules-clear-search` restores the full active list with `清除搜索`.
- `rules-refresh` reloads rules from the running kernel (`刷新规则`); on the
  `提供者` sub-page it also reloads rule providers.
- `rules-toggle` switches one rule between active and disabled; the disabled
  row shows `已停用`. The page carries no note about the toggle; changes
  last only until the kernel reloads its config.
- `rules-limit` shows `仅显示前 200 条（共 N 条匹配）。` when filtered rows
  exceed the visible cap.

## How to get to it (user POV)

- Choose `规则` in the main navigation rail.
- Use the `搜索域名、类型或策略` field at the top right.
- On the `提供者` sub-page, use the `搜索规则提供者` field in the same spot.
- Use the `刷新规则` icon button next to the search field.
- Use the switch at the right end of a rule row to disable or re-enable it.

## Driving it with winapp ui

Preconditions:

- Baseline instance launched and doctor passed.
- For a populated list, the app must have a running kernel with a selected
  profile that contains rules. Complete the kernel-start preconditions in
  `settings.md` first (no `MyHomoHelperService`, ports 38910/38911 free), import
  a local profile via `subscriptions.md` (the fixture contains
  `- "MATCH,VERIFY"`), start the kernel, and wait for `内核运行中`.
  For the providers tab, import `$run.guestFixtures\sample-rule-provider.yaml`
  instead (http `verify-block` provider plus `RULE-SET,verify-block,REJECT` and
  `MATCH,VERIFY` rules). The provider URL is loopback
  `http://127.0.0.1:38912/verify-block.yaml`: serve the guest fixtures directory
  inside the guest on port 38912 before starting the kernel — use
  `verify-myhomo.ps1 fixture -RunDir <runDir> -FixtureFile verify-block.yaml`
  (confirm the port
  is free in the guest first; the host's loopback is not reachable),
  apply the fixture, start the kernel, and wait for `内核运行中` and the
  `提供者` option. An inline provider does not register in this kernel, so do
  not use one. If the kernel's provider fetch is routed through a proxy from
  the environment and fails, the provider still registers and lists here
  with `0 条`; the tab behavior under test is unaffected.
- Without a running kernel only the empty and control states below are
  meaningful; do not count the populated-list steps as verified then.

- **Open Rules (empty state).** Run `winapp ui invoke "规则" --on sandbox -a $AppPid` and
  `winapp ui wait-for "刷新规则" --on sandbox -a $AppPid --timeout 5000`; wait for the page to
  switch with `winapp ui inspect --on sandbox -a $AppPid --interactive`. The search field
  `搜索域名、类型或策略` and `刷新规则` (disabled without a kernel) appear.
  The page body reads `规则尚未加载` / `启动内核后可用。`.
- **Search loaded rules.** With a kernel running and at least one rule
  loaded, run
  `winapp ui set-value "搜索域名、类型或策略" "MATCH" --on sandbox -a $AppPid`; wait until the
  list/count updates. Inspecting the tree or a screenshot shows
  `规则 · 匹配 N / M 条` and the matching row (for the fixture, a row whose
  text contains `MATCH,VERIFY`). A query with no match shows
  `没有匹配的规则`.
- **Clear search.** Click `winapp ui click "清除搜索" --on sandbox -a $AppPid`; the field
  empties and the full list returns.
- **Refresh.** Click `winapp ui click "刷新规则" --on sandbox -a $AppPid`; wait for the list
  to reload (the count settles; any `已停用` marks return to active after the
  reload). With no kernel the button is `[disabled]`.
- **Auto-sync hit counts.** With the Rules page open and the kernel running,
  generate a connection through the mixed port that matches a rule (for the
  fixtures, any connection matching `MATCH,VERIFY`; the upstream node need not
  accept it). Wait without invoking `刷新规则`: within a few seconds a fresh
  inspect/screenshot shows the matching row's `命中 N 次` count increased. If
  no traffic can be generated in the guest, report that precondition missing.
- **Switch to rule providers.** With the rule-provider fixture running, the
  heading area shows the connected group `规则` / `提供者` (with no count on
  `规则`) and no `规则 · 共` text, no `规则提供者 ·` text and no
  `开关停用仅在重载前有效。` text anywhere. Run
  `winapp ui invoke "提供者" --on sandbox -a $AppPid` (fall back to `click`); wait until the
  tree shows the `搜索规则提供者` field and a row with `verify-block` and an
  `更新` button (clicking it runs the kernel update for that provider; under
  the proxy-env caveat above it ends in a failure toast). Then run
  `winapp ui set-value "搜索规则提供者" "verify-block" --on sandbox -a $AppPid`
  and confirm the matching row remains; set a query with no match and confirm
  `没有匹配的规则提供者`, then clear the field with `清除搜索`. Run
  `winapp ui invoke "规则" --on sandbox -a $AppPid`;
  the rule rows (`RULE-SET,verify-block` / `MATCH,VERIFY`) return. With the
  plain fixture (`sample-local.yaml`, no rule-providers) running instead, the
  page shows `规则 · 共 1 条` and no `提供者` option.
- **Disable one rule.** Inspect the row's trailing switch with
  `winapp ui inspect --on sandbox -a $AppPid --interactive`; its accessible name is the rule
  text (for the fixture `MATCH,VERIFY`). Toggle it with
  `winapp ui invoke "<switch-slug-from-inspect>" --on sandbox -a $AppPid` (or click its
  selector). The row gains `已停用` and the screenshot shows the disabled
  state. Invoke the same switch again to re-enable it.
- **Evidence.** Capture the UIA tree and a screenshot showing the rule row and
  switch state; for search, include the `规则 · 匹配 ...` count or the
  `没有匹配的规则` state. Record the kernel state (`内核运行中`) used as a
  precondition.

## Gotchas

- Rules are loaded from the kernel, not parsed from YAML by the UI. Without a
  running kernel the page stays in the empty state and `刷新规则` is disabled;
  do not claim a populated rules proof from a stopped kernel.
- The row body is text, not a button. Only the trailing switch acts; a click
  on the row text does nothing. The switch's accessible name is the rule text,
  so disambiguate with the fresh slug when two rules share text.
- Rule switches are temporary. A kernel reload or restart re-enables rules;
  verify state before reload if that is the claim. The page no longer states
  this; do not search the tree for the old note text.
- The connected group replaces the count heading only while the kernel has
  loaded rule-providers and is labelled `规则` / `提供者` with no rule count.
  The search field is present on both sub-pages and each tab keeps its own
  query (rules by 域名、类型或策略; providers by name/behavior/format/source);
  the refresh button on the `提供者` sub-page also refreshes the providers.
- The list displays at most 200 matching rows and adds the footnote
  `仅显示前 200 条（共 N 条匹配）。`; searching narrows it, scrolling does not
  reveal more rows.
- Rule search matches rule text/type/policy and provider search matches
  provider name/behavior/format/source; confirm the count label or visible
  row changes, not just the input value. GPUI updates asynchronously, so wait
  for the count or row change before capturing.
- Kernel logs and rules need the isolated guest kernel preconditions; never
  use a Helper service or default ports while the host's real instance may be
  using them.
