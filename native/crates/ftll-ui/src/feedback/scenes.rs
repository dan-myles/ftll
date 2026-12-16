//! Issues agents file (I1): the Issues screen's scenes, with a fleet's worth of made-up issues.

use std::collections::BTreeMap;

use ftll_protocol::feedback::{Checkout, Cleanup, Issue, Page, Query, Report, Stats, Status, Summary};
use ftll_protocol::{MachineId, ProjectId, ThreadId};

use crate::app::State;

const NOW: i64 = 1_765_800_000_000;
const MINUTE: i64 = 60_000;

/// One made-up issue: scenes only.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per field of a made-up issue in a scene"
)]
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
        comments: 0,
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
            42,
            "Simulator image missing",
            Status::Triage,
            1,
            "Codex on stapler",
            3,
            true,
            &["iOS"],
            5,
        ),
        summary(
            41,
            "Cloned repos lose the executable bit",
            Status::Todo,
            2,
            "Claude Code on forge",
            1,
            false,
            &["git"],
            18,
        ),
        summary(
            40,
            "Device lease stays busy after the thread ends",
            Status::Blocked,
            1,
            "Codex on studio",
            2,
            true,
            &["devices"],
            60,
        ),
        summary(
            39,
            "Build cache keeps expiring",
            Status::InProgress,
            2,
            "Codex on forge",
            3,
            false,
            &["builds"],
            180,
        ),
        summary(
            38,
            "No preview for wide screenshots",
            Status::Triage,
            3,
            "Claude Code on stapler",
            1,
            true,
            &["desktop"],
            1440,
        ),
    ];
    issues[0].created = NOW - 1440 * MINUTE;
    issues[1].project = "p-site".into();
    issues[1].cleanup = Some(Cleanup::Activation {
        entry: "cleanup:activate:1".into(),
    });
    issues[2].cleanup = Some(Cleanup::NeedsYou {
        entry: "cleanup:40:1".into(),
    });
    issues[3].cleanup = Some(Cleanup::Fixing {
        thread: "thr_studio".into(),
    });
    let mut statuses = BTreeMap::new();
    for (status, n) in [
        ("triage", 2),
        ("todo", 1),
        ("in_progress", 1),
        ("blocked", 1),
        ("closed", 18),
    ] {
        statuses.insert(status.to_owned(), n);
    }
    Page {
        query: Query::default(),
        total: issues.len() as u32,
        issues,
        stats: Stats {
            open: 5,
            closed: 18,
            statuses,
            by_model: vec![("Codex".into(), 8), ("Claude Code".into(), 2)],
            by_machine: vec![("stapler".into(), 4), ("forge".into(), 4), ("studio".into(), 2)],
            reports: 10,
            with_workaround: 3,
            priorities: [0, 2, 2, 1],
            tags: ["iOS", "git", "devices", "builds", "desktop"]
                .into_iter()
                .map(|tag| (tag.into(), 1))
                .collect(),
        },
    }
}

fn report(machine: &str, branch: &str, revision: &str, ago: i64) -> Report {
    Report {
        thread: ThreadId(format!("thr_{revision}")),
        project: ProjectId("p-ftll".into()),
        machine: MachineId(machine.into()),
        backend: "opencode".into(),
        model: Some("GPT-6.3".into()),
        captain: None,
        health: "Online".into(),
        checkout: Some(Checkout {
            workspace: "~/work/ftll".into(),
            branch: Some(branch.into()),
            revision: Some(revision.into()),
        }),
        workaround: ago == 5,
        at: NOW - ago * MINUTE,
    }
}

pub(crate) fn issue() -> Issue {
    let mut summary = page().issues[0].clone();
    summary.tags.push("simulators".into());
    Issue {
        summary,
        intent: "Running the iOS smoke test before merging the pairing fix.".into(),
        details: "simctl: No available devices for iOS 18.5".into(),
        workaround: Some(
            "Run the test on studio. It has the iOS 18.5 runtime and an available simulator.".into(),
        ),
        filed: vec![
            report("stapler", "main", "45ae18c", 5),
            report("studio", "fix/pairing", "b8ded91", 26),
            report("stapler", "main", "93c88e4", 1440),
        ],
        discussion: vec![],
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
        entry: "cleanup:42:1".into(),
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

pub fn issue_assigned(s: &mut State) {
    issue_page(s);
    if let Some(issue) = &mut s.feedback.issue {
        issue.summary.task = Some(ftll_protocol::feedback::TaskLink {
            project: ProjectId("p-ftll".into()),
            seq: 10_412,
            done: false,
        });
    }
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
