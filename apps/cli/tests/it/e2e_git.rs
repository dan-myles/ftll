//! A thread in its own worktree, end to end, against a real `opencode serve` and a free OpenCode
//! model: the session works in the worktree, the agent's edit lands there and not in the
//! project's checkout, and the turn's diff and the pushed status show it.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `cargo test -p ftll-cli --test it e2e_git:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::git::{DiffKind, WorkspaceChoice};
use ftll_protocol::{ApprovalDecision, Command, Event, Reply, Request, RunOutcome, StreamItem, TurnItemBody};
use ftll_testkit::Client;

const MODEL: &str = "opencode/big-pickle";
const PROMPT: &str = "Create a file named hello.txt in the current directory containing exactly the text: hi from the worktree. Use your write tool. Do not ask questions, and do nothing else.";
const MODEL_WAIT: Duration = Duration::from_secs(240);

struct Up {
    child: Child,
    port: u16,
}

impl Up {
    fn start(data: &Path) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Process::new(env!("CARGO_BIN_EXE_ftll"))
            .args([
                "up",
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("RUST_LOG", "warn")
            .stdin(Stdio::null())
            .spawn()
            .expect("ftll up starts");
        Self { child, port }
    }

    async fn connect(&self) -> Client {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                .await
                .is_ok()
            {
                return Client::connect(([127, 0, 0, 1], self.port).into()).await;
            }
            assert!(Instant::now() < deadline, "ftll up never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// A failed assertion mustn't leave a daemon (and its `opencode serve`) running behind the test.
impl Drop for Up {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status();
            let _ = self.child.wait();
        }
    }
}

/// Commands can wait on OpenCode starting up; retry the ones it refuses while it boots.
async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying {command:?}: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

fn sh(dir: &Path, args: &[&str]) {
    let out = Process::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn a_worktree_thread_edits_its_worktree_and_its_turn_diff_shows_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let repo = folder.path().join("app");
    std::fs::create_dir_all(&repo).unwrap();
    sh(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# app\n").unwrap();
    sh(&repo, &["add", "-A"]);
    sh(&repo, &["commit", "-q", "-m", "first"]);

    let up = Up::start(data.path());
    let mut client = up.connect().await;
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project.add returns a project")
    };
    let Reply::Thread { thread } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Say hi from a worktree".into()),
            model: Some(MODEL.into()),
            workspace: WorkspaceChoice::NewWorktree { base: None },
        },
    )
    .await
    else {
        panic!("thread.create returns a thread")
    };
    let workspace = thread.workspace.clone().expect("the thread has a worktree");
    println!("thread.create -> {} in {}", thread.id, workspace.path);
    assert!(workspace.path.ends_with("say-hi-from-a-worktree"));

    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    )
    .await;
    println!("message.send -> {PROMPT:?}");

    let started = Instant::now();
    let mut run = None;
    let mut statuses = 0;
    let outcome = loop {
        let item = client.next_item_within(MODEL_WAIT).await;
        match item {
            StreamItem::Git(status) => {
                statuses += 1;
                println!(
                    "  +{:>6}ms git status: {:?} untracked {} at {}",
                    started.elapsed().as_millis(),
                    status.branch,
                    status.untracked,
                    status.workspace
                );
            }
            StreamItem::Event(record) => match record.event {
                Event::RunStarted { run: r } => run = Some(r.id),
                Event::ItemUpserted { item } => match &item.body {
                    TurnItemBody::ApprovalRequest {
                        approval,
                        decision: None,
                        ..
                    } => {
                        // Allow the write if OpenCode asks.
                        let approval = approval.clone();
                        println!("  approving {approval}");
                        let _ = client
                            .command(Command::ApprovalRespond {
                                thread: thread.id.clone(),
                                approval,
                                decision: ApprovalDecision::Once,
                            })
                            .await;
                    }
                    TurnItemBody::FileChange { path, .. } => println!("  file change: {path}"),
                    _ => {}
                },
                Event::RunFinished { outcome, .. } => break outcome,
                _ => {}
            },
            _ => {}
        }
    };
    println!(
        "run.finished -> {outcome:?} after {}ms",
        started.elapsed().as_millis()
    );
    if matches!(&outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
    {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    assert!(statuses >= 1, "the subscription carried the worktree's status");

    let wrote = Path::new(&workspace.path).join("hello.txt");
    assert!(wrote.exists(), "the agent wrote in its worktree");
    assert!(
        !repo.join("hello.txt").exists(),
        "and not in the project's checkout"
    );

    // The turn's checkpoint follows its end.
    let run = run.expect("a run started");
    let deadline = Instant::now() + Duration::from_secs(20);
    let diff = loop {
        let Reply::Diff { diff } = command(
            &mut client,
            Command::GitDiff {
                thread: thread.id.clone(),
                diff: DiffKind::Turn { run: run.clone() },
            },
        )
        .await
        else {
            panic!("git.diff returns a diff")
        };
        if diff.to == "End of turn" || Instant::now() > deadline {
            break diff;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    println!(
        "git.diff turn -> {} → {}: {:?}",
        diff.from,
        diff.to,
        diff.files
            .iter()
            .map(|f| (&f.path, f.change, f.additions))
            .collect::<Vec<_>>()
    );
    assert!(diff.files.iter().any(|f| f.path == "hello.txt"));
}
