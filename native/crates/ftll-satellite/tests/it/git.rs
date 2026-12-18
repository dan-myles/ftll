use std::path::{Path, PathBuf};

use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::{Command, ErrorCode, Project, Reply, Thread};
use ftll_satellite::git::Config;
use ftll_testkit::{Client, Daemon};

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

// Git actions
mod actions {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use ftll_protocol::git::{CommitMessage, GitAction, WorkspaceChoice};
    use ftll_protocol::{Command, Project, Reply, Thread};
    use ftll_satellite::git::Config;
    use ftll_satellite::git::forge::Gh;
    use ftll_satellite::git::pr::Timing;
    use ftll_testkit::{Client, Daemon};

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
    }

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

    fn commit(subject: &str) -> Option<CommitMessage> {
        Some(CommitMessage {
            subject: subject.into(),
            body: String::new(),
        })
    }

    fn remote_log(upstream: &Path, branch: &str) -> String {
        sh(upstream, &["log", "--format=%s", branch])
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
}
