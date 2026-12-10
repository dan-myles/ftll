//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod composer_events;
mod live;
mod mapper;
mod parts;
mod probes;
mod request_lifetimes;
mod requests;
mod stream;
mod supervise;
