//! The project index. The shell owns the project list. Only a checkout's current branch
//! needs a read from its machine, including for a project with no threads.

use std::collections::{HashMap, HashSet, VecDeque};

use ftll_client::Update;
use ftll_protocol::{Command, MachineId, Project, ProjectId, Reply, RequestId};
use rune::TextEdit;

use crate::State;

mod view;
pub(crate) use view::view;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct Location {
    project: ProjectId,
    machine: Option<MachineId>,
    path: String,
}

fn locations(p: &Project) -> impl Iterator<Item = Location> + '_ {
    let single = p.checkouts.is_empty().then(|| Location {
        project: p.id.clone(),
        machine: None,
        path: p.path.clone(),
    });
    single.into_iter().chain(p.checkouts.iter().map(|c| Location {
        project: p.id.clone(),
        machine: Some(c.machine.clone()),
        path: c.path.clone(),
    }))
}

#[derive(Debug)]
enum Branch {
    Named(String),
    Detached,
    Unavailable,
}

#[derive(Default, Debug)]
pub(crate) struct Index {
    query: TextEdit,
    revision: u64,
    queue: VecDeque<Location>,
    pending: HashMap<RequestId, Option<Location>>,
    branches: HashMap<Location, Branch>,
}

impl State {
    pub(crate) fn open_projects(&mut self) {
        if self.projects_visible() {
            return;
        }
        self.show_thread_pane();
        self.sidebar.menu = None;
        self.organize_zone();
        self.organize.index = Some(Index::default());
        self.refresh_projects();
    }

    pub(crate) fn projects_visible(&self) -> bool {
        self.organize.index.is_some() && crate::home::main_visible(self)
    }

    pub(crate) fn refresh_projects(&mut self) {
        let Some(page) = &mut self.organize.index else {
            return;
        };
        // Keep outstanding reads in the concurrency limit, but discard their stale replies.
        for value in page.pending.values_mut() {
            *value = None;
        }
        page.branches.clear();
        self.sync_projects();
    }

    pub(crate) fn sync_projects(&mut self) {
        let Some(page) = &mut self.organize.index else {
            return;
        };
        page.revision += 1;
        let active: Vec<_> = self
            .store
            .shell
            .projects
            .iter()
            .filter(|p| !p.sidebar.scratch && !p.sidebar.archived)
            .flat_map(locations)
            .collect();
        let wanted: HashSet<_> = active.iter().collect();
        page.branches.retain(|loc, _| wanted.contains(loc));
        for value in page.pending.values_mut() {
            if value.as_ref().is_some_and(|loc| !wanted.contains(loc)) {
                *value = None;
            }
        }
        page.queue = active
            .into_iter()
            .filter(|l| !page.branches.contains_key(l) && !page.pending.values().flatten().any(|p| p == l))
            .collect();
        self.read_checkouts();
    }

    fn read_checkouts(&mut self) {
        let Some(page) = &mut self.organize.index else {
            return;
        };
        while page.pending.len() < 4 {
            let Some(location) = page.queue.pop_front() else {
                break;
            };
            let offline = location
                .machine
                .as_ref()
                .and_then(|id| self.store.fleet.as_ref()?.machine(id))
                .is_some_and(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Offline);
            if let Some(outbox) = &self.outbox
                && !offline
            {
                let request = outbox.send(Command::GitWorktrees {
                    project: location.project.clone(),
                    machine: location.machine.clone(),
                    thread: None,
                });
                page.pending.insert(request, Some(location));
            } else {
                page.branches.insert(location, Branch::Unavailable);
            }
        }
    }

    pub(crate) fn project_branch_reply(&mut self, update: &Update) -> bool {
        let Some(page) = &mut self.organize.index else {
            return false;
        };
        let (request, trees) = match update {
            Update::Replied {
                request,
                reply: Reply::Worktrees { worktrees },
            } => (request, Some(worktrees)),
            Update::Failed { request, .. } => (request, None),
            _ => return false,
        };
        let Some(location) = page.pending.remove(request) else {
            return false;
        };
        if let Some(location) = location {
            // A project may itself be a linked worktree. Git's first row belongs to the main tree.
            let branch = match trees.and_then(|trees| trees.iter().find(|t| t.path == location.path)) {
                Some(tree) => tree.branch.clone().map_or(Branch::Detached, Branch::Named),
                None => Branch::Unavailable,
            };
            page.branches.insert(location, branch);
            page.revision += 1;
        }
        self.read_checkouts();
        trees.is_none()
    }
}

pub(crate) fn scene(s: &mut State, query: &str) {
    s.open_projects();
    if let Some(page) = &mut s.organize.index {
        page.query = TextEdit::new(query);
        for branch in page.branches.values_mut() {
            *branch = Branch::Named("main".into());
        }
    }
}
