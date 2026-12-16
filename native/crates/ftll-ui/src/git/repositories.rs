//! Checkouts used by this thread. Layouts are immutable once a thread is created.
//! Project worktrees can open another thread, but a group's private root cannot be reused.
use ftll_client::{Topic, Update};
use ftll_design::theme::brand;
use ftll_protocol::git::{DiffFile, WorktreeInfo};
use ftll_protocol::{Command, DiffKind, ProjectId, Reply, RequestId, StreamItem, ThreadId, WorkspaceChoice};
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, icon, parts, parts::Tone, radius, text};

pub struct Overview {
    thread: ThreadId,
    panel: bool,
    totals: Option<RequestId>,
    trees: Option<RequestId>,
    stale: bool,
    pub(super) counts: Vec<(u32, u32, usize)>,
    pub(super) worktrees: Vec<WorktreeInfo>,
    error: Option<String>,
}

impl State {
    pub fn open_repositories(&mut self) {
        self.git_follow_selection();
        let (Some(thread), Some(project)) = (self.selected.clone(), self.selected_project()) else {
            return;
        };
        let mut page = Overview {
            thread: thread.clone(),
            panel: self.git.open,
            totals: None,
            trees: None,
            stale: false,
            counts: Vec::new(),
            worktrees: Vec::new(),
            error: None,
        };
        // Project requests go to the oldest checkout. Only use that list when the host
        // is unambiguous. On other machines the thread list identifies worktrees by host.
        let single = self
            .store
            .shell
            .projects
            .iter()
            .find(|p| p.id == project)
            .is_some_and(|p| p.checkouts.len() <= 1);
        // A grouped project always creates another private layout. Its only reusable
        // worktrees are ones that already have a thread on this machine.
        if single && self.repositories().is_empty() {
            page.trees = self.send(Command::GitWorktrees { project });
        } else {
            let machine = crate::machines::thread::of_selected(self);
            let mut seen = std::collections::HashSet::new();
            for other in &self.store.shell.threads {
                if other.project == project
                    && other.machine == machine
                    && other.sidebar.shelf != ftll_protocol::sidebar::Shelf::Archived
                    && let Some(w) = other.workspace.as_deref()
                    && w.worktree
                    && w.parked.is_none()
                    && w.repositories.is_empty()
                    && seen.insert(w.path.as_str())
                {
                    page.worktrees.push(WorktreeInfo {
                        path: w.path.clone(),
                        branch: self.store.git.get(&other.id).and_then(|s| s.branch.clone()),
                        head: None,
                        main: false,
                        ours: false,
                    });
                }
            }
        }
        page.totals = self.send(Command::GitDiff {
            thread,
            diff: DiffKind::Uncommitted,
        });
        self.git.overview = Some(page);
        self.git.open = false;
        self.git.menu = None;
    }

    pub fn close_repositories(&mut self) {
        if let Some(page) = self.git.overview.take() {
            self.git.open = page.panel;
            if self.git.open {
                self.git_reload();
            }
        }
    }

    pub(super) fn overview_update(&mut self, update: &Update) {
        let Some(page) = &mut self.git.overview else {
            return;
        };
        if Some(&page.thread) != self.selected.as_ref() {
            return;
        }
        match update {
            Update::Stream {
                topic: Topic::Thread(id),
                item: StreamItem::Git(_),
            } if id == &page.thread => {
                page.stale = true;
            }
            Update::Replied {
                request,
                reply: Reply::Worktrees { worktrees },
            } if page.trees.as_ref() == Some(request) => {
                page.trees = None;
                page.worktrees.clone_from(worktrees);
            }
            Update::Replied {
                request,
                reply: Reply::Diff { diff },
            } if page.totals.as_ref() == Some(request) => {
                page.totals = None;
                let counts = totals(self.repositories(), &diff.files);
                self.git.overview.as_mut().unwrap().counts = counts;
            }
            Update::Failed { request, error, .. }
                if page.totals.as_ref() == Some(request) || page.trees.as_ref() == Some(request) =>
            {
                if page.totals.as_ref() == Some(request) {
                    page.totals = None;
                    page.counts.clear();
                } else {
                    page.trees = None;
                }
                page.error = Some(error.message.clone());
            }
            _ => return,
        }
        if let Some(page) = &mut self.git.overview
            && page.stale
            && page.totals.is_none()
        {
            page.stale = false;
            page.totals = self.outbox.as_ref().map(|out| {
                out.send(Command::GitDiff {
                    thread: page.thread.clone(),
                    diff: DiffKind::Uncommitted,
                })
            });
        }
    }

    fn open_checkout(&mut self, worktree: &WorktreeInfo) {
        let Some(project) = self.selected_project() else {
            return;
        };
        let machine = crate::machines::thread::of_selected(self);
        let existing = self
            .store
            .shell
            .threads
            .iter()
            .find(|t| {
                t.project == project
                    && t.machine == machine
                    && t.sidebar.shelf != ftll_protocol::sidebar::Shelf::Archived
                    && t.workspace.as_deref().map_or(worktree.main, |w| {
                        w.path == worktree.path && w.parked.is_none() && w.repositories.is_empty()
                    })
            })
            .map(|t| t.id.clone());
        if let Some(id) = existing {
            self.git.overview = None;
            self.select(id);
        } else if !self.repositories().is_empty() {
            // The other thread may have closed while the page was open.
            self.open_repositories();
        } else {
            self.git.overview = None;
            let on = machine.map_or(ftll_protocol::placement::Place::Auto, |machine| {
                ftll_protocol::placement::Place::Machine { machine }
            });
            let workspace = if worktree.main {
                WorkspaceChoice::Local
            } else {
                WorkspaceChoice::Worktree {
                    path: worktree.path.clone(),
                }
            };
            self.create_thread_in(project, on, workspace);
        }
    }
}

fn totals(layout: &[ftll_protocol::git::Repository], files: &[DiffFile]) -> Vec<(u32, u32, usize)> {
    let mut counts = vec![(0, 0, 0); layout.len().max(1)];
    for file in files {
        let index = if layout.is_empty() {
            0
        } else if let Some(index) = layout.iter().position(|m| {
            file.path
                .strip_prefix(&m.folder)
                .is_some_and(|path| path.starts_with('/'))
        }) {
            index
        } else {
            continue;
        };
        let (added, removed, files) = &mut counts[index];
        *added += file.additions;
        *removed += file.deletions;
        *files += 1;
    }
    counts
}

fn name(s: &State, project: &ProjectId) -> String {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .map_or_else(|| project.to_string(), |p| p.name.clone())
}

fn checkout(th: &Theme, tree: &WorktreeInfo, current: bool, i: usize) -> El {
    let branch = tree
        .branch
        .as_deref()
        .or(tree.head.as_deref())
        .unwrap_or_else(|| tree.path.rsplit('/').next().unwrap_or(&tree.path));
    let action = if current {
        text::line(th, localized!(th, "Current", "Actual"), text::TURN_META)
            .key(format!("worktree-current-{i}"))
            .px(8.)
            .py(3.)
            .radius(radius::EXCERPT)
            .border(1., th.line)
            .color(th.ink3)
    } else {
        let tree = tree.clone();
        theme::button(th, &format!("worktree-open-{i}"), th.tr("Open"), Tone::Secondary)
            .radius(brand::RADIUS_CARD)
            .on_press(move |s: &mut State| s.open_checkout(&tree))
    };
    row()
        .w_full()
        .h(68.)
        .border_sides(glass::TOP, th.line)
        .center_y()
        .gap(13.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, branch, text::TURN_TITLE).color(th.ink))
                .child(text::clipped(th, tree.path.clone(), text::TURN_DETAIL).color(th.ink3)),
        )
        .child(action)
}

pub fn view(s: &State, th: &Theme, page: &Overview, width: f32) -> El {
    let status = s.git_status();
    let machine = crate::machines::thread::of_selected(s).map_or_else(
        || th.tr("This Mac").to_owned(),
        |m| crate::machines::name_of(s, &m),
    );
    let compact = width < 690.;
    let mut heading = row().center_y().w_full().gap(12.).child(
        col()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .gap(6.)
            .child(
                text::clipped(
                    th,
                    localized!(th, "Repositories", "Repositorios"),
                    brand::PAGE_TITLE,
                )
                .color(th.ink),
            )
            .child(
                text::para(
                    th,
                    localized!(th, "Checkouts used by this thread", "Copias que usa este hilo"),
                    text::REPLY,
                )
                .color(th.ink3),
            ),
    );
    let add = || {
        theme::button(th, "repositories-add", th.tr("Add repository"), Tone::Secondary)
            .radius(brand::RADIUS_CARD)
            .on_press(|s: &mut State| {
                if let Some(project) = s.selected_project() {
                    s.git.overview = None;
                    s.add_repository_for_new_threads(project);
                }
            })
    };
    let mut body = col().w_full().max_w(836.).gap(27.).pt(50.).pb(32.);
    if !compact {
        heading = heading.child(add());
    }
    body = body.child(
        heading.child(
            parts::icon_button(th, &icon::X, th.tr("Close"))
                .key("repositories-close")
                .on_press(State::close_repositories),
        ),
    );
    if compact {
        body = body.child(row().child(add()));
    }
    let mut table = col().w_full();
    if !compact {
        let label = |value: &str| text::line(th, value.to_owned(), text::TURN_DETAIL).color(th.ink3);
        table = table.child(
            row()
                .w_full()
                .gap(15.)
                .h(42.)
                .center_y()
                .child(label(th.tr("Repository")).grow(1.))
                .child(label(th.tr("Branch")).w(210.))
                .child(label(th.tr("Changes")).w(132.))
                .child(label(th.tr("Machine")).w(115.)),
        );
    }
    for i in 0..s.repositories().len().max(1) {
        let member = s.repositories().get(i);
        let Some(project) = member.map(|m| m.project.clone()).or_else(|| s.selected_project()) else {
            continue;
        };
        let branch = status
            .and_then(|st| match member {
                Some(m) => st
                    .checkouts
                    .iter()
                    .find(|c| c.folder == m.folder && c.repo)
                    .and_then(|c| c.branch.as_deref().or(c.head.as_deref())),
                None => st.branch.as_deref().or(st.head.as_deref()),
            })
            .unwrap_or("…");
        let change = match page.counts.get(i) {
            Some((0, 0, 0)) => {
                text::line(th, localized!(th, "Clean", "Sin cambios"), text::ACTIVITY).color(th.ink3)
            }
            Some((0, 0, n)) => text::line(
                th,
                localized!(th, "{n} changed", "{n} modificados"),
                text::ACTIVITY,
            )
            .color(th.ink3),
            Some((added, removed, _)) => crate::thread::diff::counts(th, *added, *removed),
            None => text::line(
                th,
                if page.totals.is_some() {
                    "…"
                } else {
                    th.tr("Not available")
                },
                text::ACTIVITY,
            )
            .color(th.ink3),
        };
        let repo = text::clipped(th, name(s, &project), text::ACTIVITY).color(th.ink);
        let branch = text::clipped(th, branch, brand::CODE).color(th.ink);
        let machine = text::clipped(th, machine.clone(), text::ACTIVITY).color(th.ink);
        let line = if compact {
            col()
                .w_full()
                .gap(6.)
                .py(12.)
                .child(
                    row()
                        .w_full()
                        .gap(12.)
                        .child(repo.grow(1.).shrink())
                        .child(machine.shrink()),
                )
                .child(
                    row()
                        .w_full()
                        .gap(12.)
                        .child(branch.grow(1.).shrink())
                        .child(change),
                )
        } else {
            row()
                .w_full()
                .h(59.)
                .gap(15.)
                .center_y()
                .child(repo.grow(1.).shrink().min_w(0.))
                .child(branch.w(210.))
                .child(change.w(132.))
                .child(machine.w(115.))
        };
        table = table.child(
            line.key(format!("repository-row-{i}"))
                .border_sides(glass::TOP, th.line),
        );
    }
    body = body.child(table);
    if let Some(message) = &page.error {
        body = body.child(text::para(th, message.clone(), text::ACTIVITY).color(th.fail));
    }
    let mut trees = col().w_full();
    if let Some(st) = status {
        if st.checkouts.is_empty() {
            let here = WorktreeInfo {
                path: st.workspace.clone(),
                branch: st.branch.clone(),
                head: st.head.clone(),
                main: !st.worktree,
                ours: false,
            };
            trees = trees.child(checkout(th, &here, true, 0));
        } else {
            for (i, member) in st.checkouts.iter().enumerate() {
                let here = WorktreeInfo {
                    path: format!("{}/{}", st.workspace, member.folder),
                    branch: member.branch.clone(),
                    head: member.head.clone(),
                    main: false,
                    ours: true,
                };
                trees = trees.child(checkout(th, &here, true, i));
            }
        }
    }
    for (i, tree) in page.worktrees.iter().enumerate() {
        if status.is_some_and(|st| st.workspace != tree.path) {
            trees = trees.child(checkout(th, tree, false, i));
        }
    }
    body = body.child(
        col()
            .w_full()
            .gap(12.)
            .child(text::line(th, th.tr("Worktrees"), brand::SECTION).color(th.ink))
            .child(trees),
    );
    col()
        .key("repositories-page")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .px(24.)
        .items_center()
        .scroll(Default::default())
        .child(body)
}
