//! Start a thread from the desktop Issues page through a real commander and satellite.
//! The only forge is a read-only gh stand-in. Neither the test nor Git needs a remote.

use super::{Up, WAIT, git::git, home_online, local_auth};
use crate::e2e_composer::{run_desktop, snapshot};
use ftll_protocol::{Command, Event, Reply, Request, StreamItem};
use ftll_testkit::Client;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};

const GH: &str = r#"#!/bin/sh
set -eu
issue='{"number":42,"title":"Check the first launch","state":"OPEN","url":"https://github.com/fixture/app/issues/42","body":"Start with an empty folder."}'
case "$1 $2" in
    "auth status") exit 0 ;;
    "api user") echo tester ;;
    "issue list") echo "[$issue]" ;;
    "issue view") test "$3" = 42 && echo "$issue" ;;
    *) exit 1 ;;
esac
"#;

fn contains(tree: &[Value], key: &str) -> bool {
    tree.iter().any(|e| e["key"] == key && e["exiting"] != true)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Git, OpenCode and ftll-desktop. Run scripts/e2e/forge.sh"]
async fn start_a_linked_thread_from_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("app");
    git(&root, &["init", "-q", "-b", "main", "app"]);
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
            std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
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
    .expect("link in the commander's shell");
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
