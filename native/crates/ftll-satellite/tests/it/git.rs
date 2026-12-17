//! Git on a satellite, against real temporary repositories: status pushed with ahead and behind
//! against a bare upstream, branches, per-thread worktrees, and every kind of diff.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::git::{DIRTY_WORKTREE, DiffKind, FileChange, GitStatus, WorkspaceChoice};
use ftll_protocol::{Command, ErrorCode, Project, Reply, Request, RequestId, StreamItem, Thread};
use ftll_satellite::git::{Config, ops::DIRTY_SWITCH};
use ftll_testkit::{Client, Daemon};

/// Long enough that only a real hang fails a wait, on a machine loaded by parallel builds.
const WAIT: Duration = Duration::from_secs(60);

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
    let daemon = daemon_without_checkpoints(data).await;
    tokio::spawn(daemon.orchestrator.clone().keep_checkpoints());
    daemon
}

async fn daemon_without_checkpoints(data: &Path) -> Daemon {
    let daemon = Daemon::start(data).await;
    daemon.orchestrator.git.configure(Config {
        worktrees: Some(data.join("worktrees")),
        prefix: "ftll/".into(),
        blobs: Some(data.join(ftll_satellite::config::BLOBS)),
        ..Config::default()
    });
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
            log: None,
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
    assert!(first.checkouts.is_empty());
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
            stay: false,
            thread: thread.id.clone(),
            name: "feat/x".into(),
            from: None,
        })
        .await;
    assert_eq!(created, Ok(Reply::Accepted));
    status_where(&mut client, |s| s.branch.as_deref() == Some("feat/x")).await;
    let again = client
        .command(Command::GitBranchCreate {
            stay: false,
            thread: thread.id.clone(),
            name: "feat/x".into(),
            from: None,
        })
        .await;
    assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);
    let bad = client
        .command(Command::GitBranchCreate {
            stay: false,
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
    assert_eq!(
        refs[1].tracking,
        Some(ftll_protocol::git::Tracking { ahead: 0, behind: 0 })
    );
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
    let created = client
        .command(Command::GitBranchCreate {
            thread: thread.id.clone(),
            name: "save-for-later".into(),
            from: Some("origin/theirs".into()),
            stay: true,
        })
        .await;
    assert_eq!(created, Ok(Reply::Accepted));
    assert_eq!(
        sh(&work, &["rev-parse", "save-for-later"]),
        sh(&work, &["rev-parse", "origin/theirs"])
    );
    assert_eq!(
        std::fs::read_to_string(work.join("README.md")).unwrap(),
        "# changed\n"
    );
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
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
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

// Project identity (N1)
#[tokio::test]
async fn two_projects_on_one_repository_keep_their_own_names_icons_and_checkouts() {
    use ftll_protocol::sidebar::ProjectIcon;
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    sh(&work, &["worktree", "add", "-q", "-b", "docs", "../docs"]);
    let docs = work.parent().unwrap().join("docs");
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let app = project(&mut client, &work).await;
    let site = project(&mut client, &docs).await;
    assert_ne!(app.id, site.id);
    let edit = |name: &str| Command::ProjectIdentity {
        project: site.id.clone(),
        name: name.into(),
        icon: Some(ProjectIcon::Web),
        color: Some(ftll_protocol::sidebar::ProjectColor::Coral),
    };
    assert_eq!(
        client.command(edit("   ")).await.unwrap_err().code,
        ErrorCode::BadRequest
    );
    client.command(edit(" Handbook ")).await.unwrap();
    assert_eq!(project(&mut client, &work).await, app);
    let again = project(&mut client, &docs).await;
    assert_eq!(again.id, site.id);
    assert_eq!(again.name, "Handbook");
    assert_eq!(again.sidebar.icon, Some(ProjectIcon::Web));
    assert_eq!(again.sidebar.color, ftll_protocol::sidebar::ProjectColor::Coral);
    let thread = thread_in(&mut client, &again, None, WorkspaceChoice::Local).await;
    watch(&mut client, &thread).await;
    let status = status_where(&mut client, |_| true).await;
    assert_eq!(status.branch.as_deref(), Some("docs"));
    assert_eq!(Path::new(&status.workspace), docs);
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
            machine: None,
            thread: Some(thread.id.clone()),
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
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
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

/// The checkpoint task may first run after a thread is made (a loaded machine): it subscribes to
/// the log when started, not when it first runs, so the thread still gets its checkpoint.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_made_before_the_checkpoint_task_first_runs_gets_its_checkpoint() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (work, _) = repo(root.path());
    let daemon = daemon_without_checkpoints(data.path()).await;
    let keeping = daemon.orchestrator.clone().keep_checkpoints();
    let mut client = Client::connect(daemon.addr).await;
    let project = project(&mut client, &work).await;
    thread_in(&mut client, &project, None, WorkspaceChoice::Local).await;
    tokio::spawn(keeping);
    wait_for_checkpoints(&daemon, 1).await;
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
            remote: None,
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

// Git actions
mod actions {
    // Git actions and pull requests on a satellite, against real temporary repositories with a bare
    // remote, and a fake `gh` (a shell script answering from canned JSON) for GitHub: commit, push
    // and the combined actions; messages drafted by the thread's model and edited; linking; status
    // sync from open through failing and passing checks to merged; a watch waking the agent once
    // per new failure or review; read backoff, rate limits and stopping; and no `gh` at all.
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use ftll_protocol::git::{
        CommitMessage, Forge, GitAction, PrChecks, PrReview, PrState, PrText, ThreadPr, WorkspaceChoice,
    };
    use ftll_protocol::{Command, ErrorCode, Project, Reply, RequestId, Thread, ThreadId, ThreadStatus};
    use ftll_satellite::git::Config;
    use ftll_satellite::git::forge::Gh;
    use ftll_satellite::git::pr::Timing;
    use ftll_testkit::{Client, Daemon};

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

    /// A repository on `main` with one commit, pushed to a bare remote it tracks, with an identity
    /// for the satellite's commits.
    fn repo(root: &Path) -> (PathBuf, PathBuf) {
        let upstream = root.join("upstream.git");
        let work = root.join("app");
        std::fs::create_dir_all(&work).unwrap();
        sh(
            root,
            &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
        );
        sh(&work, &["init", "-q", "-b", "main"]);
        sh(&work, &["config", "user.name", "Test"]);
        sh(&work, &["config", "user.email", "test@example.com"]);
        write(&work, "README.md", "# app\n");
        sh(&work, &["add", "-A"]);
        sh(&work, &["commit", "-q", "-m", "first"]);
        sh(&work, &["remote", "add", "origin", upstream.to_str().unwrap()]);
        sh(&work, &["push", "-q", "-u", "origin", "main"]);
        sh(&work, &["remote", "set-head", "origin", "main"]);
        (work.canonicalize().unwrap(), upstream)
    }

    /// A fake `gh` in `dir`: it logs each call to `calls`, is signed in while `authed` exists (as
    /// the login in `login`), answers `pr view` with `view.json` (none while it's missing), fails
    /// every call while `fail` exists and hits the rate limit while `rate` does, finds no GitHub
    /// remote while `offhub` does, and on `pr create` moves `created.json` to `view.json` and
    /// prints its URL.
    struct FakeGh {
        dir: PathBuf,
    }

    const SCRIPT: &str = r#"#!/bin/sh
    d="$(cd "$(dirname "$0")" && pwd)"
    echo "$*" >> "$d/calls"
    if [ -f "$d/rate" ]; then echo "API rate limit exceeded for user ID 1." >&2; exit 1; fi
    if [ -f "$d/fail" ]; then echo "HTTP 502: Bad Gateway" >&2; exit 1; fi
    case "$1 $2" in
      "auth status")
        if [ -f "$d/authed" ]; then echo "Logged in"; exit 0; fi
        echo "You are not logged into any GitHub hosts. To log in, run: gh auth login" >&2; exit 1 ;;
      "api user") cat "$d/login"; exit 0 ;;
      "repo view")
        if [ -f "$d/offhub" ]; then
          echo "none of the git remotes configured for this repository point to a known GitHub host." >&2; exit 1
        fi
        echo "https://github.com/o/app"; exit 0 ;;
      "pr view")
        if [ -f "$d/view.json" ]; then cat "$d/view.json"; exit 0; fi
        echo "no pull requests found for branch \"$3\"" >&2; exit 1 ;;
      "pr create")
        mv "$d/created.json" "$d/view.json"
        echo "Creating pull request"
        echo "https://github.com/o/app/pull/12"
        exit 0 ;;
      "pr list") cat "$d/list.json"; exit 0 ;;
      "issue view")
        if [ -f "$d/issue.json" ]; then cat "$d/issue.json"; exit 0; fi
        echo "Could not resolve to an issue or pull request with the number of $3." >&2; exit 1 ;;
      "issue list") cat "$d/issues.json"; exit 0 ;;
      "issue close"|"issue comment"|"issue edit"|"issue reopen") exit 0 ;;
      "pr diff") cat "$d/diff.txt"; exit 0 ;;
      "pr merge"|"pr comment"|"pr review"|"pr edit"|"pr close"|"pr reopen"|"pr ready") exit 0 ;;
      "api --method=DELETE"|"api --method=POST") exit 0 ;;
      "api repos/{owner}/{repo}/stacks?pull_request=12") echo '[{"number":3}]'; exit 0 ;;
      "api repos/{owner}/{repo}/stacks/3") echo '{"number":3,"base":{"ref":"main"},"pull_requests":[{"number":10,"head":{"ref":"base"},"state":"closed","merged_at":"2026-01-01"},{"number":12,"title":"Ship it","base":{"ref":"base"},"head":{"ref":"feat/x"},"state":"open"}]}'; exit 0 ;;
      "api repos/{owner}/{repo}/pulls/12/comments"*) echo '[{"id":20,"user":{"login":"pat"},"path":"pr.txt","line":1,"side":"RIGHT","body":"Why?"}]'; exit 0 ;;
    esac
    echo "unknown command $*" >&2
    exit 1
    "#;

    impl FakeGh {
        fn new(root: &Path) -> Self {
            let dir = root.join("gh");
            std::fs::create_dir_all(&dir).unwrap();
            let bin = dir.join("gh");
            std::fs::write(&bin, SCRIPT).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            std::fs::write(dir.join("authed"), "").unwrap();
            std::fs::write(dir.join("login"), "me\n").unwrap();
            Self { dir }
        }

        fn bin(&self) -> PathBuf {
            self.dir.join("gh")
        }

        fn set(&self, file: &str, on: bool) {
            let path = self.dir.join(file);
            if on {
                std::fs::write(path, "").unwrap();
            } else {
                let _ = std::fs::remove_file(path);
            }
        }

        fn view(&self, json: &str) {
            std::fs::write(self.dir.join("view.json"), json).unwrap();
        }

        fn will_create(&self, json: &str) {
            std::fs::write(self.dir.join("created.json"), json).unwrap();
        }

        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn count(&self, starts: &str) -> usize {
            self.calls().iter().filter(|c| c.starts_with(starts)).count()
        }
    }

    /// `gh pr view --json` for pull request 12 from `feat/x` into `main`.
    fn pr_json(state: &str, checks: &str, decision: &str, remarks: &str) -> String {
        format!(
            r#"{{"number":12,"url":"https://github.com/o/app/pull/12","title":"Scripted change",
            "state":"{state}","isDraft":false,"headRefName":"feat/x","baseRefName":"main",
            "headRefOid":"0123456789","reviewDecision":"{decision}","statusCheckRollup":[{checks}],
            "reviews":[{remarks}],"comments":[],"author":{{"login":"me"}},"body":"Body",
            "isCrossRepository":false,"additions":1,"deletions":0,"changedFiles":1}}"#
        )
    }

    const FAILING: &str =
        r#"{"name":"test","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"https://ci/run/1"}"#;
    const RERUN_FAILING: &str =
        r#"{"name":"test","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"https://ci/run/2"}"#;
    const PASSING: &str =
        r#"{"name":"test","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://ci/run/3"}"#;
    const PENDING: &str = r#"{"name":"test","status":"IN_PROGRESS","conclusion":""}"#;

    /// A review comment. (Not "changes requested": the scripted agent takes any message with
    /// "hang" in it as one to hang on.)
    fn review(id: &str, who: &str, body: &str) -> String {
        format!(
            r#"{{"id":"{id}","author":{{"login":"{who}"}},"body":"{body}","state":"COMMENTED","submittedAt":"2099-01-01T00:00:00Z"}}"#
        )
    }

    /// Reads an hour apart, backing off to at most six hours, so a test drives every read itself
    /// (`pr_sync`, `pr_pass` with `due_now`); threads are searched for pull requests on every pass.
    fn timing() -> Timing {
        Timing {
            open: Duration::from_secs(3600),
            idle: Duration::from_secs(3600),
            backoff_max: Duration::from_secs(6 * 3600),
            rate_pause: Duration::from_secs(3600),
            discover: Duration::ZERO,
            ..Timing::default()
        }
    }

    async fn daemon(data: &Path, gh: &Path) -> Daemon {
        let daemon = Daemon::start(data).await;
        daemon.orchestrator.git.configure(Config {
            worktrees: Some(data.join("worktrees")),
            prefix: "ftll/".into(),
            blobs: Some(data.join(ftll_satellite::config::BLOBS)),
            ..Config::default()
        });
        daemon
            .orchestrator
            .git
            .configure_forge(Arc::new(Gh::new(gh)), timing());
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

    async fn thread_in(client: &mut Client, project: &Project, workspace: WorkspaceChoice) -> Thread {
        match client
            .command(Command::ThreadCreate {
                project: project.id.clone(),
                title: Some("Work".into()),
                model: None,
                workspace,
            })
            .await
        {
            Ok(Reply::Thread { thread }) => thread,
            other => panic!("expected a thread, got {other:?}"),
        }
    }

    async fn stored(daemon: &Daemon, thread: &ThreadId) -> Thread {
        let id = thread.clone();
        daemon
            .orchestrator
            .read(move |store| store.thread(&id))
            .await
            .unwrap()
            .unwrap()
    }

    async fn pr_of(daemon: &Daemon, thread: &ThreadId) -> Option<ThreadPr> {
        stored(daemon, thread).await.pr
    }

    fn commit(subject: &str) -> Option<CommitMessage> {
        Some(CommitMessage {
            subject: subject.into(),
            body: String::new(),
        })
    }

    fn pr_text() -> Option<PrText> {
        Some(PrText {
            base: None,
            title: "Scripted change".into(),
            body: "## Summary".into(),
            draft: false,
        })
    }

    async fn act(
        client: &mut Client,
        thread: &Thread,
        action: GitAction,
        commit: Option<CommitMessage>,
        pr: Option<PrText>,
    ) -> Result<Reply, ftll_protocol::RpcError> {
        client
            .command(Command::GitAction {
                paths: None,
                reviewed: None,
                thread: thread.id.clone(),
                action,
                commit,
                pr,
                approved_hooks: None,
            })
            .await
    }

    fn remote_log(upstream: &Path, branch: &str) -> String {
        sh(upstream, &["log", "--format=%s", branch])
    }

    /// Waits on the log's live events, never a clock, until `thread` has no run going.
    async fn idle(daemon: &Daemon, thread: &ThreadId) {
        let mut live = daemon.orchestrator.live();
        let deadline = tokio::time::Instant::now() + WAIT;
        while stored(daemon, thread).await.status == ThreadStatus::Running {
            let _ = tokio::time::timeout_at(deadline, live.recv())
                .await
                .expect("the thread to go idle");
        }
    }

    /// Reads the pull request now, then delivers what the watch owes once the agent is free.
    async fn sync_and_tell(daemon: &Daemon, thread: &ThreadId) {
        daemon.orchestrator.pr_sync(thread, true).await.unwrap();
        idle(daemon, thread).await;
        daemon.orchestrator.pr_deliver().await;
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn push_hooks_require_the_current_files_and_configuration_before_any_step() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        sh(&work, &["config", "core.hooksPath", ".checks"]);
        let hook = ".checks/pre-push";
        write(&work, hook, "#!/bin/sh\necho first >> .git/ran\n");
        std::fs::set_permissions(work.join(hook), std::fs::Permissions::from_mode(0o700)).unwrap();
        sh(&work, &["config", "hook.record.event", "reference-transaction"]);
        sh(
            &work,
            &["config", "hook.record.command", "echo private >> .git/record"],
        );
        use ftll_protocol::git::{HookApproval, HookChoice};
        let approve = |digest, choice| Some(HookApproval { digest, choice });
        let push = |approved_hooks| Command::GitAction {
            paths: None,
            reviewed: None,
            thread: thread.id.clone(),
            action: GitAction::CommitPush,
            commit: commit("With checks"),
            pr: None,
            approved_hooks,
        };
        let Ok(Reply::PushHooks { hooks }) = client.command(push(None)).await else {
            panic!("expected hooks")
        };
        assert_eq!(hooks.destination, "origin/main");
        assert!(hooks.names.iter().any(|n| n.ends_with(hook)));
        assert!(hooks.names.iter().any(|n| n.contains("hook.record.command")));
        assert!(!format!("{hooks:?}").contains("echo private"));
        let preview = Command::Repo(ftll_protocol::repo::Command::GitHookPreview {
            hooks: hooks.clone(),
            index: 0,
        });
        let Ok(Reply::Repo(ftll_protocol::repo::Reply::GitHookPreview { text })) =
            client.command(preview.clone()).await
        else {
            panic!("expected preview")
        };
        assert_eq!(text, "echo private >> .git/record");
        write(&work, hook, "#!/bin/sh\necho second >> .git/ran\n");
        assert!(
            client
                .command(push(approve(hooks.digest, HookChoice::Once)))
                .await
                .is_err()
        );
        let Ok(Reply::PushHooks { hooks }) = client.command(push(None)).await else {
            panic!("expected hooks")
        };
        assert!(client.command(preview).await.is_err());
        sh(&work, &["config", "hook.record.command", "true"]);
        assert!(
            client
                .command(push(approve(hooks.digest, HookChoice::Once)))
                .await
                .is_err()
        );
        assert_eq!(remote_log(&work, "HEAD").trim(), "first");
        assert!(!work.join(".git/ran").exists());
        let Ok(Reply::PushHooks { hooks }) = client.command(push(None)).await else {
            panic!("expected hooks")
        };
        let result = client
            .command(push(approve(hooks.digest, HookChoice::Once)))
            .await;
        assert!(matches!(result, Ok(Reply::GitActionDone { .. })), "{result:?}");
        assert_eq!(
            std::fs::read_to_string(work.join(".git/ran")).unwrap(),
            "second\n"
        );
        assert!(remote_log(&upstream, "main").starts_with("With checks"));
        write(&work, "README.md", "again");
        let Ok(Reply::PushHooks { hooks }) = client.command(push(None)).await else {
            panic!("once expired")
        };
        assert!(matches!(
            client
                .command(push(approve(hooks.digest, HookChoice::Skip)))
                .await,
            Ok(Reply::GitActionDone { .. })
        ));
        assert_eq!(
            std::fs::read_to_string(work.join(".git/ran")).unwrap(),
            "second\n"
        );
        write(&work, "README.md", "remember");
        let Ok(Reply::PushHooks { hooks }) = client.command(push(None)).await else {
            panic!("skip expired")
        };
        assert!(matches!(
            client
                .command(push(approve(hooks.digest, HookChoice::Always)))
                .await,
            Ok(Reply::GitActionDone { .. })
        ));
        write(&work, "README.md", "approved");
        assert!(matches!(
            client.command(push(None)).await,
            Ok(Reply::GitActionDone { .. })
        ));
        write(&work, hook, "#!/bin/sh\nexit 1\n");
        assert!(matches!(
            client.command(push(None)).await,
            Ok(Reply::PushHooks { .. })
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn commit_push_and_the_combined_actions_reach_a_bare_remote() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;

        // Commit alone: everything, untracked files included, under the edited message.
        write(&work, "src/a.rs", "fn a() {}\n");
        write(&work, "README.md", "# app!\n");
        let done = act(&mut client, &thread, GitAction::Commit, commit("Add a"), None).await;
        let Ok(Reply::GitActionDone { done }) = done else {
            panic!("{done:?}")
        };
        assert!(done.commit.is_some() && done.pushed.is_none());
        assert_eq!(sh(&work, &["log", "-1", "--format=%s"]).trim(), "Add a");
        assert_eq!(sh(&work, &["status", "--porcelain"]), "");
        // Nothing left: a second commit is refused rather than made empty.
        let again = act(&mut client, &thread, GitAction::Commit, commit("Again"), None).await;
        assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);

        // A reviewed push is tied to this checkout and exact revision.
        let inspect = || Command::GitPushPreview {
            thread: thread.id.clone(),
        };
        let push = |digest| Command::GitAction {
            thread: thread.id.clone(),
            action: GitAction::Push,
            commit: None,
            pr: None,
            approved_hooks: None,
            paths: None,
            reviewed: Some(digest),
        };
        let Ok(Reply::GitPushPreview { preview }) = client.command(inspect()).await else {
            panic!("missing preview")
        };
        assert_eq!((&*preview.source, &*preview.destination), ("main", "origin/main"));
        assert_eq!((preview.count, preview.files), (1, 2));
        let row = &preview.commits[0];
        assert_eq!((&*row.subject, row.additions, row.deletions), ("Add a", 2, 1));
        assert_eq!(row.short, sh(&work, &["rev-parse", "--short", "HEAD"]).trim());
        sh(&work, &["commit", "-q", "--amend", "-m", "Review a"]);
        let refused = client.command(push(preview.digest)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict);
        assert_eq!(remote_log(&upstream, "main").trim(), "first");
        let Ok(Reply::GitPushPreview { preview }) = client.command(inspect()).await else {
            panic!("missing new preview")
        };
        assert_eq!(preview.commits[0].subject, "Review a");
        let pushed = client.command(push(preview.digest)).await;
        assert!(
            matches!(pushed, Ok(Reply::GitActionDone { ref done }) if done.pushed.as_deref() == Some("origin/main"))
        );
        assert_eq!(remote_log(&upstream, "main").lines().next(), Some("Review a"));
        let nothing = act(&mut client, &thread, GitAction::Push, None, None).await;
        assert_eq!(nothing.unwrap_err().code, ErrorCode::Conflict);

        // Only the selected path enters the commit, even with a staged edit elsewhere.
        write(&work, "README.md", "staged\n");
        sh(&work, &["add", "README.md"]);
        write(&work, "src/picked.rs", "fn picked() {}\n");
        let pick = |path: &str| Command::GitAction {
            thread: thread.id.clone(),
            action: GitAction::Commit,
            commit: commit("Pick one"),
            pr: None,
            paths: Some(vec![path.to_owned()]),
            reviewed: None,
            approved_hooks: None,
        };
        assert!(client.command(pick("src")).await.is_err());
        client.command(pick("src/picked.rs")).await.unwrap();
        assert_eq!(
            sh(&work, &["diff", "--name-only", "HEAD^", "HEAD"]).trim(),
            "src/picked.rs"
        );
        assert_eq!(
            sh(&work, &["diff", "--cached", "--name-only"]).trim(),
            "README.md"
        );

        // Commit and push in one.
        write(&work, "src/b.rs", "fn b() {}\n");
        act(&mut client, &thread, GitAction::CommitPush, commit("Add b"), None)
            .await
            .unwrap();
        assert_eq!(remote_log(&upstream, "main").lines().next(), Some("Add b"));

        // On a new branch with no upstream: commit, push (setting it) and open a pull request.
        client
            .command(Command::GitBranchCreate {
                stay: false,
                thread: thread.id.clone(),
                name: "feat/x".into(),
                from: None,
            })
            .await
            .unwrap();
        write(&work, "src/c.rs", "fn c() {}\n");
        let mut chosen = pr_text().unwrap();
        chosen.base = Some("missing".into());
        let rejected = act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            commit("Not yet"),
            Some(chosen.clone()),
        )
        .await;
        assert_eq!(rejected.unwrap_err().code, ErrorCode::Conflict);
        assert_eq!(remote_log(&work, "HEAD").lines().next(), Some("Add b"));
        sh(&work, &["push", "origin", "HEAD:refs/heads/release/v2"]);
        chosen.base = Some("release/v2".into());
        gh.will_create(
            &pr_json("OPEN", PENDING, "", "")
                .replace(r#""baseRefName":"main""#, r#""baseRefName":"release/v2""#),
        );
        let done = act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            commit("Add c"),
            Some(chosen),
        )
        .await;
        let Ok(Reply::GitActionDone { done }) = done else {
            panic!("{done:?}")
        };
        assert_eq!(done.pushed.as_deref(), Some("origin/feat/x"));
        let pr = done.pr.unwrap();
        assert_eq!(pr.base, "release/v2");
        assert_eq!(
            (pr.number, pr.state, pr.checks),
            (12, PrState::Open, PrChecks::Pending)
        );
        assert_eq!(remote_log(&upstream, "feat/x").lines().next(), Some("Add c"));
        assert_eq!(
            sh(&work, &["rev-parse", "--abbrev-ref", "feat/x@{upstream}"]).trim(),
            "origin/feat/x"
        );
        assert!(
            gh.calls()
                .iter()
                .any(|c| c.starts_with("pr create --head feat/x --base release/v2 --title Scripted change"))
        );
        // Linked on the thread, in the log, for every client.
        assert_eq!(pr_of(&daemon, &thread.id).await.map(|p| p.number), Some(12));

        // The same action again under a new request id: nothing to commit or push, and the pull
        // request already open is found, not opened twice.
        let again = act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            commit("Add c"),
            pr_text(),
        )
        .await;
        assert!(
            matches!(again, Ok(Reply::GitActionDone { ref done }) if done.commit.is_none() && done.pushed.is_none() && done.pr.is_some())
        );
        assert_eq!(gh.count("pr create"), 1);

        // F3: a repository whose remotes aren't on GitHub says so before anything is committed.
        gh.set("offhub", true);
        write(&work, "src/d.rs", "fn d() {}\n");
        let commits = sh(&work, &["rev-list", "--count", "HEAD"]);
        let refused = act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            commit("Add d"),
            pr_text(),
        )
        .await
        .unwrap_err();
        assert!(refused.message.contains("aren't on GitHub"), "{refused:?}");
        assert!(!refused.message.contains("Committed"), "{refused:?}");
        assert_eq!(sh(&work, &["rev-list", "--count", "HEAD"]), commits);
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_commits_at_once_make_one() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut first = Client::connect(daemon.addr).await;
        let mut second = Client::connect(daemon.addr).await;
        let project = project(&mut first, &work).await;
        let thread = thread_in(&mut first, &project, WorkspaceChoice::Local).await;
        write(&work, "src/a.rs", "fn a() {}\n");
        let (a, b) = tokio::join!(
            act(&mut first, &thread, GitAction::Commit, commit("One"), None),
            act(&mut second, &thread, GitAction::Commit, commit("Two"), None),
        );
        assert_eq!([&a, &b].iter().filter(|r| r.is_ok()).count(), 1, "{a:?} {b:?}");
        assert_eq!(sh(&work, &["rev-list", "--count", "HEAD"]).trim(), "2");
        daemon.stop();
    }

    #[tokio::test]
    async fn an_unavailable_text_model_leaves_editable_drafts_and_keeps_the_title() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _) = repo(root.path());
        let daemon = Daemon::start(data.path()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        write(&work, "README.md", "A change");
        let model = "opencode/big-pickle";
        let mut settings = ftll_protocol::settings::MachineSettings::default();
        settings.values.insert("models.text".into(), model.into());
        daemon.orchestrator.settings.set(settings);
        *daemon.backend.generation_error.lock().unwrap() = Some(
            r#"opencode generate.text returned HTTP 404: {"_tag":"ModelNotFoundError","message":"provider details"}"#.into(),
        );
        let Reply::GitMessage { message } = client
            .command(Command::GitMessage {
                thread: thread.id.clone(),
                action: GitAction::CommitPushPr,
            })
            .await
            .unwrap()
        else {
            panic!("expected editable drafts")
        };
        let why = "opencode/big-pickle can't write drafts. Pick a text model, or finish this one by hand.";
        assert_eq!(message.unwritten.as_deref(), Some(why));
        assert_eq!(message.commit, Some(CommitMessage::default()));
        assert_eq!(message.pr, Some(PrText::default()));
        assert_eq!(
            *daemon.backend.text_models.lock().unwrap(),
            [Some(model.into()), Some(model.into())]
        );

        *daemon.backend.generation_error.lock().unwrap() = Some(
            r#"opencode session.generate returned HTTP 404: {"_tag":"ModelNotFoundError","providerID":"gateway","modelID":"missing"}"#.into(),
        );
        let error = client
            .command(Command::ThreadRegenerateTitle {
                thread: thread.id.clone(),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Backend);
        assert_eq!(error.message, why.replace(model, "gateway/missing"));
        let kept = stored(&daemon, &thread.id).await;
        assert_eq!(kept.title, thread.title);
        assert_eq!(kept.sidebar.title_revision, thread.sidebar.title_revision);
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn messages_come_from_the_threads_model_and_are_edited_before_they_run() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        client
            .command(Command::GitBranchCreate {
                stay: false,
                thread: thread.id.clone(),
                name: "feat/x".into(),
                from: None,
            })
            .await
            .unwrap();
        write(&work, "src/login.rs", "fn login() {}\n");
        // Text model (U6): the machine's text model writes the commit and the pull request.
        let mut settings = ftll_protocol::settings::MachineSettings::default();
        settings
            .values
            .insert("models.text".into(), "scripted/fast".into());
        daemon.orchestrator.settings.set(settings);

        let drafted = client
            .command(Command::GitMessage {
                thread: thread.id.clone(),
                action: GitAction::CommitPushPr,
            })
            .await;
        let Ok(Reply::GitMessage { message }) = drafted else {
            panic!("{drafted:?}")
        };
        let mut written = message.commit.unwrap();
        assert_eq!(written.subject, "Add the scripted change");
        assert_eq!(written.body, "- one file\n- another");
        let pr = message.pr.unwrap();
        assert_eq!(pr.title, "Scripted change");
        assert!(pr.body.starts_with("## Summary"));
        assert_eq!(message.unwritten, None);
        // The model saw the change: the commit prompt carries the new file, the pull request's the
        // commit about to be made.
        let prompts = daemon.backend.generated.lock().unwrap().clone();
        assert!(prompts[0].contains("commit message") && prompts[0].contains("src/login.rs"));
        assert!(prompts[1].contains("Add the scripted change (about to be committed)"));
        assert_eq!(
            *daemon.backend.text_models.lock().unwrap(),
            [Some("scripted/fast".to_owned()), Some("scripted/fast".to_owned())]
        );
        // Drafting ran nothing.
        assert_eq!(sh(&work, &["rev-list", "--count", "HEAD"]).trim(), "1");

        // The user's edit is what's committed.
        written.subject = "Add a login form".into();
        gh.will_create(&pr_json("OPEN", "", "", ""));
        act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            Some(written),
            Some(pr),
        )
        .await
        .unwrap();
        assert_eq!(
            remote_log(&upstream, "feat/x").lines().next(),
            Some("Add a login form")
        );
        let body = sh(&work, &["log", "-1", "--format=%b"]);
        assert_eq!(body.trim(), "- one file\n- another");

        // A model answer with no message in it says so, and leaves the fields for the user.
        daemon.backend.texts.lock().unwrap().push_back("   ".into());
        write(&work, "src/more.rs", "fn more() {}\n");
        let Ok(Reply::GitMessage { message }) = client
            .command(Command::GitMessage {
                thread: thread.id.clone(),
                action: GitAction::Commit,
            })
            .await
        else {
            panic!("no message")
        };
        assert_eq!(message.commit.unwrap().subject, "");
        assert!(message.unwritten.is_some());

        // A backend that can't write text says so instead of pretending.
        daemon.backend.abilities.store(false, Ordering::SeqCst);
        let Ok(Reply::GitMessage { message }) = client
            .command(Command::GitMessage {
                thread: thread.id.clone(),
                action: GitAction::Commit,
            })
            .await
        else {
            panic!("no message")
        };
        assert_eq!(
            message.unwritten.as_deref(),
            Some(ftll_satellite::git::actions::CANT_WRITE)
        );
        daemon.stop();
    }

    /// A thread on `feat/x`, pushed, with pull request 12 linked by hand.
    async fn linked(root: &Path, data: &Path) -> (Daemon, Client, Thread, FakeGh, PathBuf) {
        let (work, _) = repo(root);
        let gh = FakeGh::new(root);
        let daemon = daemon(data, &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        gh.view(&pr_json("OPEN", PENDING, "", ""));
        let linked = client
            .command(Command::GitPrLink {
                thread: thread.id.clone(),
                pr: "#12".into(),
            })
            .await;
        assert_eq!(linked, Ok(Reply::Accepted));
        (daemon, client, thread, gh, work)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_linked_pull_request_syncs_from_open_through_failing_and_passing_to_merged() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (daemon, mut client, thread, gh, _) = linked(root.path(), data.path()).await;
        let o = &daemon.orchestrator;
        let pr = pr_of(&daemon, &thread.id).await.unwrap();
        assert_eq!(
            (pr.state, pr.checks, pr.watch),
            (PrState::Open, PrChecks::Pending, false)
        );

        gh.view(&pr_json("OPEN", FAILING, "CHANGES_REQUESTED", ""));
        assert_eq!(o.pr_sync(&thread.id, false).await, Ok(true));
        let pr = pr_of(&daemon, &thread.id).await.unwrap();
        assert_eq!(
            (pr.checks, pr.review),
            (PrChecks::Failing, PrReview::ChangesRequested)
        );

        gh.view(&pr_json("OPEN", PASSING, "APPROVED", ""));
        o.pr_sync(&thread.id, false).await.unwrap();
        let pr = pr_of(&daemon, &thread.id).await.unwrap();
        assert_eq!((pr.checks, pr.review), (PrChecks::Passing, PrReview::Approved));

        // The thread's place in recency order doesn't move for its pull request.
        let before = stored(&daemon, &thread.id).await.updated_at;
        gh.view(&pr_json("MERGED", PASSING, "APPROVED", ""));
        assert_eq!(o.pr_sync(&thread.id, false).await, Ok(false));
        let merged = stored(&daemon, &thread.id).await;
        assert_eq!(merged.pr.unwrap().state, PrState::Merged);
        assert_eq!(merged.updated_at, before);
        // Thread extras (U4): merging settles it, once: unsettled by hand, a later read of the
        // merged pull request leaves it where the user put it.
        assert_eq!(merged.sidebar.shelf, ftll_protocol::Shelf::Settled);
        client
            .command(Command::ThreadShelve {
                thread: thread.id.clone(),
                shelf: ftll_protocol::Shelf::Active,
            })
            .await
            .unwrap();
        assert_eq!(o.pr_sync(&thread.id, true).await, Ok(false));
        assert_eq!(
            stored(&daemon, &thread.id).await.sidebar.shelf,
            ftll_protocol::Shelf::Active
        );

        // Merged isn't read again by the loop, only when asked.
        let reads = o.git.prs.reads();
        o.pr_pass().await;
        assert_eq!(o.git.prs.reads(), reads);
        let refreshed = client
            .command(Command::GitPrRefresh {
                thread: thread.id.clone(),
            })
            .await;
        assert_eq!(refreshed, Ok(Reply::Accepted));
        assert_eq!(o.git.prs.reads(), reads + 1);

        // Unlinked, it stays unlinked: finding it again by its branch skips it.
        client
            .command(Command::GitPrUnlink {
                thread: thread.id.clone(),
            })
            .await
            .unwrap();
        assert_eq!(pr_of(&daemon, &thread.id).await, None);
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_watch_wakes_the_agent_once_per_new_failure_or_review() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (daemon, mut client, thread, gh, _) = linked(root.path(), data.path()).await;
        let o = &daemon.orchestrator;
        let sent = || {
            daemon
                .backend
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|t| t.starts_with("Update on pull request #12"))
                .cloned()
                .collect::<Vec<_>>()
        };
        // A review from before the watch began isn't news.
        gh.view(&pr_json(
            "OPEN",
            PENDING,
            "",
            &review("old", "ana", "From before").replace("2099", "2001"),
        ));
        client
            .command(Command::GitPrWatch {
                thread: thread.id.clone(),
                watch: true,
            })
            .await
            .unwrap();
        assert!(pr_of(&daemon, &thread.id).await.unwrap().watch);
        o.pr_pass().await;
        assert!(sent().is_empty());

        // Checks fail: one follow-up, with the failing check.
        gh.view(&pr_json("OPEN", FAILING, "", ""));
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 1);
        assert!(sent()[0].contains("- Checks failed on 0123456:\n  - test https://ci/run/1"));
        // Read again with nothing new: nothing more.
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 1);

        // A review comes in (my own comment doesn't count): one more.
        let reviews = format!(
            "{},{}",
            review("r1", "bo", "Rename it"),
            review("r2", "me", "Noted")
        );
        gh.view(&pr_json("OPEN", FAILING, "CHANGES_REQUESTED", &reviews));
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 2);
        assert!(sent()[1].contains("- 1 new comment:\n  - bo: \"Rename it\""));
        assert!(!sent()[1].contains("Noted"));

        // The check is re-run and fails again: that run is news.
        gh.view(&pr_json("OPEN", RERUN_FAILING, "CHANGES_REQUESTED", &reviews));
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 3);
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 3);

        // Watching stops on its own once merged, and says so.
        gh.view(&pr_json("MERGED", PASSING, "APPROVED", &reviews));
        sync_and_tell(&daemon, &thread.id).await;
        assert_eq!(sent().len(), 4);
        assert!(sent()[3].contains("It was merged, so FTLL stopped watching it"));
        assert!(!pr_of(&daemon, &thread.id).await.unwrap().watch);
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_follow_up_waits_for_a_busy_agent_and_survives_a_restart_without_doubling() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (daemon, mut client, thread, gh, _) = linked(root.path(), data.path()).await;
        client
            .command(Command::GitPrWatch {
                thread: thread.id.clone(),
                watch: true,
            })
            .await
            .unwrap();
        // The agent is busy: a run that doesn't end.
        let Ok(Reply::MessageSent { run, .. }) = client
            .command(Command::MessageSend {
                thread: thread.id.clone(),
                text: "hang".into(),
                attachments: Default::default(),
                delivery: Default::default(),
            })
            .await
        else {
            panic!("not sent")
        };
        gh.view(&pr_json("OPEN", FAILING, "", ""));
        daemon.orchestrator.pr_pass().await;
        let id = thread.id.clone();
        let owed = daemon
            .orchestrator
            .read(move |store| store.pr_wakes_of(&id))
            .await
            .unwrap();
        assert_eq!(owed.len(), 1);
        assert!(!owed[0].1, "held while the agent works");
        let count = || {
            daemon
                .backend
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|t| t.starts_with("Update on pull request"))
                .count()
        };
        assert_eq!(count(), 0);

        // A crash right after the follow-up went out, before it was marked sent: the first attempt's
        // request id already ran. The run is stopped first, so the agent is free.
        client
            .command(Command::RunInterrupt {
                thread: thread.id.clone(),
                run,
            })
            .await
            .unwrap();
        idle(&daemon, &thread.id).await;
        let wakes = daemon.orchestrator.read(|store| store.pr_wakes()).await.unwrap();
        let first = RequestId(format!("prwake-{}-{}", wakes[0].id, wakes[0].attempt));
        daemon
            .orchestrator
            .handle(
                first,
                Command::MessageSend {
                    thread: thread.id.clone(),
                    text: wakes[0].text.clone(),
                    attachments: Default::default(),
                    delivery: Default::default(),
                },
            )
            .await
            .unwrap();
        assert_eq!(count(), 1);
        // The satellite restarts on the same data folder and delivers what it still owes.
        daemon.stop();
        let daemon = self::daemon(data.path(), &gh.bin()).await;
        daemon.orchestrator.pr_deliver().await;
        let id = thread.id.clone();
        let owed = daemon
            .orchestrator
            .read(move |store| store.pr_wakes_of(&id))
            .await
            .unwrap();
        assert!(owed.iter().all(|(_, done)| *done));
        // The scripted backend restarted with the satellite: it heard nothing again.
        assert_eq!(
            daemon
                .backend
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|t| t.starts_with("Update on pull request"))
                .count(),
            0
        );
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reads_back_off_pause_on_the_rate_limit_and_stop_once_merged() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (daemon, _client, thread, gh, _) = linked(root.path(), data.path()).await;
        let o = &daemon.orchestrator;
        let prs = &o.git.prs;
        let hours = |d: Option<Duration>| d.map(|d| (d.as_secs_f64() / 3600.0).round() as u64);
        // Linking makes it due now; once read, it is due again in an hour, and not before.
        assert_eq!(o.pr_pass().await, 1);
        assert_eq!(hours(prs.due_in(&thread.id)), Some(1));
        assert_eq!(o.pr_pass().await, 0);

        // Failing reads start at one interval and double to the six-hour cap.
        gh.set("fail", true);
        for expected in [1, 2, 4, 6, 6] {
            prs.due_now(&thread.id);
            assert_eq!(o.pr_pass().await, 1);
            assert_eq!(hours(prs.due_in(&thread.id)), Some(expected));
        }
        gh.set("fail", false);

        // The rate limit pauses every read, then reads go on.
        gh.set("rate", true);
        prs.due_now(&thread.id);
        o.pr_pass().await;
        assert!(prs.paused());
        let views = gh.count("pr view");
        prs.due_now(&thread.id);
        assert_eq!(o.pr_pass().await, 0);
        assert_eq!(gh.count("pr view"), views, "no reads while paused");
        gh.set("rate", false);
        prs.resume();
        assert_eq!(o.pr_pass().await, 1);
        assert_eq!(
            hours(prs.due_in(&thread.id)),
            Some(1),
            "a good read ends the backoff"
        );

        // A close can still reopen for one day. Keep the first closure time
        // across quiet reads. Reopening clears that mark for the next close.
        gh.view(&pr_json("CLOSED", PASSING, "", ""));
        prs.due_now(&thread.id);
        assert_eq!(o.pr_pass().await, 1);
        assert_eq!(pr_of(&daemon, &thread.id).await.unwrap().state, PrState::Closed);
        let id = thread.id.clone();
        let cutoff = o
            .read(move |store| store.pr_mark(&id, "closed:12:"))
            .await
            .unwrap()
            .unwrap();
        assert!(
            o.read(move |store| store.threads_with_live_prs(cutoff))
                .await
                .unwrap()
                .is_empty()
        );
        gh.view(&pr_json("OPEN", PASSING, "", ""));
        prs.due_now(&thread.id);
        assert_eq!(o.pr_pass().await, 1);
        assert_eq!(pr_of(&daemon, &thread.id).await.unwrap().state, PrState::Open);

        // Merged: read once more, then never again.
        gh.view(&pr_json("MERGED", PASSING, "", ""));
        prs.due_now(&thread.id);
        assert_eq!(o.pr_pass().await, 1);
        assert_eq!(prs.due_in(&thread.id), None);
        let views = gh.count("pr view");
        assert_eq!(o.pr_pass().await, 0);
        assert_eq!(gh.count("pr view"), views);
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pull_request_on_the_threads_branch_links_when_found_unless_unlinked() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        client
            .command(Command::GitBranchCreate {
                stay: false,
                thread: thread.id.clone(),
                name: "feat/x".into(),
                from: None,
            })
            .await
            .unwrap();
        write(&work, "x.txt", "x\n");
        act(&mut client, &thread, GitAction::CommitPush, commit("X"), None)
            .await
            .unwrap();
        // Someone opened a pull request from the branch outside FTLL.
        gh.view(&pr_json("OPEN", PASSING, "", ""));
        daemon.orchestrator.pr_pass().await;
        assert_eq!(pr_of(&daemon, &thread.id).await.map(|p| p.number), Some(12));

        client
            .command(Command::GitPrUnlink {
                thread: thread.id.clone(),
            })
            .await
            .unwrap();
        daemon.orchestrator.pr_pass().await;
        assert_eq!(pr_of(&daemon, &thread.id).await, None, "unlinked stays unlinked");
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn without_gh_or_its_sign_in_pull_requests_say_why_and_nothing_is_committed() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _) = repo(root.path());
        let daemon = daemon(data.path(), &root.path().join("no-such-gh")).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        let forge = client
            .command(Command::GitForge {
                thread: thread.id.clone(),
            })
            .await;
        assert_eq!(
            forge,
            Ok(Reply::Forge {
                forge: Forge::Missing
            })
        );

        // Opening a pull request is refused before anything is committed or pushed.
        write(&work, "x.txt", "x\n");
        let refused = act(
            &mut client,
            &thread,
            GitAction::CommitPushPr,
            commit("X"),
            pr_text(),
        )
        .await
        .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Unsupported);
        assert!(refused.message.contains("GitHub CLI"));
        assert_eq!(sh(&work, &["rev-list", "--count", "HEAD"]).trim(), "1");
        // Commit and push still work without gh.
        act(&mut client, &thread, GitAction::CommitPush, commit("X"), None)
            .await
            .unwrap();
        // No gh: the loop reads nothing.
        daemon.orchestrator.pr_pass().await;
        assert_eq!(daemon.orchestrator.git.prs.reads(), 0);
        daemon.stop();

        // Installed but signed out.
        let gh = FakeGh::new(root.path());
        gh.set("authed", false);
        let data = tempfile::tempdir().unwrap();
        let daemon = self::daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = self::project(&mut client, &work).await;
        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        let forge = client
            .command(Command::GitForge {
                thread: thread.id.clone(),
            })
            .await;
        assert_eq!(
            forge,
            Ok(Reply::Forge {
                forge: Forge::SignedOut
            })
        );
        assert!(Forge::SignedOut.why().unwrap().contains("gh auth login"));
        daemon.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn work_on_a_pull_request_makes_a_worktree_thread_on_its_head() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, upstream) = repo(root.path());
        // The pull request's head: a branch on the remote, and GitHub's `refs/pull/12/head`.
        let other = root.path().join("other");
        sh(
            root.path(),
            &["clone", "-q", upstream.to_str().unwrap(), other.to_str().unwrap()],
        );
        sh(&other, &["switch", "-q", "-c", "feat/x"]);
        write(&other, "pr.txt", "from the pull request\n");
        sh(&other, &["add", "-A"]);
        sh(&other, &["commit", "-q", "-m", "PR work"]);
        sh(
            &other,
            &["push", "-q", "origin", "feat/x", "feat/x:refs/pull/12/head"],
        );
        let head = sh(&other, &["rev-parse", "HEAD"]);

        let gh = FakeGh::new(root.path());
        gh.view(&pr_json("OPEN", PASSING, "", ""));
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let resolved = client
            .command(Command::GitPrResolve {
                project: project.id.clone(),
                pr: "https://github.com/o/app/pull/12".into(),
            })
            .await;
        let Ok(Reply::PullRequest { pr: info }) = resolved else {
            panic!("{resolved:?}")
        };
        assert_eq!(
            (info.number, info.head.as_str(), info.same_repo),
            (12, "feat/x", true)
        );

        let thread = thread_in(&mut client, &project, WorkspaceChoice::PullRequest { number: 12 }).await;
        let workspace = thread.workspace.clone().expect("a worktree");
        assert!(workspace.worktree);
        assert!(
            workspace.path.contains("pr-12-scripted-change"),
            "{}",
            workspace.path
        );
        let dir = Path::new(&workspace.path);
        assert_eq!(sh(dir, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            sh(dir, &["rev-parse", "--abbrev-ref", "@{upstream}"]).trim(),
            "origin/feat/x"
        );
        assert_eq!(thread.pr.as_ref().map(|p| p.number), Some(12));
        // A push from the thread updates the pull request's branch.
        write(dir, "more.txt", "more\n");
        act(&mut client, &thread, GitAction::CommitPush, commit("More"), None)
            .await
            .unwrap();
        assert_eq!(remote_log(&upstream, "feat/x").lines().next(), Some("More"));
        daemon.stop();
    }

    // Pull requests (N3)
    /// The Pull requests screen's commands, through `gh`: a filtered search, a page with the
    /// signed-in user, a diff a patch per file, and a merge that names the reviewed head and
    /// deletes the branch on the remote only. A replayed act runs once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pull_requests_list_page_diff_and_merge_through_gh() {
        use ftll_protocol::pulls::{self, Act, Filter, Method};
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        std::fs::write(
            gh.dir.join("list.json"),
            r#"[{"number":12,"title":"Scripted change","author":{"login":"ana"},"state":"OPEN","isDraft":true,
            "headRefName":"feat/x","baseRefName":"main","updatedAt":"2026-12-01T10:00:00Z",
            "statusCheckRollup":[],"reviewDecision":"","labels":[{"name":"bug","color":"d73a4a"}],
            "additions":1,"deletions":0}]"#,
        )
        .unwrap();
        std::fs::write(
            gh.dir.join("diff.txt"),
            "diff --git a/pr.txt b/pr.txt\nnew file mode 100644\n--- /dev/null\n+++ b/pr.txt\n@@ -0,0 +1 @@\n+hi\n",
        )
        .unwrap();
        gh.view(&pr_json("OPEN", PASSING, "APPROVED", ""));
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let checkout = project(&mut client, &work).await;
        let thread = thread_in(&mut client, &checkout, WorkspaceChoice::Local).await;
        let project = checkout.id;

        let listed = client
            .command(Command::Pulls(pulls::Command::List {
                captain: None,
                project: project.clone(),
                filter: Filter::ReviewRequested,
                query: "fix -label:wip".into(),
                limit: 50,
            }))
            .await;
        let Ok(Reply::Pulls(pulls::Reply::List { rows, me })) = listed else {
            panic!("{listed:?}")
        };
        assert_eq!(me.as_deref(), Some("me"));
        assert_eq!(
            (rows[0].number, rows[0].state, rows[0].labels[0].name.as_str()),
            (12, PrState::Draft, "bug")
        );
        // The search goes whole, as one `--search=` argument, so a leading dash is never a flag.
        assert!(
            gh.calls()
                .iter()
                .any(|c| c.starts_with("pr list --state=open --limit=50")
                    && c.ends_with("--search=review-requested:@me fix -label:wip")),
            "{:?}",
            gh.calls()
        );

        let viewed = client
            .command(Command::Pulls(pulls::Command::View {
                project: project.clone(),
                number: 12,
            }))
            .await;
        let Ok(Reply::Pulls(pulls::Reply::View { view })) = viewed else {
            panic!("{viewed:?}")
        };
        assert_eq!(
            (view.me.as_deref(), view.head_oid.as_str()),
            (Some("me"), "0123456789")
        );

        let stack = view.stack.unwrap();
        assert_eq!(stack.layers[0].state, PrState::Merged);
        assert_eq!(stack.layers[1].number, 12);
        assert_eq!(stack.layers[1].title.as_deref(), Some("Ship it"));
        assert_eq!(stack.layers[1].base.as_deref(), Some("base"));
        assert_eq!(view.inline[0].line, Some(1));
        let comment = |head: &str| {
            Command::Pulls(pulls::Command::Act {
                project: project.clone(),
                number: 12,
                act: Act::LineComment {
                    head: head.into(),
                    path: "pr.txt".into(),
                    side: pulls::Side::Right,
                    line: 1,
                    start: None,
                    body: "@notes".into(),
                },
            })
        };
        assert_eq!(
            client.command(comment("abcdef0123")).await.unwrap_err().code,
            ErrorCode::Conflict
        );
        for _ in 0..2 {
            assert_eq!(
                client
                    .command_with(
                        RequestId("inline-12".into()),
                        comment(&view.head_oid),
                        Default::default()
                    )
                    .await,
                Ok(Reply::Accepted)
            );
        }
        assert_eq!(gh.count("api --method=POST"), 1);
        assert!(
            gh.calls()
                .iter()
                .any(|c| c.contains("--field=line=1 --raw-field=body=@notes"))
        );
        let posted = client
            .command(Command::Pulls(pulls::Command::Act {
                project: project.clone(),
                number: 12,
                act: Act::LineReply {
                    parent: 20,
                    body: "@file".into(),
                },
            }))
            .await;
        assert_eq!(posted, Ok(Reply::Accepted));
        assert_eq!(
            gh.count(
                "api --method=POST repos/{owner}/{repo}/pulls/12/comments/20/replies --raw-field=body=@file"
            ),
            1
        );
        let patch = |head: &str| {
            Command::Pulls(pulls::Command::Diff {
                project: project.clone(),
                number: 12,
                head: Some(head.into()),
            })
        };
        assert_eq!(
            client.command(patch("abcdef0123")).await.unwrap_err().code,
            ErrorCode::Conflict
        );
        let diffed = client.command(patch(&view.head_oid)).await;
        let Ok(Reply::Pulls(pulls::Reply::Diff { files, cut })) = diffed else {
            panic!("{diffed:?}")
        };
        assert!(!cut);
        assert_eq!(files[0].path, "pr.txt");
        assert!(files[0].patch.as_deref().is_some_and(|p| p.contains("+hi")));

        daemon.backend.texts.lock().unwrap().push_back(r#"[{"file":42,"title":"Invented","note":"Skip this"},{"file":1,"title":"Greeting","note":"Does hi need punctuation?"}]"#.into());
        let guide = Command::Pulls(pulls::Command::Guide {
            project: project.clone(),
            number: 12,
            head: view.head_oid.clone(),
            thread: thread.id,
        });
        for _ in 0..2 {
            let written = client
                .command_with(RequestId("guide-12".into()), guide.clone(), Default::default())
                .await;
            assert!(
                matches!(written,Ok(Reply::Pulls(pulls::Reply::Guide {stops,..})) if stops.len()==1 && stops[0].path=="pr.txt")
            );
        }
        assert_eq!(
            *daemon.backend.text_models.lock().unwrap(),
            [Some("scripted/fast".to_owned())]
        );
        assert!(daemon.backend.generated.lock().unwrap()[0].contains("+hi"));

        let merge = Command::Pulls(pulls::Command::Act {
            project: project.clone(),
            number: 12,
            act: Act::Merge {
                method: Method::Squash,
                head: "0123456789".into(),
                delete_branch: true,
            },
        });
        let id = RequestId("merge-12".into());
        for _ in 0..2 {
            let merged = client
                .command_with(id.clone(), merge.clone(), Default::default())
                .await;
            assert_eq!(merged, Ok(Reply::Accepted));
        }
        assert_eq!(gh.count("pr merge 12 --squash --match-head-commit=0123456789"), 1);
        assert_eq!(
            gh.count("api --method=DELETE repos/{owner}/{repo}/git/refs/heads/feat/x"),
            1
        );
        // An act that can't be right is refused before gh runs.
        let refused = client
            .command(Command::Pulls(pulls::Command::Act {
                project,
                number: 12,
                act: Act::Labels {
                    add: vec!["--repo=evil/x".into()],
                    remove: vec![],
                },
            }))
            .await;
        assert_eq!(refused.map_err(|e| e.code), Err(ErrorCode::BadRequest));
        assert_eq!(gh.count("pr edit"), 0);
        daemon.stop();
    }

    // Pull requests (N3)
    // Cleanup (N3)
    /// The cleanup rule removes an archived thread's worktree only once it's old enough and has
    /// nothing to lose: a clean, pushed one goes (its branch stays); a dirty one and one with an
    /// unpushed commit stay. Looking at the cleaned-up thread says so without bringing it back;
    /// unarchiving it makes the worktree again on its branch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cleanup_removes_only_safe_archived_worktrees_and_unarchiving_brings_them_back() {
        use ftll_protocol::settings::MachineSettings;
        use ftll_protocol::sidebar::Shelf;
        use ftll_satellite::git::cleanup::SETTING;
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut settings = MachineSettings::default();
        settings.values.insert(SETTING.into(), 7.into());
        daemon.orchestrator.settings.set(settings);
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let new = || WorkspaceChoice::NewWorktree { base: None };
        let pushed = thread_in(&mut client, &project, new()).await;
        let dirty = thread_in(&mut client, &project, new()).await;
        let unpushed = thread_in(&mut client, &project, new()).await;
        let dir = |t: &Thread| PathBuf::from(&t.workspace.as_ref().unwrap().path);
        write(&dir(&pushed), "done.txt", "done\n");
        act(&mut client, &pushed, GitAction::CommitPush, commit("Done"), None)
            .await
            .unwrap();
        write(&dir(&dirty), "wip.txt", "not yet\n");
        write(&dir(&unpushed), "local.txt", "mine\n");
        sh(&dir(&unpushed), &["add", "-A"]);
        sh(&dir(&unpushed), &["commit", "-q", "-m", "local only"]);
        for t in [&pushed, &dirty, &unpushed] {
            let placed = client
                .command(Command::ThreadShelve {
                    thread: t.id.clone(),
                    shelf: Shelf::Archived,
                })
                .await;
            assert!(placed.is_ok(), "{placed:?}");
        }
        let now = ftll_satellite::store::now();
        assert!(
            daemon
                .orchestrator
                .cleanup_pass(now + 24 * 3_600_000)
                .await
                .is_empty(),
            "too soon"
        );
        let parked = daemon.orchestrator.cleanup_pass(now + 8 * 24 * 3_600_000).await;
        assert_eq!(parked, std::slice::from_ref(&pushed.id));
        assert!(!dir(&pushed).exists());
        assert!(dir(&dirty).exists() && dir(&unpushed).exists());
        let branch = stored(&daemon, &pushed.id)
            .await
            .workspace
            .unwrap()
            .parked
            .expect("parked with its branch");
        assert!(
            !sh(&work, &["branch", "--list", &branch]).trim().is_empty(),
            "the branch stays"
        );

        // Looking at it says what happened and leaves it cleaned up.
        let diff = client
            .command(Command::GitDiff {
                thread: pushed.id.clone(),
                diff: ftll_protocol::git::DiffKind::Uncommitted,
            })
            .await;
        assert!(
            matches!(&diff, Err(e) if e.code == ErrorCode::NotFound && e.message.contains("cleaned up")),
            "{diff:?}"
        );
        assert!(!dir(&pushed).exists());

        // Unarchiving it makes the worktree again, on its branch.
        let back = client
            .command(Command::ThreadShelve {
                thread: pushed.id.clone(),
                shelf: Shelf::Active,
            })
            .await;
        assert!(back.is_ok(), "{back:?}");
        assert_eq!(
            sh(&dir(&pushed), &["symbolic-ref", "--short", "HEAD"]).trim(),
            branch
        );
        assert!(dir(&pushed).join("done.txt").exists());
        assert!(
            stored(&daemon, &pushed.id)
                .await
                .workspace
                .unwrap()
                .parked
                .is_none()
        );
        daemon.stop();
    }

    // Cleanup (N3)
    /// A satellite stopped between recording a thread parked and removing its worktree (the test
    /// seam), then restarted: the next pass finishes the removal; had the worktree become unsafe
    /// to remove, the mark goes instead. Two commands giving the thread work at once bring it
    /// back once, both succeeding.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cleanup_stopped_between_parking_and_removing_settles_after_a_restart() {
        use ftll_protocol::settings::MachineSettings;
        use ftll_protocol::sidebar::Shelf;
        use ftll_satellite::git::cleanup::SETTING;
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        let rule = |daemon: &Daemon| {
            let mut settings = MachineSettings::default();
            settings.values.insert(SETTING.into(), 7.into());
            daemon.orchestrator.settings.set(settings);
        };
        let daemon = self::daemon(data.path(), &gh.bin()).await;
        rule(&daemon);
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let new = || WorkspaceChoice::NewWorktree { base: None };
        let finished = thread_in(&mut client, &project, new()).await;
        let kept = thread_in(&mut client, &project, new()).await;
        let dir = |t: &Thread| PathBuf::from(&t.workspace.as_ref().unwrap().path);
        for t in [&finished, &kept] {
            write(&dir(t), "done.txt", "done\n");
            act(&mut client, t, GitAction::CommitPush, commit("Done"), None)
                .await
                .unwrap();
            client
                .command(Command::ThreadShelve {
                    thread: t.id.clone(),
                    shelf: Shelf::Archived,
                })
                .await
                .unwrap();
        }
        let later = ftll_satellite::store::now() + 8 * 24 * 3_600_000;
        daemon
            .orchestrator
            .git
            .halt_after_park
            .store(true, Ordering::SeqCst);
        assert!(daemon.orchestrator.cleanup_pass(later).await.is_empty());
        for t in [&finished, &kept] {
            assert!(dir(t).exists(), "stopped before the removal");
            let parked = stored(&daemon, &t.id).await.workspace.unwrap().parked;
            assert!(parked.is_some(), "recorded parked first");
        }
        daemon.stop();

        // Restarted. Meanwhile someone left work in one of them: that one must not go.
        write(&dir(&kept), "new.txt", "unsaved\n");
        let daemon = self::daemon(data.path(), &gh.bin()).await;
        rule(&daemon);
        let mut client = Client::connect(daemon.addr).await;
        let done = daemon.orchestrator.cleanup_pass(later).await;
        assert_eq!(done, std::slice::from_ref(&finished.id));
        assert!(!dir(&finished).exists(), "the removal finished");
        assert!(
            stored(&daemon, &finished.id)
                .await
                .workspace
                .unwrap()
                .parked
                .is_some()
        );
        assert!(dir(&kept).exists() && dir(&kept).join("new.txt").exists());
        assert!(
            stored(&daemon, &kept.id)
                .await
                .workspace
                .unwrap()
                .parked
                .is_none(),
            "the mark went with the worktree kept"
        );

        // Work for it twice at once: it comes back once, and both go through.
        let (a, b) = (finished.id.clone(), finished.id.clone());
        let mut other = Client::connect(daemon.addr).await;
        let (one, two) = tokio::join!(
            client.command(Command::ThreadShelve {
                thread: a,
                shelf: Shelf::Active,
            }),
            other.command(Command::ThreadShelve {
                thread: b,
                shelf: Shelf::Pinned,
            }),
        );
        assert!(one.is_ok() && two.is_ok(), "{one:?} {two:?}");
        assert!(dir(&finished).join("done.txt").exists());
        assert!(
            stored(&daemon, &finished.id)
                .await
                .workspace
                .unwrap()
                .parked
                .is_none()
        );
        let listed = sh(&work, &["worktree", "list", "--porcelain"]);
        let path = dir(&finished);
        let path = path.to_str().unwrap();
        assert_eq!(
            listed
                .lines()
                .filter(|l| *l == format!("worktree {path}"))
                .count(),
            1,
            "{listed}"
        );
        daemon.stop();
    }

    // Issues (N3)
    /// Issues through `gh`: an assigned filter and a search as single arguments, a close with its
    /// reason, and linking one to a thread: the link reads the issue (an unknown one is refused,
    /// nothing recorded), lands in the shell, and is replaced and unlinked like a pull request's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn issues_list_act_and_link_to_a_thread_through_gh() {
        use ftll_protocol::issues::{self, Act, Filter, Reason};
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (work, _upstream) = repo(root.path());
        let gh = FakeGh::new(root.path());
        std::fs::write(
            gh.dir.join("issues.json"),
            r#"[{"number":4,"title":"Crash on start","author":{"login":"ana"},"state":"OPEN","labels":[],"assignees":[{"login":"me"}]}]"#,
        )
        .unwrap();
        let daemon = daemon(data.path(), &gh.bin()).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, &work).await;
        let listed = client
            .command(Command::Issues(issues::Command::List {
                project: project.id.clone(),
                filter: Filter::Assigned,
                query: "-label:wip crash".into(),
                limit: 20,
            }))
            .await;
        let Ok(Reply::Issues(issues::Reply::List { rows, .. })) = listed else {
            panic!("{listed:?}")
        };
        assert_eq!(
            (rows[0].number, rows[0].assignees.as_slice()),
            (4, ["me".to_owned()].as_slice())
        );
        assert!(
            gh.calls()
                .iter()
                .any(|c| c.contains("--assignee=@me") && c.ends_with("--search=-label:wip crash")),
            "{:?}",
            gh.calls()
        );
        let closed = client
            .command(Command::Issues(issues::Command::Act {
                project: project.id.clone(),
                number: 4,
                act: Act::Close {
                    reason: Reason::NotPlanned,
                },
            }))
            .await;
        assert_eq!(closed, Ok(Reply::Accepted));
        assert_eq!(gh.count("issue close 4 --reason=not planned"), 1);

        let thread = thread_in(&mut client, &project, WorkspaceChoice::Local).await;
        let link = |number| {
            Command::Issues(issues::Command::Link {
                thread: thread.id.clone(),
                number,
            })
        };
        // No such issue: refused, and nothing linked.
        let refused = client.command(link(Some(4))).await;
        assert_eq!(refused.map_err(|e| e.code), Err(ErrorCode::Conflict));
        std::fs::write(
            gh.dir.join("issue.json"),
            r#"{"number":4,"title":"Crash on start","state":"OPEN","url":"https://github.com/o/app/issues/4","body":"Steps","comments":[]}"#,
        )
        .unwrap();
        assert_eq!(client.command(link(Some(4))).await, Ok(Reply::Accepted));
        let linked = stored(&daemon, &thread.id).await.issue.expect("linked");
        assert_eq!((linked.number, linked.title.as_str()), (4, "Crash on start"));
        assert_eq!(client.command(link(None)).await, Ok(Reply::Accepted));
        assert!(stored(&daemon, &thread.id).await.issue.is_none());
        daemon.stop();
    }

    /// The Pull requests screen's reads against GitHub itself, through the real `gh` signed in
    /// on this machine: the merged pull requests of the clone at `FTLL_GH_READ_REPO`, the newest
    /// one's page and its diff. Read-only: it never sends `pr.act`. Run it by hand with
    /// `FTLL_GH_READ_REPO=<a clone> cargo test -p ftll-satellite --test it
    /// git::actions::real_gh_reads_pull_requests_read_only -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "talks to GitHub; set FTLL_GH_READ_REPO to a clone (read-only)"]
    async fn real_gh_reads_pull_requests_read_only() {
        use ftll_protocol::pulls::{self, Filter};
        let Some(clone) = std::env::var_os("FTLL_GH_READ_REPO") else {
            panic!("set FTLL_GH_READ_REPO");
        };
        let data = tempfile::tempdir().unwrap();
        let daemon = daemon(data.path(), Path::new("gh")).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, Path::new(&clone)).await.id;
        let listed = client
            .command(Command::Pulls(pulls::Command::List {
                captain: None,
                project: project.clone(),
                filter: Filter::Closed,
                query: "is:merged".into(),
                limit: 5,
            }))
            .await;
        let Ok(Reply::Pulls(pulls::Reply::List { rows, me })) = listed else {
            panic!("{listed:?}")
        };
        println!("pr.list closed is:merged, signed in as {me:?}:");
        for r in &rows {
            println!(
                "  #{} {:?} {:?} by {:?}, {} into {}, +{} -{}, checks {:?}, labels {:?}",
                r.number,
                r.title,
                r.state,
                r.author,
                r.head,
                r.base,
                r.additions,
                r.deletions,
                r.checks,
                r.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>()
            );
        }
        let number = rows.first().expect("a merged pull request").number;
        assert!(rows.iter().all(|r| r.state == PrState::Merged));
        let viewed = client
            .command(Command::Pulls(pulls::Command::View {
                project: project.clone(),
                number,
            }))
            .await;
        let Ok(Reply::Pulls(pulls::Reply::View { view })) = viewed else {
            panic!("{viewed:?}")
        };
        println!(
            "pr.view #{number}: {:?} at {}, mergeable {:?}, {} checks, {} remarks, {} files, review {:?}, \
             body {} chars, me {:?}",
            view.row.title,
            view.head_oid,
            view.mergeable,
            view.checks.len(),
            view.remarks.len(),
            view.files.len(),
            view.row.review,
            view.body.len(),
            view.me
        );
        for f in view.files.iter().take(5) {
            println!("  {:?} {} +{} -{}", f.change, f.path, f.additions, f.deletions);
        }
        assert_eq!(view.row.number, number);
        assert!(!view.head_oid.is_empty());
        println!(
            "stack {:?}, {} line comments, notes {:?}",
            view.stack,
            view.inline.len(),
            view.notes
        );
        assert!(view.notes.is_empty(), "{:?}", view.notes);
        let diffed = client
            .command(Command::Pulls(pulls::Command::Diff {
                project,
                number,
                head: Some(view.head_oid.clone()),
            }))
            .await;
        let Ok(Reply::Pulls(pulls::Reply::Diff { files, cut })) = diffed else {
            panic!("{diffed:?}")
        };
        let inline = files.iter().filter(|f| f.patch.is_some()).count();
        println!(
            "pr.diff #{number}: {} files, {inline} with their patch inline, cut {cut}",
            files.len()
        );
        assert!(!files.is_empty());
        daemon.stop();
    }

    /// Against GitHub itself, through the real `gh` signed in on this machine. Run it by hand with
    /// `FTLL_GH_TEST_REPO` set to a clone of a throwaway repository of your own (never a real
    /// project): it reads that repository's pull request 1, read-only.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "talks to GitHub; set FTLL_GH_TEST_REPO to a clone of a throwaway repository"]
    async fn real_gh_reads_a_pull_request_of_a_throwaway_repository() {
        let Some(clone) = std::env::var_os("FTLL_GH_TEST_REPO") else {
            panic!("set FTLL_GH_TEST_REPO");
        };
        let data = tempfile::tempdir().unwrap();
        let daemon = daemon(data.path(), Path::new("gh")).await;
        let mut client = Client::connect(daemon.addr).await;
        let project = project(&mut client, Path::new(&clone)).await;
        let forge = daemon.orchestrator.git.forge().status().await;
        assert!(forge.ready(), "{forge:?}");
        let resolved = client
            .command(Command::GitPrResolve {
                project: project.id.clone(),
                pr: "1".into(),
            })
            .await;
        assert!(matches!(resolved, Ok(Reply::PullRequest { .. })), "{resolved:?}");
        daemon.stop();
    }
}

#[tokio::test]
async fn grouped_worktrees_share_a_root_and_keep_each_repository_in_status_and_diffs() {
    let data = tempfile::tempdir().unwrap();
    let (shop, _) = repo(&data.path().join("shop"));
    let (stock, _) = repo(&data.path().join("stock"));
    let daemon = daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let owner = project(&mut client, &shop).await;
    let other = project(&mut client, &stock).await;
    let layout = |id: &str| WorkspaceChoice::Repositories {
        members: vec![
            ftll_protocol::git::Repository {
                project: owner.id.clone(),
                folder: "apps/shop".into(),
            },
            ftll_protocol::git::Repository {
                project: id.into(),
                folder: "apps/stock".into(),
            },
        ],
    };
    assert!(
        client
            .command(Command::ThreadCreate {
                project: owner.id.clone(),
                title: None,
                model: None,
                workspace: layout("missing")
            })
            .await
            .is_err()
    );
    assert_eq!(
        sh(&shop, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    let thread = thread_in(&mut client, &owner, None, layout(other.id.as_str())).await;
    let list = |project| Command::GitWorktrees {
        machine: None,
        thread: Some(thread.id.clone()),
        project,
    };
    assert_eq!(
        client.command(list(other.id.clone())).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    let Ok(Reply::Worktrees { worktrees }) = client.command(list(owner.id.clone())).await else {
        panic!("missing worktrees");
    };
    assert_eq!(worktrees.len(), 1, "the group's private worktree stays hidden");
    assert!(worktrees[0].main);
    let ws = thread.workspace.as_ref().unwrap();
    assert_eq!(ws.repositories.len(), 2);
    let root = Path::new(&ws.path);
    daemon.orchestrator.settings.set(Default::default());
    watch(&mut client, &thread).await;
    let clean = status_where(&mut client, |s| {
        s.repo && s.workspace == ws.path && s.changed() == 0
    })
    .await;
    assert_eq!(clean.checkouts.len(), ws.repositories.len());
    for (checkout, member) in clean.checkouts.iter().zip(&ws.repositories) {
        let dir = root.join(&member.folder);
        assert_eq!(checkout.folder, member.folder);
        assert!(checkout.repo);
        assert_eq!(checkout.changed, 0);
        assert_eq!(
            checkout.branch.as_deref(),
            Some(sh(&dir, &["branch", "--show-current"]).trim())
        );
        assert_eq!(
            checkout.head.as_deref(),
            Some(&sh(&dir, &["rev-parse", "HEAD"])[..7])
        );
    }
    let wait = async |n: i64| {
        tokio::time::timeout(WAIT, async {
            loop {
                let count = daemon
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
                if count >= n {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    };
    wait(1).await;
    let Ok(Reply::MessageSent { run, .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await
    else {
        panic!("start a turn")
    };
    for member in &ws.repositories {
        write(&root.join(&member.folder), "README.md", "edited\n");
    }
    client
        .command(Command::GitRefresh {
            thread: thread.id.clone(),
        })
        .await
        .unwrap();
    let dirty = status_where(&mut client, |s| s.unstaged == 2).await;
    assert_eq!(
        dirty.checkouts.iter().map(|c| c.changed).collect::<Vec<_>>(),
        [1, 1]
    );
    let edits = diff(&mut client, &thread, DiffKind::Uncommitted).await;
    assert_eq!(
        edits.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["apps/shop/README.md", "apps/stock/README.md"]
    );
    client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run: run.clone(),
        })
        .await
        .unwrap();
    wait(2).await;
    assert_eq!(
        diff(&mut client, &thread, DiffKind::Turn { run: run.clone() })
            .await
            .files
            .len(),
        2
    );
    use ftll_protocol::repo;
    let plan = || {
        Command::Repo(repo::Command::GitRestorePlan {
            thread: thread.id.clone(),
            run: run.clone(),
        })
    };
    let restore = |expect| {
        Command::Repo(repo::Command::GitRestore {
            paths: None,
            thread: thread.id.clone(),
            run: run.clone(),
            expect,
        })
    };
    let Reply::Repo(repo::Reply::RestorePlan { plan: first }) = client.command(plan()).await.unwrap() else {
        panic!("plan")
    };
    assert_eq!(first.files.len(), 2);
    let shop_dir = root.join("apps/shop");
    let stock_dir = root.join("apps/stock");
    write(&stock_dir, "README.md", "mine\n");
    assert_eq!(
        client.command(restore(first.now)).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let read = |dir: &Path| std::fs::read_to_string(dir.join("README.md")).unwrap();
    assert_eq!(read(&shop_dir), "edited\n");
    sh(&shop_dir, &["add", "README.md"]);
    write(&stock, ".git/info/exclude", "cache\n");
    write(&stock_dir, "cache", "ignored");
    let Reply::Repo(repo::Reply::RestorePlan { plan: next }) = client.command(plan()).await.unwrap() else {
        panic!("updated plan")
    };
    assert_eq!(next.yours, 1);
    assert_eq!(next.files[0].path, "apps/stock/README.md");
    use std::sync::atomic::Ordering;
    let key = RequestId("interrupted-exchange".into());
    daemon
        .orchestrator
        .git
        .halt_after_exchange
        .store(true, Ordering::SeqCst);
    let cmd = restore(next.now);
    let err = client
        .request_as(key.clone(), Request::Command(cmd.clone()))
        .await
        .unwrap_err();
    assert_eq!(err.message, "Interrupted after exchange");
    assert_eq!(
        (read(&shop_dir), read(&stock_dir)),
        ("# app\n".into(), "# app\n".into())
    );
    daemon.stop();
    let daemon = self::daemon(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Reply::Repo(repo::Reply::Restored { restored }) =
        client.request_as(key, Request::Command(cmd)).await.unwrap()
    else {
        panic!("restore")
    };
    assert_eq!(restored.files, 2);
    assert_eq!(
        (read(&shop_dir), read(&stock_dir)),
        ("# app\n".into(), "# app\n".into())
    );
    assert_eq!(sh(&shop_dir, &["show", ":README.md"]), "edited\n");
    assert_eq!(
        std::fs::read_to_string(stock_dir.join("cache")).unwrap(),
        "ignored"
    );
    client
        .command(Command::Repo(repo::Command::GitRestoreUndo {
            thread: thread.id.clone(),
            kept: restored.kept,
        }))
        .await
        .unwrap();
    assert_eq!(
        (read(&shop_dir), read(&stock_dir)),
        ("edited\n".into(), "mine\n".into())
    );
    use ftll_protocol::sidebar::Shelf;
    let mut settings = ftll_protocol::settings::MachineSettings::default();
    settings
        .values
        .insert(ftll_satellite::git::cleanup::SETTING.into(), 1.into());
    daemon.orchestrator.settings.set(settings);
    let place = |shelf| Command::ThreadShelve {
        thread: thread.id.clone(),
        shelf,
    };
    client.command(place(Shelf::Archived)).await.unwrap();
    let later = ftll_satellite::store::now() + 2 * 24 * 3_600_000;
    let cleanup = || daemon.orchestrator.cleanup_pass(later);
    sh(&shop_dir, &["reset", "--hard", "HEAD"]);
    assert!(cleanup().await.is_empty());
    assert!(shop_dir.exists() && stock_dir.exists());
    sh(&stock_dir, &["reset", "--hard", "HEAD"]);
    std::fs::remove_file(stock_dir.join("cache")).unwrap();
    write(root, "outside.md", "outside");
    assert!(cleanup().await.is_empty());
    std::fs::remove_file(root.join("outside.md")).unwrap();
    let branch = sh(&stock_dir, &["branch", "--show-current"]).trim().to_owned();
    daemon
        .orchestrator
        .git
        .halt_after_park
        .store(true, Ordering::SeqCst);
    assert!(cleanup().await.is_empty());
    assert!(shop_dir.exists() && stock_dir.exists());
    daemon
        .orchestrator
        .git
        .halt_after_park
        .store(false, Ordering::SeqCst);
    assert_eq!(cleanup().await, std::slice::from_ref(&thread.id));
    assert!(!root.exists());
    sh(&stock, &["branch", "-m", &branch, "temporarily-missing"]);
    assert!(client.command(place(Shelf::Active)).await.is_err());
    assert!(!root.exists(), "a missing branch must not reopen half the layout");
    sh(&stock, &["branch", "-m", "temporarily-missing", &branch]);
    client.command(place(Shelf::Active)).await.unwrap();
    for member in [&shop_dir, &stock_dir] {
        assert_eq!(read(member), "# app\n");
        assert!(sh(member, &["status", "--porcelain"]).is_empty());
    }
    for dir in [&shop, &stock] {
        assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "# app\n");
    }
}
