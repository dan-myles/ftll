//! A desktop session before and after a restart interrupts a gateway turn.

use std::path::Path;

use ftll_protocol::{
    Command, Event, ItemStatus, Reply, RunStatus, Shelf, StreamItem, Thread, ThreadId, ThreadStatus,
    TurnItemBody,
};
use ftll_testkit::Client;
use serde_json::json;

use super::{Up, WAIT, gateway_thread, home_online, local_auth};
use crate::e2e_composer::{run_desktop, snapshot};

async fn draft(app: &mut Client, first: &Thread, title: &str) -> ThreadId {
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: first.project.clone(),
            title: Some(title.into()),
            model: first.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("new thread")
    };
    thread.id
}

async fn organize(data: &Path, up: &Up, app: &mut Client, first: &Thread) {
    let id = &first.id;
    let notes = draft(app, first, "Release notes").await;
    let build = draft(app, first, "Build archive").await;
    // Set a known order even when creation timestamps tie. Drag the first row to last.
    app.command(Command::ThreadReorder {
        threads: vec![id.clone(), notes.clone(), build.clone()],
    })
    .await
    .unwrap();
    let script = json!([
        {"t":0.1,"type":"move","key":format!("thread-{build}"),"wait_s":60},
        {"t":0.2,"type":"drag","key":format!("thread-{id}"),"to":format!("thread-{build}"),"dur":0.3},
        {"t":0.7,"type":"key","name":"1","cmd":true},
        {"t":0.8,"type":"move","key":format!("title-of-{notes}"),"wait_s":60},
        {"t":0.9,"type":"key","name":"]","cmd":true,"shift":true},
        {"t":1.0,"type":"move","key":format!("title-of-{build}"),"wait_s":60},
        {"t":1.1,"type":"mark","name":"before"},
        {"t":1.2,"type":"key","name":"[","cmd":true,"shift":true},
        {"t":1.3,"type":"move","key":format!("title-of-{notes}"),"wait_s":60},
        {"t":1.4,"type":"mark","name":"after"}
    ]);
    let (next, previous) = run_desktop(data, up.addr, script).await;
    for (tree, selected) in [(&next, &build), (&previous, &notes)] {
        assert!(
            tree.iter()
                .any(|e| e["key"] == format!("title-of-{selected}") && e["inert"] != true)
        );
    }
    for (rank, thread) in [(0, &notes), (1, &build), (2, id)] {
        assert_eq!(snapshot(app, thread).await.thread.sidebar.rank, Some(rank));
    }
    println!(
        "The drag moved the first row to last. Cmd+1 and both bracket shortcuts followed the saved order."
    );
    let script = json!([
        {"t":0.1,"key":format!("thread-menu-{id}"),"wait_s":60},
        {"t":0.2,"key":"menu-pin","wait_s":60},
        {"t":0.3,"type":"move","key":"toast-undo","wait_s":60},
        {"t":0.4,"type":"key","name":"1","cmd":true},
        {"t":0.5,"type":"move","key":format!("title-of-{id}"),"wait_s":60},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"key":format!("thread-menu-{notes}"),"wait_s":60},
        {"t":0.8,"key":"menu-group","wait_s":60},
        {"t":0.9,"focus_key":"group-field","wait_s":60},
        {"t":1.0,"type":"type","text":"Launch week","every":0.005},
        {"t":1.2,"type":"key","name":"Enter"},
        {"t":1.3,"type":"move","key":"group-named-launch-week","wait_s":60},
        {"t":1.4,"type":"mark","name":"after"}
    ]);
    let (_, grouped) = run_desktop(data, up.addr, script).await;
    assert!(
        grouped
            .iter()
            .any(|e| e["key"] == "group-named-launch-week" && e["inert"] != true)
    );
    assert_eq!(
        snapshot(app, &notes).await.thread.group.as_deref(),
        Some("Launch week")
    );
    assert_eq!(snapshot(app, id).await.thread.sidebar.shelf, Shelf::Pinned);
    println!("Pin moved the last thread to first. Release notes joined Launch week.");

    let script = json!([
        {"t":0.1,"key":"filter-threads","wait_s":60},
        {"t":0.2,"focus_key":"thread-filter","wait_s":60},
        {"t":0.3,"type":"type","text":"launch week","every":0.005},
        {"t":0.5,"type":"move","key":format!("thread-{notes}"),"wait_s":60},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"type":"key","name":"Enter"},
        {"t":0.8,"type":"move","key":format!("title-of-{notes}"),"wait_s":60},
        {"t":0.9,"key":"thread-filter-close","wait_s":60},
        {"t":1.0,"type":"move","key":format!("thread-{build}"),"wait_s":60},
        {"t":1.1,"type":"mark","name":"after"}
    ]);
    let (filtered, restored) = run_desktop(data, up.addr, script).await;
    let visible = |tree: &[serde_json::Value], key: String| {
        tree.iter()
            .any(|e| e["key"] == key && e["inert"] != true && e["exiting"] != true)
    };
    assert!(visible(&filtered, format!("thread-{notes}")));
    assert!(!visible(&filtered, format!("thread-{build}")));
    assert!(visible(&restored, format!("title-of-{notes}")));
    assert!(visible(&restored, format!("thread-{build}")));
    println!("Filtering by group kept Release notes. Return opened it and closing restored Build archive.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/navigation.sh"]
async fn navigate_and_resume_after_restart() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    organize(data.path(), &up, &mut app, &thread).await;
    let id = thread.id;
    // Restart at an outstanding write approval so the turn cannot finish before shutdown.
    let prompt = "Use the write tool to create label.txt containing Red. Use no other tool. If my next message is continue, abandon the write and reply with just the word Saffron.";
    let Reply::MessageSent { run: first, .. } = app
        .command(Command::MessageSend {
            thread: id.clone(),
            text: prompt.into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("write turn")
    };
    tokio::time::timeout(WAIT, async {
        loop {
            let StreamItem::Event(event) = app.next_item().await else {
                continue;
            };
            match event.event {
                Event::ItemUpserted { item }
                    if item.thread == id
                        && item.status == ItemStatus::Running
                        && matches!(item.body, TurnItemBody::ApprovalRequest { .. }) =>
                {
                    break;
                }
                Event::RunFinished { thread, .. } if thread == id => panic!("turn ended without an approval"),
                _ => {}
            }
        }
    })
    .await
    .expect("OpenCode requested permission to write");
    drop(app);
    up.stop();
    let up = Up::start_with(data.path(), |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file");
    })
    .unwrap();
    let auth = local_auth(&data.path().join("commander"));
    let mut app = Client::connect_as(up.addr, Some(auth)).await;
    home_online(&mut app).await;
    let stopped = tokio::time::timeout(WAIT, async {
        loop {
            let state = snapshot(&mut app, &id).await;
            if state.runs.iter().all(|r| r.ended_at.is_some()) {
                break state;
            }
        }
    })
    .await
    .expect("restart reconciled");
    assert_eq!(stopped.thread.sidebar.shelf, Shelf::Pinned);
    let original = stopped.runs.iter().find(|r| r.id == first).unwrap();
    assert_eq!(original.status, RunStatus::Interrupted);
    println!(
        "Restart showed {:?} with runs {:?}",
        stopped.thread.status,
        stopped.runs.iter().map(|r| r.status).collect::<Vec<_>>()
    );
    assert_eq!(stopped.runs.len(), 1);
    assert_eq!(stopped.thread.status, ThreadStatus::Interrupted);
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-items","wait_s":60},
        {"t":0.3,"key":format!("thread-menu-{id}"),"wait_s":60},
        {"t":0.4,"type":"move","key":"menu-resume","wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":"menu-resume"},
        {"t":0.8,"type":"mark","name":"after"}
    ]);
    run_desktop(data.path(), up.addr, script).await;
    let resumed = tokio::time::timeout(WAIT, async {
        let mut resumed = None;
        loop {
            let StreamItem::Event(event) = app.next_item().await else {
                continue;
            };
            match event.event {
                Event::ItemUpserted { item } if item.thread == id => {
                    if matches!(&item.body, TurnItemBody::UserMessage { text, .. } if text == "continue") {
                        resumed = item.run;
                    }
                }
                Event::RunFinished { thread, run, outcome }
                    if thread == id && resumed.as_ref() == Some(&run) =>
                {
                    assert_eq!(outcome.status(), RunStatus::Completed);
                    break run;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("resumed run finished");
    let state = snapshot(&mut app, &id).await;
    assert_ne!(resumed, first);
    assert_eq!(state.runs.len(), 2, "only the original turn and Resume");
    assert_eq!(state.runs[0].id, first);
    assert_eq!(state.runs[0].status, RunStatus::Interrupted);
    assert_eq!(state.runs[1].id, resumed);
    assert_eq!(state.runs[1].status, RunStatus::Completed);
    assert!(
        !state
            .items
            .iter()
            .any(|item| matches!(item.body, TurnItemBody::Error { .. }))
    );
    assert!(!folder.path().join("label.txt").exists());
    let messages: Vec<_> = state
        .items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, [prompt, "continue"]);
    assert!(state.items.iter().any(|item| item.run.as_ref() == Some(&resumed)
        && matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if text.trim() == "Saffron")));
    println!("Resume sent continue once and OpenCode remembered the word from before the restart.");
    up.stop();
}

/// Exercise group selection and a corrected custom time without a model turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/thread-groups.sh"]
async fn join_a_group_and_correct_a_wake_time() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    super::git::git(folder.path(), &["init", "-q", "-b", "main"]);
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let notes = draft(&mut app, &thread, "Release notes").await;
    app.command(Command::ThreadGroupSet {
        thread: thread.id.clone(),
        group: Some("Launch week".into()),
    })
    .await
    .unwrap();
    let script = json!([
        {"t":0.1,"key":format!("thread-menu-{notes}"),"wait_s":60},
        {"t":0.2,"key":"menu-group","wait_s":60},
        {"t":0.3,"key":"group-pick-launch-week","wait_s":60},
        {"t":0.4,"key":format!("thread-menu-{notes}"),"wait_s":60},
        {"t":0.5,"type":"move","key":"menu-group-leave","wait_s":60},
        {"t":0.6,"key":"menu-snooze","wait_s":60},
        {"t":0.7,"key":"snooze-custom","wait_s":60},
        {"t":0.8,"focus_key":"snooze-custom-field","wait_s":60},
        {"t":0.9,"type":"type","text":"yesterday-ish","every":0.003},
        {"t":1.1,"type":"move","key":"snooze-custom-error","wait_s":60},
        {"t":1.2,"type":"mark","name":"before"},
        {"t":1.3,"key":"snooze-custom-go","wait_s":60},
        {"t":1.4,"type":"type","text":"in 30 minutes","every":0.003},
        {"t":1.6,"type":"move","key":"snooze-custom-wakes","wait_s":60},
        {"t":1.7,"type":"mark","name":"after"},
        {"t":1.8,"key":"snooze-custom-go","wait_s":60},
        {"t":1.9,"type":"move","key":"toast-undo","wait_s":60}
    ]);
    let (bad, good) = run_desktop(data.path(), up.addr, script).await;
    assert!(bad.iter().any(|e| e["key"] == "snooze-custom-error"));
    assert!(good.iter().any(|e| e["key"] == "snooze-custom-wakes"));
    let saved = snapshot(&mut app, &notes).await.thread;
    assert_eq!(saved.group.as_deref(), Some("Launch week"));
    assert!(matches!(saved.sidebar.shelf, Shelf::Snoozed { until: Some(_) }));
    println!(
        "Release notes joined Launch week. Try again replaced an invalid wake time, then the satellite saved the snooze."
    );
    up.stop();
}
