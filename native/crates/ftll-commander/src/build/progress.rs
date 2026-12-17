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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_counts_survive_split_pages_redraws_and_unrelated_output() {
        let mut counts = Counts::default();
        counts.feed(b"[1/4] compile\n[2/");
        let progress = |completed| Some(BuildProgress { completed, total: 4 });
        assert_eq!(counts.latest, progress(1));
        counts.feed(b"4] compile\r[5/4]\n[0/0]\nwarning: [3/4]\n");
        assert_eq!(counts.latest, progress(2));
        counts.feed(b"    Building [====> ] 3/4: link\r");
        assert_eq!(counts.latest, progress(3));
        counts.feed(&[b'x'; 4096]);
        counts.feed(b"[4/4]\n");
        assert_eq!(counts.latest, progress(3));
        counts.feed(b"[4/4] finished\n");
        assert_eq!(counts.latest, progress(4));
    }
}
