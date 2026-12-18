//! One link to one machine, kept up on a background thread.
//!
//! `ftll-link`'s [`Reconnect`] dials, backs off and redials. On every new link this resumes the
//! shell and every watched thread from the last [`Seq`] it delivered, and resends commands the
//! machine never answered with their original request ids, which the machine deduplicates.
//! Blobs move on lanes of the same link. Everything it learns goes to the `on_update` callback.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_link::reconnect::{Cursor, Reconnect, Session, Status, Stopped};
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Inbound, Incoming, Link, LinkConfig, LinkError, Payload, Stream};
use ftll_protocol::backup::Archive;
use ftll_protocol::lane::{BlobId, LaneKind, MAX_BLOB};
use ftll_protocol::link::{Role, Welcome};
use ftll_protocol::{
    ClientRequest, Command, Delivery, ErrorCode, LogId, Notification, Reply, Request, RequestId, RpcError,
    Seq, StreamItem, ThreadId,
};
use ftll_retry::Backoff;
// Files panel
use ftll_protocol::files::{GrepQuery, Scope};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot, watch};

use crate::local::LocalDaemon;
use crate::store::{Topic, Update};
use crate::terminal::{
    TerminalEvent, TerminalEvents, TerminalHandle, TerminalList, TerminalOp, TerminalSpec,
};

/// How long connecting and the link handshake may take before the attempt is dropped.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Waits between attempts: from 200 ms, doubling to 5 s, jittered.
const BACKOFF: Backoff = Backoff {
    first: Duration::from_millis(200),
    max: Duration::from_secs(5),
};
/// How long a command waits for its reply on one link. Then it goes again with the same request
/// id, which the machine joins to the first attempt, so a slow command is never reported failed.
const COMMAND_WAIT: Duration = Duration::from_secs(60);
/// How long a subscribe, unsubscribe or blob request waits for its reply.
const REQUEST_WAIT: Duration = Duration::from_secs(30);
/// The largest frame this side reads: a long thread's snapshot can be big.
const MAX_FRAME: u32 = 256 * 1024 * 1024;
/// How long to wait before trying again after the machine refused the link (another version).
const REFUSED_WAIT: Duration = Duration::from_secs(5);

/// What the UI asks of a connection. [`Client`] is the real one; tests record calls instead.
pub trait Outbox: Send + Sync {
    /// Sends `command` and returns the id its reply will carry.
    fn send(&self, command: Command) -> RequestId;
    // Commander
    /// Sends `command` again under `id`, the request id of an earlier attempt, with `delivery`:
    /// [`Delivery::WhenOnline`] asks the commander to keep it until its machine is back. The same
    /// id makes it run once even if the earlier attempt ran after all. An outbox that can't do
    /// that (a test's recorder) sends it as [`Outbox::send`] does.
    fn resend(&self, id: RequestId, command: Command, delivery: Delivery) {
        let _ = (id, delivery);
        self.send(command);
    }
    /// Interrupt the current dial, backoff or stalled subscription. A test outbox
    /// without a connection cannot retry.
    fn reconnect(&self) -> bool {
        false
    }
    /// Stop dialing until a retry, keeping the pairing. Once a link has
    /// come up, a late Cancel must leave that session alone.
    fn pause_connecting(&self) -> bool {
        false
    }
    /// How long the current backoff has left. A dial in progress has no deadline here.
    fn retry_in(&self) -> Option<Duration> {
        None
    }
    /// Follow a thread's transcript until [`Outbox::unwatch`].
    fn watch(&self, thread: ThreadId);
    fn unwatch(&self, thread: ThreadId);
    // git
    /// Fetches a blob (a large diff) on a lane. `None` where this outbox can't.
    fn get_blob(&self, blob: BlobId) -> Option<BlobResult<Vec<u8>>> {
        let _ = blob;
        None
    }
    /// Save a private backup at the destination chosen in the app's save panel.
    fn save_backup(&self, _archive: Archive, _destination: PathBuf) -> Option<BlobResult<()>> {
        None
    }
    // terminal
    /// Attaches to a terminal, starting it when `spec.open` says so. `None` where this outbox
    /// can't.
    fn terminal(&self, spec: TerminalSpec) -> Option<(TerminalHandle, TerminalEvents)> {
        let _ = spec;
        None
    }
    // Build hosts and device mirrors (F1)
    /// Watches leased device `lease`'s screen. `None` where this outbox can't.
    fn screen(&self, lease: String) -> Option<(crate::screen::ScreenHandle, crate::screen::ScreenEvents)> {
        let _ = lease;
        None
    }
    // Baku (B1)
    /// Watches `thread`'s 3D scene. `None` where this outbox can't.
    fn stage(&self, thread: ThreadId) -> Option<(crate::stage::StageHandle, crate::stage::StageEvents)> {
        let _ = thread;
        None
    }
    /// The thread's terminals on the machine. `None` where this outbox can't.
    fn terminals(&self, thread: ThreadId) -> Option<TerminalList> {
        let _ = thread;
        None
    }
    // Files panel
    /// Starts a content search; its batches arrive as [`Update::Stream`]s on
    /// [`Topic::Grep`] with the returned id, the last with `done`. A search the link drops is
    /// not started again: it fails with [`ErrorCode::Unreachable`]. `None` where this outbox
    /// can't.
    fn grep(&self, scope: Scope, query: GrepQuery) -> Option<RequestId> {
        let _ = (scope, query);
        None
    }
    /// Stops a content search; nothing more arrives for it.
    fn stop_grep(&self, id: RequestId) {
        let _ = id;
    }
    // Board
    /// Follows one Board page (`None`: none) until the next call. Its pages arrive as
    /// [`Update::Stream`]s on [`Topic::Board`]; a new view replaces the old, and a link that
    /// drops starts it again on the next.
    fn watch_board(&self, view: Option<ftll_protocol::hub::board::BoardView>) {
        let _ = view;
    }
    // The fleet map (V2)
    /// Follows the commander's link traffic while `on`. Samples arrive as [`Update::Stream`]s on
    /// [`Topic::Flows`]; a link that drops starts it again on the next.
    fn watch_flows(&self, on: bool) {
        let _ = on;
    }
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub addr: SocketAddr,
    /// Start `ftll up` here when nothing answers at `addr`.
    pub launch: Option<LocalDaemon>,
    /// Shown in the machine's logs.
    pub name: String,
    /// Bounds connecting and the handshake; see [`HANDSHAKE_TIMEOUT`].
    pub handshake_timeout: Duration,
    // Trust
    /// `Hello.auth`. With `launch` set (this machine's FTLL), the commander's local token is read
    /// from its data folder ([`crate::local::local_auth`]) on the connection's thread before each
    /// round of dialing, so a commander started after the app is still reached; this is the
    /// fallback when there is none.
    pub auth: Option<String>,
    // Fleet UI
    /// A commander on another machine, dialed pinned to its key or certificate instead of `addr`.
    pub remote: Option<crate::remote::Remote>,
}

impl ClientConfig {
    // Fleet UI
    /// Connects to `remote` instead: no local launch, its token as the credential.
    pub fn remote(&mut self, remote: crate::remote::Remote) {
        self.launch = None;
        self.auth = Some(remote.auth());
        self.remote = Some(remote);
    }
}

/// The outcome of a blob request: the bytes or the blob's id, or why not.
pub type BlobResult<T> = oneshot::Receiver<Result<T, RpcError>>;

enum Op {
    Command(RequestId, Command, Delivery),
    Watch(ThreadId),
    Unwatch(ThreadId),
    SaveBackup(Archive, PathBuf, oneshot::Sender<Result<(), RpcError>>),
    BlobGet(BlobId, oneshot::Sender<Result<Vec<u8>, RpcError>>),
    BlobPut(Vec<u8>, oneshot::Sender<Result<BlobId, RpcError>>),
    // terminal
    Terminal(
        TerminalSpec,
        mpsc::Sender<TerminalEvent>,
        mpsc::UnboundedReceiver<TerminalOp>,
    ),
    TerminalList(
        ThreadId,
        oneshot::Sender<Result<Vec<ftll_protocol::terminal::TerminalInfo>, RpcError>>,
    ),
    // Files panel
    Grep(RequestId, Scope, GrepQuery),
    StopGrep(RequestId),
    // Board
    Board(Option<ftll_protocol::hub::board::BoardView>),
    // The fleet map (V2)
    Flows(bool),
    // Build hosts and device mirrors (F1)
    Screen(
        String,
        mpsc::Sender<crate::screen::ScreenEvent>,
        mpsc::UnboundedReceiver<ftll_protocol::fleet::Input>,
    ),
    // Baku (B1)
    Stage(
        ThreadId,
        mpsc::Sender<crate::stage::StageEvent>,
        mpsc::UnboundedReceiver<ftll_protocol::scene::Up>,
    ),
}

/// Cancel and the first successful handshake race across two threads.
/// Whichever takes the lock first decides whether the link can come up.
#[derive(Clone, Copy, PartialEq)]
enum FirstDial {
    Trying,
    Paused,
    Finished,
}

struct Dial {
    first: FirstDial,
    retry_at: Option<Instant>,
}

/// A handle to a running connection. Dropping every handle closes it.
#[derive(Clone)]
pub struct Client {
    dial: Arc<Mutex<Dial>>,
    retry: mpsc::Sender<()>,
    ops: mpsc::UnboundedSender<Op>,
    /// Dropped with the last handle, which stops the connection wherever it is.
    _alive: Arc<oneshot::Sender<()>>,
}

pub fn new_request_id() -> RequestId {
    RequestId(format!("req_{}", uuid::Uuid::new_v4().simple()))
}

impl Client {
    /// Connects on a background thread and reports through `on_update` from that thread.
    pub fn start(config: ClientConfig, on_update: impl Fn(Update) + Send + 'static) -> std::io::Result<Self> {
        let (ops, rx) = mpsc::unbounded_channel();
        let dial = Arc::new(Mutex::new(Dial {
            first: FirstDial::Trying,
            retry_at: None,
        }));
        let worker = dial.clone();
        let (retry, retries) = mpsc::channel(1);
        let (alive, stop) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let sink: Sink = Arc::new(Mutex::new(Box::new(on_update)));
        std::thread::Builder::new()
            .name("ftll-client".into())
            // A task, not the `block_on` future itself: the link's reader wakes it for every
            // frame, and waking a task is a queue push where waking `block_on` is a driver unpark.
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = tokio::spawn(run(config, rx, stop, retries, worker, sink)).await;
                })
            })?;
        Ok(Self {
            ops,
            dial,
            retry,
            _alive: Arc::new(alive),
        })
    }

    /// Wake the dialer. Requests can share a wake because it always reads
    /// the latest intent, even when Retry follows Cancel immediately.
    fn wake_dialer(&self) -> bool {
        match self.retry.try_send(()) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(())) => true,
            Err(mpsc::error::TrySendError::Closed(())) => false,
        }
    }

    /// Fetches a blob over a lane of this connection, waiting for a link if there is none.
    pub fn get_blob(&self, blob: BlobId) -> BlobResult<Vec<u8>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.ops.send(Op::BlobGet(blob, tx));
        rx
    }

    /// Stores `bytes` as a blob on the machine and returns its id.
    pub fn put_blob(&self, bytes: Vec<u8>) -> BlobResult<BlobId> {
        let (tx, rx) = oneshot::channel();
        let _ = self.ops.send(Op::BlobPut(bytes, tx));
        rx
    }

    // terminal
    /// Attaches to a terminal on the machine (see [`crate::terminal`]); its events arrive on the
    /// returned receiver. Dropping the handle detaches.
    pub fn terminal(&self, spec: TerminalSpec) -> (TerminalHandle, TerminalEvents) {
        let (handle, ops) = TerminalHandle::channel();
        let (events, rx) = mpsc::channel(crate::terminal::EVENTS);
        let _ = self.ops.send(Op::Terminal(spec, events, ops));
        (handle, rx)
    }

    /// The thread's terminals, once a link is up.
    pub fn terminals(&self, thread: ThreadId) -> TerminalList {
        let (tx, rx) = oneshot::channel();
        let _ = self.ops.send(Op::TerminalList(thread, tx));
        rx
    }
}

impl Outbox for Client {
    fn retry_in(&self) -> Option<Duration> {
        self.dial
            .lock()
            .expect("dial lock")
            .retry_at?
            .checked_duration_since(Instant::now())
    }

    fn reconnect(&self) -> bool {
        let mut dial = self.dial.lock().expect("dial lock");
        if dial.first == FirstDial::Paused {
            dial.first = FirstDial::Trying;
        }
        dial.retry_at = None;
        self.wake_dialer()
    }

    fn pause_connecting(&self) -> bool {
        let mut dial = self.dial.lock().expect("dial lock");
        if dial.first == FirstDial::Finished {
            return false;
        }
        dial.first = FirstDial::Paused;
        dial.retry_at = None;
        self.wake_dialer()
    }

    // Files panel
    fn grep(&self, scope: Scope, query: GrepQuery) -> Option<RequestId> {
        let id = new_request_id();
        let _ = self.ops.send(Op::Grep(id.clone(), scope, query));
        Some(id)
    }

    fn stop_grep(&self, id: RequestId) {
        let _ = self.ops.send(Op::StopGrep(id));
    }

    // Board
    fn watch_board(&self, view: Option<ftll_protocol::hub::board::BoardView>) {
        let _ = self.ops.send(Op::Board(view));
    }

    // The fleet map (V2)
    fn watch_flows(&self, on: bool) {
        let _ = self.ops.send(Op::Flows(on));
    }

    fn send(&self, command: Command) -> RequestId {
        let id = new_request_id();
        let _ = self.ops.send(Op::Command(id.clone(), command, Delivery::Now));
        id
    }

    fn resend(&self, id: RequestId, command: Command, delivery: Delivery) {
        let _ = self.ops.send(Op::Command(id, command, delivery));
    }

    fn watch(&self, thread: ThreadId) {
        let _ = self.ops.send(Op::Watch(thread));
    }

    fn unwatch(&self, thread: ThreadId) {
        let _ = self.ops.send(Op::Unwatch(thread));
    }

    fn get_blob(&self, blob: BlobId) -> Option<BlobResult<Vec<u8>>> {
        Some(Client::get_blob(self, blob))
    }

    fn save_backup(&self, archive: Archive, destination: PathBuf) -> Option<BlobResult<()>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.ops.send(Op::SaveBackup(archive, destination, tx));
        Some(rx)
    }

    fn terminal(&self, spec: TerminalSpec) -> Option<(TerminalHandle, TerminalEvents)> {
        Some(Client::terminal(self, spec))
    }

    fn terminals(&self, thread: ThreadId) -> Option<TerminalList> {
        Some(Client::terminals(self, thread))
    }

    // Build hosts and device mirrors (F1)
    fn screen(&self, lease: String) -> Option<(crate::screen::ScreenHandle, crate::screen::ScreenEvents)> {
        let (handle, ops) = crate::screen::ScreenHandle::channel();
        let (events, rx) = mpsc::channel(crate::screen::EVENTS);
        let _ = self.ops.send(Op::Screen(lease, events, ops));
        Some((handle, rx))
    }
    // Baku (B1)
    fn stage(&self, thread: ThreadId) -> Option<(crate::stage::StageHandle, crate::stage::StageEvents)> {
        let (handle, ops) = crate::stage::StageHandle::channel();
        let (events, rx) = mpsc::channel(crate::stage::EVENTS);
        let _ = self.ops.send(Op::Stage(thread, events, ops));
        Some((handle, rx))
    }
}

type Sink = Arc<Mutex<Box<dyn Fn(Update) + Send>>>;

fn emit(sink: &Sink, update: Update) {
    (sink.lock().expect("update sink lock"))(update);
}

async fn run(
    config: ClientConfig,
    ops: mpsc::UnboundedReceiver<Op>,
    mut stop: oneshot::Receiver<()>,
    mut retries: mpsc::Receiver<()>,
    dial: Arc<Mutex<Dial>>,
    sink: Sink,
) {
    let launched = Arc::new(AtomicBool::new(false));
    let dialer = MachineDialer {
        tcp: TcpDialer::new(config.addr.to_string()),
        launch: config.launch.clone(),
        launched: launched.clone(),
        // Fleet UI
        remote: config.remote.as_ref().map(crate::remote::Remote::dialer),
    };
    let target = dialer.describe();
    let mut link = LinkConfig::new(Role::Client, config.name.clone());
    link.handshake_timeout = config.handshake_timeout;
    link.max_frame = MAX_FRAME;
    link.auth = config.auth.clone();
    link.software = Some(format!("ftll-client {}", ftll_link::build::version()));
    let (done_tx, done) = mpsc::unbounded_channel();
    let mut session = Connection {
        downloads: crate::app_update::downloads(),
        paired: config.remote.is_some(),
        dial,
        ops,
        sink: sink.clone(),
        launched,
        state: State::default(),
        generation: 0,
        live: Live::default(),
        done_tx,
        done,
        next_blob: 0,
        links: watch::Sender::new(None),
        link_info: None,
    };
    let cursor = Cursor::<()>::new();
    loop {
        while session.dial.lock().expect("dial lock").first == FirstDial::Paused {
            // The last Client drops the sender even while paused.
            if retries.recv().await.is_none() {
                return;
            }
        }
        if config.launch.is_some() {
            link.auth = crate::local::local_auth().or_else(|| config.auth.clone());
        }
        let reconnect = Reconnect::new(dialer.clone(), link.clone()).backoff(BACKOFF);
        let report = report(reconnect.status(), session.dial.clone(), sink.clone());
        tokio::pin!(report);
        // Let Reconnect close a live link before redialling. Keep the session,
        // including the cursors and the ids of every unanswered command.
        let mut retry = false;
        let shutdown = async {
            tokio::select! {
                _ = &mut stop => {},
                request = retries.recv() => retry = request.is_some(),
            }
        };
        let stopped = tokio::select! {
            biased;
            _ = &mut report => unreachable!("reporting never ends"),
            stopped = reconnect.run(&mut session, &cursor, shutdown) => stopped,
        };
        match stopped {
            Stopped::Shutdown if retry => {
                session.links.send_replace(None);
                continue;
            }
            Stopped::Shutdown => return,
            Stopped::Refused(refusal) => {
                use crate::app_update::Skew;
                let (reason, update) = match Skew::from_refusal(&refusal) {
                    Some(Skew::App(version)) => (
                        format!("Your construct runs FTLL {version}. Update this app to reconnect."),
                        Update::AppUpgrade(Some(version)),
                    ),
                    Some(Skew::Construct(version)) => (
                        format!("Your construct runs FTLL {version}. Update it on its host to reconnect."),
                        Update::ConstructUpgrade(version),
                    ),
                    None => (
                        refused_reason(&target.to_string(), &refusal),
                        Update::AppUpgrade(None),
                    ),
                };
                {
                    let mut dial = session.dial.lock().expect("dial lock");
                    if dial.first != FirstDial::Paused {
                        dial.retry_at = Some(Instant::now() + REFUSED_WAIT);
                    }
                }
                emit(&sink, Update::Disconnected { reason });
                emit(&sink, update);
                tokio::select! {
                    _ = &mut stop => return,
                    _ = tokio::time::sleep(REFUSED_WAIT) => {}
                    _ = retries.recv() => {}
                }
            }
        }
    }
}

/// Why the machine refused the link, as the app says it. Another version is what an update
/// leaves behind (the app is new, the service that started before it is not), so it says what
/// to do rather than echo the handshake's "this side speaks protocol 41, the dialer 39".
fn refused_reason(target: &str, refusal: &ftll_protocol::link::Refusal) -> String {
    match refusal.code {
        ftll_protocol::link::RefusalCode::Version => format!(
            "{target} runs another version of FTLL than this app, which speaks protocol {}. \
             Restart it so both match: `ftll service install` restarts the service with this \
             app's ftll, or quit it and the app starts its own.",
            ftll_protocol::PROTOCOL_VERSION
        ),
        _ => format!("{target} refused this app: {}", refusal.reason),
    }
}

/// Turns the reconnect loop's status into [`Update`]s. Never returns.
async fn report(mut status: watch::Receiver<Status>, dial: Arc<Mutex<Dial>>, sink: Sink) {
    loop {
        let current = status.borrow_and_update().clone();
        {
            let mut dial = dial.lock().expect("dial lock");
            dial.retry_at = match &current {
                Status::Retrying { delay, .. } if dial.first != FirstDial::Paused => {
                    Some(Instant::now() + *delay)
                }
                _ => None,
            };
        }
        match current {
            Status::Connecting { .. } => emit(&sink, Update::Connecting),
            Status::Retrying { reason, .. } => {
                let reason = reason.strip_prefix("link closed: ").unwrap_or(&reason).to_owned();
                emit(&sink, Update::Disconnected { reason });
            }
            Status::Up { .. } | Status::Stopped => {}
        }
        if status.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

/// Dials the machine, starting `ftll up` the first time nothing answers.
#[derive(Clone)]
struct MachineDialer {
    tcp: TcpDialer,
    launch: Option<LocalDaemon>,
    /// Set once `ftll up` was started; cleared when a link comes up, so losing a machine that
    /// worked may start a fresh one.
    launched: Arc<AtomicBool>,
    // Fleet UI
    /// Dials a paired commander on another machine instead.
    remote: Option<crate::remote::RemoteDialer>,
}

impl Dialer for MachineDialer {
    async fn dial(&self) -> std::io::Result<Stream> {
        // Fleet UI
        if let Some(remote) = &self.remote {
            return remote.dial().await;
        }
        match self.tcp.dial().await {
            Ok(stream) => Ok(stream),
            Err(error) => match &self.launch {
                Some(local) if !self.launched.swap(true, Ordering::SeqCst) => {
                    let local = local.clone();
                    match tokio::task::spawn_blocking(move || local.spawn())
                        .await
                        .map_err(std::io::Error::other)?
                    {
                        Ok(true) => Err(std::io::Error::other("starting ftll up")),
                        Ok(false) => {
                            self.launched.store(false, Ordering::SeqCst);
                            Err(error)
                        }
                        Err(error) => Err(std::io::Error::other(format!("could not start ftll up: {error}"))),
                    }
                }
                _ => Err(error),
            },
        }
    }

    fn describe(&self) -> String {
        match &self.remote {
            Some(remote) => remote.describe(),
            None => format!("FTLL at {}", self.tcp.describe()),
        }
    }
}

/// What survives a reconnect.
#[derive(Default)]
struct State {
    log: Option<LogId>,
    shell: Option<Seq>,
    watched: HashMap<ThreadId, Option<Seq>>,
    // Thread transfer (H9)
    /// The log each watched thread's cursor belongs to, as its snapshot named it: a thread can move
    /// to another machine's log while this app is away.
    thread_logs: HashMap<ThreadId, LogId>,
    /// Commands sent but not answered, in send order.
    pending: Vec<(RequestId, Command, Delivery)>,
    /// Blob transfers not finished, by key.
    blobs: HashMap<u64, Blob>,
    // Board
    /// The Board page followed, started again on each link.
    board: Option<ftll_protocol::hub::board::BoardView>,
    // The fleet map (V2)
    /// Whether the map watches the commander's links, started again on each link.
    flows: bool,
}

enum Blob {
    Get {
        blob: BlobId,
        done: oneshot::Sender<Result<Vec<u8>, RpcError>>,
    },
    Put {
        bytes: Arc<Vec<u8>>,
        /// Known once hashed, off this thread.
        blob: Option<BlobId>,
        done: oneshot::Sender<Result<BlobId, RpcError>>,
    },
}

/// What one link holds.
#[derive(Default)]
struct Live {
    link: Option<Link>,
    subscriptions: HashMap<RequestId, Topic>,
    by_thread: HashMap<ThreadId, RequestId>,
    // Board
    /// The subscription following the Board page, on this link.
    board: Option<RequestId>,
    // The fleet map (V2)
    /// The subscription following the commander's links, on this link.
    flows: Option<RequestId>,
    /// Whether this link's other side is a commander.
    commander: bool,
    // The generative canvas (G1)
    /// The canvas revision this link has passed on, so a patch that doesn't follow it resyncs.
    canvas: Option<u64>,
}

/// The end of something started on a link, reported back to the connection's loop.
enum Done {
    Command {
        generation: u64,
        id: RequestId,
        outcome: Result<Payload, LinkError>,
    },
    Subscribe {
        generation: u64,
        id: RequestId,
        outcome: Result<Payload, LinkError>,
    },
    Blob {
        generation: u64,
        key: u64,
        outcome: Result<BlobDone, LinkError>,
    },
    Hashed {
        key: u64,
        blob: BlobId,
    },
}

enum BlobDone {
    Got(Vec<u8>),
    Stored(BlobId),
}

struct Connection {
    downloads: crate::app_update::Downloads,
    paired: bool,
    dial: Arc<Mutex<Dial>>,
    ops: mpsc::UnboundedReceiver<Op>,
    sink: Sink,
    launched: Arc<AtomicBool>,
    state: State,
    /// Counts links, so results from an old one are told apart.
    generation: u64,
    live: Live,
    done_tx: mpsc::UnboundedSender<Done>,
    done: mpsc::UnboundedReceiver<Done>,
    next_blob: u64,
    // terminal
    /// The live link, for terminal drivers, which outlive links.
    links: watch::Sender<Option<Link>>,
    // Connection lamp (O2)
    /// What the app was last told about the link.
    link_info: Option<crate::store::LinkInfo>,
}

fn request(id: RequestId, request: Request) -> Payload {
    Payload::json(&ClientRequest::new(id, request)).expect("requests encode")
}

fn rpc_error(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        other => RpcError::new(ErrorCode::Internal, other.to_string()),
    }
}

impl Session for Connection {
    type Cursor = ();

    async fn resume(&mut self, link: &Link, welcome: &Welcome, _: Option<()>) -> Result<(), LinkError> {
        let (Some(machine), Some(log)) = (welcome.machine.clone(), welcome.log.clone()) else {
            return Err(LinkError::closed("the other side serves no event log"));
        };
        if self.generation == 0 {
            let mut dial = self.dial.lock().expect("dial lock");
            if dial.first == FirstDial::Paused {
                return Err(LinkError::closed("connection cancelled"));
            }
            dial.first = FirstDial::Finished;
        }
        if self.state.log.as_ref() != Some(&log) {
            // Another log (wiped data, another machine): cursors from the old one mean nothing.
            self.state.shell = None;
            self.state.watched.values_mut().for_each(|seq| *seq = None);
            // Thread transfer (H9)
            self.state.thread_logs.clear();
            self.state.log = Some(log.clone());
        }
        self.launched.store(false, Ordering::SeqCst);
        self.generation += 1;
        // Files panel: a search the last link carried is gone with it.
        self.drop_greps();
        self.live = Live {
            link: Some(link.clone()),
            ..Live::default()
        };
        emit(&self.sink, Update::Connected { machine, log });
        // Connection lamp (O2): who answered, on what build, and how.
        self.link_info = Some(link_info(link, welcome));
        emit(
            &self.sink,
            Update::Link(self.link_info.clone().expect("just set")),
        );
        // terminal: drivers attach again on the new link.
        self.links.send_replace(Some(link.clone()));

        self.subscribe(Topic::Shell, self.state.shell)?;
        // Fleet UI: only a commander has a fleet; each link starts it over with a whole snapshot.
        if welcome.role == Role::Commander {
            self.subscribe(Topic::Fleet, None)?;
            // Hub core: likewise every project hub.
            self.subscribe(Topic::Hub, None)?;
            // Automations: and every automation.
            self.subscribe(Topic::Automations, None)?;
            // Outbox and the decision queue: and the queue.
            self.subscribe(Topic::Queue, None)?;
            // Board: and the page the app watches.
            self.live.commander = true;
            self.subscribe(Topic::Board, None)?;
            // The fleet map (V2): and its links' traffic, while the map is watched.
            self.subscribe(Topic::Flows, None)?;
            // The generative canvas (G1): the Construct's, a snapshot on every link.
            self.subscribe(Topic::Canvas, None)?;
        }
        let watched: Vec<_> = self
            .state
            .watched
            .iter()
            .map(|(thread, after)| (thread.clone(), *after))
            .collect();
        for (thread, after) in watched {
            self.subscribe(Topic::Thread(thread), after)?;
        }
        for (id, command, delivery) in self.state.pending.clone() {
            self.issue(id, command, delivery)?;
        }
        let keys: Vec<u64> = self.state.blobs.keys().copied().collect();
        for key in keys {
            self.transfer(key);
        }
        Ok(())
    }

    async fn serve(&mut self, link: Link, incoming: Incoming) {
        self.serve_link(&link, incoming).await;
        // terminal: no link until the next resume.
        self.links.send_replace(None);
    }
}

impl Connection {
    fn stage_app(&self, request: ftll_link::IncomingRequest) {
        use ftll_protocol::update::{Progress, StageApp};
        let Ok(offer) = request.decode::<StageApp>() else {
            let _ = request.fail(RpcError::new(ErrorCode::Unsupported, "Unknown app request."));
            return;
        };
        let version = self
            .link_info
            .as_ref()
            .and_then(|info| info.software.as_deref())
            .and_then(ftll_release::version_of);
        if !self.paired
            || !self.live.commander
            || offer.attempt == 0
            || version.as_ref().is_none_or(|v| v.to_string() != offer.version)
        {
            let _ = request.fail(RpcError::new(
                ErrorCode::Forbidden,
                "Only the connected Construct can offer its own release.",
            ));
            return;
        }
        let downloads = self.downloads.clone();
        let sink = self.sink.clone();
        tokio::spawn(async move {
            if request.is_cancelled() {
                return;
            }
            let progress = match tokio::task::spawn_blocking(crate::app_update::bundle).await {
                Ok(Some(at)) => {
                    crate::app_update::offer(&downloads, &offer, &ftll_release::Source::github(), &at).await
                }
                Ok(None) | Err(_) => Progress::Failed {
                    reason: "Only the installed Mac app can update itself.".into(),
                },
            };
            if request.is_cancelled() {
                return;
            }
            if matches!(progress, Progress::AwaitingConsent) {
                emit(&sink, Update::AppUpgrade(Some(offer.version)));
            }
            let _ = request.reply(&progress);
        });
    }

    async fn serve_link(&mut self, link: &Link, mut incoming: Incoming) {
        // Connection lamp (O2): the route and round trip, looked at every few seconds and said
        // when they change enough to show.
        let mut look = tokio::time::interval(LINK_LOOK);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = look.tick() => self.look_at_link(link),
                op = self.ops.recv() => match op {
                    // Every handle is gone; the reconnect loop sees the shutdown next.
                    None => return,
                    Some(op) => self.apply(op),
                },
                inbound = incoming.next() => match inbound {
                    None => return,
                    Some(Inbound::Notify(payload)) => self.notified(payload),
                    Some(Inbound::Request(request)) => self.stage_app(request),
                },
                Some(done) = self.done.recv() => self.finished(done),
            }
            if link.is_closed() {
                return;
            }
        }
    }
}

/// How often the link's route and round trip are looked at.
const LINK_LOOK: Duration = Duration::from_secs(5);

/// The route a link reports, as the protocol names it, when its transport knows one (iroh). A
/// loopback or pinned TLS link knows none; the app knows from its pairing whether that is this
/// Mac's own commander.
fn route_of(link: &Link) -> Option<ftll_protocol::machine::Route> {
    use ftll_protocol::machine::Route;
    link.route().map(|route| match route {
        ftll_link::Route::Lan => Route::Lan,
        ftll_link::Route::Direct => Route::Direct,
        ftll_link::Route::Relayed => Route::Relayed,
    })
}

fn link_info(link: &Link, welcome: &Welcome) -> crate::store::LinkInfo {
    crate::store::LinkInfo {
        name: welcome.name.clone(),
        software: welcome.software.clone(),
        route: route_of(link),
        rtt_ms: link
            .rtt()
            .map(|rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX)),
    }
}

impl Connection {
    /// Says the link's route and round trip again when the route changed, or the round trip moved
    /// by a quarter and at least 2 ms: small jitter isn't news.
    fn look_at_link(&mut self, link: &Link) {
        let Some(last) = &self.link_info else { return };
        let route = route_of(link);
        let rtt_ms = link
            .rtt()
            .map(|rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX));
        let moved = match (last.rtt_ms, rtt_ms) {
            (Some(was), Some(now)) => was.abs_diff(now) >= 2 && was.abs_diff(now) * 4 >= was,
            (was, now) => was != now,
        };
        if route != last.route || moved {
            let next = crate::store::LinkInfo {
                route,
                rtt_ms,
                ..last.clone()
            };
            self.link_info = Some(next.clone());
            emit(&self.sink, Update::Link(next));
        }
    }

    // Files panel
    /// Starts content search `id` on the live link, or fails it at once with none.
    fn start_grep(&mut self, id: RequestId, scope: Scope, query: GrepQuery) -> Result<(), LinkError> {
        let Some(link) = self.link().cloned() else {
            emit(
                &self.sink,
                Update::Failed {
                    request: id,
                    command: None,
                    error: RpcError::new(
                        ErrorCode::Unreachable,
                        "Not connected; search again once FTLL is back.",
                    ),
                },
            );
            return Ok(());
        };
        self.live
            .subscriptions
            .insert(id.clone(), Topic::Grep(id.clone()));
        let body = Request::SubscribeGrep { scope, query };
        let reply = link.start_request(request(id.clone(), body), REQUEST_WAIT)?;
        let (done, generation) = (self.done_tx.clone(), self.generation);
        tokio::spawn(async move {
            let outcome = reply.reply().await;
            let _ = done.send(Done::Subscribe {
                generation,
                id,
                outcome,
            });
        });
        Ok(())
    }

    /// Fails every search the live link carried: they don't start again on the next.
    fn drop_greps(&mut self) {
        let greps: Vec<RequestId> = self
            .live
            .subscriptions
            .iter()
            .filter(|(_, topic)| matches!(topic, Topic::Grep(_)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in greps {
            self.live.subscriptions.remove(&id);
            emit(
                &self.sink,
                Update::Failed {
                    request: id,
                    command: None,
                    error: RpcError::new(
                        ErrorCode::Unreachable,
                        "The link dropped during this search; search again.",
                    ),
                },
            );
        }
    }

    fn link(&self) -> Option<&Link> {
        self.live.link.as_ref().filter(|link| !link.is_closed())
    }

    // The generative canvas (G1)
    /// Ends `subscription` and follows the canvas again from the revision held.
    fn resync_canvas(&mut self, subscription: RequestId) {
        tracing::info!(held = ?self.live.canvas, "a canvas patch didn't follow; following again from the revision held");
        self.live.subscriptions.remove(&subscription);
        if let Some(link) = self.link() {
            let body = Request::Unsubscribe { subscription };
            if let Ok(reply) = link.start_request(request(new_request_id(), body), REQUEST_WAIT) {
                tokio::spawn(reply.reply());
            }
        }
        let _ = self.subscribe(Topic::Canvas, None);
    }

    /// Starts a subscription on the live link. `Err` only when the link is gone.
    fn subscribe(&mut self, topic: Topic, after: Option<Seq>) -> Result<(), LinkError> {
        let Some(link) = self.link().cloned() else {
            return Ok(());
        };
        let id = new_request_id();
        let body = match &topic {
            Topic::Shell => Request::SubscribeShell { after },
            // Fleet UI
            Topic::Fleet => Request::SubscribeFleet,
            // Hub core
            Topic::Hub => Request::SubscribeHub,
            // Automations
            Topic::Automations => Request::SubscribeAutomations,
            // Outbox and the decision queue
            Topic::Queue => Request::SubscribeQueue,
            // The generative canvas (G1)
            Topic::Canvas => Request::SubscribeCanvas {
                conversation: ftll_protocol::canvas::CHIEF.into(),
                after: self.live.canvas,
            },
            Topic::Thread(thread) => {
                self.live.by_thread.insert(thread.clone(), id.clone());
                Request::SubscribeThread {
                    thread: thread.clone(),
                    after,
                    // Thread transfer (H9)
                    log: after.and_then(|_| self.state.thread_logs.get(thread).cloned()),
                }
            }
            // Files panel: searches start with `start_grep`, never here.
            Topic::Grep(_) => return Ok(()),
            // The fleet map (V2): only while the map is on screen.
            Topic::Flows => {
                if !self.state.flows {
                    return Ok(());
                }
                self.live.flows = Some(id.clone());
                Request::SubscribeFlows
            }
            // Board: the page the app watches, if any.
            Topic::Board => match self.state.board.clone() {
                Some(view) => {
                    self.live.board = Some(id.clone());
                    Request::SubscribeBoard { view }
                }
                None => return Ok(()),
            },
        };
        self.live.subscriptions.insert(id.clone(), topic);
        let reply = link.start_request(request(id.clone(), body), REQUEST_WAIT)?;
        let (done, generation) = (self.done_tx.clone(), self.generation);
        tokio::spawn(async move {
            let outcome = reply.reply().await;
            let _ = done.send(Done::Subscribe {
                generation,
                id,
                outcome,
            });
        });
        Ok(())
    }

    /// Sends a pending command on the live link. `Err` only when the link is gone.
    fn issue(&mut self, id: RequestId, command: Command, delivery: Delivery) -> Result<(), LinkError> {
        let Some(link) = self.link().cloned() else {
            return Ok(());
        };
        // Match the CLI for a copy of every database or a large archive. A list
        // request still uses the ordinary deadline, so progress can refresh.
        let wait = match &command {
            Command::Backup(action) if action.changes() => Duration::from_secs(30 * 60),
            _ => COMMAND_WAIT,
        };
        let body = ClientRequest {
            delivery,
            ..ClientRequest::new(id.clone(), Request::Command(command))
        };
        let body = Payload::json(&body).expect("requests encode");
        match link.start_request(body, wait) {
            Ok(reply) => {
                let (done, generation) = (self.done_tx.clone(), self.generation);
                tokio::spawn(async move {
                    let outcome = reply.reply().await;
                    let _ = done.send(Done::Command {
                        generation,
                        id,
                        outcome,
                    });
                });
                Ok(())
            }
            Err(error) if error.is_link_lost() => Err(error),
            // It can't go on any link: too large, or more queued than the machine is reading.
            Err(error) => {
                self.fail_command(&id, rpc_error(error));
                Ok(())
            }
        }
    }

    fn fail_command(&mut self, id: &RequestId, error: RpcError) {
        let command = self
            .state
            .pending
            .iter()
            .position(|(pending, ..)| pending == id)
            .map(|at| self.state.pending.remove(at).1);
        emit(
            &self.sink,
            Update::Failed {
                request: id.clone(),
                command,
                error,
            },
        );
    }

    fn apply(&mut self, op: Op) {
        // A failure to send means the link just went; the reconnect loop takes it from here.
        let _ = match op {
            Op::Command(id, command, delivery) => {
                self.state.pending.push((id.clone(), command.clone(), delivery));
                self.issue(id, command, delivery)
            }
            Op::Watch(thread) => {
                if self.state.watched.contains_key(&thread) {
                    Ok(())
                } else {
                    self.state.watched.insert(thread.clone(), None);
                    self.subscribe(Topic::Thread(thread), None)
                }
            }
            Op::Unwatch(thread) => {
                self.state.watched.remove(&thread);
                // Thread transfer (H9)
                self.state.thread_logs.remove(&thread);
                match self.live.by_thread.remove(&thread) {
                    Some(subscription) => {
                        self.live.subscriptions.remove(&subscription);
                        match self.link() {
                            Some(link) => {
                                let body = Request::Unsubscribe { subscription };
                                // Only an error would matter, and there is nothing to do about one.
                                link.start_request(request(new_request_id(), body), REQUEST_WAIT)
                                    .map(|reply| {
                                        tokio::spawn(reply.reply());
                                    })
                            }
                            None => Ok(()),
                        }
                    }
                    None => Ok(()),
                }
            }
            Op::SaveBackup(archive, destination, done) => {
                // A save panel grants one write. Never replay it after a disconnect.
                if let Some(link) = self.link().cloned() {
                    tokio::spawn(async move {
                        let result = save_backup(&link, archive, destination).await.map_err(rpc_error);
                        let _ = done.send(result);
                    });
                } else {
                    let _ = done.send(Err(RpcError::new(
                        ErrorCode::Unreachable,
                        "reconnect to save this backup",
                    )));
                }
                Ok(())
            }
            Op::BlobGet(blob, done) => {
                let key = self.blob_key();
                self.state.blobs.insert(key, Blob::Get { blob, done });
                self.transfer(key);
                Ok(())
            }
            // terminal
            Op::Terminal(spec, events, ops) => {
                tokio::spawn(crate::terminal::drive(spec, events, ops, self.links.subscribe()));
                Ok(())
            }
            Op::TerminalList(thread, done) => {
                tokio::spawn(crate::terminal::list(self.links.subscribe(), thread, done));
                Ok(())
            }
            // Build hosts and device mirrors (F1)
            Op::Screen(lease, events, ops) => {
                tokio::spawn(crate::screen::drive(lease, events, ops, self.links.subscribe()));
                Ok(())
            }
            // Baku (B1)
            Op::Stage(thread, events, ops) => {
                tokio::spawn(crate::stage::drive(thread, events, ops, self.links.subscribe()));
                Ok(())
            }
            // Board: a new view replaces the one followed.
            Op::Board(view) => {
                if view == self.state.board {
                    return;
                }
                self.state.board = view;
                let result = match self.live.board.take() {
                    Some(subscription) => {
                        self.live.subscriptions.remove(&subscription);
                        match self.link() {
                            Some(link) => {
                                let body = Request::Unsubscribe { subscription };
                                link.start_request(request(new_request_id(), body), REQUEST_WAIT)
                                    .map(|reply| {
                                        tokio::spawn(reply.reply());
                                    })
                            }
                            None => Ok(()),
                        }
                    }
                    None => Ok(()),
                };
                if result.is_ok() && self.live.commander {
                    self.subscribe(Topic::Board, None)
                } else {
                    result
                }
            }
            // The fleet map (V2): on starts the subscription, off ends it.
            Op::Flows(on) => {
                if on == self.state.flows {
                    return;
                }
                self.state.flows = on;
                let result = match self.live.flows.take() {
                    Some(subscription) => {
                        self.live.subscriptions.remove(&subscription);
                        match self.link() {
                            Some(link) => {
                                let body = Request::Unsubscribe { subscription };
                                link.start_request(request(new_request_id(), body), REQUEST_WAIT)
                                    .map(|reply| {
                                        tokio::spawn(reply.reply());
                                    })
                            }
                            None => Ok(()),
                        }
                    }
                    None => Ok(()),
                };
                if result.is_ok() && self.live.commander && on {
                    self.subscribe(Topic::Flows, None)
                } else {
                    result
                }
            }
            // Files panel
            Op::Grep(id, scope, query) => self.start_grep(id, scope, query),
            Op::StopGrep(id) => {
                if self.live.subscriptions.remove(&id).is_some()
                    && let Some(link) = self.link()
                {
                    let body = Request::Unsubscribe { subscription: id };
                    link.start_request(request(new_request_id(), body), REQUEST_WAIT)
                        .map(|reply| {
                            tokio::spawn(reply.reply());
                        })
                } else {
                    Ok(())
                }
            }
            Op::BlobPut(bytes, done) => {
                if bytes.len() as u64 > MAX_BLOB {
                    let error = RpcError::new(
                        ErrorCode::BadRequest,
                        format!("a blob may be at most {MAX_BLOB} bytes"),
                    );
                    let _ = done.send(Err(error));
                    return;
                }
                let key = self.blob_key();
                let bytes = Arc::new(bytes);
                self.state.blobs.insert(
                    key,
                    Blob::Put {
                        bytes: bytes.clone(),
                        blob: None,
                        done,
                    },
                );
                // Hashing 100 MB takes a while; keep it off the thread that reads the link.
                let finished = self.done_tx.clone();
                tokio::task::spawn_blocking(move || {
                    let _ = finished.send(Done::Hashed {
                        key,
                        blob: blob_id(&bytes),
                    });
                });
                Ok(())
            }
        };
    }

    fn blob_key(&mut self) -> u64 {
        self.next_blob += 1;
        self.next_blob
    }

    /// Starts blob transfer `key` on the live link, if there is one and the blob is ready.
    fn transfer(&mut self, key: u64) {
        let Some(link) = self.link().cloned() else {
            return;
        };
        let work = match self.state.blobs.get(&key) {
            Some(Blob::Get { blob, .. }) => Transfer::Get(blob.clone()),
            Some(Blob::Put {
                bytes,
                blob: Some(blob),
                ..
            }) => Transfer::Put(blob.clone(), bytes.clone()),
            Some(Blob::Put { blob: None, .. }) | None => return,
        };
        let (done, generation) = (self.done_tx.clone(), self.generation);
        tokio::spawn(async move {
            let outcome = match work {
                Transfer::Get(blob) => get(&link, blob).await.map(BlobDone::Got),
                Transfer::Put(blob, bytes) => put(&link, blob, bytes).await.map(BlobDone::Stored),
            };
            let _ = done.send(Done::Blob {
                generation,
                key,
                outcome,
            });
        });
    }

    fn finished(&mut self, done: Done) {
        match done {
            Done::Hashed { key, blob } => {
                if let Some(Blob::Put { blob: slot, .. }) = self.state.blobs.get_mut(&key) {
                    *slot = Some(blob);
                    self.transfer(key);
                }
            }
            Done::Command { generation, .. }
            | Done::Subscribe { generation, .. }
            | Done::Blob { generation, .. }
                if generation != self.generation => {}
            Done::Command { id, outcome, .. } => self.answered(id, outcome),
            Done::Subscribe { id, outcome, .. } => self.subscribed(id, outcome),
            Done::Blob { key, outcome, .. } => match outcome {
                // Starts again on the next link.
                Err(error) if error.is_link_lost() => {}
                outcome => match (self.state.blobs.remove(&key), outcome) {
                    (Some(Blob::Get { done, .. }), Ok(BlobDone::Got(bytes))) => {
                        let _ = done.send(Ok(bytes));
                    }
                    (Some(Blob::Put { done, .. }), Ok(BlobDone::Stored(blob))) => {
                        let _ = done.send(Ok(blob));
                    }
                    (Some(Blob::Get { done, .. }), Err(error)) => {
                        let _ = done.send(Err(rpc_error(error)));
                    }
                    (Some(Blob::Put { done, .. }), Err(error)) => {
                        let _ = done.send(Err(rpc_error(error)));
                    }
                    _ => {}
                },
            },
        }
    }

    fn answered(&mut self, id: RequestId, outcome: Result<Payload, LinkError>) {
        if !self.state.pending.iter().any(|(pending, ..)| *pending == id) {
            return;
        }
        match outcome {
            Ok(payload) => match payload.decode::<Reply>() {
                Ok(reply) => {
                    self.state.pending.retain(|(pending, ..)| *pending != id);
                    emit(&self.sink, Update::Replied { request: id, reply });
                }
                Err(error) => self.fail_command(&id, rpc_error(error)),
            },
            Err(LinkError::Remote(error)) => self.fail_command(&id, error),
            // Still running there: ask again under the same id, which joins the first attempt.
            Err(LinkError::Timeout(_)) => {
                let command = self
                    .state
                    .pending
                    .iter()
                    .find(|(pending, ..)| *pending == id)
                    .map(|(_, command, delivery)| (command.clone(), *delivery));
                if let Some((command, delivery)) = command {
                    let _ = self.issue(id, command, delivery);
                }
            }
            // Resent on the next link.
            Err(error) if error.is_link_lost() => {}
            Err(error) => self.fail_command(&id, rpc_error(error)),
        }
    }

    fn subscribed(&mut self, id: RequestId, outcome: Result<Payload, LinkError>) {
        let error = match outcome {
            Ok(_) => return,
            Err(LinkError::Remote(error)) => error,
            Err(error) if error.is_link_lost() => return,
            Err(error) => {
                // A subscription that may or may not have started can't be trusted: start over.
                if let Some(link) = self.link() {
                    link.close(&format!("a subscription did not start: {error}"));
                }
                return;
            }
        };
        if let Some(Topic::Thread(thread)) = self.live.subscriptions.remove(&id) {
            self.live.by_thread.remove(&thread);
            if error.code == ErrorCode::NotFound {
                self.state.watched.remove(&thread);
            }
            // The transcript owns this failure. A second Failed would duplicate it in the banner.
            emit(
                &self.sink,
                Update::Unavailable {
                    topic: Topic::Thread(thread),
                    error,
                },
            );
            return;
        }
        // Files panel: a refused search is over (the line above dropped it too).
        emit(
            &self.sink,
            Update::Failed {
                request: id,
                command: None,
                error,
            },
        );
    }

    fn notified(&mut self, payload: Payload) {
        let (subscription, item) = match payload.decode::<Notification>() {
            Ok(Notification::Stream { subscription, item }) => (subscription, item),
            Err(error) => {
                tracing::warn!(%error, "skipped an unreadable notification from FTLL");
                return;
            }
        };
        let Some(topic) = self.live.subscriptions.get(&subscription).cloned() else {
            return;
        };
        let seq = match &item {
            StreamItem::Shell(snapshot) => snapshot.seq,
            StreamItem::Thread(snapshot) => snapshot.seq,
            StreamItem::Event(record) => record.seq,
            // git: a status is not in the log and moves no cursor.
            // Fleet UI: neither is the fleet.
            // Hub core: nor are the hubs.
            // Automations: nor are the automations.
            StreamItem::Git(_)
            | StreamItem::Fleet(_)
            | StreamItem::Hub(_)
            | StreamItem::Automations(_)
            | StreamItem::Queue(_)
            | StreamItem::Board(_)
            // The fleet map (V2): nor are link samples.
            | StreamItem::Flows(_)
 => {
                emit(&self.sink, Update::Stream { topic, item });
                return;
            }
            // The generative canvas (G1): it has revisions of its own. A patch that doesn't
            // follow what was passed on is held back, and the subscription starts again from the
            // revision held: the Construct replays what is missing, or sends a snapshot.
            StreamItem::Canvas(down) => {
                let follows = match &**down {
                    ftll_protocol::canvas::Down::Snapshot { document, .. } => {
                        self.live.canvas = Some(document.revision);
                        true
                    }
                    ftll_protocol::canvas::Down::Patch { patch, .. } => {
                        let follows = self.live.canvas == Some(patch.base);
                        if follows {
                            self.live.canvas = Some(patch.revision);
                        }
                        follows
                    }
                };
                if follows {
                    emit(&self.sink, Update::Stream { topic, item });
                } else {
                    self.resync_canvas(subscription);
                }
                return;
            }
            // Files panel: a search's last batch ends it.
            StreamItem::Grep(batch) => {
                if batch.done.is_some() {
                    self.live.subscriptions.remove(&subscription);
                }
                emit(&self.sink, Update::Stream { topic, item });
                return;
            }
        };
        match &topic {
            Topic::Shell => self.state.shell = Some(seq),
            Topic::Fleet
            | Topic::Hub
            | Topic::Grep(_)
            | Topic::Automations
            | Topic::Queue
            | Topic::Board
            | Topic::Flows
            | Topic::Canvas => {}
            Topic::Thread(thread) => {
                if let Some(cursor) = self.state.watched.get_mut(thread) {
                    *cursor = Some(seq);
                }
                // Thread transfer (H9): a snapshot says which log the cursor is in now.
                if let StreamItem::Thread(snapshot) = &item {
                    match &snapshot.log {
                        Some(log) => self.state.thread_logs.insert(thread.clone(), log.clone()),
                        None => self.state.thread_logs.remove(thread),
                    };
                }
            }
        }
        emit(&self.sink, Update::Stream { topic, item });
    }
}

enum Transfer {
    Get(BlobId),
    Put(BlobId, Arc<Vec<u8>>),
}

/// A blob's id: its SHA-256 in lowercase hex.
pub fn blob_id(bytes: &[u8]) -> BlobId {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    BlobId::parse(&hex).expect("a sha-256 digest in hex")
}

fn bad(message: impl Into<String>) -> LinkError {
    LinkError::Remote(RpcError::new(ErrorCode::Internal, message))
}

/// Stream to a private sibling of the chosen file. A failed transfer leaves an existing
/// destination intact. Only the user's local choice supplies the path.
async fn save_backup(link: &Link, archive: Archive, destination: PathBuf) -> Result<(), LinkError> {
    use tokio::io::AsyncWriteExt as _;

    let request = request(
        new_request_id(),
        Request::BackupGet {
            blob: archive.blob.clone(),
        },
    );
    let reply = link.start_request(request, REQUEST_WAIT)?.reply().await?;
    let Reply::Blob { ticket, size } = reply.decode()? else {
        return Err(bad("the construct didn't send a backup"));
    };
    if size != archive.bytes || ticket.kind != LaneKind::Blob {
        return Err(bad("the backup size changed. Export it again"));
    }
    let lane = link.accept_lane(&ticket).await?;
    let (mut tx, mut rx) = lane.split();
    tx.finish()?;
    let parent = destination
        .parent()
        .ok_or_else(|| bad("choose a file for the backup"))?
        .to_owned();
    let (file, temp) = tokio::task::spawn_blocking(move || tempfile::NamedTempFile::new_in(parent))
        .await
        .map_err(|e| bad(e.to_string()))?
        .map_err(|e| bad(e.to_string()))?
        .into_parts();
    let mut out = tokio::fs::File::from_std(file);
    let mut digest = Sha256::new();
    let mut left = size;
    while let Some(chunk) = tokio::time::timeout(REQUEST_WAIT, rx.recv())
        .await
        .map_err(|_| bad("the backup download stalled. Try again"))??
    {
        left = left
            .checked_sub(chunk.len() as u64)
            .ok_or_else(|| bad("the backup is longer than expected"))?;
        digest.update(&chunk);
        out.write_all(&chunk).await.map_err(|e| bad(e.to_string()))?;
    }
    if left != 0 || format!("{:x}", digest.finalize()) != archive.blob.as_str() {
        return Err(bad("the backup didn't match its checksum. Nothing was saved"));
    }
    out.flush().await.map_err(|e| bad(e.to_string()))?;
    out.sync_all().await.map_err(|e| bad(e.to_string()))?;
    drop(out);
    tokio::task::spawn_blocking(move || temp.persist(destination))
        .await
        .map_err(|e| bad(e.to_string()))?
        .map_err(|e| bad(e.error.to_string()))
}

async fn get(link: &Link, blob: BlobId) -> Result<Vec<u8>, LinkError> {
    let reply = link
        .start_request(
            request(new_request_id(), Request::BlobGet { blob: blob.clone() }),
            REQUEST_WAIT,
        )?
        .reply()
        .await?;
    let Reply::Blob { ticket, size } = reply.decode()? else {
        return Err(bad("the machine answered a blob request with something else"));
    };
    if size > MAX_BLOB {
        return Err(bad(format!("blob {blob} is {size} bytes, over the limit")));
    }
    let lane = link.accept_lane(&ticket).await?;
    let (mut tx, mut rx) = lane.split();
    // Nothing goes the other way.
    tx.finish()?;
    let mut bytes = Vec::with_capacity(size as usize);
    while let Some(chunk) = rx.recv().await? {
        if (bytes.len() + chunk.len()) as u64 > size {
            return Err(bad(format!(
                "blob {blob} is longer than the {size} bytes announced"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len() as u64 != size {
        return Err(bad(format!(
            "blob {blob} ended after {} of {size} bytes",
            bytes.len()
        )));
    }
    let (bytes, matches) = tokio::task::spawn_blocking(move || {
        let matches = blob_id(&bytes) == blob;
        (bytes, matches)
    })
    .await
    .map_err(|error| bad(error.to_string()))?;
    if !matches {
        return Err(bad("the blob's bytes don't match its id"));
    }
    Ok(bytes)
}

async fn put(link: &Link, blob: BlobId, bytes: Arc<Vec<u8>>) -> Result<BlobId, LinkError> {
    let size = bytes.len() as u64;
    let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(size))?;
    // Time to move the bytes at a slow 1 MB/s, on top of the usual wait.
    let wait = REQUEST_WAIT + Duration::from_secs(size / 1_000_000);
    let body = Request::BlobPut {
        blob: blob.clone(),
        size,
        ticket,
    };
    let reply = link.start_request(request(new_request_id(), body), wait)?;
    let send = async {
        let lane = pending.accepted().await?;
        let (mut tx, mut rx) = lane.split();
        tx.send(&bytes).await?;
        tx.finish()?;
        // Hold the lane until the machine ends its side, so dropping it doesn't reset it.
        while rx.recv().await?.is_some() {}
        Ok::<(), LinkError>(())
    };
    // The reply decides. The machine may answer without reading (it has the blob, or refuses),
    // and then the send fails or waits on a lane nobody will read.
    tokio::select! {
        replied = reply.reply() => replied.map(|_| blob),
        _ = async {
            if let Err(error) = send.await {
                tracing::debug!(%error, "blob send ended early");
            }
            std::future::pending::<()>().await
        } => unreachable!(),
    }
}
