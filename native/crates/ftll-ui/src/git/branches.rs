//! Branch and worktree dialogs. A refused checkout or removal reads the affected
//! thread's uncommitted paths independently of the open diff and its selection.
use std::sync::Arc;

use ftll_client::{Outbox, Update};
use ftll_protocol::{Command, DiffKind, Reply, RequestId, ThreadId};
use rune::{TextEdit, Tx};

use super::{Choice, Pending, Picker, Remove, Tab};
use crate::app::State;

#[derive(Debug)]
pub struct Draft {
    pub name: TextEdit,
    pub from: Option<String>,
    pub switch: bool,
}

#[derive(Debug, Default)]
pub struct Edits {
    request: Option<RequestId>,
    pub count: usize,
    pub files: Vec<(String, u32, u32)>,
}

impl Edits {
    pub(super) fn ask(outbox: Option<&Arc<dyn Outbox>>, thread: ThreadId) -> Self {
        Self {
            request: outbox.map(|out| {
                out.send(Command::GitDiff {
                    thread,
                    diff: DiffKind::Uncommitted,
                })
            }),
            ..Self::default()
        }
    }
    pub(super) fn update(&mut self, update: &Update) {
        match update {
            Update::Replied {
                request,
                reply: Reply::Diff { diff },
            } if self.request.as_ref() == Some(request) => {
                self.request = None;
                self.count = diff.files.len();
                self.files = diff
                    .files
                    .iter()
                    .take(20)
                    .map(|f| (f.path.clone(), f.additions, f.deletions))
                    .collect();
            }
            Update::Failed { request, .. } if self.request.as_ref() == Some(request) => self.request = None,
            _ => {}
        }
    }
}

impl Picker {
    pub(super) fn listing(&self) -> bool {
        self.blocked.is_none() && (self.draft.is_none() || self.choosing_base)
    }

    pub(super) fn creatable(&self) -> bool {
        !self.choosing_base && !self.refs.iter().any(|r| r.name == self.query.text.trim())
    }
}

impl State {
    pub(super) fn begin_branch(&mut self) {
        let Some(p) = &mut self.git.picker else { return };
        if p.checkout.is_some() || !p.creatable() {
            return;
        }
        let name = p.query.text.split_whitespace().collect::<Vec<_>>().join("-");
        p.draft = Some(Draft {
            name: TextEdit::new(name),
            from: None,
            switch: true,
        });
    }

    pub(super) fn choose_base(&mut self) {
        let Some(p) = &mut self.git.picker else { return };
        p.choosing_base = true;
        p.cursor = 0;
        p.query = TextEdit::default();
        self.git_refs();
    }

    pub(super) fn select_ref(&mut self, index: usize) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let Some(p) = &mut self.git.picker else { return };
        if p.checkout.is_some()
            || !p.listing()
            || p.answered.as_deref() != Some(p.query.text.trim())
            || p.failed
        {
            return;
        }
        let Some(r) = p.refs.get(index) else {
            self.begin_branch();
            return;
        };
        let target = r.name.clone();
        if let Some(draft) = &mut p.draft {
            draft.from = (!r.current).then_some(target);
            p.choosing_base = false;
        } else if r.current {
            self.close_branch_picker();
        } else {
            let command = Command::GitSwitch {
                thread: thread.clone(),
                branch: target.clone(),
            };
            self.checkout(command, thread, target);
        }
    }

    fn checkout(&mut self, command: Command, thread: ThreadId, target: String) {
        let request = self.git_send(command, Pending::Checkout { thread, target });
        if let Some(picker) = &mut self.git.picker {
            picker.checkout = request;
        }
    }

    pub fn picker_pick(&mut self) {
        let Some(p) = &self.git.picker else { return };
        if p.checkout.is_some() {
            return;
        }
        if p.blocked.is_some() {
            self.git.picker = None;
            self.git.open = true;
            self.git.tab = Tab::Diff;
            self.choose_diff(Choice::Uncommitted);
        } else if p.listing() {
            self.select_ref(p.cursor);
        } else if let Some(draft) = &p.draft
            && let Some(thread) = self.selected.clone()
        {
            let name = draft.name.text.trim().to_owned();
            if name.is_empty() {
                return;
            }
            let command = Command::GitBranchCreate {
                thread: thread.clone(),
                name: name.clone(),
                from: draft.from.clone(),
                stay: !draft.switch,
            };
            self.checkout(command, thread, name);
        }
    }

    pub(super) fn picker_move(&mut self, by: isize, tx: &mut Tx) {
        let Some(p) = &mut self.git.picker else { return };
        if !p.listing() || p.failed || p.query.text.trim() != p.answered.as_deref().unwrap_or_default() {
            return;
        }
        let rows = p.refs.len() + usize::from(p.creatable());
        if rows == 0 {
            return;
        }
        p.cursor = (p.cursor as isize + by).rem_euclid(rows as isize) as usize;
        if p.cursor < p.refs.len() {
            tx.scroll_into_view(format!("branch-{}", p.cursor));
        }
    }

    pub(super) fn confirm_worktree(&mut self) {
        if matches!(self.git.remove, Some(Remove::Ask { .. })) && self.git.remove_folder {
            self.delete_worktree();
        } else {
            self.keep_worktree();
        }
    }
}
