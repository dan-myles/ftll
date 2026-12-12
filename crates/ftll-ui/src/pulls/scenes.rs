//! Pull requests (N3) for `--snap`: the list beside an open pull request's conversation, its
//! merge card, its checks, its files, and a machine without `gh`.

use ftll_client::Update;
use ftll_protocol::git::{FileChange, PrChecks, PrReview, PrState};
use ftll_protocol::pulls::{
    self, Check, CheckOutcome, File, Filter, Label, Mergeable, Patch, Remark, Row, Verdict, View,
};
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError};

use super::{MergeAsk, Tab};
use crate::app::State;

/// The project the scenes open.
pub const PROJECT: &str = "p-ftll";
/// The scenes' clock: four hours after the projects scene's threads, so every time reads as one
/// would in use and snapshots don't move.
pub const NOW: i64 = crate::scenes::SCENE_EPOCH + 4 * 3_600_000;

fn row(number: u64, title: &str, author: &str, state: PrState, checks: PrChecks, hours: i64) -> Row {
    Row {
        number,
        title: title.into(),
        author: Some(author.into()),
        state,
        head: format!("feat/{number}"),
        base: "main".into(),
        updated: NOW - hours * 3_600_000,
        checks,
        review: PrReview::None,
        labels: Vec::new(),
        additions: 12,
        deletions: 3,
    }
}

pub fn rows() -> Vec<Row> {
    vec![
        Row {
            labels: vec![
                Label {
                    name: "perf".into(),
                    color: "0e8a16".into(),
                },
                Label {
                    name: "ui".into(),
                    color: "1d76db".into(),
                },
            ],
            additions: 184,
            deletions: 41,
            ..row(
                96,
                "Hub overview counts come from totals and indexes",
                "ana",
                PrState::Open,
                PrChecks::Passing,
                1,
            )
        },
        row(
            95,
            "Clients watching hubs share one read per change",
            "bo",
            PrState::Open,
            PrChecks::Pending,
            3,
        ),
        row(
            94,
            "Composer gaps to parity",
            "you",
            PrState::Draft,
            PrChecks::Failing,
            20,
        ),
        row(
            93,
            "Many strays during a held write make one more",
            "cy",
            PrState::Open,
            PrChecks::Passing,
            50,
        ),
        row(
            91,
            "The swarm page finished",
            "ana",
            PrState::Open,
            PrChecks::None,
            120,
        ),
    ]
}

pub fn page() -> View {
    let mut first = rows().remove(0);
    first.review = PrReview::ChangesRequested;
    View {
        row: first,
        url: "https://github.com/o/ftll/pull/96".into(),
        body: "Overview counts were folded from the whole history on every change. They now come from \
               running totals kept with each write, and from the indexes the inbox already has.\n\n\
               - `hub_totals` holds one row per hub\n- the fold reads it once\n"
            .into(),
        head_oid: "c591b441a2b3c4d5e6f708192a3b4c5d6e7f8091".into(),
        mergeable: Mergeable::Blocked,
        requested: vec!["bo".into()],
        checks: vec![
            Check {
                name: "test (macos)".into(),
                outcome: CheckOutcome::Passed,
                url: Some("https://ci/1".into()),
            },
            Check {
                name: "lint".into(),
                outcome: CheckOutcome::Passed,
                url: None,
            },
            Check {
                name: "release budget".into(),
                outcome: CheckOutcome::Pending,
                url: None,
            },
        ],
        remarks: vec![
            Remark {
                id: "C1".into(),
                author: Some("ana".into()),
                body: "Ready for a look. The 50k simulation passed locally.".into(),
                verdict: None,
                at: NOW - 2 * 3_600_000,
            },
            Remark {
                id: "R1".into(),
                author: Some("cy".into()),
                body: "The totals row needs a migration step of its own, not an edit to step 4.".into(),
                verdict: Some(Verdict::RequestChanges),
                at: NOW - 3_600_000,
            },
        ],
        files: vec![File {
            path: "crates/ftll-commander/src/hub/overview.rs".into(),
            change: FileChange::Modified,
            additions: 184,
            deletions: 41,
        }],
        me: Some("you".into()),
    }
}

fn reply(s: &mut State, request: &RequestId, reply: Reply) {
    s.apply(Update::Replied {
        request: request.clone(),
        reply,
    });
}

/// The screen open on the project, its list and first page read.
pub fn list(s: &mut State) {
    crate::scenes::projects(s);
    s.sidebar.clock = Some(NOW);
    s.open_pulls(PROJECT.into());
    // Headless scenes have no outbox, so the read above couldn't go: its reply comes next.
    s.notice = None;
    let id = RequestId("pulls-list".into());
    s.pulls.listing = Some(id.clone());
    reply(
        s,
        &id,
        Reply::Pulls(pulls::Reply::List {
            rows: rows(),
            me: Some("you".into()),
        }),
    );
    let id = RequestId("pulls-view".into());
    s.pulls.viewing = Some(id.clone());
    reply(
        s,
        &id,
        Reply::Pulls(pulls::Reply::View {
            view: Box::new(page()),
        }),
    );
    s.notice = None;
}

pub fn swarm(s: &mut State) {
    list(s);
    let captain = crate::captains::scenes::captain();
    s.pulls.captain = Some(captain.id.clone());
    s.store.hubs.captains = vec![captain];
    s.pulls.rows.truncate(2);
}

pub fn swarm_menu(s: &mut State) {
    swarm(s);
    s.pulls.choose_swarm = true;
}

pub fn merge(s: &mut State) {
    list(s);
    s.pulls.merge = Some(MergeAsk {
        method: pulls::Method::Squash,
        delete_branch: true,
    });
}

pub fn approved(s: &mut State) {
    list(s);
    if let Some(page) = &mut s.pulls.page {
        page.row.review = PrReview::Approved;
        page.requested.clear();
        page.mergeable = Mergeable::Clean;
        page.remarks.push(Remark {
            id: "R2".into(),
            author: Some("you".into()),
            body: "The migration is separate now.".into(),
            verdict: Some(Verdict::Approve),
            at: NOW - 30_000,
        });
    }
}

pub fn checks(s: &mut State) {
    list(s);
    s.pulls.tab = Tab::Checks;
}

pub fn files(s: &mut State) {
    list(s);
    s.pulls.tab = Tab::Files;
    let id = RequestId("pulls-diff".into());
    s.pulls.diffing = Some(id.clone());
    reply(
        s,
        &id,
        Reply::Pulls(pulls::Reply::Diff {
            files: vec![Patch {
                path: "crates/ftll-commander/src/hub/overview.rs".into(),
                patch: Some(
                    "diff --git a/crates/ftll-commander/src/hub/overview.rs b/crates/ftll-commander/src/hub/overview.rs\n\
                     --- a/crates/ftll-commander/src/hub/overview.rs\n\
                     +++ b/crates/ftll-commander/src/hub/overview.rs\n\
                     @@ -10,7 +10,8 @@ pub fn counts(store: &Store, hub: &HubId) -> Counts {\n\
                     -    let events = store.history(hub)?;\n\
                     -    events.iter().fold(Counts::default(), Counts::add)\n\
                     +    // One row per hub, kept with each write.\n\
                     +    let totals = store.totals(hub)?;\n\
                     +    Counts::from(totals)\n\
                      }\n"
                        .into(),
                ),
            }],
            cut: false,
        }),
    );
}

/// Waiting on a review: the filter whose rows are amber.
pub fn review_requested(s: &mut State) {
    list(s);
    s.pulls.filter = Filter::ReviewRequested;
    s.pulls.rows.truncate(2);
}

pub fn no_gh(s: &mut State) {
    crate::scenes::projects(s);
    s.sidebar.clock = Some(NOW);
    s.open_pulls(PROJECT.into());
    // Headless scenes have no outbox, so the read above couldn't go: its reply comes next.
    s.notice = None;
    let id = RequestId("pulls-list".into());
    s.pulls.listing = Some(id.clone());
    s.apply(Update::Failed {
        request: id,
        command: None,
        error: RpcError::new(
            ErrorCode::Unsupported,
            ftll_protocol::git::Forge::Missing.why().unwrap_or_default(),
        ),
    });
}

// Issues (N3)
pub fn issue_rows() -> Vec<ftll_protocol::issues::Row> {
    use ftll_protocol::issues::{IssueState, Row as IssueRow};
    let issue = |number: u64, title: &str, author: &str, labels: &[&str], hours: i64| IssueRow {
        number,
        title: title.into(),
        author: Some(author.into()),
        state: IssueState::Open,
        updated: NOW - hours * 3_600_000,
        labels: labels
            .iter()
            .map(|name| Label {
                name: (*name).into(),
                color: "d73a4a".into(),
            })
            .collect(),
        assignees: Vec::new(),
    };
    vec![
        IssueRow {
            assignees: vec!["you".into()],
            ..issue(
                42,
                "The sidebar flickers when a swarm wakes",
                "ana",
                &["bug", "ui"],
                2,
            )
        },
        issue(41, "Pairing over Tailscale asks twice", "bo", &["fleet"], 6),
        issue(39, "Search misses words in tool output", "cy", &[], 30),
        issue(36, "Export a thread as markdown", "you", &["idea"], 90),
    ]
}

pub fn issue_page() -> ftll_protocol::issues::View {
    use ftll_protocol::issues::{Comment, View as IssueView};
    IssueView {
        row: issue_rows().remove(0),
        url: "https://github.com/o/ftll/issues/42".into(),
        body: "When a swarm's orchestrator wakes, every row in the sidebar redraws for a frame.\n\n\
               1. Open two swarms\n2. Let one wake on a timer\n"
            .into(),
        comments: vec![Comment {
            id: "IC1".into(),
            author: Some("bo".into()),
            body: "Seen it too, only with the L frame on.".into(),
            at: NOW - 3_600_000,
        }],
        me: Some("you".into()),
    }
}

/// The Issues half, its list and first page read, one thread already working on it.
pub fn issues(s: &mut State) {
    use ftll_protocol::issues::{Reply as IssueReply, ThreadIssue};
    list(s);
    s.pulls.kind = super::Kind::Issues;
    if let Some(t) = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "t-stream")
    {
        t.issue = Some(ThreadIssue {
            number: 42,
            url: "https://github.com/o/ftll/issues/42".into(),
            title: "The sidebar flickers when a swarm wakes".into(),
        });
    }
    let id = RequestId("issues-list".into());
    s.pulls.issues.listing = Some(id.clone());
    reply(
        s,
        &id,
        Reply::Issues(IssueReply::List {
            rows: issue_rows(),
            me: Some("you".into()),
        }),
    );
    let id = RequestId("issues-view".into());
    s.pulls.issues.viewing = Some(id.clone());
    reply(
        s,
        &id,
        Reply::Issues(IssueReply::View {
            view: Box::new(issue_page()),
        }),
    );
    s.notice = None;
}

pub fn issues_close(s: &mut State) {
    issues(s);
    s.pulls.issues.closing = true;
}

pub fn saved(s: &mut State) {
    use super::saved::{Saved, Sort};
    list(s);
    s.pulls.views.open = true;
    s.pulls.query = rune::TextEdit::new("label:perf");
    s.keys.remembered.pull_views = [
        ("Performance", Filter::Open, "label:perf", Sort::Newest),
        ("My release fixes", Filter::Mine, "base:release", Sort::Updated),
        (
            "Small reviews",
            Filter::ReviewRequested,
            "draft:false",
            Sort::Smallest,
        ),
    ]
    .into_iter()
    .map(|(name, filter, query, sort)| Saved {
        project: PROJECT.into(),
        name: name.into(),
        filter,
        query: query.into(),
        sort,
    })
    .collect();
}
