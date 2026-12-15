//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod board_simulation;
// Builds (F2)
mod builds;
// Named swarms (H7)
mod captain_simulation;
// BYOK (K1)
mod credentials_simulation;
mod dependencies;
mod files;
mod hub_simulation;
mod latency;
// Memory (H2)
mod memory;
mod mirror;
mod mirror_simulation;
mod outbox_simulation;
mod perf;
// Boat machines (V1)
mod provision;
mod recovery;
mod routing;
mod scheduler_simulation;
// Thread extras (U4)
mod search;
// Portable secrets (K2)
mod secrets;
// Batches (H10)
mod swarm_simulation;
mod terminals;
mod tools;
// Thread transfer (H9)
mod transfer;
// Auto-updates (U7)
#[cfg(unix)]
mod release;
// Repos, not folders (G1)
mod repos;
