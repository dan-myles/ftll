//! A swarm's Memory (unit H2): the tab beside its orchestrator's chat. The commander keeps the
//! files and every revision (`ftll_protocol::hub::memory`); this asks for them with `memory.*`
//! and draws them. Words the user sees: **Rules** (`INSTRUCTIONS.md`), **Notes** (`MEMORY.md`),
//! **Facts**, **Topics**, **Journal** (`episodic/`), **Your requests** and **Proposed habits**.
//!
//! - The reader takes the full workspace. The picked file
//!   renders as the transcript renders Markdown, with its History: each revision, what it
//!   changed, and Revert.
//! - Requests close and reopen here, and habits are kept, dismissed or promoted into the rules,
//!   each as the user.
//! - A reply is used only while it still answers what shows: the same project, the same file.
//!   The hub's memory summary moving (an agent wrote) reads the list and the open file again.

use crate::i18n::Translate;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use ftll_client::Update;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::hub::memory::{
    self as wire, Actor, File, Habit, HabitAction, HabitState, Revision, Section, Summary, UserRequest,
};
use ftll_protocol::{Command, ErrorCode, ProjectId, Reply, RequestId};
use rune::{El, ScrollSpec, TextEdit, col, row, text_input};

use super::overview::{ago, heading};

pub mod scenes;
mod sheets;
pub(crate) use sheets::{on_key, overlay};
#[cfg(test)]
mod tests;

use crate::app::State;
use crate::theme::parts::{self, PanelTab, Tone};
use crate::theme::{self, Theme, glass, icon, motion, radius, size, space, text};

const MEASURE: f32 = 940.;

/// What the list has picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    File(String),
    Files,
    Requests,
    Habits,
    // Dreaming (H8)
    Dreams,
}

impl Default for Pick {
    fn default() -> Self {
        Pick::File(wire::RULES.to_owned())
    }
}

/// The project's memory as the last listing gave it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub summary: Summary,
    pub files: Vec<File>,
    pub requests: Vec<UserRequest>,
    pub habits: Vec<Habit>,
}

/// A file's text at one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub path: String,
    pub revision: u64,
    pub text: String,
}

/// What a request in flight asked, to know whether its answer still fits.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    List(ProjectId),
    Read(ProjectId, String),
    History(ProjectId, String),
    Diff(ProjectId, String, u64),
    /// A change: its answer reads what it touched again.
    Change(ProjectId),
    /// The editor's save of a file.
    Save(ProjectId, String),
    Habit(ProjectId),
}

/// A file open in the editor: where it started, so a save says which revision it builds on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub path: String,
    /// The revision the edit started from, sent as `expected_revision`.
    pub base: u64,
    pub saving: bool,
    /// The file changed since the edit started: the save waits on the user's choice.
    pub conflict: bool,
    /// Compare the full files instead of just the block that differs.
    pub full: bool,
}

/// What the Memory tab holds between frames.
#[derive(Debug, Default)]
pub struct MemoryUi {
    /// The tab shows instead of the chat.
    pub open: bool,
    /// The project whose memory this holds.
    pub project: Option<ProjectId>,
    pub listing: Option<Listing>,
    /// The memory summary revision the listing was asked at.
    pub seen: Option<u64>,
    pub pick: Pick,
    pub file: Option<Shown>,
    /// History shows for the picked file.
    pub history: bool,
    pub revisions: Vec<Revision>,
    /// The revision picked in the history, and what it changed.
    pub revision: Option<u64>,
    pub diff: Option<(u64, String)>,
    asked: HashMap<RequestId, Asked>,
    pub error: Option<String>,
    /// The editor, while a file is being edited, and its text.
    pub editing: Option<Editing>,
    pub draft: TextEdit,
    habit: Option<sheets::HabitEditor>,
}

/// Whether the user edits `path` here: every file but the journal, which agents keep.
pub fn editable(path: &str) -> bool {
    !matches!(wire::check_path(path), Ok(Section::Journal) | Err(_))
}

impl MemoryUi {
    /// Motion (A1): whether `request` is a change or a save of the memory, not a read.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        matches!(
            self.asked.get(request),
            Some(Asked::Change(_) | Asked::Save(..) | Asked::Habit(_))
        )
    }
}

impl State {
    fn memory_ask(&mut self, command: wire::Command, asked: Asked) {
        if let Some(id) = self.send(Command::Memory(command)) {
            let requests = &mut self.hub.memory.asked;
            // Reopening the same file must not revive a late error or an old history.
            if !matches!(asked, Asked::Change(_)) {
                requests.retain(|_, prior| std::mem::discriminant(prior) != std::mem::discriminant(&asked));
            }
            requests.insert(id, asked);
        } else if matches!(asked, Asked::Save(..)) {
            if let Some(editing) = &mut self.hub.memory.editing {
                editing.saving = false;
            }
            self.hub.memory.error = self.notice.take();
        }
    }

    /// Shows the open swarm's Memory tab, reading its memory.
    pub fn open_memory(&mut self) {
        let Some(project) = self.hub.open.clone() else {
            return;
        };
        let memory = &mut self.hub.memory;
        memory.open = true;
        if memory.project.as_ref() != Some(&project) {
            *memory = MemoryUi {
                open: true,
                project: Some(project.clone()),
                ..MemoryUi::default()
            };
        }
        // Dreaming (H8): an ended dream shows its card on the visit after it ended.
        self.dreams_visit(&project);
        self.memory_refresh();
    }

    /// Whether the open swarm page shows its Memory tab, so its chat (and anything live in it)
    /// is hidden.
    pub(crate) fn memory_hides_chat(&self) -> bool {
        let memory = &self.hub.memory;
        memory.open && self.hub.open.is_some() && memory.project == self.hub.open
    }

    /// Back to the orchestrator's chat.
    pub fn open_chat(&mut self) {
        self.hub.workspace = super::workspace::Page::Chat;
        self.hub.memory.open = false;
    }

    /// Reads the listing, the picked file and its history (when shown) again.
    fn memory_refresh(&mut self) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        self.hub.memory.seen = self.hub_of(&project).map(|hub| hub.memory.revision);
        self.memory_ask(
            wire::Command::List {
                project: project.clone(),
            },
            Asked::List(project.clone()),
        );
        if let Pick::File(path) = self.hub.memory.pick.clone() {
            self.memory_ask(
                wire::Command::Read {
                    project: project.clone(),
                    path: path.clone(),
                    revision: None,
                },
                Asked::Read(project.clone(), path.clone()),
            );
            if self.hub.memory.history {
                self.memory_ask(
                    wire::Command::History {
                        project: project.clone(),
                        path: path.clone(),
                    },
                    Asked::History(project, path),
                );
            }
        }
    }

    /// On each hub snapshot: an open Memory tab whose project's memory moved reads it again, and
    /// a page that moved to another swarm drops what it held.
    pub(crate) fn memory_sync(&mut self) {
        let open = self.hub.open.clone();
        let memory = &mut self.hub.memory;
        if memory.project.is_some() && memory.project != open {
            *memory = MemoryUi::default();
            return;
        }
        if !memory.open {
            return;
        }
        let Some(project) = memory.project.clone() else {
            return;
        };
        let now = self.hub_of(&project).map(|hub| hub.memory.revision);
        if now.is_some() && now != self.hub.memory.seen {
            self.memory_refresh();
        }
    }

    /// Picks what the reader shows.
    pub fn memory_pick(&mut self, pick: Pick) {
        let memory = &mut self.hub.memory;
        if memory.pick == pick {
            if memory.history {
                self.memory_toggle_history();
            }
            return;
        }
        if memory.editing.as_ref().is_some_and(|edit| edit.saving)
            || memory.habit.as_ref().is_some_and(|edit| edit.saving)
        {
            return;
        }
        memory.pick = pick;
        memory.habit = None;
        memory.editing = None;
        memory.file = None;
        memory.history = false;
        memory.revisions.clear();
        memory.revision = None;
        memory.diff = None;
        memory.error = None;
        self.memory_refresh();
    }

    /// Opens the picked file in the editor, from the revision it shows.
    pub fn memory_edit(&mut self) {
        let memory = &mut self.hub.memory;
        let Some(file) = memory.file.as_ref().filter(|f| editable(&f.path)) else {
            return;
        };
        memory.draft = TextEdit::new(file.text.clone());
        memory.history = false;
        memory.error = None;
        memory.editing = Some(Editing {
            path: file.path.clone(),
            base: file.revision,
            saving: false,
            conflict: false,
            full: false,
        });
    }

    /// Leaves the editor, dropping the edit.
    pub fn memory_cancel_edit(&mut self) {
        if !self.hub.memory.editing.as_ref().is_some_and(|edit| edit.saving) {
            self.hub.memory.editing = None;
            self.hub.memory.error = None;
        }
    }

    /// Saves the edit as the user, on the revision it started from. After a conflict, `mine`
    /// keeps it over the version shown now: the user chose, so it builds on that one.
    pub fn memory_save(&mut self, mine: bool) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        let current = self
            .hub
            .memory
            .file
            .as_ref()
            .map(|f| (f.path.clone(), f.revision));
        let Some(editing) = self.hub.memory.editing.as_mut() else {
            return;
        };
        if editing.saving || (editing.conflict && !mine) {
            return;
        }
        if mine {
            match current {
                Some((path, revision)) if path == editing.path && revision > editing.base => {
                    editing.base = revision;
                    editing.conflict = false;
                }
                _ => return,
            }
        }
        editing.saving = true;
        let (path, base) = (editing.path.clone(), editing.base);
        let text = self.hub.memory.draft.text.clone();
        self.memory_ask(
            wire::Command::Write {
                project: project.clone(),
                path: path.clone(),
                text,
                expected_revision: base,
            },
            Asked::Save(project, path),
        );
    }

    /// Shows the picked file's history, or the file again.
    pub fn memory_toggle_history(&mut self) {
        let memory = &mut self.hub.memory;
        memory.history = !memory.history;
        memory.revision = None;
        memory.diff = None;
        if memory.history {
            self.memory_refresh();
        }
    }

    /// Shows what `revision` of the picked file changed.
    pub fn memory_pick_revision(&mut self, revision: u64) {
        let (Some(project), Pick::File(path)) =
            (self.hub.memory.project.clone(), self.hub.memory.pick.clone())
        else {
            return;
        };
        self.hub.memory.revision = Some(revision);
        self.hub.memory.diff = None;
        self.memory_ask(
            wire::Command::Diff {
                project: project.clone(),
                path: path.clone(),
                revision,
            },
            Asked::Diff(project, path, revision),
        );
    }

    /// Makes the picked file what it was at `revision`, from the revision it is at now.
    pub fn memory_revert(&mut self, revision: u64) {
        let (Some(project), Pick::File(path)) =
            (self.hub.memory.project.clone(), self.hub.memory.pick.clone())
        else {
            return;
        };
        let Some(expected) = self.hub.memory.file.as_ref().map(|f| f.revision) else {
            return;
        };
        self.memory_ask(
            wire::Command::Revert {
                project: project.clone(),
                path,
                revision,
                expected_revision: expected,
            },
            Asked::Change(project),
        );
    }

    pub fn memory_habit(&mut self, habit: u32, action: HabitAction) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        self.memory_ask(
            wire::Command::Habit {
                project: project.clone(),
                habit,
                action,
            },
            Asked::Change(project),
        );
    }

    pub fn memory_request(&mut self, request: u32, open: bool) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        self.memory_ask(
            wire::Command::RequestSet {
                project: project.clone(),
                request,
                open,
            },
            Asked::Change(project),
        );
    }

    /// Answers to `memory.*`, used only while they fit what the tab shows.
    pub(crate) fn memory_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.hub.memory.asked.remove(request) else {
            return;
        };
        let memory = &mut self.hub.memory;
        let project = memory.project.clone();
        let picked = match &memory.pick {
            Pick::File(path) => Some(path.clone()),
            _ => None,
        };
        let fits = match &asked {
            Asked::Habit(p) => Some(p) == project.as_ref() && memory.habit.as_ref().is_some_and(|h| h.saving),
            Asked::List(p) | Asked::Change(p) => Some(p) == project.as_ref(),
            Asked::Save(p, path) => {
                Some(p) == project.as_ref() && memory.editing.as_ref().is_some_and(|e| &e.path == path)
            }
            Asked::Read(p, path) => Some(p) == project.as_ref() && Some(path) == picked.as_ref(),
            Asked::History(p, path) => {
                memory.history && Some(p) == project.as_ref() && Some(path) == picked.as_ref()
            }
            Asked::Diff(p, path, revision) => {
                Some(p) == project.as_ref()
                    && Some(path) == picked.as_ref()
                    && memory.revision == Some(*revision)
            }
        };
        if !fits {
            return;
        }
        let reply = match outcome {
            Ok(Reply::Memory(reply)) => reply.clone(),
            Ok(_) => return,
            Err(error) if matches!(asked, Asked::Habit(_)) => {
                if let Some(editor) = &mut memory.habit {
                    editor.saving = false;
                    editor.error = Some(error.message.clone());
                }
                self.memory_refresh();
                return;
            }
            Err(error) if matches!(asked, Asked::Save(..)) => {
                // The editor keeps the text; a conflict waits on the user's choice.
                let conflict = error.code == ErrorCode::Conflict;
                if let Some(editing) = memory.editing.as_mut() {
                    editing.saving = false;
                    editing.conflict |= conflict;
                }
                memory.error = (!conflict).then(|| error.message.clone());
                if conflict {
                    self.memory_refresh();
                }
                return;
            }
            Err(error) => {
                let conflict = error.code == ErrorCode::Conflict;
                memory.error = Some(if conflict {
                    language
                        .tr("This changed somewhere else first. It shows as it is now.")
                        .to_owned()
                } else {
                    error.message.clone()
                });
                if conflict {
                    self.memory_refresh();
                }
                return;
            }
        };
        match reply {
            wire::Reply::Listing {
                summary,
                files,
                requests,
                habits,
                ..
            } => {
                if matches!(asked, Asked::Habit(_)) {
                    memory.habit = None;
                    memory.error = None;
                }
                if memory
                    .listing
                    .as_ref()
                    .is_some_and(|l| l.summary.revision > summary.revision)
                {
                    return;
                }
                memory.listing = Some(Listing {
                    summary,
                    files,
                    requests,
                    habits,
                });
                // A change's answer: what it touched reads again.
                if matches!(asked, Asked::Change(_)) {
                    memory.error = None;
                    self.memory_refresh();
                }
            }
            wire::Reply::File {
                path, revision, text, ..
            } => {
                // A newer answer never gives way to an older one.
                let newer = memory
                    .file
                    .as_ref()
                    .is_none_or(|f| f.path != path || revision >= f.revision);
                if newer {
                    memory.file = Some(Shown { path, revision, text });
                }
            }
            wire::Reply::History { revisions, .. } => memory.revisions = revisions,
            wire::Reply::Diff { revision, patch, .. } => memory.diff = Some((revision, patch)),
            wire::Reply::Written { .. } => {
                if matches!(asked, Asked::Save(..)) {
                    memory.editing = None;
                }
                memory.error = None;
                memory.revision = None;
                memory.diff = None;
                self.memory_refresh();
            }
        }
    }
}

/// The tab strip over the swarm page's right column: Chat and Memory.
pub fn tabs(s: &State, th: &Theme, width: f32) -> El {
    let mut specs = vec![
        PanelTab {
            key: "swarm-chat",
            name: "Chat",
            icon: &icon::MESSAGES_SQUARE,
        },
        // Hub finish (H11)
        PanelTab {
            key: "swarm-threads",
            name: th.tr("Threads"),
            icon: &icon::ROWS_2,
        },
        PanelTab {
            key: "swarm-memory",
            name: th.tr("Memory"),
            icon: &icon::FILE_TEXT,
        },
        // Board
        PanelTab {
            key: "swarm-board",
            name: th.tr("Board"),
            icon: &icon::LIST_TREE,
        },
        // Artifacts (H5)
        PanelTab {
            key: "swarm-artifacts",
            name: th.tr("Artifacts"),
            icon: &icon::FILES,
        },
    ];
    specs.push(PanelTab {
        key: "swarm-overview",
        name: th.tr("Overview"),
        icon: &icon::ROWS_2,
    });
    specs.push(PanelTab {
        key: "swarm-automations",
        name: th.tr("Automations"),
        icon: &icon::CLOCK,
    });
    // Artifacts (H5)
    let batch = s.hub.open.as_ref().is_some_and(|project| {
        s.batch_shown(project, &ftll_protocol::swarm::Owner::Project)
            .is_some()
    });
    // Motion (A1): an open batch is a place, a crumb at the strip's end the lit pill moves to;
    // any other tab leaves it.
    if batch {
        specs.push(PanelTab {
            key: "swarm-batch",
            name: th.tr("Batch"),
            icon: &icon::LIST_TREE,
        });
    }
    let on = if batch {
        7
    } else if s.viewing_project_overview() {
        5
    } else if s.artifacts_hide_chat() {
        4
    } else if s.hub.board.shown {
        3
    } else if s.hub.memory.open {
        2
    } else {
        // Hub finish (H11)
        usize::from(s.hub.threads.shown)
    };
    // Artifacts (H5): the tabs beside a docked right panel name only the open one.
    // Hub finish (H11): or the chat column is too narrow for five names (a wide split).
    let compact = s.git.open || width < TABS_FULL * th.text_scale.max(1.);
    let wire = |tab: El, n| match n {
        0 => tab.on_press(|s: &mut State| {
            s.close_batch();
            s.close_artifacts();
            s.show_board(false);
            s.show_threads(false);
            s.open_chat();
        }),
        // Hub finish (H11)
        1 => tab.on_press(|s: &mut State| {
            s.close_batch();
            s.show_threads(true);
        }),
        2 => tab.on_press(|s: &mut State| {
            s.close_batch();
            s.close_artifacts();
            s.show_board(false);
            s.show_threads(false);
            s.open_memory();
        }),
        // Board
        3 => tab.on_press(State::open_swarm_board),
        // Artifacts (H5)
        4 => tab.on_press(|s: &mut State| {
            s.close_batch();
            s.show_board(false);
            s.show_threads(false);
            s.open_artifacts();
        }),
        5 => tab.on_press(State::show_project_overview),
        6 => tab.on_press(|s: &mut State| s.open_automations(s.hub.open.clone())),
        // Motion (A1): the open batch's crumb; it is where you are.
        _ => tab,
    };
    let strip = if compact {
        parts::panel_tabs(th, &specs, on, true, wire)
    } else {
        let p = ftll_design::theme::brand::palette(th);
        let mut strip = row().role("tablist").gap(22.).center_y();
        for n in [5, 1, 2, 3, 4, 6, 0, 7] {
            let Some(spec) = specs.get(n) else { continue };
            let selected = on == n;
            let tab = row()
                .key(format!("panel-tab-{}", spec.key))
                .role("tab")
                .label(spec.name)
                .checked(selected)
                .hit()
                .focusable(true)
                .h(54.)
                .center_y()
                .child(
                    text::line(
                        th,
                        spec.name,
                        ftll_design::theme::brand::geist(14., if selected { 550. } else { 400. }, 21.),
                    )
                    .color(if selected {
                        p.foreground
                    } else {
                        p.muted_foreground
                    }),
                );
            let tab = if selected {
                tab.border_sides([0., 0., 2., 0.], p.foreground)
            } else {
                motion::hover(tab, p.accent)
            };
            // Only the batch crumb joins an existing strip. The permanent
            // labels must already be readable when the compact strip goes.
            let tab = wire(tab, n);
            strip = strip.child(if n == 7 {
                motion::between(tab)
            } else {
                motion::cut(tab)
            });
        }
        strip
    }
    .key("hub-tabs");
    // The full strip and the compact icon strip have different tab orders.
    let strip = motion::cut(
        row()
            .key(if compact {
                "hub-tabs-compact"
            } else {
                "hub-tabs-full"
            })
            .child(strip),
    );
    // Opening chat replaces the wide strip with one beside the overview.
    // Clear the old labels before either column can draw underneath.
    motion::cut(row().key("hub-tabs-head"))
        .w_full()
        .h(if compact { size::BAR } else { 54. })
        .px(if compact { space::X2 } else { 24. })
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(strip)
        // Board: what on it waits on you.
        .children(super::board::view::waiting(s, th))
}

// Hub finish (H11)
/// The chat column's width the five tabs need with their names.
const TABS_FULL: f32 = 740.0;

/// The words for who made a revision.
fn by(actor: Actor) -> &'static str {
    match actor {
        Actor::User => "you",
        Actor::Pm => "the orchestrator",
        Actor::Captain => "a captain",
        Actor::Worker => "an agent",
        Actor::Errand => "an errand",
        Actor::Dream => "a dream",
        Actor::System => "FTLL",
    }
}

/// A file's name in the list: its stem.
fn stem(path: &str) -> &str {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    name.strip_suffix(".md").unwrap_or(name)
}

/// The words a file goes by in the reader's head.
fn title(th: &Theme, path: &str) -> String {
    match wire::check_path(path) {
        Ok(Section::Rules) => th.tr("Rules").into(),
        Ok(Section::Notes) => th.tr("Notes").into(),
        _ => stem(path).to_owned(),
    }
}

fn pick_row(th: &Theme, key: String, label: &str, selected: bool, tail: Option<El>, pick: Pick) -> El {
    parts::nav_row(th, label, selected, tail)
        .key(key)
        .on_press(move |s: &mut State| s.memory_pick(pick.clone()))
}

fn files(s: &State, th: &Theme) -> Vec<El> {
    let listing = s.hub.memory.listing.as_ref();
    let mut rows = vec![reader_head(
        th,
        th.tr("Files"),
        th.tr("Facts, topics and journal entries").into(),
        None,
    )];
    let files = listing.map(|l| l.files.as_slice()).unwrap_or_default();
    for (section, name, glyph) in [
        (Section::Facts, th.tr("Facts"), &icon::FILE_TEXT),
        (Section::Topics, th.tr("Topics"), &icon::LIST_TREE),
        (Section::Journal, th.tr("Journal"), &icon::CLOCK),
    ] {
        let of: Vec<&File> = files.iter().filter(|f| f.section == section).collect();
        rows.push(heading(
            th,
            &format!("memory-{}", name.to_lowercase()),
            glyph,
            name,
            Some(of.len()),
        ));
        if of.is_empty() {
            rows.push(
                row()
                    .w_full()
                    .h(size::ROW)
                    .px(space::X2)
                    .center_y()
                    .child(text::line(th, th.tr("None yet"), text::UI).color(th.ink3)),
            );
        }
        for file in of {
            rows.push(pick_row(
                th,
                format!("memory-file-{}", file.path),
                stem(&file.path),
                false,
                None,
                Pick::File(file.path.clone()),
            ));
        }
    }
    rows
}

pub(crate) fn tab(th: &Theme, key: String, name: &str, selected: bool) -> El {
    let p = palette(th);
    let mut tab = row()
        .key(key)
        .role("tab")
        .label(name.to_owned())
        .checked(selected)
        .hit()
        .focusable(true)
        .h(54.)
        .center_y()
        .child(
            text::line(
                th,
                name.to_owned(),
                brand::geist(14., if selected { 550. } else { 400. }, 21.),
            )
            .color(if selected {
                p.foreground
            } else {
                p.muted_foreground
            }),
        );
    if selected {
        tab = tab.child(parts::selected_rule("memory-rule", p.foreground));
    }
    motion::hover(tab.press_fill(th.select), p.accent)
}

fn navigation(s: &State, th: &Theme) -> El {
    let memory = &s.hub.memory;
    let mut strip = row()
        .key("memory-list")
        .role("tablist")
        .label(th.tr("Memory"))
        .w_full()
        .gap(24.)
        .flex_wrap()
        .border_sides(glass::BOTTOM, palette(th).border);
    let active = match &memory.pick {
        Pick::File(_) if memory.history => "history",
        Pick::File(p) if p == wire::RULES => "rules",
        Pick::File(p) if p == wire::NOTES => "notes",
        Pick::File(_) | Pick::Files => "files",
        Pick::Habits => "habits",
        Pick::Dreams => "dreams",
        Pick::Requests => "requests",
    };
    for (key, name, pick) in [
        ("rules", th.tr("Rules"), Pick::default()),
        ("notes", th.tr("Notes"), Pick::File(wire::NOTES.into())),
        ("history", th.tr("History"), Pick::default()),
        ("habits", th.tr("Habits"), Pick::Habits),
        ("dreams", th.tr("Dreams"), Pick::Dreams),
        ("files", th.tr("Files"), Pick::Files),
        ("requests", th.tr("Your requests"), Pick::Requests),
    ] {
        let item = tab(th, format!("memory-{key}"), name, key == active);
        strip = strip.child(item.on_press(move |s: &mut State| {
            if key == "history" {
                if !matches!(s.hub.memory.pick, Pick::File(_)) {
                    s.memory_pick(Pick::default());
                }
                if !s.hub.memory.history {
                    s.memory_toggle_history();
                }
            } else {
                s.memory_pick(pick.clone());
            }
        }));
    }
    strip
}

/// The reader's head: what shows, where it stands, and the one action it has.
pub(super) fn reader_head(th: &Theme, name: &str, meta: String, action: Option<El>) -> El {
    row()
        .key("memory-head")
        .w_full()
        .pt(30.)
        .pb(21.)
        .gap(space::X3)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(text::clipped(th, name.to_owned(), brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(th, meta, brand::geist(15., 400., 23.))
                        .key("memory-meta")
                        .color(th.ink3),
                ),
        )
        .children(action.map(motion::screen))
}

pub(super) fn quiet(th: &Theme, key: &str, words: &str) -> El {
    text::para(th, words, text::READ)
        .key(key.to_owned())
        .color(th.ink3)
}

/// A file: its text rendered as the transcript's, or its history.
fn file_view(s: &State, th: &Theme, path: &str, listing: Option<&Listing>) -> Vec<El> {
    let memory = &s.hub.memory;
    let now = s.sidebar.now();
    let shown = memory.file.as_ref().filter(|f| f.path == path);
    let known = listing.and_then(|l| l.files.iter().find(|f| f.path == path));
    if let Some(editing) = memory.editing.as_ref().filter(|e| e.path == path && !e.conflict) {
        return editor(s, th, editing);
    }
    if memory.history {
        let action = memory.revisions.first().map(|revision| {
            let n = revision.revision;
            theme::button(th, "memory-compare", th.tr("Compare"), Tone::Secondary)
                .on_press(move |s: &mut State| s.memory_pick_revision(n))
        });
        let mut out = vec![reader_head(th, th.tr("History"), title(th, path), action)];
        out.extend(history(s, th, shown.map(|f| f.revision).unwrap_or_default()));
        return out;
    }
    let edit = (shown.is_some() && editable(path)).then(|| {
        theme::button(th, "memory-edit", th.tr("Edit"), Tone::Secondary)
            .on_press(|s: &mut State| s.memory_edit())
    });
    let meta = localized!(
        th,
        "Shared with agents in this swarm.",
        "Compartido con los agentes de este enjambre."
    );
    let mut out = vec![reader_head(th, &title(th, path), meta, edit)];
    match shown {
        None => out.push(quiet(th, "memory-loading", th.tr("Reading…"))),
        Some(f) if f.text.trim().is_empty() => out.push(quiet(
            th,
            "memory-empty",
            match wire::check_path(path) {
                Ok(Section::Rules) => {
                    th.tr("No rules yet. The rules are yours: agents read them and never change them. A habit you promote lands here.")
                }
                Ok(Section::Notes) => {
                    th.tr("No notes yet. The orchestrator keeps its index here, with the requests you asked for.")
                }
                _ => th.tr("Empty."),
            },
        )),
        Some(f) => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            // The project too: two swarms' files can share a path and a revision.
            (theme::key(th), &memory.project, &f.path, f.revision, f.text.len()).hash(&mut hasher);
            let (theme, src) = (*th, f.text.clone());
            out.push(rune::memo("memory-text", hasher.finish(), move || {
                col()
                    .key("memory-text")
                    .w_full()
                    .child(crate::thread::markdown::view(&theme, &src, false, None))
            }));
        }
    }
    if let Some(file) = shown.filter(|f| f.revision > 0) {
        let n = file.revision;
        let mut summary = col().grow(1.).shrink().min_w(0.).gap(3.).child(
            text::line(
                th,
                localized!(th, "Revision {n}", "Revisión {n}"),
                brand::geist(15., 500., 23.),
            )
            .color(th.ink),
        );
        if let Some(k) = known.filter(|k| k.revision == n) {
            let who = th.tr(by(k.actor));
            let when = crate::machines::ago(s.language(), now, k.at);
            summary = summary.child(
                text::para(
                    th,
                    localized!(th, "Updated by {who} · {when}", "Actualizó {who} · {when}"),
                    brand::geist(13., 400., 20.),
                )
                .color(th.ink3),
            );
        }
        out.push(
            row()
                .w_full()
                .center_y()
                .min_h(70.)
                .mt(21.)
                .gap(13.)
                .border_sides(glass::TOP, palette(th).border)
                .child(summary)
                .child(
                    theme::button(th, "memory-open-history", th.tr("History"), Tone::Secondary)
                        .on_press(State::memory_toggle_history),
                ),
        );
    }
    out
}

/// The editor: the file as plain text, Save and Cancel; after a conflict, the notice with the
/// choice between the two versions, and never a silent overwrite.
fn editor(s: &State, th: &Theme, editing: &Editing) -> Vec<El> {
    let memory = &s.hub.memory;
    let meta = localized!(
        th,
        "{} · from revision {}",
        "{} · desde la revisión {}",
        editing.path,
        editing.base
    );
    let save = theme::button(
        th,
        "memory-save",
        if editing.saving {
            th.tr("Saving…")
        } else {
            th.tr("Save")
        },
        Tone::Primary,
    )
    .disabled(editing.saving)
    .on_press(|s: &mut State| s.memory_save(false));
    let cancel = theme::button(th, "memory-cancel", th.tr("Cancel"), Tone::Quiet)
        .disabled(editing.saving)
        .on_press(|s: &mut State| s.memory_cancel_edit());
    let actions = row()
        .gap(space::X2)
        .children((!editing.conflict).then_some(save))
        .child(cancel);
    let mut out = vec![reader_head(
        th,
        &localized!(
            th,
            "Editing {}",
            "Editando {}",
            title(th, &editing.path).to_lowercase()
        ),
        meta,
        Some(actions),
    )];
    out.push(
        text_input(&memory.draft, th.text(text::CODE))
            .key("memory-editor")
            .disabled(editing.saving)
            .read_only(editing.saving)
            .label(localized!(th, "Text of {}", "Texto de {}", editing.path))
            .return_inserts_newline(true)
            .color(th.ink)
            .w_full()
            .min_h(360.0)
            .padding(space::X3)
            .radius(radius::CONTROL)
            .fill(th.well)
            .border(1.0, th.line_strong)
            .on_edit(|s: &mut State| &mut s.hub.memory.draft)
            .on_submit(|s: &mut State, _| s.memory_save(false)),
    );
    out
}

/// The picked file's revisions, newest first; the picked one opens to what it changed, with
/// Revert unless it is the current one.
fn history(s: &State, th: &Theme, current: u64) -> Vec<El> {
    let memory = &s.hub.memory;
    let now = s.sidebar.now();
    let mut out = Vec::new();
    if memory.revisions.is_empty() {
        let waiting = memory.asked.values().any(|a| matches!(a, Asked::History(..)));
        let msg = if waiting {
            th.tr("Reading…").to_owned()
        } else {
            localized!(th, "No revisions yet.", "Aún no hay revisiones.")
        };
        out.push(quiet(th, "memory-history-empty", &msg));
    }
    for revision in &memory.revisions {
        let n = revision.revision;
        let open = memory.revision == Some(n);
        let meta = format!("{} · {}", th.tr(by(revision.actor)), revision.note);
        let line = parts::two_line_row(
            th,
            &format!("memory-revision-{n}"),
            &localized!(th, "Revision {n}", "Revisión {n}"),
            None,
            text::clipped(th, meta, text::FIGURE).color(th.ink3),
            Some(ago(now, revision.at)),
        )
        .role("button")
        .label(localized!(th, "Revision {n}", "Revisión {n}"))
        .hit()
        .expanded(open);
        let line = if open {
            glass::lit(th, line)
        } else {
            motion::hover(line.press_fill(th.select), th.hover)
        };
        out.push(line.on_press(move |s: &mut State| s.memory_pick_revision(n)));
        if !open {
            continue;
        }
        let mut body = col()
            .key(format!("memory-diff-{n}"))
            .w_full()
            .my(space::X2)
            .py(space::X1)
            .clip_rounded(radius::CARD)
            .border(1.0, th.line);
        let waiting = |words: &str| {
            row()
                .px(space::X3)
                .h(size::ROW)
                .center_y()
                .child(text::line(th, words.to_owned(), text::UI).color(th.ink3))
        };
        match &memory.diff {
            Some((at, patch)) if *at == n => {
                let lines = crate::thread::diff::lines(patch);
                if lines.is_empty() {
                    body = body.child(waiting(th.tr("No change in the text.")));
                }
                for line in &lines {
                    body = body.child(crate::thread::diff::line_view(th, line));
                }
            }
            _ => body = body.child(waiting(th.tr("Reading…"))),
        }
        out.push(motion::unfold_late(body));
        if n != current {
            out.push(
                row().pb(space::X3).child(
                    theme::button(
                        th,
                        "memory-revert",
                        &localized!(th, "Revert to revision {n}", "Volver a la revisión {n}"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.memory_revert(n)),
                ),
            );
        }
    }
    out
}

/// A row with its words on the left and its actions on the right.
fn item_row(th: &Theme, key: String, words: &str, meta: String, actions: Vec<El>) -> El {
    motion::unfold_late(row().key(key))
        .w_full()
        .py(space::X3)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(text::para(th, words.to_owned(), brand::geist(15., 500., 23.)).color(th.ink))
                .child(text::para(th, meta, brand::geist(13., 400., 20.)).color(th.ink3)),
        )
        .child(row().gap(space::X2).flex_wrap().shrink().children(actions))
}

fn requests_view(s: &State, th: &Theme, listing: Option<&Listing>) -> Vec<El> {
    let now = s.sidebar.now();
    let requests = listing.map(|l| l.requests.as_slice()).unwrap_or_default();
    let open = requests.iter().filter(|r| r.open).count();
    let mut out = vec![reader_head(
        th,
        th.tr("Your requests"),
        match open {
            0 => th.tr("None open").into(),
            1 => "1 open".into(),
            n => localized!(th, "{n} open", "{n} abiertas"),
        },
        None,
    )];
    if requests.is_empty() {
        out.push(quiet(
            th,
            "memory-requests-empty",
            th.tr("What you ask the swarm for is kept here as R-1, R-2 and so on, in its notes, until you close it. Agents can't close one."),
        ));
    }
    for request in requests.iter().rev() {
        let (id, open) = (request.id, request.open);
        let (words, tone) = if open {
            (th.tr("Close"), Tone::Secondary)
        } else {
            (th.tr("Reopen"), Tone::Quiet)
        };
        let action = theme::button(th, &format!("memory-request-{id}-toggle"), words, tone)
            .on_press(move |s: &mut State| s.memory_request(id, !open));
        out.push(item_row(
            th,
            format!("memory-request-{id}"),
            &format!("R-{id}  {}", request.text),
            format!(
                "{} · {}",
                if open { "open" } else { "closed" },
                ago(now, request.at)
            ),
            vec![action],
        ));
    }
    out
}

fn habits_view(s: &State, th: &Theme, listing: Option<&Listing>) -> Vec<El> {
    let now = s.sidebar.now();
    let habits = listing.map(|l| l.habits.as_slice()).unwrap_or_default();
    let mut out = vec![reader_head(
        th,
        th.tr("Habits"),
        localized!(
            th,
            "Shared with agents in this swarm.",
            "Compartido con los agentes de este enjambre."
        ),
        Some(
            theme::button(th, "memory-habit-new", th.tr("New habit"), Tone::Secondary)
                .on_press(|s: &mut State| s.memory_edit_habit(None)),
        ),
    )];
    if habits.is_empty() {
        out.push(quiet(th, "memory-habits-empty", th.tr("No habits proposed yet.")));
    }
    let order = |h: &Habit| match h.state {
        HabitState::Probation => 0,
        HabitState::Kept => 1,
        _ => 2,
    };
    let mut sorted: Vec<&Habit> = habits.iter().collect();
    sorted.sort_by_key(|h| (order(h), std::cmp::Reverse(h.id)));
    for habit in sorted {
        let id = habit.id;
        let live = matches!(habit.state, HabitState::Probation | HabitState::Kept);
        let mut actions = Vec::new();
        if live {
            if habit.state == HabitState::Kept {
                actions.push(
                    theme::button(
                        th,
                        &format!("memory-habit-{id}-edit"),
                        th.tr("Edit"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.memory_edit_habit(Some(id))),
                );
            }
            actions.push(
                theme::button(
                    th,
                    &format!("memory-habit-{id}-promote"),
                    th.tr("Promote to rules"),
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| s.memory_habit(id, HabitAction::Promote)),
            );
            if habit.state == HabitState::Probation {
                actions.push(
                    theme::button(
                        th,
                        &format!("memory-habit-{id}-keep"),
                        th.tr("Keep"),
                        Tone::Primary,
                    )
                    .on_press(move |s: &mut State| s.memory_habit(id, HabitAction::Keep)),
                );
            }
            actions.push(
                theme::button(
                    th,
                    &format!("memory-habit-{id}-dismiss"),
                    th.tr("Dismiss"),
                    Tone::Quiet,
                )
                .on_press(move |s: &mut State| s.memory_habit(id, HabitAction::Dismiss)),
            );
        }
        let state = match habit.state {
            HabitState::Probation => th.tr("on probation"),
            HabitState::Kept => "kept",
            HabitState::Dismissed => "dismissed",
            HabitState::Promoted => th.tr("in the rules"),
            HabitState::Pruned => th.tr("pruned, untouched too long"),
        };
        out.push(item_row(
            th,
            format!("memory-habit-{id}"),
            &habit.text,
            localized!(
                th,
                "{state} · from {} · {}",
                "{state} · de {} · {}",
                th.tr(by(habit.actor)),
                ago(now, habit.updated)
            ),
            actions,
        ));
    }
    out
}

/// The full-width reader, with its own navigation below the title.
pub fn view(s: &State, th: &Theme) -> El {
    let memory = &s.hub.memory;
    let listing = memory.listing.as_ref();
    let mut reader = match &memory.pick {
        Pick::File(path) => file_view(s, th, path, listing),
        Pick::Files => files(s, th),
        Pick::Requests => requests_view(s, th, listing),
        Pick::Habits => habits_view(s, th, listing),
        // Dreaming (H8)
        Pick::Dreams => super::dreams::view(s, th),
    };
    let mut header = col().w_full().max_w(MEASURE + 76.).px(38.);
    if !reader.is_empty() {
        header = header.child(reader.remove(0));
    }
    if memory.editing.as_ref().is_none_or(|edit| edit.conflict) {
        header = header.child(motion::cut(navigation(s, th)));
    }
    let band_top = 21.;
    if let Some(dream) = super::dreams::card(s, th) {
        reader.insert(0, dream.mb(space::X2));
    }
    if let Some(error) = &memory.error {
        header = header.child(
            text::para(th, error.clone(), text::UI)
                .key("memory-error")
                .color(th.ink2)
                .py(space::X2),
        );
    }
    // Keep the scroll viewport. Its previous page must be gone before
    // the editor or a different set of rows occupies the same lines.
    let page = match &memory.pick {
        Pick::File(_) if memory.history => "history",
        Pick::File(_) if memory.editing.as_ref().is_some_and(|e| !e.conflict) => "editor",
        Pick::File(_) => "file",
        Pick::Files => "files",
        Pick::Requests => "requests",
        Pick::Habits => "habits",
        Pick::Dreams => "dreams",
    };
    let scroll = col()
        .key("memory-reader")
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            motion::page(th, col().key(format!("memory-content-{page}")))
                .w_full()
                .pt(band_top)
                .max_w(MEASURE + 76.)
                .px(38.)
                .pb(space::X6)
                .children(reader),
        );
    col()
        .key("memory")
        .role("region")
        .label(th.tr("Memory"))
        .grow(1.0)
        .w_full()
        .h(0.0)
        .child(header)
        .child(super::dreams::watch_band(s, scroll, band_top))
}
