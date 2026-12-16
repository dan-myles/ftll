//! Issues agents file (I1): the Issues screen's scenes, with a fleet's worth of made-up issues.

use std::collections::BTreeMap;

use ftll_protocol::feedback::{
    Checkout, Cleanup, Comment, Issue, Page, Query, Report, Stats, Status, Summary,
};
use ftll_protocol::{MachineId, ProjectId, ThreadId};

use crate::app::State;

const NOW: i64 = 1_765_800_000_000;
const MINUTE: i64 = 60_000;

/// One made-up issue: scenes only.
#[allow(clippy::too_many_arguments)]
fn summary(
    seq: u64,
    title: &str,
    status: Status,
    priority: u8,
    who: &str,
    reports: u32,
    workaround: bool,
    tags: &[&str],
    ago: i64,
) -> Summary {
    Summary {
        seq,
        title: title.into(),
        status,
        priority,
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        reporter: who.into(),
        reports,
        comments: u32::from(seq.is_multiple_of(3)),
        has_workaround: workaround,
        created: NOW - ago * MINUTE - 3 * 60 * MINUTE,
        updated: NOW - ago * MINUTE,
        task: None,
        merged_into: None,
        project: "p-ftll".into(),
        automatic_cleanup: true,
        cleanup: None,
    }
}

pub(crate) fn page() -> Page {
    let mut issues = vec![
        summary(
            14,
            "Stale mise shim makes `cargo nextest` fail in fresh worktrees",
            Status::Triage,
            1,
            "big-pickle on studio",
            3,
            true,
            &["mise", "ci"],
            4,
        ),
        summary(
            13,
            "OpenCode 2.4.6 drops the MCP session after a 30 s idle on build-07",
            Status::Todo,
            2,
            "claude-sonnet-5-5 on build-07",
            1,
            true,
            &["opencode", "mcp"],
            18,
        ),
        summary(
            12,
            "Executor's Cloudflare source returns 403: missing workers-observability.write",
            Status::Blocked,
            2,
            "gpt-6 on pi",
            2,
            false,
            &["executor", "cloudflare"],
            41,
        ),
        summary(
            11,
            "git fetch over iroh relay stalls on packs over 200 MB",
            Status::InProgress,
            1,
            "big-pickle on studio",
            1,
            true,
            &["git", "relay"],
            95,
        ),
        summary(
            10,
            "`ftll_build` can't find the Xcode 27 simulator runtime on mini-2",
            Status::Todo,
            3,
            "claude-sonnet-5-5 on mini-2",
            1,
            false,
            &["builds", "xcode"],
            160,
        ),
        summary(
            9,
            "Bun lockfile drift between web/ and the template breaks install",
            Status::Triage,
            2,
            "gpt-6 on studio",
            1,
            true,
            &["bun", "web"],
            220,
        ),
        summary(
            8,
            "Snapshot test flakes when another build holds the GPU",
            Status::Todo,
            3,
            "big-pickle on build-07",
            2,
            true,
            &["tests", "gpu"],
            300,
        ),
    ];
    issues[1].project = "p-site".into();
    issues[1].priority = 1;
    issues[1].cleanup = Some(Cleanup::Activation {
        entry: "cleanup:activate:1".into(),
    });
    issues[2].cleanup = Some(Cleanup::NeedsYou {
        entry: "cleanup:12:1".into(),
    });
    issues[3].cleanup = Some(Cleanup::Fixing {
        thread: "thr_studio".into(),
    });
    issues[4].priority = 1;
    issues[4].cleanup = Some(Cleanup::Queued);
    let mut statuses = BTreeMap::new();
    for (status, n) in [
        ("triage", 2),
        ("todo", 3),
        ("in_progress", 1),
        ("blocked", 1),
        ("closed", 6),
    ] {
        statuses.insert(status.to_owned(), n);
    }
    Page {
        query: Query::default(),
        total: issues.len() as u32,
        issues,
        stats: Stats {
            open: 7,
            closed: 6,
            statuses,
            by_model: vec![
                ("big-pickle".into(), 6),
                ("claude-sonnet-5-5".into(), 2),
                ("gpt-6".into(), 3),
            ],
            by_machine: vec![
                ("studio".into(), 5),
                ("build-07".into(), 3),
                ("pi".into(), 2),
                ("mini-2".into(), 1),
            ],
            reports: 11,
            with_workaround: 5,
            priorities: [0, 4, 2, 1],
            tags: vec![
                ("ci".into(), 2),
                ("mise".into(), 1),
                ("opencode".into(), 1),
                ("executor".into(), 1),
                ("git".into(), 1),
                ("tests".into(), 1),
            ],
        },
    }
}

fn report(machine: &str, model: &str, ago: i64, workaround: bool) -> Report {
    Report {
        thread: ThreadId(format!("thr_{machine}")),
        project: ProjectId("p-ftll".into()),
        machine: MachineId(machine.into()),
        backend: "opencode".into(),
        model: Some(model.into()),
        captain: None,
        health: "online, opencode 2.4.6 healthy".into(),
        checkout: Some(Checkout {
            workspace: format!("/Users/you/.ftll/satellite/worktrees/ftll-{machine}"),
            branch: Some("i1/issues".into()),
            revision: Some("72104c2".into()),
        }),
        workaround,
        at: NOW - ago * MINUTE,
    }
}

pub(crate) fn issue() -> Issue {
    Issue {
        summary: page().issues[0].clone(),
        intent: "Run the workspace tests before landing task #31.".into(),
        details: "$ cargo nextest run --workspace\nmise ERROR: tool `cargo-nextest@0.9.88` is not installed \
(shim at ~/.local/share/mise/shims/cargo-nextest)\n\nThe shim points at a version this worktree's mise.toml \
doesn't pin. `mise ls` lists 0.9.71 only."
            .into(),
        workaround: Some("Ran `cargo test --workspace` directly; the suite passes.".into()),
        filed: vec![
            report("studio", "opencode/big-pickle", 4, true),
            report("build-07", "anthropic/claude-sonnet-5-5", 26, false),
            report("pi", "openai/gpt-6", 70, true),
        ],
        discussion: vec![Comment {
            author: "you".into(),
            thread: None,
            body: "mise reshim after the toolchain bump should fix it; leaving open until the template pins nextest."
                .into(),
            workaround: false,
            at: NOW - 2 * MINUTE,
        }],
    }
}

fn base(s: &mut State) {
    crate::machines::scenes::fleet_projects(s);
    s.sidebar.clock = Some(NOW);
    s.feedback.open = true;
    s.feedback.page = Some(page());
}

/// The list, with its side panel.
pub fn issues(s: &mut State) {
    base(s);
}

/// One issue's page.
pub fn issue_page(s: &mut State) {
    base(s);
    let issue = issue();
    s.feedback.viewing = Some(issue.summary.seq);
    s.feedback.tags = rune::TextEdit::new(issue.summary.tags.join(", "));
    s.feedback.issue = Some(issue);
}

pub fn activation(s: &mut State) {
    issue_page(s);
    s.feedback.issue.as_mut().unwrap().summary.cleanup = Some(Cleanup::Activation {
        entry: "cleanup:activate:1".into(),
    });
}

pub fn waiting(s: &mut State) {
    issue_page(s);
    s.feedback.issue.as_mut().unwrap().summary.cleanup = Some(Cleanup::NeedsYou {
        entry: "cleanup:14:1".into(),
    });
}

pub fn queued(s: &mut State) {
    issue_page(s);
    s.feedback.issue.as_mut().unwrap().summary.cleanup = Some(Cleanup::Queued);
}

pub fn off(s: &mut State) {
    issue_page(s);
    s.feedback.issue.as_mut().unwrap().summary.automatic_cleanup = false;
}

pub fn fixing(s: &mut State) {
    issue_page(s);
    let row = &mut s.feedback.issue.as_mut().unwrap().summary;
    row.cleanup = Some(Cleanup::Fixing {
        thread: "thr_studio".into(),
    });
    row.task = Some(ftll_protocol::feedback::TaskLink {
        project: row.project.clone(),
        seq: 31,
        done: false,
    });
}

pub fn fixed(s: &mut State) {
    issue_task_done(s);
    let row = &mut s.feedback.issue.as_mut().unwrap().summary;
    row.status = Status::Closed;
    row.cleanup = Some(Cleanup::Fixed {
        thread: "thr_studio".into(),
        pr: "https://example.org/team/app/pull/42".into(),
    });
}

/// None filed yet.
pub fn issues_empty(s: &mut State) {
    base(s);
    s.feedback.page = Some(Page {
        query: Query::default(),
        issues: Vec::new(),
        total: 0,
        stats: Stats::default(),
    });
}

/// An issue made into a Board task that is done: the page offers to close it.
pub fn issue_task_done(s: &mut State) {
    issue_page(s);
    if let Some(issue) = &mut s.feedback.issue {
        issue.summary.status = ftll_protocol::feedback::Status::InProgress;
        issue.summary.task = Some(ftll_protocol::feedback::TaskLink {
            project: ProjectId("p-ftll".into()),
            seq: 31,
            done: true,
        });
    }
}

// Motion (A1): what changes on the Issues screen, each a step that undoes itself when taken
// again, and a scene that plays them in turn. The motion tests take the same steps.

/// A new issue filed at the top of the list (the others move down), and gone again.
pub fn new_issue(s: &mut State) {
    let Some(page) = s.feedback.page.as_mut() else {
        return;
    };
    let top = page.issues.iter().map(|i| i.seq).max().unwrap_or(0);
    if page
        .issues
        .first()
        .is_some_and(|i| i.title.starts_with("Port 7420"))
    {
        page.issues.remove(0);
        page.stats.open -= 1;
        *page.stats.statuses.entry("triage".into()).or_default() -= 1;
    } else {
        let mut issue = page.issues[0].clone();
        issue.seq = top + 1;
        issue.title = "Port 7420 already taken when two constructs start".into();
        issue.status = ftll_protocol::feedback::Status::Triage;
        issue.reports = 1;
        issue.comments = 0;
        issue.task = None;
        page.issues.insert(0, issue);
        page.stats.open += 1;
        *page.stats.statuses.entry("triage".into()).or_default() += 1;
    }
}

/// Another agent hitting an issue already filed: its report count ticks up, and back.
pub fn another_report(s: &mut State) {
    let Some(page) = s.feedback.page.as_mut() else {
        return;
    };
    let Some(issue) = page.issues.get_mut(1) else {
        return;
    };
    let more = issue.reports < 4;
    issue.reports = if more {
        issue.reports + 2
    } else {
        issue.reports - 2
    };
    page.stats.reports = if more {
        page.stats.reports + 2
    } else {
        page.stats.reports - 2
    };
    if let Some((_, n)) = page.stats.by_model.first_mut() {
        *n = if more { *n + 2 } else { *n - 2 };
    }
}

/// Sorted by priority, and back to newest: the rows move to their new places as one.
pub fn sort(s: &mut State) {
    use ftll_protocol::feedback::Sort;
    let Some(page) = s.feedback.page.as_mut() else {
        return;
    };
    let priority = s.feedback.query.sort != Sort::Priority;
    s.feedback.query.sort = if priority { Sort::Priority } else { Sort::Newest };
    page.query.sort = s.feedback.query.sort;
    if priority {
        page.issues
            .sort_by_key(|i| (i.priority, std::cmp::Reverse(i.seq)));
    } else {
        page.issues.sort_by_key(|i| std::cmp::Reverse(i.seq));
    }
}

/// Filtered to In progress, and back to every open issue.
pub fn filter(s: &mut State) {
    use ftll_protocol::feedback::Status;
    let filtered = s.feedback.query.statuses == [Status::InProgress];
    s.feedback.query.statuses = if filtered {
        Vec::new()
    } else {
        vec![Status::InProgress]
    };
    if let Some(page) = s.feedback.page.as_mut() {
        if filtered {
            page.issues = super::scenes::page().issues;
        } else {
            page.issues.retain(|i| i.status == Status::InProgress);
        }
    }
}

/// One issue's page opened from the list, and back.
pub fn open_close(s: &mut State) {
    if s.feedback.viewing.is_some() {
        s.feedback.viewing = None;
        s.feedback.issue = None;
    } else {
        let issue = issue();
        s.feedback.viewing = Some(issue.summary.seq);
        s.feedback.tags = rune::TextEdit::new(issue.summary.tags.join(", "));
        s.feedback.issue = Some(issue);
    }
}

/// The open issue triaged: moved on to In progress at P1, and back.
pub fn triage(s: &mut State) {
    use ftll_protocol::feedback::Status;
    if let Some(issue) = s.feedback.issue.as_mut() {
        let on = issue.summary.status != Status::InProgress;
        issue.summary.status = if on { Status::InProgress } else { Status::Triage };
        issue.summary.priority = if on { 1 } else { 2 };
    }
}

/// Make a task: the open issue becoming Board task #31, and back.
pub fn make_task(s: &mut State) {
    if let Some(issue) = s.feedback.issue.as_mut() {
        issue.summary.task = match issue.summary.task {
            Some(_) => None,
            None => Some(ftll_protocol::feedback::TaskLink {
                project: ProjectId("p-ftll".into()),
                seq: 31,
                done: false,
            }),
        };
    }
}

/// The Issues screen while things change: a new issue arriving, another report of an existing
/// one, sorted by priority and back, filtered and back, then one issue opened, triaged, made a
/// Board task, and back to the list.
pub fn motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    issues(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(new_issue)),
        (1.0, Step::Act(another_report)),
        (1.7, Step::Act(sort)),
        (2.4, Step::Act(sort)),
        (3.1, Step::Act(filter)),
        (3.8, Step::Act(filter)),
        (4.5, Step::Act(open_close)),
        (5.2, Step::Act(triage)),
        (5.9, Step::Act(make_task)),
        (6.6, Step::Act(open_close)),
    ]));
}
