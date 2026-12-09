//! Machines: the satellites a commander knows, and what each says about itself on its link.
//!
//! A satellite dials its commander (`Hello.role = satellite`) and, on every new link, sends an
//! [`Uplink::Register`] request naming its machine and log. The commander records it in its
//! registry (a [`Machine`], changed only by [`Event`]s in the commander's log), then asks the
//! satellite for its log with [`crate::Request::SubscribeLog`] to keep its mirror current. Load
//! arrives as [`UplinkNotice::Load`] every few seconds and is not logged.
//!
//! Wire names are dotted under `machine.`, as every subject's are.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{LogId, MachineId};

/// One machine in the commander's registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: MachineId,
    /// What the machine calls itself, from its link's `Hello`.
    pub name: String,
    /// `macos`, `linux`, `windows`: Rust's `std::env::consts::OS`.
    pub os: String,
    pub arch: String,
    /// Its build, such as `ftll 0.1.0`.
    pub software: String,
    /// The satellite's event log the commander mirrors. A wiped satellite comes back with a new
    /// one; the old mirror stays readable.
    pub log: LogId,
    pub status: MachineStatus,
    /// When the commander last heard from it: the end of its last link, or now while online.
    pub last_seen: Millis,
    /// Its latest heartbeat while online; `None` before the first and once offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<Load>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineStatus {
    Online,
    Offline,
}

/// How busy a machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Load {
    /// Runs going on it now.
    pub running_runs: u32,
}

/// What a satellite says about itself when its link comes up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub machine: MachineId,
    pub log: LogId,
    pub os: String,
    pub arch: String,
    pub software: String,
    pub load: Load,
}

/// A request a satellite sends its commander, as the payload of a link request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "uplink")]
pub enum Uplink {
    /// Sent first on every link. Answered [`crate::Reply::Accepted`]; the commander then
    /// subscribes to the satellite's log.
    #[serde(rename = "machine.register")]
    Register(Registration),
}

/// A notification a satellite sends its commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "notice")]
pub enum UplinkNotice {
    #[serde(rename = "machine.load")]
    Load(Load),
}

/// Machine commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every machine the commander knows. Replies [`crate::Reply::Machines`].
    #[serde(rename = "machine.list")]
    List,
}

/// What happened to the registry, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// A machine linked for the first time, or came back with a different name, build or log.
    /// `machine` is its whole new state.
    #[serde(rename = "machine.registered")]
    Registered { machine: Machine },
    #[serde(rename = "machine.online")]
    Online { machine: MachineId, load: Load },
    #[serde(rename = "machine.offline")]
    Offline { machine: MachineId, last_seen: Millis },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uplink_requests_use_dotted_names() {
        let register = Uplink::Register(Registration {
            machine: "studio".into(),
            log: "log_1".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            software: "ftll 0.1.0".into(),
            load: Load { running_runs: 2 },
        });
        let json = serde_json::to_string(&register).unwrap();
        assert_eq!(
            json,
            r#"{"uplink":"machine.register","machine":"studio","log":"log_1","os":"macos","arch":"aarch64","software":"ftll 0.1.0","load":{"running_runs":2}}"#
        );
        assert_eq!(serde_json::from_str::<Uplink>(&json).unwrap(), register);
        let load = serde_json::to_string(&UplinkNotice::Load(Load { running_runs: 1 })).unwrap();
        assert_eq!(load, r#"{"notice":"machine.load","running_runs":1}"#);
    }

    #[test]
    fn subject_commands_and_events_sit_flat_beside_the_machine_ones() {
        let list = crate::Command::Machine(Command::List);
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(json, r#"{"command":"machine.list"}"#);
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), list);
        assert!(!list.is_machine_command());

        // The variants before the subjects still win their own names.
        let add: crate::Command = serde_json::from_str(r#"{"command":"project.add","path":"/a"}"#).unwrap();
        assert_eq!(add, crate::Command::ProjectAdd { path: "/a".into() });
        assert!(add.is_machine_command());
        assert!(serde_json::from_str::<crate::Command>(r#"{"command":"hub.nothing"}"#).is_err());

        let offline = crate::Event::Machine(Event::Offline {
            machine: "studio".into(),
            last_seen: 5,
        });
        let record = crate::EventRecord {
            seq: crate::Seq(3),
            at: 6,
            event: offline.clone(),
        };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(
            json,
            r#"{"seq":3,"at":6,"event":"machine.offline","machine":"studio","last_seen":5}"#
        );
        assert_eq!(serde_json::from_str::<crate::EventRecord>(&json).unwrap(), record);
        assert!(offline.is_commander_event() && !offline.in_shell() && offline.thread().is_none());
    }
}
