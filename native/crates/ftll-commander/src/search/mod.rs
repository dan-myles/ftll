//! Thread search across the fleet: every mirror's index, offline machines' included, from the
//! commander, so the app asks one place and needs no satellite online.
//!
//! Each mirror keeps its own FTS5 index as a projection ([`ftll_store::search`]), updated in the
//! transaction that mirrors each batch, so the index follows ingest with no extra pass. A search
//! reads each mirror on its own read-only connection on the blocking pool, so it never holds the
//! core's lock, and its work per mirror is bounded whatever the thread and message counts. One
//! deadline covers the whole search, and a newer search on the same channel (the app's next
//! keystroke) stops an older one between SQLite steps.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_protocol::{MachineId, SearchHit};

/// The most hits one search returns.
pub const LIMIT: u32 = 100;
/// How long a search across every mirror may take before what it found so far is the answer.
pub const BUDGET: Duration = Duration::from_millis(250);
/// SQLite steps between checks of the deadline and the channel.
const CHECK_EVERY: i32 = 2_000;

/// One mirror to search, and the machine whose threads it holds.
#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub machine: MachineId,
}

/// The newest search on each channel. A search holds a ticket; once a newer one takes the
/// channel, the older one's progress check stops it.
#[derive(Debug, Default)]
pub struct Searches {
    channels: Mutex<HashMap<String, Arc<AtomicU64>>>,
}

/// A search's place on its channel.
#[derive(Debug, Clone)]
pub struct Ticket {
    latest: Arc<AtomicU64>,
    mine: u64,
}

impl Ticket {
    /// Whether a newer search on the channel has started since this one.
    pub fn superseded(&self) -> bool {
        self.latest.load(Ordering::SeqCst) != self.mine
    }
}

impl Searches {
    /// Takes `channel` for a new search, superseding the one going on it.
    pub fn take(&self, channel: &str) -> Ticket {
        let mut channels = self.channels.lock().unwrap_or_else(PoisonError::into_inner);
        // Bounded: a client keeps one channel per window, but a misbehaving one could make many.
        if channels.len() > 4_096 {
            channels.retain(|_, latest| Arc::strong_count(latest) > 1);
        }
        let latest = channels.entry(channel.to_owned()).or_default().clone();
        let mine = latest.fetch_add(1, Ordering::SeqCst) + 1;
        Ticket { latest, mine }
    }
}

/// What a search found: hits, and whether a newer search on its channel stopped it.
#[derive(Debug, Default)]
pub struct Found {
    pub hits: Vec<SearchHit>,
    pub superseded: bool,
}

/// One mirror's hits, or `None` when it can't be read or the search stopped.
fn one(
    source: &Source,
    query: &str,
    limit: u32,
    ticket: Option<&Ticket>,
    started: Instant,
) -> Option<Vec<SearchHit>> {
    if ticket.is_some_and(Ticket::superseded) {
        return None;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(&source.path, flags).ok()?;
    let stop = ticket.cloned();
    conn.progress_handler(
        CHECK_EVERY,
        Some(move || stop.as_ref().is_some_and(Ticket::superseded) || started.elapsed() > BUDGET),
    );
    match ftll_store::search(&conn, query, limit) {
        Ok(mut hits) => {
            for hit in &mut hits {
                hit.machine = Some(source.machine.clone());
            }
            Some(hits)
        }
        Err(error) => {
            tracing::debug!(path = %source.path.display(), %error, "a mirror's search stopped");
            None
        }
    }
}

/// Searches `sources` for `query`: each mirror's best hits, taken in turn so one busy machine
/// can't push the others out, at most `limit`. Blocking: run it on the blocking pool. A mirror
/// that can't be read, or that the deadline stops, adds what it has (nothing) and the rest go on.
pub fn search(sources: &[Source], query: &str, limit: u32, ticket: Option<&Ticket>) -> Found {
    let limit = limit.clamp(1, LIMIT);
    let started = Instant::now();
    // Every mirror at once, each on a thread of its own: the answer takes as long as the slowest
    // mirror, not all of them in turn.
    let lists: Vec<Vec<SearchHit>> = std::thread::scope(|scope| {
        let searches: Vec<_> = sources
            .iter()
            .map(|source| scope.spawn(move || one(source, query, limit, ticket, started)))
            .collect();
        searches
            .into_iter()
            .filter_map(|search| search.join().ok().flatten())
            .collect()
    });
    let mut lists: Vec<std::vec::IntoIter<SearchHit>> = lists.into_iter().map(Vec::into_iter).collect();
    if ticket.is_some_and(Ticket::superseded) {
        return Found {
            hits: Vec::new(),
            superseded: true,
        };
    }
    let mut hits = Vec::new();
    while hits.len() < limit as usize && !lists.is_empty() {
        lists.retain_mut(|list| match list.next() {
            Some(hit) => {
                hits.push(hit);
                true
            }
            None => false,
        });
    }
    hits.truncate(limit as usize);
    Found {
        hits,
        superseded: false,
    }
}
