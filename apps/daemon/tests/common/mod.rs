//! A daemon on a scripted backend, and a line-protocol client to drive it.

#![allow(dead_code, reason = "each test file uses a different part")]

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{
    Backend, BackendEvent, BackendEventKind, Capabilities, EventSink, Result, SessionId, StartSession,
};
use ftll_daemon::Orchestrator;
use ftll_daemon::store::Store;
use ftll_protocol::{
    ApprovalDecision, ApprovalId, ClientMessage, Command, DaemonMessage, ItemStatus, PROTOCOL_VERSION, Reply,
    Request, RequestId, RpcError, RunId, RunOutcome, StreamItem, TurnItemBody, decode, encode,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Answers every message with "pong" in two deltas, unless the message says "hang" (it starts a
/// reply and waits for an interrupt) or "fail" (the send fails). Sessions for folders named
/// `slow*` take 300 ms to start.
pub struct Scripted {
    sink: EventSink,
    pub sent: Mutex<Vec<String>>,
    pub sessions_started: AtomicUsize,
    pub interrupts: AtomicUsize,
}

impl Scripted {
    fn emit(&self, session: &SessionId, run: &RunId, kind: BackendEventKind) {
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
        Capabilities::default()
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

    async fn send(&self, session: &SessionId, run: &RunId, text: String) -> Result<()> {
        self.sent.lock().unwrap().push(text.clone());
        if text.contains("fail") {
            return Err(ftll_backend::BackendError::Other(
                "the scripted backend refused it".into(),
            ));
        }
        let started = TurnItemBody::AssistantMessage {
            text: String::new(),
            streaming: true,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: "text".into(),
                status: ItemStatus::Running,
                body: started,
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
                    key: "text".into(),
                    text: delta.into(),
                },
            );
        }
        let done = TurnItemBody::AssistantMessage {
            text: "pong".into(),
            streaming: false,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: "text".into(),
                status: ItemStatus::Completed,
                body: done,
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
}

pub struct Daemon {
    pub addr: std::net::SocketAddr,
    pub backend: Arc<Scripted>,
    pub orchestrator: Arc<Orchestrator<Scripted>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Daemon {
    pub async fn start(data: &Path) -> Self {
        let store = Store::open(&data.join("ftlld.sqlite")).unwrap();
        let (sink, events) = tokio::sync::mpsc::unbounded_channel();
        let backend = Arc::new(Scripted {
            sink,
            sent: Mutex::default(),
            sessions_started: AtomicUsize::new(0),
            interrupts: AtomicUsize::new(0),
        });
        let orchestrator = Orchestrator::new(store, Some(backend.clone())).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let follow = tokio::spawn(orchestrator.clone().follow_backend(events));
        let serving = orchestrator.clone();
        let serve = tokio::spawn(async move {
            let _ = ftll_daemon::serve(listener, "test".into(), serving).await;
        });
        Self {
            addr,
            backend,
            orchestrator,
            tasks: vec![follow, serve],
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
