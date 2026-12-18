//! Events held until they can be delivered, and item bodies kept to move later, under one budget
//! for the whole backend: the pump's (while a session's ancestry is unknown, [`crate::routes`])
//! and every root mapper's (while no card claims a child, and for stand-in cards,
//! [`crate::mapper`]). One handle is shared by all of them.
//!
//! Bounds: [`SESSION_EVENTS`] events and [`SESSION_BYTES`] per key, [`EVENT_BYTES`] per event,
//! and [`TOTAL_BYTES`] in all, held events and kept bodies together. Past the total, the largest
//! consumer (a key's events and bodies together) loses its oldest event, or its oldest body once
//! it holds no events, so neither kind has priority and one noisy session can't push out a quiet
//! one. Every loss is counted against its key. At most [`KEYS`] keys are tracked; past that, the
//! oldest key that holds nothing is forgotten, its counts with it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;

/// Held for one key at most: events, and bytes.
pub const SESSION_EVENTS: usize = 2_000;
pub const SESSION_BYTES: usize = 8 * 1024 * 1024;
/// Held and kept across the whole backend at most.
pub const TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// An event larger than this is never held: it is counted as lost at once.
pub const EVENT_BYTES: usize = 4 * 1024 * 1024;
/// Keys tracked at most.
pub const KEYS: usize = 4_096;

/// What was held for one key, oldest first.
#[derive(Debug, Default)]
pub struct Taken {
    /// Each with its place in the stream.
    pub events: Vec<(Value, u64)>,
    /// How many were dropped to stay within bounds.
    pub dropped: u64,
}

/// What was kept for one key.
#[derive(Debug, Default)]
pub struct Kept {
    pub bodies: HashMap<String, Value>,
    /// How many kept bodies were dropped to stay within bounds.
    pub dropped: u64,
}

#[derive(Debug, Default)]
struct Entry {
    events: VecDeque<(Value, u64, usize)>,
    /// Bodies by item, oldest first.
    kept: VecDeque<(String, Value, usize)>,
    bytes: usize,
    dropped: u64,
    kept_dropped: u64,
    /// When it was last touched, for forgetting the oldest empty key.
    touched: u64,
}

impl Entry {
    fn is_empty(&self) -> bool {
        self.events.is_empty() && self.kept.is_empty()
    }
}

#[derive(Debug)]
struct Store {
    entries: HashMap<String, Entry>,
    bytes: usize,
    total: usize,
    seq: u64,
}

impl Store {
    fn entry(&mut self, key: &str) -> &mut Entry {
        self.seq += 1;
        let seq = self.seq;
        if !self.entries.contains_key(key) && self.entries.len() >= KEYS {
            self.forget_oldest_empty();
        }
        let entry = self.entries.entry(key.to_owned()).or_default();
        entry.touched = seq;
        entry
    }

    fn forget_oldest_empty(&mut self) {
        let oldest = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.is_empty())
            .min_by_key(|(_, entry)| entry.touched)
            .map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            let entry = self.entries.remove(&key).expect("found above");
            if entry.dropped + entry.kept_dropped > 0 {
                tracing::warn!(%key, dropped = entry.dropped + entry.kept_dropped, "forgot the loss count of an idle key");
            }
        }
    }

    /// Drops the oldest event, or else the oldest kept body, of the largest consumer, counting
    /// it.
    fn evict_one(&mut self) -> bool {
        let largest = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.is_empty())
            .map(|(key, entry)| (entry.bytes, key.clone()))
            .max();
        let Some((_, key)) = largest else { return false };
        let entry = self.entries.get_mut(&key).expect("found above");
        let size = if let Some((_, _, size)) = entry.events.pop_front() {
            entry.dropped += 1;
            size
        } else if let Some((_, _, size)) = entry.kept.pop_front() {
            entry.kept_dropped += 1;
            size
        } else {
            return false;
        };
        entry.bytes -= size;
        self.bytes -= size;
        true
    }

    fn fit(&mut self) {
        while self.bytes > self.total && self.evict_one() {}
    }
}

/// The backend's held events and kept bodies. Cloning shares it.
#[derive(Debug, Clone)]
pub struct HeldStore(Arc<Mutex<Store>>);

impl Default for HeldStore {
    fn default() -> Self {
        Self::with_total(TOTAL_BYTES)
    }
}

impl HeldStore {
    /// A store holding at most `total` bytes in all.
    pub fn with_total(total: usize) -> Self {
        Self(Arc::new(Mutex::new(Store {
            entries: HashMap::new(),
            bytes: 0,
            total,
            seq: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Store> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds `event` under `key`, dropping the oldest held past the bounds.
    pub fn push(&self, key: &str, event: Value) {
        let size = event.to_string().len();
        let mut store = self.lock();
        let seq = store.seq + 1;
        let entry = store.entry(key);
        if size > EVENT_BYTES {
            tracing::warn!(key, size, "dropped an event too large to hold");
            entry.dropped += 1;
            return;
        }
        entry.events.push_back((event, seq, size));
        entry.bytes += size;
        let mut freed = 0;
        while entry.events.len() > SESSION_EVENTS || entry.bytes > SESSION_BYTES {
            let Some((_, _, size)) = entry.events.pop_front() else {
                break;
            };
            entry.bytes -= size;
            entry.dropped += 1;
            freed += size;
        }
        store.bytes = store.bytes + size - freed;
        store.fit();
    }

    /// Everything held under `key`, which holds no events any more.
    pub fn take(&self, key: &str) -> Option<Taken> {
        let mut store = self.lock();
        let entry = store.entries.get_mut(key)?;
        if entry.events.is_empty() && entry.dropped == 0 {
            return None;
        }
        let events: Vec<(Value, u64, usize)> = entry.events.drain(..).collect();
        let freed: usize = events.iter().map(|(.., size)| size).sum();
        entry.bytes -= freed;
        let dropped = std::mem::take(&mut entry.dropped);
        if entry.is_empty() && entry.kept_dropped == 0 {
            store.entries.remove(key);
        }
        store.bytes -= freed;
        Some(Taken {
            events: events.into_iter().map(|(event, seq, _)| (event, seq)).collect(),
            dropped,
        })
    }

    /// Whether `key` holds events, or lost some it hasn't reported yet.
    pub fn contains(&self, key: &str) -> bool {
        self.lock()
            .entries
            .get(key)
            .is_some_and(|entry| !entry.events.is_empty() || entry.dropped > 0)
    }

    /// The rest of every key that starts with `prefix` and holds events.
    pub fn keys(&self, prefix: &str) -> Vec<String> {
        let mut keys: Vec<String> = self
            .lock()
            .entries
            .iter()
            .filter(|(_, entry)| !entry.events.is_empty() || entry.dropped > 0)
            .filter_map(|(key, _)| key.strip_prefix(prefix).map(str::to_owned))
            .collect();
        keys.sort();
        keys
    }

    /// Keeps `body` for `item` under `key`, replacing what was kept for it. It may be evicted
    /// like any held event; [`Self::take_kept`] counts what was.
    pub fn keep(&self, key: &str, item: &str, body: Value) {
        let size = body.to_string().len();
        let mut store = self.lock();
        let entry = store.entry(key);
        let mut freed = 0;
        if let Some(at) = entry.kept.iter().position(|(kept, ..)| kept == item) {
            let (_, _, old) = entry.kept.remove(at).expect("found above");
            freed = old;
        }
        if size > EVENT_BYTES {
            entry.bytes -= freed;
            entry.kept_dropped += 1;
            store.bytes -= freed;
            return;
        }
        entry.kept.push_back((item.to_owned(), body, size));
        entry.bytes = entry.bytes + size - freed;
        store.bytes = store.bytes + size - freed;
        store.fit();
    }

    /// Forgets what was kept for `item` under `key`.
    pub fn unkeep(&self, key: &str, item: &str) {
        let mut store = self.lock();
        let Some(entry) = store.entries.get_mut(key) else {
            return;
        };
        if let Some(at) = entry.kept.iter().position(|(kept, ..)| kept == item) {
            let (_, _, size) = entry.kept.remove(at).expect("found above");
            entry.bytes -= size;
            store.bytes -= size;
        }
    }

    /// Everything kept under `key`, which keeps nothing any more.
    pub fn take_kept(&self, key: &str) -> Kept {
        let mut store = self.lock();
        let Some(entry) = store.entries.get_mut(key) else {
            return Kept::default();
        };
        let kept: Vec<(String, Value, usize)> = entry.kept.drain(..).collect();
        let freed: usize = kept.iter().map(|(.., size)| size).sum();
        entry.bytes -= freed;
        let dropped = std::mem::take(&mut entry.kept_dropped);
        if entry.is_empty() && entry.dropped == 0 {
            store.entries.remove(key);
        }
        store.bytes -= freed;
        Kept {
            bodies: kept.into_iter().map(|(item, body, _)| (item, body)).collect(),
            dropped,
        }
    }

    /// The place the next event held goes in the stream order: every event held from now on has
    /// a greater one ([`Taken::events`]).
    pub fn mark(&self) -> u64 {
        self.lock().seq
    }

    /// Bytes held and kept in all.
    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }
}
