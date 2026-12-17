//! Swarms: a project's hub on the commander, as the app shows it (`docs/COMMANDER.md` §3.3). The
//! user's word is swarm; no copy here says hub, PM or captain.
//!
//! - A project with its hub on is one row in the sidebar's Swarms section
//!   ([`crate::sidebar::orchestrators`]), filled here from the commander's `subscribe_hub` stream.
//! - The project workspace opens the full overview or the orchestrator's chat with a
//!   resizable overview on its right.
//! - A project's menu starts or stops its swarm. Stopping keeps its data and threads.
//! - Over the chat, tabs switch it with the swarm's [`memory`] (H2).
//!
//! Every change is a `hub.*` command; what changed comes back on the stream.

// Artifacts (H5)
use crate::i18n::Translate;
pub mod artifacts;
// Automations
pub mod automation;
// Board
pub mod board;
// Dreaming (H8)
pub mod dreams;
pub mod keys;
// Memory (H2)
pub mod memory;
pub mod notify;
// Outbox and the decision queue
pub mod outbox;
pub mod overview;
pub mod scenes;
// Hub finish (H11)
mod activity;
pub mod settings;
pub mod threads;
pub mod turn;
pub(crate) mod workspace;

#[cfg(test)]
mod tests;

use ftll_protocol::hub::{self, AlertKind, Hub, HubState};
use ftll_protocol::{Command, ProjectId, ThreadStatus};
use rune::{El, row};

use crate::app::State;
use crate::sidebar::orchestrators::Orchestrator;
use crate::theme::{Status, Theme, glass, motion, parts, size, space, text};

/// The overview's width beside the chat: about a fifth of the window, from the sidebar's own width
/// at 1180 to 340 at 1440 and wider, so the chat keeps the transcript's measure.
pub fn overview_width(window: f32) -> f32 {
    (window * 0.23).round().clamp(size::SIDEBAR, 340.0)
}

/// The overview is on the chat's right. Reserve space for the composer even
/// when the user drags it to the widest position.
fn split_limit(s: &State, window: f32) -> f32 {
    (window - s.side_width() - 388.).clamp(size::SIDEBAR, 712.)
}

pub fn split_width(s: &State, window: f32) -> f32 {
    let limit = split_limit(s, window);
    let preferred = if s.hub.memory.open || s.hub.board.shown || s.hub.batches.open.is_some() {
        overview_width(window)
    } else {
        (window - s.side_width() - 486.).min(614.)
    };
    s.hub.split.unwrap_or(preferred).clamp(size::SIDEBAR, limit)
}

/// The same grip resizes a left-hand index or the right-hand overview.
const GRIP: f32 = 6.0;

pub(crate) fn split_grip(th: &Theme, width: f32, window: f32, right: bool) -> El {
    rune::el()
        .key("hub-split-grip")
        .role("separator")
        .label(th.tr("Drag to resize the overview"))
        .absolute(if right { 0. } else { width - GRIP }, 0.)
        .w(GRIP)
        .h_full()
        .hit()
        .cursor(rune::Cursor::ResizeColumn)
        .on_drag(
            move |s: &mut State, d: &mut rune::Drag, _: &mut rune::Tx| match d.phase {
                rune::Phase::Down => d.data = width,
                rune::Phase::Move => {
                    let max = split_limit(s, window);
                    let delta = if right { -d.dx } else { d.dx };
                    s.hub.split = Some((d.data + delta).clamp(size::SIDEBAR, max).round());
                }
                rune::Phase::Up => {}
            },
        )
}

/// What the swarm page holds between frames.
#[derive(Debug, Default)]
pub struct HubUi {
    workspace: workspace::Page,
    /// The project whose swarm page shows in the main column.
    pub open: Option<ProjectId>,
    /// Wakes (`hub-wake-<id>`) and wake turns (`wake-<item>`) shown with all their events.
    pub expanded: std::collections::HashSet<String>,
    /// The project a menu runs a swarm action for, while it runs ([`keys`]).
    pub target: Option<ProjectId>,
    /// Whether each swarm waited on you when the notifier last looked ([`notify`]).
    pub seen: std::collections::HashMap<ProjectId, bool>,
    // Automations
    /// The Automations screen and its editor ([`automation`]).
    pub automations: automation::AutomationsUi,
    // Memory (H2)
    pub memory: memory::MemoryUi,
    // Board
    /// The Board tab and what it asks the commander for ([`board`]).
    pub board: board::BoardUi,
    // Artifacts (H5)
    pub artifacts: artifacts::ArtifactsUi,
    // Dreaming (H8)
    pub dreams: dreams::DreamsUi,
    // Named swarms (H7)
    /// The named swarm whose page shows on this frame instead, and its sheet and tabs.
    pub captains: crate::captains::CaptainsUi,
    // Batches (H10)
    /// The open batch's view, the start sheet, and the report read.
    pub batches: crate::captains::swarm::BatchUi,
    // Hub finish (H11)
    /// The Threads tab ([`threads`]).
    pub threads: threads::ThreadsUi,
    /// The orchestrator's chat shows every turn, not only what is for you.
    pub all_activity: bool,
    /// A swarm row being dragged in the sidebar: from and to, among the project swarms.
    pub drag: Option<(usize, usize)>,
    /// The overview's width beside the chat, once the user dragged the split.
    pub split: Option<f32>,
}

impl State {
    /// The hub of `project`, as the commander last said.
    pub fn hub_of(&self, project: &ProjectId) -> Option<&Hub> {
        self.store.hubs.get(project)
    }

    /// Folds the commander's hubs into the sidebar's swarm rows, hides their orchestrators'
    /// threads from the Threads section, and keeps an open swarm page on its current chat.
    pub(crate) fn hub_sync(&mut self) {
        // Memory (H2)
        self.memory_sync();
        // Dreaming (H8)
        self.dreams_sync();
        // Artifacts (H5)
        self.artifacts_sync();
        let hubs = &self.store.hubs;
        // Hub finish (H11): in the order the user dragged them, then the rest by name.
        let mut on: Vec<&Hub> = hubs.hubs.iter().filter(|hub| hub.enabled).collect();
        on.sort_by_cached_key(|hub| (hub.rank.is_none(), hub.rank, project_name(self, &hub.project)));
        self.orchestrators = on.into_iter().map(|hub| orchestrator(self, hub)).collect();
        self.sidebar.hidden = hubs
            .hubs
            .iter()
            .flat_map(|hub| hub.sessions.iter().chain(hub.pm.iter()).cloned())
            .collect();
        // Named swarms (H7): their rows and chats too, and their page follows its own chat.
        self.captains_sync();
        // Batches (H10): the open batch's report, and a batch just launched.
        self.batches_sync();
        if self.hub.captains.open.is_some() {
            return;
        }
        // A fresh session (a rotation) takes over the chat of an open page.
        let Some(project) = self.hub.open.clone() else {
            return;
        };
        let Some(pm) = self.hub_of(&project).and_then(|hub| hub.pm.clone()) else {
            return;
        };
        if self.selected.as_ref() != Some(&pm) {
            self.select(pm);
            self.hub.open = Some(project);
        }
    }

    // Hub finish (H11)
    /// Recounts each project swarm's unread threads, as a shell change may move them.
    pub(crate) fn swarm_unread_sync(&mut self) {
        if self.orchestrators.is_empty() {
            return;
        }
        let counts: Vec<Option<u32>> = self
            .orchestrators
            .iter()
            .map(|o| {
                if o.captain.is_some() {
                    return None;
                }
                let hub = self.store.hubs.get(&ProjectId(o.id.clone()))?;
                Some(orchestrator(self, hub).unread)
            })
            .collect();
        for (o, count) in self.orchestrators.iter_mut().zip(counts) {
            if let Some(count) = count {
                o.unread = count;
            }
        }
    }

    /// Opens `project`'s swarm page, its orchestrator's chat beside the overview.
    pub fn open_hub(&mut self, project: ProjectId) {
        self.hub.workspace = workspace::Page::Chat;
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        self.machines.open = false;
        // Pull requests (N3)
        self.close_pulls();
        // Named swarms (H7): the project's own swarm, not a named one.
        self.hub.captains.open = None;
        // Automations: the swarm's page takes the column from their screen.
        self.hub.automations.open = false;
        // Settings and providers: one screen in the main column at a time.
        self.sidebar.settings = false;
        // Memory (H2): another swarm's page starts on its chat.
        if self.hub.memory.project.as_ref() != Some(&project) {
            self.hub.memory = memory::MemoryUi::default();
        }
        // Artifacts (H5): and not on its artifacts.
        if self.hub.artifacts.project.as_ref() != Some(&project) {
            self.hub.artifacts.shown = false;
        }
        if let Some(pm) = self.hub_of(&project).and_then(|hub| hub.pm.clone()) {
            self.select(pm);
        } else {
            self.deselect();
        }
        self.hub.open = Some(project.clone());
        // Opening an unstarted swarm normally shows Start. An issue can still
        // open its board explicitly without starting any agents.
        if self.hub_of(&project).is_some_and(|hub| !hub.enabled) {
            self.hub.board.shown = false;
        }
        self.board_opened(&project);
    }

    /// Starts a swarm for `project` and opens its page.
    pub fn start_swarm(&mut self, project: ProjectId) {
        let command = Command::Hub(hub::Command::Enable {
            project: project.clone(),
            goal: None,
            machine: None,
        });
        if self.send(command).is_some() {
            self.open_hub(project);
        }
    }

    /// Stops `project`'s swarm. Its data and threads stay; starting it again picks them up.
    pub fn stop_swarm(&mut self, project: ProjectId) {
        self.send(Command::Hub(hub::Command::Disable { project }));
    }

    fn pause_swarm(&mut self, project: ProjectId, paused: bool, expected_revision: u64) {
        self.send(Command::Hub(hub::Command::Pause {
            project,
            paused,
            expected_revision,
        }));
    }

    /// The palette resumes one hold at a time. A manual hold never clears an alert.
    pub fn resume_swarm(&mut self, project: ProjectId) {
        if let Some(hub) = self.hub_of(&project)
            && hub.paused
        {
            let revision = hub.pause_revision;
            self.pause_swarm(project, false, revision);
        } else {
            self.reset_swarm(project);
        }
    }

    /// Lets a swarm the circuit breaker stopped run again.
    fn reset_swarm(&mut self, project: ProjectId) {
        self.send(Command::Hub(hub::Command::Reset { project }));
    }

    // Hub finish (H11)
    /// Whether the open chat is a swarm orchestrator's, read "For me".
    pub(crate) fn chat_focus(&mut self) {
        let focus = !self.hub.all_activity
            && self
                .selected
                .as_ref()
                .is_some_and(|thread| self.store.hubs.is_pm(thread));
        self.transcript.timeline.set_focus(focus);
    }

    /// Puts the sidebar's project swarms in `order`. The rows move when the commander says so.
    pub fn reorder_swarms(&mut self, order: Vec<ProjectId>) {
        self.send(Command::Hub(hub::Command::Reorder { projects: order }));
    }

    /// Shows every turn of the orchestrator's chat (`true`), or only what is for you.
    pub fn show_all_activity(&mut self, all: bool) {
        self.hub.all_activity = all;
        self.chat_focus();
        self.transcript.epoch += 1;
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }

    /// `thread`'s model became `model`: when it is a swarm's orchestrator, the swarm's model is that
    /// now, so its next session starts on it.
    pub fn swarm_model_chosen(&mut self, thread: &ftll_protocol::ThreadId, model: &str) {
        let Some(project) = self
            .store
            .hubs
            .hubs
            .iter()
            .find(|hub| hub.enabled && hub.pm.as_ref() == Some(thread))
            .map(|hub| hub.project.clone())
        else {
            return;
        };
        self.send(Command::Hub(hub::Command::Configure {
            project,
            settings: hub::Settings {
                model: Some(model.to_owned()),
                ..hub::Settings::default()
            },
        }));
    }

    /// Asks the swarm's orchestrator to look now.
    pub fn wake_swarm(&mut self, project: ProjectId) {
        self.send(Command::Hub(hub::Command::Wake { project }));
    }
}

/// Its agents waiting on you (an approval or a question).
fn asking(hub: &Hub) -> usize {
    hub.workers
        .iter()
        .filter(|w| matches!(w.status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput))
        .count()
}

/// Everything in a swarm that waits on you: its agents asking, and (Board) what on its Board only
/// you can settle. Its row, its page and the one count of what waits on you all read this.
pub fn waiting(hub: &Hub) -> usize {
    asking(hub) + hub.board.waiting as usize
}

/// A swarm's state in one mark and word, the same wherever it shows: its sidebar row, its page's
/// head and the top bar. Amber only for what waits on you: a tripped brake, or an agent asking.
pub fn display(hub: &Hub) -> (Status, &'static str) {
    let stopped = hub.alert.as_ref().filter(|alert| alert.kind.stops());
    match (hub.state, stopped) {
        (HubState::Off, _) => (Status::Offline, "Stopped"),
        (_, Some(alert)) if alert.kind == AlertKind::Failures => (Status::Waiting, "Stopped, waiting on you"),
        (_, Some(_)) | (HubState::Waiting, None) => (Status::Waiting, "Paused"),
        _ if waiting(hub) > 0 => (Status::Waiting, "Waiting on you"),
        _ if hub.paused => (Status::Idle, "Paused"),
        (HubState::Working, None) => (Status::Running, "Working"),
        (HubState::Starting, None) => (Status::Idle, "Starting"),
        (HubState::Idle, None) => (Status::Idle, "Idle"),
    }
}

pub(crate) fn project_name(s: &State, project: &ProjectId) -> String {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .map_or_else(|| project.to_string(), |p| p.name.clone())
}

/// One swarm as its sidebar row shows it.
fn orchestrator(s: &State, hub: &Hub) -> Orchestrator {
    let name = project_name(s, &hub.project);
    // Hub finish (H11): its orchestrator's and agents' threads with replies you haven't read.
    let unread = hub
        .pm
        .iter()
        .chain(hub.workers.iter().map(|w| &w.thread))
        .filter(|id| s.store.shell.thread(id).is_some_and(|t| t.sidebar.unread))
        .count();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (status, _) = display(hub);
    Orchestrator {
        id: hub.project.to_string(),
        name,
        goal: hub.settings.goal.clone().unwrap_or_default(),
        agents: count(hub.workers.len()),
        waiting: count(waiting(hub)),
        paused: hub.alert.as_ref().is_some_and(|alert| alert.kind.stops()),
        running: status == Status::Running,
        // Named swarms (H7)
        captain: None,
        // Hub finish (H11)
        unread: count(unread),
    }
}

/// The top bar's title row while a swarm's page shows: its name, and its state as the page and
/// its row show it.
pub fn bar_title(s: &State, th: &Theme) -> El {
    // Named swarms (H7)
    if s.open_captain_page().is_some() {
        return crate::captains::view::bar_title(s, th);
    }
    let Some(project) = &s.hub.open else {
        return rune::el();
    };
    let name = project_name(s, project);
    let edit = project.clone();
    let mark = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .and_then(|p| {
            p.sidebar.icon.map(|icon| {
                crate::organize::identity::mark(
                    Some(icon),
                    crate::organize::identity::color(th, p.sidebar.color),
                )
            })
        });
    let fallback = if s.hub.board.shown { "Board" } else { "Starting" };
    let (status, word) = s.hub_of(project).map_or((Status::Idle, fallback), display);
    let word = th.tr(word);
    row()
        .key("hub-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(
            crate::theme::motion::hover(
                row()
                    .key("hub-edit-identity")
                    .role("button")
                    .label(th.tr("Edit project name and icon"))
                    .hit()
                    .focusable(true)
                    .center_y()
                    .gap(space::X2)
                    .shrink()
                    .h(size::CONTROL)
                    .radius(crate::theme::radius::CONTROL)
                    .children(mark)
                    .child(
                        text::clipped(
                            th,
                            localized!(th, "{name} swarm", "Enjambre de {name}"),
                            text::UI_STRONG,
                        )
                        .color(th.ink)
                        .shrink(),
                    )
                    .child(crate::theme::icon::small(
                        &crate::theme::icon::CHEVRON_DOWN,
                        th.ink3,
                    )),
                th.hover,
            )
            .on_press(move |s: &mut State| s.edit_identity(edit.clone())),
        )
        .child(
            row()
                .key("hub-title-state")
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, word, text::UI).color(th.ink2)),
        )
        // Hub finish (H11): over the orchestrator's chat, what it shows.
        .children(chat_filter_shown(s, project).then(|| {
            row()
                .key("hub-filter-slot")
                .grow(1.0)
                .justify_end()
                .center_y()
                .child(parts::segmented_on(
                    th,
                    "hub-filter",
                    &[th.tr("For me"), th.tr("All activity")],
                    usize::from(s.hub.all_activity),
                    |s: &mut State, i| s.show_all_activity(i == 1),
                ))
        }))
}

// Hub finish (H11)
/// About how wide the chat column is: the window less the sidebar and the overview.
fn chat_width(s: &State, project: &ProjectId, window: f32) -> f32 {
    let overview = if artifacts_open(s, project) {
        0.0
    } else {
        split_width(s, window)
    };
    window - s.side_width() - overview
}

/// Whether the page shows its orchestrator's chat, so the chat's filter applies.
fn chat_filter_shown(s: &State, project: &ProjectId) -> bool {
    s.hub_of(project)
        .is_some_and(|hub| hub.enabled && hub.pm.is_some() && s.selected == hub.pm)
        && !s.viewing_project_overview()
        && !s.hub.threads.shown
        && !s.hub.board.shown
        // Batches (H10): nor while a batch's view takes the column.
        && s.batch_shown(project, &ftll_protocol::swarm::Owner::Project).is_none()
        && !memory_open(s, project)
        && !artifacts_open(s, project)
}

/// What the swarm page keeps beside its chat in a window `window` wide: the overview or
/// artifact index column, or 0 on any other page. A docked side panel leaves the chat its room
/// after this column.
pub fn beside(s: &State, window: f32) -> f32 {
    if let Some(c) = s.open_captain_page() {
        return crate::captains::view::beside(s, c, window);
    }
    let Some(project) = &s.hub.open else { return 0.0 };
    if s.viewing_project_overview() || s.hub.threads.shown || memory_open(s, project) || s.board_hides_chat()
    {
        return 0.;
    }
    if artifacts_open(s, project) {
        return if artifacts::view::index_shown(s, window) {
            artifacts::view::INDEX
        } else {
            0.0
        };
    }
    split_width(s, window)
}

/// The project workspace, with an optional panel beside the selected tab.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    // Named swarms (H7): a named swarm's page on this frame.
    if s.open_captain_page().is_some() {
        return crate::captains::view::view(s, th, window);
    }
    let Some(project) = &s.hub.open else {
        return crate::thread::view(s, th, window);
    };
    // Issue tasks can exist before the project has a swarm or an overview.
    if s.board_hides_chat() && !s.hub_of(project).is_some_and(|hub| hub.enabled) {
        return board::view::view(s, th, project);
    }
    if let Some(hub) = s.hub_of(project) {
        if !hub.enabled {
            return start(s, th, project);
        }
        if s.viewing_project_overview()
            || s.hub.threads.shown
            || memory_open(s, project)
            || s.board_hides_chat()
        {
            let body = if s.board_hides_chat() {
                motion::screen(board::view::view(s, th, project))
            } else if memory_open(s, project) {
                motion::screen(memory::view(s, th))
            } else if s.hub.threads.shown {
                // The scroll surface meets the selected rule. Only the
                // heading and rows fade in when the split closes.
                motion::cut(threads::view(s, th, project))
            } else {
                motion::screen(workspace::view(s, th, hub))
            };
            return rune::col()
                .key("hub")
                .role("main")
                .label(th.tr("Swarm"))
                .grow(1.)
                .shrink()
                .w_full()
                .h(0.)
                .child(memory::tabs(s, th, window.0 - s.side_width()))
                .child(body);
        }
    }
    let right = !artifacts_open(s, project)
        && !memory_open(s, project)
        && !s.hub.board.shown
        && s.batch_shown(project, &ftll_protocol::swarm::Owner::Project)
            .is_none();
    let panel = (!artifacts_open(s, project) || artifacts::view::index_shown(s, window.0)).then(|| {
        let (column, width) = if artifacts_open(s, project) {
            (artifacts::view::list(s, th), artifacts::view::INDEX)
        } else {
            (overview::view(s, th, project), split_width(s, window.0))
        };
        let resizable = !artifacts_open(s, project);
        // Chat opens its overview on the right. A batch or an index
        // replaces it on the left without flying across the transcript.
        let column = if right && !th.reduced_motion {
            column
                .transition(rune::Transition::offset(motion::RISE, 0.).combined(rune::Transition::opacity()))
                .transition_motion(motion::GLIDE, rune::Anim::INSTANT)
                .motion_intent(rune::MotionIntent::CUT)
        } else {
            motion::screen(column)
        };
        column
            .w(width)
            .h_full()
            .border_sides(if right { glass::LEFT } else { glass::RIGHT }, th.line)
            // Drag the inner edge to resize the panel.
            .children(resizable.then(|| split_grip(th, width, window.0, right)))
    });
    let body = motion::page(th, rune::col().key("hub-chat"))
        .grow(1.0)
        .shrink()
        .w(0.0)
        .h_full()
        // Memory (H2) and Board: Chat, Memory and Board tabs over a started swarm.
        .children(
            (s.hub_of(project).is_some_and(|h| h.enabled) && !artifacts::view::full_studio(s))
                .then(|| memory::tabs(s, th, chat_width(s, project, window.0))),
        )
        // Give a newly opened conversation its full contrast straight away.
        .child(motion::page(
            th,
            if let Some(batch) = s.batch_shown(project, &ftll_protocol::swarm::Owner::Project) {
                // Batches (H10)
                crate::captains::swarm::view(s, th, batch)
            } else if artifacts_open(s, project) {
                // Artifacts (H5)
                artifacts::view::view(s, th, window.0)
            } else if s.selected.is_some() {
                crate::thread::view(s, th, window)
            } else {
                rune::col()
                    .key("hub-chat-waiting")
                    .grow(1.0)
                    .w_full()
                    .center()
                    .child(
                        crate::theme::text::para(
                            th,
                            th.tr(
                                "The orchestrator's chat opens once a machine with this project is online.",
                            ),
                            crate::theme::text::UI,
                        )
                        .color(th.ink3),
                    )
            },
        ));
    let root = row()
        .key("hub")
        .role("main")
        .label(th.tr("Swarm"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0);
    if right {
        root.child(body).children(panel)
    } else {
        root.children(panel).child(body)
    }
}

// Artifacts (H5)
/// Whether `project`'s page shows its Artifacts tab.
fn artifacts_open(s: &State, project: &ProjectId) -> bool {
    s.hub.artifacts.shown
        && s.hub.artifacts.project.as_ref() == Some(project)
        && s.hub_of(project).is_some_and(|h| h.enabled)
}

/// Whether `project`'s page shows its Memory tab (H2).
fn memory_open(s: &State, project: &ProjectId) -> bool {
    s.hub.memory.open
        && s.hub.memory.project.as_ref() == Some(project)
        && s.hub_of(project).is_some_and(|h| h.enabled)
}

/// A swarm set up but never started: what it does, and the one way to begin.
fn start(s: &State, th: &Theme, project: &ProjectId) -> El {
    use ftll_design::theme::brand::{geist, palette};
    let p = palette(th);
    let name = project_name(s, project);
    let project = project.clone();
    rune::col()
        .key("hub-start-state")
        .grow(1.)
        .w_full()
        .h(0.)
        .center()
        .gap(16.)
        .pb(40.)
        .px(32.)
        .fill(p.background)
        .child(
            text::para(
                th,
                localized!(th, "Start a swarm for {name}", "Inicia un enjambre para {name}"),
                geist(30., 480., 45.),
            )
            .color(p.foreground),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Describe the work. FTLL routes each task to an available agent and machine.",
                    "Describe el trabajo. FTLL asigna cada tarea a un agente y un equipo disponibles."
                ),
                geist(15., 400., 23.),
            )
            .color(p.muted_foreground),
        )
        .child(
            crate::theme::button(th, "hub-start", th.tr("Start swarm"), parts::Tone::Primary)
                .on_press(move |s: &mut State| s.start_swarm(project.clone())),
        )
}
