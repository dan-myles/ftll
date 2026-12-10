//! Content search over a folder's indexed files, streamed as it goes.
//!
//! The files come from the folder's index (so git's ignore rules hold and nothing walks), each
//! opened through the folder's capability. Workers on the blocking pool read files no larger
//! than [`MAX_GREP_FILE`], skip binary ones, and hand each file's matches to the subscription,
//! which sends them in batches every [`FLUSH`]. The search ends after [`MAX_GREP_MATCHES`]
//! matches or its time budget ([`ftll_protocol::files::GREP_BUDGET_MS`]), and stops as soon as its subscription goes: dropping the
//! [`Search`] sets the flag every worker checks before each file.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ftll_link::Link;
use ftll_protocol::files::{
    GrepBatch, GrepDone, GrepFile, GrepLine, GrepQuery, GrepStop, MAX_GREP_FILE, MAX_GREP_LINE,
    MAX_GREP_MATCHES, MAX_GREP_PER_FILE, MAX_QUERY,
};
use ftll_protocol::{ErrorCode, RequestId, RpcError, StreamItem};
use regex::bytes::{Regex, RegexBuilder};

use super::index::Snapshot;

/// How often found matches go out.
const FLUSH: Duration = Duration::from_millis(50);
/// A batch goes out early once it holds this many matches.
const BATCH_MATCHES: usize = 200;

/// The regex a query searches with, or why it can't.
pub fn compile(query: &GrepQuery) -> Result<Regex, RpcError> {
    let pattern = query.pattern.as_str();
    if pattern.is_empty() {
        return Err(RpcError::new(ErrorCode::BadRequest, "search for something"));
    }
    if pattern.len() > MAX_QUERY {
        return Err(RpcError::new(ErrorCode::BadRequest, "that search is too long"));
    }
    let source = if query.regex {
        pattern.to_owned()
    } else {
        regex::escape(pattern)
    };
    let insensitive = !query.case_sensitive && !pattern.chars().any(char::is_uppercase);
    RegexBuilder::new(&source)
        .case_insensitive(insensitive)
        .multi_line(true)
        .size_limit(4 * 1024 * 1024)
        .dfa_size_limit(8 * 1024 * 1024)
        .build()
        .map_err(|error| RpcError::new(ErrorCode::BadRequest, format!("not a valid pattern: {error}")))
}

/// Counts every running search's workers, for tests that check a search stops.
#[derive(Debug, Default)]
pub struct Gauge {
    running: AtomicUsize,
    changed: tokio::sync::Notify,
    /// Files every search so far has read.
    pub read: std::sync::atomic::AtomicU64,
}

impl Gauge {
    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    /// Waits until no search runs.
    pub async fn idle(&self) {
        loop {
            let changed = self.changed.notified();
            if self.running() == 0 {
                return;
            }
            changed.await;
        }
    }
}

/// One search counted as running, from before its subscription is answered until its workers
/// end, so a test that waits for idle can't see it before it starts.
pub struct Running(Arc<Gauge>);

impl Running {
    pub fn start(gauge: &Arc<Gauge>) -> Self {
        gauge.running.fetch_add(1, Ordering::SeqCst);
        Self(gauge.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
        self.0.changed.notify_waiters();
    }
}

/// One search's stop flag: set when its subscription ends.
struct Search(Arc<AtomicBool>);

impl Drop for Search {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What a worker reports.
enum Found {
    File(GrepFile),
    Done(GrepDone),
}

/// Runs the search and streams it to subscription `id` on `link`, until done or dropped.
#[allow(clippy::too_many_arguments)]
pub async fn follow(
    root: PathBuf,
    snapshot: Arc<Snapshot>,
    regex: Regex,
    budget: Duration,
    id: RequestId,
    link: Link,
    running: Running,
) {
    let stop = Arc::new(AtomicBool::new(false));
    let _search = Search(stop.clone());
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Found>(256);
    let counted = running.0.clone();
    tokio::task::spawn_blocking(move || {
        let _running = running;
        let done = search(&root, &snapshot, &regex, budget, &stop, |file| {
            tx.blocking_send(Found::File(file)).is_ok()
        });
        counted
            .read
            .fetch_add(u64::from(done.searched + done.skipped), Ordering::Relaxed);
        let _ = tx.blocking_send(Found::Done(done));
    });
    let mut batch = GrepBatch {
        files: Vec::new(),
        done: None,
    };
    let mut held = 0usize;
    let mut flush_at = tokio::time::Instant::now() + FLUSH;
    loop {
        let found = tokio::select! {
            found = rx.recv() => found,
            () = tokio::time::sleep_until(flush_at), if !batch.files.is_empty() => {
                if !send(&link, &id, std::mem::take(&mut batch)).await {
                    return;
                }
                held = 0;
                flush_at = tokio::time::Instant::now() + FLUSH;
                continue;
            }
        };
        match found {
            Some(Found::File(file)) => {
                if batch.files.is_empty() {
                    flush_at = tokio::time::Instant::now() + FLUSH;
                }
                held += file.matches.len();
                batch.files.push(file);
                if held >= BATCH_MATCHES {
                    if !send(&link, &id, std::mem::take(&mut batch)).await {
                        return;
                    }
                    held = 0;
                }
            }
            Some(Found::Done(done)) => {
                batch.done = Some(done);
                let _ = send(&link, &id, batch).await;
                return;
            }
            None => return,
        }
    }
}

async fn send(link: &Link, id: &RequestId, batch: GrepBatch) -> bool {
    let item = StreamItem::Grep(Box::new(batch));
    let payload = match ftll_link::Payload::json(&ftll_protocol::Notification::Stream {
        subscription: id.clone(),
        item,
    }) {
        Ok(payload) => payload,
        Err(error) => {
            tracing::error!(%error, "could not encode search results");
            return false;
        }
    };
    loop {
        match link.notify_raw(payload.clone()) {
            Ok(()) => return true,
            Err(ftll_link::LinkError::Overloaded(_)) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(_) => return false,
        }
    }
}

/// Searches `snapshot`'s files under `root` on a few threads, handing each file's matches to
/// `found` (false stops the search). Blocks.
pub fn search(
    root: &std::path::Path,
    snapshot: &Snapshot,
    regex: &Regex,
    budget: Duration,
    stop: &AtomicBool,
    found: impl Fn(GrepFile) -> bool + Sync,
) -> GrepDone {
    let deadline = Instant::now() + budget;
    let files: Vec<&str> = snapshot.files().collect();
    let Ok(dir) = super::fsops::open_root(root) else {
        return GrepDone {
            searched: 0,
            skipped: 0,
            stopped: None,
            partial: !snapshot.complete,
        };
    };
    let next = AtomicUsize::new(0);
    let matches = AtomicU32::new(0);
    let searched = AtomicU32::new(0);
    let skipped = AtomicU32::new(0);
    let out_of_time = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut buffer = Vec::new();
                loop {
                    if stop.load(Ordering::Relaxed) || matches.load(Ordering::Relaxed) >= MAX_GREP_MATCHES {
                        return;
                    }
                    if Instant::now() > deadline {
                        out_of_time.store(true, Ordering::Relaxed);
                        return;
                    }
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(at) else { return };
                    buffer.clear();
                    let read = dir
                        .open(path)
                        .map(|f| f.into_std().take(MAX_GREP_FILE + 1).read_to_end(&mut buffer));
                    if !matches!(read, Ok(Ok(_)))
                        || buffer.len() as u64 > MAX_GREP_FILE
                        || buffer[..buffer.len().min(8192)].contains(&0)
                    {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    searched.fetch_add(1, Ordering::Relaxed);
                    let room = MAX_GREP_MATCHES.saturating_sub(matches.load(Ordering::Relaxed));
                    let lines = lines_matching(&buffer, regex, room.min(MAX_GREP_PER_FILE));
                    if lines.is_empty() {
                        continue;
                    }
                    let count: u32 = lines.iter().map(|l| l.ranges.len().max(1) as u32).sum();
                    matches.fetch_add(count, Ordering::Relaxed);
                    let file = GrepFile {
                        path: (*path).to_owned(),
                        matches: lines,
                    };
                    if !found(file) {
                        stop.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    let stopped = if matches.load(Ordering::Relaxed) >= MAX_GREP_MATCHES {
        Some(GrepStop::Matches)
    } else if out_of_time.load(Ordering::Relaxed) {
        Some(GrepStop::Budget)
    } else {
        None
    };
    GrepDone {
        searched: searched.load(Ordering::Relaxed),
        skipped: skipped.load(Ordering::Relaxed),
        stopped,
        partial: !snapshot.complete,
    }
}

/// A line being gathered: its number, where it starts, and its match ranges.
type Open = (usize, usize, Vec<(usize, usize)>);

/// The lines of `bytes` with matches, at most `limit` matches in all.
fn lines_matching(bytes: &[u8], regex: &Regex, limit: u32) -> Vec<GrepLine> {
    let mut lines: Vec<GrepLine> = Vec::new();
    let mut line_no = 1u32;
    let mut scanned = 0usize;
    let mut line_start = 0usize;
    let mut current: Option<Open> = None;
    let finish = |lines: &mut Vec<GrepLine>, (number, start, ranges): Open| {
        let end = bytes[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |n| start + n);
        lines.push(clip(&bytes[start..end], number as u32, &ranges));
    };
    for (taken, found) in regex.find_iter(bytes).enumerate() {
        if taken as u32 >= limit {
            break;
        }
        if found.start() == found.end() && found.start() >= bytes.len() {
            break;
        }
        // Count lines up to the match.
        for (offset, byte) in bytes[scanned..found.start()].iter().enumerate() {
            if *byte == b'\n' {
                line_no += 1;
                line_start = scanned + offset + 1;
            }
        }
        scanned = found.start();
        let end_of_line = bytes[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |n| line_start + n);
        let range = (
            found.start() - line_start,
            found.end().min(end_of_line) - line_start,
        );
        match &mut current {
            Some((number, _, ranges)) if *number == line_no as usize => ranges.push(range),
            _ => {
                if let Some(done) = current.take() {
                    finish(&mut lines, done);
                }
                current = Some((line_no as usize, line_start, vec![range]));
            }
        }
    }
    if let Some(done) = current.take() {
        finish(&mut lines, done);
    }
    lines
}

/// One line as text, clipped to [`MAX_GREP_LINE`] bytes around its first match, its ranges moved
/// with it.
fn clip(line: &[u8], number: u32, ranges: &[(usize, usize)]) -> GrepLine {
    let text = String::from_utf8_lossy(line);
    let lossless = text.len() == line.len();
    let (from, to) = if text.len() <= MAX_GREP_LINE {
        (0, text.len())
    } else {
        let first = ranges.first().map_or(0, |r| r.0).min(text.len());
        let mut from = first.saturating_sub(MAX_GREP_LINE / 4);
        while !text.is_char_boundary(from) {
            from -= 1;
        }
        let mut to = (from + MAX_GREP_LINE).min(text.len());
        while !text.is_char_boundary(to) {
            to -= 1;
        }
        (from, to)
    };
    let ranges = if lossless {
        ranges
            .iter()
            .filter(|(a, _)| *a >= from && *a < to.max(from + 1))
            .map(|(a, b)| ((a - from) as u32, ((*b).min(to) - from) as u32))
            .collect()
    } else {
        Vec::new()
    };
    GrepLine {
        line: number,
        text: text[from..to].trim_end_matches('\r').to_owned(),
        ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_come_back_by_line_with_their_ranges() {
        let regex = compile(&GrepQuery {
            pattern: "needle".into(),
            regex: false,
            case_sensitive: false,
        })
        .unwrap();
        let text = b"hay\nNeedle and needle\nhay\nneedle";
        let lines = lines_matching(text, &regex, 100);
        let got: Vec<String> = lines
            .iter()
            .map(|l| format!("{} {} {:?}", l.line, l.text, l.ranges))
            .collect();
        assert_eq!(
            got,
            ["2 Needle and needle [(0, 6), (11, 17)]", "4 needle [(0, 6)]"]
        );
        // A tab and a two-byte character before the match: ranges are bytes of `text`, the unit
        // the app's spans take.
        let lines = lines_matching("\tlet é = \"needle\";\n".as_bytes(), &regex, 100);
        let (a, b) = lines[0].ranges[0];
        assert_eq!(&lines[0].text[a as usize..b as usize], "needle");
        assert!(
            compile(&GrepQuery {
                pattern: "(".into(),
                regex: true,
                case_sensitive: false,
            })
            .is_err()
        );
    }
}
