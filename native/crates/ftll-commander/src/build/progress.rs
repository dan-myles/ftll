//! Ninja and Cargo progress from the same scrubbed log the user sees.

use ftll_protocol::fleet::BuildProgress;

#[derive(Default)]
pub(super) struct Counts {
    prefix: Vec<u8>,
    pub latest: Option<BuildProgress>,
}

impl Counts {
    pub fn feed(&mut self, bytes: &[u8]) {
        // Only the start of a line can hold a counter. Bound it even for binary output.
        const LIMIT: usize = 256;
        for part in bytes.split_inclusive(|b| matches!(b, b'\r' | b'\n')) {
            let take = part.len().min(LIMIT - self.prefix.len());
            self.prefix.extend_from_slice(&part[..take]);
            if matches!(part.last(), Some(b'\r' | b'\n')) {
                if let Some(progress) = parse(&self.prefix) {
                    self.latest = Some(progress);
                }
                self.prefix.clear();
            }
        }
    }
}

fn parse(line: &[u8]) -> Option<BuildProgress> {
    let line = std::str::from_utf8(line).ok()?.trim_start();
    let pair = if let Some(rest) = line.strip_prefix('[') {
        rest.split_once(']')?.0
    } else {
        let rest = line.strip_prefix("Building [")?.split_once(']')?.1.trim_start();
        let end = rest.find(|c: char| c == ':' || c.is_ascii_whitespace())?;
        &rest[..end]
    };
    let (completed, total) = pair.split_once('/')?;
    let completed = completed.trim().parse().ok()?;
    let total = total.trim().parse().ok()?;
    (total > 0 && completed <= total).then_some(BuildProgress { completed, total })
}
