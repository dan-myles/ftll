//! Repository work on a satellite, against real repositories, real `git` and real processes:
//! a clone with progress that becomes a project, a cancel and a restart mid-clone; a setup script
//! held until the project is trusted, then run in the new worktree; a script's port found and
//! its processes ended by Stop; a turn's files restored with uncommitted work called out and
//! kept; and pulls, by hand and to keep a default branch up to date.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::git::{FileChange, WorkspaceChoice};
use ftll_protocol::placement::Delivery;
use ftll_protocol::repo::{self, CloneJob, CloneState, ScriptRun, Why};
use ftll_protocol::terminal::Status;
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

async fn clones(client: &mut Client) -> Vec<CloneJob> {
    match repo_command(client, repo::Command::CloneList { machine: None }).await {
        Ok(repo::Reply::Clones { jobs }) => jobs,
        other => panic!("expected clones, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clone_shows_progress_becomes_a_project_and_a_cancel_or_a_restart_leaves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, upstream) = repo(root.path(), &[]);
    for n in 0..40 {
        write(&work, &format!("files/{n}.txt"), &format!("{n}\n").repeat(200));
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "many"]);
    sh(&work, &["push", "-q"]);
    let into = root.path().join("clones");
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;

    // Refused before anything is made: no options, no relative folders.
    let refused = repo_command(
        &mut client,
        repo::Command::CloneStart {
            url: "-uhttps://x/y".into(),
            parent: Some(into.to_string_lossy().into()),
            machine: None,
        },
    )
    .await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::BadRequest);

    use ftll_protocol::repos::{CloneSource, Command as Step, Reply as Answer};
    use ftll_protocol::{build::BlobRef, lane::BlobId};
    use sha2::{Digest, Sha256};

    let blobs = data.path().join("blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    let repos = ftll_satellite::repos::Repos::new(data.path().join("repos"), blobs.clone());
    let prepare = |request: &str, name: &str| Step::PrepareClone {
        request: request.into(),
        url: format!("https://github.com/example/{name}.git"),
        destination: ftll_protocol::placement::CloneDestination {
            parent: Some(into.to_string_lossy().into()),
            folder: None,
        },
        project: None,
    };
    // Even a valid URL cannot start a network clone on a satellite.
    let direct = repo_command(
        &mut client,
        repo::Command::CloneStart {
            url: "https://github.com/example/upstream.git".into(),
            parent: Some(into.to_string_lossy().into()),
            machine: None,
        },
    )
    .await;
    assert_eq!(direct.unwrap_err().code, ErrorCode::BadRequest);
    assert!(!into.exists());

    let Answer::Clone { job } = repos
        .command(&daemon.orchestrator, prepare("one", "upstream"))
        .await
        .unwrap()
    else {
        panic!("expected a reservation");
    };
    let Answer::Clone { job: same } = repos
        .command(&daemon.orchestrator, prepare("one", "upstream"))
        .await
        .unwrap()
    else {
        panic!("expected the same reservation");
    };
    assert_eq!(same, job);
    let bundle = data.path().join("initial.bundle");
    sh(
        &upstream,
        &["bundle", "create", bundle.to_str().unwrap(), "--branches"],
    );
    let bytes = std::fs::read(&bundle).unwrap();
    let blob = BlobId::parse(&format!("{:x}", Sha256::digest(&bytes))).unwrap();
    std::fs::rename(&bundle, blobs.join(blob.as_str())).unwrap();
    let source = CloneSource {
        bundle: Some(BlobRef {
            blob,
            size: bytes.len() as u64,
        }),
        default_branch: Some("main".into()),
    };
    repos
        .command(
            &daemon.orchestrator,
            Step::FinishClone {
                job: job.id.clone(),
                source: Ok(source.clone()),
            },
        )
        .await
        .unwrap();
    assert_eq!(job.state, CloneState::Running);
    assert!(job.path.ends_with("/upstream"), "{}", job.path);
    let done = until("the clone to end", async || {
        clones(&mut client)
            .await
            .into_iter()
            .find(|j| j.id == job.id && j.state.ended())
    })
    .await;
    assert_eq!(done.state, CloneState::Done, "{:?}", done.error);
    assert!(done.detail.is_some(), "git's progress was read: {done:?}");
    let project = done.project.clone().expect("added as a project");
    let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
        panic!("projects");
    };
    let added = projects.iter().find(|p| p.id == project).expect("listed");
    assert!(Path::new(&added.path).join("files/39.txt").exists());

    // The same folder again: refused, and the clone that's there is left alone.
    assert_eq!(added.remote.as_deref(), Some(job.url.as_str()));
    let again = repos
        .command(&daemon.orchestrator, prepare("other", "upstream"))
        .await;
    assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);
    assert!(Path::new(&added.path).join("README.md").exists());

    let Answer::Clone { job: empty } = repos
        .command(&daemon.orchestrator, prepare("zero", "empty"))
        .await
        .unwrap()
    else {
        panic!("expected an empty checkout");
    };
    let finish = Step::FinishClone {
        job: empty.id,
        source: Ok(CloneSource {
            bundle: None,
            default_branch: Some("trunk".into()),
        }),
    };
    let Answer::Clone { job: initialized } = repos.command(&daemon.orchestrator, finish).await.unwrap()
    else {
        panic!("expected a registered repository");
    };
    assert_eq!(initialized.state, CloneState::Done);
    assert_eq!(
        sh(Path::new(&empty.path), &["symbolic-ref", "--short", "HEAD"]).trim(),
        "trunk"
    );

    // A clone that never gets an answer: cancelled, its folder goes.
    let Answer::Clone { job: slow } = repos
        .command(&daemon.orchestrator, prepare("two", "slow"))
        .await
        .unwrap()
    else {
        panic!("expected a reservation");
    };
    assert!(Path::new(&slow.path).exists(), "its folder is reserved at once");
    let Ok(repo::Reply::Clone { job: cancelled }) = repo_command(
        &mut client,
        repo::Command::CloneCancel {
            job: slow.id.clone(),
            machine: None,
        },
    )
    .await
    else {
        panic!("cancelled");
    };
    assert_eq!(cancelled.state, CloneState::Cancelled);
    assert!(
        !Path::new(&slow.path).exists(),
        "a cancelled clone leaves no folder"
    );

    // One cut short by the satellite stopping: the next start ends it and removes its folder.
    // Block the checkout worker on a FIFO so shutdown really has to reap a process.
    use std::os::unix::fs::PermissionsExt;
    let fifo = data.path().join("wait");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let worker = data.path().join("git-test");
    std::fs::write(
        &worker,
        format!(
            "#!/bin/sh\necho 'Receiving objects:  45% (9/20)' >&2\nexec cat '{}'\n",
            fifo.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o700)).unwrap();
    daemon
        .orchestrator
        .clones
        .configure(ftll_satellite::clone::Config {
            git: Some(worker),
            parent: None,
        });
    let Answer::Clone { job: cut } = repos
        .command(&daemon.orchestrator, prepare("three", "slower"))
        .await
        .unwrap()
    else {
        panic!("expected a reservation");
    };
    let finish = Step::FinishClone {
        job: cut.id.clone(),
        source: Ok(source),
    };
    let owner = daemon.orchestrator.clone();
    let stopping = tokio::spawn(async move { repos.command(&owner, finish).await });
    until("real worker progress", async || {
        clones(&mut client)
            .await
            .into_iter()
            .find(|j| j.id == cut.id && j.percent == Some(45))
    })
    .await;
    tokio::time::timeout(WAIT, daemon.stop_and_wait())
        .await
        .expect("clone workers stopped");
    tokio::time::timeout(WAIT, stopping)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    // A crash after the job was saved but before git started leaves no pid.
    let reserved = into.join("reserved");
    std::fs::create_dir(&reserved).unwrap();
    let saved = CloneJob {
        id: "before-launch".into(),
        path: reserved.to_string_lossy().into_owned(),
        ..CloneJob::default()
    };
    let store =
        ftll_satellite::store::Store::open(&data.path().join(ftll_satellite::config::DATABASE)).unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO clone_jobs (id, json) VALUES (?1, ?2)",
            [&saved.id, &serde_json::to_string(&saved).unwrap()],
        )
        .unwrap();
    drop(store);
    let restarted = Daemon::start(data.path()).await;
    restarted.orchestrator.recover_clones().await;
    let mut client = Client::connect(restarted.addr).await;
    let after = clones(&mut client).await;
    for cut in [&cut, &saved] {
        let ended = after.iter().find(|j| j.id == cut.id).expect("still listed");
        assert_eq!(ended.state, CloneState::Failed);
        assert!(
            ended.error.as_deref().unwrap_or_default().contains("stopped"),
            "{ended:?}"
        );
        assert!(
            !Path::new(&cut.path).exists(),
            "a clone a restart cut short leaves no folder"
        );
    }
    assert!(Path::new(&added.path).join("files/39.txt").exists());
    assert!(
        after
            .iter()
            .any(|j| j.id == job.id && j.state == CloneState::Done)
    );
    // Two projects can predate the one-checkout rule. Never guess which one to send.
    let other = root.path().join("other");
    sh(
        root.path(),
        &["clone", "-q", upstream.to_str().unwrap(), other.to_str().unwrap()],
    );
    sh(&other, &["remote", "set-url", "origin", &job.url]);
    client
        .command(Command::ProjectAdd {
            path: other.to_string_lossy().into_owned(),
        })
        .await
        .unwrap();
    let repos = ftll_satellite::repos::Repos::new(data.path().join("repos"), blobs);
    let send = Step::Send {
        repo: added.repo.clone().unwrap(),
        branch: "main".into(),
        not: Vec::new(),
    };
    let error = repos.command(&restarted.orchestrator, send).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(error.message.contains("More than one folder"));
    restarted.stop();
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

async fn serve(client: &mut Client, thread: &Thread) -> Result<repo::Reply, RpcError> {
    let command = repo::Command::ScriptsRun {
        thread: thread.id.clone(),
        script: "serve".into(),
    };
    repo_command(client, command).await
}

async fn plan(client: &mut Client, thread: &Thread, run: &ftll_protocol::RunId) -> repo::RestorePlan {
    let command = repo::Command::GitRestorePlan {
        thread: thread.id.clone(),
        run: run.clone(),
    };
    match repo_command(client, command).await {
        Ok(repo::Reply::RestorePlan { plan }) => plan,
        other => panic!("expected a plan, got {other:?}"),
    }
}

async fn pull(client: &mut Client, thread: &Thread) -> Result<repo::Reply, RpcError> {
    let command = repo::Command::GitPull {
        thread: thread.id.clone(),
    };
    repo_command(client, command).await
}

fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).is_ok()
}

async fn runs(client: &mut Client, thread: &Thread) -> Vec<ScriptRun> {
    match repo_command(
        client,
        repo::Command::ScriptsList {
            thread: thread.id.clone(),
        },
    )
    .await
    {
        Ok(repo::Reply::Scripts { scripts }) => scripts.runs,
        other => panic!("expected scripts, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_scripts_port_is_found_and_stop_ends_everything_it_started() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let config = r#"{"scripts":[{"name":"Serve","command":"python3 -m http.server 0 --bind 127.0.0.1","previewUrl":"http://localhost:8000"}]}"#;
    let (work, _) = repo(root.path(), &[("ftll.json", config)]);
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, WorkspaceChoice::Local)
        .await
        .unwrap();
    assert_eq!(
        serve(&mut client, &thread).await.unwrap_err().code,
        ErrorCode::Untrusted
    );
    trust(&mut client, &project).await;
    let Ok(repo::Reply::ScriptRun { run: started }) = serve(&mut client, &thread).await else {
        panic!("the script starts");
    };
    assert_eq!(
        (started.terminal.as_str(), started.status),
        ("script-serve", Status::Running)
    );
    assert_eq!(started.preview_url.as_deref(), Some("http://localhost:8000"));
    let port = until("the server's port", async || {
        let runs = runs(&mut client, &thread).await;
        runs.first().and_then(|r| r.ports.first().copied())
    })
    .await;
    assert!(port_open(port), "the found port is the server's");
    // Running it again answers the run going.
    let Ok(repo::Reply::ScriptRun { run: again }) = serve(&mut client, &thread).await else {
        panic!("answered");
    };
    assert_eq!(again.started_at, started.started_at);

    let stopped = client
        .command(Command::Repo(repo::Command::ScriptsStop {
            thread: thread.id.clone(),
            script: "serve".into(),
        }))
        .await;
    assert_eq!(stopped, Ok(Reply::Accepted));
    until("the server to end", async || (!port_open(port)).then_some(())).await;
    assert!(runs(&mut client, &thread).await.is_empty());
    daemon.stop();
}

async fn wait_for_checkpoints(daemon: &Daemon, n: i64) {
    until("checkpoints", async || {
        let have = daemon
            .orchestrator
            .read(|store| {
                store
                    .conn()
                    .query_row("SELECT count(*) FROM git_checkpoints", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .unwrap()
            })
            .await;
        (have >= n).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_puts_a_turns_files_back_says_whose_work_goes_and_keeps_it() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path(), &[]);
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, WorkspaceChoice::Local)
        .await
        .unwrap();
    wait_for_checkpoints(&daemon, 1).await;

    // The turn edits one file, adds one and deletes one.
    let Ok(Reply::MessageSent { run, .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    else {
        panic!("not sent");
    };
    write(&work, "src/lib.rs", "fn a() { 1 }\n");
    write(&work, "new.txt", "the agent's\n");
    std::fs::remove_file(work.join("README.md")).unwrap();
    // Refused while the agent works there.
    let busy = repo_command(
        &mut client,
        repo::Command::GitRestore {
            paths: None,
            thread: thread.id.clone(),
            run: run.clone(),
            expect: "x".into(),
        },
    )
    .await;
    assert_eq!(busy.unwrap_err().code, ErrorCode::Conflict);
    client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run: run.clone(),
        })
        .await
        .unwrap();
    wait_for_checkpoints(&daemon, 2).await;
    // The user's own work since the turn ended.
    write(&work, "notes/mine.txt", "mine\n");

    let first = plan(&mut client, &thread, &run).await;
    let listed: Vec<(&str, FileChange, bool)> = first
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change, f.yours))
        .collect();
    assert_eq!(
        listed,
        [
            ("notes/mine.txt", FileChange::Deleted, true),
            ("README.md", FileChange::Added, false),
            ("new.txt", FileChange::Deleted, false),
            ("src/lib.rs", FileChange::Modified, false),
        ]
    );
    assert_eq!((first.yours, first.later_turns, first.more), (1, 0, 0));

    // A file changed since the plan: refused, and nothing is touched.
    write(&work, "notes/mine.txt", "mine, edited\n");
    let stale = repo_command(
        &mut client,
        repo::Command::GitRestore {
            paths: None,
            thread: thread.id.clone(),
            run: run.clone(),
            expect: first.now.clone(),
        },
    )
    .await;
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    assert!(work.join("new.txt").exists());

    let second = plan(&mut client, &thread, &run).await;
    let restore = Command::Repo(repo::Command::GitRestore {
        paths: None,
        thread: thread.id.clone(),
        run: run.clone(),
        expect: second.now.clone(),
    });
    let id = client.id();
    let done = client
        .command_with(id.clone(), restore.clone(), Delivery::Now)
        .await;
    let Ok(Reply::Repo(repo::Reply::Restored { restored })) = done.clone() else {
        panic!("restored: {done:?}");
    };
    assert_eq!(restored.files, 4);
    assert_eq!(
        std::fs::read_to_string(work.join("src/lib.rs")).unwrap(),
        "fn a() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(work.join("README.md")).unwrap(),
        "# app\n"
    );
    assert!(!work.join("new.txt").exists());
    assert!(!work.join("notes").exists(), "the folder it left empty goes too");
    // The user's work is kept under the ref the restore names.
    let kept = sh(&work, &["show", &format!("{}:notes/mine.txt", restored.kept)]);
    assert_eq!(kept, "mine, edited\n");
    // A resent request answers as the first, and restores nothing twice.
    assert_eq!(client.command_with(id, restore, Delivery::Now).await, done);
    // Undo: the files as they were before the restore, the user's edit included; once only.
    let undo = Command::Repo(repo::Command::GitRestoreUndo {
        thread: thread.id.clone(),
        kept: restored.kept.clone(),
    });
    let Ok(Reply::Repo(repo::Reply::Restored { restored: undone })) = client.command(undo.clone()).await
    else {
        panic!("undone");
    };
    assert_eq!(undone.files, 4);
    assert_eq!(
        std::fs::read_to_string(work.join("notes/mine.txt")).unwrap(),
        "mine, edited\n"
    );
    assert_eq!(
        std::fs::read_to_string(work.join("src/lib.rs")).unwrap(),
        "fn a() { 1 }\n"
    );
    assert!(work.join("new.txt").exists() && !work.join("README.md").exists());
    let again = client.command(undo).await.unwrap_err();
    assert_eq!(again.code, ErrorCode::Conflict, "{again:?}");
    // The transcript records it, once.
    let notices = daemon
        .orchestrator
        .read({
            let thread = thread.id.clone();
            move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT count(*) FROM items WHERE thread = ?1 AND (json LIKE '%system_notice%Restored 4 files%' OR json LIKE '%system_notice%Undid the restore: 4 files%')",
                        [thread.as_str()],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap()
            }
        })
        .await;
    assert_eq!(notices, 2, "the restore and its undo, once each");
    // Restore only the turn's edits. Never replace the user's unchecked note.
    let reviewed = plan(&mut client, &thread, &run).await;
    let select = |paths| repo::Command::GitRestore {
        thread: thread.id.clone(),
        run: run.clone(),
        expect: reviewed.now.clone(),
        paths: Some(paths),
    };
    assert!(
        repo_command(&mut client, select(vec!["notes".into()]))
            .await
            .is_err()
    );
    let selected = reviewed
        .files
        .iter()
        .filter(|f| !f.yours)
        .map(|f| f.path.clone())
        .collect();
    let result = repo_command(&mut client, select(selected)).await;
    let Ok(repo::Reply::Restored { restored }) = result else {
        panic!("selective restore: {result:?}")
    };
    assert_eq!(restored.files, 3);
    assert_eq!(
        std::fs::read_to_string(work.join("notes/mine.txt")).unwrap(),
        "mine, edited\n"
    );
    assert!(!work.join("new.txt").exists() && work.join("README.md").exists());
    write(&work, "notes/mine.txt", "later edit\n");
    repo_command(
        &mut client,
        repo::Command::GitRestoreUndo {
            thread: thread.id.clone(),
            kept: restored.kept,
        },
    )
    .await
    .unwrap();
    assert!(work.join("new.txt").exists() && !work.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(work.join("notes/mine.txt")).unwrap(),
        "later edit\n"
    );
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pull_fast_forwards_refuses_to_merge_and_keeps_the_default_branch_up_when_asked() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, upstream) = repo(root.path(), &[]);
    let other = root.path().join("other");
    sh(
        root.path(),
        &["clone", "-q", upstream.to_str().unwrap(), other.to_str().unwrap()],
    );
    let push = |file: &str| {
        write(&other, file, "theirs\n");
        sh(&other, &["add", "-A"]);
        sh(&other, &["commit", "-q", "-m", file]);
        sh(&other, &["push", "-q"]);
        sh(&other, &["rev-parse", "HEAD"]).trim().to_owned()
    };
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let app = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &app, WorkspaceChoice::Local)
        .await
        .unwrap();

    let theirs = push("one.txt");
    let Ok(repo::Reply::Pulled { pulled }) = pull(&mut client, &thread).await else {
        panic!("pulled");
    };
    assert!(pulled.changed());
    assert_eq!(
        (pulled.branch.as_str(), pulled.after.as_str()),
        ("main", theirs.as_str())
    );
    let Ok(repo::Reply::Pulled { pulled }) = pull(&mut client, &thread).await else {
        panic!("pulled again");
    };
    assert!(!pulled.changed(), "up to date");

    // The default branch kept up to date before a worktree is made from it.
    let theirs = push("two.txt");
    let mut settings = ftll_protocol::settings::MachineSettings::default();
    settings.values.insert("git.auto_pull".into(), true.into());
    daemon.orchestrator.settings.set(settings);
    thread_in(&mut client, &app, WorkspaceChoice::NewWorktree { base: None })
        .await
        .unwrap();
    assert_eq!(sh(&work, &["rev-parse", "HEAD"]).trim(), theirs);

    // Both moved on: refused, never merged.
    push("three.txt");
    write(&work, "mine.txt", "mine\n");
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "mine"]);
    let before = sh(&work, &["rev-parse", "HEAD"]);
    let diverged = pull(&mut client, &thread).await.unwrap_err();
    assert_eq!(diverged.code, ErrorCode::Conflict);
    assert!(diverged.message.contains("fast-forward"), "{}", diverged.message);
    assert_eq!(sh(&work, &["rev-parse", "HEAD"]), before);

    // git init: a folder that isn't a repository becomes one; one that is stays as it was.
    let plain = root.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let plain = project(&mut client, &plain).await;
    for _ in 0..2 {
        let init = client
            .command(Command::Repo(repo::Command::GitInit {
                project: plain.id.clone(),
                remote: None,
            }))
            .await;
        assert_eq!(init, Ok(Reply::Accepted));
    }
    assert!(Path::new(&plain.path).join(".git").exists());
    daemon.stop();
}
