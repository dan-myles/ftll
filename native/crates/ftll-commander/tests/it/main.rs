//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

// Routing
mod routing;
// Portable secrets (K2)
mod secrets;
mod tools;
// Auto-updates (U7)
#[cfg(unix)]
mod release;
// Repos, not folders (G1)
mod repos;
