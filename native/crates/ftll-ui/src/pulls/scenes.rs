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
        stack: None,
        inline: vec![],
        notes: vec![],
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
                summary: None,
                started: None,
                completed: None,
                name: "test (macos)".into(),
                outcome: CheckOutcome::Passed,
                url: Some("https://ci/1".into()),
            },
            Check {
                summary: None,
                started: None,
                completed: None,
                name: "lint".into(),
                outcome: CheckOutcome::Passed,
                url: None,
            },
            Check {
                summary: None,
                started: None,
                completed: None,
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
                     @@ -10,3 +10,4 @@ pub fn counts(store: &Store, hub: &HubId) -> Counts {\n\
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
        issue(41, "Pairing over a relay asks twice", "bo", &["fleet"], 6),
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
        captain: None,
        filter,
        query: query.into(),
        sort,
    })
    .collect();
}

pub fn stack(s: &mut State) {
    list(s);
    let page = s.pulls.page.as_mut().unwrap();
    page.row.base = "feat/95".into();
    page.stack = Some(pulls::Stack {
        number: 8,
        base: "main".into(),
        layers: [
            (93, PrState::Merged),
            (95, PrState::Open),
            (96, PrState::Open),
            (97, PrState::Draft),
        ]
        .into_iter()
        .map(|(number, state)| pulls::Layer {
            title: None,
            base: None,
            number,
            head: format!("feat/{number}"),
            state,
        })
        .collect(),
    });
    s.pulls.stack_open = true;
}

pub fn inline(s: &mut State) {
    use rune_kit::diff::{LineRange, LineRef, Side};
    files(s);
    s.pulls.page.as_mut().unwrap().inline.push(pulls::LineComment {
        id: 7,
        at: NOW - 900_000,
        parent: None,
        author: Some("ana".into()),
        path: "crates/ftll-commander/src/hub/overview.rs".into(),
        side: pulls::Side::Right,
        line: Some(10),
        body: "Do we update this count on rollback too?".into(),
    });
    s.pulls.start_line(
        s.keys.remembered.language,
        LineRange::line(0, LineRef::new(Side::New, 11)),
    );
}

pub fn tour(s: &mut State) {
    files(s);
    s.selected = Some("t-sqlite".into());
    s.pulls.tab = Tab::Guide;
    let mut patches = s.pulls.diff.files().to_vec();
    patches.push(rune_kit::diff::FileDiff::from_texts(
        "crates/ftll-store/src/hub.rs",
        "",
        "fn update_totals(tx: &Transaction, hub: &HubId) {\n    tx.increment(hub);\n}\n",
    ));
    s.pulls.guide = super::guide::Guide::from_files(&patches);
    s.pulls.diff.set_files(patches);
}

pub fn written() -> Reply {
    Reply::Pulls(pulls::Reply::Guide {
        head:page().head_oid,
        stops:vec![pulls::Stop{
            path:"crates/ftll-commander/src/hub/overview.rs".into(),
            title:"Read the totals before tracing writes".into(),
            note:"The overview now reads a single row per hub. What does a hub show before its first write, or when a transaction rolls back?".into(),
        }],
    })
}

pub fn guide(s: &mut State) {
    tour(s);
    let id = RequestId("review-guide".into());
    s.pulls.guide.writing = Some(id.clone());
    reply(s, &id, written());
}

/// The guide arrives, then the reader steps to the next file and back.
pub fn motion_guide(s: &mut State) {
    use crate::motion::{Feed, Step};
    tour(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(super::guide::write)),
        (
            0.9,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.pulls.guide.writing.clone()?,
                    reply: written(),
                })
            }),
        ),
        (1.6, Step::Act(|s| super::guide::step(s, true))),
        (2.2, Step::Act(|s| super::guide::step(s, false))),
    ]));
}

fn github(s: &mut State) {
    let project = s
        .store
        .shell
        .projects
        .iter_mut()
        .find(|p| p.id.as_str() == PROJECT)
        .unwrap();
    project.repo = ftll_protocol::repos::RepoKey::parse("github.com/dan/ftll");
    project.remote = Some("https://github.com/dan/ftll.git".into());
    s.pulls.detail = true;
    let page = s.pulls.page.as_mut().unwrap();
    page.url = "https://github.com/dan/ftll/pull/96".into();
    page.row.title = "Keep running totals for each swarm".into();
    page.body =
        "The overview reads one row per swarm. Each write updates the totals in the same transaction.".into();
    page.checks[2].outcome = CheckOutcome::Passed;
    page.remarks[0].body = "The 50k simulation passed locally.".into();
    page.remarks[1].body = "Add a new migration for the totals table. Keep step 4 unchanged.".into();
    page.files.push(File {
        path: "crates/ftll-store/src/hub.rs".into(),
        change: FileChange::Added,
        additions: 3,
        deletions: 0,
    });
    page.row.additions += 3;
    s.pulls.rows[0] = page.row.clone();
}

pub fn github_changes(s: &mut State) {
    list(s);
    github(s);
}

pub fn github_approved(s: &mut State) {
    approved(s);
    github(s);
    let page = s.pulls.page.as_mut().unwrap();
    page.remarks.remove(0);
    page.remarks[0].verdict = Some(Verdict::Approve);
    page.remarks[0].body = "The migration is separate now.".into();
    page.remarks[1].author = Some("bo".into());
    page.remarks[1].body = "Rollback coverage looks good.".into();
}

pub fn github_stack(s: &mut State) {
    stack(s);
    github(s);
    s.pulls.tab = Tab::Stack;
    let stack = s.pulls.page.as_mut().unwrap().stack.as_mut().unwrap();
    for (layer, (title, base)) in stack.layers.iter_mut().zip([
        ("Add the totals table", "main"),
        ("Speed up Inbox counts", "main"),
        ("Keep running totals for each swarm", "feat/95"),
        ("Update the overview UI", "feat/96"),
    ]) {
        layer.title = Some(title.into());
        layer.base = Some(base.into());
    }
}

pub fn github_tour(s: &mut State) {
    tour(s);
    github(s);
}

pub fn github_guide(s: &mut State) {
    guide(s);
    github(s);
}

pub fn github_files(s: &mut State) {
    github_tour(s);
    s.pulls.tab = Tab::Files;
    let page = s.pulls.page.as_mut().unwrap();
    page.files[0].additions = 3;
    page.files[0].deletions = 2;
    page.row.additions = 6;
    page.row.deletions = 2;
    s.pulls.diff.set_collapsed(1, true);
}

pub fn github_head_moved(s: &mut State) {
    github_files(s);
    s.pulls.guide.seen.clear();
    s.pulls.act_error =
        Some(ftll_protocol::RpcError::head_moved(&s.pulls.page.as_ref().unwrap().head_oid).message);
}

pub fn github_review(s: &mut State) {
    github_files(s);
    s.pulls.review = Some(super::review::Draft {
        verdict: Verdict::Approve,
        body: rune::TextEdit::new("The migration is separate now."),
        checking: None,
    });
}

pub fn github_work(s: &mut State) {
    github_changes(s);
    s.work_from_review();
    let work = s.git.actions.work.as_mut().unwrap();
    work.setup.as_mut().unwrap().message = rune::TextEdit::new("Check how the totals handle rollbacks.");
    let page = s.pulls.page.as_ref().unwrap();
    work.found = Some(ftll_protocol::git::PrInfo {
        number: page.row.number,
        title: page.row.title.clone(),
        url: page.url.clone(),
        head: page.row.head.clone(),
        base: page.row.base.clone(),
        state: page.row.state,
        ..Default::default()
    });
}

pub fn github_browser(s: &mut State) {
    github_changes(s);
    s.pulls_back();
    s.store.hubs.captains = vec![crate::captains::scenes::captain()];
    s.pulls.rows.truncate(1);
    s.pulls.rows.extend([
        Row {
            review: PrReview::Approved,
            ..row(
                95,
                "Speed up Inbox counts",
                "bo",
                PrState::Open,
                PrChecks::Passing,
                2,
            )
        },
        row(
            93,
            "Add the totals table",
            "cy",
            PrState::Open,
            PrChecks::Passing,
            4,
        ),
        Row {
            head: "ftll/diff-view".into(),
            ..row(
                92,
                "Preserve the diff cursor",
                "dan",
                PrState::Open,
                PrChecks::Pending,
                5,
            )
        },
    ]);
}

pub fn github_saved(s: &mut State) {
    github_browser(s);
    let query = "is:open review-requested:@me";
    s.keys.remembered.pull_views = vec![super::saved::Saved {
        project: PROJECT.into(),
        name: "My reviews".into(),
        captain: None,
        filter: Filter::Open,
        query: query.into(),
        sort: super::saved::Sort::Newest,
    }];
    s.pulls.views.applied = true;
    s.pulls.searched = query.into();
    s.pulls.query = rune::TextEdit::new(query);
    s.pulls.rows.truncate(2);
}

pub fn github_swarm(s: &mut State) {
    github_browser(s);
    let swarm = &mut s.store.hubs.captains[0];
    swarm.name = "Rust upgrades".into();
    s.pulls.captain = Some(swarm.id.clone());
    s.pulls.searched = "swarm:rust-upgrades".into();
    s.pulls.query = s.pull_query_text(s.pulls.captain.as_ref(), "");
    s.pulls.rows.truncate(2);
}
