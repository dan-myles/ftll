//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod board_simulation;
// Named swarms (H7)
mod captain_simulation;
mod hub_simulation;
mod latency;
// Memory (H2)
mod memory;
mod mirror;
mod perf;
// Boat machines (V1)
mod provision;
mod routing;
// Thread extras (U4)
mod search;
// Portable secrets (K2)
mod secrets;
mod tools;
// Thread transfer (H9)
mod transfer;
// Auto-updates (U7)
#[cfg(unix)]
mod release;
// Repos, not folders (G1)
mod repos;
