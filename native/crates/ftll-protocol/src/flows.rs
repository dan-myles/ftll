//! The fleet map's traffic (V2): what moves on each of the commander's links, sampled a few times
//! a second while an app watches ([`crate::rpc::Request::SubscribeFlows`]).
//!
//! Every app and satellite talks to the commander alone, so the fleet is a star: one link per
//! machine or app, each with its route, its round trip and a rate for each kind of traffic. The
//! commander reads counters its links keep as they send and read; it adds no work per message.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::MachineId;
use crate::machine::DeviceId;
use crate::machine::Route;

/// How often the commander samples, in milliseconds.
pub const SAMPLE_MS: u64 = 250;

/// What a link carries, by how it travels: the control channel or a lane's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowKind {
    /// The control channel: turns as they stream, events, commands, loadout pushes.
    Turns,
    /// Blob lanes: build artifacts, updates, attachments and other files.
    Files,
    /// Tail lanes: a command's or a build's live output.
    Logs,
    /// Terminal lanes.
    Terminals,
    /// Screen lanes: a leased device's mirror.
    Devices,
    /// Stage lanes: a 3D scene's frames.
    Scenes,
}

impl FlowKind {
    pub const ALL: [FlowKind; 6] = [
        FlowKind::Turns,
        FlowKind::Files,
        FlowKind::Logs,
        FlowKind::Terminals,
        FlowKind::Devices,
        FlowKind::Scenes,
    ];

    /// Its name as people read it.
    pub fn label(self) -> &'static str {
        match self {
            FlowKind::Turns => "Turns",
            FlowKind::Files => "Files",
            FlowKind::Logs => "Logs",
            FlowKind::Terminals => "Terminals",
            FlowKind::Devices => "Devices",
            FlowKind::Scenes => "3D",
        }
    }
}

/// The far end of a link: the commander is always the near one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Peer {
    Machine(MachineId),
    App(DeviceId),
    /// The app watching the map, on the link it asked on: "you are here".
    Viewer,
}

/// One kind of traffic on one link, per second over the last sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub kind: FlowKind,
    /// Bytes a second from the commander to the peer.
    pub out_bytes: u64,
    /// Bytes a second from the peer to the commander.
    pub in_bytes: u64,
    /// Messages or lane chunks a second, each way.
    pub out_messages: u32,
    pub in_messages: u32,
}

impl Rate {
    pub fn bytes(&self) -> u64 {
        self.out_bytes.saturating_add(self.in_bytes)
    }
}

/// One of the commander's links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkFlow {
    pub peer: Peer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    /// The last keepalive's round trip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u32>,
    /// Only the kinds that moved anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rates: Vec<Rate>,
}

impl LinkFlow {
    pub fn rate(&self, kind: FlowKind) -> Option<&Rate> {
        self.rates.iter().find(|r| r.kind == kind)
    }

    /// Whether anything moved over the last sample.
    pub fn flowing(&self) -> bool {
        self.rates.iter().any(|r| r.bytes() > 0)
    }
}

/// Every link, at one sample.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Flows {
    pub at: Millis,
    pub links: Vec<LinkFlow>,
    /// The paired app watching, when it is one: its [`Peer::App`] link is [`Peer::Viewer`] here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer: Option<DeviceId>,
}

impl Flows {
    pub fn link(&self, peer: &Peer) -> Option<&LinkFlow> {
        self.links.iter().find(|l| &l.peer == peer)
    }

    pub fn flowing(&self) -> bool {
        self.links.iter().any(LinkFlow::flowing)
    }
}
