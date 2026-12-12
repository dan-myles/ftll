//! An FTLL app's side of `ftll-protocol`.
//!
//! - [`store`]: what the app knows about a daemon, as a pure fold over [`Update`]s. The UI owns it.
//! - [`connection`]: a [`Client`] that keeps one link to a machine (`ftll-link`) alive on a
//!   background thread, resuming from cursors, and reports [`Update`]s through a callback. A Rune app forwards them
//!   with `AppHandle::update`, so they land on the UI thread.
//! - [`local`]: starts this machine's FTLL (`ftll up`) when none is running.
//! - [`terminal`]: terminals on the machine: attach, input, resize, close, across reconnects.
//! - [`device`]: the app's own machine off the UI thread: files to attach, and preferences.
//! - [`remote`]: a commander on another machine: pairing with it from a link, dialing it pinned.
//! - [`userdata`]: the app's own small files: keybindings, and what the window remembers.
//!
//! The UI never touches the machine; this crate is how it reaches one.

// Self-update (U6)
pub mod app_update;
pub mod connection;
pub mod device;
// Session import (N1)
pub mod local;
pub mod session_file;
// Fleet UI
pub mod remote;
pub mod store;
pub mod terminal;
// Palette, keys and notifications
pub mod userdata;

pub use connection::{BlobResult, Client, ClientConfig, Outbox, blob_id, new_request_id};
pub use device::{Budget, Device, DeviceEvent, LocalDevice, LocalFile};
pub use local::LocalDaemon;
pub use store::{Connection, Shell, Store, ThreadView, Topic, Update};
pub use terminal::{TerminalEvent, TerminalEvents, TerminalHandle, TerminalList, TerminalOp, TerminalSpec};

/// Where the local FTLL listens unless told otherwise.
pub const DEFAULT_PORT: u16 = 7420;

/// A client for this machine's daemon, starting one if none answers. `FTLL_PORT` overrides the port.
pub fn local_config(name: &str) -> ClientConfig {
    let port = std::env::var("FTLL_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    ClientConfig {
        addr: std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        launch: Some(LocalDaemon::new(port)),
        name: name.to_owned(),
        handshake_timeout: connection::HANDSHAKE_TIMEOUT,
        // Read on the connection's thread before each round of dialing: see `ClientConfig::auth`.
        auth: None,
        remote: None,
    }
}

// Fleet UI
/// What the app connects to: the commander it paired with on another machine
/// ([`remote::join`]), or else this machine's ([`local_config`]). Blocking: it may ask the OS
/// keychain, so a host calls it before its window opens.
pub fn app_config(name: &str) -> ClientConfig {
    let mut config = local_config(name);
    let Some(dir) = remote::data_dir() else {
        return config;
    };
    match remote::load(&dir) {
        Ok(Some(paired)) => config.remote(paired),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "could not read the paired commander; using this machine's"),
    }
    config
}
