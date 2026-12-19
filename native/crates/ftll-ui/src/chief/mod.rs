//! Construct is a normal conversation. The hub stream tells us which session to
//! follow. Only the open panel reads the rollup, Drive files or audit log.

pub(crate) mod brief;
pub(crate) mod canvas;
mod pause;
pub mod scenes;
pub(crate) mod shell;
pub mod view;

use ftll_client::Update;
use ftll_protocol::captain::{self, CaptainId};
use ftll_protocol::chief::{self as wire, Activity, Chief};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, ThreadId};
use rune::TextEdit;

use crate::app::State;
use crate::i18n::Translate;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Today,
    Memory,
    Activity,
}

const FILES: [&str; 2] = [wire::PROFILE, captain::AGENTS];

#[derive(Default)]
pub struct Ui {
    tab: Tab,
    opening: bool,
    swarm_draft: bool,
    pause: bool,
    duration: pause::Duration,
    stop_work: bool,
    compact_panel: bool,
    panel_hidden: bool,
    read_through: Option<i64>,
    filter: Option<TextEdit>,
    listing: Option<RequestId>,
    saved: [Option<(u64, i64)>; 2],
    snapshot: Option<Chief>,
    activity: Vec<Activity>,
    files: [Option<(u64, String)>; 2],
    edit: Option<Edit>,
    refresh: Option<RequestId>,
    refresh_again: bool,
    control: Option<RequestId>,
    audit: Option<RequestId>,
    reads: [Option<RequestId>; 2],
    error: Option<String>,
    // The generative canvas (G1)
    canvas: ftll_canvas::view::Canvas,
    canvas_now: f64,
    /// The canvas revision when Iris's thread started its current run (G1's working layer).
    canvas_run: Option<u64>,
    /// When the canvas meter last printed, and its counts then (`FTLL_CANVAS_METER`).
    canvas_meter: Option<(f64, ftll_canvas::view::Meter)>,
    /// The composer pill's model and mode pickers show ("Aa").
    composer_tools: bool,
}

struct Edit {
    file: usize,
    append: bool,
    original: String,
    base: u64,
    draft: TextEdit,
    saving: Option<RequestId>,
}

impl Edit {
    fn contents(&self) -> String {
        if self.append && !self.original.is_empty() {
            format!("{}\n\n{}", self.original.trim_end(), self.draft.text.trim())
        } else {
            self.draft.text.clone()
        }
    }
}

impl State {
    pub(crate) fn chief_thread(&self) -> Option<&ThreadId> {
        match &self.store.hubs.chief {
            Some(p) => p.thread.as_ref(),
            None => self.chief.snapshot.as_ref()?.thread.as_ref(),
        }
    }

    pub(crate) fn chief_selected(&self) -> bool {
        self.chief.opening || (self.selected.is_some() && self.selected.as_ref() == self.chief_thread())
    }

    pub(crate) fn chief_visible(&self) -> bool {
        self.chief_selected()
            && self.organize.index.is_none()
            && !self.sidebar.settings
            && !self.swarms.open
            && !self.machines.open
            && !self.feedback.open
            && self.pulls.open.is_none()
            && self.hub.open.is_none()
            && !self.hub.automations.open
            && self.queue.open.is_none()
    }

    pub(crate) fn chief_paused(&self) -> bool {
        self.store
            .hubs
            .chief
            .as_ref()
            .map(|p| p.state)
            .or_else(|| self.chief.snapshot.as_ref().map(|c| c.state))
            == Some(wire::State::Paused)
    }

    pub(crate) fn pause_chief(&mut self) {
        if self.chief_thread().is_none() {
            self.notice = Some(self.tr("Open Construct before pausing it.").into());
            return;
        }
        if !self.chief_visible() {
            self.open_chief();
        }
        self.chief.duration = pause::Duration::Hour;
        self.chief.stop_work = false;
        self.chief.pause = !self.chief_paused();
    }

    pub(crate) fn show_idea_activity(&mut self) {
        self.chief.filter = None;
        self.chief.panel_hidden = false;
        self.chief.tab = Tab::Activity;
        self.open_chief();
        self.chief.compact_panel = true;
    }

    pub(crate) fn show_chief_chat(&mut self) {
        self.chief.read_through = self
            .store
            .queue
            .as_ref()
            .and_then(|q| q.brief.as_ref())
            .map(|brief| brief.to);
    }

    pub fn open_chief(&mut self) {
        self.open_commander(false);
    }

    pub(crate) fn open_commander(&mut self, swarm_draft: bool) {
        self.organize.index = None;
        self.swarms.open = false;
        self.machines.open = false;
        self.feedback.open = false;
        self.sidebar.settings = false;
        self.hub.open = None;
        self.hub.captains.open = None;
        self.hub.automations.open = false;
        self.close_pulls();
        self.close_entry();
        self.board_watch();
        self.chief.pause = false;
        self.chief.compact_panel = false;
        self.chief.error = None;
        self.chief.swarm_draft = swarm_draft;
        if let Some(thread) = self.chief_thread().cloned() {
            self.follow_chief(thread);
            self.refresh_chief();
            self.refresh_tab();
        } else {
            self.deselect();
            self.chief.opening = true;
            self.control_chief(wire::Command::Open);
        }
    }

    fn follow_chief(&mut self, thread: ThreadId) {
        let draft = self.chief.swarm_draft;
        self.leave_chief();
        self.select(thread);
        if draft {
            self.show_chief_chat();
        }
        if draft && !self.has_unsent_draft() {
            self.composer.set_draft("Start a swarm for …");
            self.draft_changed();
        }
        self.composer.draft.focused = true;
    }

    pub(crate) fn chief_composer_tools(&self) -> bool {
        self.chief.composer_tools
    }

    pub(crate) fn toggle_chief_composer_tools(&mut self) {
        self.chief.composer_tools = !self.chief.composer_tools;
    }

    pub(crate) fn leave_chief(&mut self) {
        self.chief.opening = false;
        self.chief.swarm_draft = false;
        self.chief.pause = false;
    }

    fn control_chief(&mut self, command: wire::Command) {
        if self.chief.control.is_some() {
            return;
        }
        self.chief.pause = false;
        self.chief.error = None;
        self.chief.control = self.send(Command::Chief(command));
        if self.chief.control.is_none() {
            self.chief.error.clone_from(&self.notice);
        }
    }

    /// The existing foreground heartbeat catches changes to issues, fleet health
    /// and token use that do not themselves change a captain or a queue entry.
    pub(crate) fn chief_presence(&mut self) {
        if self.chief_visible() && !self.chief.opening {
            self.refresh_chief();
        }
    }

    fn refresh_chief(&mut self) {
        if self.chief.control.is_some() || self.chief.refresh.is_some() {
            self.chief.refresh_again = true;
            return;
        }
        self.chief.refresh = self.send(Command::Chief(wire::Command::Snapshot));
    }

    fn switch_chief_tab(&mut self, tab: Tab) {
        self.chief.tab = tab;
        self.refresh_tab();
    }

    fn refresh_tab(&mut self) {
        match self.chief.tab {
            Tab::Today => {}
            Tab::Activity => self.chief.audit = self.send(Command::Chief(wire::Command::Activity)),
            Tab::Memory => {
                self.chief.listing = self.send(Command::Captain(captain::Command::DriveList {
                    captain: CaptainId(wire::ID.into()),
                }));
                for (i, path) in FILES.iter().enumerate() {
                    self.chief.reads[i] = self.send(Command::Captain(captain::Command::DriveRead {
                        captain: CaptainId(wire::ID.into()),
                        path: (*path).into(),
                        revision: None,
                    }));
                }
            }
        }
    }

    fn edit_memory(&mut self, file: usize) {
        if let Some((base, text)) = &self.chief.files[file] {
            self.chief.edit = Some(Edit {
                file,
                append: false,
                original: text.clone(),
                base: *base,
                draft: TextEdit::new(text.clone()),
                saving: None,
            });
            self.chief.error = None;
            self.composer.draft.focused = false;
        }
    }

    fn add_memory(&mut self) {
        self.edit_memory(0);
        if let Some(edit) = self.chief.edit.as_mut() {
            edit.append = true;
            edit.draft = TextEdit::new("");
            edit.draft.focused = true;
        }
    }

    fn save_memory(&mut self) {
        let Some(edit) = self.chief.edit.as_ref().filter(|e| e.saving.is_none()) else {
            return;
        };
        let command = captain::Command::DriveWrite {
            captain: CaptainId(wire::ID.into()),
            path: FILES[edit.file].into(),
            text: edit.contents(),
            expected_revision: edit.base,
        };
        let request = self.send(Command::Captain(command));
        if let Some(edit) = self.chief.edit.as_mut() {
            edit.saving = request;
        }
    }

    /// A late placement or Open reply must never take focus back from another screen.
    pub(crate) fn chief_sync(&mut self, previous: Option<&wire::Presence>, queue: bool) {
        let current = self.store.hubs.chief.as_ref();
        let changed = previous != current;
        let drive = previous.map(|p| p.drive_revision) != current.map(|p| p.drive_revision);
        let audit = previous.map(|p| p.audit_revision) != current.map(|p| p.audit_revision);
        let rotated = !self.has_unsent_draft()
            && previous
                .and_then(|p| p.thread.as_ref())
                .is_some_and(|id| self.selected.as_ref() == Some(id));
        if rotated && changed && self.chief_thread() != self.selected.as_ref() {
            self.chief.opening = true;
        }
        if !self.chief_visible() {
            self.leave_chief();
            return;
        }
        if self.chief.opening
            && let Some(thread) = self.chief_thread().cloned()
        {
            self.follow_chief(thread);
        }
        if changed || queue {
            self.refresh_chief();
        }
        if (drive && self.chief.tab == Tab::Memory) || (audit && self.chief.tab == Tab::Activity) {
            self.refresh_tab();
        }
    }

    pub(crate) fn chief_update(&mut self, update: &Update) {
        let (id, reply) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let ui = &mut self.chief;
        let control = ui.control.as_ref() == Some(id);
        let refresh = ui.refresh.as_ref() == Some(id);
        let audit = ui.audit.as_ref() == Some(id);
        let listing = ui.listing.as_ref() == Some(id);
        let file = ui.reads.iter().position(|r| r.as_ref() == Some(id));
        let save = ui.edit.as_ref().and_then(|e| e.saving.as_ref()) == Some(id);
        if control {
            ui.control = None;
            ui.refresh = None;
        } else if refresh {
            ui.refresh = None;
            if ui.control.is_some() {
                return;
            }
        } else if audit {
            ui.audit = None;
        } else if listing {
            ui.listing = None;
        } else if let Some(i) = file {
            ui.reads[i] = None;
        } else if save {
            if let Some(edit) = ui.edit.as_mut() {
                edit.saving = None;
            }
        } else {
            return;
        }
        match reply {
            Ok(Reply::Chief(wire::Reply::Chief(snapshot))) => {
                ui.snapshot = Some((**snapshot).clone());
                if control && matches!(self.chief.tab, Tab::Memory | Tab::Activity) {
                    self.refresh_tab();
                }
                if self.chief.opening
                    && self.chief_visible()
                    && let Some(thread) = self.chief_thread().cloned()
                {
                    self.follow_chief(thread);
                }
            }
            Ok(Reply::Chief(wire::Reply::Activity { entries })) => ui.activity.clone_from(entries),
            Ok(Reply::Captain(captain::Reply::Drive { files, .. })) if listing => {
                ui.saved =
                    FILES.map(|path| files.iter().find(|f| f.path == path).map(|f| (f.revision, f.at)));
            }
            Ok(Reply::Captain(captain::Reply::File { revision, text, .. })) => {
                if let Some(i) = file {
                    ui.files[i] = Some((*revision, text.clone()));
                }
            }
            Ok(Reply::Captain(captain::Reply::Written { revision, .. })) => {
                if let Some(edit) = ui.edit.take() {
                    ui.reads[edit.file] = None;
                    ui.files[edit.file] = Some((*revision, edit.contents()));
                    ui.error = None;
                }
            }
            Err(error) => {
                ui.error = Some(if save && error.code == ErrorCode::Conflict {
                    "This file changed on another device. Copy your edit, then cancel to read the latest version.".into()
                } else {
                    error.message.clone()
                });
            }
            _ => {}
        }
        if (control || refresh) && std::mem::take(&mut self.chief.refresh_again) && self.chief_visible() {
            self.refresh_chief();
        }
    }
}
