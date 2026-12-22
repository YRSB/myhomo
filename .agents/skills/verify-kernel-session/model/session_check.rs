//! Exhaustive state-space checker for the myhomo kernel-session protocol.
//!
//! Source mapping and scope live in ../SKILL.md. Each transition mirrors one
//! indivisible action in `src/backend/kernel.rs` (`Core::start`,
//! `Core::stop`, `Core::run_start`, `Core::run_stop`, `spawn_watchdog`).
//!
//! Property: whenever the current session owns an announced, still-running
//! kernel, that session's API client is still present (`api_session` equals
//! the session). A stale watchdog that clears `api` and emits KernelStopped
//! for a newer live kernel violates it.
//!
//! Exit codes: 0 = property holds in every explored state; 1 = counterexample;
//! 2 = state cap exceeded (inconclusive).

use std::collections::{HashMap, HashSet, VecDeque};

const MAX_OPS: u8 = 2;
const MAX_STATES: usize = 2_000_000;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct State {
    session: u64,
    ops_left: u8,
    kernel: Option<Kernel>,
    api_session: Option<u64>,
    pid: u64,
    lock_owner: Option<u8>,
    threads: Vec<Thread>,
    next_thread: u8,
    next_kernel: u64,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Kernel {
    id: u64,
    owner_session: u64,
    status: Status,
    announced: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Status {
    Running,
    Exited,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Thread {
    Start { id: u8, session: u64, pc: StartPc },
    Stop { id: u8, pc: StopPc },
    Watchdog { id: u8, session: u64, pc: WatchPc },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum StartPc {
    Acquire,
    Check1,
    KillChild,
    ClearApi,
    Check2,
    Spawn,
    Poll,
    Announce,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum StopPc {
    Acquire,
    KillChild,
    ClearApi,
    PidZero,
    Emit,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum WatchPc {
    TopCheck,
    Acquire,
    CheckLocked,
    Observe,
    Commit { kernel: u64 },
}

fn thread_id(thread: &Thread) -> u8 {
    match thread {
        Thread::Start { id, .. } | Thread::Stop { id, .. } | Thread::Watchdog { id, .. } => *id,
    }
}

fn sort_threads(state: &mut State) {
    state.threads.sort_by_key(thread_id);
}

enum Outcome {
    Next(State, String),
}

fn start_successors(state: &State, idx: usize) -> Vec<Outcome> {
    let mut out = Vec::new();
    let (id, session, pc) = match &state.threads[idx] {
        Thread::Start { id, session, pc } => (*id, *session, *pc),
        _ => unreachable!(),
    };
    match pc {
        StartPc::Acquire => {
            if state.lock_owner.is_none() {
                let mut n = state.clone();
                n.lock_owner = Some(id);
                if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                    *pc = StartPc::Check1;
                }
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): acquire op_lock"),
                ));
            }
        }
        StartPc::Check1 => {
            let mut n = state.clone();
            if state.session == session {
                if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                    *pc = StartPc::KillChild;
                }
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): session current, check passes"),
                ));
            } else {
                n.lock_owner = None;
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): session changed, return"),
                ));
            }
        }
        StartPc::KillChild => {
            let mut n = state.clone();
            let killed = n.kernel.take().map(|k| k.id);
            if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                *pc = StartPc::ClearApi;
            }
            out.push(Outcome::Next(
                n,
                match killed {
                    Some(k) => format!("run_start({session}): kill_child removes kernel K{k}"),
                    None => format!("run_start({session}): kill_child finds no child"),
                },
            ));
        }
        StartPc::ClearApi => {
            let mut n = state.clone();
            n.api_session = None;
            if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                *pc = StartPc::Check2;
            }
            out.push(Outcome::Next(
                n,
                format!("run_start({session}): clear api"),
            ));
        }
        StartPc::Check2 => {
            let mut n = state.clone();
            if state.session == session {
                if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                    *pc = StartPc::Spawn;
                }
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): session still current, preflight passes"),
                ));
            } else {
                n.lock_owner = None;
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): session changed before spawn, return"),
                ));
            }
        }
        StartPc::Spawn => {
            let mut n = state.clone();
            let kid = n.next_kernel;
            n.next_kernel += 1;
            n.kernel = Some(Kernel {
                id: kid,
                owner_session: session,
                status: Status::Running,
                announced: false,
            });
            n.pid = kid;
            if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                *pc = StartPc::Poll;
            }
            out.push(Outcome::Next(
                n,
                format!("run_start({session}): spawn kernel K{kid}, store pid"),
            ));
        }
        StartPc::Poll => {
            let mut n = state.clone();
            if state.session == session {
                if let Thread::Start { pc, .. } = &mut n.threads[idx] {
                    *pc = StartPc::Announce;
                }
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): API version poll succeeds"),
                ));
            } else {
                n.kernel = None;
                n.pid = 0;
                n.lock_owner = None;
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("run_start({session}): session changed during poll, kill child and return"),
                ));
            }
        }
        StartPc::Announce => {
            let mut n = state.clone();
            n.api_session = Some(session);
            let kid = match &mut n.kernel {
                Some(k) if k.owner_session == session => {
                    k.announced = true;
                    Some(k.id)
                }
                _ => None,
            };
            n.threads.remove(idx);
            let wid = n.next_thread;
            n.next_thread += 1;
            n.threads.push(Thread::Watchdog {
                id: wid,
                session,
                pc: WatchPc::TopCheck,
            });
            sort_threads(&mut n);
            n.lock_owner = None;
            out.push(Outcome::Next(
                n,
                format!(
                    "run_start({session}): set api, emit KernelStarted{}, drop op_lock, spawn watchdog W{wid}",
                    kid.map(|k| format!(" for K{k}")).unwrap_or_default()
                ),
            ));
        }
    }
    out
}

fn stop_successors(state: &State, idx: usize) -> Vec<Outcome> {
    let mut out = Vec::new();
    let (id, pc) = match &state.threads[idx] {
        Thread::Stop { id, pc } => (*id, *pc),
        _ => unreachable!(),
    };
    match pc {
        StopPc::Acquire => {
            if state.lock_owner.is_none() {
                let mut n = state.clone();
                n.lock_owner = Some(id);
                if let Thread::Stop { pc, .. } = &mut n.threads[idx] {
                    *pc = StopPc::KillChild;
                }
                out.push(Outcome::Next(n, "run_stop: acquire op_lock".to_string()));
            }
        }
        StopPc::KillChild => {
            let mut n = state.clone();
            let killed = n.kernel.take().map(|k| k.id);
            if let Thread::Stop { pc, .. } = &mut n.threads[idx] {
                *pc = StopPc::ClearApi;
            }
            out.push(Outcome::Next(
                n,
                match killed {
                    Some(k) => format!("run_stop: kill_child removes kernel K{k}"),
                    None => "run_stop: kill_child finds no child".to_string(),
                },
            ));
        }
        StopPc::ClearApi => {
            let mut n = state.clone();
            n.api_session = None;
            if let Thread::Stop { pc, .. } = &mut n.threads[idx] {
                *pc = StopPc::PidZero;
            }
            out.push(Outcome::Next(n, "run_stop: clear api".to_string()));
        }
        StopPc::PidZero => {
            let mut n = state.clone();
            n.pid = 0;
            if let Thread::Stop { pc, .. } = &mut n.threads[idx] {
                *pc = StopPc::Emit;
            }
            out.push(Outcome::Next(n, "run_stop: pid = 0".to_string()));
        }
        StopPc::Emit => {
            let mut n = state.clone();
            n.lock_owner = None;
            n.threads.remove(idx);
            out.push(Outcome::Next(
                n,
                "run_stop: emit KernelStopped, drop op_lock, return".to_string(),
            ));
        }
    }
    out
}

fn watchdog_successors(state: &State, idx: usize) -> Vec<Outcome> {
    let mut out = Vec::new();
    let (id, session, pc) = match &state.threads[idx] {
        Thread::Watchdog { id, session, pc } => (*id, *session, pc.clone()),
        _ => unreachable!(),
    };
    match pc {
        WatchPc::TopCheck => {
            let mut n = state.clone();
            if state.session == session {
                if let Thread::Watchdog { pc, .. } = &mut n.threads[idx] {
                    *pc = WatchPc::Acquire;
                }
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): fast session check passes, try op_lock"),
                ));
            } else {
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): session advanced, break"),
                ));
            }
        }
        WatchPc::Acquire => {
            if state.lock_owner.is_none() {
                let mut n = state.clone();
                n.lock_owner = Some(id);
                if let Thread::Watchdog { pc, .. } = &mut n.threads[idx] {
                    *pc = WatchPc::CheckLocked;
                }
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): acquire op_lock"),
                ));
            }
        }
        WatchPc::CheckLocked => {
            let mut n = state.clone();
            if state.session == session {
                if let Thread::Watchdog { pc, .. } = &mut n.threads[idx] {
                    *pc = WatchPc::Observe;
                }
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): session still current under op_lock, observe child"),
                ));
            } else {
                n.lock_owner = None;
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): session changed before observe, release op_lock and break"),
                ));
            }
        }
        WatchPc::Observe => match &state.kernel {
            None => {
                let mut n = state.clone();
                n.lock_owner = None;
                n.threads.remove(idx);
                out.push(Outcome::Next(
                    n,
                    format!("watchdog({session}): kernel slot empty, release op_lock and break"),
                ));
            }
            Some(k) if k.status == Status::Running => {
                let mut n = state.clone();
                n.lock_owner = None;
                if let Thread::Watchdog { pc, .. } = &mut n.threads[idx] {
                    *pc = WatchPc::TopCheck;
                }
                out.push(Outcome::Next(
                    n,
                    format!(
                        "watchdog({session}): K{} running, release op_lock and poll again",
                        k.id
                    ),
                ));
            }
            Some(k) if k.status == Status::Exited => {
                let kid = k.id;
                let mut n = state.clone();
                n.kernel = None;
                if let Thread::Watchdog { pc, .. } = &mut n.threads[idx] {
                    *pc = WatchPc::Commit { kernel: kid };
                }
                out.push(Outcome::Next(
                    n,
                    format!(
                        "watchdog({session}): try_wait sees K{kid} exited and takes it (op_lock held)"
                    ),
                ));
            }
            _ => unreachable!(),
        },
        WatchPc::Commit { kernel } => {
            let mut n = state.clone();
            n.lock_owner = None;
            n.threads.remove(idx);
            let action = if state.session == session {
                n.session = session.wrapping_add(1);
                n.pid = 0;
                n.api_session = None;
                let next = n.session;
                format!(
                    "watchdog({session}): K{kernel} exited in current session; CAS session -> {next} succeeds; pid = 0, api = None, emit KernelStopped, release op_lock and exit"
                )
            } else {
                format!(
                    "watchdog({session}) [STALE, current session {}]: CAS({session} -> {}) fails; release op_lock and exit without touching pid/api or emitting KernelStopped",
                    state.session,
                    session.wrapping_add(1)
                )
            };
            out.push(Outcome::Next(n, action));
        }
    }
    out
}

fn successors(state: &State) -> Vec<Outcome> {
    let mut out = Vec::new();

    if state.ops_left > 0 {
        for kind in ["Start", "Stop"] {
            let mut n = state.clone();
            n.session += 1;
            let sid = n.session;
            let id = n.next_thread;
            n.next_thread += 1;
            if kind == "Start" {
                n.threads.push(Thread::Start {
                    id,
                    session: sid,
                    pc: StartPc::Acquire,
                });
            } else {
                n.threads.push(Thread::Stop {
                    id,
                    pc: StopPc::Acquire,
                });
            }
            n.ops_left -= 1;
            let ops_left = n.ops_left;
            sort_threads(&mut n);
            out.push(Outcome::Next(
                n,
                format!("ui: {kind} (session {sid}, ops left {ops_left})"),
            ));
        }
    }

    if let Some(k) = &state.kernel {
        if k.announced && k.status == Status::Running {
            let mut n = state.clone();
            if let Some(kernel) = &mut n.kernel {
                kernel.status = Status::Exited;
            }
            out.push(Outcome::Next(
                n,
                format!("kernel K{} exits", k.id),
            ));
        }
    }

    for idx in 0..state.threads.len() {
        match &state.threads[idx] {
            Thread::Start { .. } => out.extend(start_successors(state, idx)),
            Thread::Stop { .. } => out.extend(stop_successors(state, idx)),
            Thread::Watchdog { .. } => out.extend(watchdog_successors(state, idx)),
        }
    }
    out
}

fn check_invariant(state: &State) -> Option<String> {
    let kernel = state.kernel.as_ref()?;
    if !kernel.announced || kernel.status != Status::Running || kernel.owner_session != state.session {
        return None;
    }
    if state.api_session != Some(kernel.owner_session) {
        return Some(format!(
            "current session {} has announced running kernel K{}, but api_session={:?} and pid={} (KernelStopped was emitted by a stale watchdog, so the UI marks the kernel stopped while K{} keeps running)",
            state.session, kernel.id, state.api_session, state.pid, kernel.id
        ));
    }
    None
}

fn initial_state() -> State {
    State {
        session: 0,
        ops_left: MAX_OPS,
        kernel: None,
        api_session: None,
        pid: 0,
        lock_owner: None,
        threads: Vec::new(),
        next_thread: 1,
        next_kernel: 1,
    }
}

fn trace<'a>(
    parent: &'a HashMap<State, (State, String)>,
    mut state: &'a State,
    violation: &str,
) -> Vec<String> {
    let mut steps = vec![violation.to_string()];
    while let Some((prev, action)) = parent.get(state) {
        steps.push(action.clone());
        state = prev;
    }
    steps.reverse();
    steps
}

fn main() {
    let init = initial_state();
    let mut seen: HashSet<State> = HashSet::new();
    let mut queue: VecDeque<State> = VecDeque::new();
    let mut parent: HashMap<State, (State, String)> = HashMap::new();
    seen.insert(init.clone());
    queue.push_back(init);

    let mut max_depth = 0usize;
    while let Some(state) = queue.pop_front() {
        if seen.len() > MAX_STATES {
            println!(
                "INCONCLUSIVE: state cap {MAX_STATES} exceeded before proving the property (explored {})",
                seen.len()
            );
            std::process::exit(2);
        }
        let depth = {
            let mut d = 0usize;
            let mut cur = &state;
            while let Some((prev, _)) = parent.get(cur) {
                d += 1;
                cur = prev;
            }
            d
        };
        if depth > max_depth {
            max_depth = depth;
        }
        for outcome in successors(&state) {
            match outcome {
                Outcome::Next(next, action) => {
                    if let Some(violation) = check_invariant(&next) {
                        let mut steps = trace(&parent, &state, &action);
                        steps.push(format!("INVARIANT VIOLATED: {violation}"));
                        println!(
                            "FAIL: property violated after {} actions (explored {} states, depth {max_depth})",
                            steps.len() - 1,
                            seen.len()
                        );
                        for (i, step) in steps.iter().enumerate() {
                            println!("  {:02}. {step}", i + 1);
                        }
                        std::process::exit(1);
                    }
                    if seen.insert(next.clone()) {
                        parent.insert(next.clone(), (state.clone(), action));
                        queue.push_back(next);
                    }
                }
            }
        }
    }

    println!(
        "PASS: every current-session announced running kernel kept its API client in all explored interleavings ({} states, depth {max_depth}, MAX_OPS={MAX_OPS})",
        seen.len()
    );
}
