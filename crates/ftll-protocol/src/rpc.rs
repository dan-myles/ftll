//! Connection framing.
//!
//! 1. The client sends [`ClientMessage::Hello`]; the daemon answers [`DaemonMessage::Welcome`] or
//!    [`DaemonMessage::Goodbye`].
//! 2. The client sends [`ClientMessage::Request`]s, each with a fresh [`RequestId`]. Every request
//!    gets exactly one [`DaemonMessage::Reply`] or [`DaemonMessage::Error`] with the same id.
//! 3. A subscribe request's id names the subscription: its snapshot and events arrive as
//!    [`DaemonMessage::Stream`] until [`Request::Unsubscribe`] or the connection closes.

use serde::{Deserialize, Serialize};

use crate::command::{Command, Reply};
use crate::event::EventRecord;
use crate::ids::{LogId, MachineId, RequestId, Seq, ThreadId};
use crate::shell::ShellSnapshot;
use crate::thread::ThreadSnapshot;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// First message on every connection.
    Hello {
        protocol: u32,
        client: String,
    },
    /// Ask the daemon to reply with [`DaemonMessage::Pong`].
    Ping {
        nonce: u64,
    },
    Request {
        id: RequestId,
        request: Request,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    Command(Command),
    /// Every project and thread. `after` resumes from a cursor of the same log.
    SubscribeShell {
        after: Option<Seq>,
    },
    /// One thread's transcript. `after` resumes from a cursor of the same log.
    SubscribeThread {
        thread: ThreadId,
        after: Option<Seq>,
    },
    Unsubscribe {
        subscription: RequestId,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    /// Reply to [`ClientMessage::Hello`] when the protocol versions match. A `log` different from
    /// the one a client's cursors came from means those cursors are void.
    Welcome {
        protocol: u32,
        daemon: String,
        machine: MachineId,
        log: LogId,
    },
    /// The connection is about to close, and why.
    Goodbye {
        reason: String,
    },
    Pong {
        nonce: u64,
    },
    Reply {
        id: RequestId,
        reply: Reply,
    },
    Error {
        id: RequestId,
        error: RpcError,
    },
    Stream {
        subscription: RequestId,
        item: StreamItem,
    },
}

/// One item on a subscription. A snapshot replaces everything the client held for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StreamItem {
    Shell(ShellSnapshot),
    Thread(ThreadSnapshot),
    Event(EventRecord),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request is malformed or names something invalid, such as a relative path.
    BadRequest,
    NotFound,
    /// The request conflicts with current state, such as sending while a run is going.
    Conflict,
    /// The backend doesn't do this.
    Unsupported,
    /// The agent backend failed or isn't running.
    Backend,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ItemStatus, TurnItem, TurnItemBody};
    use crate::{Event, TurnItemId, decode, encode};

    #[test]
    fn stream_events_round_trip_as_single_lines() {
        let message = DaemonMessage::Stream {
            subscription: "sub-1".into(),
            item: StreamItem::Event(EventRecord {
                seq: Seq(7),
                at: 1,
                event: Event::ItemUpserted {
                    item: TurnItem {
                        id: TurnItemId("i1".into()),
                        thread: "t1".into(),
                        run: None,
                        ordinal: 0,
                        status: ItemStatus::Running,
                        body: TurnItemBody::AssistantMessage {
                            text: "hello\nworld".into(),
                            streaming: true,
                        },
                        parent: None,
                        started_at: None,
                        ended_at: None,
                    },
                },
            }),
        };
        let line = encode(&message).unwrap();
        assert_eq!(line.matches('\n').count(), 1, "embedded newlines are escaped");
        assert_eq!(decode::<DaemonMessage>(&line).unwrap(), message);
    }

    // Transcript
    #[test]
    fn items_stored_before_protocol_3_still_decode() {
        let stored = r#"{"id":"i1","thread":"t1","run":null,"ordinal":0,"status":"completed","body":{"type":"file_change","path":"src/a.rs"}}"#;
        let item: TurnItem = serde_json::from_str(stored).unwrap();
        assert_eq!(item.parent, None);
        assert_eq!(item.started_at, None);
        assert_eq!(
            item.body,
            TurnItemBody::FileChange {
                path: "src/a.rs".into(),
                diffs: vec![]
            }
        );
        let tool = r#"{"type":"tool","name":"read","input":{},"output":null}"#;
        assert!(
            matches!(serde_json::from_str::<TurnItemBody>(tool).unwrap(), TurnItemBody::Tool { images, metadata, .. } if images.is_empty() && metadata.is_null())
        );
    }

    #[test]
    fn commands_use_dotted_names_on_the_wire() {
        let message = ClientMessage::Request {
            id: "r1".into(),
            request: Request::Command(Command::ProjectAdd {
                path: "/src/app".into(),
            }),
        };
        let line = encode(&message).unwrap();
        assert_eq!(
            line,
            "{\"type\":\"request\",\"id\":\"r1\",\"request\":{\"kind\":\"command\",\"command\":\"project.add\",\"path\":\"/src/app\"}}\n"
        );
        assert_eq!(decode::<ClientMessage>(&line).unwrap(), message);
    }

    #[test]
    fn a_resume_names_its_cursor() {
        let line = encode(&Request::SubscribeShell { after: Some(Seq(3)) }).unwrap();
        assert_eq!(line, "{\"kind\":\"subscribe_shell\",\"after\":3}\n");
    }
}
