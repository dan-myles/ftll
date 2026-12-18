//! Every request survives the wire (S5). `Request` is tagged by `kind`, and a command's fields sit
//! beside that tag in one JSON object (`Request::Command` and the untagged sub-commands under it),
//! so a command with a field named `kind`, or `command` (the commands' own tag), can be sent but
//! never read: serde refuses the duplicate key. `board.post` did that until its field went out
//! as `post_kind`.

use std::path::Path;

use ftll_protocol::hub::board::{self, BoardView, PostKind};
use ftll_protocol::lane::{BlobId, LaneTicket};
use ftll_protocol::terminal::{Size, TerminalId};
use ftll_protocol::{Command, Request, RequestId, Seq};

/// One of each `Request` variant. The match has no wildcard, so a new variant can't be added
/// without a value here.
fn every_request() -> Vec<Request> {
    let thread: ftll_protocol::ThreadId = "thr_1".into();
    let terminal = TerminalId::parse("t1").unwrap();
    let size = Size { cols: 80, rows: 24 };
    let blob = BlobId::parse(&"a".repeat(64)).unwrap();
    let ticket: LaneTicket =
        serde_json::from_value(serde_json::json!({ "lane": 7, "kind": "blob" })).unwrap();
    let all = vec![
        // The one that clashed: a command whose own field was `kind`.
        Request::Command(Command::Board(board::Command::Post {
            project: "p1".into(),
            channel: Some("general".into()),
            kind: PostKind::Question,
            body: "Which icon set?".into(),
            task: Some(3),
            answers: None,
        })),
        Request::SubscribeShell { after: Some(Seq(4)) },
        Request::SubscribeThread {
            thread: thread.clone(),
            after: Some(Seq(2)),
            log: Some(ftll_protocol::LogId("log_1".into())),
        },
        Request::Unsubscribe {
            subscription: RequestId("r1".into()),
        },
        Request::BlobGet { blob: blob.clone() },
        Request::BackupGet { blob: blob.clone() },
        Request::BlobPut {
            blob,
            size: 3,
            ticket,
        },
        Request::SubscribeLog {
            after: None,
            at: Some(5),
        },
        Request::SubscribeLive {
            thread: thread.clone(),
        },
        Request::TerminalAttach {
            thread: thread.clone(),
            terminal: terminal.clone(),
            size,
            open: None,
            after: Some(9),
        },
        Request::TerminalResize {
            thread: thread.clone(),
            terminal: terminal.clone(),
            size,
        },
        Request::TerminalClose {
            thread: thread.clone(),
            terminal,
        },
        Request::TerminalList {
            thread: thread.clone(),
        },
        Request::SubscribeFleet,
        Request::SubscribeFlows,
        Request::SubscribeHub,
        Request::SubscribeGrep {
            scope: ftll_protocol::files::Scope::Thread(thread),
            query: serde_json::from_value(serde_json::json!({ "pattern": "fn main" })).unwrap(),
        },
        Request::SubscribeAutomations,
        Request::SubscribeQueue,
        // Build hosts and device mirrors (F1)
        Request::DeviceWatch {
            lease: "ftll-t-1".into(),
        },
        // Baku (B1)
        Request::SceneWatch { thread: "t1".into() },
        Request::SubscribeBoard {
            view: BoardView::tasks("p1".into(), 20),
        },
        // The generative canvas (G1)
        Request::SubscribeCanvas {
            conversation: "chief".into(),
            after: Some(41),
        },
        Request::Command(Command::Canvas(ftll_protocol::canvas::Command::Act {
            conversation: "chief".into(),
            node: ftll_protocol::canvas::NodeId::parse("alt").unwrap(),
            revision: 41,
        })),
    ];
    for request in &all {
        match request {
            Request::Command(_)
            | Request::SubscribeShell { .. }
            | Request::SubscribeThread { .. }
            | Request::Unsubscribe { .. }
            | Request::BlobGet { .. }
            | Request::BackupGet { .. }
            | Request::BlobPut { .. }
            | Request::SubscribeLog { .. }
            | Request::SubscribeLive { .. }
            | Request::TerminalAttach { .. }
            | Request::TerminalResize { .. }
            | Request::TerminalClose { .. }
            | Request::TerminalList { .. }
            // Build hosts and device mirrors (F1)
            | Request::DeviceWatch { .. }
            | Request::SceneWatch { .. }
            | Request::SubscribeFleet
            | Request::SubscribeFlows
            | Request::SubscribeHub
            | Request::SubscribeGrep { .. }
            | Request::SubscribeAutomations
            | Request::SubscribeQueue
            | Request::SubscribeBoard { .. }
            | Request::SubscribeCanvas { .. } => {}
        }
    }
    all
}

/// The fields of each variant of each enum named `name` in `text`, as they go on the wire
/// (a field's `#[serde(rename = "…")]` taken into account): (variant, wire name).
fn wire_fields(text: &str, name: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let head = format!("pub enum {name} {{");
    let mut rest = text;
    while let Some(at) = rest.find(&head) {
        let body = &rest[at + head.len()..];
        let end = body.find("\n}").unwrap_or(body.len());
        let (mut variant, mut renamed) = (String::new(), None::<String>);
        for line in body[..end].lines() {
            let trimmed = line.trim();
            let indent = line.len() - line.trim_start().len();
            if indent == 4 && trimmed.starts_with(|c: char| c.is_ascii_uppercase()) {
                variant = trimmed
                    .split(|c: char| !c.is_alphanumeric())
                    .next()
                    .unwrap_or_default()
                    .to_owned();
            } else if indent == 8 {
                if let Some(name) = trimmed
                    .strip_prefix("#[serde(rename = \"")
                    .and_then(|r| r.split('"').next())
                {
                    renamed = Some(name.to_owned());
                } else if let Some((field, _)) = trimmed.split_once(':')
                    && !trimmed.starts_with("//")
                    && !trimmed.starts_with('#')
                    && field
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '_' || c == ' ')
                {
                    let field = field.trim().trim_start_matches("pub ").trim().to_owned();
                    out.push((variant.clone(), renamed.take().unwrap_or(field)));
                }
            }
        }
        rest = &body[end..];
    }
    out
}

#[test]
fn every_request_round_trips_and_no_command_field_shadows_a_tag() {
    for request in every_request() {
        let wire = serde_json::to_string(&request).unwrap();
        let back: Request =
            serde_json::from_str(&wire).unwrap_or_else(|error| panic!("{wire} doesn't read back: {error}"));
        assert_eq!(back, request, "{wire}");
    }

    // Every command enum under `Request::Command` shares its object with the tags `kind` and
    // `command`: none of their fields may go out under either name.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.clone()];
    let mut clashes = Vec::new();
    let mut scanned = 0;
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for name in ["Command", "Push", "Request"] {
            for (variant, field) in wire_fields(&text, name) {
                scanned += 1;
                if field == "kind" || field == "command" {
                    clashes.push(format!("{}: {name}::{variant} sends `{field}`", path.display()));
                }
            }
        }
    }
    assert!(scanned > 200, "the scan found only {scanned} fields");
    assert!(clashes.is_empty(), "fields that clash with a tag: {clashes:#?}");
}
