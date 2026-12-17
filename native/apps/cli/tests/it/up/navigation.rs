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

#[cfg(target_os = "macos")]
async fn change(app: &mut Client, wanted: impl Fn(&Event) -> bool) {
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Event(record) = app.next_item().await
                && wanted(&record.event)
            {
                return;
            }
        }
    })
    .await
    .expect("the Construct should receive the thread change");
}

#[cfg(target_os = "macos")]
async fn project_sidebar(
    app: &mut Client,
    desktop: &mut super::macos::Desktop,
    first: &Thread,
    second: &ThreadId,
    repo: &Path,
) {
    use super::construct::capture;
    desktop
        .click("main", &format!("project-menu-{}", first.project))
        .await;
    capture(desktop, "menu-project-details", "project-menu").await;
    desktop.click("main", "menu-project-details").await;
    capture(desktop, "identity-edit", "project-details").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let rows = tree["tree"]["elements"].as_array().unwrap();
    for fact in ["garden", "Local repository", repo.to_str().unwrap(), "sat-1"] {
        assert!(
            rows.iter().any(|e| e["path"]
                .as_str()
                .is_some_and(|path| path.contains("project-details/"))
                && e["text"] == fact),
            "missing project detail {fact}"
        );
    }
    desktop.click("main", "identity-edit").await;
    desktop.wait("main", "identity-name").await;
    desktop.click("main", "identity-cancel").await;

    desktop.click("main", "all-projects").await;
    let row = format!("project-row-{}-sat-1", first.project);
    tokio::time::timeout(WAIT, async {
        loop {
            desktop.wait("main", &row).await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            let rows = tree["tree"]["elements"].as_array().unwrap();
            if ["garden", "sat-1", "main", "2"].iter().all(|fact| {
                rows.iter()
                    .any(|e| e["path"].as_str().is_some_and(|path| path.contains(&row)) && e["text"] == *fact)
            }) {
                break;
            }
        }
    })
    .await
    .expect("garden has two threads on sat-1's main checkout");
    capture(desktop, &row, "projects-index").await;
    desktop.click("main", "projects-query").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"not-a-repo"}),
        )
        .await;
    desktop.wait("main", "projects-empty").await;
    desktop
        .call("input", json!({"window":"main","type":"key","name":"Escape"}))
        .await;
    desktop.click("main", &row).await;
    desktop.click("main", "identity-edit").await;
    desktop.click("main", "identity-color-blue").await;
    capture(desktop, "identity-save", "project-edit").await;
    desktop.click("main", "identity-save").await;
    let blue = ftll_protocol::sidebar::ProjectColor::Blue;
    change(app, |event| {
        matches!(event, Event::ProjectUpdated {project}
        if project.id == first.project && project.sidebar.color == blue
        && project.name == "garden" && project.path == repo.to_str().unwrap() && project.remote.is_none())
    })
    .await;
    desktop
        .click("main", &format!("project-menu-{}", first.project))
        .await;
    desktop.click("main", "menu-project-archive").await;
    change(app, |event| {
        matches!(event, Event::ProjectUpdated {project}
        if project.id == first.project && project.sidebar.archived && project.sidebar.archived_at.is_some())
    })
    .await;
    let restore = format!("projects-restore-{}", first.project);
    capture(desktop, &restore, "projects-archived").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
            e["text"]
                .as_str()
                .and_then(|text| text.strip_prefix("sat-1 · Archived "))
                .is_some_and(|date| !date.is_empty())
        }),
        "the archive row should show its machine and date"
    );
    desktop.click("main", &restore).await;
    change(app, |event| {
        matches!(event, Event::ProjectUpdated {project}
        if project.id == first.project && !project.sidebar.archived && project.sidebar.archived_at.is_none()
        && project.sidebar.color == blue)
    })
    .await;
    desktop.wait("main", &row).await;
    desktop.click("main", "history-back").await;
    desktop.wait("main", &format!("title-of-{}", first.id)).await;
    println!(
        "All projects showed garden, sat-1, main and two threads. Search cleared on Escape. Blue survived archive and restore. The archive date cleared and Back returned to Planting calendar."
    );

    desktop.click("main", "filter-threads").await;
    desktop.wait("main", "sidebar-filter").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":"WEATHER"}))
        .await;
    let matched = format!("thread-{second}");
    let hidden = format!("thread-{}", first.id);
    tokio::time::timeout(WAIT, async {
        loop {
            desktop.wait("main", &matched).await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            let rows = tree["tree"]["elements"].as_array().unwrap();
            if !rows.iter().any(|e| e["key"] == hidden && e["exiting"] != true)
                && rows
                    .iter()
                    .any(|e| e["text"] == "sat-1" && e["path"].as_str().is_some_and(|p| p.contains(&matched)))
            {
                break;
            }
        }
    })
    .await
    .expect("Weather notes alone with its machine");
    capture(desktop, &matched, "sidebar-filter").await;
    desktop
        .call("input", json!({"window":"main","type":"key","name":"Escape"}))
        .await;
    capture(desktop, "group-named-calendar", "sidebar-grouped").await;
    desktop.wait("main", &hidden).await;
    desktop.wait("main", &format!("title-of-{}", first.id)).await;
    println!(
        "Project identity showed garden on sat-1 at its exact checkout. WEATHER isolated Weather notes. Escape restored Calendar and the selected thread."
    );
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS desktop. Run scripts/e2e/macos.sh up::navigation::thread_actions"]
async fn thread_actions() {
    use super::construct::{capture, fleet, open_desktop};
    use crate::e2e_captain::project;
    use ftll_protocol::Request;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, sat, mut app, addr) = fleet(&root).await;
    sat.orchestrator.git.configure(ftll_satellite::git::Config {
        worktrees: Some(root.join("satellite/worktrees")),
        ..sat.orchestrator.git.config()
    });
    let repo = root.join("garden");
    super::git::git(&root, &["init", "-q", "-b", "main", "garden"]);
    super::git::git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "Start garden",
        ],
    );
    let garden = project(&mut app, &repo).await;
    let Reply::Thread { thread: first } = app
        .command(Command::ThreadCreate {
            project: garden.id,
            title: Some("Planting calendar".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("garden thread")
    };
    let id = draft(&mut app, &first, "Weather notes").await;
    app.command(Command::ThreadGroupSet {
        thread: first.id.clone(),
        group: Some("Calendar".into()),
    })
    .await
    .unwrap();
    app.request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    let menu = format!("thread-menu-{id}");
    desktop.click("main", &format!("thread-{}", first.id)).await;
    let selected = format!("title-of-{}", first.id);
    desktop.wait("main", &selected).await;
    project_sidebar(&mut app, &mut desktop, &first, &id, &repo).await;
    desktop.click("main", &menu).await;
    capture(&mut desktop, "menu-pin", "thread-menu").await;
    desktop.click("main", "menu-copy").await;
    capture(&mut desktop, "menu-copy-response", "thread-copy").await;
    // No clipboard writes in a shared login session. This other thread has no messages.
    desktop.click("main", "menu-copy-response").await;
    desktop.wait("main", "banner").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "This thread has no response to copy.")
    );
    desktop.wait("main", &selected).await;
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-rename").await;
    capture(&mut desktop, "thread-name", "thread-rename").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Rain gauges"}),
        )
        .await;
    desktop.click("main", "rename-go").await;
    change(
        &mut app,
        |e| matches!(e, Event::ThreadTitled {thread,title} if thread == &id && title == "Rain gauges"),
    )
    .await;
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-group").await;
    capture(&mut desktop, "group-pick-calendar", "thread-group").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "1 thread" && e["path"].as_str().unwrap().contains("group-pick-calendar"))
    );
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Field work"}),
        )
        .await;
    desktop.click("main", "group-go").await;
    change(&mut app, |e| matches!(e, Event::ThreadGroupSet {thread,group} if thread == &id && group.as_deref() == Some("Field work"))).await;
    desktop.wait("main", "group-named-field-work").await;
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-archive").await;
    capture(&mut desktop, "archive-detail", "thread-archive").await;
    let before = snapshot(&mut app, &id).await.thread;
    assert_eq!(before.title, "Rain gauges");
    assert_eq!(before.sidebar.shelf, Shelf::Active);
    desktop.click("main", "archive-go").await;
    change(&mut app, |e| matches!(e, Event::ThreadPlaced {thread,place} if thread == &id && place.shelf == Shelf::Archived)).await;
    capture(&mut desktop, "archive-confirmed", "thread-archived").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let rows = tree["tree"]["elements"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|e| e["key"] == "archive-title" && e["text"] == "Rain gauges")
    );
    assert!(!rows.iter().any(|e| e["key"] == menu && e["exiting"] != true));
    desktop.click("main", "toast-undo").await;
    change(
        &mut app,
        |e| matches!(e, Event::ThreadPlaced {thread,place} if thread == &id && place.shelf == Shelf::Active),
    )
    .await;
    desktop.wait("main", &menu).await;
    let after = snapshot(&mut app, &id).await.thread;
    assert_eq!(after.sidebar.placement(), before.sidebar.placement());
    assert_eq!(
        after.sidebar.placement_revision,
        before.sidebar.placement_revision + 2
    );
    assert_eq!(after.group.as_deref(), Some("Field work"));
    assert_eq!(after.title, "Rain gauges");

    desktop.click("main", &menu).await;
    desktop.click("main", "menu-snooze").await;
    desktop.click("main", "snooze-custom").await;
    desktop.wait("main", "snooze-custom-field").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"yesterday-ish"}),
        )
        .await;
    capture(&mut desktop, "snooze-custom-error", "future-time").await;
    desktop.click("main", "snooze-custom-go").await;
    desktop.wait("main", "snooze-custom-examples").await;
    assert_eq!(snapshot(&mut app, &id).await.thread.sidebar.shelf, Shelf::Active);
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"in 30 minutes"}),
        )
        .await;
    capture(&mut desktop, "snooze-custom-wakes", "snooze").await;
    let earliest = ftll_store::now() + 30 * 60_000;
    desktop.click("main", "snooze-custom-go").await;
    change(&mut app, |e| {
        matches!(e, Event::ThreadPlaced { thread, place }
            if thread == &id && matches!(place.shelf, Shelf::Snoozed { until: Some(_) }))
    })
    .await;
    let Shelf::Snoozed { until: Some(until) } = snapshot(&mut app, &id).await.thread.sidebar.shelf else {
        panic!("snooze missing")
    };
    assert!((earliest..=ftll_store::now() + 30 * 60_000).contains(&until));
    desktop.click("main", "fold-snoozed").await;
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-wake").await;
    change(
        &mut app,
        |e| matches!(e, Event::ThreadPlaced { thread, place } if thread == &id && place.shelf == Shelf::Active),
    )
    .await;

    desktop.wait("main", "group-named-field-work").await;
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-settle").await;
    change(
        &mut app,
        |e| matches!(e, Event::ThreadPlaced { thread, place } if thread == &id && place.shelf == Shelf::Settled),
    )
    .await;
    desktop.click("main", "fold-settled").await;
    capture(&mut desktop, &format!("row-fold-{id}"), "settled").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "fold-settled" && e["label"] == "Settled, 1")
    );
    desktop.click("main", &menu).await;
    desktop.click("main", "menu-settle").await;
    change(
        &mut app,
        |e| matches!(e, Event::ThreadPlaced { thread, place } if thread == &id && place.shelf == Shelf::Active),
    )
    .await;
    desktop.wait("main", "group-named-field-work").await;

    desktop.click("main", "sidebar-toggle").await;
    capture(&mut desktop, &format!("tab-{}", first.id), "closed-sidebar").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "Show sidebar")
    );
    desktop.click("main", "sidebar-toggle").await;
    desktop.wait("main", &selected).await;

    long_message(&mut desktop, &mut app, &first.id).await;
    restore_worktree(&mut desktop, &mut app, &sat, &first).await;
    desktop.click("main", &format!("thread-{}", first.id)).await;
    desktop.wait("main", &selected).await;
    new_project(&mut desktop, &mut app, &root).await;
    println!(
        "Corrected an invalid time, snoozed for 30 minutes, woke, settled and reopened the group. Restored the same tab, read the full filename and created a local Git project on main."
    );
    desktop.quit().await;
    println!(
        "Copy targeted the unopened thread. Renamed it, checked the group count, created Field work, confirmed archive and restored the title, group and position with Undo."
    );
}

#[cfg(target_os = "macos")]
async fn restore_worktree(
    desktop: &mut super::macos::Desktop,
    app: &mut Client,
    sat: &ftll_testkit::Daemon,
    first: &Thread,
) {
    use super::construct::capture;
    use super::git::git;
    use ftll_protocol::{git::WorkspaceChoice, machine, settings::MachineSettings};

    let other = draft(app, first, "Winter log").await;
    app.command(Command::ThreadShelve {
        thread: other.clone(),
        shelf: Shelf::Archived,
    })
    .await
    .unwrap();
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: first.project.clone(),
            title: Some("Garden layout".into()),
            model: None,
            workspace: WorkspaceChoice::NewWorktree { base: None },
        })
        .await
        .unwrap()
    else {
        panic!("new worktree")
    };
    let id = &thread.id;
    let path = Path::new(&thread.workspace.as_ref().unwrap().path);
    let branch = git(path, &["branch", "--show-current"]);
    assert!(!branch.is_empty() && branch != "main");
    let head = git(path, &["rev-parse", "HEAD"]);
    let Reply::Machines { machines } = app
        .command(Command::Machine(machine::Command::List))
        .await
        .unwrap()
    else {
        panic!("machines")
    };
    let host = machines.iter().find(|m| m.id.as_str() == "sat-1").unwrap();

    desktop.click("main", &format!("thread-menu-{id}")).await;
    desktop.click("main", "menu-archive").await;
    desktop.click("main", "archive-go").await;
    change(
        app,
        |e| matches!(e, Event::ThreadPlaced {thread,place} if thread == id && place.shelf == Shelf::Archived),
    )
    .await;
    // Run the real cleanup pass in the future, only against this test's satellite.
    let mut settings = MachineSettings::default();
    settings
        .values
        .insert(ftll_satellite::git::cleanup::SETTING.into(), 1.into());
    sat.orchestrator.settings.set(settings);
    let parked = sat
        .orchestrator
        .cleanup_pass(ftll_store::now() + 2 * 86_400_000)
        .await;
    assert_eq!(parked, std::slice::from_ref(id));
    change(app, |e| matches!(e, Event::ThreadWorktreeParked {thread, branch: Some(saved)} if thread == id && saved == &branch)).await;
    assert!(!path.exists());

    desktop.click("main", "show-archived").await;
    desktop.wait("main", &format!("archive-open-{other}")).await;
    desktop.click("main", "archive-search").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":"LAYOUT"}))
        .await;
    desktop.click("main", &format!("archive-open-{id}")).await;
    capture(desktop, "restore-thread-open", "archive-filtered").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let rows = tree["tree"]["elements"].as_array().unwrap();
    assert!(
        !rows
            .iter()
            .any(|e| e["exiting"] != true && e["key"] == format!("archive-open-{other}"))
    );
    assert!(rows.iter().any(|e| e["key"] == format!("archived-{id}")));
    desktop.click("main", "composer-input").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Check the new beds"}),
        )
        .await;
    desktop.click("main", "restore-thread-open").await;
    capture(desktop, "restore-detail", "restore-worktree").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let detail = format!(
        "Restore the thread and recreate its worktree from {branch} on {}.",
        host.display_name()
    );
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "restore-detail" && e["text"] == detail),
        "{detail}"
    );
    desktop.click("main", "restore-cancel").await;
    let button = format!("unarchive-{id}");
    tokio::time::timeout(WAIT, async {
        loop {
            desktop.wait("main", &button).await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            let rows = tree["tree"]["elements"].as_array().unwrap();
            if rows.iter().any(|e| e["key"] == button && e["inert"] == false)
                && !rows.iter().any(|e| e["key"] == "restore-go")
            {
                break;
            }
        }
    })
    .await
    .expect("Cancel releases the archive row");
    assert!(
        !path.exists(),
        "reading and cancelling must leave the worktree parked"
    );
    let archived = snapshot(app, id).await.thread;
    assert_eq!(archived.sidebar.shelf, Shelf::Archived);
    assert_eq!(archived.machine.as_ref(), Some(&host.id));

    desktop.click("main", &button).await;
    desktop.click("main", "restore-go").await;
    change(
        app,
        |e| matches!(e, Event::ThreadPlaced {thread,place} if thread == id && place.shelf == Shelf::Active),
    )
    .await;
    desktop.wait("main", "archived-empty").await;
    desktop.click("main", "archived-back").await;
    capture(desktop, &format!("thread-{id}"), "restored").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == "Check the new beds")
    );
    let restored = snapshot(app, id).await.thread;
    assert_eq!(restored.sidebar.shelf, Shelf::Active);
    assert_eq!(restored.machine, archived.machine);
    assert_eq!(restored.workspace, thread.workspace);
    assert_eq!(git(path, &["branch", "--show-current"]), branch);
    assert_eq!(git(path, &["rev-parse", "HEAD"]), head);
    println!(
        "Archived, parked, filtered and cancelled before restoring {branch} on {} at the same path and commit.",
        host.display_name()
    );
}

#[cfg(target_os = "macos")]
async fn long_message(desktop: &mut super::macos::Desktop, app: &mut Client, thread: &ThreadId) {
    use super::construct::capture;

    let name = "garden-desktop-nightly-macos-arm64-2026-12-10-release-profile-with-debug-symbols.tar.zst";
    let Reply::MessageSent { item, .. } = app
        .command(Command::MessageSend {
            thread: thread.clone(),
            text: format!("Check this archive name.\n\n{name}"),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("the scripted satellite should accept the prompt")
    };
    capture(desktop, &format!("filename-{item}"), "long-message").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == name && e["path"].as_str().unwrap().contains(&format!("filename-{item}")))
    );
}

#[cfg(target_os = "macos")]
async fn new_project(desktop: &mut super::macos::Desktop, app: &mut Client, root: &Path) {
    use super::construct::capture;

    desktop
        .call(
            "input",
            json!({"window":"main","type":"key","cmd":true,"name":"k"}),
        )
        .await;
    desktop.wait("main", "palette-query").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"New project"}),
        )
        .await;
    desktop.click("main", "palette-action-project.new").await;
    desktop.wait("main", "new-project-name").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Rain station"}),
        )
        .await;
    desktop.click("main", "new-project-folder").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":root}))
        .await;
    capture(desktop, "new-project-destination", "new-project").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let rows = tree["tree"]["elements"].as_array().unwrap();
    let created = root.join("rain-station");
    assert!(
        rows.iter()
            .any(|e| e["key"] == "new-project-destination" && e["text"] == created.to_str().unwrap())
    );
    assert!(rows.iter().any(|e| e["text"] == "Creates a Git repository"));
    assert!(!created.exists());
    desktop.click("main", "new-project-go").await;
    change(
        app,
        |e| matches!(e, Event::ProjectAdded { project } if Path::new(&project.path) == created),
    )
    .await;
    desktop.wait("main", "transcript-empty").await;
    assert_eq!(
        std::fs::read_to_string(created.join("README.md")).unwrap(),
        "# Rain station\n"
    );
    assert_eq!(
        super::git::git(&created, &["symbolic-ref", "--short", "HEAD"]),
        "main"
    );
}
