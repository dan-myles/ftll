//! Sidebar actions on two machines. Run scripts/e2e/sidebar.sh.

#![cfg(unix)]

use std::time::Duration;

use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, Request, RunOutcome, Shelf, StreamItem};
use serde_json::{Value, json};

use super::e2e_composer::{gateway_project, run_desktop, snapshot};
use super::e2e_delegate::{command, finished, local_auth, satellite};

// Rune keeps outgoing rows in the tree during their exit animation.
fn active(tree: &[Value]) -> impl Iterator<Item = &Value> {
    tree.iter().filter(|e| e["inert"] != true)
}

fn row<'a>(tree: &'a [Value], key: &str) -> &'a Value {
    active(tree)
        .find(|e| e["key"] == key)
        .unwrap_or_else(|| panic!("missing {key}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway"]
async fn organize_threads_and_find_a_message_on_another_machine() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("app");
    let remote = root.path().join("docs");
    for folder in [&local, &remote] {
        std::fs::create_dir(folder).unwrap();
    }
    let (up, mut client, project, model) = gateway_project(data.path(), &local).await;
    let _other = satellite(data.path(), "sat-docs", up.1);
    client.request(Request::SubscribeFleet).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let StreamItem::Fleet(fleet) = client.next_item().await
                && fleet
                    .machines
                    .iter()
                    .any(|m| m.machine.id.as_str() == "sat-docs" && m.machine.status == MachineStatus::Online)
            {
                break;
            }
        }
    })
    .await
    .expect("second satellite online");

    let Reply::Project { project: docs } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: remote.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-docs".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("second project")
    };
    let Reply::Thread { thread: other } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: docs.id.clone(),
            title: Some("Quartz manual".into()),
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-docs".into(),
            },
        }),
    )
    .await
    else {
        panic!("remote thread")
    };
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Build notes".into()),
            model: Some(model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("local thread")
    };
    let id = thread.id;
    client
        .command(Command::MessageSend {
            thread: id.clone(),
            text: "Reply with just the word Quartz.".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let auth = local_auth(&data.path().join("commander"));
    let answer = finished(up.1, &auth, &id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert!(answer.said.contains("Quartz"));

    let header = format!("project-header-{}", project.id);
    let other_header = format!("project-header-{}", docs.id);
    let other_thread = format!("thread-{}", other.id);
    let key = format!("thread-{id}");
    let menu = format!("thread-menu-{id}");
    let script = json!([
        {"t":0.1,"type":"move","key":key,"wait_s":60},
        {"t":0.2,"type":"move","key":other_thread,"wait_s":60},
        {"t":0.3,"key":other_header,"wait_s":60},
        {"t":0.4,"type":"mark","name":"before"},
        {"t":0.5,"key":other_header},
        {"t":0.6,"type":"move","key":other_thread,"wait_s":60},
        {"t":0.7,"key":"rail-search"},
        {"t":0.8,"focus_key":"sidebar-search","wait_s":60},
        {"t":0.9,"type":"type","text":"quartz","every":0.005},
        {"t":1.0,"type":"move","key":format!("hit-{id}"),"wait_s":60},
        {"t":1.1,"type":"move","key":format!("hit-{}",other.id),"wait_s":60},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (collapsed, hits) = run_desktop(data.path(), up.1, script).await;
    assert_eq!(row(&collapsed, &header)["expanded"], true);
    assert_eq!(row(&collapsed, &other_header)["expanded"], false);
    assert!(!active(&collapsed).any(|e| e["key"] == other_thread));
    assert_eq!(row(&collapsed, &key)["label"], "Build notes, unread");
    for (thread, title, place) in [
        (&id, "Build notes", "app · "),
        (&other.id, "Quartz manual", "docs · sat-docs"),
    ] {
        let hit = format!("hit-{thread}");
        assert_eq!(row(&hits, &hit)["label"], title);
        assert!(
            hits.iter()
                .any(|e| e["path"].as_str().is_some_and(|s| s.contains(&hit))
                    && e["text"].as_str().is_some_and(|s| s.starts_with(place))),
            "{place}"
        );
    }
    assert!(active(&hits).any(|e| {
        e["text"] == "Quartz"
            && e["path"]
                .as_str()
                .is_some_and(|p| p.contains(&format!("hit-{id}/")))
    }));
    println!("Collapsed only docs. Search found a message in app and a title on sat-docs.");

    let script = json!([
        {"t":0.3,"key":key,"wait_s":60},
        {"t":0.6,"type":"move","key":"transcript-items","wait_s":60},
        {"t":0.9,"key":menu,"wait_s":60},
        {"t":1.2,"key":"menu-settle","wait_s":60},
        {"t":1.5,"type":"move","key":"fold-settled","wait_s":60},
        {"t":1.8,"key":"toast-undo","wait_s":60},
        {"t":2.1,"key":menu,"wait_s":60},
        {"t":2.4,"key":"menu-snooze","wait_s":60},
        {"t":2.7,"key":"snooze-1h","wait_s":60},
        {"t":3.0,"key":"fold-snoozed","wait_s":60},
        {"t":3.3,"key":menu,"wait_s":60},
        {"t":3.6,"key":"menu-wake","wait_s":60},
        {"t":3.9,"type":"move","key":format!("row-thread-{id}"),"wait_s":60},
        {"t":4.2,"key":menu,"wait_s":60},
        {"t":4.5,"key":"menu-archive","wait_s":60},
        {"t":4.65,"key":"archive-go","wait_s":60},
        {"t":4.8,"key":"show-archived","wait_s":60},
        {"t":5.1,"type":"move","key":format!("unarchive-{id}"),"wait_s":60},
        {"t":5.4,"type":"mark","name":"before"},
        {"t":5.7,"key":format!("unarchive-{id}")},
        {"t":5.85,"key":"archive-go","wait_s":60},
        {"t":6.0,"type":"move","key":"archived-empty","wait_s":60},
        {"t":6.3,"key":"archived-back"},
        {"t":6.6,"key":menu,"wait_s":60},
        {"t":6.9,"key":"menu-unread","wait_s":60},
        {"t":7.2,"key":menu,"wait_s":60},
        {"t":7.5,"type":"move","key":"menu-read","wait_s":60},
        {"t":7.8,"type":"key","name":"Escape"},
        {"t":8.1,"type":"mark","name":"after"}
    ]);
    let (archived, restored) = run_desktop(data.path(), up.1, script).await;
    row(&archived, &format!("archived-{id}"));
    assert!(!active(&archived).any(|e| e["key"] == key));
    assert_eq!(row(&restored, &key)["label"], "Build notes, unread");
    assert!(!active(&restored).any(|e| e["key"] == "show-archived"));
    let saved = snapshot(&mut client, &id).await.thread.sidebar;
    assert!(saved.unread);
    assert_eq!(saved.shelf, Shelf::Active);
    assert_eq!(saved.placement_revision, thread.sidebar.placement_revision + 6);
    println!(
        "Settled and undid, snoozed and woke, archived and restored. The commander saved six changes and the unread mark."
    );
}
