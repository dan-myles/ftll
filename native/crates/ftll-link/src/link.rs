//! A live link: symmetric requests, notifications and lanes over one [`Stream`].
//!
//! Three tasks run per link. The **reader** decodes frames and dispatches them without ever
//! waiting on the application: replies go to their waiters, requests and notifications to
//! [`Incoming`], lane data to its lane. The **writer** owns the stream's write half and always
//! drains control frames before writing the next lane chunk, so a bulk transfer delays a control
//! frame by at most one chunk. The **keepalive** pings and closes a link that has gone quiet.
//!
//! Over a transport with a [`Mux`] (QUIC), lanes leave that stream: each lane is a stream of its
//! own with its own reader and writer ([`lane_read_loop`], [`lane_write_loop`]), and a fourth task
//! takes the lane streams the other side opens ([`mux_accept_loop`]). Control frames then never
//! wait behind lane bytes, not even one chunk.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ftll_protocol::lane::{DATA_CHUNK, DEFAULT_WINDOW, LaneKind, LaneTicket};
use ftll_protocol::link::{Hello, MAX_FRAME, Role, Welcome, kind};
use ftll_protocol::{ErrorCode, LogId, MachineId, RpcError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncWrite, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::error::LinkError;
use crate::frame::{Frame, ReadError, lane_data_header, read_frame};
use crate::handshake::{self, Authenticator};
use crate::lane::{self, Lane, LaneOut, LaneSlot, PendingLane};
use crate::transport::{BoxRead, BoxWrite, Mux, Parts, Route, Stream};

/// The smallest frame limit either side may announce: one full lane chunk and its header.
pub const MIN_FRAME: u32 = DATA_CHUNK as u32 + 64;

/// A round trip shorter than this is a local network: see [`Shared::lane_window`].
pub const LOCAL_RTT: Duration = Duration::from_millis(5);

/// The most a lane grants on a local network over a multi-stream transport: 256 KB moves a lane
/// at full speed there while keeping chat's p99 under 5 ms (`tests/it/lane_load.rs`).
pub const LOCAL_LANE_WINDOW: u32 = 256 * 1024;

/// Settings for one side of a link. [`LinkConfig::new`] gives sensible defaults.
#[derive(Debug, Clone)]
pub struct LinkConfig {
    pub role: Role,
    /// This machine's or device's name, sent in the handshake.
    pub name: String,
    /// The credential a dialer presents; ignored when accepting.
    pub auth: Option<String>,
    /// This side's build, such as `ftll 0.1.0`, sent in the handshake for logs.
    pub software: Option<String>,
    /// The machine and event log this side serves, announced in `Welcome` when accepting.
    pub machine: Option<MachineId>,
    pub log: Option<LogId>,
    /// The largest frame this side reads. Announced in the handshake; at least [`MIN_FRAME`].
    pub max_frame: u32,
    /// Bounds connecting's handshake.
    pub handshake_timeout: Duration,
    /// The deadline for [`Link::request`] when none is given.
    pub request_timeout: Duration,
    /// How often to ping when nothing else is sent.
    pub keepalive: Duration,
    /// Close the link after this long with nothing read from the other side.
    pub idle_timeout: Duration,
    /// Close the link when one write to the stream takes longer than this.
    pub write_timeout: Duration,
    /// Bytes this side lets the other send on a lane before it reads them; at least two chunks.
    pub lane_window: u32,
    /// Requests from the other side being handled at once; more are refused.
    pub max_inflight: usize,
    /// Bytes queued for the other side, or from it and not yet taken from [`Incoming`], before
    /// the link pushes back: new requests fail with [`LinkError::Overloaded`], and a peer that
    /// overruns this side is disconnected.
    pub max_queued: usize,
}

impl LinkConfig {
    pub fn new(role: Role, name: impl Into<String>) -> Self {
        Self {
            role,
            name: name.into(),
            auth: None,
            software: None,
            machine: None,
            log: None,
            max_frame: MAX_FRAME,
            handshake_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            keepalive: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(20),
            write_timeout: Duration::from_secs(20),
            lane_window: DEFAULT_WINDOW,
            max_inflight: 1024,
            max_queued: 64 * 1024 * 1024,
        }
    }

    fn normalized(mut self) -> Self {
        self.max_frame = self.max_frame.max(MIN_FRAME);
        self.lane_window = self.lane_window.max(2 * DATA_CHUNK as u32);
        self.max_inflight = self.max_inflight.max(1);
        self
    }
}

/// What the other side said about itself in the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// The peer's self-reported build, never an identity or a source of trust.
    pub software: Option<String>,
    pub role: Role,
    pub name: String,
    pub protocol: u32,
    /// From the transport: an address, `memory`, `stdio` or the command run.
    pub peer: String,
}

/// A JSON message body, kept as bytes until its reader decodes it.
#[derive(Clone, PartialEq, Eq)]
pub struct Payload(Vec<u8>);

impl Payload {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn json<T: Serialize + ?Sized>(value: &T) -> Result<Self, LinkError> {
        serde_json::to_vec(value).map(Self).map_err(LinkError::payload)
    }

    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, LinkError> {
        serde_json::from_slice(&self.0).map_err(LinkError::payload)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = &self.0[..self.0.len().min(120)];
        write!(
            f,
            "Payload({} bytes: {:?})",
            self.0.len(),
            String::from_utf8_lossy(shown)
        )
    }
}

/// What the writer task takes from the control queue.
pub(crate) enum Out {
    Frame(Vec<u8>),
    /// Write the goodbye, if any, then shut the stream.
    Shutdown(Option<String>),
}

/// Lane traffic, written only when no control frame waits. Ordered per lane.
pub(crate) enum Bulk {
    Data { lane: u64, data: Vec<u8> },
    End { lane: u64 },
    Reset { lane: u64, reason: String },
}

pub(crate) struct State {
    pub(crate) open: bool,
    /// Our requests awaiting a reply, by id.
    pending: HashMap<u64, oneshot::Sender<Result<Payload, LinkError>>>,
    /// The other side's requests being handled here, by id.
    inflight: HashMap<u64, Arc<Cancel>>,
    pub(crate) lanes: HashMap<u64, LaneSlot>,
}

pub(crate) struct Shared {
    pub(crate) config: LinkConfig,
    pub(crate) remote: Remote,
    /// The other side's frame limit, from the handshake.
    pub(crate) peer_max_frame: u32,
    /// 1 when this side dialed, 0 when it accepted: lane ids it allocates have this parity.
    pub(crate) lane_parity: u64,
    control: mpsc::UnboundedSender<Out>,
    pub(crate) bulk: mpsc::UnboundedSender<Bulk>,
    /// Bytes in the control queue.
    queued: AtomicUsize,
    /// Bytes read but not yet taken from [`Incoming`].
    inbound: AtomicUsize,
    state: Mutex<State>,
    closed: watch::Sender<Option<LinkError>>,
    next_request: AtomicU64,
    pub(crate) next_lane: AtomicU64,
    /// Milliseconds after `epoch` of the last byte read.
    activity: Arc<AtomicU64>,
    epoch: Instant,
    /// The connection's other streams, when the transport has them: one per lane.
    pub(crate) mux: Option<Arc<dyn Mux>>,
    // The fleet map (V2)
    /// What this link has carried, by channel and lane kind.
    pub(crate) traffic: crate::traffic::Traffic,
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("link state lock")
    }

    /// The reason the link closed, or a generic one if it is closing right now.
    pub(crate) fn close_reason(&self) -> LinkError {
        self.closed
            .borrow()
            .clone()
            .unwrap_or_else(|| LinkError::closed("closing"))
    }

    /// Queues a control frame. `essential` frames (pongs, credits, cancels, refusals) skip the
    /// overload check: they are small and the link needs them to make progress. Past twice the
    /// limit even those stop, and the link closes: the other side keeps sending without reading.
    pub(crate) fn push_frame(&self, frame: &Frame, essential: bool) -> Result<(), LinkError> {
        self.queue_frame(frame, essential)?;
        if matches!(
            frame,
            Frame::Request { .. } | Frame::Reply { .. } | Frame::Error { .. } | Frame::Notify(_)
        ) {
            self.traffic
                .sent(crate::traffic::slot(None), 4 + frame.wire_len());
        }
        Ok(())
    }

    fn queue_frame(&self, frame: &Frame, essential: bool) -> Result<(), LinkError> {
        // Check capacity before allocating a wire buffer, including on every retry.
        let len = 4 + frame.wire_len();
        let queued = self.queued.load(Ordering::Relaxed) + len;
        if !essential && queued > self.config.max_queued {
            return Err(LinkError::Overloaded("the other side is not reading fast enough"));
        }
        if queued > self.config.max_queued.saturating_mul(2) {
            self.close(
                LinkError::closed("the other side stopped reading"),
                Some("not reading".into()),
            );
            return Err(self.close_reason());
        }
        self.queued.fetch_add(len, Ordering::Relaxed);
        self.control.send(Out::Frame(frame.to_bytes())).map_err(|_| {
            self.queued.fetch_sub(len, Ordering::Relaxed);
            self.close_reason()
        })
    }

    /// The window this side grants for a new lane. On a connection whose round trip is under
    /// [`LOCAL_RTT`] (the LAN, loopback) it is at most [`LOCAL_LANE_WINDOW`]: there a full window
    /// in flight is only queueing ahead of control frames on the shared connection, and a smaller
    /// one moves just as fast. Elsewhere it is the configured window, which keeps a long path full.
    pub(crate) fn lane_window(&self) -> u32 {
        match &self.mux {
            Some(mux) if mux.rtt().is_some_and(|rtt| rtt < LOCAL_RTT) => {
                self.config.lane_window.min(LOCAL_LANE_WINDOW)
            }
            _ => self.config.lane_window,
        }
    }

    pub(crate) fn check_size(&self, wire_len: usize) -> Result<(), LinkError> {
        if wire_len > self.peer_max_frame as usize {
            Err(LinkError::TooLarge {
                size: wire_len,
                limit: self.peer_max_frame,
            })
        } else {
            Ok(())
        }
    }

    /// Closes the link once; later calls do nothing. Every waiter learns `error`.
    pub(crate) fn close(&self, error: LinkError, goodbye: Option<String>) {
        let (pending, inflight, lanes) = {
            let mut state = self.state();
            if !state.open {
                return;
            }
            state.open = false;
            (
                std::mem::take(&mut state.pending),
                std::mem::take(&mut state.inflight),
                std::mem::take(&mut state.lanes),
            )
        };
        tracing::debug!(peer = %self.remote.peer, %error, "link closed");
        self.closed.send_replace(Some(error.clone()));
        for (_, waiter) in pending {
            let _ = waiter.send(Err(error.clone()));
        }
        for (_, cancel) in inflight {
            cancel.cancel();
        }
        for (_, slot) in lanes {
            slot.fail(error.clone());
        }
        let _ = self.control.send(Out::Shutdown(goodbye));
    }

    fn violation(&self, message: String) {
        tracing::warn!(peer = %self.remote.peer, "link protocol violation: {message}");
        self.close(
            LinkError::closed(format!("protocol violation: {message}")),
            Some(format!("protocol violation: {message}")),
        );
    }

    fn idle_for(&self) -> Duration {
        let now = self.epoch.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.activity.load(Ordering::Relaxed)))
    }
}

/// Closes the link when the last user-held handle goes.
struct Guard(Arc<Shared>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0
            .close(LinkError::closed("closed by this side"), Some("closing".into()));
    }
}

/// A handle to a live link. Clones share it; the link closes when every [`Link`], [`Incoming`],
/// [`Lane`] and [`IncomingRequest`] for it is dropped, or on [`Link::close`].
#[derive(Clone)]
pub struct Link {
    pub(crate) shared: Arc<Shared>,
    guard: Arc<Guard>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("remote", &self.shared.remote)
            .finish_non_exhaustive()
    }
}

impl Link {
    /// Runs the dialer's handshake on `stream` and starts the link.
    pub async fn dial(stream: Stream, config: LinkConfig) -> Result<(Link, Incoming, Welcome), LinkError> {
        let config = config.normalized();
        let Parts {
            mut reader,
            mut writer,
            peer,
            keep,
            mux,
        } = stream.into_parts();
        let welcome = tokio::time::timeout(
            config.handshake_timeout,
            handshake::dial(&mut reader, &mut writer, &config),
        )
        .await
        .map_err(|_| LinkError::closed("handshake timed out"))??;
        let remote = Remote {
            software: welcome.software.clone(),
            role: welcome.role,
            name: welcome.name.clone(),
            protocol: welcome.protocol,
            peer,
        };
        let (link, incoming) = start(reader, writer, keep, mux, config, remote, welcome.max_frame, 1);
        Ok((link, incoming, welcome))
    }

    /// Runs the acceptor's handshake on `stream`, asking `auth` whether to admit the dialer.
    pub async fn accept<A: Authenticator>(
        stream: Stream,
        config: LinkConfig,
        auth: &A,
    ) -> Result<(Link, Incoming, Accepted<A::Identity>), LinkError> {
        let config = config.normalized();
        let Parts {
            mut reader,
            mut writer,
            peer,
            keep,
            mux,
        } = stream.into_parts();
        let (hello, identity) = tokio::time::timeout(
            config.handshake_timeout,
            handshake::accept(&mut reader, &mut writer, &config, auth),
        )
        .await
        .map_err(|_| LinkError::closed("handshake timed out"))??;
        let remote = Remote {
            software: hello.software.clone(),
            role: hello.role,
            name: hello.name.clone(),
            protocol: hello.protocol,
            peer,
        };
        let (link, incoming) = start(reader, writer, keep, mux, config, remote, hello.max_frame, 0);
        Ok((link, incoming, Accepted { hello, identity }))
    }

    pub fn remote(&self) -> &Remote {
        &self.shared.remote
    }

    /// How this link's bytes travel now (direct, on the LAN, or relayed), when its transport
    /// can tell. Changes as the connection finds better paths.
    pub fn route(&self) -> Option<Route> {
        self.shared.mux.as_ref().and_then(|mux| mux.route())
    }

    /// The round trip on the path the link uses now, when its transport measures one (iroh).
    pub fn rtt(&self) -> Option<std::time::Duration> {
        self.shared.mux.as_ref().and_then(|mux| mux.rtt())
    }

    /// [`Link::route`] with the relay and how long the link has been on it.
    pub fn route_info(&self) -> Option<crate::transport::RouteInfo> {
        self.shared.mux.as_ref().and_then(|mux| mux.route_info())
    }

    /// Whether lanes on this link get streams of their own.
    pub fn has_lane_streams(&self) -> bool {
        self.shared.mux.is_some()
    }

    pub fn config(&self) -> &LinkConfig {
        &self.shared.config
    }

    /// The largest frame the other side reads, from the handshake. A notification's payload may
    /// be one byte shorter.
    pub fn peer_max_frame(&self) -> u32 {
        self.shared.peer_max_frame
    }

    /// Sends `value` as a request and decodes the reply, within the default deadline.
    pub async fn request<T: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        value: &T,
    ) -> Result<R, LinkError> {
        self.request_within(value, self.shared.config.request_timeout)
            .await
    }

    pub async fn request_within<T: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        value: &T,
        timeout: Duration,
    ) -> Result<R, LinkError> {
        self.request_raw(Payload::json(value)?, timeout).await?.decode()
    }

    /// Sends a request and waits up to `timeout` for its reply. The deadline travels with the
    /// request so the other side can give up too; on timeout this side also sends a cancel.
    pub async fn request_raw(&self, payload: Payload, timeout: Duration) -> Result<Payload, LinkError> {
        self.start_request(payload, timeout)?.reply().await
    }

    /// Queues a request now and returns the wait for its reply. Requests started one after the
    /// other leave in that order, whenever their replies are awaited. Dropping the
    /// [`PendingReply`] before it resolves cancels the request.
    pub fn start_request(&self, payload: Payload, timeout: Duration) -> Result<PendingReply, LinkError> {
        let shared = &self.shared;
        let id = shared.next_request.fetch_add(1, Ordering::Relaxed);
        let frame = Frame::Request {
            id,
            timeout_ms: u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
            payload: payload.into_bytes(),
        };
        shared.check_size(frame.wire_len())?;
        let (tx, rx) = oneshot::channel();
        {
            let mut state = shared.state();
            if !state.open {
                return Err(shared.close_reason());
            }
            state.pending.insert(id, tx);
        }
        if let Err(error) = shared.push_frame(&frame, false) {
            shared.state().pending.remove(&id);
            return Err(error);
        }
        Ok(PendingReply {
            id,
            rx: Some(rx),
            deadline: Instant::now() + timeout,
            timeout,
            shared: shared.clone(),
        })
    }

    /// Sends a message that expects no reply.
    pub fn notify<T: Serialize + ?Sized>(&self, value: &T) -> Result<(), LinkError> {
        self.notify_raw(Payload::json(value)?)
    }

    pub fn notify_raw(&self, payload: Payload) -> Result<(), LinkError> {
        self.notify_frame(&Frame::Notify(payload.into_bytes()), true)
    }

    /// Sends a notification, retaining its payload while the write queue is full.
    pub async fn notify_retry(&self, payload: Payload, retry: Duration) -> Result<(), LinkError> {
        self.retry_notification(payload, retry, true).await
    }

    /// Send a traffic sample without counting it as traffic on the next sample.
    pub async fn notify_traffic(&self, payload: Payload, retry: Duration) -> Result<(), LinkError> {
        self.retry_notification(payload, retry, false).await
    }

    async fn retry_notification(
        &self,
        payload: Payload,
        retry: Duration,
        count: bool,
    ) -> Result<(), LinkError> {
        let frame = Frame::Notify(payload.into_bytes());
        loop {
            match self.notify_frame(&frame, count) {
                Err(LinkError::Overloaded(_)) => tokio::time::sleep(retry).await,
                result => return result,
            }
        }
    }

    fn notify_frame(&self, frame: &Frame, count: bool) -> Result<(), LinkError> {
        self.shared.check_size(frame.wire_len())?;
        if !self.shared.state().open {
            return Err(self.shared.close_reason());
        }
        if count {
            self.shared.push_frame(frame, false)
        } else {
            self.shared.queue_frame(frame, false)
        }
    }

    /// Opens a lane and returns its ticket, to pass to the other side in any message, and the
    /// lane, usable once the other side accepts the ticket.
    pub fn open_lane(
        &self,
        kind: LaneKind,
        size: Option<u64>,
    ) -> Result<(LaneTicket, PendingLane), LinkError> {
        lane::open(self, kind, size)
    }

    /// Accepts a ticket the other side opened. A ticket works once, on the link it came from,
    /// within its time to live.
    pub async fn accept_lane(&self, ticket: &LaneTicket) -> Result<Lane, LinkError> {
        lane::accept(self, ticket).await
    }

    /// Says goodbye with `reason` and closes the link. Waiters fail with [`LinkError::Closed`].
    pub fn close(&self, reason: &str) {
        self.shared.close(
            LinkError::closed(format!("closed by this side: {reason}")),
            Some(reason.to_owned()),
        );
    }

    /// Why the link closed, once it has.
    pub fn error(&self) -> Option<LinkError> {
        self.shared.closed.borrow().clone()
    }

    pub fn is_closed(&self) -> bool {
        self.error().is_some()
    }

    // The fleet map (V2)
    /// Whether `other` is this same link.
    pub fn same(&self, other: &Link) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    /// What this link has carried so far, and its last round trip: the transport's own where it
    /// measures one (iroh), else the keepalive's.
    pub fn traffic(&self) -> crate::traffic::TrafficSample {
        let mut sample = self.shared.traffic.sample();
        if let Some(rtt) = self.rtt() {
            sample.rtt = Some(rtt);
        }
        sample
    }

    /// Resolves when the link closes, with the reason.
    pub async fn closed(&self) -> LinkError {
        let mut watch = self.shared.closed.subscribe();
        match watch.wait_for(Option::is_some).await {
            Ok(error) => error.clone().expect("checked by wait_for"),
            Err(_) => LinkError::closed("link dropped"),
        }
    }
}

/// A request on its way: [`PendingReply::reply`] waits for the answer.
pub struct PendingReply {
    id: u64,
    rx: Option<oneshot::Receiver<Result<Payload, LinkError>>>,
    deadline: Instant,
    timeout: Duration,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for PendingReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingReply")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl PendingReply {
    /// The reply, or why there is none: the deadline passed, the other side answered with an
    /// error, or the link closed.
    pub async fn reply(mut self) -> Result<Payload, LinkError> {
        let rx = self.rx.as_mut().expect("awaited once");
        let outcome = match tokio::time::timeout_at(self.deadline, rx).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(self.shared.close_reason()),
            Err(_) => {
                // Drop sends the cancel.
                return Err(LinkError::Timeout(self.timeout));
            }
        };
        self.rx = None;
        outcome
    }
}

impl Drop for PendingReply {
    fn drop(&mut self) {
        if self.rx.is_some() && self.shared.state().pending.remove(&self.id).is_some() {
            let _ = self.shared.push_frame(&Frame::Cancel { id: self.id }, true);
        }
    }
}

/// What [`Link::accept`] learned about the dialer.
#[derive(Debug, Clone)]
pub struct Accepted<I> {
    pub hello: Hello,
    /// What the [`Authenticator`] returned.
    pub identity: I,
}

/// Something the other side sent that this side must handle.
#[derive(Debug)]
pub enum Inbound {
    Request(IncomingRequest),
    Notify(Payload),
}

/// The other side's requests and notifications, in the order they arrived.
pub struct Incoming {
    rx: mpsc::UnboundedReceiver<(usize, Inbound)>,
    link: Link,
}

impl std::fmt::Debug for Incoming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Incoming")
            .field("remote", &self.link.shared.remote)
            .finish_non_exhaustive()
    }
}

impl Incoming {
    /// The next message; `None` once the link has closed and everything before has been taken.
    pub async fn next(&mut self) -> Option<Inbound> {
        let message = self.rx.recv().await?;
        Some(self.take(message))
    }

    /// Takes up to `limit` queued messages in order, stopping as soon as the queue is empty.
    /// Use after [`Self::next`] to batch a backlog without waiting for more messages.
    pub fn ready(&mut self, limit: usize) -> impl Iterator<Item = Inbound> + '_ {
        std::iter::from_fn(|| {
            let message = self.rx.try_recv().ok()?;
            Some(self.take(message))
        })
        .take(limit)
    }

    fn take(&self, (bytes, inbound): (usize, Inbound)) -> Inbound {
        self.link.shared.inbound.fetch_sub(bytes, Ordering::Relaxed);
        inbound
    }

    pub fn link(&self) -> &Link {
        &self.link
    }
}

pub(crate) struct Cancel {
    flag: std::sync::atomic::AtomicBool,
    notify: Notify,
}

impl Cancel {
    fn new() -> Self {
        Self {
            flag: false.into(),
            notify: Notify::new(),
        }
    }

    fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// A request from the other side. Answer it with [`IncomingRequest::reply`] or
/// [`IncomingRequest::fail`]; dropping it unanswered answers with an internal error, so the
/// other side never waits out its deadline for nothing.
pub struct IncomingRequest {
    id: u64,
    payload: Payload,
    deadline: Instant,
    cancel: Arc<Cancel>,
    link: Link,
    answered: bool,
}

impl std::fmt::Debug for IncomingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncomingRequest")
            .field("id", &self.id)
            .field("payload", &self.payload)
            .finish_non_exhaustive()
    }
}

impl IncomingRequest {
    pub fn payload(&self) -> &Payload {
        &self.payload
    }

    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, LinkError> {
        self.payload.decode()
    }

    /// When the requester stops waiting. Work past it is wasted.
    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    /// True once the requester gave up (timed out) or the link closed.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Resolves when [`IncomingRequest::is_cancelled`] becomes true.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.cancel.notify.notified();
            if self.cancel.is_cancelled() {
                return;
            }
            notified.await;
        }
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    pub fn reply<T: Serialize + ?Sized>(self, value: &T) -> Result<(), LinkError> {
        match Payload::json(value) {
            Ok(payload) => self.reply_raw(payload),
            Err(error) => {
                let _ = self.fail(RpcError::new(
                    ErrorCode::Internal,
                    format!("unencodable reply: {error}"),
                ));
                Err(error)
            }
        }
    }

    pub fn reply_raw(mut self, payload: Payload) -> Result<(), LinkError> {
        let frame = Frame::Reply {
            id: self.id,
            payload: payload.into_bytes(),
        };
        if let Err(error) = self.link.shared.check_size(frame.wire_len()) {
            let _ = self.answer_error(RpcError::new(
                ErrorCode::Internal,
                format!("reply not sent: {error}"),
            ));
            return Err(error);
        }
        self.answer(frame)
    }

    pub fn fail(mut self, error: RpcError) -> Result<(), LinkError> {
        self.answer_error(error)
    }

    fn answer_error(&mut self, error: RpcError) -> Result<(), LinkError> {
        let mut payload = serde_json::to_vec(&error).map_err(LinkError::payload)?;
        let limit = self.link.shared.peer_max_frame as usize - 64;
        if payload.len() > limit {
            let short = RpcError::new(error.code, "error message too long to send");
            payload = serde_json::to_vec(&short).map_err(LinkError::payload)?;
        }
        self.answer(Frame::Error { id: self.id, payload })
    }

    fn answer(&mut self, frame: Frame) -> Result<(), LinkError> {
        self.answered = true;
        let shared = &self.link.shared;
        let wanted = shared.state().inflight.remove(&self.id).is_some();
        if !wanted || self.cancel.is_cancelled() {
            // Timed out or the link closed: nobody is waiting for this answer.
            return Ok(());
        }
        let essential = matches!(frame, Frame::Error { .. });
        shared.push_frame(&frame, essential)
    }
}

impl Drop for IncomingRequest {
    fn drop(&mut self) {
        if !self.answered {
            let _ = self.answer_error(RpcError::new(
                ErrorCode::Internal,
                "the request was dropped unanswered",
            ));
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the transport's halves and settings, which each constructor gathers its own way"
)]
fn start(
    reader: BoxRead,
    writer: BoxWrite,
    keep: Option<Box<dyn std::any::Any + Send>>,
    mux: Option<Arc<dyn Mux>>,
    config: LinkConfig,
    remote: Remote,
    peer_max_frame: u32,
    lane_parity: u64,
) -> (Link, Incoming) {
    let (control, control_rx) = mpsc::unbounded_channel();
    let (bulk, bulk_rx) = mpsc::unbounded_channel();
    let (closed, _) = watch::channel(None);
    let activity = Arc::new(AtomicU64::new(0));
    let shared = Arc::new(Shared {
        peer_max_frame,
        lane_parity,
        control,
        bulk,
        queued: AtomicUsize::new(0),
        inbound: AtomicUsize::new(0),
        state: Mutex::new(State {
            open: true,
            pending: HashMap::new(),
            inflight: HashMap::new(),
            lanes: HashMap::new(),
        }),
        closed,
        next_request: AtomicU64::new(1),
        // Dialers allocate odd lane ids, acceptors even ones, so the two never collide.
        next_lane: AtomicU64::new(if lane_parity == 1 { 1 } else { 2 }),
        activity: activity.clone(),
        epoch: Instant::now(),
        mux: mux.clone(),
        traffic: Default::default(),
        remote,
        config,
    });
    let link = Link {
        guard: Arc::new(Guard(shared.clone())),
        shared: shared.clone(),
    };
    let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
    let reader = Activity {
        inner: reader,
        stamp: activity,
        epoch: shared.epoch,
    };
    tokio::spawn(write_loop(shared.clone(), writer, control_rx, bulk_rx, keep));
    tokio::spawn(read_loop(
        shared.clone(),
        Arc::downgrade(&link.guard),
        reader,
        incoming_tx,
    ));
    tokio::spawn(keepalive(Arc::downgrade(&shared)));
    if let Some(mux) = mux {
        tokio::spawn(mux_accept_loop(shared.clone(), mux));
    }
    let incoming = Incoming {
        rx: incoming_rx,
        link: link.clone(),
    };
    (link, incoming)
}

/// Records when bytes last arrived, for the idle check.
struct Activity {
    inner: BoxRead,
    stamp: Arc<AtomicU64>,
    epoch: Instant,
}

impl tokio::io::AsyncRead for Activity {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if buf.filled().len() > before {
            let now = self.epoch.elapsed().as_millis() as u64;
            self.stamp.store(now, Ordering::Relaxed);
        }
        polled
    }
}

async fn put<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8], limit: Duration) -> std::io::Result<()> {
    match tokio::time::timeout(limit, writer.write_all(bytes)).await {
        Ok(result) => result,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("a write stalled for {limit:?}"),
        )),
    }
}

async fn write_loop(
    shared: Arc<Shared>,
    writer: BoxWrite,
    mut control: mpsc::UnboundedReceiver<Out>,
    mut bulk: mpsc::UnboundedReceiver<Bulk>,
    keep: Option<Box<dyn std::any::Any + Send>>,
) {
    let limit = shared.config.write_timeout;
    let mut writer = BufWriter::with_capacity(64 * 1024, writer);
    let result: std::io::Result<()> = async {
        loop {
            // Control first, always; a lane chunk only when no control frame waits.
            let mut next = tokio::select! {
                biased;
                out = control.recv() => Err(out),
                item = bulk.recv() => Ok(item),
            };
            loop {
                match next {
                    Err(None) | Err(Some(Out::Shutdown(None))) => {
                        writer.flush().await?;
                        let _ = tokio::time::timeout(Duration::from_secs(1), writer.shutdown()).await;
                        return Ok(());
                    }
                    Err(Some(Out::Shutdown(Some(reason)))) => {
                        let mut reason = reason;
                        reason.truncate(1024);
                        put(&mut writer, &Frame::Goodbye(reason).to_bytes(), limit).await?;
                        next = Err(Some(Out::Shutdown(None)));
                        continue;
                    }
                    Err(Some(Out::Frame(bytes))) => {
                        put(&mut writer, &bytes, limit).await?;
                        shared.queued.fetch_sub(bytes.len(), Ordering::Relaxed);
                    }
                    Ok(Some(Bulk::Data { lane, data })) => {
                        put(&mut writer, &lane_data_header(lane, data.len()), limit).await?;
                        put(&mut writer, &data, limit).await?;
                    }
                    Ok(Some(Bulk::End { lane })) => {
                        put(&mut writer, &Frame::LaneEnd { lane }.to_bytes(), limit).await?;
                    }
                    Ok(Some(Bulk::Reset { lane, reason })) => {
                        put(&mut writer, &Frame::LaneReset { lane, reason }.to_bytes(), limit).await?;
                    }
                    Ok(None) => {}
                }
                // Batch whatever control frames are already queued into the same flush.
                match control.try_recv() {
                    Ok(out) => next = Err(Some(out)),
                    Err(_) => break,
                }
            }
            match tokio::time::timeout(limit, writer.flush()).await {
                Ok(result) => result?,
                Err(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "a flush stalled",
                    ));
                }
            }
        }
    }
    .await;
    if let Err(error) = result {
        shared.close(LinkError::closed(format!("write failed: {error}")), None);
    }
    drop(keep);
}

async fn read_loop(
    shared: Arc<Shared>,
    // Weak: the reader must not keep the link open by itself.
    guard: std::sync::Weak<Guard>,
    reader: Activity,
    incoming: mpsc::UnboundedSender<(usize, Inbound)>,
) {
    let mut reader = BufReader::with_capacity(128 * 1024, reader);
    let mut closed = shared.closed.subscribe();
    let limit = shared.config.max_frame;
    loop {
        let frame = tokio::select! {
            frame = read_frame(&mut reader, limit) => frame,
            _ = closed.wait_for(Option::is_some) => return,
        };
        let frame = match frame {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                shared.close(LinkError::closed("the other side hung up"), None);
                return;
            }
            Err(ReadError::Io(error)) => {
                shared.close(LinkError::closed(format!("read failed: {error}")), None);
                return;
            }
            Err(ReadError::Frame(error)) => {
                shared.violation(error.to_string());
                return;
            }
        };
        if let Err(message) = dispatch(&shared, &guard, &incoming, frame) {
            shared.violation(message);
            return;
        }
    }
}

/// Routes one frame. Never waits. `Err` is a protocol violation that ends the link.
fn dispatch(
    shared: &Arc<Shared>,
    guard: &std::sync::Weak<Guard>,
    incoming: &mpsc::UnboundedSender<(usize, Inbound)>,
    frame: Frame,
) -> Result<(), String> {
    // Count application messages. Lane chunks count on their own lanes, keepalives never do.
    if matches!(
        frame,
        Frame::Request { .. } | Frame::Reply { .. } | Frame::Error { .. } | Frame::Notify(_)
    ) {
        shared
            .traffic
            .read(crate::traffic::slot(None), 4 + frame.wire_len());
    }
    match frame {
        Frame::Handshake(_) => return Err("a second handshake".into()),
        Frame::Request {
            id,
            timeout_ms,
            payload,
        } => {
            let cancel = Arc::new(Cancel::new());
            {
                let mut state = shared.state();
                if !state.open {
                    return Ok(());
                }
                if state.inflight.contains_key(&id) {
                    return Err(format!("request id {id} reused while in flight"));
                }
                if state.inflight.len() >= shared.config.max_inflight {
                    drop(state);
                    let error =
                        RpcError::new(ErrorCode::Internal, "too many requests in flight; retry later");
                    let body = serde_json::to_vec(&error).expect("an RpcError encodes");
                    let _ = shared.push_frame(&Frame::Error { id, payload: body }, true);
                    return Ok(());
                }
                state.inflight.insert(id, cancel.clone());
            }
            // No user handle left: nobody can answer. Dropping the request answers with an error.
            let Some(guard) = guard.upgrade() else {
                let mut state = shared.state();
                state.inflight.remove(&id);
                drop(state);
                let error = RpcError::new(ErrorCode::Unsupported, "this side is not taking requests");
                let body = serde_json::to_vec(&error).expect("an RpcError encodes");
                let _ = shared.push_frame(&Frame::Error { id, payload: body }, true);
                return Ok(());
            };
            let bytes = payload.len();
            let request = IncomingRequest {
                id,
                payload: Payload(payload),
                deadline: Instant::now() + Duration::from_millis(timeout_ms.into()),
                cancel,
                link: Link {
                    shared: shared.clone(),
                    guard,
                },
                answered: false,
            };
            deliver(shared, incoming, bytes, Inbound::Request(request))?;
        }
        Frame::Reply { id, payload } => {
            let waiter = shared.state().pending.remove(&id);
            if let Some(waiter) = waiter {
                let _ = waiter.send(Ok(Payload(payload)));
            }
        }
        Frame::Error { id, payload } => {
            let waiter = shared.state().pending.remove(&id);
            if let Some(waiter) = waiter {
                let error = serde_json::from_slice::<RpcError>(&payload).unwrap_or_else(|_| {
                    RpcError::new(
                        ErrorCode::Internal,
                        String::from_utf8_lossy(&payload).into_owned(),
                    )
                });
                let _ = waiter.send(Err(LinkError::Remote(error)));
            }
        }
        Frame::Notify(payload) => {
            let bytes = payload.len();
            deliver(shared, incoming, bytes, Inbound::Notify(Payload(payload)))?;
        }
        Frame::Cancel { id } => {
            let cancel = shared.state().inflight.get(&id).cloned();
            if let Some(cancel) = cancel {
                cancel.cancel();
            }
        }
        Frame::Ping(nonce) => {
            let _ = shared.push_frame(&Frame::Pong(nonce), true);
        }
        Frame::Pong(nonce) => {
            let now = shared.epoch.elapsed().as_micros() as u64;
            shared.traffic.ponged(nonce, now);
        }
        Frame::Goodbye(reason) => {
            shared.close(
                LinkError::closed(format!("the other side said goodbye: {reason}")),
                None,
            );
        }
        Frame::LaneAccept { .. }
        | Frame::LaneData { .. }
        | Frame::LaneCredit { .. }
        | Frame::LaneEnd { .. }
        | Frame::LaneReset { .. }
            if shared.mux.is_some() =>
        {
            return Err("a lane frame on the control stream; lanes have streams of their own here".into());
        }
        Frame::LaneAccept { lane, window } => lane::on_accept(shared, lane, window, None)?,
        Frame::LaneData { lane, data } => lane::on_data(shared, lane, data)?,
        Frame::LaneCredit { lane, bytes } => lane::on_credit(shared, lane, bytes)?,
        Frame::LaneEnd { lane } => lane::on_end(shared, lane)?,
        Frame::LaneReset { lane, reason } => lane::on_reset(shared, lane, reason),
        Frame::Unknown(kind) => {
            debug_assert!(kind >= kind::OPTIONAL);
        }
    }
    Ok(())
}

fn deliver(
    shared: &Shared,
    incoming: &mpsc::UnboundedSender<(usize, Inbound)>,
    bytes: usize,
    inbound: Inbound,
) -> Result<(), String> {
    let queued = shared.inbound.fetch_add(bytes, Ordering::Relaxed) + bytes;
    if queued > shared.config.max_queued {
        return Err(format!(
            "the other side sent {queued} bytes this side has not read yet, over the {} limit",
            shared.config.max_queued
        ));
    }
    if let Err(mpsc::error::SendError((bytes, inbound))) = incoming.send((bytes, inbound)) {
        // Incoming was dropped: requests answer with an error as they drop, notifications go.
        shared.inbound.fetch_sub(bytes, Ordering::Relaxed);
        drop(inbound);
    }
    Ok(())
}

async fn keepalive(shared: std::sync::Weak<Shared>) {
    let Some(strong) = shared.upgrade() else { return };
    let period = strong.config.keepalive;
    let idle = strong.config.idle_timeout;
    let mut closed = strong.closed.subscribe();
    drop(strong);
    let mut tick = tokio::time::interval(period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick.tick().await;
    let mut nonce = 0u64;
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = closed.wait_for(Option::is_some) => return,
        }
        let Some(shared) = shared.upgrade() else { return };
        let quiet = shared.idle_for();
        if quiet > idle {
            shared.close(
                LinkError::closed(format!("nothing heard from the other side for {quiet:?}")),
                Some("idle timeout".into()),
            );
            return;
        }
        nonce += 1;
        shared
            .traffic
            .pinged(nonce, shared.epoch.elapsed().as_micros() as u64);
        let _ = shared.push_frame(&Frame::Ping(nonce), true);
    }
}

/// Takes the lane streams the other side opens. Each starts with `LANE_ACCEPT` for a ticket this
/// side opened; anything else on a new stream breaks the protocol.
async fn mux_accept_loop(shared: Arc<Shared>, mux: Arc<dyn Mux>) {
    let mut closed = shared.closed.subscribe();
    loop {
        let stream = tokio::select! {
            stream = mux.accept() => stream,
            _ = closed.wait_for(Option::is_some) => return,
        };
        let Some((reader, writer)) = stream else {
            shared.close(LinkError::closed("the connection ended"), None);
            return;
        };
        tokio::spawn(lane_stream_accepted(shared.clone(), reader, writer));
    }
}

async fn lane_stream_accepted(shared: Arc<Shared>, reader: BoxRead, writer: BoxWrite) {
    let mut reader = BufReader::with_capacity(
        64 * 1024,
        Activity {
            inner: reader,
            stamp: shared.activity.clone(),
            epoch: shared.epoch,
        },
    );
    let first = tokio::time::timeout(
        shared.config.handshake_timeout,
        read_frame(&mut reader, shared.config.max_frame),
    )
    .await;
    let (lane, window) = match first {
        Ok(Ok(Some(Frame::LaneAccept { lane, window }))) => (lane, window),
        Ok(Ok(Some(other))) => {
            shared.violation(format!(
                "a lane stream opened with {other:?} instead of an accept"
            ));
            return;
        }
        Ok(Err(ReadError::Frame(error))) => {
            shared.violation(error.to_string());
            return;
        }
        // Gone or silent before it said which lane: nothing to clean up.
        _ => return,
    };
    let (out, queue) = mpsc::unbounded_channel();
    tokio::spawn(lane_write_loop(shared.clone(), lane, writer, queue));
    if let Err(message) = lane::on_accept(&shared, lane, window, Some(out)) {
        shared.violation(message);
        return;
    }
    read_lane_frames(&shared, lane, reader).await;
}

/// Reads one lane's own stream until it ends.
pub(crate) async fn lane_read_loop(shared: Arc<Shared>, lane: u64, reader: BoxRead) {
    let reader = BufReader::with_capacity(
        64 * 1024,
        Activity {
            inner: reader,
            stamp: shared.activity.clone(),
            epoch: shared.epoch,
        },
    );
    read_lane_frames(&shared, lane, reader).await;
}

async fn read_lane_frames<R: tokio::io::AsyncRead + Unpin>(shared: &Arc<Shared>, lane: u64, mut reader: R) {
    let mut closed = shared.closed.subscribe();
    let limit = shared.config.max_frame;
    loop {
        let frame = tokio::select! {
            frame = read_frame(&mut reader, limit) => frame,
            _ = closed.wait_for(Option::is_some) => return,
        };
        let outcome = match frame {
            // The other side finished the stream: the lane is over on its side.
            Ok(None) => return,
            Ok(Some(Frame::LaneData { lane: id, data })) if id == lane => lane::on_data(shared, lane, data),
            Ok(Some(Frame::LaneCredit { lane: id, bytes })) if id == lane => {
                lane::on_credit(shared, lane, bytes)
            }
            Ok(Some(Frame::LaneEnd { lane: id })) if id == lane => lane::on_end(shared, lane),
            Ok(Some(Frame::LaneReset { lane: id, reason })) if id == lane => {
                lane::on_reset(shared, lane, reason);
                return;
            }
            Ok(Some(other)) => Err(format!("{other:?} on lane {lane}'s stream")),
            Err(ReadError::Frame(error)) => Err(error.to_string()),
            Err(ReadError::Io(error)) => {
                // The stream broke under the lane (the other side reset it, or the connection
                // went): fail just this lane; the link notices a dead connection by itself.
                lane::fail(shared, lane, format!("its stream failed: {error}"));
                return;
            }
        };
        if let Err(message) = outcome {
            shared.violation(message);
            return;
        }
    }
}

/// Writes one lane's own stream: what [`LaneOut`] queues, in order. Finishes the stream once the
/// lane is over (every sender dropped).
pub(crate) async fn lane_write_loop(
    shared: Arc<Shared>,
    lane: u64,
    writer: BoxWrite,
    mut queue: mpsc::UnboundedReceiver<LaneOut>,
) {
    let limit = shared.config.write_timeout;
    let mut closed = shared.closed.subscribe();
    let mut writer = BufWriter::with_capacity(64 * 1024, writer);
    let result: std::io::Result<()> = async {
        loop {
            let next = tokio::select! {
                next = queue.recv() => next,
                _ = closed.wait_for(Option::is_some) => return Ok(()),
            };
            let Some(mut item) = next else {
                writer.flush().await?;
                let _ = tokio::time::timeout(Duration::from_secs(1), writer.shutdown()).await;
                return Ok(());
            };
            loop {
                match item {
                    LaneOut::Frame(bytes) => put(&mut writer, &bytes, limit).await?,
                    LaneOut::Data(data) => {
                        put(&mut writer, &lane_data_header(lane, data.len()), limit).await?;
                        put(&mut writer, &data, limit).await?;
                    }
                }
                match queue.try_recv() {
                    Ok(more) => item = more,
                    Err(_) => break,
                }
            }
            match tokio::time::timeout(limit, writer.flush()).await {
                Ok(result) => result?,
                Err(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "a flush stalled",
                    ));
                }
            }
        }
    }
    .await;
    if let Err(error) = result {
        lane::fail(&shared, lane, format!("writing its stream failed: {error}"));
    }
}
