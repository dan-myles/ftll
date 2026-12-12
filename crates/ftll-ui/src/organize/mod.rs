//! Organizing threads beyond the sidebar's shelves (N1): a snooze until a time the user types,
//! and what a thread's Copy menu copies (its link, ID, folder and branch).

pub mod scenes;
pub mod view;
pub mod when;

use ftll_protocol::{Shelf, ThreadId};
use rune::TextEdit;

use crate::app::State;
use crate::theme::glass;

/// The glass key of this module's dialogs.
pub const GLASS: &str = "organize-glass";

/// A thread's link, which `ftll://` deep links open: `ftll://thread/<id>`.
pub fn thread_link(thread: &ThreadId) -> String {
    format!("ftll://thread/{thread}")
}

#[derive(Debug, Default)]
pub struct Organize {
    /// The custom snooze dialog, while open.
    pub snooze: Option<CustomSnooze>,
    /// The dialogs' glass admission into the window's blur.
    pub admission: glass::Admission,
    /// The device's time zone, read once by `ftll-client`; tests and scenes set their own.
    pub zone: Option<jiff::tz::TimeZone>,
    /// The time "now" reads as; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
}

#[derive(Debug)]
pub struct CustomSnooze {
    pub thread: ThreadId,
    pub field: TextEdit,
}

impl Organize {
    /// Whether one of the dialogs is open.
    pub fn dialog(&self) -> bool {
        self.snooze.is_some()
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

    fn organize_zone(&mut self) -> jiff::tz::TimeZone {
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
        self.organize.snooze = None;
    }

    /// When the dialog's text wakes the thread, or why it can't.
    pub fn custom_snooze_reading(&self) -> Option<Result<(i64, String), String>> {
        let dialog = self.organize.snooze.as_ref()?;
        let zone = self.organize.zone.as_ref()?;
        let now = self.organize_now();
        Some(when::parse(&dialog.field.text, now, zone).map(|at| (at, when::describe(at, now, zone))))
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
                self.notice = Some("Installing the ftll command…".into());
            }
            None => self.notice = Some("This app can't install the ftll command from here.".into()),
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
