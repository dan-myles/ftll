//! Pull requests (N3) in the one action registry (`crate::keys::actions`): open the project's
//! pull requests from ⌘K, the app menu or a key the user binds.

use crate::app::State;
use crate::keys::actions::{Action, Group};

pub const SHOW: &str = "pulls.show";
pub const ISSUES: &str = "issues.show";

/// The pull requests slice of [`crate::keys::actions::AREAS`].
pub const ACTIONS: &[Action] = &[
    Action {
        id: SHOW,
        title: "Pull requests",
        group: Group::Threads,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s: &mut State, _| {
            s.pulls.kind = super::Kind::Pulls;
            s.open_pulls_here()
        },
    },
    // Issues (N3)
    Action {
        id: ISSUES,
        title: "Repository issues",
        group: Group::Threads,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s: &mut State, _| s.open_issues_here(),
    },
];
