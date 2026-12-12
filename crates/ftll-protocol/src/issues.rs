//! A project's issues on GitHub, and linking one to a thread: the list with its filters, one
//! issue's page with its comments, acting on it (comment, close, reopen, labels, assignees), and
//! the issue a thread works on ([`ThreadIssue`], kept in the log so every client sees it).
//!
//! The machine holding the project answers through the user's own `gh` there, as for pull
//! requests ([`crate::pulls`]). Reads keep no receipt; an act and a link keep one, so a retry of
//! the same request answers with its first outcome. Acts on one issue run one at a time.
//!
//! Wire names are dotted under `issue.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{ProjectId, ThreadId};
use crate::pulls::Label;

/// The most issues one `issue.list` returns.
pub const MAX_LIST: u32 = 100;
/// The most comments a view carries: the newest.
pub const MAX_COMMENTS: usize = 200;

/// Which issues the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Open,
    /// Open ones assigned to the signed-in user.
    Assigned,
    /// Open ones the signed-in user opened.
    Created,
    Closed,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Open, Filter::Assigned, Filter::Created, Filter::Closed];

    pub fn name(self) -> &'static str {
        match self {
            Filter::Open => "Open",
            Filter::Assigned => "Assigned to me",
            Filter::Created => "Mine",
            Filter::Closed => "Closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueState {
    #[default]
    Open,
    /// Closed as done.
    Completed,
    /// Closed without being done.
    NotPlanned,
}

impl IssueState {
    pub fn is_open(self) -> bool {
        self == IssueState::Open
    }
}

/// One issue in the list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Row {
    pub number: u64,
    pub title: String,
    pub author: Option<String>,
    pub state: IssueState,
    pub updated: Millis,
    #[serde(default)]
    pub labels: Vec<Label>,
    #[serde(default)]
    pub assignees: Vec<String>,
}

/// A comment, oldest first in a view.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub author: Option<String>,
    pub body: String,
    pub at: Millis,
}

/// One issue, as its page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct View {
    pub row: Row,
    pub url: String,
    pub body: String,
    #[serde(default)]
    pub comments: Vec<Comment>,
    /// The signed-in user.
    pub me: Option<String>,
}

/// The issue a thread works on, as it was when linked: on [`crate::Thread::issue`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadIssue {
    pub number: u64,
    pub url: String,
    pub title: String,
}

/// Why an issue was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    #[default]
    Completed,
    NotPlanned,
}

/// What to do to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Comment {
        body: String,
    },
    Close {
        #[serde(default)]
        reason: Reason,
    },
    Reopen,
    Labels {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    Assignees {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
}

impl Act {
    /// Why it can't be sent as it is, in a sentence; `None` when it can.
    pub fn invalid(&self) -> Option<String> {
        use crate::pulls::Act as Pr;
        match self {
            Act::Comment { body } => Pr::Comment { body: body.clone() }.invalid(),
            // The same rules as a pull request's labels and reviewers.
            Act::Labels { add, remove } | Act::Assignees { add, remove } => Pr::Labels {
                add: add.clone(),
                remove: remove.clone(),
            }
            .invalid(),
            Act::Close { .. } | Act::Reopen => None,
        }
    }
}

/// Issue commands. Reading needs `read`; acting and linking need `operate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The project's issues that pass `filter` and match `query` (GitHub's search syntax), most
    /// recently updated first. Pull requests aren't listed.
    #[serde(rename = "issue.list")]
    List {
        project: ProjectId,
        #[serde(default)]
        filter: Filter,
        #[serde(default)]
        query: String,
        limit: u32,
    },
    #[serde(rename = "issue.view")]
    View { project: ProjectId, number: u64 },
    /// Act on it. Replies `Accepted` once GitHub took it; read the page again for its new state.
    #[serde(rename = "issue.act")]
    Act {
        project: ProjectId,
        number: u64,
        #[serde(flatten)]
        act: Act,
    },
    /// Link issue `number` of the thread's project to the thread, replacing any other, or unlink
    /// it (`None`). The machine reads the issue first, so a link names one that exists.
    #[serde(rename = "issue.link")]
    Link { thread: ThreadId, number: Option<u64> },
}

impl Command {
    /// Whether it changes anything. The rest are reads: no receipt is kept, and a repeat runs
    /// again.
    pub fn changes(&self) -> bool {
        matches!(self, Command::Act { .. } | Command::Link { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "issue.list")]
    List { rows: Vec<Row>, me: Option<String> },
    #[serde(rename = "issue.view")]
    View { view: Box<View> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_commands_sit_flat_and_check_themselves() {
        let close = crate::Command::Issues(Command::Act {
            project: "p1".into(),
            number: 4,
            act: Act::Close {
                reason: Reason::NotPlanned,
            },
        });
        let json = serde_json::to_string(&close).unwrap();
        assert_eq!(
            json,
            r#"{"command":"issue.act","project":"p1","number":4,"act":"close","reason":"not_planned"}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), close);
        let link = crate::Command::Issues(Command::Link {
            thread: "t1".into(),
            number: Some(4),
        });
        let json = serde_json::to_string(&link).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), link);
        assert!(
            Act::Assignees {
                add: vec!["--repo=x".into()],
                remove: vec![]
            }
            .invalid()
            .is_some()
        );
        assert!(Act::Comment { body: " ".into() }.invalid().is_some());
    }
}
