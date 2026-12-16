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
//! - [`role`]: what this Mac is for, chosen before anything starts.
//! - [`this_mac`]: what FTLL keeps on this Mac, and removing all of it.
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
// Roles (O2)
pub mod role;
// Build hosts and device mirrors (F1)
pub mod screen;
// Baku (B1)
pub mod stage;
pub mod store;
pub mod terminal;
// Roles (O2): Settings › This Mac.
pub mod this_mac;
// Palette, keys and notifications
pub mod userdata;

pub use connection::{BlobResult, Client, ClientConfig, Outbox, blob_id, new_request_id};
pub use tokio::sync::oneshot::error::TryRecvError;
pub use device::{Budget, Device, DeviceEvent, LocalDevice, LocalFile};
pub use ftll_link::nearby::{self, Nearby, Seen};
pub use local::LocalDaemon;
pub use screen::{ScreenEvent, ScreenEvents, ScreenHandle};
pub use stage::{StageEvent, StageEvents, StageHandle};
pub use store::{Connection, LinkInfo, Shell, Store, ThreadView, Topic, Update};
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

// Fleet UI, roles (O2)
/// What the app opens with: this Mac's role, and the connection it makes at once. With no role
/// chosen there is no connection: the window asks first, and nothing starts until it is told.
pub struct Launch {
    /// How the app names itself to a commander.
    pub name: String,
    pub role: Option<role::Role>,
    pub config: Option<ClientConfig>,
}

impl Launch {
    /// A connection the host already decided on, such as a test daemon.
    pub fn configured(config: ClientConfig) -> Self {
        Self {
            name: config.name.clone(),
            role: Some(role::Role::Commander),
            config: Some(config),
        }
    }
}

/// What the app connects to: the commander it paired with on another machine
/// ([`remote::join`]), this machine's when it is the commander ([`local_config`]), or nothing
/// until a role is chosen. Blocking: it reads small files and may ask the OS keychain, so a host
/// calls it before its window opens. It writes nothing.
pub fn app_launch(name: &str) -> Launch {
    let Some(root) = role::root() else {
        return Launch {
            name: name.to_owned(),
            role: None,
            config: None,
        };
    };
    let role = role::read(&root).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read this Mac's role; asking again");
        None
    });
    let config = match role {
        None => None,
        Some(role::Role::Commander) => {
            let mut config = local_config(name);
            // O2: a login service runs this Mac's FTLL; the app only connects to it.
            if role::service(&root).ok().flatten().is_some() {
                config.launch = None;
            }
            Some(config)
        }
        Some(role::Role::Client) => match remote::load(&root.join("client")) {
            Ok(Some(paired)) => {
                let mut config = local_config(name);
                config.remote(paired);
                Some(config)
            }
            // A client with no commander yet: the window asks for one. It never starts `ftll up`.
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(%error, "could not read the paired construct");
                None
            }
        },
    };
    Launch {
        name: name.to_owned(),
        role,
        config,
    }
}
