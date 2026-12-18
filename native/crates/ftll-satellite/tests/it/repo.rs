#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::repo::{self, Why};
use ftll_protocol::{Command, ErrorCode, Project, ProjectTrust, Reply, RpcError, Thread};
use ftll_satellite::git::Config;
use ftll_satellite::terminal::{Config as TerminalConfig, Shell};
use ftll_testkit::{Client, Daemon};

/// Long enough that only a real hang fails a wait, on a machine loaded by parallel builds.
const WAIT: Duration = Duration::from_secs(60);

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A repository on `main` with `files` committed, pushed to a bare upstream it tracks.
fn repo(root: &Path, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let upstream = root.join("upstream.git");
    let work = root.join("app");
    std::fs::create_dir_all(&work).unwrap();
    sh(
        root,
        &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
    );
    sh(&work, &["init", "-q", "-b", "main"]);
    write(&work, "README.md", "# app\n");
    write(&work, "src/lib.rs", "fn a() {}\n");
    for (file, text) in files {
        write(&work, file, text);
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "first"]);
    sh(&work, &["remote", "add", "origin", upstream.to_str().unwrap()]);
    sh(&work, &["push", "-q", "-u", "origin", "main"]);
    sh(&work, &["remote", "set-head", "origin", "main"]);
    (work.canonicalize().unwrap(), upstream)
}

async fn daemon(data: &Path) -> Daemon {
    let daemon = Daemon::start(data).await;
    daemon.orchestrator.git.configure(Config {
        worktrees: Some(data.join("worktrees")),
        prefix: "ftll/".into(),
        blobs: Some(data.join(ftll_satellite::config::BLOBS)),
        ..Config::default()
    });
    daemon.orchestrator.terminals.configure(TerminalConfig {
        shell: Shell::Program(vec!["/bin/sh".into()]),
        ..TerminalConfig::default()
    });
    tokio::spawn(daemon.orchestrator.clone().keep_checkpoints());
    tokio::spawn(daemon.orchestrator.clone().keep_scripts());
    daemon
}

async fn project(client: &mut Client, path: &Path) -> Project {
    match client
        .command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

async fn thread_in(
    client: &mut Client,
    project: &Project,
    workspace: WorkspaceChoice,
) -> Result<Thread, RpcError> {
    client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Work".into()),
            model: None,
            workspace,
        })
        .await
        .map(|reply| match reply {
            Reply::Thread { thread } => thread,
            other => panic!("expected a thread, got {other:?}"),
        })
}

async fn trust(client: &mut Client, project: &Project) {
    let set = client
        .command(Command::ProjectTrustSet {
            project: project.id.clone(),
            trust: ProjectTrust::Trusted,
        })
        .await;
    assert_eq!(set, Ok(Reply::Accepted));
}

async fn repo_command(client: &mut Client, command: repo::Command) -> Result<repo::Reply, RpcError> {
    client
        .command(Command::Repo(command))
        .await
        .map(|reply| match reply {
            Reply::Repo(reply) => reply,
            other => panic!("expected a repo reply, got {other:?}"),
        })
}

/// Polls `check` until it gives something, or fails the test after [`WAIT`].
async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "waited too long for {what}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

const SETUP: &str =
    r#"{"scripts":[{"name":"Setup","command":"echo ready > .setup-done","runOnWorktreeCreate":true}]}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setup_script_waits_for_trust_then_runs_in_each_new_worktree() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path(), &[("t3.json", SETUP)]);
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;

    // Not trusted yet: no worktree is made, and the user is asked.
    let held = thread_in(&mut client, &project, WorkspaceChoice::NewWorktree { base: None }).await;
    let error = held.unwrap_err();
    assert_eq!(error.code, ErrorCode::Untrusted);
    assert!(error.message.contains("echo ready"), "{}", error.message);
    assert!(
        !data.path().join("worktrees").exists(),
        "nothing made before the choice"
    );
    // A thread in the folder itself sets nothing up, so it isn't held.
    thread_in(&mut client, &project, WorkspaceChoice::Local)
        .await
        .unwrap();

    trust(&mut client, &project).await;
    let thread = thread_in(&mut client, &project, WorkspaceChoice::NewWorktree { base: None })
        .await
        .unwrap();
    let worktree = PathBuf::from(&thread.workspace.as_ref().unwrap().path);
    until("the setup script to run", async || {
        worktree.join(".setup-done").exists().then_some(())
    })
    .await;
    let Ok(repo::Reply::Scripts { scripts }) = repo_command(
        &mut client,
        repo::Command::ScriptsList {
            thread: thread.id.clone(),
        },
    )
    .await
    else {
        panic!("scripts");
    };
    assert_eq!(scripts.config.as_ref().unwrap().file, "t3.json");
    assert!(scripts.trusted);
    assert_eq!(
        scripts
            .runs
            .iter()
            .map(|r| (r.script.as_str(), r.why))
            .collect::<Vec<_>>(),
        [("setup", Why::WorktreeCreated)]
    );
    daemon.stop();
}
