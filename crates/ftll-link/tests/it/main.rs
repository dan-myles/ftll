//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod behavior;
mod failover;
mod framing;
mod lane_load;
mod reconnect;
#[path = "../support/mod.rs"]
mod support;
