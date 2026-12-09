//! Git on a satellite, against real temporary repositories: status pushed with ahead and behind
//! against a bare upstream, branches, per-thread worktrees, and every kind of diff.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::git::{DIRTY_WORKTREE, DiffKind, FileChange, GitStatus, WorkspaceChoice};
use ftll_protocol::{Command, ErrorCode, Project, Reply, Request, RequestId, StreamItem, Thread};
use ftll_satellite::git::{Config, ops::DIRTY_SWITCH};
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(15);

/// Runs git in `dir` (test code may block) and returns stdout.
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

/// A repository on `main` with one commit, pushed to a bare upstream it tracks.
fn repo(root: &Path) -> (PathBuf, PathBuf) {
    let upstream = root.join("upstream.git");
    let work = root.join("app");
    std::fs::create_dir_all(&work).unwrap();
    sh(
        root,
        &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
    );
    sh(&work, &["init", "-q", "-b", "main"]);
    write(&work, "README.md", "# app\n");
    write(&work, "src/lib.rs", "fn a() {}\nfn b() {}\n");
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "first"]);
    sh(&work, &["remote", "add", "origin", upstream.to_str().unwrap()]);
    sh(&work, &["push", "-q", "-u", "origin", "main"]);
    sh(&work, &["remote", "set-head", "origin", "main"]);
    let work = work.canonicalize().unwrap();
    (work, upstream)
}

async fn daemon(data: &Path) -> Daemon {
    let daemon = Daemon::start(data).await;
    daemon.orchestrator.git.configure(Config {
        worktrees: Some(data.join("worktrees")),
        prefix: "ftll/".into(),
        blobs: Some(data.join(ftll_satellite::config::BLOBS)),
    });
    tokio::spawn(daemon.orchestrator.clone().keep_checkpoints());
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
    title: Option<&str>,
    workspace: WorkspaceChoice,
) -> Thread {
    match client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: title.map(Into::into),
            model: None,
            workspace,
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

async fn watch(client: &mut Client, thread: &Thread) {
    let reply = client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
        })
        .await;
    assert_eq!(reply, Ok(Reply::Subscribed));
}

/// The next git status on the stream that `ok` accepts, skipping everything else.
async fn status_where(client: &mut Client, ok: impl Fn(&GitStatus) -> bool) -> GitStatus {
    let until = tokio::time::Instant::now() + WAIT;
    let mut last = None;
    while tokio::time::Instant::now() < until {
        let left = until - tokio::time::Instant::now();
        let Ok((_, item)) = tokio::time::timeout(left, client.next_stream_within(WAIT)).await else {
            break;
        };
        if let StreamItem::Git(status) = item {
            if ok(&status) {
                return status;
            }
            last = Some(status);
        }
    }
    panic!("no matching git status in time; the last was {last:?}");
}

async fn diff(client: &mut Client, thread: &Thread, kind: DiffKind) -> ftll_protocol::Diff {
    match client
        .command(Command::GitDiff {
            thread: thread.id.clone(),
            diff: kind,
        })
        .await
    {
        Ok(Reply::Diff { diff }) => *diff,
        other => panic!("expected a diff, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_is_pushed_with_ahead_and_behind_against_a_bare_upstream() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, upstream) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    watch(&mut client, &thread).await;

    let first = status_where(&mut client, |_| true).await;
    assert!(first.repo);
    assert!(!first.worktree);
    assert_eq!(first.branch.as_deref(), Some("main"));
    assert_eq!(first.upstream.as_deref(), Some("origin/main"));
    assert_eq!((first.ahead, first.behind, first.changed()), (0, 0, 0));
    assert_eq!(first.base.as_deref(), Some("origin/main"));
    assert_eq!(first.workspace, work.to_string_lossy());

    // A commit here is seen by the watcher on its own: no refresh is asked for.
    write(&work, "src/lib.rs", "fn a() {}\nfn b() { 1 }\n");
    sh(&work, &["commit", "-q", "-am", "second"]);
    let ahead = status_where(&mut client, |s| s.ahead == 1).await;
    assert_eq!(ahead.behind, 0);

    // Someone else pushes; a fetch here makes this one behind as well.
    let other = root.path().join("other");
    sh(
        root.path(),
        &["clone", "-q", upstream.to_str().unwrap(), other.to_str().unwrap()],
    );
    write(&other, "NOTES.md", "notes\n");
    sh(&other, &["add", "-A"]);
    sh(&other, &["commit", "-q", "-m", "theirs"]);
    sh(&other, &["push", "-q"]);
    sh(&work, &["fetch", "-q"]);
    let both = status_where(&mut client, |s| s.behind == 1).await;
    assert_eq!(both.ahead, 1);

    // Uncommitted files show up on a refresh (file edits don't touch .git, so ask).
    write(&work, "new.txt", "new\n");
    write(&work, "README.md", "# app!\n");
    let refreshed = client
        .command(Command::GitRefresh {
            thread: thread.id.clone(),
        })
        .await;
    assert_eq!(refreshed, Ok(Reply::Accepted));
    let dirty = status_where(&mut client, |s| s.untracked == 1).await;
    assert_eq!(dirty.unstaged, 1);
    assert_eq!(dirty.changed(), 2);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_is_not_a_repository_says_so_and_git_commands_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, folder.path()).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    watch(&mut client, &thread).await;
    let status = status_where(&mut client, |_| true).await;
    assert!(!status.repo);
    let refs = client
        .command(Command::GitRefs {
            thread: thread.id.clone(),
            query: None,
            limit: 50,
        })
        .await;
    assert_eq!(refs.unwrap_err().code, ErrorCode::Unsupported);
    let worktree = client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: WorkspaceChoice::NewWorktree { base: None },
        })
        .await;
    assert_eq!(worktree.unwrap_err().code, ErrorCode::BadRequest);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn branches_are_listed_made_and_switched_and_a_dirty_tree_refuses_a_switch() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, upstream) = repo(root.path());
    // A branch only the upstream has.
    let other = root.path().join("other");
    sh(
        root.path(),
        &["clone", "-q", upstream.to_str().unwrap(), other.to_str().unwrap()],
    );
    sh(&other, &["switch", "-q", "-c", "theirs"]);
    write(&other, "theirs.txt", "theirs\n");
    sh(&other, &["add", "-A"]);
    sh(&other, &["commit", "-q", "-m", "theirs"]);
    sh(&other, &["push", "-q", "-u", "origin", "theirs"]);
    sh(&work, &["fetch", "-q"]);

    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    watch(&mut client, &thread).await;
    status_where(&mut client, |s| s.branch.as_deref() == Some("main")).await;

    let created = client
        .command(Command::GitBranchCreate {
            thread: thread.id.clone(),
            name: "feat/x".into(),
            from: None,
        })
        .await;
    assert_eq!(created, Ok(Reply::Accepted));
    status_where(&mut client, |s| s.branch.as_deref() == Some("feat/x")).await;
    let again = client
        .command(Command::GitBranchCreate {
            thread: thread.id.clone(),
            name: "feat/x".into(),
            from: None,
        })
        .await;
    assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);
    let bad = client
        .command(Command::GitBranchCreate {
            thread: thread.id.clone(),
            name: "--force".into(),
            from: None,
        })
        .await;
    assert_eq!(bad.unwrap_err().code, ErrorCode::BadRequest);

    let Ok(Reply::GitRefs { refs, truncated }) = client
        .command(Command::GitRefs {
            thread: thread.id.clone(),
            query: None,
            limit: 50,
        })
        .await
    else {
        panic!("no refs");
    };
    assert!(!truncated);
    let names: Vec<_> = refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names[0], "feat/x", "the current branch comes first: {names:?}");
    assert_eq!(names[1], "main", "then the base: {names:?}");
    assert!(names.contains(&"origin/theirs"));
    assert!(
        !names.contains(&"origin/main"),
        "a remote with a local namesake is left out"
    );

    // A change to a tracked file refuses a switch, with nothing changed.
    write(&work, "README.md", "# changed\n");
    let refused = client
        .command(Command::GitSwitch {
            thread: thread.id.clone(),
            branch: "main".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.message, DIRTY_SWITCH);
    assert_eq!(sh(&work, &["branch", "--show-current"]).trim(), "feat/x");
    std::fs::write(work.join("README.md"), "# app\n").unwrap();

    // A remote branch checks out a local one that tracks it.
    let switched = client
        .command(Command::GitSwitch {
            thread: thread.id.clone(),
            branch: "origin/theirs".into(),
        })
        .await;
    assert_eq!(switched, Ok(Reply::Accepted));
    let on = status_where(&mut client, |s| s.branch.as_deref() == Some("theirs")).await;
    assert_eq!(on.upstream.as_deref(), Some("origin/theirs"));
    let missing = client
        .command(Command::GitSwitch {
            thread: thread.id.clone(),
            branch: "nope".into(),
        })
        .await;
    assert_eq!(missing.unwrap_err().code, ErrorCode::NotFound);

    // Another thread working in the same checkout refuses a switch.
    let busy = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    let sent = client
        .command(Command::MessageSend {
            thread: busy.id.clone(),
            text: "hang".into(),
        })
        .await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    let blocked = client
        .command(Command::GitSwitch {
            thread: thread.id.clone(),
            branch: "main".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(blocked.code, ErrorCode::Conflict);
    assert!(
        blocked.message.contains("still working in this checkout"),
        "{blocked:?}"
    );
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worktrees_are_made_for_threads_listed_reused_and_removed_only_when_clean_or_forced() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(
        &mut client,
        &project,
        Some("Fix the outbox"),
        WorkspaceChoice::NewWorktree { base: None },
    )
    .await;
    let workspace = *thread.workspace.clone().expect("a worktree");
    assert!(workspace.worktree);
    let expected = data
        .path()
        .canonicalize()
        .unwrap()
        .join("worktrees/app/fix-the-outbox");
    assert_eq!(PathBuf::from(&workspace.path), expected);
    assert_eq!(
        sh(&expected, &["branch", "--show-current"]).trim(),
        "ftll/fix-the-outbox"
    );

    // The backend session starts in the worktree.
    watch(&mut client, &thread).await;
    let status = status_where(&mut client, |_| true).await;
    assert!(status.worktree);
    assert_eq!(status.branch.as_deref(), Some("ftll/fix-the-outbox"));

    // Another thread with the same title gets the next free name.
    let second = thread_in(
        &mut client,
        &project,
        Some("Fix the outbox"),
        WorkspaceChoice::NewWorktree {
            base: Some("main".into()),
        },
    )
    .await;
    assert!(
        second
            .workspace
            .as_ref()
            .unwrap()
            .path
            .ends_with("fix-the-outbox-2")
    );

    let Ok(Reply::Worktrees { worktrees }) = client
        .command(Command::GitWorktrees {
            project: project.id.clone(),
        })
        .await
    else {
        panic!("no worktrees");
    };
    assert_eq!(worktrees.len(), 3);
    assert!(worktrees[0].main && !worktrees[0].ours);
    assert!(worktrees[1..].iter().all(|w| w.ours && !w.main));

    // Reusing a worktree: a third thread works in the first one's.
    let reuse = thread_in(
        &mut client,
        &project,
        None,
        WorkspaceChoice::Worktree {
            path: workspace.path.clone(),
        },
    )
    .await;
    assert_eq!(reuse.workspace, thread.workspace);
    let shared = client
        .command(Command::GitWorktreeRemove {
            thread: thread.id.clone(),
            force: false,
        })
        .await
        .unwrap_err();
    assert_eq!(shared.code, ErrorCode::Conflict);
    assert!(shared.message.contains("also works in this worktree"));
    let deleted = client
        .command(Command::ThreadDelete {
            thread: reuse.id.clone(),
        })
        .await;
    assert!(deleted.is_ok(), "{deleted:?}");

    // Uncommitted work refuses a removal unless forced.
    write(&expected, "wip.txt", "unsaved work\n");
    let dirty = client
        .command(Command::GitWorktreeRemove {
            thread: thread.id.clone(),
            force: false,
        })
        .await
        .unwrap_err();
    assert_eq!(
        (dirty.code, dirty.message.as_str()),
        (ErrorCode::Conflict, DIRTY_WORKTREE)
    );
    assert!(expected.exists());
    let forced = client
        .command(Command::GitWorktreeRemove {
            thread: thread.id.clone(),
            force: true,
        })
        .await;
    assert_eq!(forced, Ok(Reply::Accepted));
    assert!(!expected.exists());
    // The branch stays; a second removal of a worktree already gone is accepted.
    assert!(sh(&work, &["branch", "--list", "ftll/fix-the-outbox"]).contains("fix-the-outbox"));
    let again = client
        .command(Command::GitWorktreeRemove {
            thread: thread.id.clone(),
            force: false,
        })
        .await;
    assert_eq!(again, Ok(Reply::Accepted));

    // A clean worktree goes without force; a thread in the project's own folder has none.
    let clean = client
        .command(Command::GitWorktreeRemove {
            thread: second.id.clone(),
            force: false,
        })
        .await;
    assert_eq!(clean, Ok(Reply::Accepted));
    let local = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    let none = client
        .command(Command::GitWorktreeRemove {
            thread: local.id.clone(),
            force: false,
        })
        .await;
    assert_eq!(none.unwrap_err().code, ErrorCode::BadRequest);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retried_create_finds_the_worktree_its_first_attempt_made() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let config = daemon.orchestrator.git.config();
    let request = RequestId("req_crashed".into());
    let choice = WorkspaceChoice::NewWorktree { base: None };
    // As if the first attempt made the worktree, then died before recording the thread.
    let first = ftll_satellite::git::workspace::prepare(
        &request,
        &project,
        &choice,
        None,
        &config,
        &daemon.orchestrator.git,
    )
    .await
    .unwrap()
    .workspace
    .unwrap();
    let retried = ftll_satellite::git::workspace::prepare(
        &request,
        &project,
        &choice,
        None,
        &config,
        &daemon.orchestrator.git,
    )
    .await
    .unwrap()
    .workspace
    .unwrap();
    assert_eq!(first, retried);
    // A different request for the same title makes its own.
    let other = ftll_satellite::git::workspace::prepare(
        &RequestId("req_other".into()),
        &project,
        &choice,
        None,
        &config,
        &daemon.orchestrator.git,
    )
    .await
    .unwrap()
    .workspace
    .unwrap();
    assert_ne!(first.path, other.path);
    assert_eq!(sh(&work, &["worktree", "list"]).lines().count(), 3);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktree_swapped_for_a_symlink_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(
        &mut client,
        &project,
        Some("swap"),
        WorkspaceChoice::NewWorktree { base: None },
    )
    .await;
    let path = PathBuf::from(&thread.workspace.as_ref().unwrap().path);
    std::fs::rename(&path, root.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(&work, &path).unwrap();
    let refused = client
        .command(Command::GitRefs {
            thread: thread.id.clone(),
            query: None,
            limit: 10,
        })
        .await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::BadRequest);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_kind_of_diff() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;

    // Uncommitted: a modified file, a new untracked one, a deleted one and a rename.
    write(&work, "src/lib.rs", "fn a() {}\nfn b() { 2 }\nfn c() {}\n");
    write(&work, "notes/todo.txt", "one\ntwo\n");
    sh(&work, &["mv", "README.md", "READ.md"]);
    let uncommitted = diff(&mut client, &thread, DiffKind::Uncommitted).await;
    assert_eq!(uncommitted.from, "HEAD");
    let summary: Vec<_> = uncommitted
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change, f.additions, f.deletions))
        .collect();
    assert!(
        summary.contains(&("src/lib.rs", FileChange::Modified, 2, 1)),
        "{summary:?}"
    );
    assert!(
        summary.contains(&("notes/todo.txt", FileChange::Added, 2, 0)),
        "{summary:?}"
    );
    let rename = uncommitted.files.iter().find(|f| f.path == "READ.md").unwrap();
    assert_eq!(rename.change, FileChange::Renamed);
    assert_eq!(rename.old_path.as_deref(), Some("README.md"));
    assert!(uncommitted.files.iter().all(|f| f.patch.is_some()));
    assert_eq!(uncommitted.blob, None);
    // The real index is untouched: the untracked file is still untracked.
    assert!(sh(&work, &["status", "--porcelain"]).contains("?? notes/"));

    // A branch with a commit of its own and work on top: branch vs base has both.
    sh(&work, &["switch", "-q", "-c", "feat"]);
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "feature work"]);
    write(&work, "late.txt", "late\n");
    let branch = diff(&mut client, &thread, DiffKind::Branch).await;
    assert_eq!(branch.from, "origin/main");
    let paths: Vec<_> = branch.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths.contains(&"src/lib.rs") && paths.contains(&"late.txt"),
        "{paths:?}"
    );

    // Commits: the branch's own, newest first, and one commit's diff.
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "late"]);
    let Ok(Reply::Commits { commits }) = client
        .command(Command::GitCommits {
            thread: thread.id.clone(),
            limit: 100,
        })
        .await
    else {
        panic!("no commits");
    };
    let subjects: Vec<_> = commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["late", "feature work"]);
    let one = diff(
        &mut client,
        &thread,
        DiffKind::Commit {
            sha: commits[0].sha.clone(),
        },
    )
    .await;
    assert_eq!(one.files.len(), 1);
    assert_eq!(one.files[0].path, "late.txt");
    assert_eq!(one.to, commits[0].short);
    let bad = client
        .command(Command::GitDiff {
            thread: thread.id.clone(),
            diff: DiffKind::Commit {
                sha: "HEAD;rm".into(),
            },
        })
        .await;
    assert_eq!(bad.unwrap_err().code, ErrorCode::BadRequest);
    daemon.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_diff_is_what_changed_while_it_ran() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    // Uncommitted before the thread starts: not the turn's.
    write(&work, "before.txt", "already here\n");
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    // The checkpoint the thread's creation takes.
    wait_for_checkpoints(&daemon, 1).await;

    let Ok(Reply::MessageSent { run, .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
        })
        .await
    else {
        panic!("not sent");
    };
    write(&work, "src/lib.rs", "fn a() {}\nfn b() { 3 }\n");
    // While it runs, the turn so far.
    let live = diff(&mut client, &thread, DiffKind::Turn { run: run.clone() }).await;
    assert_eq!((live.from.as_str(), live.to.as_str()), ("Start of turn", "Now"));
    let paths: Vec<_> = live.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs"]);

    let stopped = client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run: run.clone(),
        })
        .await;
    assert_eq!(stopped, Ok(Reply::Accepted));
    wait_for_checkpoints(&daemon, 2).await;
    // Edits after the turn ended aren't the turn's.
    write(&work, "after.txt", "later\n");
    let ended = diff(&mut client, &thread, DiffKind::Turn { run: run.clone() }).await;
    assert_eq!(ended.to, "End of turn");
    let paths: Vec<_> = ended.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs"]);
    let unknown = client
        .command(Command::GitDiff {
            thread: thread.id.clone(),
            diff: DiffKind::Turn {
                run: "run_nope".into(),
            },
        })
        .await;
    assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);
    let refs = sh(&work, &["for-each-ref", "refs/ftll/checkpoints"]);
    assert_eq!(refs.lines().count(), 2, "{refs}");
    daemon.stop();
}

async fn wait_for_checkpoints(daemon: &Daemon, n: usize) {
    let until = tokio::time::Instant::now() + WAIT;
    loop {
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
        if have as usize >= n {
            return;
        }
        assert!(tokio::time::Instant::now() < until, "only {have} checkpoints");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_diff_comes_as_a_blob_on_a_lane() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    let thread = thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    let big: String = (0..30_000)
        .map(|n| format!("line {n} of a large generated file\n"))
        .collect();
    write(&work, "big.txt", &big);
    let diff = diff(&mut client, &thread, DiffKind::Uncommitted).await;
    let blob = diff.blob.clone().expect("a blob");
    assert!(diff.files.iter().all(|f| f.patch.is_none()));
    assert_eq!(diff.files[0].additions, 30_000);

    let app = ftll_client::Client::start(
        ftll_client::ClientConfig {
            addr: daemon.addr,
            launch: None,
            name: "git".into(),
            handshake_timeout: WAIT,
            auth: None,
        },
        |_| {},
    )
    .unwrap();
    let bytes = tokio::time::timeout(WAIT, app.get_blob(blob))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.starts_with("diff --git a/big.txt b/big.txt"));
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
            .count(),
        30_000
    );
    daemon.stop();
}
