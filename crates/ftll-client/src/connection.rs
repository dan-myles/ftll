//! One connection to one daemon, kept alive on a background thread.
//!
//! It reconnects with backoff, resumes the shell and every watched thread from the last [`Seq`]
//! it delivered, and resends commands the daemon never answered with their original request ids,
//! which the daemon deduplicates. Everything it learns goes to the `on_update` callback.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::Duration;

use ftll_protocol::{
    ClientMessage, Command, DaemonMessage, ErrorCode, LogId, PROTOCOL_VERSION, Request, RequestId, Seq,
    StreamItem, ThreadId, decode, encode,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::mpsc;

use crate::local::LocalDaemon;
use crate::store::{Topic, Update};

const FIRST_BACKOFF: Duration = Duration::from_millis(200);
const MAX_BACKOFF: Duration = Duration::from_secs(5);
/// How long connecting and the hello/welcome exchange may take before the attempt is dropped.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// What the UI asks of a connection. [`Client`] is the real one; tests record calls instead.
pub trait Outbox: Send + Sync {
    /// Sends `command` and returns the id its reply will carry.
    fn send(&self, command: Command) -> RequestId;
    /// Follow a thread's transcript until [`Outbox::unwatch`].
    fn watch(&self, thread: ThreadId);
    fn unwatch(&self, thread: ThreadId);
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub addr: SocketAddr,
    /// Start `ftll up` here when nothing answers at `addr`.
    pub launch: Option<LocalDaemon>,
    /// Shown in the daemon's logs.
    pub name: String,
    /// Bounds connecting and the handshake; see [`HANDSHAKE_TIMEOUT`].
    pub handshake_timeout: Duration,
}

enum Op {
    Command(RequestId, Command),
    Watch(ThreadId),
    Unwatch(ThreadId),
}

/// A handle to a running connection. Dropping every handle closes it.
#[derive(Clone)]
pub struct Client {
    ops: mpsc::UnboundedSender<Op>,
}

pub fn new_request_id() -> RequestId {
    RequestId(format!("req_{}", uuid::Uuid::new_v4().simple()))
}

impl Client {
    /// Connects on a background thread and reports through `on_update` from that thread.
    pub fn start(config: ClientConfig, on_update: impl Fn(Update) + Send + 'static) -> std::io::Result<Self> {
        let (ops, rx) = mpsc::unbounded_channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        std::thread::Builder::new()
            .name("ftll-client".into())
            .spawn(move || runtime.block_on(run(config, rx, on_update)))?;
        Ok(Self { ops })
    }
}

impl Outbox for Client {
    fn send(&self, command: Command) -> RequestId {
        let id = new_request_id();
        let _ = self.ops.send(Op::Command(id.clone(), command));
        id
    }

    fn watch(&self, thread: ThreadId) {
        let _ = self.ops.send(Op::Watch(thread));
    }

    fn unwatch(&self, thread: ThreadId) {
        let _ = self.ops.send(Op::Unwatch(thread));
    }
}

/// What survives a reconnect.
#[derive(Default)]
struct Session {
    log: Option<LogId>,
    shell: Option<Seq>,
    watched: HashMap<ThreadId, Option<Seq>>,
    /// Commands sent but not answered, in send order.
    pending: Vec<(RequestId, Command)>,
}

/// What one connection holds.
#[derive(Default)]
struct Live {
    subscriptions: HashMap<RequestId, Topic>,
    by_thread: HashMap<ThreadId, RequestId>,
    /// Requests whose reply only matters as an error: subscribes and unsubscribes.
    housekeeping: HashSet<RequestId>,
}

enum Ended {
    /// Every handle is gone.
    Closed,
    Lost(String),
}

async fn run(config: ClientConfig, mut ops: mpsc::UnboundedReceiver<Op>, on_update: impl Fn(Update)) {
    let mut session = Session::default();
    let mut backoff = FIRST_BACKOFF;
    let mut launched = false;
    loop {
        on_update(Update::Connecting);
        let connect = tokio::time::timeout(config.handshake_timeout, TcpStream::connect(config.addr));
        let connected = match meanwhile(&mut ops, &mut session, connect).await {
            None => return,
            Some(Ok(connected)) => connected,
            Some(Err(_)) => Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out")),
        };
        let stream = match connected {
            Ok(stream) => stream,
            Err(error) => {
                let reason = match &config.launch {
                    Some(local) if !launched => {
                        launched = true;
                        match local.spawn() {
                            Ok(()) => format!("starting ftll up on {}", config.addr),
                            Err(error) => format!("could not start ftll up: {error}"),
                        }
                    }
                    _ => format!("FTLL at {} is not answering: {error}", config.addr),
                };
                on_update(Update::Disconnected { reason });
                if !wait(&mut ops, &mut session, backoff).await {
                    return;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
                continue;
            }
        };
        match connection(&config, stream, &mut ops, &mut session, &on_update, &mut backoff).await {
            Ended::Closed => return,
            Ended::Lost(reason) => {
                // Lost after it had worked: a later failure to connect may start a fresh daemon.
                launched = false;
                on_update(Update::Disconnected { reason });
            }
        }
        if !wait(&mut ops, &mut session, backoff).await {
            return;
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// Sleeps `delay` while still taking requests to replay on the next connection. False when every
/// handle is gone.
async fn wait(ops: &mut mpsc::UnboundedReceiver<Op>, session: &mut Session, delay: Duration) -> bool {
    meanwhile(ops, session, tokio::time::sleep(delay)).await.is_some()
}

/// Runs `work` while queueing the app's requests for the next connection. `None` as soon as
/// every handle is gone, so a dropped [`Client`] never waits on a stuck daemon.
async fn meanwhile<T>(
    ops: &mut mpsc::UnboundedReceiver<Op>,
    session: &mut Session,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return Some(done),
            op = ops.recv() => match op {
                None => return None,
                Some(Op::Command(id, command)) => session.pending.push((id, command)),
                Some(Op::Watch(thread)) => {
                    session.watched.entry(thread).or_insert(None);
                }
                Some(Op::Unwatch(thread)) => {
                    session.watched.remove(&thread);
                }
            },
        }
    }
}

async fn write(out: &mut OwnedWriteHalf, message: &ClientMessage) -> std::io::Result<()> {
    let line = encode(message).map_err(std::io::Error::other)?;
    out.write_all(line.as_bytes()).await
}

async fn subscribe(
    out: &mut OwnedWriteHalf,
    live: &mut Live,
    topic: Topic,
    after: Option<Seq>,
) -> std::io::Result<()> {
    let id = new_request_id();
    let request = match &topic {
        Topic::Shell => Request::SubscribeShell { after },
        Topic::Thread(thread) => {
            live.by_thread.insert(thread.clone(), id.clone());
            Request::SubscribeThread {
                thread: thread.clone(),
                after,
            }
        }
    };
    live.subscriptions.insert(id.clone(), topic);
    live.housekeeping.insert(id.clone());
    write(out, &ClientMessage::Request { id, request }).await
}

async fn connection(
    config: &ClientConfig,
    stream: TcpStream,
    ops: &mut mpsc::UnboundedReceiver<Op>,
    session: &mut Session,
    on_update: &impl Fn(Update),
    backoff: &mut Duration,
) -> Ended {
    let lost = |error: std::io::Error| Ended::Lost(format!("connection lost: {error}"));
    let _ = stream.set_nodelay(true);
    let (read, mut out) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        client: config.name.clone(),
    };
    let handshake = async {
        write(&mut out, &hello).await?;
        lines.next_line().await
    };
    let handshake = tokio::time::timeout(config.handshake_timeout, handshake);
    let welcome = match meanwhile(ops, session, handshake).await {
        None => return Ended::Closed,
        Some(Err(_)) => {
            return Ended::Lost(format!(
                "FTLL did not answer the handshake within {:.1}s",
                config.handshake_timeout.as_secs_f32()
            ));
        }
        Some(Ok(Ok(Some(line)))) => decode::<DaemonMessage>(&line),
        Some(Ok(Ok(None))) => return Ended::Lost("FTLL closed the connection".into()),
        Some(Ok(Err(error))) => return lost(error),
    };
    match welcome {
        Ok(DaemonMessage::Welcome { machine, log, .. }) => {
            if session.log.as_ref() != Some(&log) {
                // Another log (wiped data, another machine): cursors from the old one mean nothing.
                session.shell = None;
                session.watched.values_mut().for_each(|seq| *seq = None);
                session.log = Some(log.clone());
            }
            *backoff = FIRST_BACKOFF;
            on_update(Update::Connected { machine, log });
        }
        Ok(DaemonMessage::Goodbye { reason }) => return Ended::Lost(reason),
        Ok(other) => return Ended::Lost(format!("expected a welcome, got {other:?}")),
        Err(error) => return Ended::Lost(format!("unreadable welcome: {error}")),
    }

    let mut live = Live::default();
    let setup = async {
        subscribe(&mut out, &mut live, Topic::Shell, session.shell).await?;
        for (thread, after) in &session.watched {
            subscribe(&mut out, &mut live, Topic::Thread(thread.clone()), *after).await?;
        }
        for (id, command) in &session.pending {
            let request = Request::Command(command.clone());
            write(
                &mut out,
                &ClientMessage::Request {
                    id: id.clone(),
                    request,
                },
            )
            .await?;
        }
        Ok::<_, std::io::Error>(())
    };
    if let Err(error) = setup.await {
        return lost(error);
    }

    loop {
        tokio::select! {
            op = ops.recv() => {
                let result = match op {
                    None => return Ended::Closed,
                    Some(Op::Command(id, command)) => {
                        session.pending.push((id.clone(), command.clone()));
                        let request = Request::Command(command);
                        write(&mut out, &ClientMessage::Request { id, request }).await
                    }
                    Some(Op::Watch(thread)) => {
                        if session.watched.contains_key(&thread) {
                            Ok(())
                        } else {
                            session.watched.insert(thread.clone(), None);
                            subscribe(&mut out, &mut live, Topic::Thread(thread), None).await
                        }
                    }
                    Some(Op::Unwatch(thread)) => {
                        session.watched.remove(&thread);
                        match live.by_thread.remove(&thread) {
                            Some(subscription) => {
                                live.subscriptions.remove(&subscription);
                                let id = new_request_id();
                                live.housekeeping.insert(id.clone());
                                let request = Request::Unsubscribe { subscription };
                                write(&mut out, &ClientMessage::Request { id, request }).await
                            }
                            None => Ok(()),
                        }
                    }
                };
                if let Err(error) = result {
                    return lost(error);
                }
            }
            line = lines.next_line() => {
                let line = match line {
                    Ok(Some(line)) => line,
                    Ok(None) => return Ended::Lost("FTLL closed the connection".into()),
                    Err(error) => return lost(error),
                };
                match decode::<DaemonMessage>(&line) {
                    Ok(message) => receive(message, session, &mut live, on_update),
                    Err(error) => tracing::warn!(%error, "skipped an unreadable message from FTLL"),
                }
            }
        }
    }
}

fn receive(message: DaemonMessage, session: &mut Session, live: &mut Live, on_update: &impl Fn(Update)) {
    match message {
        DaemonMessage::Stream { subscription, item } => {
            let Some(topic) = live.subscriptions.get(&subscription).cloned() else {
                return;
            };
            let seq = match &item {
                StreamItem::Shell(snapshot) => snapshot.seq,
                StreamItem::Thread(snapshot) => snapshot.seq,
                StreamItem::Event(record) => record.seq,
            };
            match &topic {
                Topic::Shell => session.shell = Some(seq),
                Topic::Thread(thread) => {
                    if let Some(cursor) = session.watched.get_mut(thread) {
                        *cursor = Some(seq);
                    }
                }
            }
            on_update(Update::Stream { topic, item });
        }
        DaemonMessage::Reply { id, reply } => {
            if live.housekeeping.remove(&id) {
                return;
            }
            session.pending.retain(|(pending, _)| *pending != id);
            on_update(Update::Replied { request: id, reply });
        }
        DaemonMessage::Error { id, error } => {
            if live.housekeeping.remove(&id) {
                if let Some(Topic::Thread(thread)) = live.subscriptions.remove(&id) {
                    live.by_thread.remove(&thread);
                    if error.code == ErrorCode::NotFound {
                        session.watched.remove(&thread);
                    }
                }
                on_update(Update::Failed {
                    request: id,
                    command: None,
                    error,
                });
                return;
            }
            let command = session
                .pending
                .iter()
                .position(|(pending, _)| *pending == id)
                .map(|at| session.pending.remove(at).1);
            on_update(Update::Failed {
                request: id,
                command,
                error,
            });
        }
        DaemonMessage::Pong { .. } | DaemonMessage::Welcome { .. } | DaemonMessage::Goodbye { .. } => {}
    }
}
