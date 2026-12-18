//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

#[cfg(unix)]
mod e2e_cliproxy;
mod trust;
// Self-update (U6)
mod update;
// Auto-updates (U7)
mod release;
