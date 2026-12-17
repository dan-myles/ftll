//! Thread and project dialogs, scheduling, grouping and copy actions.

use crate::i18n::Translate;
pub mod identity;
pub mod import;
pub(crate) mod projects;
pub mod relocate;
pub mod scenes;
mod threads;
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
    pub(crate) index: Option<projects::Index>,
    /// The custom snooze dialog, while open.
    pub snooze: Option<CustomSnooze>,
    // Thread groups (N1)
    /// The group dialog, while open.
    pub group: Option<GroupDialog>,
    action: Option<ThreadAction>,
    pub identity: Option<identity::Editor>,
    details: Option<ftll_protocol::ProjectId>,
    pub import: import::Import,
    pub relocate: relocate::Relocate,
    /// The dialogs' glass admission into the window's blur.
    pub admission: glass::Admission,
    /// The device's time zone, read once by `ftll-client`; tests and scenes set their own.
    pub zone: Option<jiff::tz::TimeZone>,
    /// The time "now" reads as; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
}

#[derive(Debug)]
enum ThreadAction {
    Rename(ThreadId, Box<TextEdit>),
    Archive(ThreadId),
    Restore(ThreadId, Box<threads::Restore>),
}

pub(crate) fn selected_title(title: &str) -> TextEdit {
    let mut field = TextEdit::new(title);
    field.set_selection(0, title.len());
    field.focused = true;
    field
}

#[derive(Debug)]
pub struct CustomSnooze {
    retry: Option<String>,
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
    choices: std::rc::Rc<[(String, usize)]>,
}

impl Organize {
    pub(crate) fn forget(&mut self, thread: &ThreadId) {
        if matches!(&self.action, Some(ThreadAction::Rename(id, _) | ThreadAction::Archive(id) | ThreadAction::Restore(id, _)) if id == thread)
        {
            self.action = None;
        }
        if matches!(self.group.as_ref().map(|g| &g.purpose), Some(GroupFor::Join(id)) if id == thread) {
            self.group = None;
        }
    }

    /// Whether one of the dialogs is open.
    pub fn dialog(&self) -> bool {
        self.snooze.is_some()
            || self.group.is_some()
            || self.action.is_some()
            || self.identity.is_some()
            || self.details.is_some()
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
        self.organize.snooze = Some(CustomSnooze {
            thread,
            field,
            retry: None,
        });
    }

    pub fn close_organize(&mut self) {
        if self.organize.relocate.moving() {
            return;
        }
        self.organize.relocate.picker = None;
        self.organize.import.preview = None;
        self.organize.identity = None;
        self.organize.details = None;
        self.organize.snooze = None;
        self.organize.action = None;
        self.organize.group = None;
    }

    // Thread groups (N1)

    fn group_choices(shell: &ftll_client::Shell, thread: &ThreadId) -> Vec<(String, usize)> {
        let current = shell.thread(thread).and_then(|t| t.group.as_deref());
        let mut groups = std::collections::BTreeMap::new();
        for name in shell.threads.iter().filter_map(|t| t.group.as_deref()) {
            if !current.is_some_and(|g| g.eq_ignore_ascii_case(name)) {
                groups
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| (name.to_owned(), 0))
                    .1 += 1;
            }
        }
        let mut choices: Vec<_> = groups.into_values().collect();
        choices.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        choices
    }

    /// Refresh counts on membership changes, never on transcript deltas or keystrokes.
    pub(crate) fn refresh_group_choices(&mut self) {
        if let Some(GroupDialog {
            purpose: GroupFor::Join(id),
            choices,
            ..
        }) = &mut self.organize.group
        {
            *choices = Self::group_choices(&self.store.shell, id).into();
        }
    }

    /// Opens the group dialog to put `thread` in a group.
    pub fn ask_group(&mut self, thread: ThreadId) {
        self.sidebar.menu = None;
        let mut field = TextEdit::new("");
        field.focused = true;
        self.organize.group = Some(GroupDialog {
            choices: Self::group_choices(&self.store.shell, &thread).into(),
            purpose: GroupFor::Join(thread),
            field,
            error: None,
        });
    }

    /// Opens the group dialog to rename group `name`.
    pub fn ask_rename_group(&mut self, name: String) {
        self.sidebar.menu = None;
        self.organize.group = Some(GroupDialog {
            choices: Default::default(),
            field: selected_title(&name),
            purpose: GroupFor::Rename(name),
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
            .store
            .shell
            .threads
            .iter()
            .filter_map(|thread| thread.group.as_ref())
            .find(|n| n.eq_ignore_ascii_case(&name))
            .cloned()
            .unwrap_or(name);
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
                .map_err(|msg| {
                    if msg == when::UNREAD {
                        localized!(
                            self,
                            "I couldn’t read that time.",
                            "No he podido interpretar esa hora."
                        )
                    } else {
                        self.tr(msg).to_owned()
                    }
                }),
        )
    }

    /// Snoozes the dialog's thread until the time typed, if it reads as one.
    pub fn submit_custom_snooze(&mut self) {
        let Some(Ok((until, _))) = self.custom_snooze_reading() else {
            if let Some(d) = &mut self.organize.snooze {
                d.retry = Some(d.field.text.clone());
                d.field.set_selection(0, d.field.text.len());
                d.field.focused = true;
            }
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
            .map(|p| {
                p.checkouts
                    .iter()
                    .find(|c| Some(&c.machine) == t.machine.as_ref())
                    .map_or_else(|| p.path.clone(), |c| c.path.clone())
            })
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
