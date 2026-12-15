//! Lanes: bulk byte streams on a link, with credit-based flow control per direction.
//!
//! Opening: the opener allocates a lane id and hands its [`LaneTicket`] to the other side in any
//! message. The other side accepts it with `LANE_ACCEPT { window }`, granting the opener `window`
//! bytes. The opener answers with `LANE_CREDIT { window }`, granting the acceptor its own window;
//! that first credit is also the acceptor's confirmation that the ticket was good. A ticket the
//! opener doesn't recognize (unknown, used, expired) gets `LANE_RESET`.
//!
//! Flow: a sender spends credit per data byte and waits when it has none. A receiver grants
//! credit back as the application reads, so at most one window per lane direction is ever in
//! flight or buffered. Data, `LANE_END` and a sender's `LANE_RESET` go through the writer's bulk
//! queue, in order per lane, behind any control frame.
//!
//! On a transport with a [`Mux`](crate::transport::Mux) (QUIC), a lane is a stream of its own
//! instead: the acceptor opens it and writes `LANE_ACCEPT` first, and every later frame of that
//! lane, both ways, goes on it ([`LaneOut`]). The frames and the credit rules are the same; only
//! where they travel changes, so a lane never waits behind another lane or a control frame.

use std::sync::{Arc, Mutex, OnceLock};

use ftll_protocol::lane::{DATA_CHUNK, LaneId, LaneKind, LaneRoute, LaneTicket, TICKET_TTL_MS};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::time::Instant;

use crate::error::LinkError;
use crate::frame::Frame;
use crate::link::{Bulk, Link, Shared};
use crate::transport::{BoxRead, BoxWrite};

/// The most credit a lane direction may hold; more is a protocol violation.
const MAX_CREDIT: usize = 1 << 40;

/// What a lane's own stream carries out, on a transport with a mux.
pub(crate) enum LaneOut {
    /// A whole encoded frame: accept, credit, end or reset.
    Frame(Vec<u8>),
    /// A data chunk; its header is written with it.
    Data(Vec<u8>),
}

pub(crate) enum LaneEvent {
    Data(Vec<u8>),
    End,
    Failed(LinkError),
}

enum Stage {
    /// Opened here; waiting for the other side to accept the ticket.
    Offered {
        deadline: Instant,
        accepted: oneshot::Sender<Result<(), LinkError>>,
    },
    /// Accepted here; waiting for the opener's first credit.
    Accepting {
        confirmed: oneshot::Sender<Result<(), LinkError>>,
    },
    Open,
}

/// The reader's view of one lane, kept in the link state.
pub(crate) struct LaneSlot {
    events: mpsc::UnboundedSender<LaneEvent>,
    /// The window this side grants the other for this lane ([`Shared::lane_window`]).
    window: u32,
    /// Bytes the other side may still send before this side grants more.
    allowance: u64,
    peer_ended: bool,
    send: Arc<SendSide>,
    stage: Stage,
}

impl LaneSlot {
    /// The lane ends with `error` for both directions.
    pub(crate) fn fail(self, error: LinkError) {
        self.send.fail(error.clone());
        match self.stage {
            Stage::Offered { accepted, .. } => {
                let _ = accepted.send(Err(error.clone()));
            }
            Stage::Accepting { confirmed } => {
                let _ = confirmed.send(Err(error.clone()));
            }
            Stage::Open => {}
        }
        let _ = self.events.send(LaneEvent::Failed(error));
    }
}

/// Credit this side may spend sending, shared between the sender and the reader task.
pub(crate) struct SendSide {
    credit: Semaphore,
    /// The other side's window, which sizes chunks so credit always comes back.
    window: Mutex<u32>,
    error: Mutex<Option<LinkError>>,
    /// The lane's own stream, once there is one (mux transports only).
    out: OnceLock<mpsc::UnboundedSender<LaneOut>>,
}

impl SendSide {
    fn new() -> Self {
        Self {
            credit: Semaphore::new(0),
            window: Mutex::new(DATA_CHUNK as u32 * 2),
            error: Mutex::new(None),
            out: OnceLock::new(),
        }
    }

    /// Sends a lane frame this side emits: on the lane's own stream with a mux, else as a
    /// control frame (`essential`) or behind earlier lane data (`bulk`).
    fn emit(&self, shared: &Shared, frame: Frame, bulk: bool) -> Result<(), LinkError> {
        if shared.mux.is_some() {
            // No stream yet: the other side never accepted, so there is nobody to tell.
            return match self.out.get() {
                Some(out) => out
                    .send(LaneOut::Frame(frame.to_bytes()))
                    .map_err(|_| shared.close_reason()),
                None => Ok(()),
            };
        }
        if bulk {
            let item = match frame {
                Frame::LaneEnd { lane } => Bulk::End { lane },
                Frame::LaneReset { lane, reason } => Bulk::Reset { lane, reason },
                other => unreachable!("only ends and resets queue as bulk, not {other:?}"),
            };
            shared.bulk.send(item).map_err(|_| shared.close_reason())
        } else {
            shared.push_frame(&frame, true)
        }
    }

    fn fail(&self, error: LinkError) {
        self.error.lock().expect("lane error lock").get_or_insert(error);
        self.credit.close();
    }

    fn error(&self) -> LinkError {
        self.error
            .lock()
            .expect("lane error lock")
            .clone()
            .unwrap_or_else(|| LinkError::lane_reset("lane closed"))
    }

    fn grant(&self, bytes: u32) -> Result<(), String> {
        if self.credit.available_permits() + bytes as usize > MAX_CREDIT {
            return Err("lane credit overflow".into());
        }
        self.credit.add_permits(bytes as usize);
        Ok(())
    }
}

/// A lane opened here whose ticket the other side hasn't accepted yet.
pub struct PendingLane {
    lane: Option<Lane>,
    accepted: Option<oneshot::Receiver<Result<(), LinkError>>>,
    deadline: Instant,
}

impl PendingLane {
    pub fn id(&self) -> LaneId {
        LaneId(self.lane.as_ref().expect("pending lane").tx.core.id)
    }

    /// Waits for the other side to accept the ticket, until the ticket expires.
    pub async fn accepted(mut self) -> Result<Lane, LinkError> {
        let accepted = self.accepted.take().expect("accepted once");
        let outcome = match tokio::time::timeout_at(self.deadline, accepted).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(self
                .lane
                .as_ref()
                .expect("pending lane")
                .tx
                .core
                .link
                .shared
                .close_reason()),
            Err(_) => Err(LinkError::lane_reset(
                "the ticket expired before the other side accepted it",
            )),
        };
        let lane = self.lane.take().expect("pending lane");
        outcome.map(|()| lane)
    }
}

/// One lane, both directions. [`Lane::split`] gives halves for sending and receiving at once.
/// Dropping a lane before both directions ended resets it.
pub struct Lane {
    tx: LaneSender,
    rx: LaneReceiver,
}

impl std::fmt::Debug for Lane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lane")
            .field("id", &self.tx.core.id)
            .finish_non_exhaustive()
    }
}

impl Lane {
    pub fn id(&self) -> LaneId {
        LaneId(self.tx.core.id)
    }

    pub async fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        self.tx.send(data).await
    }

    pub fn finish(&mut self) -> Result<(), LinkError> {
        self.tx.finish()
    }

    pub async fn recv(&mut self) -> Result<Option<Vec<u8>>, LinkError> {
        self.rx.recv().await
    }

    pub fn split(self) -> (LaneSender, LaneReceiver) {
        (self.tx, self.rx)
    }
}

struct Core {
    id: u64,
    // The fleet map (V2): where its bytes count.
    slot: usize,
    link: Link,
    send: Arc<SendSide>,
    ends: Mutex<Ends>,
}

#[derive(Default)]
struct Ends {
    sent: bool,
    received: bool,
}

impl Drop for Core {
    fn drop(&mut self) {
        let ends = self.ends.get_mut().expect("lane ends lock");
        let clean = ends.sent && ends.received;
        let shared = &self.link.shared;
        let removed = shared.state().lanes.remove(&self.id);
        if let Some(slot) = removed
            && !clean
        {
            slot.send.fail(LinkError::lane_reset("dropped by this side"));
            // Behind this lane's own queued data, so whatever was sent before still arrives.
            let _ = slot.send.emit(
                shared,
                Frame::LaneReset {
                    lane: self.id,
                    reason: "dropped".into(),
                },
                true,
            );
        }
    }
}

/// The sending half of a lane.
pub struct LaneSender {
    core: Arc<Core>,
}

impl LaneSender {
    pub fn id(&self) -> LaneId {
        LaneId(self.core.id)
    }

    /// Queues `data`, waiting for credit as needed. Returns once all of it is queued for the
    /// writer, which is at most one window ahead of what the other side has read.
    pub async fn send(&mut self, mut data: &[u8]) -> Result<(), LinkError> {
        let shared = &self.core.link.shared;
        if self.core.ends.lock().expect("lane ends lock").sent {
            return Err(LinkError::lane_reset("this side already finished sending"));
        }
        let max_chunk = DATA_CHUNK.min(shared.peer_max_frame as usize - 9);
        while !data.is_empty() {
            let window = *self.core.send.window.lock().expect("lane window lock") as usize;
            let want = data.len().min(max_chunk).min((window / 2).max(1));
            let permit = self
                .core
                .send
                .credit
                .acquire_many(want as u32)
                .await
                .map_err(|_| self.core.send.error())?;
            permit.forget();
            let (chunk, rest) = data.split_at(want);
            match self.core.send.out.get() {
                Some(out) => out
                    .send(LaneOut::Data(chunk.to_vec()))
                    .map_err(|_| shared.close_reason())?,
                None => shared
                    .bulk
                    .send(Bulk::Data {
                        lane: self.core.id,
                        data: chunk.to_vec(),
                    })
                    .map_err(|_| shared.close_reason())?,
            }
            shared.traffic.sent(self.core.slot, chunk.len());
            data = rest;
        }
        Ok(())
    }

    /// Ends this direction after everything already sent.
    pub fn finish(&mut self) -> Result<(), LinkError> {
        let shared = &self.core.link.shared;
        {
            let mut ends = self.core.ends.lock().expect("lane ends lock");
            if ends.sent {
                return Ok(());
            }
            ends.sent = true;
        }
        if self.core.send.credit.is_closed() {
            return Err(self.core.send.error());
        }
        self.core
            .send
            .emit(shared, Frame::LaneEnd { lane: self.core.id }, true)
    }
}

/// The receiving half of a lane.
pub struct LaneReceiver {
    core: Arc<Core>,
    events: mpsc::UnboundedReceiver<LaneEvent>,
    /// Bytes read since credit was last granted back.
    ungranted: u64,
    window: u64,
    ended: bool,
}

impl LaneReceiver {
    pub fn id(&self) -> LaneId {
        LaneId(self.core.id)
    }

    /// The next chunk; `Ok(None)` once the other side finished. Reading grants the other side
    /// more credit.
    pub async fn recv(&mut self) -> Result<Option<Vec<u8>>, LinkError> {
        if self.ended {
            return Ok(None);
        }
        match self.events.recv().await {
            Some(LaneEvent::Data(data)) => {
                self.core.link.shared.traffic.read(self.core.slot, data.len());
                self.ungranted += data.len() as u64;
                if self.ungranted >= self.window / 2 {
                    self.grant();
                }
                Ok(Some(data))
            }
            Some(LaneEvent::End) => {
                self.ended = true;
                self.core.ends.lock().expect("lane ends lock").received = true;
                Ok(None)
            }
            Some(LaneEvent::Failed(error)) => Err(error),
            None => Err(self.core.link.shared.close_reason()),
        }
    }

    fn grant(&mut self) {
        let bytes = std::mem::take(&mut self.ungranted);
        let shared = &self.core.link.shared;
        let mut state = shared.state();
        let Some(slot) = state.lanes.get_mut(&self.core.id) else {
            return;
        };
        // Raise the allowance before the credit can reach the other side.
        slot.allowance += bytes;
        drop(state);
        let _ = self.core.send.emit(
            shared,
            Frame::LaneCredit {
                lane: self.core.id,
                bytes: bytes as u32,
            },
            false,
        );
    }
}

fn halves(
    link: &Link,
    kind: LaneKind,
    id: u64,
    send: Arc<SendSide>,
    events: mpsc::UnboundedReceiver<LaneEvent>,
    window: u32,
) -> Lane {
    let core = Arc::new(Core {
        id,
        slot: crate::traffic::slot(Some(kind)),
        link: link.clone(),
        send,
        ends: Mutex::new(Ends::default()),
    });
    Lane {
        tx: LaneSender { core: core.clone() },
        rx: LaneReceiver {
            core,
            events,
            ungranted: 0,
            window: window.into(),
            ended: false,
        },
    }
}

pub(crate) fn open(
    link: &Link,
    kind: LaneKind,
    size: Option<u64>,
) -> Result<(LaneTicket, PendingLane), LinkError> {
    let shared = &link.shared;
    let id = shared
        .next_lane
        .fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    let (events_tx, events) = mpsc::unbounded_channel();
    let (accepted_tx, accepted) = oneshot::channel();
    let send = Arc::new(SendSide::new());
    let deadline = Instant::now() + std::time::Duration::from_millis(TICKET_TTL_MS);
    let window = shared.lane_window();
    {
        let mut state = shared.state();
        if !state.open {
            return Err(shared.close_reason());
        }
        state.lanes.insert(
            id,
            LaneSlot {
                events: events_tx,
                window,
                allowance: 0,
                peer_ended: false,
                send: send.clone(),
                stage: Stage::Offered {
                    deadline,
                    accepted: accepted_tx,
                },
            },
        );
    }
    let ticket = LaneTicket {
        lane: LaneId(id),
        kind,
        size,
        route: LaneRoute::Link,
    };
    let pending = PendingLane {
        lane: Some(halves(link, kind, id, send, events, window)),
        accepted: Some(accepted),
        deadline,
    };
    Ok((ticket, pending))
}

pub(crate) async fn accept(link: &Link, ticket: &LaneTicket) -> Result<Lane, LinkError> {
    let shared = &link.shared;
    let id = ticket.lane.0;
    if id % 2 == shared.lane_parity {
        return Err(LinkError::lane_reset(
            "this ticket was opened on this side, not the other",
        ));
    }
    let window = shared.lane_window();
    let (events_tx, events) = mpsc::unbounded_channel();
    let (confirmed_tx, confirmed) = oneshot::channel();
    let send = Arc::new(SendSide::new());
    {
        let mut state = shared.state();
        if !state.open {
            return Err(shared.close_reason());
        }
        if state.lanes.contains_key(&id) {
            return Err(LinkError::lane_reset("this ticket was already accepted"));
        }
        state.lanes.insert(
            id,
            LaneSlot {
                events: events_tx,
                window,
                allowance: window.into(),
                peer_ended: false,
                send: send.clone(),
                stage: Stage::Accepting {
                    confirmed: confirmed_tx,
                },
            },
        );
    }
    // The lane exists from here: dropping it on any failure below cleans up the slot.
    let lane = halves(link, ticket.kind, id, send.clone(), events, window);
    match shared.mux.clone() {
        Some(mux) => {
            // The lane's own stream, announced by the accept written first on it.
            let (reader, writer) = tokio::time::timeout(shared.config.request_timeout, mux.open())
                .await
                .map_err(|_| LinkError::lane_reset("opening the lane's stream timed out"))?
                .map_err(|error| LinkError::lane_reset(format!("opening the lane's stream: {error}")))?;
            let out = spawn_stream(shared, id, reader, writer);
            let _ = send.out.set(out.clone());
            out.send(LaneOut::Frame(Frame::LaneAccept { lane: id, window }.to_bytes()))
                .map_err(|_| shared.close_reason())?;
        }
        None => shared.push_frame(&Frame::LaneAccept { lane: id, window }, true)?,
    }
    match tokio::time::timeout(shared.config.request_timeout, confirmed).await {
        Ok(Ok(Ok(()))) => Ok(lane),
        Ok(Ok(Err(error))) => Err(error),
        Ok(Err(_)) => Err(shared.close_reason()),
        Err(_) => Err(LinkError::lane_reset("the other side never confirmed the lane")),
    }
}

/// Our ticket was accepted by the other side; with a mux, on the lane's own stream, whose
/// writer is `out`.
pub(crate) fn on_accept(
    shared: &Shared,
    id: u64,
    window: u32,
    out: Option<mpsc::UnboundedSender<LaneOut>>,
) -> Result<(), String> {
    let refuse = |reason: &str| {
        let frame = Frame::LaneReset {
            lane: id,
            reason: reason.into(),
        };
        match &out {
            Some(out) => {
                let _ = out.send(LaneOut::Frame(frame.to_bytes()));
            }
            None => {
                let _ = shared.push_frame(&frame, true);
            }
        }
    };
    if id % 2 != shared.lane_parity {
        return Err(format!("accepted lane {id}, which this side never opened"));
    }
    if window < 2 * DATA_CHUNK as u32 {
        return Err(format!("lane window {window} is below the minimum"));
    }
    let mut state = shared.state();
    let Some(slot) = state.lanes.get_mut(&id) else {
        drop(state);
        // Unknown, expired and dropped, or already finished: refuse just this lane.
        refuse("unknown or expired lane ticket");
        return Ok(());
    };
    let our_window = slot.window;
    match std::mem::replace(&mut slot.stage, Stage::Open) {
        Stage::Offered { deadline, accepted } => {
            if Instant::now() > deadline {
                let slot = state.lanes.remove(&id).expect("present");
                drop(state);
                let error = LinkError::lane_reset("the ticket expired before the other side accepted it");
                slot.fail(error);
                refuse("lane ticket expired");
                return Ok(());
            }
            if let Some(out) = out {
                let _ = slot.send.out.set(out);
            }
            *slot.send.window.lock().expect("lane window lock") = window;
            slot.send.grant(window)?;
            slot.allowance += u64::from(our_window);
            let send = slot.send.clone();
            drop(state);
            let _ = send.emit(
                shared,
                Frame::LaneCredit {
                    lane: id,
                    bytes: our_window,
                },
                false,
            );
            let _ = accepted.send(Ok(()));
            Ok(())
        }
        _ => Err(format!("lane {id} accepted twice")),
    }
}

/// Starts the writer of a lane's own stream and returns its queue. The writer finishes the
/// stream once every sender is gone (the lane is over) and stops when the link closes.
pub(crate) fn spawn_stream(
    shared: &Arc<Shared>,
    lane: u64,
    reader: BoxRead,
    writer: BoxWrite,
) -> mpsc::UnboundedSender<LaneOut> {
    let (out, queue) = mpsc::unbounded_channel();
    tokio::spawn(crate::link::lane_write_loop(shared.clone(), lane, writer, queue));
    tokio::spawn(crate::link::lane_read_loop(shared.clone(), lane, reader));
    out
}

pub(crate) fn on_credit(shared: &Shared, id: u64, bytes: u32) -> Result<(), String> {
    let mut state = shared.state();
    let Some(slot) = state.lanes.get_mut(&id) else {
        // A lane this side already dropped.
        return Ok(());
    };
    match std::mem::replace(&mut slot.stage, Stage::Open) {
        Stage::Accepting { confirmed } => {
            if bytes < 2 * DATA_CHUNK as u32 {
                return Err(format!("lane window {bytes} is below the minimum"));
            }
            *slot.send.window.lock().expect("lane window lock") = bytes;
            slot.send.grant(bytes)?;
            let _ = confirmed.send(Ok(()));
        }
        Stage::Open => slot.send.grant(bytes)?,
        offered @ Stage::Offered { .. } => {
            slot.stage = offered;
            return Err(format!("credit for lane {id} before it was accepted"));
        }
    }
    Ok(())
}

pub(crate) fn on_data(shared: &Shared, id: u64, data: Vec<u8>) -> Result<(), String> {
    let mut state = shared.state();
    let Some(slot) = state.lanes.get_mut(&id) else {
        // A lane this side dropped; what the other side had in flight is discarded.
        return Ok(());
    };
    if !matches!(slot.stage, Stage::Open) {
        return Err(format!("data on lane {id} before it was open"));
    }
    if slot.peer_ended {
        return Err(format!("data on lane {id} after its end"));
    }
    let len = data.len() as u64;
    if len > slot.allowance {
        return Err(format!(
            "{len} bytes on lane {id} with only {} bytes of credit",
            slot.allowance
        ));
    }
    slot.allowance -= len;
    let _ = slot.events.send(LaneEvent::Data(data));
    Ok(())
}

pub(crate) fn on_end(shared: &Shared, id: u64) -> Result<(), String> {
    let mut state = shared.state();
    let Some(slot) = state.lanes.get_mut(&id) else {
        return Ok(());
    };
    if slot.peer_ended {
        return Err(format!("lane {id} ended twice"));
    }
    slot.peer_ended = true;
    let _ = slot.events.send(LaneEvent::End);
    Ok(())
}

pub(crate) fn on_reset(shared: &Shared, id: u64, reason: String) {
    let removed = shared.state().lanes.remove(&id);
    if let Some(slot) = removed {
        slot.fail(LinkError::lane_reset(format!("by the other side: {reason}")));
    }
}

/// The lane's own stream broke on this side: the lane ends here with `reason`.
pub(crate) fn fail(shared: &Shared, id: u64, reason: String) {
    let removed = shared.state().lanes.remove(&id);
    if let Some(slot) = removed {
        slot.fail(LinkError::lane_reset(reason));
    }
}
