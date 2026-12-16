//! Issues agents file (I1) through a commander over real links: workers on two satellites call
//! `ftll_issue` over their satellite's MCP endpoint; an app reads and triages with `feedback.*`.
//!
//! - A report is filed with FTLL's context (machine, health, checkout and revision, thread,
//!   model), never the agent's; the second report of the same problem joins it; a different
//!   problem opens another; `search` finds the open one.
//! - Secrets the commander holds, and token shapes, are scrubbed before anything is stored; hosts
//!   and paths stay. The canary is in no reply and no issue row.
//! - A person triages, comments and merges; a looping agent is cut off by the rate limit; a locked
//!   vault refuses a report rather than store it unchecked.

use std::sync::Arc;

use ftll_protocol::feedback::{self as wire, Query, Scope, Status, Triage};
use ftll_secrets::memory::MemoryStore;
use ftll_secrets::{Metadata, SecretName, SecretValue};

use super::*;

const LOADOUT: &str = "ftll-issue-loadout-canary-702272";
const CANARY: &str = "ftll-canary-issue-7e2c-not-a-real-key";

fn issue_reply(reply: Result<Reply, ftll_protocol::RpcError>) -> wire::Issue {
    match reply {
        Ok(Reply::Feedback(wire::Reply::Issue(issue))) => *issue,
        other => panic!("expected an issue, got {other:?}"),
    }
}

fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_file_issues_that_dedupe_scrub_and_triage() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    // sat-1's checkout is a git repository, so its report carries a revision.
    let checkout = folder(root.path(), "app-1");
    git(&checkout, &["init", "-q", "-b", "main"]);
    git(&checkout, &["commit", "-q", "--allow-empty", "-m", "first"]);
    // A secret the commander keeps, which an agent then quotes.
    let vault = Arc::new(MemoryStore::new());
    commander.set_secrets(vault.clone());
    let store = commander.secrets();
    tokio::task::spawn_blocking(move || {
        store
            .put(
                &SecretName::new("provider/boat/api-key").unwrap(),
                &SecretValue::new(CANARY),
                Metadata::default(),
            )
            .unwrap()
    })
    .await
    .unwrap();

    app.command(Command::Config(ftll_protocol::config::Command::SecretSet {
        name: "ISSUE".into(),
        value: ftll_protocol::config::SecretValue(LOADOUT.into()),
    }))
    .await
    .unwrap();
    let one = create(&mut app, &project, "sat-1").await;
    let two = create(&mut app, &project, "sat-2").await;
    let mut wire_text = Vec::new();

    let report = |title: &str, workaround: Option<&str>| {
        let mut args = json!({
            "action": "report",
            "title": title,
            "intent": "Run the test suite before landing the task.",
            "details": format!(
                "`mise run test` failed on build-07 in /srv/ftll/cache/x.lock: 401 with Authorization: Bearer \
        abcdefghijklmnopqrstuvwxyz0123 and key {CANARY} and {LOADOUT}"
            ),
            "cause": format!("{title} {CANARY}"),
            "tags": ["ci", "mise", LOADOUT],
        });
        if let Some(workaround) = workaround {
            args["workaround"] = json!(workaround);
        }
        args
    };

    let (text, error) = agent(
        &mut app,
        &commander,
        &one,
        "issue",
        report(
            "Stale mise shim breaks the test command",
            Some("Ran the suite with cargo test directly."),
        ),
    )
    .await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["filed"], "#1", "{text}");
    wire_text.push(text);

    // The same problem from another machine joins it.
    let (text, error) = agent(
        &mut app,
        &commander,
        &two,
        "issue",
        report("Stale mise shim breaks test command", None),
    )
    .await;
    assert!(!error, "{text}");
    let joined = json_of(&text);
    assert_eq!(
        (joined["joined"].as_str(), joined["reports"].as_u64()),
        (Some("#1"), Some(2)),
        "{text}"
    );
    wire_text.push(text);

    // A different problem opens another; search finds the first.
    let (text, _) = agent(
        &mut app,
        &commander,
        &two,
        "issue",
        report("Executor returns 403 on telemetry queries", None),
    )
    .await;
    assert_eq!(json_of(&text)["filed"], "#2", "{text}");
    let (text, _) = agent(
        &mut app,
        &commander,
        &one,
        "issue",
        json!({ "action": "search", "query": "mise shim" }),
    )
    .await;
    assert_eq!(json_of(&text)["open"][0]["issue"], "#1", "{text}");
    wire_text.push(text);

    // The app's view: context from FTLL, secrets gone, traces kept.
    let page = match app
        .command(Command::Feedback(wire::Command::List {
            query: Query::default(),
        }))
        .await
    {
        Ok(Reply::Feedback(wire::Reply::Page(page))) => *page,
        other => panic!("expected a page, got {other:?}"),
    };
    wire_text.push(serde_json::to_string(&page).unwrap());
    assert_eq!(
        (
            page.total,
            page.stats.open,
            page.stats.reports,
            page.stats.with_workaround
        ),
        (2, 2, 3, 1)
    );
    assert_eq!(page.stats.by_machine.len(), 2, "{:?}", page.stats.by_machine);
    let first = &page.issues.iter().find(|i| i.seq == 1).unwrap();
    assert_eq!(
        (first.reports, first.status, first.has_workaround),
        (2, Status::Triage, true)
    );
    let issue = issue_reply(
        app.command(Command::Feedback(wire::Command::Get { seq: 1 }))
            .await,
    );
    wire_text.push(serde_json::to_string(&issue).unwrap());
    assert!(
        issue.details.contains("build-07") && issue.details.contains("/srv/ftll/cache/x.lock"),
        "{}",
        issue.details
    );
    assert!(issue.details.contains("[redacted]"), "{}", issue.details);
    let sat1 = issue
        .filed
        .iter()
        .find(|r| r.machine.as_str() == "sat-1")
        .expect("sat-1's report");
    assert_eq!(sat1.thread, one.id);
    assert!(sat1.health.starts_with("online"), "{}", sat1.health);
    let seen = sat1.checkout.as_ref().expect("the satellite read the checkout");
    assert!(
        seen.revision.is_some() && seen.branch.as_deref() == Some("main"),
        "{seen:?}"
    );

    // A person triages, comments and merges the duplicate.
    let triaged = issue_reply(
        app.command(Command::Feedback(wire::Command::Triage {
            seq: 1,
            triage: Triage {
                status: Some(Status::Todo),
                priority: Some(1),
                tags: Some(vec!["CI".into(), "mise".into()]),
            },
        }))
        .await,
    );
    assert_eq!(
        (
            triaged.summary.status,
            triaged.summary.priority,
            triaged.summary.tags.clone()
        ),
        (Status::Todo, 1, vec!["ci".to_owned(), "mise".to_owned()])
    );
    let merged = issue_reply(
        app.command(Command::Feedback(wire::Command::Merge { seq: 2, into: 1 }))
            .await,
    );
    assert_eq!(merged.summary.reports, 3);
    let closed = issue_reply(
        app.command(Command::Feedback(wire::Command::Get { seq: 2 }))
            .await,
    );
    assert_eq!(
        (closed.summary.status, closed.summary.merged_into),
        (Status::Closed, Some(1))
    );
    let all = match app
        .command(Command::Feedback(wire::Command::List {
            query: Query {
                scope: Scope::All,
                ..Query::default()
            },
        }))
        .await
    {
        Ok(Reply::Feedback(wire::Reply::Page(page))) => *page,
        other => panic!("{other:?}"),
    };
    // A merged duplicate leaves the lists; its number still opens it.
    assert_eq!((all.stats.open, all.stats.closed, all.total), (1, 0, 1));

    // A looping agent is cut off.
    let mut refused = None;
    for n in 0..ftll_commander::feedback::RATE {
        let (text, error) = agent(
            &mut app,
            &commander,
            &one,
            "issue",
            json!({ "action": "comment", "issue": "#1", "body": format!("still failing, try {n}") }),
        )
        .await;
        if error {
            refused = Some(text);
            break;
        }
    }
    assert!(
        refused.as_deref().is_some_and(|t| t.contains("the most it may")),
        "{refused:?}"
    );

    // A locked vault: the report is refused, not stored unchecked.
    vault.set_status(ftll_secrets::Status::Locked {
        hint: "unlock it".into(),
    });
    let (text, error) = agent(
        &mut app,
        &commander,
        &two,
        "issue",
        report("Another problem entirely here", None),
    )
    .await;
    assert!(
        error && text.contains("can't check this report for secrets"),
        "{text}"
    );

    // The canary is in no reply, and in no issue row.
    for text in &wire_text {
        assert!(
            !text.contains(CANARY)
                && !text.contains(LOADOUT)
                && !text.contains("abcdefghijklmnopqrstuvwxyz0123"),
            "{text}"
        );
    }
    let conn = rusqlite::Connection::open(root.path().join("commander").join("commander.sqlite")).unwrap();
    let mut stored = Vec::new();
    for sql in [
        "SELECT title || intent || details || IFNULL(workaround, '') || IFNULL(cause, '') || tags FROM issues",
        "SELECT body FROM issue_comments",
        "SELECT IFNULL(checkout, '') || health FROM issue_reports",
    ] {
        let mut statement = conn.prepare(sql).unwrap();
        stored.extend(
            statement
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap),
        );
    }
    assert!(stored.len() >= 4);
    for row in stored {
        assert!(!row.contains(CANARY) && !row.contains(LOADOUT), "{row}");
    }
}

/// The swarm side: a filed issue reaches the project hub's inbox and fires `issue_filed`; the
/// PM, given triage, triages and merges while a worker can't; a person makes it a Board task, once,
/// and finishing the task shows on the issue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_issue_reaches_the_swarm_and_becomes_a_board_task() {
    use ftll_protocol::automation::{self as auto, Action, Draft, Template, Trigger};
    use ftll_protocol::hub::board::{self, TaskStatus};

    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    commander.set_secrets(Arc::new(MemoryStore::new()));
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let configure = Command::Hub(ftll_protocol::hub::Command::Configure {
        project: project.id.clone(),
        settings: ftll_protocol::hub::Settings {
            coalesce_ms: Some(600_000),
            triage_issues: Some(true),
            ..Default::default()
        },
    });
    assert_eq!(app.command(configure).await, Ok(Reply::Accepted));
    let db = || rusqlite::Connection::open(root.path().join("commander").join("commander.sqlite")).unwrap();
    let pm_id = until("the PM", async || {
        db().query_row(
            "SELECT pm FROM hubs WHERE project = ?1",
            [project.id.as_str()],
            |r| r.get::<_, Option<String>>(0),
        )
        .ok()
        .flatten()
        .map(ThreadId)
    })
    .await;
    let pm = commander
        .read({
            let pm = pm_id.clone();
            move |core| ftll_commander::hub::mirrored(core, &pm)
        })
        .await
        .unwrap();
    let watch = Command::Automation(auto::Command::Create {
        project: project.id.clone(),
        draft: Draft {
            name: "Look at new issues".into(),
            trigger: Trigger::IssueFiled,
            action: Action::StartThread {
                template: Template {
                    brief: "Look at the issue".into(),
                    ..Template::default()
                },
            },
        },
    });
    assert!(app.command(watch).await.is_ok());

    let worker = create(&mut app, &project, "sat-2").await;
    let report = |title: &str| {
        json!({
            "action": "report",
            "title": title,
            "intent": "Build the login page.",
            "details": "`pnpm i` failed: ERR_PNPM_LOCKFILE_BREAKING_CHANGE in /srv/app/pnpm-lock.yaml",
            "workaround": "Used npm ci.",
        })
    };
    let (text, error) = agent(
        &mut app,
        &commander,
        &worker,
        "issue",
        report("pnpm lockfile breaks install"),
    )
    .await;
    assert!(!error, "{text}");
    let inbox: i64 = db()
        .query_row(
            "SELECT count(*) FROM hub_inbox WHERE kind = 'issue_filed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inbox, 1, "the hub hears of it");
    let fired: i64 = db()
        .query_row(
            "SELECT count(*) FROM automation_fires WHERE key LIKE '%/on/issue/%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fired, 1, "issue_filed fired");

    // The PM triages; the worker can't.
    let triage = json!({ "action": "triage", "issue": "#1", "status": "todo", "priority": 0 });
    let (text, error) = agent(&mut app, &commander, &worker, "issue", triage.clone()).await;
    assert!(error && text.contains("Only a swarm's orchestrator"), "{text}");
    let (text, error) = agent(&mut app, &commander, &pm, "issue", triage).await;
    assert!(!error, "{text}");
    let (text, _) = agent(
        &mut app,
        &commander,
        &worker,
        "issue",
        report("Install breaks on a fresh clone"),
    )
    .await;
    assert_eq!(json_of(&text)["filed"], "#2", "{text}");
    let (text, error) = agent(
        &mut app,
        &commander,
        &pm,
        "issue",
        json!({ "action": "merge", "issue": 2, "into": 1 }),
    )
    .await;
    assert!(!error, "{text}");
    let issue = issue_reply(
        app.command(Command::Feedback(wire::Command::Get { seq: 1 }))
            .await,
    );
    assert_eq!(
        (
            issue.summary.status,
            issue.summary.priority,
            issue.summary.reports
        ),
        (Status::Todo, 0, 2)
    );

    // A person makes it a task, once; the task finishing shows on the issue.
    let make = || {
        Command::Feedback(wire::Command::Task {
            seq: 1,
            project: project.id.clone(),
        })
    };
    let made = issue_reply(app.command(make()).await);
    let task = made.summary.task.clone().expect("linked to a task");
    let again = issue_reply(app.command(make()).await);
    assert_eq!(
        again.summary.task.as_ref().map(|t| t.seq),
        Some(task.seq),
        "one task per issue"
    );
    let title: String = db()
        .query_row(
            "SELECT title || ' ' || body FROM board_tasks WHERE project = ?1 AND seq = ?2",
            rusqlite::params![project.id.as_str(), task.seq],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        title.contains("Issue #1") && title.contains("ERR_PNPM_LOCKFILE"),
        "{title}"
    );
    let done = Command::Board(board::Command::TaskSetStatus {
        project: project.id.clone(),
        seq: task.seq,
        status: TaskStatus::Done,
    });
    assert_eq!(app.command(done).await, Ok(Reply::Accepted));
    let issue = issue_reply(
        app.command(Command::Feedback(wire::Command::Get { seq: 1 }))
            .await,
    );
    assert!(issue.summary.task.is_some_and(|t| t.done));
}
