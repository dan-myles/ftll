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

use std::sync::{Arc, Mutex};

use ftll_protocol::lane::{DATA_CHUNK, LaneId, LaneKind, LaneRoute, LaneTicket, TICKET_TTL_MS};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::time::Instant;

use crate::error::LinkError;
use crate::frame::Frame;
use crate::link::{Bulk, Link, Shared};

/// The most credit a lane direction may hold; more is a protocol violation.
const MAX_CREDIT: usize = 1 << 40;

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
}

impl SendSide {
    fn new() -> Self {
        Self {
            credit: Semaphore::new(0),
            window: Mutex::new(DATA_CHUNK as u32 * 2),
            error: Mutex::new(None),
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
            let _ = shared.bulk.send(Bulk::Reset {
                lane: self.id,
                reason: "dropped".into(),
            });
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
            shared
                .bulk
                .send(Bulk::Data {
                    lane: self.core.id,
                    data: chunk.to_vec(),
                })
                .map_err(|_| shared.close_reason())?;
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
        shared
            .bulk
            .send(Bulk::End { lane: self.core.id })
            .map_err(|_| shared.close_reason())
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
        let _ = shared.push_frame(
            &Frame::LaneCredit {
                lane: self.core.id,
                bytes: bytes as u32,
            },
            true,
        );
    }
}

fn halves(link: &Link, id: u64, send: Arc<SendSide>, events: mpsc::UnboundedReceiver<LaneEvent>) -> Lane {
    let core = Arc::new(Core {
        id,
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
            window: link.shared.config.lane_window.into(),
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
    {
        let mut state = shared.state();
        if !state.open {
            return Err(shared.close_reason());
        }
        state.lanes.insert(
            id,
            LaneSlot {
                events: events_tx,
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
        lane: Some(halves(link, id, send, events)),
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
    let window = shared.config.lane_window;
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
    let lane = halves(link, id, send, events);
    shared.push_frame(&Frame::LaneAccept { lane: id, window }, true)?;
    match tokio::time::timeout(shared.config.request_timeout, confirmed).await {
        Ok(Ok(Ok(()))) => Ok(lane),
        Ok(Ok(Err(error))) => Err(error),
        Ok(Err(_)) => Err(shared.close_reason()),
        Err(_) => Err(LinkError::lane_reset("the other side never confirmed the lane")),
    }
}

/// Our ticket was accepted by the other side.
pub(crate) fn on_accept(shared: &Shared, id: u64, window: u32) -> Result<(), String> {
    if id % 2 != shared.lane_parity {
        return Err(format!("accepted lane {id}, which this side never opened"));
    }
    if window < 2 * DATA_CHUNK as u32 {
        return Err(format!("lane window {window} is below the minimum"));
    }
    let our_window = shared.config.lane_window;
    let mut state = shared.state();
    let Some(slot) = state.lanes.get_mut(&id) else {
        drop(state);
        // Unknown, expired and dropped, or already finished: refuse just this lane.
        let _ = shared.push_frame(
            &Frame::LaneReset {
                lane: id,
                reason: "unknown or expired lane ticket".into(),
            },
            true,
        );
        return Ok(());
    };
    match std::mem::replace(&mut slot.stage, Stage::Open) {
        Stage::Offered { deadline, accepted } => {
            if Instant::now() > deadline {
                let slot = state.lanes.remove(&id).expect("present");
                drop(state);
                let error = LinkError::lane_reset("the ticket expired before the other side accepted it");
                slot.fail(error);
                let _ = shared.push_frame(
                    &Frame::LaneReset {
                        lane: id,
                        reason: "lane ticket expired".into(),
                    },
                    true,
                );
                return Ok(());
            }
            *slot.send.window.lock().expect("lane window lock") = window;
            slot.send.grant(window)?;
            slot.allowance += u64::from(our_window);
            drop(state);
            let _ = shared.push_frame(
                &Frame::LaneCredit {
                    lane: id,
                    bytes: our_window,
                },
                true,
            );
            let _ = accepted.send(Ok(()));
            Ok(())
        }
        _ => Err(format!("lane {id} accepted twice")),
    }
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
