//! What a link has carried (V2, the fleet map): running totals each way, by the control channel
//! and each lane kind, kept as frames and lane chunks are queued and read. A reader samples them
//! and takes differences; nothing here allocates or locks per message.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ftll_protocol::lane::LaneKind;

/// The control channel, then one slot per lane kind.
pub const SLOTS: usize = 6;

/// Where a frame or chunk is counted: `None` for the control channel.
pub fn slot(kind: Option<LaneKind>) -> usize {
    match kind {
        None => 0,
        Some(LaneKind::Blob) => 1,
        Some(LaneKind::Tail) => 2,
        Some(LaneKind::Terminal) => 3,
        Some(LaneKind::Screen) => 4,
        Some(LaneKind::Stage) => 5,
    }
}

#[derive(Default)]
pub(crate) struct Traffic {
    out_bytes: [AtomicU64; SLOTS],
    in_bytes: [AtomicU64; SLOTS],
    out_messages: [AtomicU64; SLOTS],
    in_messages: [AtomicU64; SLOTS],
    /// The keepalive ping in flight: its nonce, and when it went (micros after the link's epoch).
    ping_nonce: AtomicU64,
    ping_at: AtomicU64,
    /// The last round trip, in micros; 0 before the first.
    rtt: AtomicU64,
}

impl Traffic {
    pub(crate) fn sent(&self, slot: usize, bytes: usize) {
        self.out_bytes[slot].fetch_add(bytes as u64, Ordering::Relaxed);
        self.out_messages[slot].fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn read(&self, slot: usize, bytes: usize) {
        self.in_bytes[slot].fetch_add(bytes as u64, Ordering::Relaxed);
        self.in_messages[slot].fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn pinged(&self, nonce: u64, at_micros: u64) {
        self.ping_at.store(at_micros, Ordering::Relaxed);
        self.ping_nonce.store(nonce, Ordering::Relaxed);
    }

    /// A pong came back: if it answers the ping in flight, that's the round trip.
    pub(crate) fn ponged(&self, nonce: u64, at_micros: u64) {
        if nonce != 0 && nonce == self.ping_nonce.load(Ordering::Relaxed) {
            let sent = self.ping_at.load(Ordering::Relaxed);
            self.rtt
                .store(at_micros.saturating_sub(sent).max(1), Ordering::Relaxed);
        }
    }

    pub(crate) fn sample(&self) -> TrafficSample {
        let read = |a: &[AtomicU64; SLOTS]| std::array::from_fn(|i| a[i].load(Ordering::Relaxed));
        let rtt = self.rtt.load(Ordering::Relaxed);
        TrafficSample {
            out_bytes: read(&self.out_bytes),
            in_bytes: read(&self.in_bytes),
            out_messages: read(&self.out_messages),
            in_messages: read(&self.in_messages),
            rtt: (rtt > 0).then(|| Duration::from_micros(rtt)),
        }
    }
}

/// A link's running totals at one moment ([`crate::Link::traffic`]). Index with [`slot`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrafficSample {
    pub out_bytes: [u64; SLOTS],
    pub in_bytes: [u64; SLOTS],
    pub out_messages: [u64; SLOTS],
    pub in_messages: [u64; SLOTS],
    /// The last keepalive's round trip.
    pub rtt: Option<Duration>,
}
