//! Two real gateway workers file the same issue. The Chief hands it to the project's
//! swarm. Only the forge is a fixture. Git pushes and the reviewer's merge stay on disk.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use ftll_protocol::{
    Command, Reply, Request, RunOutcome, StreamItem, chief,
    feedback::{self, Cleanup},
    git::PrState,
    queue, settings,
};
use ftll_testkit::Client;

use super::{Up, WAIT, gateway_tool_turn, git::git, home_online, local_auth};
use crate::e2e_board::{add_gateway, gateway};
use crate::e2e_composer::snapshot;
use crate::e2e_delegate::finished;

const PR: &str = "https://github.com/fixture/app/pull/12";
const GH: &str = r#"#!/bin/sh
set -eu
d=$(dirname "$0")
url=https://github.com/fixture/app/pull/12
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "repo view") echo https://github.com/fixture/app ;;
    "pr create")
        test "$3" = --head && test "$4" != main && test "$5 $6" = "--base main"
        git --git-dir="$d/origin.git" update-ref refs/pull/12/head "refs/heads/$4"
        echo "$4" > "$d/branch"
        echo "$url" ;;
    "pr view")
        if ! test -f "$d/branch"; then echo 'no pull requests found' >&2; exit 1; fi
        branch=$(cat "$d/branch")
        case "$3" in "$branch"|12|"$url") ;; *) echo 'no pull requests found' >&2; exit 1 ;; esac
        head=$(git --git-dir="$d/origin.git" rev-parse refs/pull/12/head)
        state=OPEN
        if test -f "$d/merged"; then state=MERGED; fi
        echo "{\"number\":12,\"url\":\"$url\",\"state\":\"$state\",\"title\":\"Build once\",\"headRefName\":\"$branch\",\"baseRefName\":\"main\",\"headRefOid\":\"$head\",\"isCrossRepository\":false,\"isDraft\":false,\"statusCheckRollup\":[{\"name\":\"ci\",\"status\":\"COMPLETED\",\"conclusion\":\"SUCCESS\"}]}" ;;
    *) exit 1 ;;
esac
"#;

fn fixture(root: &Path) {
    let repo = root.join("app");
    git(root, &["init", "-q", "-b", "main", "app"]);
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    fs::write(
        repo.join("check.sh"),
        "#!/bin/sh\nset -eu\nsh build.sh\nsh build.sh\n",
    )
    .unwrap();
    fs::write(repo.join("build.sh"), "echo built\n").unwrap();
    fs::write(repo.join("AGENTS.md"), "This is a disposable CI fixture. Only edit check.sh. Verify with sh check.sh. It must print built exactly once. Work on the current worktree branch. For a review use ftll_git act with git_action commit_push_pr, commit subject, PR title and body. The origin and forge are local. Do not merge. Send the branch and PR URL to ftll_project_board complete_task.\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "Run fixture CI"]);
    let remote = format!("file://{}", root.join("origin.git").display());
    git(&repo, &["remote", "add", "origin", &remote]);
    git(&repo, &["push", "-qu", "origin", "main"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    fs::write(root.join("gh"), GH).unwrap();
    fs::set_permissions(root.join("gh"), fs::Permissions::from_mode(0o700)).unwrap();
}

async fn issue(app: &mut Client, seq: u64) -> feedback::Issue {
    let Reply::Feedback(feedback::Reply::Issue(issue)) = app
        .command(Command::Feedback(feedback::Command::Get { seq }))
        .await
        .unwrap()
    else {
        panic!("issue #{seq}")
    };
    *issue
}

async fn activation(app: &mut Client) -> queue::Entry {
    app.request(Request::SubscribeQueue).await.unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let StreamItem::Queue(q) = app.next_item_within(WAIT).await else {
                continue;
            };
            let Some(card) = q.entries.iter().find(|e| e.key.starts_with("cleanup:activate:")) else {
                continue;
            };
            let Some(cost) = q.entries.iter().find(|e| e.key.starts_with("cleanup:2:")) else {
                continue;
            };
            assert!(
                cost.decision_card.as_ref().unwrap().options[1]
                    .consequence
                    .contains("no-cost")
            );
            assert!(
                card.decision_card
                    .as_ref()
                    .unwrap()
                    .context
                    .contains("#1 Slow CI")
            );
            return card.clone();
        }
    })
    .await
    .expect("activation and spending decisions")
}

async fn until(app: &mut Client, ready: impl Fn(&Cleanup) -> bool) -> feedback::Issue {
    tokio::time::timeout(WAIT, async {
        loop {
            let report = issue(app, 1).await;
            if report.summary.cleanup.as_ref().is_some_and(&ready) {
                return report;
            }
            // Issues have no subscription. A PR mirror can change without a hub event.
            let _ = app
                .try_next_stream_within(std::time::Duration::from_millis(200))
                .await;
        }
    })
    .await
    .expect("issue route")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and the e2e gateway"]
async fn two_reports_one_reviewed_fix() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fixture(&root);
    let repo = root.join("app");
    let data = root.join("data");
    let (base, model, key) = gateway().expect("configured e2e gateway");
    let (url, token) =
        ftll_testkit::gateway::start(base, ftll_protocol::credential::Secret::new(key), |_| {}).await;
    let up = Up::start_with(&data, |cmd| {
        let path = std::env::join_paths(
            std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("FTLL_GH", root.join("gh"))
            .env("FTLL_KEYCHAIN", "file")
            .env("HOME", &root)
            .env("FTLL_DATA_DIR", &data)
            .env("PATH", path)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    })
    .unwrap();
    let commander = data.join("commander");
    let auth = local_auth(&commander);
    let mut app = Client::connect_as(up.addr, Some(auth.clone())).await;
    home_online(&mut app).await;
    let gateway_model = add_gateway(
        up.addr,
        &commander,
        &mut app,
        &(url, model, token.expose().to_owned()),
    )
    .await;
    // The first eligible issue must activate a previously absent swarm. Its worker
    // uses the same disposable endpoint as the two reporters.
    app.command(Command::Settings(settings::Command::Set {
        key: "models.default".into(),
        level: settings::Level::Global,
        value: Some(gateway_model.clone().into()),
        expect: None,
    }))
    .await
    .unwrap();
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: repo.to_string_lossy().into_owned(),
        })
        .await
        .unwrap()
    else {
        panic!("fixture project")
    };
    let project = project.id;
    let Reply::Thread { thread: first } = app
        .command(Command::ThreadCreate {
            project: project.clone(),
            title: Some("First report".into()),
            model: Some(gateway_model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("first reporter")
    };
    snapshot(&mut app, &first.id).await;
    let Reply::Thread { thread: second } = app
        .command(Command::ThreadCreate {
            project,
            title: Some("Second report".into()),
            model: first.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("second reporter")
    };
    snapshot(&mut app, &second.id).await;
    let prompt = "Call only ftll_issue, once, with action report, title 'Slow CI', priority 2, cause 'duplicate build in check.sh', intent 'Run CI', details 'check.sh runs sh build.sh twice. Remove the duplicate invocation and verify that sh check.sh prints built once.' Do not edit or fix anything. Reply done.";
    for thread in [&first, &second] {
        gateway_tool_turn(&mut app, &thread.id, prompt, &["ftll_issue"]).await;
    }
    let reported = issue(&mut app, 1).await;
    assert_eq!(reported.summary.reports, 2);
    assert_eq!(reported.summary.priority, 1);
    assert!(reported.filed.iter().any(|r| r.thread == first.id));
    assert!(reported.filed.iter().any(|r| r.thread == second.id));
    println!("Issue #1 has two reports from distinct gateway threads.");
    gateway_tool_turn(&mut app, &second.id, "Call only ftll_issue once with action report, title 'Paid cache subscription', decision 'cost', intent 'Enable caching', details 'A subscription costs $20 per month.' Do nothing else.", &["ftll_issue"]).await;
    assert_eq!(issue(&mut app, 2).await.summary.title, "Paid cache subscription");
    let mut watch = Client::connect_as(up.addr, Some(auth.clone())).await;
    watch.request(Request::SubscribeHub).await.unwrap();
    app.command(Command::Chief(chief::Command::Open)).await.unwrap();
    let card = activation(&mut watch).await;
    assert_eq!(card.options[0], "Activate cleanup");
    let pending = issue(&mut app, 1).await;
    assert!(matches!(
        pending.summary.cleanup,
        Some(Cleanup::Activation { .. })
    ));
    assert!(pending.summary.task.is_none() && issue(&mut app, 2).await.summary.task.is_none());
    app.command(Command::Queue(queue::Command::Answer {
        entry: card.key,
        answer: queue::Answer::Text {
            text: card.options[0].clone(),
        },
    }))
    .await
    .unwrap();
    let fixing = until(&mut watch, |r| matches!(r, Cleanup::Fixing { .. })).await;
    let Some(Cleanup::Fixing { thread }) = fixing.summary.cleanup else {
        unreachable!()
    };
    assert_ne!(thread, first.id);
    assert_ne!(thread, second.id);
    let result = finished(up.addr, &auth, &thread).await;
    assert_eq!(result.outcome, RunOutcome::Completed);
    let worker = snapshot(&mut app, &thread).await.thread;
    assert_eq!(worker.model, first.model);
    let workspace = worker.workspace.expect("isolated worktree");
    assert!(workspace.worktree && workspace.repositories.is_empty());
    assert_ne!(Path::new(&workspace.path), repo);
    let pr = worker.pr.expect("worker linked a pull request");
    assert!(pr.state.is_open() && pr.url == PR);
    assert!(issue(&mut app, 1).await.summary.status.is_open());
    // Review the actual branch on the disposable remote before recording the merge.
    git(&repo, &["fetch", "-q", "origin", "refs/pull/12/head"]);
    assert_eq!(
        git(&repo, &["diff", "--name-only", "main", "FETCH_HEAD"]),
        "check.sh"
    );
    assert_eq!(
        git(&repo, &["show", "FETCH_HEAD:check.sh"]),
        "#!/bin/sh\nset -eu\nsh build.sh"
    );
    git(&repo, &["merge", "--ff-only", "FETCH_HEAD"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    fs::write(root.join("merged"), "").unwrap();
    app.command(Command::GitPrRefresh {
        thread: thread.clone(),
    })
    .await
    .unwrap();
    let closed = until(&mut watch, |r| matches!(r, Cleanup::Fixed { .. })).await;
    assert_eq!(
        closed.summary.cleanup,
        Some(Cleanup::Fixed {
            thread: thread.clone(),
            pr: PR.into()
        })
    );
    assert!(closed.summary.task.unwrap().done && !closed.summary.status.is_open());
    assert_eq!(
        snapshot(&mut app, &thread).await.thread.pr.unwrap().state,
        PrState::Merged
    );
    let cost = issue(&mut app, 2).await;
    assert!(matches!(cost.summary.cleanup, Some(Cleanup::NeedsYou { .. })) && cost.summary.task.is_none());
    println!(
        "The worker pushed one fix to the local forge. Review and merge closed #1 with {PR}. Issue #2 still needs a spending decision."
    );
    up.stop();
}
