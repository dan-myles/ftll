//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod blobs;
mod link_latency;
mod scripted;
mod terminal;
