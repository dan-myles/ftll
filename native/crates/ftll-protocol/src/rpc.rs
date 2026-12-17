//! What a client and a machine say over a link ([`crate::link`]).
//!
//! 1. The client dials with [`crate::link::Hello`] (`role: client`); the machine answers
//!    [`crate::link::Welcome`], which names its machine and log, or refuses.
//! 2. The client sends [`ClientRequest`]s as link requests, each with a fresh [`RequestId`]. Each
//!    gets one link reply carrying a [`crate::Reply`], or a link error carrying an [`RpcError`]. The
//!    `RequestId` is the idempotency key: it survives reconnects, unlike the link's own request
//!    ids, so a command resent on a new link with the same id runs once.
//! 3. A subscribe request's id names the subscription: its snapshot and events arrive as
//!    [`Notification::Stream`] link notifications until [`Request::Unsubscribe`] or the link
//!    closes. The reply to the subscribe always comes before its first item.
//! 4. Bulk bytes go on lanes ([`crate::lane`]): [`Request::BlobGet`] and [`Request::BlobPut`],
//!    and terminals ([`crate::terminal`]): [`Request::TerminalAttach`].

use serde::{Deserialize, Serialize};

use crate::command::Command;
use crate::event::EventRecord;
use crate::ids::{RequestId, Seq, ThreadId};
use crate::lane::{BlobId, LaneTicket};
use crate::shell::ShellSnapshot;
use crate::thread::ThreadSnapshot;

/// The payload of every link request a client sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientRequest {
    pub id: RequestId,
    pub request: Request,
    // Commander
    /// How a commander routes a command when its machine is offline. Satellites ignore it.
    #[serde(default, skip_serializing_if = "crate::placement::Delivery::is_now")]
    pub delivery: crate::placement::Delivery,
}

impl ClientRequest {
    /// `request` under `id`, delivered [`crate::placement::Delivery::Now`].
    pub fn new(id: RequestId, request: Request) -> Self {
        Self {
            id,
            request,
            delivery: crate::placement::Delivery::Now,
        }
    }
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
        // Thread transfer (H9)
        /// The log `after` is a cursor of, as the thread's snapshot named it. A commander serves a
        /// snapshot instead when the thread is in another log now (it moved machines).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        log: Option<crate::LogId>,
    },
    Unsubscribe {
        subscription: RequestId,
    },
    // Links
    /// Fetch a blob. The reply is [`crate::Reply::Blob`], whose ticket the client accepts to read the
    /// bytes; the lane ends after exactly `size` bytes.
    BlobGet {
        blob: BlobId,
    },
    /// Download a private backup archive on a blob lane. Only admins may request one.
    BackupGet {
        blob: BlobId,
    },
    /// Store a blob. The client opens a lane, sends its ticket here, and writes the bytes once the
    /// machine accepts it. The reply ([`crate::Reply::Accepted`]) comes once the bytes are stored and
    /// their SHA-256 matched `blob`. Storing a blob the machine already has is a no-op.
    BlobPut {
        blob: BlobId,
        size: u64,
        ticket: LaneTicket,
    },
    // Commander
    /// Every event in the machine's log after `after` (from the start when `None`), in order,
    /// then live: the commander's replication feed for its mirror. Only a commander may ask, on
    /// the link its satellite dialed. Items are [`StreamItem::Event`]s. A cursor this log has not
    /// reached is refused with [`ErrorCode::Conflict`], and so is one whose event here was not
    /// written at `at` (the time of the event at `after` in the mirror): the log was restored from
    /// an older backup and has moved on since, under the same id.
    SubscribeLog {
        after: Option<Seq>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<crate::Millis>,
    },
    /// A thread's items that are not in its log ([`StreamItem::Git`]), first the current ones and
    /// then each change: what a commander relays beside the thread it serves from its mirror.
    SubscribeLive {
        thread: ThreadId,
    },
    // terminal
    /// Attach to terminal `terminal` of `thread`, starting it first when `open` is set and none
    /// is running by that id. The reply ([`crate::Reply::TerminalAttached`]) carries a lane
    /// ticket the client accepts: output frames come on it, input bytes go back on it. `after`
    /// is the offset the client has read up to on an earlier attach; see [`crate::terminal`].
    /// `size` resizes the terminal to the client's.
    TerminalAttach {
        thread: ThreadId,
        terminal: crate::terminal::TerminalId,
        size: crate::terminal::Size,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<crate::terminal::Open>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    /// Resize a terminal's PTY. Every other attached client hears [`crate::terminal::Frame::Resized`].
    TerminalResize {
        thread: ThreadId,
        terminal: crate::terminal::TerminalId,
        size: crate::terminal::Size,
    },
    /// Stop a terminal's processes and forget it. Closing one already gone is accepted.
    TerminalClose {
        thread: ThreadId,
        terminal: crate::terminal::TerminalId,
    },
    /// The thread's terminals, oldest first ([`crate::Reply::Terminals`]).
    TerminalList {
        thread: ThreadId,
    },
    // Build hosts and device mirrors (F1)
    /// Watch leased device `lease`'s screen: the reply ([`crate::fleet::Reply::Watching`]) carries a
    /// [`crate::lane::LaneKind::Screen`] ticket. Simlock's frames come down it; input goes up it.
    /// The host captures only while a lane is open.
    DeviceWatch {
        lease: String,
    },
    // Baku (B1)
    /// Watch `thread`'s 3D scene: the reply ([`crate::fleet::Reply::Watching`]) carries a
    /// [`crate::lane::LaneKind::Stage`] ticket. Frames render only while a lane is open.
    SceneWatch {
        thread: ThreadId,
    },
    // Fleet UI
    /// The fleet: every machine with its status, route, load, backend and loadout, and (for an
    /// `admin` client) every device. [`StreamItem::Fleet`] now, then again whenever it changes.
    /// A commander's only.
    SubscribeFleet,
    // Hub core
    /// Every project hub: [`StreamItem::Hub`] now, then again whenever one changes. A commander's
    /// only.
    SubscribeHub,
    // Files panel
    /// Search the contents of the scope's files. [`StreamItem::Grep`] batches follow as files are
    /// searched, the last one with `done`; unsubscribing stops the search. Needs `read`.
    SubscribeGrep {
        scope: crate::files::Scope,
        query: crate::files::GrepQuery,
    },
    // Automations
    /// Every automation: [`StreamItem::Automations`] now, then again whenever one changes. A
    /// commander's only.
    SubscribeAutomations,
    // Outbox and the decision queue
    /// The decision queue: [`StreamItem::Queue`] now, then again whenever it changes. A
    /// commander's only.
    SubscribeQueue,
    // Board
    /// One project's Board as `view` asks for it: [`StreamItem::Board`] now, then again whenever
    /// that page changes. A new view is a new subscription. A commander's only.
    SubscribeBoard {
        view: crate::hub::board::BoardView,
    },
    // The fleet map (V2)
    /// What moves on each of the commander's links: [`StreamItem::Flows`] about every
    /// [`crate::flows::SAMPLE_MS`] while subscribed. A commander's only.
    SubscribeFlows,
}

/// The payload of every link notification a machine sends a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Notification {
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
    // git
    /// A thread subscription's workspace status, first when it starts and again whenever it
    /// changes. Not in the log: a resumed subscription gets the current one.
    Git(crate::git::GitStatus),
    // Fleet UI
    /// The whole fleet, first when the subscription starts and again on each change. Not in the
    /// log: it moves no cursor.
    Fleet(Box<crate::machine::Fleet>),
    // Hub core
    /// Every project hub, first when the subscription starts and again on each change. Not in
    /// the log: it moves no cursor.
    Hub(Box<crate::hub::Hubs>),
    // Files panel
    /// A content search's matches so far ([`Request::SubscribeGrep`]). Not in the log.
    Grep(Box<crate::files::GrepBatch>),
    // Automations
    /// Every automation, first when the subscription starts and again on each change. Not in the
    /// log: it moves no cursor.
    Automations(Box<crate::automation::Automations>),
    // Outbox and the decision queue
    /// The decision queue, first when the subscription starts and again on each change. Not in
    /// the log: it moves no cursor.
    Queue(Box<crate::queue::Queue>),
    // Board
    /// A Board page ([`Request::SubscribeBoard`]), first when the subscription starts and again on
    /// each change. Not in the log: it moves no cursor.
    Board(Box<crate::hub::board::BoardPage>),
    // The fleet map (V2)
    /// One sample of the commander's links ([`Request::SubscribeFlows`]). Not in the log.
    Flows(Box<crate::flows::Flows>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request is malformed or names something invalid, such as a relative path.
    BadRequest,
    NotFound,
    /// The request conflicts with current state, such as sending while a run is going.
    Conflict,
    HeadMoved,
    /// A deadline-bound first turn stays with its sender until a slot opens.
    NoThreadSlot,
    /// The backend doesn't do this.
    Unsupported,
    /// The agent backend failed or isn't running.
    Backend,
    Internal,
    // Trust
    /// This device's scopes don't allow the request.
    Forbidden,
    // Commander
    /// The machine that would run this is offline. Sending it again with
    /// [`crate::placement::Delivery::WhenOnline`] queues it until the machine is back.
    Unreachable,
    // Approvals
    /// The agent stopped waiting for this answer: its run ended, or the satellite restarted.
    Expired,
    /// The project has OpenCode config of its own and the user hasn't chosen whether it runs
    /// (`project.trust.set`).
    Untrusted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_head: Option<Box<str>>,
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            current_head: None,
        }
    }

    pub fn head_moved(current: &str) -> Self {
        Self {
            code: ErrorCode::HeadMoved,
            message: "New commits since you reviewed. Review again.".into(),
            current_head: Some(current.into()),
        }
    }

    /// A failure on the machine's side, worded by `error`: [`ErrorCode::Internal`].
    pub fn internal(error: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Internal, error.to_string())
    }

    /// A request the machine won't take as it stands: [`ErrorCode::BadRequest`].
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadRequest, message)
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
        let message = Notification::Stream {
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
        assert_eq!(decode::<Notification>(&line).unwrap(), message);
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
        let message = ClientRequest::new(
            "r1".into(),
            Request::Command(Command::ProjectAdd {
                path: "/src/app".into(),
            }),
        );
        let line = encode(&message).unwrap();
        assert_eq!(
            line,
            "{\"id\":\"r1\",\"request\":{\"kind\":\"command\",\"command\":\"project.add\",\"path\":\"/src/app\"}}\n"
        );
        assert_eq!(decode::<ClientRequest>(&line).unwrap(), message);
    }

    #[test]
    fn a_resume_names_its_cursor() {
        let line = encode(&Request::SubscribeShell { after: Some(Seq(3)) }).unwrap();
        assert_eq!(line, "{\"kind\":\"subscribe_shell\",\"after\":3}\n");
    }

    // Links
    #[test]
    fn blob_requests_carry_their_lane_ticket() {
        let blob = crate::lane::BlobId::parse(&"ab".repeat(32)).unwrap();
        let put = Request::BlobPut {
            blob: blob.clone(),
            size: 3,
            ticket: LaneTicket {
                lane: crate::lane::LaneId(5),
                kind: crate::lane::LaneKind::Blob,
                size: Some(3),
                route: crate::lane::LaneRoute::Link,
            },
        };
        let json = serde_json::to_string(&put).unwrap();
        assert_eq!(
            json,
            format!(
                r#"{{"kind":"blob_put","blob":"{blob}","size":3,"ticket":{{"lane":5,"kind":"blob","size":3,"route":"link"}}}}"#
            )
        );
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), put);
    }
}
