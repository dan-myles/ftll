//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

// Builds (F2)
mod builds;
// BYOK (K1)
mod credentials_simulation;
mod dependencies;
mod files;
mod mirror_simulation;
mod outbox_simulation;
mod recovery;
mod routing;
mod scheduler_simulation;
// Portable secrets (K2)
mod secrets;
// Batches (H10)
mod swarm_simulation;
mod terminals;
mod tools;
// Auto-updates (U7)
#[cfg(unix)]
mod release;
// Repos, not folders (G1)
mod repos;
