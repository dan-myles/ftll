//! A page of repositories. Only ask for branches while their rows are on this page.

use std::collections::{HashMap, HashSet};

use crate::State;
use ftll_client::Update;
use ftll_protocol::{Command, LogId, Project, ProjectId, Reply, RequestId, Seq};
use rune::{Key, KeyEvent, TextEdit, Tx};

mod view;
pub(crate) use view::page;

const PAGE: usize = 24;
const READS: usize = 2;

#[derive(Debug, Default)]
pub(crate) struct Projects {
    log: Option<LogId>,
    seq: Option<Seq>,
    search: TextEdit,
    query: String,
    start: usize,
    matches: Vec<usize>,
    count: usize,
    machines: usize,
    activity: HashMap<ProjectId, Activity>,
    pending: HashMap<RequestId, (ProjectId, String)>,
    branches: HashMap<ProjectId, Option<String>>,
}

#[derive(Debug, Default)]
struct Activity {
    threads: usize,
    last: Option<i64>,
}

impl Projects {
    fn index(&mut self, s: &State) {
        let shell = &s.store.shell;
        self.seq = shell.seq;
        self.activity.clear();
        for thread in &shell.threads {
            let row = self.activity.entry(thread.project.clone()).or_default();
            row.threads += 1;
            row.last = row.last.max(Some(thread.updated_at));
        }
        let mut machines = HashSet::new();
        self.count = 0;
        for p in &shell.projects {
            if !p.sidebar.archived && !p.sidebar.scratch {
                self.count += 1;
                machines.extend(p.checkouts.iter().map(|c| &c.machine));
            }
        }
        self.machines = machines.len();
        self.filter(s);
    }

    fn filter(&mut self, s: &State) {
        let projects = &s.store.shell.projects;
        self.query.clone_from(&self.search.text);
        let needle = self.query.trim().to_lowercase();
        self.matches = projects
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (!p.sidebar.scratch
                    && (needle.is_empty()
                        || p.name.to_lowercase().contains(&needle)
                        || p.repo
                            .as_ref()
                            .is_some_and(|r| r.as_str().to_lowercase().contains(&needle))
                        || p.checkouts.iter().any(|c| {
                            crate::machines::name_of(s, &c.machine)
                                .to_lowercase()
                                .contains(&needle)
                        })))
                .then_some(i)
            })
            .collect();
        self.matches.sort_by_key(|&i| {
            let side = &projects[i].sidebar;
            (side.archived, std::cmp::Reverse(side.archived_at))
        });
        self.start = self.start.min(self.matches.len().saturating_sub(1) / PAGE * PAGE);
    }

    fn visible<'a>(&'a self, s: &'a State) -> impl Iterator<Item = &'a Project> {
        self.matches
            .iter()
            .skip(self.start)
            .take(PAGE)
            .filter_map(|&i| s.store.shell.projects.get(i))
    }

    fn request_branches(&mut self, s: &mut State) {
        if s.outbox.is_none() {
            return;
        }
        while self.pending.len() < READS {
            let next = self
                .visible(s)
                .find(|p| {
                    !p.sidebar.archived
                        && p.git != Some(false)
                        && !self.branches.contains_key(&p.id)
                        && !self.pending.values().any(|(id, _)| id == &p.id)
                })
                .map(|p| (p.id.clone(), p.path.clone()));
            let Some((project, path)) = next else { break };
            let Some(request) = s.send(Command::GitWorktrees {
                project: project.clone(),
            }) else {
                break;
            };
            self.pending.insert(request, (project, path));
        }
    }
}

impl State {
    pub(crate) fn all_projects(&mut self) {
        self.close_settings();
        self.close_machines();
        self.close_feedback();
        self.close_pulls();
        self.swarms.open = false;
        self.hub.open = None;
        self.hub.automations.open = false;
        self.close_entry();
        self.git.open = false;
        self.sidebar.menu = None;
        self.organize_zone();
        let mut page = Projects {
            log: self.store.log.clone(),
            ..Default::default()
        };
        page.index(self);
        page.request_branches(self);
        self.organize.projects = Some(page);
    }

    pub(crate) fn projects_update(&mut self, update: &Update) -> bool {
        let Some(page) = &mut self.organize.projects else {
            return false;
        };
        let (request, result) = match update {
            Update::Replied {
                request,
                reply: Reply::Worktrees { worktrees },
            } => (request, Some(worktrees)),
            Update::Failed { request, .. } => (request, None),
            _ => return false,
        };
        let Some((id, path)) = page.pending.remove(request) else {
            return false;
        };
        if page.log == self.store.log
            && self
                .store
                .shell
                .projects
                .iter()
                .any(|p| p.id == id && p.path == path)
        {
            let branch = result
                .and_then(|trees| trees.iter().find(|w| w.main))
                .and_then(|w| w.branch.clone());
            page.branches.insert(id, branch);
        }
        result.is_none()
    }
}

pub(crate) fn poll(s: &mut State) -> bool {
    let Some(mut page) = s.organize.projects.take() else {
        return false;
    };
    if page.log != s.store.log
        || s.sidebar.settings
        || s.machines.open
        || s.feedback.open
        || s.swarms.open
        || s.pulls.open.is_some()
        || s.hub.open.is_some()
        || s.hub.automations.open
        || s.queue.open.is_some()
    {
        return true;
    }
    let changed = page.seq != s.store.shell.seq;
    let searched = page.search.text != page.query;
    if searched {
        page.start = 0;
    }
    if changed {
        page.index(s);
    } else if searched {
        page.filter(s);
    }
    page.request_branches(s);
    s.organize.projects = Some(page);
    changed || searched
}

pub(crate) fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.organize.projects.is_none() || s.modal_sheet() || s.palette.open || s.sidebar.menu.is_some() {
        return false;
    }
    match &key.key {
        Key::Escape => s.organize.projects = None,
        Key::Command('f') if key.mods.cmd => tx.focus("projects-search", false),
        Key::Text(t) if key.mods.cmd && t.eq_ignore_ascii_case("f") => tx.focus("projects-search", false),
        _ => return false,
    }
    true
}

pub(crate) fn scene(s: &mut State) {
    crate::scenes::streaming(s);
    super::scenes::pin_clock(s);
    let mut sample = s.store.shell.projects[0].clone();
    s.store.shell.projects.clear();
    for (i, name) in ["ftll", "rune", "boat", "orbit"].into_iter().enumerate() {
        let id: ProjectId = ["p-ftll", "p-site", "p-boat", "p-orbit"][i].into();
        sample.id = id;
        sample.name = name.into();
        sample.path = format!("/work/{name}");
        sample.checkouts = vec![ftll_protocol::placement::Checkout {
            machine: if i == 1 { "studio" } else { "stapler" }.into(),
            path: sample.path.clone(),
        }];
        sample.sidebar.archived = i == 3;
        sample.sidebar.archived_at = (i == 3).then_some(super::scenes::NOW - 3 * 86_400_000);
        s.store.shell.projects.push(sample.clone());
    }
    for t in &mut s.store.shell.threads {
        t.updated_at = super::scenes::NOW - if t.project.0 == "p-ftll" { 0 } else { 480_000 };
    }
    s.all_projects();
    let page = s.organize.projects.as_mut().unwrap();
    for p in &s.store.shell.projects {
        page.branches.insert(p.id.clone(), Some("main".into()));
    }
}
