//! Links between FTLL machines: a commander, its satellites, and the apps that drive them.
//!
//! A link is one byte stream from a [`transport`] (in-memory, TCP, or a process's stdio over
//! SSH) carrying the frames in [`ftll_protocol::link`]. After a handshake that names each side's
//! [`Role`](ftll_protocol::link::Role), protocol version and machine name, the link is symmetric:
//! either end sends requests ([`Link::request`]), answers the other's ([`Incoming`]), sends
//! notifications, and opens [lanes](lane) for bulk bytes. Every request has a deadline, every
//! frame a size limit, and every lane a credit window, so one slow or misbehaving stream can't
//! hold up the rest.
//!
//! [`reconnect::Reconnect`] keeps a dialed link up with jittered backoff and calls the caller's
//! resume hook with its last cursor on every new link.
//!
//! Trust plugs in at two seams: a [`transport::Stream`] is wrapped in [`tls`] before the handshake,
//! and the accepting side's [`Authenticator`] decides who to admit. [`pairing`] holds what both
//! ends derive when a device pairs: links, codes, tokens, fingerprints and comparison phrases.

// Self-update (U6)
pub mod build;
mod error;
pub mod frame;
mod handshake;
pub mod iroh;
pub mod lane;
mod link;
pub mod machine;
// Roles (O2): commanders on the LAN.
pub mod nearby;
pub mod pairing;
pub mod reconnect;
mod rng;
pub mod testing;
pub mod tls;
// The fleet map (V2)
pub mod traffic;
pub mod transport;

pub use error::LinkError;
pub use handshake::{Authenticator, Trusted};
pub use lane::{Lane, LaneReceiver, LaneSender, PendingLane};
pub use link::{
    Accepted, Inbound, Incoming, IncomingRequest, LOCAL_LANE_WINDOW, LOCAL_RTT, Link, LinkConfig, MIN_FRAME,
    Payload, PendingReply, Remote,
};
pub use reconnect::{Backoff, Cursor, Reconnect, Session, Status, Stopped};
pub use transport::{Dialer, Mux, Route, RouteInfo, Stream};
