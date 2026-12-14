//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod approvals;
mod backend_events;
// Builds (F2)
mod build;
mod composer;
mod composer_races;
mod composer_recovery;
// New and publish (N1)
mod create;
// Build hosts and device mirrors (F1)
mod devices;
mod e2e_sidebar;
mod files;
// Thread extras (U4)
mod extras;
mod git;
// Thread groups (N1)
mod groups;
mod handshake;
mod live_policy;
mod mcp;
mod peak_rss;
// Projects and scripts
mod repo;
mod retries;
mod sessions;
mod sidebar;
mod simulation;
mod sparse_bodies;
mod terminal;
mod transcript;
mod upgrade;
mod uplink;
mod wildcard;
