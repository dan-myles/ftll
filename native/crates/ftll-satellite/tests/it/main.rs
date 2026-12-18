//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod approvals;
mod composer;
mod composer_races;
mod composer_recovery;
// New and publish (N1)
mod create;
mod files;
// Thread extras (U4)
mod extras;
mod git;
mod handshake;
mod live_policy;
mod mcp;
mod peak_rss;
// Projects and scripts
mod repo;
mod retries;
mod sidebar;
mod simulation;
mod sparse_bodies;
mod terminal;
mod upgrade;
mod uplink;
