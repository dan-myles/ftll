//! Projects and scripts in the one action registry (`crate::keys::actions`): cloning a
//! repository, the open thread's scripts, pulling, and starting a repository, in ⌘K, the app menu
//! and the keybindings.

use crate::app::State;
use crate::keys::actions::{Action, Group};

pub const CLONE: &str = "project.clone";
pub const SCRIPTS: &str = "scripts.show";
pub const PULL: &str = "git.pull";
pub const INIT: &str = "git.init";
pub const RESTORE: &str = "git.restore";
pub const UNDO_RESTORE: &str = "git.restore_undo";

/// The projects and scripts slice of [`crate::keys::actions::AREAS`].
pub const ACTIONS: &[Action] = &[
    Action {
        id: CLONE,
        title: "Clone a repository",
        group: Group::Threads,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s, _| s.open_clone(),
    },
    Action {
        id: SCRIPTS,
        title: "Project scripts",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected"),
        palette: true,
        run: |s, _| {
            if !s.scripts.menu {
                s.toggle_scripts_menu();
            }
        },
    },
    Action {
        id: PULL,
        title: "Pull",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected"),
        palette: true,
        run: |s, _| {
            s.scripts.menu = true;
            State::pull(s);
        },
    },
    Action {
        id: INIT,
        title: "Make this folder a git repository",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected"),
        palette: true,
        run: |s, _| s.git_init(),
    },
    Action {
        id: RESTORE,
        title: "Restore files to before the last turn",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected && !threadRunning"),
        palette: true,
        run: |s, _| s.restore_last_turn(),
    },
    Action {
        id: UNDO_RESTORE,
        title: "Undo the last restore",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected && !threadRunning"),
        palette: true,
        run: |s, _| s.undo_last_restore(),
    },
];
