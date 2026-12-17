//! Reviewing a project's pull requests: the list with its filters, one pull request's
//! conversation, checks, files and diff, and acting on it (comment, review, merge, labels,
//! reviewers, close, reopen, ready).
//!
//! The Construct reads GitHub with its shared account and serializes edits per pull request.
//! A retry with the same request ID gets the recorded outcome. Merges name the reviewed
//! commit. The project machine parses patches, writes guides and runs GitLab's CLI.
//!
//! Wire names are dotted under `pr.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::git::{FileChange, PrChecks, PrReview, PrState};
use crate::ids::ProjectId;

/// The most pull requests one `pr.list` returns.
pub const MAX_LIST: u32 = 100;
/// The longest search query.
pub const MAX_QUERY: usize = 256;
/// The longest comment or review body (GitHub's own limit).
pub const MAX_BODY: usize = 65_536;
/// The most labels or reviewers one act adds or removes.
pub const MAX_NAMES: usize = 20;
/// The longest label name or login.
pub const MAX_NAME: usize = 100;
/// The most remarks (reviews and comments) a view carries: the newest.
pub const MAX_REMARKS: usize = 200;
/// The most files a view lists.
pub const MAX_FILES: usize = 3_000;
/// The most patch text a `pr.diff` carries inline; files past it come without their patch.
pub const DIFF_INLINE: usize = 2 * 1024 * 1024;

/// Which pull requests the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    /// Every open one.
    #[default]
    Open,
    /// Open ones that ask the signed-in user for a review.
    ReviewRequested,
    /// Open ones the signed-in user opened.
    Mine,
    /// Closed and merged ones.
    Closed,
}

impl Filter {
    pub const ALL: [Filter; 4] = [
        Filter::Open,
        Filter::ReviewRequested,
        Filter::Mine,
        Filter::Closed,
    ];

    /// What the filter's tab says.
    pub fn name(self) -> &'static str {
        match self {
            Filter::Open => "Open",
            Filter::ReviewRequested => "Needs my review",
            Filter::Mine => "Mine",
            Filter::Closed => "Closed",
        }
    }
}

/// A label, with GitHub's colour (six hex digits, no `#`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    #[serde(default)]
    pub color: String,
}

/// One pull request in the list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Row {
    pub number: u64,
    pub title: String,
    pub author: Option<String>,
    pub state: PrState,
    pub head: String,
    pub base: String,
    pub updated: Millis,
    pub checks: PrChecks,
    pub review: PrReview,
    #[serde(default)]
    pub labels: Vec<Label>,
    pub additions: u32,
    pub deletions: u32,
}

/// One check on the head.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Check {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub name: String,
    pub outcome: CheckOutcome,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOutcome {
    Pending,
    Passed,
    Failed,
    /// Skipped or neutral.
    Quiet,
}

/// A review or a comment, oldest first in a view.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Remark {
    pub id: String,
    pub author: Option<String>,
    pub body: String,
    /// A review's verdict; `None` for a comment.
    pub verdict: Option<Verdict>,
    pub at: Millis,
}

/// A file the pull request changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub change: FileChange,
    pub additions: u32,
    pub deletions: u32,
}

/// Whether GitHub would merge it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mergeable {
    /// Merges cleanly and nothing blocks it.
    Clean,
    /// Its branch conflicts with the base.
    Conflicting,
    /// Required checks or reviews are missing.
    Blocked,
    /// Behind its base, where the base requires it to be up to date.
    Behind,
    /// GitHub hasn't worked it out yet, or the pull request isn't open.
    #[default]
    Unknown,
}

/// GitHub orders a stack from its base to the newest layer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stack {
    pub number: u64,
    pub base: String,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub number: u64,
    pub head: String,
    pub state: PrState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    Left,
    Right,
}

/// An outdated comment has no current line. It still belongs in the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LineComment {
    pub id: u64,
    pub at: Millis,
    pub parent: Option<u64>,
    pub author: Option<String>,
    pub path: String,
    pub side: Side,
    pub line: Option<u32>,
    pub body: String,
}

/// One pull request, as its page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct View {
    pub row: Row,
    #[serde(default)]
    pub stack: Option<Stack>,
    #[serde(default)]
    pub inline: Vec<LineComment>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub url: String,
    pub body: String,
    /// The head commit it was read at: what a merge names.
    pub head_oid: String,
    pub mergeable: Mergeable,
    /// Logins (and `org/team` names) asked for a review and not yet heard from.
    #[serde(default)]
    pub requested: Vec<String>,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub remarks: Vec<Remark>,
    #[serde(default)]
    pub files: Vec<File>,
    /// The signed-in user, so the page can tell their own pull request (GitHub won't let them
    /// approve it).
    pub me: Option<String>,
}

/// One file of a pull request's diff: the patch for it, headers included, or `None` past
/// [`DIFF_INLINE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub path: String,
    pub patch: Option<String>,
}

/// A review's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approve,
    RequestChanges,
    Comment,
}

/// How a merge lands on the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Squash,
    Merge,
    Rebase,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Squash => "Squash and merge",
            Method::Merge => "Merge commit",
            Method::Rebase => "Rebase and merge",
        }
    }
}

/// What to do to a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    /// Reply to an existing review thread by its top-level comment id.
    LineReply {
        parent: u64,
        body: String,
    },
    /// Post a comment on the selected side of the reviewed commit.
    LineComment {
        head: String,
        path: String,
        side: Side,
        line: u32,
        #[serde(default)]
        start: Option<u32>,
        body: String,
    },
    Comment {
        body: String,
    },
    Review {
        head: String,
        verdict: Verdict,
        #[serde(default)]
        body: String,
    },
    /// Merge it if its head is still `head` (the commit the user reviewed), then delete its
    /// branch on the remote when asked and it lives in the same repository. The checkout on the
    /// machine is never touched.
    Merge {
        method: Method,
        head: String,
        #[serde(default)]
        delete_branch: bool,
    },
    Labels {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    Reviewers {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    Close,
    Reopen,
    /// A draft becomes ready for review.
    Ready,
}

impl Act {
    /// Why it can't be sent as it is, in a sentence; `None` when it can.
    pub fn invalid(&self) -> Option<String> {
        let names = |add: &[String], remove: &[String]| {
            if add.is_empty() && remove.is_empty() {
                return Some("Nothing to add or remove".to_owned());
            }
            if add.len() + remove.len() > MAX_NAMES {
                return Some(format!("At most {MAX_NAMES} at once"));
            }
            add.iter().chain(remove).find_map(|n| {
                let bad = n.trim().is_empty()
                    || n.len() > MAX_NAME
                    || n.starts_with('-')
                    || n.chars().any(|c| c.is_control() || c == ',');
                bad.then(|| format!("“{n}” isn't a name GitHub takes"))
            })
        };
        match self {
            Act::LineComment {
                head,
                path,
                line,
                start,
                ..
            } if !(7..=64).contains(&head.len())
                || !head.bytes().all(|b| b.is_ascii_hexdigit())
                || path.is_empty()
                || path.len() > 4096
                || path.chars().any(char::is_control)
                || *line == 0
                || start.is_some_and(|n| n == 0 || n >= *line) =>
            {
                Some("Choose lines in the reviewed diff.".into())
            }
            Act::LineReply { parent: 0, .. } => Some("Choose a review thread.".into()),
            Act::LineReply { body, .. } | Act::LineComment { body, .. } | Act::Comment { body }
                if body.trim().is_empty() =>
            {
                Some("The comment is empty".into())
            }
            Act::LineReply { body, .. }
            | Act::LineComment { body, .. }
            | Act::Comment { body }
            | Act::Review { body, .. }
                if body.len() > MAX_BODY =>
            {
                Some(format!("Over {MAX_BODY} characters"))
            }
            Act::Review {
                verdict: Verdict::RequestChanges | Verdict::Comment,
                body,
                ..
            } if body.trim().is_empty() => Some("Say what to change".into()),
            Act::Review { head, .. } | Act::Merge { head, .. }
                if head.len() < 7 || head.len() > 64 || !head.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Some("Name the head commit you reviewed.".into())
            }
            Act::Labels { add, remove } | Act::Reviewers { add, remove } => names(add, remove),
            _ => None,
        }
    }

    /// Whether it may change what's on the user's base branch or close the pull request: the
    /// page asks before it sends one.
    pub fn weighty(&self) -> bool {
        matches!(self, Act::Merge { .. } | Act::Close)
    }
}

/// One reading stop. The satellite only accepts paths in the patch it supplied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub path: String,
    pub title: String,
    pub note: String,
}

/// Pull request commands. Reading needs `read`. Acting and model use need `operate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The project's pull requests that pass `filter` and match `query` (GitHub's search
    /// syntax), most recently updated first.
    #[serde(rename = "pr.list")]
    List {
        project: ProjectId,
        #[serde(default)]
        filter: Filter,
        /// The commander narrows the newest MAX_LIST matches to this named swarm's linked PRs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        captain: Option<crate::captain::CaptainId>,
        #[serde(default)]
        query: String,
        limit: u32,
    },
    #[serde(rename = "pr.view")]
    View { project: ProjectId, number: u64 },
    /// Its diff against its base, a patch per file.
    #[serde(rename = "pr.diff")]
    Diff {
        project: ProjectId,
        number: u64,
        /// When supplied, reject a patch read after the reviewed branch moved.
        #[serde(default)]
        head: Option<String>,
    },
    /// Generate a reading order and review questions without posting a review.
    #[serde(rename = "pr.guide")]
    Guide {
        project: ProjectId,
        number: u64,
        thread: crate::ThreadId,
        head: String,
    },
    /// Act on it. Replies `Accepted` once GitHub took it; read the page again for its new state.
    #[serde(rename = "pr.act")]
    Act {
        project: ProjectId,
        number: u64,
        #[serde(flatten)]
        act: Act,
    },
}

impl Command {
    pub fn project(&self) -> &ProjectId {
        match self {
            Command::List { project, .. }
            | Command::View { project, .. }
            | Command::Diff { project, .. }
            | Command::Guide { project, .. }
            | Command::Act { project, .. } => project,
        }
    }

    /// Whether it changes anything. The rest are reads: no receipt is kept, and a repeat runs
    /// again.
    pub fn changes(&self) -> bool {
        matches!(self, Command::Act { .. } | Command::Guide { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "pr.list")]
    List {
        rows: Vec<Row>,
        /// The signed-in user.
        me: Option<String>,
    },
    #[serde(rename = "pr.view")]
    View { view: Box<View> },
    #[serde(rename = "pr.guide")]
    Guide { head: String, stops: Vec<Stop> },
    #[serde(rename = "pr.diff")]
    Diff {
        files: Vec<Patch>,
        /// Files past [`DIFF_INLINE`] came without their patch.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acts_sit_flat_in_their_command_and_check_themselves() {
        let merge = crate::Command::Pulls(Command::Act {
            project: "p1".into(),
            number: 7,
            act: Act::Merge {
                method: Method::Squash,
                head: "0123456789abcdef".into(),
                delete_branch: true,
            },
        });
        let json = serde_json::to_string(&merge).unwrap();
        assert_eq!(
            json,
            r#"{"command":"pr.act","project":"p1","number":7,"act":"merge","method":"squash","head":"0123456789abcdef","delete_branch":true}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), merge);
        let list = crate::Reply::Pulls(Reply::List {
            rows: Vec::new(),
            me: Some("me".into()),
        });
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&json).unwrap(), list);

        let no = |act: Act| act.invalid().is_some();
        assert!(no(Act::Comment { body: "  ".into() }));
        assert!(no(Act::Review {
            head: "0123456789abcdef".into(),
            verdict: Verdict::RequestChanges,
            body: String::new()
        }));
        assert!(!no(Act::Review {
            head: "0123456789abcdef".into(),
            verdict: Verdict::Approve,
            body: String::new()
        }));
        assert!(no(Act::Review {
            head: "HEAD".into(),
            verdict: Verdict::Approve,
            body: String::new()
        }));
        assert!(serde_json::from_str::<Act>(r#"{"act":"review","verdict":"approve"}"#).is_err());
        assert!(no(Act::Merge {
            method: Method::Merge,
            head: "HEAD".into(),
            delete_branch: false
        }));
        // A name can't smuggle a flag or a second name into gh's arguments.
        assert!(no(Act::Labels {
            add: vec!["--repo=x".into()],
            remove: vec![]
        }));
        assert!(no(Act::Reviewers {
            add: vec!["a,b".into()],
            remove: vec![]
        }));
        assert!(!no(Act::Labels {
            add: vec!["bug".into()],
            remove: vec!["needs triage".into()]
        }));
    }
}
