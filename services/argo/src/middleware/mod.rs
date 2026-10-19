//! Request policy, one file per contract security scheme. Consumes public
//! module services only.

mod authentication;

pub use authentication::{Caller, authenticate, schemes};
