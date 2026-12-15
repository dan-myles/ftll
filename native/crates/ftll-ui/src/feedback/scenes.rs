//! Issues agents file (I1): the Issues screen's scenes, with a fleet's worth of made-up issues.

use std::collections::BTreeMap;

use ftll_protocol::feedback::{Checkout, Comment, Issue, Page, Query, Report, Stats, Status, Summary};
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
    }
}

pub(crate) fn page() -> Page {
    let issues = vec![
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
            priorities: [0, 2, 3, 2],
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
        project: ProjectId("prj_ftll".into()),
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
            project: ProjectId("prj_ftll".into()),
            seq: 31,
            done: true,
        });
    }
}
