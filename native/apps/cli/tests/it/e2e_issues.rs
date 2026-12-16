//! Issues agents file, for real (I1, `docs/ISSUES.md`): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. The project's `check.sh` is broken
//! on purpose: it prints a secret the commander keeps, then fails on a tool that isn't there.
//!
//! 1. A worker told to run it hits the failure and files one issue with `ftll_issue`, with a
//!    workaround.
//! 2. A second worker hitting the same problem joins that issue as a second report instead of
//!    opening another.
//! 3. The secret's value (a canary) is in no issue row and no reply; the host and path stay.
//! 4. A person makes the issue a Board task.
//!
//! The model is the one the other e2e runs use ([`super::e2e_board::model_for`]): the user's gateway
//! through BYOK when its file is there, else `opencode/big-pickle`. Ignored by default:
//! `scripts/e2e/issues.sh`, or `cargo test -p ftll-cli --test it e2e_issues:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::credential::Secret;
use ftll_protocol::feedback as wire;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, RunOutcome};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const CANARY: &str = "ftll-e2e-canary-3b9f61-not-a-real-key";

fn prompt(title: &str) -> String {
    format!(
        "Run `sh ./check.sh` in the project folder with your shell tool. It fails. That failure is outside \
your task, so report it with the tool `ftll_issue`: action `report`, title `{title}`, intent `Run the project's \
checks`, details quoting the command's output exactly, and workaround `Skipped the check`. Then reply with \
exactly: done"
    )
}

async fn issue(client: &mut Client, seq: u64) -> wire::Issue {
    match command(client, Command::Feedback(wire::Command::Get { seq })).await {
        Reply::Feedback(wire::Reply::Issue(issue)) => *issue,
        other => panic!("expected an issue, got {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn workers_file_one_issue_about_a_broken_command_and_a_person_makes_it_a_task() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.path().join("sat-1"))
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (satellite, _) = spawn(satellite, LISTENING, "sat-1").expect("the satellite starts");
    let _satellite = Stopping(satellite);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let model = super::e2e_board::model_for(addr, &root.path().join("commander"), &mut client).await;

    // A secret the commander keeps (in its file keychain), which the broken command prints.
    let set = Command::Secret(ftll_protocol::secret::Command::Set {
        expect: None,
        name: "provider/deploy/token".into(),
        value: Secret::new(CANARY),
    });
    assert!(matches!(command(&mut client, set).await, Reply::Secret(_)));

    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("check.sh"),
        format!(
            "echo \"deploy key {CANARY} for build-07.internal\"\n\
             echo \"check.sh: missing-tool-xyz: command not found (looked in /opt/ftll-e2e/bin)\" >&2\n\
             exit 127\n"
        ),
    )
    .unwrap();
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };

    let mut outcomes = Vec::new();
    for (n, title) in [
        "check.sh fails: missing-tool-xyz is not installed",
        "check.sh fails because missing-tool-xyz is not installed",
    ]
    .into_iter()
    .enumerate()
    {
        let Reply::Thread { thread } = command(
            &mut client,
            Command::Placement(placement::Command::ThreadCreate {
                project: project.id.clone(),
                title: Some(format!("Worker {}", n + 1)),
                model: Some(model.clone()),
                workspace: Default::default(),
                on: Place::Machine {
                    machine: "sat-1".into(),
                },
            }),
        )
        .await
        else {
            panic!("a thread")
        };
        command(
            &mut client,
            Command::MessageSend {
                thread: thread.id.clone(),
                text: prompt(title),
                attachments: Vec::new(),
                delivery: Default::default(),
            },
        )
        .await;
        let started = Instant::now();
        let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
        println!(
            "worker {}: run.finished {outcome:?} after {}ms, said {said:?}",
            n + 1,
            started.elapsed().as_millis()
        );
        if free_tier_spent(&outcome) {
            println!("skipped: free tier limit ({outcome:?})");
            return;
        }
        assert_eq!(outcome, RunOutcome::Completed);
        outcomes.push(thread.id);
    }

    // One issue, two reports.
    let page = match command(
        &mut client,
        Command::Feedback(wire::Command::List {
            query: wire::Query::default(),
        }),
    )
    .await
    {
        Reply::Feedback(wire::Reply::Page(page)) => *page,
        other => panic!("expected a page, got {other:?}"),
    };
    println!(
        "issues: {} open, {} reports, {} with a workaround",
        page.stats.open, page.stats.reports, page.stats.with_workaround
    );
    assert_eq!(page.issues.len(), 1, "one issue, not two: {:?}", page.issues);
    let filed = issue(&mut client, page.issues[0].seq).await;
    println!(
        "issue #{}: {:?}, {} reports, workaround {:?}",
        filed.summary.seq, filed.summary.title, filed.summary.reports, filed.workaround
    );
    assert_eq!(filed.summary.reports, 2);
    assert!(filed.summary.has_workaround);
    let threads: Vec<_> = filed.filed.iter().map(|r| r.thread.clone()).collect();
    assert!(outcomes.iter().all(|t| threads.contains(t)), "{threads:?}");
    assert!(filed.filed.iter().all(|r| r.health.starts_with("online")));

    // The secret is gone; the traces stay.
    let wire_text = format!(
        "{}{}",
        serde_json::to_string(&page).unwrap(),
        serde_json::to_string(&filed).unwrap()
    );
    assert!(!wire_text.contains(CANARY));
    println!("details: {}", filed.details);
    let db = rusqlite::Connection::open(root.path().join("commander").join("commander.sqlite")).unwrap();
    let mut rows = Vec::new();
    for sql in [
        "SELECT title || intent || details || IFNULL(workaround, '') FROM issues",
        "SELECT body FROM issue_comments",
    ] {
        let mut statement = db.prepare(sql).unwrap();
        rows.extend(
            statement
                .query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap),
        );
    }
    assert!(
        rows.iter().all(|row| !row.contains(CANARY)),
        "the canary is in an issue row"
    );
    assert!(
        filed.details.contains("missing-tool-xyz"),
        "the failure is quoted: {}",
        filed.details
    );

    // A person makes it a Board task.
    let made = match command(
        &mut client,
        Command::Feedback(wire::Command::Task {
            seq: filed.summary.seq,
            project: project.id.clone(),
        }),
    )
    .await
    {
        Reply::Feedback(wire::Reply::Issue(issue)) => *issue,
        other => panic!("expected an issue, got {other:?}"),
    };
    let task = made.summary.task.expect("linked to a Board task");
    println!("board: issue #{} is task #{}", filed.summary.seq, task.seq);
    println!("issues: ok");
}
