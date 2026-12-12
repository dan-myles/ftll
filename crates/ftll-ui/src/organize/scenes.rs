//! Organize scenes (N1): the custom snooze dialog, read and refused, and a thread's Copy page.

use rune::TextEdit;

use super::CustomSnooze;
use crate::app::State;
use crate::sidebar::{MenuPage, MenuState, Target};
use crate::widgets::MenuAt;

/// Friday 11 December 2026, 14:00 in London, in ms.
pub(crate) const NOW: i64 = 1_796_997_600_000;

/// Scenes read the time and zone from their own data: Friday 11 December 2026, 14:00 in London.
pub(crate) fn pin_clock(s: &mut State) {
    s.organize.zone = jiff::tz::TimeZone::get("Europe/London").ok();
    s.organize.clock = Some(NOW);
}

/// The streaming scene's open thread, working in a worktree on a branch.
fn in_worktree(s: &mut State) {
    crate::scenes::streaming(s);
    pin_clock(s);
    s.store.git.insert(
        "t-stream".into(),
        ftll_protocol::GitStatus {
            workspace: "/Users/you/.ftll/worktrees/ftll/stream-replies".into(),
            worktree: true,
            repo: true,
            branch: Some("ftll/stream-replies".into()),
            ..ftll_protocol::GitStatus::default()
        },
    );
}

fn snooze_with(s: &mut State, typed: &str) {
    in_worktree(s);
    let mut field = TextEdit::new(typed);
    field.focused = true;
    s.organize.snooze = Some(CustomSnooze {
        thread: "t-stream".into(),
        field,
    });
}

pub fn snooze(s: &mut State) {
    snooze_with(s, "tomorrow 9am");
}

pub fn snooze_refused(s: &mut State) {
    snooze_with(s, "yesterday-ish");
}

pub fn copy_menu(s: &mut State) {
    in_worktree(s);
    let mut menu = MenuState::new(Target::Thread("t-stream".into()), MenuAt::Point(150.0, 220.0));
    menu.page = MenuPage::Copy;
    s.sidebar.menu = Some(menu);
}

// Working section (N1)
/// The sidebar with the Working section on: two projects' running threads at the top.
pub fn working(s: &mut State) {
    // The streaming scene's open thread works, beside a working thread in another project.
    crate::scenes::streaming(s);
    if let Some(copy) = s.store.shell.threads.iter_mut().find(|t| t.id.0 == "t-copy") {
        copy.status = ftll_protocol::ThreadStatus::Running;
    }
    s.sidebar.working = true;
}
