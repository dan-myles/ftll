//! The backend against a scripted OpenCode HTTP server: when prompts may go out, what a dropped
//! event stream loses and recovers, and how long a stuck server can hold FTLL up.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{Backend, BackendError, BackendEvent, BackendEventKind, Intent, Prompt, SessionId};
use ftll_opencode::OpenCode;
use ftll_opencode::http::{Client, Deadlines};
use ftll_opencode::session::{Options, Shared};
use ftll_protocol::{ItemStatus, RunId, RunOutcome, TurnItemBody};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// A fresh prompt id, as the daemon mints them.
fn message() -> ftll_backend::MessageRef {
    ftll_backend::MessageRef(ftll_opencode::ids::ascending_id("msg"))
}

#[derive(Default)]
struct Script {
    /// How long a new event stream takes to send its headers.
    stream_delay: Duration,
    /// How long after its headers a stream says `server.connected`.
    connected_delay: Duration,
    /// Frames a stream sends right behind `server.connected`, in the same write.
    connected_tail: Vec<String>,
    hang_prompts: bool,
    /// `session.active` never answers.
    hang_reads: bool,
    /// The session's durable sequence number, as `log.synced` reports it.
    seq: u64,
    hang_streams: bool,
    /// Opening a stream answers 500 with a body that never finishes.
    stall_stream_errors: bool,
    /// How many `session.active` lookups fail before they succeed.
    failing_active: u32,
    active: Value,
    /// `session.message.list` pages, newest first; each points at the next by cursor.
    pages: Vec<Value>,
    permissions: Value,
    /// Holds each prompt's HTTP answer until notified.
    prompt_gate: Option<Arc<tokio::sync::Notify>>,
    /// What `session.interrupt` answers: whether something was running.
    interrupt_ok: bool,
    /// Holds each interrupt's effect (logged `stop_effect`) and answer until notified.
    interrupt_gate: Option<Arc<tokio::sync::Notify>>,
    /// Holds each `session.message.list` answer until notified.
    messages_gate: Option<Arc<tokio::sync::Notify>>,
    /// A prompt doesn't start and take itself into a busy period on the stream, as an idle
    /// OpenCode 2.4.6 does (`session.execution.started`, `session.inbox.delivered`).
    no_delivery: bool,
    /// Prompts are answered 409 `PromptConflictError`: the id was used already.
    conflict_prompts: bool,
    /// The stream open now, for what the server says on its own (weak: a test closes the stream
    /// by dropping its sender).
    live: Option<mpsc::WeakUnboundedSender<String>>,
    /// The id of the last prompt sent.
    prompted: Option<String>,
    // Transcript
    /// How many shell output reads fail before they succeed.
    failing_shell_reads: u32,
    /// `session.message.list` pages of one session, by session; others get `pages`.
    session_pages: std::collections::HashMap<String, Vec<Value>>,
    /// What `session.get` says each child's parent is; any other session is top-level.
    parents: std::collections::HashMap<String, String>,
    /// Sessions `session.get` and `session.message.list` answer 404 for.
    gone: Vec<String>,
    // Approvals
    /// Subagent sessions under `ses_1`.
    children: Vec<&'static str>,
    /// How many times stopping each subagent fails before it works.
    /// Holds the subagent listing until notified.
    tree_gate: Option<Arc<tokio::sync::Notify>>,
    failing_stops: std::collections::HashMap<&'static str, u32>,
    /// Holds each instruction entry's HTTP answer until notified.
    instruction_gate: Option<Arc<tokio::sync::Notify>>,
    /// The instruction entries the session holds, by key, and every value written, in the order
    /// the writes landed.
    instructions: std::collections::BTreeMap<String, Value>,
    instruction_writes: Vec<String>,
}

/// One open event stream: send frames down it, or drop it to close the stream.
type Stream = mpsc::UnboundedSender<String>;

struct Fake {
    base: String,
    log: Arc<Mutex<Vec<String>>>,
    script: Arc<Mutex<Script>>,
    streams: mpsc::UnboundedReceiver<Stream>,
}

impl Fake {
    async fn start(script: Script) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let script = Arc::new(Mutex::new(script));
        let (streams_tx, streams) = mpsc::unbounded_channel();
        let (l, s) = (log.clone(), script.clone());
        tokio::spawn(async move {
            loop {
                let (conn, _) = listener.accept().await.unwrap();
                tokio::spawn(serve(conn, l.clone(), s.clone(), streams_tx.clone()));
            }
        });
        Self {
            base,
            log,
            script,
            streams,
        }
    }

    fn client(&self, deadlines: Deadlines) -> Client {
        Client::with_deadlines(self.base.clone(), "secret", deadlines)
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// The log of subscriptions and prompts only; recovery lookups interleave with them freely.
    fn order(&self) -> Vec<String> {
        self.log()
            .into_iter()
            .filter(|entry| matches!(entry.as_str(), "subscribe" | "subscribed" | "prompt"))
            .collect()
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap()
    }

    async fn next_stream(&mut self) -> Stream {
        tokio::time::timeout(Duration::from_secs(10), self.streams.recv())
            .await
            .expect("an event stream opens")
            .unwrap()
    }
}

async fn serve(
    conn: TcpStream,
    log: Arc<Mutex<Vec<String>>>,
    script: Arc<Mutex<Script>>,
    streams: mpsc::UnboundedSender<Stream>,
) {
    let mut reader = BufReader::new(conn);
    let mut head = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.unwrap();
    let mut conn = reader.into_inner();
    let target = head.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let path = path.to_owned();
    let cursor = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("cursor="))
        .and_then(|page| page.trim_start_matches('p').parse::<usize>().ok())
        .unwrap_or(0);
    let note = |entry: &str| log.lock().unwrap().push(entry.to_owned());
    let respond = |status: &str, json: Value| {
        let body = json.to_string();
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let reply = if path == "GET /api/event" {
        note("subscribe");
        let (delay, connected_delay, hang, stall, tail) = {
            let s = script.lock().unwrap();
            let tail: String = s
                .connected_tail
                .iter()
                .map(|f| format!("data: {f}\n\n"))
                .collect();
            (
                s.stream_delay,
                s.connected_delay,
                s.hang_streams,
                s.stall_stream_errors,
                tail,
            )
        };
        if hang {
            std::future::pending::<()>().await;
        }
        if stall {
            let head = "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 100\r\n\r\nbroken";
            let _ = conn.write_all(head.as_bytes()).await;
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(delay).await;
        let open = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
        if conn.write_all(open.as_bytes()).await.is_err() {
            return;
        }
        tokio::time::sleep(connected_delay).await;
        let connected = format!("data: {{\"type\":\"server.connected\",\"data\":{{}}}}\n\n{tail}");
        if conn.write_all(connected.as_bytes()).await.is_err() {
            return;
        }
        note("subscribed");
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        script.lock().unwrap().live = Some(tx.downgrade());
        let _ = streams.send(tx);
        while let Some(frame) = rx.recv().await {
            if conn
                .write_all(format!("data: {frame}\n\n").as_bytes())
                .await
                .is_err()
            {
                return;
            }
        }
        return;
    } else if path.starts_with("PUT /api/experimental/session/") && path.contains("/instructions/entries/") {
        note("instructions");
        let gate = script.lock().unwrap().instruction_gate.clone();
        if let Some(gate) = gate {
            gate.notified().await;
        }
        let key = path.rsplit('/').next().unwrap_or_default().to_owned();
        let value = serde_json::from_slice::<Value>(&body).unwrap_or_default()["value"].clone();
        let mut s = script.lock().unwrap();
        s.instruction_writes
            .push(value.as_str().unwrap_or_default().to_owned());
        s.instructions.insert(key, value);
        "HTTP/1.1 204 No Content\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
    } else if path.starts_with("DELETE /api/experimental/session/") && path.contains("/instructions/entries/")
    {
        note("instructions delete");
        let key = path.rsplit('/').next().unwrap_or_default().to_owned();
        script.lock().unwrap().instructions.remove(&key);
        "HTTP/1.1 204 No Content\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
    } else if path.starts_with("GET /api/experimental/session/") && path.ends_with("/instructions/entries") {
        note("instructions list");
        let entries: Vec<Value> = script
            .lock()
            .unwrap()
            .instructions
            .iter()
            .map(|(key, value)| json!({ "key": key, "value": value }))
            .collect();
        respond("200 OK", json!({ "data": entries }))
    } else if path.starts_with("POST /api/session/") && path.ends_with("/prompt") {
        note("prompt");
        if script.lock().unwrap().hang_prompts {
            std::future::pending::<()>().await;
        }
        if script.lock().unwrap().conflict_prompts {
            let body = json!({ "name": "PromptConflictError", "data": {} }).to_string();
            let reply = format!(
                "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = conn.write_all(reply.as_bytes()).await;
            return;
        }
        // Admitted on receipt, before the answer: an idle session starts on it and takes it.
        let id = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|b| b.get("id").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        let session = path.split('/').nth(3).unwrap_or_default().to_owned();
        let (deliver, live) = {
            let mut s = script.lock().unwrap();
            s.prompted = Some(id.clone());
            (!s.no_delivery, s.live.as_ref().and_then(|live| live.upgrade()))
        };
        if deliver && let Some(live) = live {
            let _ = live.send(event(
                "session.execution.started",
                json!({ "sessionID": session }),
            ));
            let _ = live.send(event(
                "session.inbox.delivered",
                json!({ "sessionID": session, "inboxID": id }),
            ));
        }
        let gate = script.lock().unwrap().prompt_gate.clone();
        if let Some(gate) = gate {
            gate.notified().await;
        }
        respond("200 OK", json!({ "data": { "id": id } }))
    } else if path.starts_with("GET /api/experimental/session/") && path.ends_with("/log") {
        note("seq");
        let seq = script.lock().unwrap().seq;
        let body = format!("data: {{\"type\":\"log.synced\",\"aggregateID\":\"ses\",\"seq\":{seq}}}\n\n");
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    } else if path.starts_with("GET /api/session/") && path.ends_with("/inbox") {
        respond("200 OK", json!({ "data": [] }))
    } else if let Some(child) = path
        .strip_prefix("POST /api/session/")
        .and_then(|rest| rest.strip_suffix("/interrupt"))
        .filter(|id| script.lock().unwrap().children.contains(id))
    {
        note(&format!("interrupt {child}"));
        let mut s = script.lock().unwrap();
        match s.failing_stops.get_mut(child) {
            Some(left) if *left > 0 => {
                *left -= 1;
                respond("500 Internal Server Error", json!({ "error": "busy" }))
            }
            _ => respond("200 OK", json!({ "interrupted": true })),
        }
    } else if path.starts_with("POST /api/session/") && path.ends_with("/interrupt") {
        note("interrupt");
        let gate = script.lock().unwrap().interrupt_gate.clone();
        if let Some(gate) = gate {
            gate.notified().await;
            note("stop_effect");
        }
        respond(
            "200 OK",
            json!({ "interrupted": script.lock().unwrap().interrupt_ok }),
        )
    } else if path == "GET /api/session/active" {
        note("active");
        if script.lock().unwrap().hang_reads {
            std::future::pending::<()>().await;
        }
        let mut s = script.lock().unwrap();
        if s.failing_active > 0 {
            s.failing_active -= 1;
            respond("500 Internal Server Error", json!({ "error": "busy" }))
        } else if s.prompted.is_none() {
            // Idle until the first prompt.
            respond("200 OK", json!({ "data": {} }))
        } else {
            respond("200 OK", json!({ "data": s.active.clone() }))
        }
    } else if let Some(session) = path
        .strip_prefix("GET /api/session/")
        .and_then(|rest| rest.strip_suffix("/message"))
        .filter(|session| {
            let s = script.lock().unwrap();
            s.session_pages.contains_key(*session) || s.gone.iter().any(|g| g == session)
        })
    {
        // Transcript: a child session's own history, or its absence.
        let s = script.lock().unwrap();
        if s.gone.iter().any(|g| g == session) {
            note(&format!("messages {session} gone"));
            "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
        } else {
            note(&format!("messages {session} p{cursor}"));
            let pages = &s.session_pages[session];
            let data = pages.get(cursor).cloned().unwrap_or(json!([]));
            let next = (cursor + 1 < pages.len()).then(|| format!("p{}", cursor + 1));
            respond("200 OK", json!({ "data": data, "cursor": { "next": next } }))
        }
    } else if path.starts_with("GET /api/shell/") && path.ends_with("/output") {
        // Transcript: each read returns one byte more, so a reader's cursor shows where it is.
        let at = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("cursor="))
            .and_then(|c| c.parse::<u64>().ok())
            .unwrap_or(0);
        note(&format!("shell {at}"));
        let mut s = script.lock().unwrap();
        if s.failing_shell_reads > 0 {
            s.failing_shell_reads -= 1;
            respond("500 Internal Server Error", json!({ "error": "busy" }))
        } else {
            respond(
                "200 OK",
                json!({ "data": { "output": "x", "cursor": at + 1, "size": at + 1, "truncated": false } }),
            )
        }
    } else if path.starts_with("GET /api/session/") && path.ends_with("/message") {
        note(&format!("messages p{cursor}"));
        // Read on receipt; a gate holds only the answer.
        let (data, next, gate) = {
            let s = script.lock().unwrap();
            // The session is empty until the first prompt: what the pages hold comes after it.
            let empty = Vec::new();
            let pages = if s.prompted.is_some() { &s.pages } else { &empty };
            let mut data = pages.get(cursor).cloned().unwrap_or(json!([]));
            // The stored prompt is the one sent, under the id the client chose.
            if let (Some(id), Some(messages)) = (s.prompted.clone(), data.as_array_mut())
                && let Some(user) = messages.iter_mut().find(|m| m["type"] == "user")
            {
                user["id"] = json!(id);
            }
            let next = (cursor + 1 < pages.len()).then(|| format!("p{}", cursor + 1));
            (data, next, s.messages_gate.clone())
        };
        if let Some(gate) = gate {
            gate.notified().await;
        }
        respond("200 OK", json!({ "data": data, "cursor": { "next": next } }))
    } else if path.starts_with("GET /api/session/") && path.ends_with("/permission") {
        note("permissions");
        let s = script.lock().unwrap();
        let permissions = if s.prompted.is_some() {
            s.permissions.clone()
        } else {
            json!([])
        };
        respond("200 OK", json!({ "data": permissions }))
    } else if let Some(id) = path
        .strip_prefix("GET /api/session/")
        .filter(|rest| !rest.contains('/') && *rest != "active")
    {
        // `session.get`: a session never retitled, top-level unless the script names its parent.
        note(&format!("lookup {id}"));
        let s = script.lock().unwrap();
        if s.gone.iter().any(|g| g == id) {
            "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
        } else {
            let parent = s.parents.get(id);
            respond(
                "200 OK",
                json!({ "data": { "id": id, "title": null, "parentID": parent } }),
            )
        }
    } else if path == "GET /api/session" {
        note("tree");
        let gate = script.lock().unwrap().tree_gate.clone();
        if let Some(gate) = gate {
            gate.notified().await;
        }
        // Approvals: the subagents under `ses_1`.
        let children: Vec<Value> = if query.contains("parentID=ses_1") {
            let s = script.lock().unwrap();
            s.children
                .iter()
                .map(|id| json!({ "id": id, "parentID": "ses_1", "title": "general" }))
                .collect()
        } else {
            Vec::new()
        };
        respond("200 OK", json!({ "data": children, "cursor": { "next": null } }))
    } else if path.starts_with("GET /api/session/") && path.ends_with("/form") {
        // Approvals: no questions.
        respond("200 OK", json!({ "data": [] }))
    } else {
        "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
    };
    let _ = conn.write_all(reply.as_bytes()).await;
}

fn event(kind: &str, data: Value) -> String {
    json!({ "type": kind, "data": data }).to_string()
}

async fn next(events: &mut mpsc::UnboundedReceiver<BackendEvent>) -> BackendEventKind {
    tokio::time::timeout(Duration::from_secs(10), events.recv())
        .await
        .expect("an event arrives")
        .unwrap()
        .kind
}

#[tokio::test]
async fn prompts_wait_until_the_event_stream_is_live_also_after_a_reconnect() {
    let mut fake = Fake::start(Script {
        stream_delay: Duration::from_millis(400),
        ..Script::default()
    })
    .await;
    let (sink, _events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &RunId::from("run_1"), &message(), "hi".into())
        .await
        .unwrap();
    assert_eq!(fake.order(), ["subscribe", "subscribed", "prompt"]);

    drop(fake.next_stream().await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    backend
        .send(
            &SessionId("ses_2".into()),
            &RunId::from("run_11"),
            &message(),
            "again".into(),
        )
        .await
        .unwrap();
    assert_eq!(
        fake.order(),
        [
            "subscribe",
            "subscribed",
            "prompt",
            "subscribe",
            "subscribed",
            "prompt"
        ],
        "the second prompt waited for the new subscription"
    );
}

#[tokio::test]
async fn a_run_that_ends_while_the_stream_is_down_keeps_its_text_and_ends() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(
            &session,
            &RunId::from("run_2"),
            &message(),
            "Reply with exactly: pong".into(),
        )
        .await
        .unwrap();

    let stream = fake.next_stream().await;
    let at = json!({ "sessionID": "ses_1", "assistantMessageID": "msg_a", "ordinal": 0 });
    stream.send(event("session.text.started", at.clone())).unwrap();
    let mut delta = at.clone();
    delta["delta"] = json!("po");
    stream.send(event("session.text.delta", delta)).unwrap();
    // The stream drops inside the coalescing window, with "po" still held.
    drop(stream);

    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::Item {
            status: ItemStatus::Running,
            ..
        }
    ));
    assert_eq!(
        next(&mut events).await,
        BackendEventKind::TextDelta {
            key: "text:msg_a:0".into(),
            text: "po".into()
        },
        "the held delta was flushed when the stream ended"
    );
    assert_eq!(
        next(&mut events).await,
        BackendEventKind::Item {
            key: "text:msg_a:0".into(),
            status: ItemStatus::Completed,
            body: TurnItemBody::AssistantMessage {
                text: "pong".into(),
                streaming: false
            },
            parent: None,
        },
        "the reply's final text was read back after reconnecting"
    );
    assert_eq!(
        next(&mut events).await,
        BackendEventKind::RunFinished {
            outcome: RunOutcome::Completed
        }
    );
}

#[tokio::test]
async fn a_stuck_read_fails_at_its_deadline() {
    let fake = Fake::start(Script {
        hang_reads: true,
        ..Script::default()
    })
    .await;
    let client = fake.client(Deadlines {
        request: Duration::from_millis(300),
        ..Deadlines::default()
    });
    let started = tokio::time::Instant::now();
    let result = client.active_sessions().await;
    assert!(result.is_err(), "got {result:?}");
    assert!(started.elapsed() < Duration::from_secs(2));
}

/// A prompt OpenCode received may take effect however long its answer takes, so FTLL never stops
/// waiting for it: its answer comes, or its connection dies.
#[tokio::test]
async fn a_slow_prompt_is_waited_for_past_the_request_deadline() {
    let fake = Fake::start(Script {
        hang_prompts: true,
        ..Script::default()
    })
    .await;
    let client = fake.client(Deadlines {
        request: Duration::from_millis(300),
        ..Deadlines::default()
    });
    let session = SessionId("ses_1".into());
    let hi: ftll_backend::Prompt = "hi".into();
    let prompt = client.prompt(&session, "msg_1", &hi);
    let waited = tokio::time::timeout(Duration::from_secs(1), prompt).await;
    assert!(waited.is_err(), "still waiting: {waited:?}");
}

#[tokio::test]
async fn an_event_stream_that_never_opens_fails_at_its_deadline() {
    let fake = Fake::start(Script {
        hang_streams: true,
        ..Script::default()
    })
    .await;
    let client = fake.client(Deadlines {
        subscribe: Duration::from_millis(300),
        ..Deadlines::default()
    });
    let started = tokio::time::Instant::now();
    assert!(client.events().await.is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
}

/// A run that ended: the idle marker, its reply, its prompt.
fn finished_run() -> Value {
    json!([
        { "id": "msg_idle", "type": "idle", "outcome": "succeeded" },
        { "id": "msg_a", "type": "assistant", "time": { "created": 1, "completed": 2 },
          "content": [{ "type": "text", "text": "pong" }] },
        { "id": "msg_u", "type": "user", "text": "Reply with exactly: pong" }
    ])
}

/// Everything that arrives within `window`.
async fn collect(
    events: &mut mpsc::UnboundedReceiver<BackendEvent>,
    window: Duration,
) -> Vec<BackendEventKind> {
    let mut got = Vec::new();
    let deadline = tokio::time::Instant::now() + window;
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, events.recv()).await {
        got.push(event.kind);
    }
    got
}

fn ends(events: &[BackendEventKind]) -> Vec<&RunOutcome> {
    events
        .iter()
        .filter_map(|e| match e {
            BackendEventKind::RunFinished { outcome } => Some(outcome),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_stop_while_the_prompt_waits_for_the_stream_cancels_it() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let backend = Arc::new(
        OpenCode::attach(fake.client(Deadlines::default()), sink)
            .await
            .unwrap(),
    );
    fake.script().stream_delay = Duration::from_millis(700);
    drop(fake.next_stream().await);
    tokio::time::sleep(Duration::from_millis(100)).await;

    let session = SessionId("ses_1".into());
    let sending = tokio::spawn({
        let (backend, session) = (backend.clone(), session.clone());
        async move {
            backend
                .send(&session, &RunId::from("run_3"), &message(), "please run".into())
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    backend.interrupt(&session, &RunId::from("run_3")).await.unwrap();
    assert!(
        matches!(sending.await.unwrap(), Err(BackendError::Cancelled)),
        "the send is cancelled; the backend ends the run"
    );

    let got = collect(&mut events, Duration::from_millis(1500)).await;
    assert!(
        matches!(ends(&got)[..], [RunOutcome::Interrupted { .. }]),
        "the run ended stopped: {got:?}"
    );
    let log = fake.log();
    assert!(
        log.contains(&"subscribed".into()) && log.iter().filter(|e| *e == "subscribed").count() == 2,
        "the stream came back: {log:?}"
    );
    assert!(
        !log.contains(&"prompt".into()),
        "the stopped prompt never went out: {log:?}"
    );
}

#[tokio::test]
async fn a_run_recovery_ended_is_not_ended_again_by_its_late_live_copy() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_12"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();

    // The run finishes just as the stream comes back: its live end is right behind the hello.
    let at = json!({ "sessionID": "ses_1", "assistantMessageID": "msg_a", "ordinal": 0, "text": "pong" });
    fake.script().connected_tail = vec![
        event("session.text.ended", at),
        event("session.execution.succeeded", json!({ "sessionID": "ses_1" })),
    ];
    drop(fake.next_stream().await);
    let _stream = fake.next_stream().await;

    let got = collect(&mut events, Duration::from_millis(600)).await;
    assert_eq!(ends(&got).len(), 1, "the run ended once: {got:?}");
    let keys: Vec<&String> = got
        .iter()
        .filter_map(|e| match e {
            BackendEventKind::Item { key, .. } => Some(key),
            _ => None,
        })
        .collect();
    assert!(
        !keys.is_empty() && keys.iter().all(|k| *k == "text:msg_a:0"),
        "recovered and live copies share the item: {keys:?}"
    );
}

#[tokio::test]
async fn a_failed_lookup_is_retried_while_the_stream_keeps_flowing() {
    let mut fake = Fake::start(Script {
        failing_active: 1,
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_13"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let _stream = fake.next_stream().await;

    let got = collect(&mut events, Duration::from_secs(3)).await;
    assert_eq!(
        ends(&got),
        [&RunOutcome::Completed],
        "the lost run closed after a retry: {got:?}"
    );
    assert!(fake.log().iter().filter(|e| *e == "active").count() >= 2);
}

#[tokio::test]
async fn a_stalled_error_body_on_the_stream_fails_at_its_deadline() {
    let fake = Fake::start(Script {
        stall_stream_errors: true,
        ..Script::default()
    })
    .await;
    let client = fake.client(Deadlines {
        subscribe: Duration::from_millis(100),
        ..Deadlines::default()
    });
    let opened = tokio::time::timeout(Duration::from_millis(500), client.events()).await;
    assert!(
        matches!(opened, Ok(Err(_))),
        "the deadline covered the error body: {opened:?}"
    );
}

#[tokio::test]
async fn a_run_still_active_at_reconnect_keeps_what_finished_meanwhile() {
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": { "type": "running" } }),
        pages: vec![json!([
            { "id": "msg_a", "type": "assistant", "time": { "created": 1, "completed": 2 },
              "content": [{ "type": "text", "text": "pong" }] },
            { "id": "msg_u", "type": "user", "text": "hi" }
        ])],
        permissions: json!([{ "id": "per_1", "sessionID": "ses_1", "action": "shell", "resources": ["rm -rf build"] }]),
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_14"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;

    let got = collect(&mut events, Duration::from_millis(500)).await;
    assert!(ends(&got).is_empty(), "OpenCode is still running it: {got:?}");
    assert!(
        got.contains(&BackendEventKind::Item {
            key: "text:msg_a:0".into(),
            status: ItemStatus::Completed,
            body: TurnItemBody::AssistantMessage {
                text: "pong".into(),
                streaming: false
            },
            parent: None,
        }),
        "the reply that finished during the gap is back: {got:?}"
    );
    assert!(
        got.iter().any(|e| matches!(e, BackendEventKind::Item { key, status: ItemStatus::Running, .. } if key == "approval:per_1")),
        "the pending approval is back: {got:?}"
    );

    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    let got = collect(&mut events, Duration::from_millis(300)).await;
    assert_eq!(ends(&got), [&RunOutcome::Completed], "its live end still lands");
}

#[tokio::test]
async fn recovery_reads_back_page_by_page_to_the_prompt() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![
            json!([
                { "id": "msg_idle", "type": "idle", "outcome": "succeeded" },
                { "id": "msg_b", "type": "assistant", "time": { "created": 3, "completed": 4 },
                  "content": [{ "type": "text", "text": "second" }] }
            ]),
            json!([
                { "id": "msg_a", "type": "assistant", "time": { "created": 1, "completed": 2 },
                  "content": [{ "type": "text", "text": "first" }] },
                { "id": "msg_u", "type": "user", "text": "go" }
            ]),
        ],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_15"),
            &message(),
            "go".into(),
        )
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let _stream = fake.next_stream().await;

    let got = collect(&mut events, Duration::from_millis(600)).await;
    let texts: Vec<&str> = got
        .iter()
        .filter_map(|e| match e {
            BackendEventKind::Item {
                body: TurnItemBody::AssistantMessage { text, .. },
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["first", "second"], "both pages, oldest first: {got:?}");
    assert_eq!(ends(&got), [&RunOutcome::Completed]);
    assert!(fake.log().contains(&"messages p1".into()));
}

/// Waits until the fake has seen `entry` `times` times.
async fn logged_times(fake: &Fake, entry: &str, times: usize) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while fake.log().iter().filter(|e| *e == entry).count() < times {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the fake saw it");
}

/// Waits until the fake has seen `entry`.
async fn logged(fake: &Fake, entry: &str) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !fake.log().iter().any(|e| e == entry) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the fake saw it");
}

#[tokio::test]
async fn a_deferred_stop_never_reaches_the_next_run() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fake = Fake::start(Script {
        prompt_gate: Some(gate.clone()),
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = Arc::new(
        OpenCode::attach(fake.client(Deadlines::default()), sink)
            .await
            .unwrap(),
    );
    let stream = fake.next_stream().await;
    let session = SessionId("ses_1".into());
    let first = tokio::spawn({
        let (backend, session) = (backend.clone(), session.clone());
        async move {
            backend
                .send(&session, &RunId::from("run_4"), &message(), "first".into())
                .await
        }
    });
    logged(&fake, "prompt").await;
    // Stop while the prompt is on its way: carried out once OpenCode has it.
    backend.interrupt(&session, &RunId::from("run_4")).await.unwrap();
    fake.script().prompt_gate = None;
    gate.notify_one();
    // The Stop goes out once the run is seen executing; OpenCode finds nothing running.
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    logged(&fake, "interrupt").await;
    // The first run ends on its own.
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished { .. }
    ));
    first.await.unwrap().unwrap();

    backend
        .send(&session, &RunId::from("run_5"), &message(), "second".into())
        .await
        .unwrap();
    fake.script().interrupt_ok = true;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let log = fake.log();
    let second_prompt = log.iter().rposition(|e| e == "prompt").unwrap();
    assert!(
        !log[second_prompt + 1..].contains(&"interrupt".to_owned()),
        "the first run's Stop never reached the second run: {log:?}"
    );
}

#[tokio::test]
async fn a_prompt_accepted_across_a_reconnect_is_read_back() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fake = Fake::start(Script {
        prompt_gate: Some(gate.clone()),
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = Arc::new(
        OpenCode::attach(fake.client(Deadlines::default()), sink)
            .await
            .unwrap(),
    );
    let sending = tokio::spawn({
        let backend = backend.clone();
        async move {
            backend
                .send(
                    &SessionId("ses_1".into()),
                    &RunId::from("run_16"),
                    &message(),
                    "hi".into(),
                )
                .await
        }
    });
    logged(&fake, "prompt").await;
    // OpenCode runs the prompt while its HTTP answer is held and the stream drops and returns.
    drop(fake.next_stream().await);
    let _stream = fake.next_stream().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.notify_one();
    sending.await.unwrap().unwrap();

    let got = collect(&mut events, Duration::from_millis(800)).await;
    assert_eq!(
        ends(&got),
        [&RunOutcome::Completed],
        "the accepted run was read back: {got:?}"
    );
}

#[tokio::test]
async fn a_live_end_on_reconnect_still_reads_back_what_the_gap_held() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_17"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();
    fake.script().connected_tail = vec![event(
        "session.execution.succeeded",
        json!({ "sessionID": "ses_1" }),
    )];
    drop(fake.next_stream().await);
    let _stream = fake.next_stream().await;

    let got = collect(&mut events, Duration::from_millis(600)).await;
    assert!(
        got.iter().any(|e| matches!(e, BackendEventKind::Item { body: TurnItemBody::AssistantMessage { text, .. }, .. } if text == "pong")),
        "the reply finished during the gap is back: {got:?}"
    );
    assert_eq!(ends(&got).len(), 1, "and the run ended once: {got:?}");
}

#[tokio::test]
async fn a_recovered_tool_keeps_its_details_when_it_finishes_live() {
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": {} }),
        pages: vec![json!([
            { "id": "msg_a", "type": "assistant", "content": [{ "type": "tool", "id": "tool1", "name": "shell",
              "state": { "status": "running", "input": { "command": "echo hello" } } }] },
            { "id": "msg_u", "type": "user", "text": "hi" }
        ])],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &RunId::from("run_18"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;
    let recovered = next(&mut events).await;
    assert!(matches!(
        recovered,
        BackendEventKind::Item {
            body: TurnItemBody::CommandExecution { .. },
            ..
        }
    ));

    let done = json!({ "sessionID": "ses_1", "id": "tool1", "content": [{ "type": "text", "text": "hello" }], "metadata": { "exit": 0 } });
    stream.send(event("session.tool.success", done)).unwrap();
    assert_eq!(
        next(&mut events).await,
        BackendEventKind::Item {
            key: "tool:tool1".into(),
            status: ItemStatus::Completed,
            body: TurnItemBody::CommandExecution {
                command: "echo hello".into(),
                output: Some("hello".into()),
                exit_code: Some(0),
            },
            parent: None,
        },
        "the live result kept the command read back"
    );
}

#[tokio::test]
async fn an_old_recovered_end_does_not_swallow_the_next_runs_end() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![finished_run()],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &RunId::from("run_6"), &message(), "first".into())
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;
    // The first run ended during the gap; recovery reports it, and no live copy ever comes.
    loop {
        if matches!(next(&mut events).await, BackendEventKind::RunFinished { .. }) {
            break;
        }
    }

    backend
        .send(&session, &RunId::from("run_7"), &message(), "second".into())
        .await
        .unwrap();
    {
        let mut script = fake.script();
        script.active = json!({ "ses_1": {} });
        script.pages = vec![json!([
            { "id": "msg_b", "type": "assistant", "time": { "created": 3, "completed": 4 },
              "content": [{ "type": "text", "text": "second" }] },
            { "id": "msg_u2", "type": "user", "text": "second" }
        ])];
    }
    // The second run starts during another gap: its start is never seen live.
    drop(stream);
    let stream = fake.next_stream().await;
    let recovered = next(&mut events).await;
    assert!(
        matches!(recovered, BackendEventKind::Item { body: TurnItemBody::AssistantMessage { text, .. }, .. } if text == "second")
    );

    // The second run ends: stored, then published. An end carries no ids, so FTLL may check it
    // against what OpenCode stored.
    {
        let mut script = fake.script();
        script.active = json!({});
        script.pages = vec![json!([
            { "id": "msg_idle2", "type": "idle", "outcome": "succeeded" },
            { "id": "msg_b", "type": "assistant", "time": { "created": 3, "completed": 4 },
              "content": [{ "type": "text", "text": "second" }] },
            { "id": "msg_u2", "type": "user", "text": "second" }
        ])];
    }
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    let got = collect(&mut events, Duration::from_millis(500)).await;
    assert_eq!(
        ends(&got),
        [&RunOutcome::Completed],
        "the second run's only end landed: {got:?}"
    );
}

#[tokio::test]
async fn an_execution_opencode_starts_itself_is_a_run_with_its_items() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let _backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    // A wake-up for finished background work: no prompt from FTLL.
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    // Its step's message, then the tool's ask about it: an ask names the message it came from.
    stream
        .send(event(
            "session.step.started",
            json!({ "sessionID": "ses_1", "assistantMessageID": "msg_bg" }),
        ))
        .unwrap();
    let asked = json!({
        "sessionID": "ses_1", "id": "per_bg", "action": "shell", "resources": ["echo hello"],
        "source": { "type": "tool", "messageID": "msg_bg", "id": "t-bg" }
    });
    stream.send(event("permission.asked", asked)).unwrap();
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();

    let got = collect(&mut events, Duration::from_millis(400)).await;
    assert!(
        matches!(got.first(), Some(BackendEventKind::RunStarted)),
        "it starts a run: {got:?}"
    );
    assert!(
        got.iter().any(|e| matches!(e, BackendEventKind::Item { key, status: ItemStatus::Running, .. } if key == "approval:per_bg")),
        "its approval shows: {got:?}"
    );
    assert_eq!(ends(&got), [&RunOutcome::Completed], "and it ends: {got:?}");
}

// Regressions from the review of 7842ac9: each failed there.

fn run(id: &str) -> RunId {
    RunId::from(id)
}

async fn finish_live(stream: &Stream) {
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
}

#[tokio::test]
async fn a_stop_for_a_run_that_ended_says_nothing_and_leaves_the_next_run_alone() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "A".into())
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    finish_live(&stream).await;
    let end = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(end.run, Some(run("run_a")));
    // The daemon hasn't recorded A's end yet and stops it; then B starts.
    backend.interrupt(&session, &run("run_a")).await.unwrap();
    backend
        .send(&session, &run("run_b"), &message(), "B".into())
        .await
        .unwrap();
    let got = collect(&mut events, Duration::from_millis(1500)).await;
    assert!(ends(&got).is_empty(), "nothing ends B: {got:?}");
    assert!(
        !fake.log().contains(&"interrupt".to_owned()),
        "A's Stop never asked OpenCode"
    );
}

// Approvals, simulation finding 1: nor does it stop the subagents of the period going now.
#[tokio::test]
async fn a_stop_for_a_run_that_ended_stops_no_subagent_of_the_next() {
    let mut fake = Fake::start(Script {
        children: vec!["ses_c1"],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "A".into())
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    finish_live(&stream).await;
    let end = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(end.run, Some(run("run_a")));
    // B's period runs a subagent; the daemon, not yet aware A ended, stops A.
    backend
        .send(&session, &run("run_b"), &message(), "B".into())
        .await
        .unwrap();
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    stream
        .send(event(
            "session.created",
            json!({ "sessionID": "ses_c1", "parentID": "ses_1", "agent": "general" }),
        ))
        .unwrap();
    let _ = collect(&mut events, Duration::from_millis(300)).await;
    backend.interrupt(&session, &run("run_a")).await.unwrap();
    let _ = collect(&mut events, Duration::from_millis(500)).await;
    let log = fake.log();
    assert!(
        !log.iter().any(|entry| entry.starts_with("interrupt")),
        "A's Stop stopped nothing: {log:?}"
    );
}

#[tokio::test]
async fn the_next_prompt_waits_until_an_interrupt_already_sent_is_answered() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fake = Fake::start(Script {
        interrupt_gate: Some(gate.clone()),
        interrupt_ok: true,
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = Arc::new(
        OpenCode::attach(fake.client(Deadlines::default()), sink)
            .await
            .unwrap(),
    );
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "A".into())
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    backend.interrupt(&session, &run("run_a")).await.unwrap();
    logged(&fake, "interrupt").await;
    // A ends on its own while OpenCode still holds the interrupt.
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished { .. }
    ));
    let second = tokio::spawn({
        let (backend, session) = (backend.clone(), session.clone());
        async move {
            backend
                .send(&session, &run("run_b"), &message(), "B".into())
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fake.log().iter().filter(|e| *e == "prompt").count(), 1, "B waits");
    gate.notify_one();
    second.await.unwrap().unwrap();
    let log = fake.log();
    let effect = log.iter().position(|e| e == "stop_effect").unwrap();
    let prompt = log.iter().rposition(|e| e == "prompt").unwrap();
    assert!(effect < prompt, "the interrupt landed before B went out: {log:?}");
}

#[tokio::test]
async fn a_reply_still_being_written_at_a_read_back_completes_when_it_ends() {
    // Read back while A is still running: its reply so far comes back, still streaming.
    let writing = json!([
        { "id": "msg_a", "type": "assistant", "time": { "created": 1 },
          "content": [{ "type": "text", "text": "po" }] },
        { "id": "msg_u", "type": "user", "text": "first" }
    ]);
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": {} }),
        pages: vec![writing],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "first".into())
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;
    logged_times(&fake, "messages p0", 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Its end comes live: the whole reply, then the period's end. A delta from before the read
    // can't be placed against what was read, and is left out.
    let at = json!({ "sessionID": "ses_1", "assistantMessageID": "msg_a", "ordinal": 0 });
    let mut delta = at.clone();
    delta["delta"] = json!("n");
    stream.send(event("session.text.delta", delta)).unwrap();
    let mut ended = at;
    ended["text"] = json!("pong");
    stream.send(event("session.text.ended", ended)).unwrap();
    stream
        .send(event(
            "session.execution.succeeded",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    let got = collect(&mut events, Duration::from_millis(800)).await;
    assert!(
        got.contains(&BackendEventKind::Item {
            key: "text:msg_a:0".into(),
            status: ItemStatus::Running,
            body: TurnItemBody::AssistantMessage {
                text: "po".into(),
                streaming: true
            },
            parent: None,
        }),
        "the reply so far came back: {got:?}"
    );
    assert!(
        !got.iter()
            .any(|e| matches!(e, BackendEventKind::TextDelta { .. })),
        "no delta lands on what was read: {got:?}"
    );
    assert!(
        got.iter().any(|e| matches!(e, BackendEventKind::Item { body: TurnItemBody::AssistantMessage { text, streaming: false }, .. } if text == "pong")),
        "it completed: {got:?}"
    );
    assert_eq!(ends(&got), [&RunOutcome::Completed]);
}

#[tokio::test]
async fn a_read_back_from_before_a_second_loss_does_not_settle_it() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": {} }),
        pages: vec![json!([{ "id": "msg_u", "type": "user", "text": "first" }])],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &run("run_a"),
            &message(),
            "first".into(),
        )
        .await
        .unwrap();
    // Read-backs from here on are held until notified.
    fake.script().messages_gate = Some(gate.clone());
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;
    logged_times(&fake, "messages p0", 2).await;
    // The run finishes during a second gap, after the first read-back took its snapshot.
    {
        let mut script = fake.script();
        script.pages = vec![finished_run()];
        script.active = json!({});
        script.messages_gate = None;
    }
    drop(stream);
    let _stream = fake.next_stream().await;
    gate.notify_one();
    let got = collect(&mut events, Duration::from_secs(2)).await;
    assert_eq!(
        ends(&got),
        [&RunOutcome::Completed],
        "a fresh read-back ends it: {got:?}"
    );
}

#[tokio::test]
async fn work_opencode_started_in_an_idle_session_during_a_gap_is_found() {
    // After the run's idle marker, work of OpenCode's own: a notice it took and the reply it is
    // writing.
    let mut pages = finished_run();
    let later = json!([
        { "id": "msg_c", "type": "assistant", "time": { "created": 5 }, "content": [] },
        { "id": "msg_n", "type": "synthetic", "text": "a background task finished" }
    ]);
    let mut stored = later.as_array().unwrap().clone();
    stored.append(pages.as_array_mut().unwrap());
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": {} }),
        pages: vec![Value::Array(stored)],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(
            &SessionId("ses_1".into()),
            &run("run_a"),
            &message(),
            "first".into(),
        )
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    finish_live(&stream).await;
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished { .. }
    ));
    drop(stream);
    let _stream = fake.next_stream().await;
    let got = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(got.kind, BackendEventKind::RunStarted), "{got:?}");
    assert!(got.run.is_some_and(|id| id != run("run_a")), "a run of its own");
}

#[tokio::test]
async fn a_recovered_finished_tool_keeps_its_command_when_its_success_arrives_late() {
    let tool = json!([
        { "id": "msg_a", "type": "assistant", "content": [{ "type": "tool", "id": "tool1", "name": "shell",
          "state": { "status": "completed", "input": { "command": "echo hello" },
                     "content": [{ "type": "text", "text": "hello" }], "metadata": { "exit": 0 } } }] },
        { "id": "msg_u", "type": "user", "text": "hi" }
    ]);
    let mut fake = Fake::start(Script {
        active: json!({ "ses_1": {} }),
        pages: vec![tool],
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    backend
        .send(&SessionId("ses_1".into()), &run("run_a"), &message(), "hi".into())
        .await
        .unwrap();
    drop(fake.next_stream().await);
    let stream = fake.next_stream().await;
    let recovered = next(&mut events).await;
    assert!(matches!(
        recovered,
        BackendEventKind::Item {
            body: TurnItemBody::CommandExecution { .. },
            ..
        }
    ));
    stream
        .send(event(
            "session.tool.success",
            json!({ "sessionID": "ses_1", "id": "tool1", "content": [{ "type": "text", "text": "hello" }], "metadata": { "exit": 0 } }),
        ))
        .unwrap();
    let late = next(&mut events).await;
    assert!(
        matches!(&late, BackendEventKind::Item { body: TurnItemBody::CommandExecution { command, .. }, .. } if command == "echo hello"),
        "{late:?}"
    );
}

#[tokio::test]
async fn a_session_task_ends_when_the_daemon_stops_listening() {
    let (sink, events) = mpsc::unbounded_channel::<BackendEvent>();
    let shared = Arc::new(Shared::new(
        Client::new("http://127.0.0.1:1".into(), "secret"),
        sink,
    ));
    let weak = Arc::downgrade(&shared);
    let inbox = shared.session(&SessionId("gone".into()));
    drop(shared);
    drop(events);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        weak.upgrade().is_none(),
        "the task doesn't keep what it shares alive"
    );
    assert!(inbox.is_closed(), "the task ended");
}

#[tokio::test(start_paused = true)]
async fn an_idle_session_task_is_evicted_once_nobody_holds_it() {
    let (sink, _events) = crate::transcript_events();
    let options = Options {
        wait_limit: Duration::from_secs(5),
        evict_after: Duration::from_secs(60),
        inbox: 8,
    };
    let api = Arc::new(Client::new("http://127.0.0.1:1".into(), "secret"));
    let shared = Arc::new(Shared::with_api(api, sink, options));
    let held = shared.session(&SessionId("ses_1".into()));
    drop(shared.session(&SessionId("ses_2".into())));
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(shared.tasks(), 1, "the held one stays");
    drop(held);
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(shared.tasks(), 0);
    let wakeups = shared.wakeups();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(shared.wakeups(), wakeups, "nothing wakes with no work");
}

/// The eighth review's probe: OpenCode received a Stop and acts on it late. FTLL keeps waiting for
/// its answer, so the next prompt goes out only after it has landed, however long that takes.
#[tokio::test]
async fn review_timed_out_interrupt_still_lands_after_next_prompt() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fake = Fake::start(Script {
        interrupt_gate: Some(gate.clone()),
        interrupt_ok: true,
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let client = fake.client(Deadlines {
        request: Duration::from_millis(200),
        ..Deadlines::default()
    });
    let backend = Arc::new(OpenCode::attach(client, sink).await.unwrap());
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "A".into())
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    backend.interrupt(&session, &run("run_a")).await.unwrap();
    logged(&fake, "interrupt").await;
    stream
        .send(event("session.execution.succeeded", json!({"sessionID":"ses_1"})))
        .unwrap();
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished { .. }
    ));
    let second = tokio::spawn({
        let (backend, session) = (backend.clone(), session.clone());
        async move {
            backend
                .send(&session, &run("run_b"), &message(), "B".into())
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before_release = fake.log();
    gate.notify_one();
    logged(&fake, "stop_effect").await;
    let result = second.await.unwrap();
    let log = fake.log();
    eprintln!("before remote effect release: {before_release:?}; B={result:?}; full order={log:?}");
    let effect = log.iter().position(|e| e == "stop_effect").unwrap();
    let prompt = log.iter().rposition(|e| e == "prompt").unwrap();
    assert!(
        effect < prompt,
        "a received Stop must settle before the next prompt is dispatched"
    );
}

// --- Transcript: shells and subagents over the wire ------------------------------------------

/// The cursors the fake's shell was read at, in order.
fn shell_reads(fake: &Fake) -> Vec<u64> {
    fake.log()
        .iter()
        .filter_map(|entry| entry.strip_prefix("shell ").and_then(|c| c.parse().ok()))
        .collect()
}

/// A period OpenCode starts in session `s`, with a shell call that starts shell `sh_1`.
fn start_shell(stream: &Stream) {
    for (kind, data) in [
        ("session.execution.started", json!({"sessionID": "s"})),
        (
            "session.tool.input.started",
            json!({"sessionID": "s", "id": "cmd", "name": "shell"}),
        ),
        (
            "shell.created",
            json!({"info": {"id": "sh_1", "metadata": {"sessionID": "s", "callID": "cmd"}}}),
        ),
    ] {
        stream.send(event(kind, data)).unwrap();
    }
}

#[tokio::test]
async fn a_shell_keeps_being_read_from_its_cursor_after_the_stream_reconnects() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    start_shell(&stream);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let got = collect(&mut events, Duration::from_millis(50)).await;
    assert!(
        got.iter().any(
            |e| matches!(e, BackendEventKind::TextDelta { key, text } if key == "tool:cmd" && text.starts_with('x'))
        ),
        "what the shell printed reaches its command item: {got:?}"
    );
    let before = shell_reads(&fake);
    assert!(!before.is_empty(), "the running shell is read");
    drop(stream);
    let _stream = fake.next_stream().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = shell_reads(&fake);
    drop(backend);
    assert!(
        after.len() > before.len() + 1,
        "reading went on after the reconnect: {after:?}"
    );
    assert!(
        after.windows(2).all(|w| w[1] == w[0] + 1),
        "each read starts where the last ended, never at 0 again: {after:?}"
    );
}

#[tokio::test]
async fn a_failed_shell_read_is_retried() {
    let mut fake = Fake::start(Script {
        failing_shell_reads: 2,
        ..Script::default()
    })
    .await;
    let (sink, _events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    start_shell(&stream);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let reads = shell_reads(&fake);
    drop(backend);
    assert!(reads.len() > 3, "reads went on past two failures: {reads:?}");
    assert!(
        reads.iter().any(|&at| at > 0),
        "a read succeeded and moved the cursor: {reads:?}"
    );
}

#[tokio::test]
async fn a_shell_stops_being_read_when_its_period_ends() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, _events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    start_shell(&stream);
    tokio::time::sleep(Duration::from_millis(400)).await;
    stream
        .send(event(
            "session.execution.interrupted",
            json!({"sessionID": "s", "reason": "user"}),
        ))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let settled = shell_reads(&fake).len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let later = shell_reads(&fake).len();
    drop(backend);
    assert!(settled > 0);
    assert_eq!(later, settled, "no reads after the period ended");
}

#[tokio::test]
async fn a_subagents_work_reaches_its_roots_task_and_card() {
    let mut fake = Fake::start(Script {
        parents: [("child".to_owned(), "s".to_owned())].into(),
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let _backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    for (kind, data) in [
        ("session.execution.started", json!({"sessionID": "s"})),
        (
            "session.tool.input.started",
            json!({"sessionID": "s", "id": "call_1", "name": "subagent"}),
        ),
        (
            "session.tool.called",
            json!({"sessionID": "s", "id": "call_1", "input": {"agent": "explore", "description": "look around", "prompt": "look"}}),
        ),
        (
            "session.created",
            json!({"sessionID": "child", "parentID": "s", "title": "look around"}),
        ),
        (
            "session.tool.progress",
            json!({"sessionID": "s", "id": "call_1", "metadata": {"sessionID": "child"}}),
        ),
        ("session.execution.started", json!({"sessionID": "child"})),
        (
            "session.text.ended",
            json!({"sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "text": "found it"}),
        ),
    ] {
        stream.send(event(kind, data)).unwrap();
    }
    let mut got = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, events.recv()).await {
        got.push(event);
    }
    let reply = got
        .iter()
        .find(|e| matches!(&e.kind, BackendEventKind::Item { key, .. } if key == "child/text:m:0"))
        .unwrap_or_else(|| panic!("the child's reply arrives under its own key: {got:?}"));
    assert_eq!(
        reply.session,
        SessionId("s".into()),
        "reported under the root session"
    );
    assert!(
        matches!(&reply.kind, BackendEventKind::Item { parent: Some(card), .. } if card == "tool:call_1"),
        "pointing at its card: {reply:?}"
    );
    let starts = got
        .iter()
        .filter(|e| e.kind == BackendEventKind::RunStarted)
        .count();
    assert_eq!(starts, 1, "the child's start is no run of the root's: {got:?}");
}

#[tokio::test]
async fn a_gone_child_never_holds_back_its_roots_read_back() {
    let mut fake = Fake::start(Script {
        active: json!({}),
        pages: vec![json!([
            { "id": "msg_idle", "type": "idle", "outcome": "succeeded" },
            { "id": "msg_b", "type": "assistant", "time": { "created": 3, "completed": 4 },
              "content": [{ "type": "text", "text": "all done" }] },
            { "id": "msg_a", "type": "assistant", "time": { "created": 1, "completed": 2 },
              "content": [{ "type": "tool", "id": "call_1", "name": "subagent",
                            "state": { "status": "completed", "input": { "description": "look" },
                                       "metadata": { "sessionID": "child" },
                                       "content": [{ "type": "text", "text": "found" }] } }] },
            { "id": "msg_u", "type": "user", "text": "hi", "time": { "created": 1 } }
        ])],
        gone: vec!["child".into()],
        no_delivery: true,
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    backend
        .send(
            &SessionId("s".into()),
            &RunId::from("run_1"),
            &message(),
            "hi".into(),
        )
        .await
        .unwrap();
    drop(stream);
    let _stream = fake.next_stream().await;
    let got = collect(&mut events, Duration::from_millis(800)).await;
    assert!(
        got.iter()
            .any(|e| matches!(e, BackendEventKind::Item { key, .. } if key == "text:msg_b:0")),
        "the root's reply is back: {got:?}"
    );
    assert_eq!(ends(&got), [&RunOutcome::Completed], "and its end: {got:?}");
    assert!(
        got.iter().any(|e| matches!(e, BackendEventKind::Item { key, parent: Some(card), body: TurnItemBody::SystemNotice { message }, .. }
            if key == "child/read-back" && card == "tool:call_1" && message.contains("gone"))),
        "the card says its child is gone: {got:?}"
    );
    let reads = fake.log().iter().filter(|e| *e == "messages child gone").count();
    assert_eq!(reads, 1, "a gone child isn't asked again");
}

// Approvals, review 3 item 8: Stop retries subagents it couldn't stop, and says so when some
// still run.
#[tokio::test]
async fn stop_retries_subagents_and_reports_those_it_could_not_stop() {
    let mut fake = Fake::start(Script {
        children: vec!["ses_c1", "ses_c2", "ses_c3"],
        failing_stops: [("ses_c2", 2), ("ses_c3", u32::MAX)].into(),
        ..Script::default()
    })
    .await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let session = SessionId("ses_1".into());
    // The thread's last run left its subagents working: its task saw them start.
    let stream = fake.next_stream().await;
    for child in ["ses_c1", "ses_c2", "ses_c3"] {
        stream
            .send(event(
                "session.created",
                json!({ "sessionID": child, "parentID": "ses_1", "agent": "general" }),
            ))
            .unwrap();
    }
    let _ = collect(&mut events, Duration::from_millis(300)).await;
    let error = backend
        .interrupt(&session, &RunId::from("run_x"))
        .await
        .expect_err("one subagent still runs");
    assert!(error.to_string().contains("could not stop 1 subagent"), "{error}");
    let log = fake.log();
    let tries = |id: &str| log.iter().filter(|e| **e == format!("interrupt {id}")).count();
    assert_eq!(tries("ses_c1"), 1, "a stopped one isn't stopped again");
    assert_eq!(tries("ses_c2"), 3, "retried until it stopped");
    assert_eq!(tries("ses_c3"), 5, "retried, then reported");

    // Stop again: the one left stops now.
    fake.script().failing_stops.clear();
    backend.interrupt(&session, &RunId::from("run_x")).await.unwrap();
}

// Approvals, review 4 item 7: when the server dies, a subagent's request waiting with no run of the
// thread's own expires, as nothing can answer it any more.
#[tokio::test]
async fn a_subagent_request_expires_when_the_server_dies_with_no_run_going() {
    use ftll_opencode::session::{Input, Shared};
    let (sink, mut events) = crate::transcript_events();
    let shared = Arc::new(Shared::new(Client::new("http://127.0.0.1:1".into(), "x"), sink));
    let inbox = shared.session(&SessionId("ses_1".into()));
    let created = json!({"type": "session.created", "data": {"sessionID": "ses_c", "parentID": "ses_1"}});
    let asked = json!({"type": "permission.asked", "data": {"id": "per_c", "sessionID": "ses_c", "action": "edit", "resources": ["a"]}});
    inbox.send(Input::Live(created)).await.unwrap();
    inbox.send(Input::Live(asked)).await.unwrap();
    assert_eq!(approval_status(&mut events).await, ItemStatus::Running);
    inbox
        .send(Input::ServerDown {
            message: "opencode exited".into(),
            at: 0.0,
        })
        .await
        .unwrap();
    assert_eq!(
        approval_status(&mut events).await,
        ItemStatus::Failed,
        "it expired"
    );
}

/// The status of the next approval item reported, past anything else.
async fn approval_status(events: &mut mpsc::UnboundedReceiver<BackendEvent>) -> ItemStatus {
    loop {
        // A subagent's carries its session's prefix, as the transcript keys its other work.
        if let BackendEventKind::Item { key, status, .. } = next(events).await
            && ftll_opencode::requests::identity(&key).starts_with("approval:")
        {
            return status;
        }
    }
}

// Approvals, review 4 P1: a Stop while the session is being made ready for a prompt (its project
// instructions attached) means the prompt never goes out.
#[tokio::test]
async fn a_stop_while_the_session_is_made_ready_means_the_prompt_never_goes_out() {
    use ftll_opencode::session::{Input, Shared};
    let gate = Arc::new(tokio::sync::Notify::new());
    let fake = Fake::start(Script {
        instruction_gate: Some(gate.clone()),
        ..Script::default()
    })
    .await;
    let repo = tempfile::tempdir().unwrap();
    std::fs::write(repo.path().join("AGENTS.md"), "Be careful.").unwrap();
    let (sink, mut events) = crate::transcript_events();
    let shared = Arc::new(Shared::new(fake.client(Deadlines::default()), sink));
    shared.instructions.enable();
    let session = SessionId("ses_1".into());
    shared.instructions.track(&session, repo.path().to_str().unwrap());
    let inbox = shared.session(&session);
    inbox.send(Input::Connected).await.unwrap();
    let (done, sent) = tokio::sync::oneshot::channel();
    inbox
        .send(Input::Send {
            run: RunId::from("run_1"),
            work: ftll_opencode::session::Work::Prompt {
                id: message().0,
                prompt: "go".into(),
            },
            done,
        })
        .await
        .unwrap();
    logged(&fake, "instructions").await;
    let (stopped, _) = tokio::sync::oneshot::channel();
    inbox
        .send(Input::Stop {
            run: RunId::from("run_1"),
            done: stopped,
        })
        .await
        .unwrap();
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished {
            outcome: RunOutcome::Interrupted { .. }
        }
    ));
    gate.notify_one();
    assert!(
        matches!(sent.await.unwrap(), Err(ftll_backend::BackendError::Cancelled)),
        "the send ends, stopped"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !fake.log().contains(&"prompt".to_owned()),
        "the stopped prompt never went out: {:?}",
        fake.log()
    );
}

// Approvals, review 5 F6: an instruction write a Stop left behind lands before the next prompt's,
// never after it, so the next prompt goes out with the instructions as they are now.
#[tokio::test]
async fn a_stopped_preparations_write_never_lands_after_the_next_prompts() {
    use ftll_opencode::session::{Input, Shared};
    let gate = Arc::new(tokio::sync::Notify::new());
    let fake = Fake::start(Script {
        instruction_gate: Some(gate.clone()),
        ..Script::default()
    })
    .await;
    let repo = tempfile::tempdir().unwrap();
    std::fs::write(repo.path().join("AGENTS.md"), "Original instructions.").unwrap();
    let (sink, mut events) = crate::transcript_events();
    let shared = Arc::new(Shared::new(fake.client(Deadlines::default()), sink));
    shared.instructions.enable();
    let session = SessionId("ses_1".into());
    shared.instructions.track(&session, repo.path().to_str().unwrap());
    let inbox = shared.session(&session);
    inbox.send(Input::Connected).await.unwrap();
    let (done, first) = tokio::sync::oneshot::channel();
    inbox
        .send(Input::Send {
            run: RunId::from("run_1"),
            work: ftll_opencode::session::Work::Prompt {
                id: message().0,
                prompt: "first".into(),
            },
            done,
        })
        .await
        .unwrap();
    logged(&fake, "instructions").await;
    let (stopped, _) = tokio::sync::oneshot::channel();
    inbox
        .send(Input::Stop {
            run: RunId::from("run_1"),
            done: stopped,
        })
        .await
        .unwrap();
    assert!(matches!(
        next(&mut events).await,
        BackendEventKind::RunFinished { .. }
    ));
    assert!(matches!(
        first.await.unwrap(),
        Err(ftll_backend::BackendError::Cancelled)
    ));

    std::fs::write(
        repo.path().join("AGENTS.md"),
        "Updated instructions for the next run.",
    )
    .unwrap();
    fake.script().instruction_gate = None;
    let (done, second) = tokio::sync::oneshot::channel();
    inbox
        .send(Input::Send {
            run: RunId::from("run_2"),
            work: ftll_opencode::session::Work::Prompt {
                id: message().0,
                prompt: "second".into(),
            },
            done,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The old write, held until now, lands first; the new one after it.
    gate.notify_one();
    second.await.unwrap().unwrap();
    // Time for any write still on its way to land.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let writes = fake.script().instruction_writes.clone();
    println!("writes in the order they landed: {writes:?}");
    assert!(
        writes.last().unwrap().contains("Updated instructions"),
        "{writes:?}"
    );
    let held: Vec<Value> = fake.script().instructions.values().cloned().collect();
    assert_eq!(held.len(), 1);
    assert!(held[0].as_str().unwrap().contains("Updated instructions"));
    let log = fake.log();
    let prompt = log.iter().position(|e| e == "prompt").unwrap();
    let last_write = log.iter().rposition(|e| e == "instructions").unwrap();
    assert!(
        last_write < prompt,
        "the prompt went out after its instructions: {log:?}"
    );
}

// Approvals, review 5 F7: after the satellite restarts, FTLL finds what it put on a session before and
// takes away what the instructions no longer need, leaving other entries alone.
#[tokio::test]
async fn after_a_restart_instruction_entries_left_from_before_are_cleared() {
    use ftll_opencode::session::Shared;
    let fake = Fake::start(Script::default()).await;
    {
        let mut s = fake.script();
        for key in [
            "ftll.project-instructions.01",
            "ftll.project-instructions.02",
            "ftll.project-instructions",
        ] {
            s.instructions.insert(key.into(), json!("old guidance"));
        }
        s.instructions.insert("someone.else".into(), json!("theirs"));
    }
    let repo = tempfile::tempdir().unwrap();
    std::fs::write(repo.path().join("AGENTS.md"), "New guidance.").unwrap();
    let (sink, _events) = crate::transcript_events();
    let fresh = Arc::new(Shared::new(fake.client(Deadlines::default()), sink));
    fresh.instructions.enable();
    let session = SessionId("ses_1".into());
    ftll_opencode::instructions::attach(&fresh, &session, repo.path().to_str().unwrap())
        .await
        .unwrap();
    let held = fake.script().instructions.clone();
    println!("after the first refresh: {held:?}");
    assert_eq!(
        held.keys().map(String::as_str).collect::<Vec<_>>(),
        ["ftll.project-instructions.01", "someone.else"]
    );
    assert!(
        held["ftll.project-instructions.01"]
            .as_str()
            .unwrap()
            .contains("New guidance.")
    );
    assert_eq!(held["someone.else"], json!("theirs"));
}

// Approvals, review 6 F2: a Stop's subagent sweep is the session task's own work. No prompt goes
// out until it is done, so an earlier Stop never reaches the subagents of a later prompt.
#[tokio::test]
async fn a_stops_subagent_sweep_finishes_before_the_next_prompt_goes_out() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let backend = Arc::new(
        OpenCode::attach(fake.client(Deadlines::default()), sink)
            .await
            .unwrap(),
    );
    let session = SessionId("ses_1".into());
    backend
        .send(&session, &run("run_a"), &message(), "A".into())
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    // The read-back after connecting lists the subagents too: the sweep's listing comes after.
    logged(&fake, "prompt").await;
    let listed = fake.log().iter().filter(|e| *e == "tree").count();
    let gate = Arc::new(tokio::sync::Notify::new());
    fake.script().tree_gate = Some(gate.clone());
    let (b, s) = (backend.clone(), session.clone());
    let stopping = tokio::spawn(async move { b.interrupt(&s, &run("run_a")).await });
    logged_times(&fake, "tree", listed + 1).await;
    finish_live(&stream).await;
    let _ = collect(&mut events, Duration::from_millis(100)).await;
    // The sweep still lists A's subagents: B waits.
    let (b, s) = (backend.clone(), session.clone());
    let sending = tokio::spawn(async move { b.send(&s, &run("run_b"), &message(), "B".into()).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let prompts = fake.log().iter().filter(|s| s.as_str() == "prompt").count();
    let log_then = fake.log();
    fake.script().tree_gate = None;
    gate.notify_waiters();
    stopping.await.unwrap().unwrap();
    assert_eq!(
        prompts, 1,
        "B waited for A's Stop to finish with its subagents: {log_then:?}"
    );
    sending.await.unwrap().unwrap();
    let prompts = fake.log().iter().filter(|s| s.as_str() == "prompt").count();
    assert_eq!(prompts, 2, "then B went out");
}

// Composer: what a send does while OpenCode is busy with work of its own.

/// A message that starts a run is never sent into a period FTLL knows is open: OpenCode would
/// steer it into that work. One that steers joins only the period of the run it was sent for: not
/// work OpenCode started after that run ended, which the daemon hasn't heard of yet.
#[tokio::test]
async fn a_start_waits_for_an_open_period_and_a_steer_joins_only_its_own_run() {
    let mut fake = Fake::start(Script::default()).await;
    let (sink, mut events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    let stream = fake.next_stream().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    stream
        .send(event(
            "session.execution.started",
            json!({ "sessionID": "ses_1" }),
        ))
        .unwrap();
    let started = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an event arrives")
        .unwrap();
    assert!(
        matches!(started.kind, BackendEventKind::RunStarted),
        "{started:?}"
    );
    let own = started.run.expect("OpenCode's run is named");
    let session = SessionId("ses_1".into());
    let steer = |text: &str| Prompt {
        text: text.into(),
        files: Vec::new(),
        skills: Vec::new(),
        intent: Intent::Steer,
        replay: false,
    };

    let start = backend
        .send(&session, &run("run_user"), &message(), "start".into())
        .await;
    assert!(
        matches!(start, Err(BackendError::Busy)),
        "a start is busy: {start:?}"
    );
    let stale = backend
        .send(&session, &run("run_user"), &message(), steer("stale"))
        .await;
    assert!(
        matches!(stale, Err(BackendError::Busy)),
        "a steer for another run is busy: {stale:?}"
    );
    assert!(
        !fake.log().contains(&"prompt".into()),
        "neither went out: {:?}",
        fake.log()
    );

    let joined = backend.send(&session, &own, &message(), steer("join")).await;
    assert!(joined.is_ok(), "a steer for the run going joins it: {joined:?}");
    assert!(
        fake.log().contains(&"prompt".into()),
        "it went out: {:?}",
        fake.log()
    );
}

/// OpenCode answers 409 to a prompt only for an id it has seen (`PromptConflictError`): a replay
/// of one it took already. The send succeeds: the message is there, once.
#[tokio::test]
async fn a_prompt_whose_id_opencode_has_is_already_sent() {
    let mut fake = Fake::start(Script {
        conflict_prompts: true,
        ..Script::default()
    })
    .await;
    let (sink, _events) = crate::transcript_events();
    let backend = OpenCode::attach(fake.client(Deadlines::default()), sink)
        .await
        .unwrap();
    drop(fake.next_stream().await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let prompt = Prompt {
        text: "again".into(),
        files: Vec::new(),
        skills: Vec::new(),
        intent: Intent::Start,
        replay: true,
    };
    let sent = backend
        .send(
            &SessionId("ses_1".into()),
            &run("run_again"),
            &ftll_backend::MessageRef("msg_seen".into()),
            prompt,
        )
        .await;
    assert!(sent.is_ok(), "already sent, not refused: {sent:?}");
    assert!(
        fake.log().contains(&"prompt".into()),
        "it went out: {:?}",
        fake.log()
    );
}
