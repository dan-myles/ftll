//! Pull request mentions. One bounded read per open menu. Filtering stays on the device,
//! so typing a title never sends draft text to the forge.

use ftll_protocol::{Command, Reply, RequestId, pulls};

use super::{Asked, Popover};
use crate::app::State;

#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub number: u64,
    pub title: String,
    pub author: Option<String>,
    head: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct References {
    start: usize,
    query: String,
    pub(super) selected: usize,
    pub(super) request: Option<RequestId>,
    pub(super) recent: Vec<Reference>,
    pub(super) shown: Vec<usize>,
    pub(super) failed: bool,
}

impl References {
    pub(super) fn new(start: usize, query: &str) -> Self {
        Self {
            start,
            query: query.into(),
            selected: 0,
            request: None,
            recent: Vec::new(),
            shown: Vec::new(),
            failed: false,
        }
    }

    pub(super) fn loaded(&mut self, rows: &[pulls::Row]) {
        let linked = self.recent.first().map(|r| r.number);
        self.recent.extend(
            rows.iter()
                .filter(|r| Some(r.number) != linked)
                .map(|r| Reference {
                    number: r.number,
                    title: r.title.clone(),
                    author: r.author.clone(),
                    head: r.head.clone(),
                }),
        );
        self.filter();
    }

    fn filter(&mut self) {
        self.selected = 0;
        let needle = self.query.to_lowercase();
        let numeric = needle.bytes().all(|c| c.is_ascii_digit());
        self.shown = self
            .recent
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if numeric {
                    r.number.to_string().starts_with(&needle)
                } else {
                    [&r.title, &r.head]
                        .into_iter()
                        .chain(r.author.as_ref())
                        .any(|s| s.to_lowercase().contains(&needle))
                }
            })
            .map(|(i, _)| i)
            .take(8)
            .collect();
    }
}

impl State {
    pub(super) fn pull_references(&mut self, start: usize, query: &str) {
        if let Popover::Pulls(refs) = &mut self.composer.popover
            && refs.start == start
        {
            refs.query = query.into();
            refs.filter();
            return;
        }
        let Some(project) = self.current_project() else {
            return;
        };
        let mut refs = References::new(start, query);
        if let Some(pr) = self.current_thread().and_then(|t| t.pr.as_ref()) {
            refs.recent.push(Reference {
                number: pr.number,
                title: pr.title.clone(),
                author: None,
                head: pr.head.clone(),
            });
            refs.filter();
        }
        refs.request = self.send(Command::Pulls(pulls::Command::List {
            project,
            filter: pulls::Filter::Open,
            query: String::new(),
            limit: pulls::MAX_LIST,
        }));
        if let Some(id) = &refs.request {
            self.composer.asked.insert(id.clone(), Asked::Pulls);
        } else {
            refs.failed = true;
        }
        self.composer.popover = Popover::Pulls(refs);
    }

    pub(super) fn pull_references_arrived(&mut self, request: &RequestId, reply: Option<&Reply>) {
        if let Popover::Pulls(refs) = &mut self.composer.popover
            && refs.request.as_ref() == Some(request)
        {
            refs.request = None;
            if let Some(Reply::Pulls(pulls::Reply::List { rows, .. })) = reply {
                refs.loaded(rows);
            } else {
                refs.failed = true;
            }
        }
    }

    pub(super) fn insert_pull(&mut self, refs: &References, at: usize) {
        let Some(&index) = refs.shown.get(at) else { return };
        let draft = &mut self.composer.draft;
        let (_, caret) = draft.range();
        if draft
            .text
            .get(refs.start..caret)
            .and_then(|s| s.strip_prefix('#'))
            == Some(refs.query.as_str())
        {
            draft.set_selection(refs.start, caret);
            draft.insert(&format!("#{} ", refs.recent[index].number));
        }
        self.composer.popover = Popover::Closed;
    }
}
