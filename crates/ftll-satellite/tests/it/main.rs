//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod approvals;
mod backend_events;
mod e2e_sidebar;
mod git;
mod handshake;
mod live_policy;
mod mcp;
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
