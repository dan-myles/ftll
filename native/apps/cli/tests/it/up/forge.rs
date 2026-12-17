//! Check the desktop Issues and Pull requests tabs through a real commander and satellite.
//! The only forge is a read-only gh stand-in. Neither the test nor Git needs a remote.

use super::{Up, WAIT, git::git, home_online, local_auth};
use crate::e2e_composer::{run_desktop, snapshot};
use ftll_protocol::{Command, Event, Reply, Request, StreamItem, Thread, captain};
use ftll_testkit::Client;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

const GH: &str = r#"#!/bin/sh
set -eu
issue='{"number":42,"title":"Check the first launch","state":"OPEN","url":"https://github.com/fixture/app/issues/42","body":"Start with an empty folder."}'
linked='{"number":12,"title":"First launch","state":"OPEN","headRefName":"start","baseRefName":"main","url":"https://github.com/fixture/app/pull/12","reviewRequests":[{"login":"ana"}],"statusCheckRollup":[{"name":"Lint","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"2026-12-01T09:00:00Z","completedAt":"2026-12-01T09:00:52Z"}]}'
other='{"number":14,"title":"Other work","state":"OPEN","headRefName":"other","baseRefName":"main","url":"https://github.com/fixture/app/pull/14"}'
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "issue list") echo "[$issue]" ;;
    "issue view") test "$3" = 42 && echo "$issue" ;;
    "pr list") echo "[$other,$linked]" ;;
    "pr view")
        case "$3" in
            12) echo "$linked" ;;
            14) echo "$other" ;;
            *) echo "no pull requests found" >&2; exit 1 ;;
        esac ;;
    *) exit 1 ;;
esac
"#;

fn contains(tree: &[Value], key: &str) -> bool {
    tree.iter().any(|e| e["key"] == key && e["exiting"] != true)
}

async fn setup(root: &Path) -> (Up, Client, Thread) {
    let data = root.join("data");
    let repo = root.join("app");
    git(root, &["init", "-q", "-b", "main", "app"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "Initial",
        ],
    );
    let gh = root.join("gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let up = Up::start_with(&data, |cmd| {
        let path = std::env::join_paths(
            std::iter::once(root.to_path_buf())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("FTLL_GH", &gh)
            .env("PATH", path)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    home_online(&mut app).await;
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let Reply::Thread { thread: seed } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Other thread".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("seed thread")
    };
    (up, app, seed)
}

/// Exercise the same subscription a person sees. There is no Git remote and
/// every forge read goes to the read-only fixture above.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and ftll-desktop. Run scripts/e2e/forge.sh"]
async fn inspect_unlink_and_relink_a_pull_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (up, mut app, seed) = setup(&root).await;
    app.command(Command::GitPrLink {
        thread: seed.id.clone(),
        pr: "12".into(),
    })
    .await
    .unwrap();
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",seed.id),"wait_s":60},
        {"t":0.2,"key":"git-pr","wait_s":60},
        {"t":1.2,"type":"move","key":"pr-check-0","wait_s":60},
        {"t":1.4,"type":"mark","name":"before"},
        {"t":1.6,"key":"pr-unlink","wait_s":60},
        {"t":2.0,"key":"pr-link-field","wait_s":60},
        {"t":2.2,"type":"type","text":"14","every":0.01},
        {"t":2.4,"key":"pr-link","wait_s":60},
        {"t":2.8,"type":"move","key":"pr-checks","wait_s":60},
        {"t":3.0,"type":"mark","name":"after"}
    ]);
    let (before, after) =
        crate::e2e_composer::run_desktop_at_size(&root.join("data"), up.addr, script, "1600x1000").await;
    for key in ["pr-check-0", "pr-review", "pr-files", "pr-watch"] {
        assert!(contains(&before, key), "missing {key} in linked inspector");
    }
    assert!(
        !contains(&before, "ap-switch"),
        "Autopilot needs a managed GitHub repository"
    );
    assert!(contains(&after, "pr-checks") && !contains(&after, "pr-check-0"));
    assert_eq!(snapshot(&mut app, &seed.id).await.thread.pr.unwrap().number, 14);
    println!(
        "The desktop opened #12 with its CI row, review and Watch. Unlink and Link moved the same thread to #14."
    );
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and ftll-desktop. Run scripts/e2e/forge.sh"]
async fn start_a_linked_thread_from_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let data = root.join("data");
    let (up, mut app, seed) = setup(&root).await;
    let mut watch = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    watch
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",seed.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"type":"key","cmd":true,"name":"k"},
        {"t":0.4,"focus_key":"palette-query","wait_s":60},
        {"t":0.5,"type":"type","text":"Issues","every":0.005},
        {"t":0.7,"key":"palette-action-issues.show","wait_s":60},
        {"t":0.8,"key":"issue-42","wait_s":60},
        {"t":0.9,"type":"move","key":"issues-start","wait_s":60},
        {"t":1.0,"type":"mark","name":"before"},
        {"t":1.1,"key":"issues-start","wait_s":60},
        {"t":1.2,"type":"move","key":"composer-input","wait_s":60},
        {"t":1.4,"type":"mark","name":"after"}
    ]);
    let (issue, draft) = run_desktop(&data, up.addr, script).await;
    assert!(contains(&issue, "issues-page-title"));
    assert!(draft.iter().any(|e| e["key"]=="composer-input" && e["text"]=="Work on issue #42: Check the first launch\nhttps://github.com/fixture/app/issues/42\n\nStart with an empty folder.\n"));
    let linked = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Event(record) = watch.next_item().await
                && let Event::ThreadIssueSet {
                    thread,
                    issue: Some(issue),
                } = record.event
            {
                assert_eq!(issue.number, 42);
                assert_eq!(issue.title, "Check the first launch");
                assert_eq!(issue.url, "https://github.com/fixture/app/issues/42");
                break thread;
            }
        }
    })
    .await
    .expect("link in the construct's shell");
    assert_ne!(linked, seed.id);
    assert!(contains(&draft, &format!("title-of-{linked}")));
    let log = snapshot(&mut app, &linked).await;
    assert_eq!(log.thread.project, seed.project);
    assert_eq!(log.thread.issue.unwrap().number, 42);
    assert!(log.runs.is_empty());
    println!("Issue #42 opened a new linked thread with its exact brief unsent.");
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",seed.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"type":"key","cmd":true,"name":"k"},
        {"t":0.4,"focus_key":"palette-query","wait_s":60},
        {"t":0.5,"type":"type","text":"Issues","every":0.005},
        {"t":0.7,"key":"palette-action-issues.show","wait_s":60},
        {"t":0.8,"key":"issue-42","wait_s":60},
        {"t":0.9,"type":"move","key":format!("issues-thread-{linked}"),"wait_s":60},
        {"t":1.0,"type":"mark","name":"before"},
        {"t":1.1,"key":format!("issues-thread-{linked}"),"wait_s":60},
        {"t":1.2,"type":"move","key":format!("title-of-{linked}"),"wait_s":60},
        {"t":1.4,"type":"mark","name":"after"}
    ]);
    let (reopened, selected) = run_desktop(&data, up.addr, script).await;
    assert!(contains(&reopened, &format!("issues-thread-{linked}")));
    assert!(contains(&selected, &format!("title-of-{linked}")));
    println!("A fresh desktop opened the same thread from issue #42.");
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and ftll-desktop. Run scripts/e2e/forge.sh"]
async fn filter_pull_requests_by_swarm() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (up, mut app, other) = setup(&root).await;
    let Reply::Thread { thread: lead } = app
        .command(Command::ThreadCreate {
            project: other.project.clone(),
            title: Some("First launch".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("lead thread")
    };
    // Both PRs belong to this project. Only #12 belongs to the named swarm.
    for (thread, number) in [(&lead.id, 12), (&other.id, 14)] {
        app.command(Command::GitPrLink {
            thread: thread.clone(),
            pr: number.to_string(),
        })
        .await
        .unwrap();
        assert_eq!(snapshot(&mut app, thread).await.thread.pr.unwrap().number, number);
    }
    app.command(Command::Captain(captain::Command::Promote {
        captain: captain::CaptainId("triage".into()),
        thread: lead.id,
        name: "Triage".into(),
        settings: Default::default(),
        runs_on: Default::default(),
    }))
    .await
    .unwrap();
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",other.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"type":"key","cmd":true,"name":"k"},
        {"t":0.4,"focus_key":"palette-query","wait_s":60},
        {"t":0.5,"type":"type","text":"Pull requests","every":0.005},
        {"t":0.7,"key":"palette-action-pulls.show","wait_s":60},
        {"t":0.8,"type":"move","key":"pull-14","wait_s":60},
        {"t":0.9,"type":"move","key":"pull-12","wait_s":60},
        {"t":1.0,"key":"pulls-swarm","wait_s":60},
        {"t":1.1,"key":"pulls-swarm-triage","wait_s":60},
        {"t":1.3,"type":"move","key":"pull-12","wait_s":60},
        {"t":1.5,"type":"mark","name":"before"},
        {"t":1.6,"key":"pulls-swarm","wait_s":60},
        {"t":1.7,"key":"pulls-swarm-all","wait_s":60},
        {"t":1.9,"type":"move","key":"pull-14","wait_s":60},
        {"t":2.1,"type":"mark","name":"after"}
    ]);
    let (triage, all) = run_desktop(&root.join("data"), up.addr, script).await;
    assert!(contains(&triage, "pull-12") && !contains(&triage, "pull-14"));
    assert!(contains(&all, "pull-12") && contains(&all, "pull-14"));
    println!(
        "Triage kept its linked PR #12 and excluded the other thread's PR #14. All pull requests restored both."
    );
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gitlab_uses_glab_without_a_github_login() {
    use ftll_protocol::{issues, pulls};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("app");
    git(&root, &["init", "-q", "-b", "main", "app"]);
    git(
        &repo,
        &["remote", "add", "origin", "git@gitlab.com:acme/tools/app.git"],
    );
    let glab = root.join("glab");
    fs::write(&glab, r#"#!/bin/sh
set -eu
test "$1 $2 $3 $4" = 'api --hostname gitlab.com --method'
echo "$*" >> "$(dirname "$0")/calls"
mr='{"iid":7,"web_url":"https://gitlab.com/acme/tools/app/-/merge_requests/7","title":"Ship","state":"opened","author":{"username":"ana"},"source_branch":"feature","target_branch":"main","target_project_id":3,"source_project_id":3,"sha":"0123456789abcdef","head_pipeline":{"status":"failed"}}'
base='projects/acme%2Ftools%2Fapp'
case "$5 $6" in
  "GET user") echo '{"username":"tester"}' ;;
  "GET $base/merge_requests/7") echo "$mr" ;;
  "GET $base/merge_requests/7/notes?"*) echo '[{"id":9,"body":"Look here"}]' ;;
  "GET $base/merge_requests/7/raw_diffs") printf 'diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n' ;;
  "GET $base/merge_requests?state=opened&scope=all&order_by=updated_at&per_page=10&search=a%26b") echo "[$mr]" ;;
  "GET $base/issues?state=opened&scope=assigned_to_me&order_by=updated_at&per_page=10&search=")
    echo '[{"iid":42,"web_url":"https://gitlab.com/acme/tools/app/-/issues/42","title":"First launch","state":"opened"}]' ;;
  "POST $base/merge_requests/7/notes") test "$7 $8" = '--raw-field body=@literal' ;;
  "POST $base/merge_requests/7/approve") test "$7 $8" = '--raw-field sha=0123456789abcdef' ;;
  "PUT $base/merge_requests/7/merge") test "$7 $8 $9 ${10} ${11} ${12}" = '--raw-field sha=0123456789abcdef --field squash=true --field should_remove_source_branch=true' ;;
  *) echo "unexpected $*" >&2; exit 2 ;;
esac
"#).unwrap();
    fs::set_permissions(&glab, fs::Permissions::from_mode(0o700)).unwrap();
    let up = Up::start_with(&data, |cmd| {
        cmd.arg("--no-opencode")
            .env("FTLL_KEYCHAIN", "file")
            .env("FTLL_GH", root.join("missing-gh"))
            .env("FTLL_GLAB", &glab)
            .env("FTLL_GITLAB_HOST", "gitlab.com")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    home_online(&mut app).await;
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: repo.to_string_lossy().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let id = project.id;
    let Reply::Pulls(pulls::Reply::List { rows, me }) = app
        .command(Command::Pulls(pulls::Command::List {
            project: id.clone(),
            filter: pulls::Filter::Open,
            captain: None,
            query: "a&b".into(),
            limit: 10,
        }))
        .await
        .unwrap()
    else {
        panic!("merge requests")
    };
    assert_eq!(me.as_deref(), Some("tester"));
    assert_eq!(rows[0].number, 7);
    let Reply::Pulls(pulls::Reply::View { view }) = app
        .command(Command::Pulls(pulls::Command::View {
            project: id.clone(),
            number: 7,
        }))
        .await
        .unwrap()
    else {
        panic!("merge request")
    };
    assert_eq!(view.files[0].path, "x");
    assert_eq!(view.remarks[0].body, "Look here");
    assert_eq!(view.row.checks, ftll_protocol::git::PrChecks::Failing);
    for reference in ["!7", &view.url] {
        let Reply::PullRequest { pr } = app
            .command(Command::GitPrResolve {
                project: id.clone(),
                pr: reference.into(),
            })
            .await
            .unwrap()
        else {
            panic!("resolve")
        };
        assert_eq!(pr.head, "feature");
    }
    for act in [
        pulls::Act::Review {
            head: view.head_oid.clone(),
            verdict: pulls::Verdict::Comment,
            body: "@literal".into(),
        },
        pulls::Act::Merge {
            method: pulls::Method::Squash,
            head: view.head_oid.clone(),
            delete_branch: true,
        },
    ] {
        app.command(Command::Pulls(pulls::Command::Act {
            project: id.clone(),
            number: 7,
            act,
        }))
        .await
        .unwrap();
    }
    let Reply::Issues(issues::Reply::List { rows, .. }) = app
        .command(Command::Issues(issues::Command::List {
            project: id.clone(),
            filter: issues::Filter::Assigned,
            query: String::new(),
            limit: 10,
        }))
        .await
        .unwrap()
    else {
        panic!("issues")
    };
    assert_eq!(rows[0].number, 42);
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    assert_eq!(calls.matches("--method PUT").count(), 1);
    assert_eq!(calls.matches("--method POST").count(), 1);
    app.command(Command::Pulls(pulls::Command::Act {
        project: id.clone(),
        number: 7,
        act: pulls::Act::Review {
            head: view.head_oid.clone(),
            verdict: pulls::Verdict::Approve,
            body: String::new(),
        },
    }))
    .await
    .unwrap();
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    assert_eq!(
        calls.matches("/approve --raw-field sha=0123456789abcdef").count(),
        1
    );
    git(
        &repo,
        &["remote", "set-url", "origin", "https://github.com/acme/app.git"],
    );
    let err = app
        .command(Command::GitPrResolve {
            project: id,
            pr: "7".into(),
        })
        .await
        .unwrap_err();
    assert!(err.message.contains("no origin"), "{err:?}");
    up.stop();
}
