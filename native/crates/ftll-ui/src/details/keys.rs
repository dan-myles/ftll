//! The thread extras' actions in the one registry: the Details tab and a fresh session. ⌘K finds them; Settings › Keybindings binds them.

use crate::keys::{Action, Group};

pub const EXTRAS: &[Action] = &[
    Action {
        id: "thread.details",
        title: "Thread details",
        group: Group::Threads,
        keys: &["mod+i"],
        when: Some("threadOpen"),
        palette: true,
        run: |s, _| {
            s.git.open = true;
            s.git.tab = crate::git::Tab::Details;
        },
    },
    Action {
        id: "thread.newSession",
        title: "New session in this thread",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen"),
        palette: true,
        run: |s, _| s.new_session(),
    },
];
