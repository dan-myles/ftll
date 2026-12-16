//! The palette's search: every item's text lowercased once into one buffer,
//! and a fuzzy match over it per keystroke that allocates
//! nothing but the result list, which it reuses.
//!
//! A query matches an item when its characters appear in order. The score favours matches at
//! the start of words, runs of adjacent characters, and a whole word or prefix; recent picks get
//! a small lift. Names come far before details (a thread's project, an action's group): a query
//! shorter than [`DETAIL_FROM`] matches names only, as a run or word initials, and a longer one
//! that reaches into the detail ranks below every match within a name.

use std::ops::Range;

/// The most results a query shows.
pub const LIMIT: usize = 60;

/// Queries this long or longer also match an item's detail.
pub const DETAIL_FROM: usize = 4;

/// What a match within the detail scores at most: below any match within a name.
const DETAIL_CEILING: u32 = 40;

/// One searchable item: where its text sits in the buffer, and how much of it is the name.
#[derive(Debug, Clone)]
struct Entry {
    hay: Range<u32>,
    /// Bytes of `hay` that are the name; the rest is detail (a project, a kind).
    name: u32,
    /// Folded byte mask for the name. Collisions only cost an extra scan.
    name_bytes: u32,
    /// Added to a match's score: recency, or a waiting thread's.
    lift: u32,
}

#[derive(Debug, Default)]
pub struct Index {
    hay: Vec<u8>,
    entries: Vec<Entry>,
}

impl Index {
    pub fn clear(&mut self) {
        self.hay.clear();
        self.entries.clear();
    }

    /// Remove the non-thread suffix. Promotions only reorder entries within the prefix.
    pub(super) fn truncate(&mut self, threads: usize) {
        if let Some(first) = self.entries.get(threads) {
            self.hay.truncate(first.hay.start as usize);
            self.entries.truncate(threads);
        }
    }

    pub(super) fn set_lift(&mut self, i: usize, lift: u32) {
        self.entries[i].lift = lift;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Adds an item with `name` and `detail`; its place is the order of `push` calls.
    pub fn push(&mut self, name: &str, detail: &str, lift: u32) {
        let start = self.hay.len() as u32;
        fold_into(&mut self.hay, name);
        let name_len = self.hay.len() as u32 - start;
        let name_bytes = byte_mask(&self.hay[start as usize..]);
        if !detail.is_empty() {
            self.hay.push(b' ');
            fold_into(&mut self.hay, detail);
        }
        self.entries.push(Entry {
            hay: start..self.hay.len() as u32,
            name: name_len,
            name_bytes,
            lift,
        });
    }

    /// A thread moved to the front. All other ties keep their order.
    /// A change in waiting status adds or removes just that part of its lift.
    pub(super) fn promote(
        &mut self,
        at: usize,
        waiting: Option<bool>,
        query: &[u8],
        hits: &mut Vec<(u32, u32)>,
    ) {
        self.entries[..=at].rotate_right(1);
        match waiting {
            Some(true) => self.entries[0].lift += super::WAITING_LIFT,
            Some(false) => self.entries[0].lift -= super::WAITING_LIFT,
            None if at == 0 => return,
            None => {}
        }
        if query.is_empty() {
            return;
        }
        // A promotion can displace the last visible hit. Keep that hit
        // so reversing the promotion needn't search every title again.
        let cutoff = hits.last().map(|&(score, _)| score);
        hits.retain_mut(|(_, i)| {
            if *i == at as u32 {
                return false;
            }
            if *i < at as u32 {
                *i += 1;
            }
            true
        });
        if let Some(score) = self.match_score(&self.entries[0], query, required_bytes(query)) {
            // Below the previous cutoff an unseen match may rank higher.
            // At the cutoff the thread wins ties because it moved to first.
            if cutoff.is_some_and(|last| score < last) {
                if hits.len() >= LIMIT {
                    return;
                }
                if waiting == Some(false) && hits.len() == LIMIT - 1 {
                    self.search(query, hits);
                    return;
                }
            }
            let insert = hits.partition_point(|&(other, _)| other > score);
            hits.insert(insert, (score, 0));
            hits.truncate(LIMIT + 1);
        }
    }

    /// Exact substring candidates in entry order, restricted to the thread prefix.
    pub(super) fn matching_names<'a>(
        &'a self,
        count: usize,
        query: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        let required = byte_mask(query.as_bytes());
        self.entries[..count]
            .iter()
            .enumerate()
            .filter_map(move |(i, entry)| {
                if entry.name_bytes & required != required {
                    return None;
                }
                let start = entry.hay.start as usize;
                let name = &self.hay[start..start + entry.name as usize];
                let found = match query.as_bytes() {
                    [byte] => name.contains(byte),
                    bytes => name.windows(bytes.len()).any(|w| w == bytes),
                };
                found.then_some(i)
            })
    }

    fn match_score(&self, e: &Entry, query: &[u8], required: u32) -> Option<u32> {
        let hay = &self.hay[e.hay.start as usize..e.hay.end as usize];
        let name = e.name as usize;
        let may_match_name = e.name_bytes & required == required;
        let matched = if query.len() < DETAIL_FROM {
            if !may_match_name {
                return None;
            }
            score(&hay[..name], name, query)
        } else if may_match_name {
            score(hay, name, query)
        } else {
            // Keep the separator so the scorer sees an empty name and the full detail.
            score(&hay[name..], 0, query)
        };
        matched.map(|s| s + e.lift)
    }

    /// The items `query` (already folded with [`fold_into`]) matches, best first, at most
    /// [`LIMIT`], into `out` as `(score, item)`.
    pub fn search(&self, query: &[u8], out: &mut Vec<(u32, u32)>) {
        self.search_in(query, 0..self.entries.len(), out);
    }

    /// Apply the result cap only after narrowing the search to its eligible entries.
    pub(super) fn search_in(
        &self,
        query: &[u8],
        entries: impl Iterator<Item = usize>,
        out: &mut Vec<(u32, u32)>,
    ) {
        out.clear();
        if query.is_empty() {
            return;
        }
        let required = required_bytes(query);
        for i in entries {
            if let Some(score) = self.match_score(&self.entries[i], query, required) {
                out.push((score, i as u32));
            }
        }
        let best = |a: &(u32, u32), b: &(u32, u32)| b.0.cmp(&a.0).then(a.1.cmp(&b.1));
        if out.len() > LIMIT {
            out.select_nth_unstable_by(LIMIT - 1, best);
            out.truncate(LIMIT);
        }
        out.sort_unstable_by(best);
    }
}

/// Appends `text` lowercased, for matching without case.
pub fn fold_into(out: &mut Vec<u8>, text: &str) {
    // Most names are ASCII: lowercase them a byte at a time, without decoding.
    if text.is_ascii() {
        out.extend(text.bytes().map(|b| b.to_ascii_lowercase()));
        return;
    }
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase() as u8);
        } else {
            let mut buf = [0u8; 4];
            for lower in c.to_lowercase() {
                out.extend_from_slice(lower.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
}

fn byte_mask(text: &[u8]) -> u32 {
    // Put the path separator with punctuation. Modulo 32 alone pairs '/' with 'o'.
    text.iter().fold(0, |bits, &b| {
        let slot = if b == b'/' { b'?' } else { b };
        bits | 1_u32.wrapping_shl(u32::from(slot))
    })
}

fn required_bytes(query: &[u8]) -> u32 {
    // A run containing a space can span the separator between name and detail.
    if query.contains(&b' ') {
        0
    } else {
        byte_mask(query)
    }
}

fn starts_word(hay: &[u8], at: usize) -> bool {
    at == 0 || matches!(hay[at - 1], b' ' | b'-' | b'_' | b'/' | b'.' | b':' | b'(')
}

/// How well `query` matches `hay`, or `None` when its characters aren't all in it, in order.
fn score(hay: &[u8], name: usize, query: &[u8]) -> Option<u32> {
    // Even a scattered match needs the first byte with room for the rest.
    // Reject misses here so they don't scan the same title twice.
    let last = hay.len().checked_sub(query.len())?;
    let first = hay[..=last].iter().position(|&b| b == query[0])?;
    // A whole run scores highest, especially at a word start in the name.
    if let Some(at) = find(hay, query, first) {
        let mut s = 1000 + 20 * query.len() as u32;
        if starts_word(hay, at) {
            s += 400;
        }
        if at == 0 {
            s += 300;
            if query.len() == name {
                s += 300;
            }
        }
        if at + query.len() > name {
            s = DETAIL_CEILING;
        }
        return Some(s);
    }
    // Otherwise the characters in order, all within the name, or else all within the detail:
    // never some from each, so "event" doesn't find "Previous thread" by its group's n and t.
    if let Some(s) = scattered(&hay[..name.min(hay.len())], query) {
        return Some(s);
    }
    let detail = hay.get(name + 1..).filter(|detail| !detail.is_empty())?;
    scattered(detail, query).map(|s| s.min(DETAIL_CEILING - 1))
}

/// The characters of `query` in `hay` in order, each at the first place it fits, preferring a
/// word start just ahead.
fn scattered(hay: &[u8], query: &[u8]) -> Option<u32> {
    let mut s: u32 = 100;
    let mut at = 0;
    let mut last: Option<usize> = None;
    for &q in query {
        let rest = &hay[at..];
        let next = rest.iter().position(|&h| h == q)? + at;
        // A word start a little further on reads better than a letter mid-word.
        let pick = if starts_word(hay, next) {
            next
        } else {
            hay[next..hay.len().min(next + 12)]
                .iter()
                .enumerate()
                .find(|&(i, &h)| h == q && starts_word(hay, next + i))
                .map_or(next, |(i, _)| next + i)
        };
        let joined = last.is_some_and(|l| l + 1 == pick);
        // A short query reads as initials or a run, never letters scattered through a word.
        if query.len() < DETAIL_FROM && !joined && !starts_word(hay, pick) {
            return None;
        }
        let mut point = 10;
        if starts_word(hay, pick) {
            point += 30;
        }
        if joined {
            point += 25;
        }
        // Letters far apart read as a worse match than letters close together.
        let gap = pick - last.map_or(0, |l| l + 1);
        s += point;
        s = s.saturating_sub(gap.min(8) as u32);
        last = Some(pick);
        at = pick + 1;
    }
    Some(s)
}

/// The byte ranges of `name` a query matches, for drawing them brighter: the query as one run
/// where it appears whole, else its characters in order, word starts first. Case-insensitive.
pub fn highlights(name: &str, query: &str) -> Vec<Range<usize>> {
    let whole: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    let query: Vec<char> = whole.iter().copied().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = name
        .char_indices()
        .map(|(i, c)| (i, c.to_lowercase().next().unwrap_or(c)))
        .collect();
    let end_of = |k: usize| chars.get(k + 1).map_or(name.len(), |(i, _)| *i);
    let starts = |k: usize| k == 0 || !chars[k - 1].1.is_alphanumeric();
    if let Some(k) = (0..chars.len()).find(|&k| {
        whole.len() <= chars.len() - k && whole.iter().enumerate().all(|(j, q)| chars[k + j].1 == *q)
    }) {
        let run = chars[k].0..end_of(k + whole.len() - 1);
        return std::iter::once(run).collect();
    }
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut k = 0;
    for q in &query {
        let next = (k..chars.len()).find(|&n| chars[n].1 == *q);
        let Some(next) = next else { return Vec::new() };
        let pick = (next..chars.len().min(next + 12))
            .find(|&n| chars[n].1 == *q && starts(n))
            .filter(|_| !starts(next))
            .unwrap_or(next);
        let range = chars[pick].0..end_of(pick);
        match out.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => out.push(range),
        }
        k = pick + 1;
    }
    out
}

/// Look for a whole run, starting at the first occurrence of its first byte.
fn find(hay: &[u8], needle: &[u8], mut at: usize) -> Option<usize> {
    let last = hay.len() - needle.len();
    loop {
        // Many titles share a prefix. Check the last byte before comparing the whole run.
        if hay[at + needle.len() - 1] == needle[needle.len() - 1] && &hay[at..at + needle.len()] == needle {
            return Some(at);
        }
        at += 1;
        at += hay[at..=last].iter().position(|&b| b == needle[0])?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(s: &str) -> Vec<u8> {
        let mut v = Vec::new();
        fold_into(&mut v, s);
        v
    }

    #[test]
    fn word_starts_and_whole_words_rank_first_and_misses_drop() {
        let mut index = Index::default();
        index.push("Fix the sqlite migration", "site", 0);
        index.push("Settings", "Command", 0);
        index.push("Show or hide the sidebar", "Command", 0);
        index.push("Search threads", "Command", 0);
        let mut out = Vec::new();
        index.search(&q("set"), &mut out);
        assert_eq!(out[0].1, 1, "a prefix of the name wins");
        index.search(&q("sth"), &mut out);
        assert_eq!(out[0].1, 3, "Search THreads by word starts");
        index.search(&q("zzz"), &mut out);
        assert!(out.is_empty());
        index.search(&q("SQLITE"), &mut out);
        assert_eq!(out.len(), 1);
        // Short queries look at names only; a longer one reaching a detail ranks under names.
        index.push("Tighten the landing page copy", "marketing-site", 0);
        index.push("Run the migration", "ftll", 0);
        index.search(&q("mig"), &mut out);
        assert_eq!(
            out.iter().map(|o| o.1).collect::<Vec<_>>(),
            [0, 5],
            "not the marketing-site one"
        );
        index.push("New thread in marketing-site", "Project", 0);
        index.search(&q("mig"), &mut out);
        assert!(
            !out.iter().any(|o| o.1 == 6),
            "m…i…g scattered in a word doesn't match"
        );
        index.search(&q("marketing"), &mut out);
        assert_eq!(out.iter().map(|o| o.1).collect::<Vec<_>>(), [6, 4]);
        // A match never takes some letters from the name and the rest from the detail.
        index.push("Previous thread", "Navigation", 0);
        index.search(&q("event"), &mut out);
        assert!(
            !out.iter().any(|o| o.1 == 7),
            "\"event\" isn't prEVious thrEad + Navigation"
        );
        index.search(&q("navgtn"), &mut out);
        assert!(out.iter().any(|o| o.1 == 7), "the detail alone still matches");
        index.search(&q("thread navig"), &mut out);
        assert_eq!(
            out,
            [(DETAIL_CEILING, 7)],
            "a whole phrase can span the separator"
        );
        assert_eq!(
            highlights("Run the migration", "mig"),
            vec![std::ops::Range { start: 8, end: 11 }]
        );
        assert_eq!(
            highlights("Show or hide the sidebar", "hsb"),
            [8..9, 17..18, 21..22]
        );
    }
}
