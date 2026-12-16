//! A shell status event touches one thread and moves it to the front.
//! Reuse the folded text and adjust the changed thread's search rank.
use ftll_client::{Topic, Update};
use ftll_protocol::{Event, StreamItem, ThreadId};

use super::{Glance, Section, State, other_items, source, thread_source};
use crate::sidebar::list::Keep;

pub(crate) struct StatusMove {
    id: ThreadId,
    at: usize,
}

impl StatusMove {
    pub(crate) fn before(s: &State, update: &Update, keep: Option<&Keep>) -> Option<Self> {
        let Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(record),
        } = update
        else {
            return None;
        };
        let Event::ThreadStatusChanged {
            thread,
            activity: None,
            ..
        } = &record.event
        else {
            return None;
        };
        if s.palette.indexed? != thread_source(s) || s.store.shell.seq.is_some_and(|seq| record.seq <= seq) {
            return None;
        }
        let at = keep
            .map(Keep::position)
            .or_else(|| s.store.shell.threads.iter().position(|t| &t.id == thread))?;
        Some(Self {
            id: thread.clone(),
            at,
        })
    }

    pub(crate) fn after(self, s: &mut State) {
        let Some(thread) = s.store.shell.threads.first().filter(|t| t.id == self.id) else {
            return;
        };
        // While closed only the thread prefix matters. Actions are checked again on open.
        let now = thread_source(s);
        let keep_results = s.palette.open
            && s.palette.built.as_ref().is_some_and(|built| {
                let mut expected = built.clone();
                expected.threads = now;
                let others = s.palette.index.len() - s.palette.threads.len();
                expected == source(s) && s.palette.items[..others] == other_items(s)
            });
        let p = &mut s.palette;
        // Archived threads and projects leave gaps in the shell positions.
        let n = p.threads.partition_point(|row| row.at < self.at);
        if let Some(row) = p.threads.get_mut(n).filter(|row| row.at == self.at) {
            let waits = Glance::of(thread).is_some_and(Glance::waits);
            let was_waiting = row.section == Section::Waiting;
            let changed = was_waiting != waits;
            row.section = if waits { Section::Waiting } else { Section::Threads };
            p.index
                .promote(n, changed.then_some(waits), &p.folded, &mut p.hits);
            for i in p.recent_rows.iter_mut().flatten() {
                if *i == n {
                    *i = 0;
                } else if *i < n {
                    *i += 1;
                }
            }
            p.threads[n].at = 0;
            p.threads[..n].iter_mut().for_each(|row| row.at += 1);
            p.threads[..=n].rotate_right(1);
            // Only waiting rows ahead of the promoted thread move down.
            let before = p.waiting_rows.partition_point(|&i| i < n);
            for i in &mut p.waiting_rows[..before] {
                *i += 1;
            }
            if changed {
                if waits {
                    p.waiting_rows.insert(0, 0);
                } else {
                    p.waiting_rows.remove(before);
                }
            } else if waits && n != 0 {
                p.waiting_rows[..=before].rotate_right(1);
                p.waiting_rows[0] = 0;
            }
        } else {
            p.threads[..n].iter_mut().for_each(|row| row.at += 1);
        }
        p.indexed = Some(now);
        if keep_results && let Some(built) = &mut p.built {
            built.threads = now;
        } else {
            p.built = None;
        }
        p.reordered = true;
    }
}
