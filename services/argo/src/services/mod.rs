//! Shared infrastructure clients. A dependency sink: nothing here imports a
//! module, a route, or a handler.

pub mod database;
pub mod flags;
pub mod hookdeck;
pub mod outbound;
pub mod polar;
pub mod telemetry;
pub mod workos;
