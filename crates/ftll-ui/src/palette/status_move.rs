//! A shell status event touches one thread and moves it to the front.
//! Reuse the folded text and adjust the changed thread's search rank.
use ftll_client::{Topic, Update};
use ftll_protocol::{Event, StreamItem, ThreadId};

use super::{Glance, Section, State, other_items, source};
use crate::sidebar::list::Keep;

pub(crate) struct StatusMove {
    id: ThreadId,
    at: usize,
}

impl StatusMove {
    pub(crate) fn before(s: &State, update: &Update, keep: Option<&Keep>) -> Option<Self> {
        if !s.palette.open {
            return None;
        }
        let Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(record),
        } = update
        else {
            return None;
        };
        let Event::ThreadStatusChanged { thread, .. } = &record.event else {
            return None;
        };
        if s.palette.built.as_ref()? != &source(s) || s.store.shell.seq.is_some_and(|seq| record.seq <= seq) {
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
        // Preserve the normal rebuild for changed actions, machines and swarms.
        let Some(mut expected) = s.palette.built.clone() else {
            return;
        };
        expected.shell = s.store.shell.seq;
        expected.layout = s.sidebar.list.changes();
        let others = s.palette.index.len() - s.palette.threads.len();
        if expected != source(s) || s.palette.items[..others] != other_items(s) {
            return;
        }
        let p = &mut s.palette;
        // Archived threads and projects leave gaps in the shell positions.
        let n = p.threads.partition_point(|row| row.at < self.at);
        if let Some(row) = p.threads.get_mut(n).filter(|row| row.at == self.at) {
            let waits = Glance::of(thread).is_some_and(Glance::waits);
            let changed = (row.section == Section::Waiting) != waits;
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
        } else {
            p.threads[..n].iter_mut().for_each(|row| row.at += 1);
        }
        p.built = Some(expected);
        p.reordered = true;
    }
}
