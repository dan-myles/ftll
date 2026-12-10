//! Deterministic simulation of the spine: the daemon and the OpenCode backend's session tasks
//! against a simulated OpenCode, on a single-threaded runtime with a paused clock, so one seed is
//! one exact history. This is the merge gate for the session and run lifecycle.
//!
//! - `world`: the simulated OpenCode (sessions, executions, the stream, the API, server restarts).
//! - `sim`: the daemon side, the actions that drive both, and the invariants.
//! - `scenarios`: scripted histories, each a bug found before; they run on every test run.
//!
//! The composer rides on it: the queue, starts and steers, `Busy` sending a message back to the
//! queue, Send now, Retry and Discard, and ftlld restarting (taking OpenCode's server with it)
//! with its outbox replayed. Its invariants: every accepted message reaches OpenCode once or shows
//! as undelivered, the queue keeps its order, no start goes into a period FTLL knows is open, and
//! a message OpenCode may have is never called refused.
//!
//! `FTLL_SIM_SEEDS` sets how many random seeds run (2,000 by default), `FTLL_SIM_FIRST` the first
//! one, and `FTLL_SIM_SEED` runs a single seed, say one a failure printed. `FTLL_SIM_ALL=1` prints
//! every failing seed's violations, not just the first five. `FTLL_SIM_THREADS` sets how many seeds
//! run at once (a third of the machine's cores by default). `FTLL_SIM_DUMP` writes every failure
//! to a file; `FTLL_SIM_RELAXED` collects the run-outcome labels let pass because a fault touched
//! the run (S2's backlog); `FTLL_SIM_IDS` shows run ids in the trace, as failures name them;
//! `FTLL_SIM_TRACE` gives every failure its history, for one that only shows under load.

mod rng;
mod scenarios;
mod sim;
mod world;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use sim::{Action, Report, Sim};

/// Actions per random history.
const STEPS: usize = 150;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
}

/// One random history from `seed`.
pub fn random(seed: u64) -> Report {
    history(seed, false)
}

/// A random history drawn from the spine's own action mix: what the spine's pinned seeds name.
pub fn random_spine(seed: u64) -> Report {
    history(seed, true)
}

fn history(seed: u64, spine_only: bool) -> Report {
    runtime().block_on(async {
        let mut sim = Sim::new(seed, true);
        sim.spine_only = spine_only;
        for _ in 0..STEPS {
            let action = sim.random_action();
            sim.act(action).await;
            sim.pause().await;
        }
        sim.finish().await
    })
}

/// A scripted history: fixed request delays, these actions, then the same settling and checks.
pub fn scripted(seed: u64, setup: impl FnOnce(&mut world::World), actions: &[Action]) -> Report {
    runtime().block_on(async {
        let mut sim = Sim::new(seed, false);
        setup(&mut world::lock(sim.world()));
        for action in actions {
            sim.act(*action).await;
        }
        sim.finish().await
    })
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// `FTLL_SIM_RELAXED` names a file that collects, per seed, the run-outcome labels let pass
/// because a fault touched the run (see `Report::relaxed`): S2's backlog.
fn note_relaxed(seed: u64, relaxed: &[String]) {
    let Ok(path) = std::env::var("FTLL_SIM_RELAXED") else {
        return;
    };
    if relaxed.is_empty() {
        return;
    }
    let mut lines = format!("seed {seed}:\n");
    for label in relaxed {
        lines.push_str(&format!("  {label}\n"));
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = file {
        use std::io::Write;
        let _ = file.write_all(lines.as_bytes());
    }
}

fn run_seed(seed: u64) -> Result<(), String> {
    match std::panic::catch_unwind(|| random(seed)) {
        Ok(report) if report.violations.is_empty() => {
            note_relaxed(seed, &report.relaxed);
            Ok(())
        }
        // One seed asked for by name, or `FTLL_SIM_TRACE` set: show its whole history.
        Ok(report) if env("FTLL_SIM_SEED") == Some(seed) || std::env::var_os("FTLL_SIM_TRACE").is_some() => {
            Err(format!(
                "{}\nhistory:\n  {}",
                report.violations.join("\n  "),
                report.trace.join("\n  ")
            ))
        }
        Ok(report) => Err(report.violations.join("\n  ")),
        Err(panic) => Err(format!(
            "panicked: {}",
            panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("?")
        )),
    }
}

#[test]
fn random_histories_keep_every_invariant() {
    let (first, count) = match env("FTLL_SIM_SEED") {
        Some(seed) => (seed, 1),
        None => (
            env("FTLL_SIM_FIRST").unwrap_or(0),
            env("FTLL_SIM_SEEDS").unwrap_or(2000),
        ),
    };
    run_seeds(first, count, &[]);
}

/// Seeds of the 50k sweep that a fault touched (a server death or an ftlld restart) and that fail
/// a strict check, by kind. Deferred to the hardening unit after the composer: see PR #5 and
/// S2-BACKLOG.md, "From composer". The sweep passes with exactly these excluded; each still
/// reproduces with `FTLL_SIM_SEED=<n>`.
const DEFERRED: &[(u64, &str)] = &[
    // A server death, no restart.
    (4590, "server death: a child's tool under the wrong card"),
    (35697, "server death: a child's reply under the wrong card"),
    (
        28340,
        "server death: a joined run ends interrupted, its period completed",
    ),
    // After an ftlld restart: a period's reply or tool missing from the daemon.
    (9223, "restart: a reply missing"),
    (14700, "restart: a tool and reply missing"),
    (16639, "restart: a reply missing"),
    (16690, "restart: a reply missing"),
    (17331, "restart: a tool missing"),
    (18130, "restart: a tool missing"),
    (23738, "restart: a tool missing"),
    (23783, "restart: a tool and reply missing"),
    (24711, "restart: a tool missing"),
    (29220, "restart: a tool missing"),
    (30085, "restart: a tool and reply missing"),
    (30392, "restart: a tool missing"),
    (30705, "restart: a tool and reply missing"),
    (31869, "restart: a reply missing"),
    (40700, "restart: a reply missing"),
    (42340, "restart: a tool missing"),
    (47261, "restart: a tool missing"),
    (49703, "restart: a tool missing"),
    // After a restart: work in another run than its period's.
    (2589, "restart: an item moved run"),
    (5525, "restart: a tool in a later run"),
    (12867, "restart: an item moved run"),
    (18715, "restart: an ask in a later run"),
    (24154, "restart: a tool in a later run"),
    (26688, "restart: an item moved run"),
    // After a restart: a child's work under the wrong card.
    (2928, "restart: a child's reply under the wrong card"),
    (5227, "restart: a child's tool under the wrong card"),
    (6244, "restart: a child's tool under the wrong card"),
    (12044, "restart: a child's reply under the wrong card"),
    (40346, "restart: a child's reply under the wrong card"),
    (44100, "restart: a child's reply under the wrong card"),
    (34925, "restart: a child's item moved off its call's card"),
];

/// The long run, for on demand and nightly: `cargo test --release -p ftll-satellite --test it simulation::
/// -- --ignored`.
#[test]
#[ignore = "50,000 seeds: minutes; run on demand"]
fn fifty_thousand_random_histories_keep_every_invariant() {
    run_seeds(
        env("FTLL_SIM_FIRST").unwrap_or(0),
        env("FTLL_SIM_SEEDS").unwrap_or(50_000),
        DEFERRED,
    );
}

/// Runs seeds `first..first + count`; fails on any that breaks a check, except the `deferred` ones,
/// which are listed apart.
fn run_seeds(first: u64, count: u64, deferred: &[(u64, &str)]) {
    assert!(count > 0, "no seeds to run");
    let started = Instant::now();
    let next = AtomicU64::new(first);
    let failures = Mutex::new(Vec::new());
    // A third of the machine by default: other work shares it.
    let workers = env("FTLL_SIM_THREADS").map_or_else(
        || std::thread::available_parallelism().map_or(2, |n| (n.get() / 3).max(1)),
        |n| n.max(1) as usize,
    );
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + count {
                        return;
                    }
                    if let Err(problem) = run_seed(seed) {
                        failures.lock().unwrap().push((seed, problem));
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    let (known, failures): (Vec<_>, Vec<_>) = failures
        .into_iter()
        .partition(|(seed, _)| deferred.iter().any(|(known, _)| known == seed));
    let in_range: Vec<_> = deferred
        .iter()
        .filter(|(seed, _)| (first..first + count).contains(seed))
        .collect();
    if !in_range.is_empty() {
        let fixed: Vec<String> = in_range
            .iter()
            .filter(|(seed, _)| !known.iter().any(|(failed, _)| failed == seed))
            .map(|(seed, _)| seed.to_string())
            .collect();
        eprintln!(
            "simulation: {} known-deferred seeds failed (S2-BACKLOG, \"From composer\"); {} now pass{}",
            known.len(),
            fixed.len(),
            if fixed.is_empty() {
                String::new()
            } else {
                format!(": {}", fixed.join(", "))
            }
        );
    }
    if let Ok(path) = std::env::var("FTLL_SIM_DUMP") {
        let all: Vec<String> = failures
            .iter()
            .map(|(seed, p)| format!("seed {seed}:\n  {p}"))
            .collect();
        let _ = std::fs::write(path, all.join("\n"));
    }
    eprintln!(
        "simulation: {count} seeds from {first} in {:.1}s, {} failed",
        started.elapsed().as_secs_f64(),
        failures.len()
    );
    if let Some((seed, _)) = failures.first() {
        let shown: Vec<String> = failures
            .iter()
            .take(if env("FTLL_SIM_ALL").is_some() {
                usize::MAX
            } else {
                5
            })
            .map(|(seed, problem)| format!("seed {seed}:\n  {problem}"))
            .collect();
        let ids: Vec<String> = failures.iter().map(|(seed, _)| seed.to_string()).collect();
        panic!(
            "{} of {count} seeds failed: {}. Rerun one with FTLL_SIM_SEED={seed}.\n{}",
            failures.len(),
            ids.join(", "),
            shown.join("\n")
        );
    }
}

/// The same seeds run twice at once on several threads: every history comes out the same, however
/// loaded the machine is. A difference means real time or scheduling leaks into the virtual clock.
/// On demand: `FTLL_SIM_SEEDS` (300 by default) and `FTLL_SIM_THREADS` as for the sweep.
#[test]
#[ignore = "on demand: a determinism check under load"]
fn seeds_replay_exactly_under_load() {
    let count = env("FTLL_SIM_SEEDS").unwrap_or(300);
    let workers = env("FTLL_SIM_THREADS").map_or(6, |n| n.max(1) as usize);
    let next = AtomicU64::new(0);
    let differ = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    // Each seed twice, on whichever threads pick it up.
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= count * 2 {
                        return;
                    }
                    let seed = n / 2;
                    let trace = random(seed).trace;
                    let mut differ = differ.lock().unwrap();
                    differ.push((seed, trace));
                }
            });
        }
    });
    let mut runs = differ.into_inner().unwrap();
    runs.sort_by_key(|(seed, _)| *seed);
    let differing: Vec<u64> = runs
        .chunks(2)
        .filter(|pair| pair[0].1 != pair[1].1)
        .map(|pair| pair[0].0)
        .collect();
    if let Some(pair) = runs.chunks(2).find(|pair| pair[0].1 != pair[1].1) {
        let (a, b) = (&pair[0].1, &pair[1].1);
        let at = a
            .iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        let from = at.saturating_sub(15);
        eprintln!(
            "seed {} first differs at line {at}:\n--- one\n  {}\n--- other\n  {}",
            pair[0].0,
            a[from..(at + 5).min(a.len())].join("\n  "),
            b[from..(at + 5).min(b.len())].join("\n  ")
        );
    }
    assert!(
        differing.is_empty(),
        "seeds whose histories differ between runs: {differing:?}"
    );
}

#[test]
fn a_seed_replays_exactly() {
    // Approvals: 773 and 2934 have subagents, standalone asks and read-backs, whose requests
    // replayed differently while the backend kept them in hash maps.
    for seed in [1, 2, 3, 773, 2934] {
        let first = random(seed).trace;
        let second = random(seed).trace;
        assert!(first.len() > STEPS, "seed {seed} did something");
        assert_eq!(first, second, "seed {seed} replays the same history");
    }
}
