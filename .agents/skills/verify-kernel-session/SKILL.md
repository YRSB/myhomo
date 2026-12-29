---
name: verify-kernel-session
description: "Formally verify myhomo's kernel-session isolation: every interleaving of Core start/stop and the watchdog must not let an old session wipe a newer live kernel's API client. Use when a change touches src/backend/kernel.rs Core/session/watchdog paths, before claiming kernel lifecycle safety, or for /verify-kernel-session."
---

# Verify kernel session isolation

This skill runs a standalone exhaustive state-space checker over the myhomo
kernel-session protocol. It models `Core::start`, `Core::stop`,
`Core::run_start`, `Core::run_stop`, and `spawn_watchdog` in
`src/backend/kernel.rs`, with direct-child execution (`use_helper == false`),
and explores every scheduler interleaving in the stated bound.

## Property

**One sentence:** Whenever the current session owns an announced, still-running
kernel, that session's API client must still exist; an older session's
watchdog must not clear `api`, zero `pid`, or emit `KernelStopped` after the
session has advanced.

**Harm if broken:** the UI receives `KernelStopped`, marks the kernel stopped,
clears proxy/rule/connection state, and loses the API handle while the new
Concord process is still running and holding its ports. A following start can
kill that live kernel, and operations such as config reload fail with
"内核未运行".

## Run

From the repository root, compile and run the checker with the repo's Rust
toolchain (tested with `rustc 1.100.1`, Windows x64; std only):

```powershell
pwsh -NoProfile -Command 'New-Item -ItemType Directory -Force target-aux/verify-kernel-session | Out-Null; rustc -O --edition 2021 .agents/skills/verify-kernel-session/model/session_check.rs -o target-aux/verify-kernel-session/session_check.exe; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; & target-aux/verify-kernel-session/session_check.exe'
```

- Exit `0`: property held in every explored reachable state (`PASS: ...`).
- Exit `1`: property violated; the output is the shortest action trace
  (`FAIL: property violated after N actions ...`) followed by each action.
- Exit `2`: state cap exceeded, so the run is inconclusive; do not report a
  pass.

## Current result: PASS

Checked on 2026-12-22 after the session-race fix in `src/backend/kernel.rs`:
`PASS`, 349 explored states, depth 30, `MAX_OPS=2` (exit 0).
Rerun on 2026-12-23 after wrapping `session` in `Session`/`SessionToken`:
`PASS`, 349 explored states, depth 30, `MAX_OPS=2` (exit 0).

History: at base commit `335a992f42a8797d6a8a34c9dbc94560827a8457` the checker
failed with a 22-action counterexample (316 states): an old watchdog that had
already observed kernel K1 exit could zero `pid`, discard its failed
`compare_exchange(1, 2)`, clear `api`, and emit `KernelStopped` after a newer
session had started K2. The fix makes the watchdog take `op_lock`, recheck
`session`, and claim the exit with the CAS before writing `pid`/clearing `api`/
emitting; a stale watchdog now releases the lock and exits without touching
state. The model was updated to include the watchdog lock acquisition,
recheck, and CAS-gated commit; the checker now passes.

## Coverage record

- **Sync commit:** `faad6e024a55104627500a309091c4ddd73eb732` (the kernel
  watchdog fix and updated model, checked 2026-12-22), on top of base
  `335a992f42a8797d6a8a34c9dbc94560827a8457`. Move this forward only after
  confirming the model still describes the code at the new commit.
- **Covered code:**
  - `src/backend/kernel.rs:228-330`: `Session`/`SessionToken`, `Core` fields
    (`session`, `api`, `pid`, `op_lock`, `kernel`) and `Core::start` /
    `Core::stop`.
  - `src/backend/kernel.rs:360-373`: `Core::kill_child` (child slot, direct
    child mode).
  - `src/backend/kernel.rs:374-586`: `Core::run_start` checks, child spawn,
    `pid`/`api` writes, `KernelStarted`, watchdog spawn.
  - `src/backend/kernel.rs:588-598`: `Core::run_stop`.
  - `src/backend/kernel.rs:672-744`: `spawn_watchdog` fast session check,
    `op_lock` acquisition and recheck, child observation, CAS-gated exit
    cleanup and `KernelStopped` emission.
  - `src/app.rs:1274-1286` and `:3257-3345`: entry point (restart/start) and
    event handling used to describe the user-visible harm.
- **Not covered / assumptions:**
  - `use_helper == true` (Windows Helper service path) and Helper status
    polling; the model checks the direct-child branch only. In the fixed code
    the helper branch also defers state cleanup until the session check and
    CAS succeed, but that branch is not modeled.
  - `Core::stop_now`, `reload_config`, `Core::kill_child`'s Helper/Job cleanup,
    log/monitor/proxy threads, and preflight/API failures (`KernelFailed`).
  - Kernel exit is modeled only after `KernelStarted` is emitted; pre-announce
    failures are omitted.
  - At most 2 user operations (`Start` or `Stop`) from an empty initial state,
    session values fit in `u64` without wrap-around, and memory ordering is
    sequential consistency (`SeqCst` atomics and mutex/RwLock mutual exclusion;
    the model does not explore weak-memory reorderings).
  - UI event-channel delivery order and UI state are not part of the invariant
    checked; the invariant stops at the shared `api`/`pid` loss that causes the
    incorrect `KernelStopped` event.
  - Thread scheduling is preemptive at every modeled action; blocking mutex
    acquisition is represented by an atomic acquire step and no fairness or
    timing delays are modeled.

## Reading a result

- On `FAIL`, replay every trace step against the cited lines in
  `src/backend/kernel.rs`. If each step is realizable in the code (every lock
  scope and atomic is respected), it is a **bug**: report the counterexample in
  plain words, the harm, and the introduced commit (use `git log` on the
  covered lines). Do not weaken the property or model to make it pass.
- If a trace step is not realizable because the code changed (for example a
  new lock around child observation, a session id on events and a UI filter,
  or a CAS honor guard), the model is stale: update the model from the code
  first, then rerun. Do not trust an old `PASS` either; a model that no longer
  matches the code proves nothing.
- On `PASS`, make a scratch change that breaks the property (for example model
  a watchdog that skips `op_lock` acquisition and clears `pid`/`api` after a
  failed CAS; that regression was confirmed to fail with a 24-action, 492-state
  trace), confirm the checker fails with a counterexample, then revert the
  scratch change and confirm `PASS` again before reporting. The pre-fix
  counterexample above is the recorded failure of this check on the earlier
  code; the fixed model passes.
- `KernelStopped`/`KernelStarted` handlers in `src/app.rs` are cited for harm
  only; if you change them, update the harm description, not the protocol
  steps, unless the kernel protocol itself changed.

## Maintenance

Any change touching the covered files or state (`session`, `api`, `pid`,
`op_lock`, `kernel`, watchdog or start/stop transitions) requires rerunning
this check. Use `/maintain-formal-verification-skill` after merges/edits that
skipped this skill. Only move the sync commit after you have read the diff
from the sync commit, confirmed each transition still mirrors one indivisible
action in the current code, and rerun the checker.

Tool choice: a small std-only exhaustive state-space checker written in Rust.
It runs in about a second with the toolchain the repo already requires, needs
no external downloads, and explores every interleaving in the stated bound.
Miri was not used because the relevant `unsafe` code is in Windows FFI calls
that Miri cannot model; TLA+/Kani binaries were not available in this
environment.
