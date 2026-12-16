//! Organizing threads beyond the sidebar's shelves (N1): a snooze until a time the user types,
//! and what a thread's Copy menu copies (its link, ID, folder and branch).

use crate::i18n::Translate;
mod archive;
pub mod identity;
pub mod import;
pub mod relocate;
pub mod scenes;
pub(crate) mod sheet;
pub mod view;
pub mod when;

use ftll_protocol::{Shelf, ThreadId};
use rune::TextEdit;

use crate::app::State;
use crate::theme::glass;

/// The glass key of this module's dialogs.
pub const GLASS: &str = "organize-panel";

/// A thread's link, which `ftll://` deep links open: `ftll://thread/<id>`.
pub fn thread_link(thread: &ThreadId) -> String {
    format!("ftll://thread/{thread}")
}

#[derive(Debug, Default)]
pub struct Organize {
    pub renaming: Option<ThreadId>,
    pub rename: TextEdit,
    pub(crate) archive: Option<ArchiveDialog>,
    /// The custom snooze dialog, while open.
    pub snooze: Option<CustomSnooze>,
    // Thread groups (N1)
    /// The group dialog, while open.
    pub group: Option<GroupDialog>,
    pub identity: Option<identity::Editor>,
    pub import: import::Import,
    pub relocate: relocate::Relocate,
    /// The dialogs' glass admission into the window's blur.
    pub admission: glass::Admission,
    /// The device's time zone, read once by `ftll-client`; tests and scenes set their own.
    pub zone: Option<jiff::tz::TimeZone>,
    /// The time "now" reads as; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
}

/// The exact placement the user saw when opening Archive or Restore.
#[derive(Debug)]
pub(crate) struct ArchiveDialog {
    pub thread: ThreadId,
    pub from: Shelf,
    pub revision: u64,
}

#[derive(Debug)]
pub struct CustomSnooze {
    pub thread: ThreadId,
    pub field: TextEdit,
}

// Thread groups (N1)
/// What the group dialog does with the name it's given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupFor {
    /// Puts this thread in a group, picked or typed.
    Join(ThreadId),
    /// Renames this group, for every thread in it.
    Rename(String),
}

#[derive(Debug)]
pub struct GroupDialog {
    pub purpose: GroupFor,
    pub field: TextEdit,
    pub error: Option<String>,
}

impl Organize {
    /// Whether one of the dialogs is open.
    pub fn dialog(&self) -> bool {
        self.renaming.is_some()
            || self.archive.is_some()
            || self.snooze.is_some()
            || self.group.is_some()
            || self.identity.is_some()
            || self.import.preview.is_some()
            || self.relocate.picker.is_some()
    }
}

impl State {
    fn organize_now(&self) -> i64 {
        self.organize.clock.unwrap_or_else(|| {
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
    }

    pub(crate) fn organize_zone(&mut self) -> jiff::tz::TimeZone {
        self.organize
            .zone
            .get_or_insert_with(ftll_client::device::local_zone)
            .clone()
    }

    /// Opens the custom snooze dialog for `thread`, closing the menu that asked.
    pub fn ask_custom_snooze(&mut self, thread: ThreadId) {
        self.sidebar.menu = None;
        // Read the zone now, so typing never waits on it.
        self.organize_zone();
        let mut field = TextEdit::new("");
        field.focused = true;
        self.organize.snooze = Some(CustomSnooze { thread, field });
    }

    pub fn close_organize(&mut self) {
        if self.organize.relocate.moving() {
            return;
        }
        self.organize.relocate.picker = None;
        self.organize.import.preview = None;
        self.organize.renaming = None;
        self.organize.archive = None;
        self.organize.identity = None;
        self.organize.snooze = None;
        self.organize.group = None;
    }

    // Thread groups (N1)

    /// Every group's name, from the threads in one, sorted, each once (any case).
    fn groups_with_counts(&self) -> Vec<(&str, usize)> {
        let mut counts = std::collections::BTreeMap::new();
        for name in self.store.shell.threads.iter().filter_map(|t| t.group.as_deref()) {
            counts.entry(name.to_ascii_lowercase()).or_insert((name, 0)).1 += 1;
        }
        counts.into_values().collect()
    }

    /// Opens the group dialog to put `thread` in a group.
    pub fn ask_group(&mut self, thread: ThreadId) {
        self.sidebar.menu = None;
        let mut field = TextEdit::new("");
        field.focused = true;
        self.organize.group = Some(GroupDialog {
            purpose: GroupFor::Join(thread),
            field,
            error: None,
        });
    }

    /// Opens the group dialog to rename group `name`.
    pub fn ask_rename_group(&mut self, name: String) {
        self.sidebar.menu = None;
        let mut field = TextEdit::new(&name);
        field.set_selection(0, name.len());
        field.focused = true;
        self.organize.group = Some(GroupDialog {
            purpose: GroupFor::Rename(name),
            field,
            error: None,
        });
    }

    /// Puts `thread` in group `name`, closing the dialog.
    pub fn join_group(&mut self, thread: ThreadId, name: String) {
        self.organize.group = None;
        self.sidebar_send(ftll_protocol::Command::ThreadGroupSet {
            thread,
            group: Some(name),
        });
    }

    pub fn leave_group(&mut self, thread: ThreadId) {
        self.sidebar.menu = None;
        self.sidebar_send(ftll_protocol::Command::ThreadGroupSet { thread, group: None });
    }

    /// Takes every thread out of group `name`.
    pub fn ungroup(&mut self, name: &str) {
        self.sidebar.menu = None;
        for thread in self.threads_in_group(name) {
            self.sidebar_send(ftll_protocol::Command::ThreadGroupSet { thread, group: None });
        }
    }

    fn threads_in_group(&self, name: &str) -> Vec<ThreadId> {
        self.store
            .shell
            .threads
            .iter()
            .filter(|t| t.group.as_deref().is_some_and(|g| g.eq_ignore_ascii_case(name)))
            .map(|t| t.id.clone())
            .collect()
    }

    /// The dialog's Return: joins the group typed, or renames the group to it.
    pub fn submit_group(&mut self) {
        let Some(dialog) = &self.organize.group else {
            return;
        };
        let name = match ftll_protocol::sidebar::group_name(&dialog.field.text) {
            Ok(Some(name)) => name,
            Ok(None) => return,
            Err(error) => {
                if let Some(dialog) = &mut self.organize.group {
                    dialog.error = Some(format!("{error}."));
                }
                return;
            }
        };
        // An existing group's spelling, whatever case was typed.
        let name = self
            .groups_with_counts()
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            .map_or(name, |(n, _)| n.to_owned());
        match dialog.purpose.clone() {
            GroupFor::Join(thread) => self.join_group(thread, name),
            GroupFor::Rename(old) => {
                self.organize.group = None;
                for thread in self.threads_in_group(&old) {
                    self.sidebar_send(ftll_protocol::Command::ThreadGroupSet {
                        thread,
                        group: Some(name.clone()),
                    });
                }
            }
        }
    }

    /// When the dialog's text wakes the thread, or why it can't.
    pub fn custom_snooze_reading(&self) -> Option<Result<(i64, String), String>> {
        let dialog = self.organize.snooze.as_ref()?;
        let zone = self.organize.zone.as_ref()?;
        let now = self.organize_now();
        Some(
            when::parse(&dialog.field.text, now, zone)
                .map(|at| (at, when::preview(self.language(), at, now, zone)))
                .map_err(|msg| self.tr(msg).to_owned()),
        )
    }

    /// Snoozes the dialog's thread until the time typed, if it reads as one.
    pub fn submit_custom_snooze(&mut self) {
        let Some(Ok((until, _))) = self.custom_snooze_reading() else {
            return;
        };
        let Some(dialog) = self.organize.snooze.take() else {
            return;
        };
        self.shelve(dialog.thread, Shelf::Snoozed { until: Some(until) });
    }

    pub(crate) fn admit_organize(&mut self) {
        glass::BlurSlot::admit(self, GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.organize.admission)
        });
    }

    /// The folder the thread works in: its worktree once known, else its project's.
    pub fn thread_folder(&self, thread: &ThreadId) -> Option<String> {
        if let Some(status) = self.store.git.get(thread) {
            return Some(status.workspace.clone());
        }
        let t = self.store.shell.thread(thread)?;
        if let Some(workspace) = &t.workspace {
            return Some(workspace.path.clone());
        }
        self.store
            .shell
            .projects
            .iter()
            .find(|p| p.id == t.project)
            .map(|p| p.path.clone())
    }

    /// Installs the `ftll` command for this device's terminals; what it did arrives as
    /// [`State::cli_installed`].
    pub fn install_cli(&mut self) {
        match &self.device {
            Some(device) => {
                device.install_cli();
                self.notice = Some(self.tr("Installing the ftll command…").into());
            }
            None => {
                self.notice = Some(
                    self.tr("This app can't install the ftll command from here.")
                        .into(),
                )
            }
        }
    }

    pub fn cli_installed(&mut self, outcome: Result<String, String>) {
        self.notice = Some(match outcome {
            Ok(said) | Err(said) => said,
        });
    }

    /// The branch the thread's folder has checked out, once its git status came.
    pub fn thread_branch(&self, thread: &ThreadId) -> Option<String> {
        self.store.git.get(thread)?.branch.clone()
    }
}

#[cfg(test)]
mod tests;
