//! Deterministic simulation of the spine: the daemon and the OpenCode backend's session tasks
//! against a simulated OpenCode, on a single-threaded runtime with a paused clock, so one seed is
//! one exact history. This is the merge gate for the session and run lifecycle.
//!
//! - `world`: the simulated OpenCode (sessions, executions, the stream, the API, server restarts).
//! - `sim`: the daemon side, the actions that drive both, and the invariants.
//! - `scenarios`: scripted histories, each a bug found before; they run on every test run.
//!
//! `FTLL_SIM_SEEDS` sets how many random seeds run (2,000 by default), `FTLL_SIM_FIRST` the first
//! one, and `FTLL_SIM_SEED` runs a single seed, say one a failure printed. `FTLL_SIM_ALL=1` prints
//! every failing seed's violations, not just the first five. `FTLL_SIM_THREADS` sets how many seeds
//! run at once (a third of the machine's cores by default).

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
    runtime().block_on(async {
        let mut sim = Sim::new(seed, true);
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

fn run_seed(seed: u64) -> Result<(), String> {
    match std::panic::catch_unwind(|| random(seed)) {
        Ok(report) if report.violations.is_empty() => Ok(()),
        // One seed asked for by name: show its whole history.
        Ok(report) if env("FTLL_SIM_SEED") == Some(seed) => Err(format!(
            "{}\nhistory:\n  {}",
            report.violations.join("\n  "),
            report.trace.join("\n  ")
        )),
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
    run_seeds(first, count);
}

/// The long run, for on demand and nightly: `cargo test --release -p ftll-satellite --test it simulation::
/// -- --ignored`.
#[test]
#[ignore = "50,000 seeds: minutes; run on demand"]
fn fifty_thousand_random_histories_keep_every_invariant() {
    run_seeds(
        env("FTLL_SIM_FIRST").unwrap_or(0),
        env("FTLL_SIM_SEEDS").unwrap_or(50_000),
    );
}

fn run_seeds(first: u64, count: u64) {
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
