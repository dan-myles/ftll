//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod approvals;
mod composer;
mod composer_recovery;
mod files;
// Thread extras (U4)
mod extras;
mod git;
mod handshake;
mod mcp;
// Projects and scripts
mod repo;
mod sidebar;
mod simulation;
mod upgrade;
mod uplink;
