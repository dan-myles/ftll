//! Test helpers shared across FTLL's crates. Dev-only: nothing ships with it.
//!
//! - [`Scripted`]: a deterministic agent backend.
//! - [`Daemon`]: a satellite on that backend, in this process, on a loopback port.
//! - [`Client`]: a line-protocol client to drive a satellite.
//! - [`fleet`]: satellites as child `ftll` processes, each with its own data folder and port.

pub mod fleet;

pub use fleet::Fleet;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{
    Backend, BackendError, BackendEvent, BackendEventKind, Capabilities, EventSink, ForkPoint, Forked,
    MessageRef, Result, SessionId, StartSession,
};
use ftll_protocol::{
    ApprovalDecision, ApprovalId, ClientMessage, Command, DaemonMessage, ItemStatus, PROTOCOL_VERSION, Reply,
    Request, RequestId, RpcError, RunId, RunOutcome, StreamItem, TurnItemBody, decode, encode,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::Store;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Answers every message with "pong" in two deltas, unless the message says "hang" (it starts a
/// reply and waits for an interrupt) or "fail" (the send fails). Sessions for folders named
/// `slow*` take 300 ms to start. "say WORDS" answers with WORDS.
pub struct Scripted {
    sink: EventSink,
    pub sent: Mutex<Vec<String>>,
    /// The message id each run's prompt was sent under.
    pub prompts: Mutex<std::collections::HashMap<RunId, String>>,
    pub sessions_started: AtomicUsize,
    pub interrupts: AtomicUsize,
    // Sidebar & thread management
    pub deleted: Mutex<Vec<SessionId>>,
    pub forked: Mutex<Vec<(SessionId, ForkPoint)>>,
    pub titles: Mutex<Vec<(SessionId, String)>>,
    /// Deletes that remove the session and then fail, as a timed-out request does.
    pub delete_timeouts: AtomicUsize,
    /// When set, title generation waits here (after notifying `generating`) before answering.
    pub hold_titles: std::sync::atomic::AtomicBool,
    pub generating: tokio::sync::Notify,
    pub release_title: tokio::sync::Notify,
    /// What `capabilities` reports for titles and forks.
    pub abilities: std::sync::atomic::AtomicBool,
    /// Title writes that fail (after being recorded), and how long each write takes, in ms.
    pub title_failures: AtomicUsize,
    pub title_delay: std::sync::atomic::AtomicU64,
}

impl Scripted {
    /// An event about the session as a whole, not one run of it (a rename, say).
    pub fn emit_any(&self, session: &SessionId, kind: BackendEventKind) {
        let _ = self.sink.send(BackendEvent {
            session: session.clone(),
            run: None,
            kind,
        });
    }

    // Transcript
    /// A subagent card, its child's read under it, then the card closing. An `orphan` child
    /// reports first, before the card it belongs to exists, then again once it does.
    fn subagent(&self, session: &SessionId, run: &RunId, orphan: bool) {
        let card = |result: Option<&str>| TurnItemBody::Subagent {
            session: "ses_child".into(),
            agent: "explore".into(),
            description: "Summarize README.md".into(),
            prompt: "Summarize it.".into(),
            result: result.map(Into::into),
        };
        let item = |key: &str, status, body, parent: Option<&str>| BackendEventKind::Item {
            key: key.into(),
            status,
            body,
            parent: parent.map(Into::into),
        };
        let read = TurnItemBody::Tool {
            name: "read".into(),
            input: serde_json::json!({"path": "README.md"}),
            output: Some("# demo".into()),
            images: vec![],
            metadata: serde_json::Value::Null,
        };
        if orphan {
            let early = TurnItemBody::Tool {
                name: "read".into(),
                input: serde_json::json!({"path": "README.md"}),
                output: None,
                images: vec![],
                metadata: serde_json::Value::Null,
            };
            self.emit(
                session,
                run,
                item(
                    "ses_child/tool:read",
                    ItemStatus::Running,
                    early,
                    Some("tool:card"),
                ),
            );
        }
        self.emit(
            session,
            run,
            item("tool:card", ItemStatus::Running, card(None), None),
        );
        self.emit(
            session,
            run,
            item(
                "ses_child/tool:read",
                ItemStatus::Completed,
                read,
                Some("tool:card"),
            ),
        );
        self.emit(
            session,
            run,
            item("tool:card", ItemStatus::Completed, card(Some("A demo.")), None),
        );
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
    }

    /// A shell that streams some output, then is reported again with no output yet (a late
    /// update, as from a read-back), all at once, then the run ends.
    fn shell(&self, session: &SessionId, run: &RunId) {
        let command = || TurnItemBody::CommandExecution {
            command: "ls".into(),
            output: None,
            exit_code: None,
        };
        let item = || BackendEventKind::Item {
            key: "tool:sh".into(),
            status: ItemStatus::Running,
            body: command(),
            parent: None,
        };
        self.emit(session, run, item());
        self.emit(
            session,
            run,
            BackendEventKind::TextDelta {
                key: "tool:sh".into(),
                text: "README.md\n".into(),
            },
        );
        self.emit(session, run, item());
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
    }

    pub fn emit(&self, session: &SessionId, run: &RunId, kind: BackendEventKind) {
        let _ = self.sink.send(BackendEvent {
            session: session.clone(),
            run: Some(run.clone()),
            kind,
        });
    }
}

impl Backend for Scripted {
    fn id(&self) -> &'static str {
        "scripted"
    }

    fn capabilities(&self) -> Capabilities {
        let able = self.abilities.load(Ordering::SeqCst);
        Capabilities {
            generate_title: able,
            fork: able,
            ..Capabilities::default()
        }
    }

    async fn start_session(&self, request: StartSession) -> Result<SessionId> {
        let n = self.sessions_started.fetch_add(1, Ordering::SeqCst);
        let folder = Path::new(&request.directory)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if folder.starts_with("slow") {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        Ok(SessionId(format!("ses_{n}")))
    }

    async fn send(&self, session: &SessionId, run: &RunId, message: &MessageRef, text: String) -> Result<()> {
        self.sent.lock().unwrap().push(text.clone());
        self.prompts
            .lock()
            .unwrap()
            .insert(run.clone(), message.0.clone());
        // One key per reply, as a real backend's message ids are, so a thread's second reply
        // isn't taken for its first.
        let key = format!("text:{run}");
        if text.contains("fail") {
            return Err(ftll_backend::BackendError::Other(
                "the scripted backend refused it".into(),
            ));
        }
        // Transcript
        if text.contains("subagent") {
            self.subagent(session, run, text.contains("orphan"));
            return Ok(());
        }
        if text.contains("shell") {
            self.shell(session, run);
            return Ok(());
        }
        let started = TurnItemBody::AssistantMessage {
            text: String::new(),
            streaming: true,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: key.clone(),
                status: ItemStatus::Running,
                body: started,
                parent: None,
            },
        );
        if text.contains("hang") {
            return Ok(());
        }
        for delta in ["po", "ng"] {
            self.emit(
                session,
                run,
                BackendEventKind::TextDelta {
                    key: key.clone(),
                    text: delta.into(),
                },
            );
        }
        let reply = text.strip_prefix("say ").unwrap_or("pong");
        let done = TurnItemBody::AssistantMessage {
            text: reply.into(),
            streaming: false,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: key.clone(),
                status: ItemStatus::Completed,
                body: done,
                parent: None,
            },
        );
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
        Ok(())
    }

    async fn interrupt(&self, session: &SessionId, run: &RunId) -> Result<()> {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Interrupted {
                    reason: "user".into(),
                },
            },
        );
        Ok(())
    }

    async fn answer_approval(&self, _: &SessionId, _: &ApprovalId, _: ApprovalDecision) -> Result<()> {
        Ok(())
    }

    // Sidebar & thread management

    async fn delete_session(&self, session: &SessionId) -> Result<()> {
        let mut deleted = self.deleted.lock().unwrap();
        if deleted.contains(session) {
            return Ok(());
        }
        deleted.push(session.clone());
        let timeouts = self.delete_timeouts.load(Ordering::SeqCst);
        if timeouts > 0 {
            self.delete_timeouts.store(timeouts - 1, Ordering::SeqCst);
            return Err(BackendError::Other("the scripted delete timed out".into()));
        }
        Ok(())
    }

    async fn fork_session(&self, session: &SessionId, at: ForkPoint) -> Result<Forked> {
        let mut forked = self.forked.lock().unwrap();
        forked.push((session.clone(), at.clone()));
        let n = forked.len();
        Ok(Forked {
            session: SessionId(format!("{session}-fork{n}")),
            messages: at
                .keep
                .iter()
                .map(|id| (id.clone(), format!("{id}@fork{n}")))
                .collect(),
        })
    }

    async fn set_title(&self, session: &SessionId, title: &str) -> Result<()> {
        let delay = self.title_delay.load(Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        self.titles
            .lock()
            .unwrap()
            .push((session.clone(), title.to_owned()));
        let failures = self.title_failures.load(Ordering::SeqCst);
        if failures > 0 {
            self.title_failures.store(failures - 1, Ordering::SeqCst);
            return Err(BackendError::Other("the scripted title write failed".into()));
        }
        Ok(())
    }

    async fn generate_title(&self, _: &SessionId) -> Result<String> {
        if self.hold_titles.load(Ordering::SeqCst) {
            self.generating.notify_one();
            self.release_title.notified().await;
        }
        Ok("A generated title".into())
    }
}

pub struct Daemon {
    pub addr: std::net::SocketAddr,
    pub backend: Arc<Scripted>,
    pub orchestrator: Arc<Orchestrator<Scripted>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Daemon {
    pub async fn start(data: &Path) -> Self {
        Self::start_with(data, ftll_satellite::manage::Options::default()).await
    }

    pub async fn start_with(data: &Path, options: ftll_satellite::manage::Options) -> Self {
        let store = Store::open(&data.join(ftll_satellite::config::DATABASE)).unwrap();
        let (sink, events) = tokio::sync::mpsc::unbounded_channel();
        let backend = Arc::new(Scripted {
            sink,
            sent: Mutex::default(),
            prompts: Mutex::default(),
            sessions_started: AtomicUsize::new(0),
            interrupts: AtomicUsize::new(0),
            deleted: Mutex::default(),
            forked: Mutex::default(),
            titles: Mutex::default(),
            delete_timeouts: AtomicUsize::new(0),
            hold_titles: std::sync::atomic::AtomicBool::new(false),
            generating: tokio::sync::Notify::new(),
            release_title: tokio::sync::Notify::new(),
            abilities: std::sync::atomic::AtomicBool::new(true),
            title_failures: AtomicUsize::new(0),
            title_delay: std::sync::atomic::AtomicU64::new(0),
        });
        let orchestrator = Orchestrator::with_options(store, Some(backend.clone()), options).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let follow = tokio::spawn(orchestrator.clone().follow_backend(events));
        let titles = tokio::spawn(orchestrator.clone().keep_titles());
        let serving = orchestrator.clone();
        let serve = tokio::spawn(async move {
            let _ = ftll_satellite::serve(listener, "test".into(), serving).await;
        });
        Self {
            addr,
            backend,
            orchestrator,
            tasks: vec![follow, serve, titles],
        }
    }

    pub fn stop(self) {
        for task in self.tasks {
            task.abort();
        }
    }
}

pub struct Client {
    read: BufReader<OwnedReadHalf>,
    write: OwnedWriteHalf,
    /// Stream items that arrived while waiting for a reply.
    pub stream: VecDeque<(RequestId, StreamItem)>,
}

const WAIT: Duration = Duration::from_secs(10);

impl Client {
    /// Connects without saying hello.
    pub async fn raw(addr: std::net::SocketAddr) -> Self {
        Self::wrap(TcpStream::connect(addr).await.unwrap())
    }

    fn wrap(stream: TcpStream) -> Self {
        let (read, write) = stream.into_split();
        Self {
            read: BufReader::new(read),
            write,
            stream: VecDeque::new(),
        }
    }

    /// Says hello on a stream the test opened itself.
    pub async fn from_stream(stream: TcpStream) -> Self {
        let mut client = Self::wrap(stream);
        client.hello().await;
        client
    }

    /// Closes with a TCP reset instead of a clean shutdown.
    pub fn reset(self) {
        let stream = self.read.into_inner().reunite(self.write).unwrap();
        stream.set_zero_linger().unwrap();
        drop(stream);
    }

    pub async fn connect(addr: std::net::SocketAddr) -> Self {
        let mut client = Self::raw(addr).await;
        client.hello().await;
        client
    }

    async fn hello(&mut self) {
        self.send(ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            client: "test".into(),
        })
        .await;
        let welcome = self.receive().await;
        assert!(
            matches!(welcome, DaemonMessage::Welcome { .. }),
            "got {welcome:?}"
        );
    }

    pub async fn send(&mut self, message: ClientMessage) {
        self.write
            .write_all(encode(&message).unwrap().as_bytes())
            .await
            .unwrap();
    }

    pub async fn receive(&mut self) -> DaemonMessage {
        let mut line = String::new();
        let read = tokio::time::timeout(WAIT, self.read.read_line(&mut line)).await;
        assert!(
            read.expect("the daemon answers in time").unwrap() > 0,
            "the daemon hung up"
        );
        decode(&line).unwrap()
    }

    /// Unique across every client in the process, as request ids must be per daemon.
    pub fn id(&mut self) -> RequestId {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        RequestId(format!("req-{next}"))
    }

    pub async fn request_as(
        &mut self,
        id: RequestId,
        request: Request,
    ) -> std::result::Result<Reply, RpcError> {
        self.send(ClientMessage::Request {
            id: id.clone(),
            request,
        })
        .await;
        loop {
            match self.receive().await {
                DaemonMessage::Reply { id: got, reply } if got == id => return Ok(reply),
                DaemonMessage::Error { id: got, error } if got == id => return Err(error),
                DaemonMessage::Stream { subscription, item } => self.stream.push_back((subscription, item)),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    pub async fn request(&mut self, request: Request) -> std::result::Result<Reply, RpcError> {
        let id = self.id();
        self.request_as(id, request).await
    }

    pub async fn command(&mut self, command: Command) -> std::result::Result<Reply, RpcError> {
        self.request(Request::Command(command)).await
    }

    pub async fn next_item(&mut self) -> StreamItem {
        self.next_item_within(WAIT).await
    }

    /// The next stream item, waiting up to `limit`: a real model can take a while.
    pub async fn next_item_within(&mut self, limit: Duration) -> StreamItem {
        if let Some((_, item)) = self.stream.pop_front() {
            return item;
        }
        let mut line = String::new();
        let read = tokio::time::timeout(limit, self.read.read_line(&mut line)).await;
        assert!(
            read.expect("the daemon sends in time").unwrap() > 0,
            "the daemon hung up"
        );
        match decode(&line).unwrap() {
            DaemonMessage::Stream { item, .. } => item,
            other => panic!("expected a stream item, got {other:?}"),
        }
    }
}
