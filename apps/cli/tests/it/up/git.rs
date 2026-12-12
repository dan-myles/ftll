//! One disposable checkout, one real satellite and the gateway. Only the forge is simulated.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command as Process;

use ftll_protocol::git::{GitAction, PrChecks, WorkspaceChoice};
use ftll_protocol::{Command, ErrorCode, Event, Reply, StreamItem, TurnItemBody};

use super::{WAIT, gateway_thread_with};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Process::new("git")
        .current_dir(dir)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

// Create the forge ref from the branch the satellite actually pushed. Reject unexpected writes.
const GH: &str = r#"#!/bin/sh
set -eu
d=$(dirname "$0")
url=https://github.com/fixture/app/pull/12
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "repo view") echo https://github.com/fixture/app ;;
    "pr create")
        test "$3 $4 $5 $6" = "--head feat/guide --base main"
        test -n "$8"
        git --git-dir="$d/origin.git" update-ref refs/pull/12/head refs/heads/feat/guide
        echo "$8" >> "$d/created"
        echo "$url" ;;
    "pr view")
        if ! test -f "$d/created"; then echo 'no pull requests found' >&2; exit 1; fi
        case "$3" in feat/guide|12|"$url") ;; *) echo 'no pull requests found' >&2; exit 1 ;; esac
        head=$(git --git-dir="$d/origin.git" rev-parse refs/pull/12/head)
        check=SUCCESS
        if test -f "$d/failing"; then check=FAILURE; fi
        echo "{\"number\":12,\"url\":\"$url\",\"state\":\"OPEN\",\"title\":\"Guide\",\"headRefName\":\"feat/guide\",\"baseRefName\":\"main\",\"headRefOid\":\"$head\",\"isCrossRepository\":false,\"isDraft\":false,\"statusCheckRollup\":[{\"name\":\"guide-check\",\"status\":\"COMPLETED\",\"conclusion\":\"$check\"}]}" ;;
    *) exit 1 ;;
esac
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and the e2e gateway"]
async fn branches_and_a_watched_pull_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo = root.join("app");
    let remote = root.join("origin.git");
    let readme = repo.join("README.md");
    git(&root, &["init", "-q", "-b", "main", "app"]);
    git(&root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    fs::write(&readme, "# Guide\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-qm", "Start guide"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&repo, &["push", "-qu", "origin", "main"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    let gh = root.join("gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let (up, mut app, thread) = gateway_thread_with(&root.join("data"), &repo, |cmd| {
        let path = std::env::join_paths(
            std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("FTLL_GH", &gh)
            .env("PATH", path)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .await;
    let id = thread.id;
    let switch = || Command::GitSwitch {
        thread: id.clone(),
        branch: "main".into(),
    };
    app.command(Command::GitBranchCreate {
        thread: id.clone(),
        name: "feat/guide".into(),
        from: Some("main".into()),
    })
    .await
    .unwrap();
    let Reply::GitRefs { refs, truncated } = app
        .command(Command::GitRefs {
            thread: id.clone(),
            query: None,
            limit: 10,
        })
        .await
        .unwrap()
    else {
        panic!("branch list")
    };
    assert!(!truncated && refs.iter().any(|r| r.name == "main" && !r.current));
    assert!(refs.iter().any(|r| r.name == "feat/guide" && r.current));
    fs::write(&readme, "# Guide\n\nRun cargo test before submitting a change.\n").unwrap();
    assert_eq!(app.command(switch()).await.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(git(&repo, &["branch", "--show-current"]), "feat/guide");
    assert!(fs::read_to_string(&readme).unwrap().contains("cargo test"));
    println!("Listed both branches. A dirty switch preserved the branch and edit.");

    let action = GitAction::CommitPushPr;
    let Reply::GitMessage { message } = app
        .command(Command::GitMessage {
            thread: id.clone(),
            action,
        })
        .await
        .unwrap()
    else {
        panic!("gateway draft")
    };
    assert!(message.unwritten.is_none(), "gateway did not draft both messages");
    let subject = message.commit.as_ref().unwrap().subject.clone();
    let title = message.pr.as_ref().unwrap().title.clone();
    assert!(!subject.is_empty() && !title.is_empty());
    let Reply::GitActionDone { done } = app
        .command(Command::GitAction {
            thread: id.clone(),
            action,
            commit: message.commit,
            pr: message.pr,
            approved_hooks: None,
        })
        .await
        .unwrap()
    else {
        panic!("commit, push and PR")
    };
    assert_eq!(done.pushed.as_deref(), Some("origin/feat/guide"));
    let pr = done.pr.unwrap();
    assert_eq!((pr.number, pr.checks), (12, PrChecks::Passing));
    assert_eq!(fs::read_to_string(root.join("created")).unwrap().trim(), title);
    let head = git(&remote, &["rev-parse", "refs/heads/feat/guide"]);
    assert_eq!(head, git(&repo, &["rev-parse", "HEAD"]));
    assert_eq!(git(&remote, &["log", "-1", "--format=%s", "feat/guide"]), subject);
    app.command(switch()).await.unwrap();
    assert_eq!(git(&repo, &["branch", "--show-current"]), "main");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "# Guide\n");
    let Reply::Thread { thread: review } = app
        .command(Command::ThreadCreate {
            project: thread.project,
            title: Some("Review guide".into()),
            model: thread.model,
            workspace: WorkspaceChoice::PullRequest { number: 12 },
        })
        .await
        .unwrap()
    else {
        panic!("PR checkout")
    };
    let work = review.workspace.unwrap();
    assert!(work.worktree);
    assert_eq!(review.pr.unwrap().number, 12);
    assert_eq!(git(Path::new(&work.path), &["rev-parse", "HEAD"]), head);
    println!(
        "Gateway drafted both messages. Switched to main and checked out the pushed PR head in its own worktree."
    );

    // The status is supplied by the stand-in, but the watch must reach the real thread.
    crate::e2e_composer::snapshot(&mut app, &review.id).await;
    app.command(Command::GitPrWatch {
        thread: review.id.clone(),
        watch: true,
    })
    .await
    .unwrap();
    fs::write(root.join("failing"), "").unwrap();
    app.command(Command::GitPrRefresh {
        thread: review.id.clone(),
    })
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        let (mut failed, mut woke) = (false, false);
        while !failed || !woke {
            let StreamItem::Event(record) = app.next_item().await else {
                continue;
            };
            match record.event {
                Event::ThreadPrUpdated { thread, pr } if thread == review.id => {
                    failed |= pr.watch && pr.number == 12 && pr.checks == PrChecks::Failing;
                }
                Event::ItemUpserted { item } if item.thread == review.id => {
                    if let TurnItemBody::UserMessage { text, .. } = item.body {
                        woke |= text.contains("pull request #12") && text.contains("guide-check");
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .expect("watched failure and its follow-up");
    println!("Check failure reached the watched PR and woke its agent.");
    up.stop();
}
