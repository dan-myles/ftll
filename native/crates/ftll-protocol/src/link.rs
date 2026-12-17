//! The machine link: how a commander, its satellites and its clients talk.
//!
//! A link is one byte stream (in-memory, TCP, or a satellite's stdin and stdout over SSH) carrying
//! length-prefixed binary frames. It is symmetric: after the handshake either end may send
//! requests, replies, notifications and lane data. Bulk data rides **lanes** ([`crate::lane`]) on
//! the same stream, with credit-based flow control so a large transfer never holds up the control
//! frames behind it.
//!
//! # Wire layout
//!
//! Each side first writes [`PREAMBLE`]. Every frame after it is
//!
//! ```text
//! len: u32 BE   number of bytes after this field, at most the receiver's frame limit
//! kind: u8      one of the `kind` constants below
//! body          kind-specific; integers are big-endian
//! ```
//!
//! | Kind | Body |
//! | --- | --- |
//! | [`kind::HANDSHAKE`] | JSON [`Handshake`] |
//! | [`kind::REQUEST`] | `id: u64`, `timeout_ms: u32`, JSON payload |
//! | [`kind::REPLY`] | `id: u64`, JSON payload |
//! | [`kind::ERROR`] | `id: u64`, JSON [`crate::RpcError`] |
//! | [`kind::NOTIFY`] | JSON payload |
//! | [`kind::CANCEL`] | `id: u64`: the requester stopped waiting |
//! | [`kind::PING`], [`kind::PONG`] | `nonce: u64` |
//! | [`kind::GOODBYE`] | UTF-8 reason; the sender closes after it |
//! | [`kind::LANE_ACCEPT`] | `lane: u64`, `window: u32`: the ticket's receiver takes the lane |
//! | [`kind::LANE_DATA`] | `lane: u64`, bytes |
//! | [`kind::LANE_CREDIT`] | `lane: u64`, `bytes: u32`: the sender may send this many more |
//! | [`kind::LANE_END`] | `lane: u64`: the sender's direction is complete |
//! | [`kind::LANE_RESET`] | `lane: u64`, UTF-8 reason: the lane is abandoned, both directions |
//!
//! Kinds from `0x80` up are optional: a receiver that doesn't know one skips it. Any other unknown
//! kind, an oversized frame, or lane data beyond the granted credit ends the link.
//!
//! A sender writes lane data, `LANE_END` and its own `LANE_RESET` in order per lane, and never
//! lets a waiting control frame queue behind more than one lane chunk.
//!
//! # Handshake
//!
//! The dialer sends [`Handshake::Hello`]; the acceptor answers [`Handshake::Welcome`], or
//! [`Handshake::Refused`] and closes. Request ids are chosen by their sender and only correlate a
//! reply on this link; they are not the idempotency keys of commands, which travel inside the
//! payload ([`crate::RequestId`]) and survive reconnects.

use serde::{Deserialize, Serialize};

use crate::ids::{LogId, MachineId};

/// Written first by both sides. The digit before the newline is the link framing version.
pub const PREAMBLE: &[u8; 12] = b"FTLL-LINK/1\n";

/// Frame kinds. See the module docs for each body.
pub mod kind {
    pub const HANDSHAKE: u8 = 0x01;
    pub const REQUEST: u8 = 0x02;
    pub const REPLY: u8 = 0x03;
    pub const ERROR: u8 = 0x04;
    pub const NOTIFY: u8 = 0x05;
    pub const CANCEL: u8 = 0x06;
    pub const PING: u8 = 0x07;
    pub const PONG: u8 = 0x08;
    pub const GOODBYE: u8 = 0x09;
    pub const LANE_ACCEPT: u8 = 0x10;
    pub const LANE_DATA: u8 = 0x11;
    pub const LANE_CREDIT: u8 = 0x12;
    pub const LANE_END: u8 = 0x13;
    pub const LANE_RESET: u8 = 0x14;
    /// Kinds at or above this are skipped by receivers that don't know them.
    pub const OPTIONAL: u8 = 0x80;
}

/// The default largest frame a side accepts, header excluded.
pub const MAX_FRAME: u32 = 16 * 1024 * 1024;

/// What a machine is on a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The machine holding projects, captains and context. One per fleet.
    Commander,
    /// A machine that runs threads.
    Satellite,
    /// An app: desktop, web or mobile.
    Client,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The dialer's [`crate::PROTOCOL_VERSION`].
    pub protocol: u32,
    pub role: Role,
    /// The dialer's machine or device name, for logs and the machines list.
    pub name: String,
    /// A credential the acceptor checks: a pairing code or device token. `None` when the
    /// transport already vouches for the dialer (in-memory, SSH).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    /// The largest frame the dialer accepts. The acceptor never sends a bigger one.
    #[serde(default = "default_max_frame")]
    pub max_frame: u32,
    /// The dialer's build, such as `ftll 0.1.0`, for logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    /// The machine a dialing satellite is: one paired as another is refused at once
    /// ([`RefusalCode::Machine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The acceptor's [`crate::PROTOCOL_VERSION`]; equal to the dialer's.
    pub protocol: u32,
    pub role: Role,
    pub name: String,
    /// The largest frame the acceptor accepts. The dialer never sends a bigger one.
    #[serde(default = "default_max_frame")]
    pub max_frame: u32,
    /// The acceptor's build, such as `ftll 0.1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    /// The machine whose log this link serves, when the acceptor has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// The identity of the acceptor's event log. Cursors ([`crate::Seq`]) from a different log
    /// mean nothing here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<LogId>,
}

fn default_max_frame() -> u32 {
    MAX_FRAME
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalCode {
    /// The protocol versions differ.
    Version,
    /// The acceptor doesn't take links from this role.
    Role,
    /// The credential is missing, wrong, expired or revoked.
    Auth,
    /// The credential is good but a person must approve this device first.
    Pending,
    /// The credential is good but was paired as another machine than the one dialing.
    Machine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionMismatch {
    pub dialer: u32,
    pub acceptor: u32,
    /// A version hint only. The dialer chooses its own source and verification key.
    pub release: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: RefusalCode,
    pub reason: String,
    // Auto-updates (U7)
    /// The refusing side's build (`ftll 0.2.0 (build …)`), on a version refusal: a satellite
    /// whose commander moved to a newer protocol takes that release itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mismatch: Option<VersionMismatch>,
}

impl Refusal {
    pub fn new(code: RefusalCode, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
            software: None,
            mismatch: None,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "refused ({:?}): {}", self.code, self.reason)
    }
}

/// The body of a [`kind::HANDSHAKE`] frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Handshake {
    Hello(Hello),
    Welcome(Welcome),
    Refused(Refusal),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_omits_a_missing_credential() {
        let hello = Handshake::Hello(Hello {
            protocol: 3,
            role: Role::Satellite,
            name: "studio".into(),
            auth: None,
            max_frame: MAX_FRAME,
            software: None,
            machine: None,
        });
        let json = serde_json::to_string(&hello).unwrap();
        assert_eq!(
            json,
            r#"{"type":"hello","protocol":3,"role":"satellite","name":"studio","max_frame":16777216}"#
        );
        assert_eq!(serde_json::from_str::<Handshake>(&json).unwrap(), hello);
    }

    #[test]
    fn a_missing_frame_limit_means_the_default() {
        let json = r#"{"type":"welcome","protocol":3,"role":"commander","name":"home"}"#;
        let Handshake::Welcome(welcome) = serde_json::from_str(json).unwrap() else {
            panic!("not a welcome");
        };
        assert_eq!(welcome.max_frame, MAX_FRAME);
        assert_eq!(
            (welcome.machine, welcome.log, welcome.software),
            (None, None, None)
        );
    }

    #[test]
    fn a_satellite_welcome_names_its_machine_and_log() {
        let welcome = Handshake::Welcome(Welcome {
            protocol: 7,
            role: Role::Satellite,
            name: "studio".into(),
            max_frame: MAX_FRAME,
            software: Some("ftll 0.1.0".into()),
            machine: Some("studio".into()),
            log: Some("log_1".into()),
        });
        let json = serde_json::to_string(&welcome).unwrap();
        assert_eq!(
            json,
            r#"{"type":"welcome","protocol":7,"role":"satellite","name":"studio","max_frame":16777216,"software":"ftll 0.1.0","machine":"studio","log":"log_1"}"#
        );
        assert_eq!(serde_json::from_str::<Handshake>(&json).unwrap(), welcome);
    }

    #[test]
    fn refusals_name_their_code() {
        let refused = Handshake::Refused(Refusal::new(RefusalCode::Pending, "approve this device"));
        let json = serde_json::to_string(&refused).unwrap();
        assert_eq!(
            json,
            r#"{"type":"refused","code":"pending","reason":"approve this device"}"#
        );
    }

    #[test]
    fn the_preamble_is_one_line() {
        assert_eq!(PREAMBLE.iter().filter(|&&b| b == b'\n').count(), 1);
        assert_eq!(PREAMBLE.last(), Some(&b'\n'));
    }
}
