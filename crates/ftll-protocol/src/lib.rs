//! The contract between FTLL clients (desktop, web, mobile) and `ftlld`, the daemon that runs on
//! every machine.
//!
//! Every message is one JSON object per line. The same messages travel over a local socket, an SSH
//! tunnel or a peer-to-peer link, so nothing here may assume the client and daemon share a
//! filesystem.
//!
//! A connection starts with [`ClientMessage::Hello`] and [`DaemonMessage::Welcome`]. Events carry a
//! [`Seq`] from the daemon's event log, so a client that reconnects asks for everything after the
//! last one it saw instead of starting over.

use serde::{Deserialize, Serialize};

/// Bumped on any breaking change to the messages below.
pub const PROTOCOL_VERSION: u32 = 1;

/// Position in a daemon's event log. Strictly increasing per daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Seq(pub u64);

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);
    };
}

id!(
    /// One machine running `ftlld`.
    MachineId
);
id!(
    /// A project: a folder on one machine.
    ProjectId
);
id!(
    /// A conversation with one agent backend.
    ThreadId
);
id!(
    /// A pending question from an agent that needs the user's answer.
    PermissionId
);

/// Messages a client sends to the daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// First message on every connection.
    Hello { protocol: u32, client: String },
    /// Stream events after `after`, or from the start of the log when `None`.
    Subscribe { after: Option<Seq> },
    /// Ask the daemon to reply with [`DaemonMessage::Pong`].
    Ping { nonce: u64 },
}

/// Messages the daemon sends to a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    /// Reply to [`ClientMessage::Hello`] when the protocol versions match.
    Welcome {
        protocol: u32,
        daemon: String,
        machine: MachineId,
    },
    /// The connection is about to close, and why.
    Goodbye {
        reason: String,
    },
    Pong {
        nonce: u64,
    },
    Event {
        seq: Seq,
        event: Event,
    },
}

/// Something that happened on the daemon. The UI's state is a fold over these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    ThreadStarted {
        thread: ThreadId,
        project: ProjectId,
        backend: String,
        title: Option<String>,
    },
    /// A piece of the assistant's reply, appended to the message `message`.
    MessageDelta {
        thread: ThreadId,
        message: String,
        text: String,
    },
    ToolStarted {
        thread: ThreadId,
        call: String,
        tool: String,
        input: serde_json::Value,
    },
    ToolFinished {
        thread: ThreadId,
        call: String,
        ok: bool,
        output: serde_json::Value,
    },
    PermissionRequested {
        thread: ThreadId,
        permission: PermissionId,
        title: String,
    },
    PermissionResolved {
        thread: ThreadId,
        permission: PermissionId,
        allowed: bool,
    },
    TurnFinished {
        thread: ThreadId,
    },
    Error {
        thread: Option<ThreadId>,
        message: String,
    },
}

/// Encodes one message as a single line, newline included.
pub fn encode<T: Serialize>(message: &T) -> serde_json::Result<String> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    Ok(line)
}

/// Decodes one line produced by [`encode`].
pub fn decode<'a, T: Deserialize<'a>>(line: &'a str) -> serde_json::Result<T> {
    serde_json::from_str(line.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_as_single_lines() {
        let message = DaemonMessage::Event {
            seq: Seq(7),
            event: Event::MessageDelta {
                thread: ThreadId("t1".into()),
                message: "m1".into(),
                text: "hello\nworld".into(),
            },
        };
        let line = encode(&message).unwrap();
        assert_eq!(line.matches('\n').count(), 1, "embedded newlines are escaped");
        assert_eq!(decode::<DaemonMessage>(&line).unwrap(), message);
    }

    #[test]
    fn the_wire_format_is_tagged_snake_case() {
        let line = encode(&ClientMessage::Subscribe { after: Some(Seq(3)) }).unwrap();
        assert_eq!(line, "{\"type\":\"subscribe\",\"after\":3}\n");
    }
}
