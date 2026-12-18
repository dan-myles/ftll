//! Deterministic simulation of the spine: the daemon and the OpenCode backend's session tasks
//! against a simulated OpenCode, on a single-threaded runtime with a paused clock, so one seed is
//! one exact history. This is the merge gate for the session and run lifecycle.
//!
//! - `world`: the simulated OpenCode (sessions, executions, the stream, the API, server restarts).
//! - `sim`: the daemon side, the actions that drive both, and the invariants.
//! - `scenarios`: scripted histories, each a bug found before; they run on every test run.
//!
//! The composer rides on it: the queue, starts and steers, `Busy` sending a message back to the
//! queue, Send now, Retry and Discard, and the satellite restarting (taking OpenCode's server with it)
//! with its outbox replayed. Its invariants: every accepted message reaches OpenCode once or shows
//! as undelivered, the queue keeps its order, no start goes into a period FTLL knows is open, and
//! a message OpenCode may have is never called refused.

#[cfg(unix)]
mod logins;
mod rng;
mod scenarios;
mod sim;
mod world;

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

// Thread transfer (H9)
/// A random history with freezes and thaws for moves in its mix.
pub fn random_moves(seed: u64) -> Report {
    history_of(seed, false, true)
}

fn history(seed: u64, spine_only: bool) -> Report {
    history_of(seed, spine_only, false)
}

fn history_of(seed: u64, spine_only: bool, moves: bool) -> Report {
    runtime().block_on(async {
        let mut sim = Sim::new(seed, true);
        sim.spine_only = spine_only;
        sim.moves = moves;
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
