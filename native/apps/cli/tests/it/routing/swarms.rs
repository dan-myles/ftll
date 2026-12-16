//! Drive the desktop executable against two disposable scripted satellites.
use super::{MachineStatus, StreamItem, WAIT, fleet, thread_on, until_status};
use crate::e2e_bootstrap::git;
use crate::e2e_composer::{run_desktop_at_size, snapshot};
use ftll_protocol::{Command, Request, settings};
use serde_json::json;

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/swarms-ui.sh"]
async fn desktop_attaches_a_second_repo_and_runs_the_batch_on_both_machines() {
    let root = tempfile::tempdir().unwrap();
    let repos = tempfile::tempdir().unwrap();
    let init = |name: &str| {
        let path = repos.path().join(name);
        std::fs::create_dir(&path).unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["commit", "--allow-empty", "-qm", "initial"]);
        path
    };
    let fleet = fleet(root.path(), 2);
    until_status(&fleet, &["sat-0", "sat-1"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (home, thread) = thread_on(&mut client, &init("app"), "sat-0").await;
    let (docs, _) = thread_on(&mut client, &init("docs"), "sat-1").await;
    // The interactive layout includes a repository this swarm cannot use.
    let (other, _) = thread_on(&mut client, &init("unrelated"), "sat-1").await;
    client
        .command(Command::Settings(settings::Command::Set {
            key: settings::REPOSITORIES.into(),
            level: settings::Level::Project {
                project: docs.id.clone(),
            },
            value: Some(json!([
                {"project":docs.id, "folder":"docs"},
                {"project":other.id, "folder":"unrelated"}
            ])),
            expect: None,
        }))
        .await
        .unwrap();
    let script = json!([
        {"t":0.1,"type":"move","key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"key":"rail-swarms","wait_s":60},
        {"t":0.4,"key":"swarms-empty-new","wait_s":60},
        {"t":0.6,"key":"named-swarm-repo","wait_s":60},
        {"t":0.7,"key":format!("named-swarm-repo-{}",home.id),"wait_s":60},
        {"t":0.9,"key":"named-swarm-name","wait_s":60},
        {"t":1.0,"paste":"Release checks"},
        {"t":1.2,"key":"named-swarm-create","wait_s":60},
        {"t":1.7,"key":"swarm-repositories","wait_s":60},
        {"t":1.9,"key":format!("swarm-attach-{}",docs.id),"wait_s":60},
        {"t":2.1,"key":"swarm-attach-save","wait_s":60},
        {"t":2.4,"key":"swarm-batch-start","wait_s":60},
        {"t":2.8,"key":"batch-repos","wait_s":60},
        {"t":3.0,"key":format!("batch-repo-{}",docs.id),"wait_s":60},
        {"t":3.1,"key":"batch-repos","wait_s":60},
        {"t":3.2,"key":"batch-start-parallel","wait_s":60},
        {"t":3.4,"key":"batch-start-parallel-2","wait_s":60},
        {"t":3.6,"key":"batch-start-brief","wait_s":60},
        {"t":3.7,"paste":"say Checked {key}"},
        {"t":4.0,"type":"mark","name":"before"},
        {"t":4.2,"key":"batch-start-go","wait_s":60},
        {"t":4.5,"type":"move","key":"batch-report-text","wait_s":60},
        {"t":5.0,"type":"mark","name":"after"}
    ]);
    let (sheet, rollup) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    for (tree, key) in [
        (&sheet, "batch-repos"),
        (&sheet, "batch-routing"),
        (&rollup, "batch-report-text"),
        (&rollup, "batch-item-app"),
        (&rollup, "batch-item-docs"),
    ] {
        assert!(
            tree.iter().any(|el| el["key"] == key && el["exiting"] != true),
            "missing {key}"
        );
    }
    client.request(Request::SubscribeHub).await.unwrap();
    let batch = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(hubs) = client.next_item_within(WAIT).await
                && let Some(b) = hubs.batches.iter().find(|b| b.settled())
            {
                break b.clone();
            }
        }
    })
    .await
    .expect("batch settled");
    assert_eq!(batch.max_parallel, 2);
    assert_eq!(batch.rollup().done, 2);
    let mut worktrees = std::collections::HashSet::new();
    for (target, machine) in [(&home, "sat-0"), (&docs, "sat-1")] {
        let item = batch.items.iter().find(|i| i.project == target.id).unwrap();
        let state = tokio::time::timeout(WAIT, snapshot(&mut client, item.thread.as_ref().unwrap()))
            .await
            .unwrap();
        assert_eq!(state.thread.project, target.id);
        assert_eq!(state.thread.machine.as_ref().unwrap().as_str(), machine);
        let workspace = state.thread.workspace.unwrap();
        assert!(workspace.worktree && workspace.repositories.is_empty());
        assert_ne!(workspace.path, target.path);
        assert!(worktrees.insert(workspace.path));
    }
    println!(
        "Desktop created Release checks, attached docs and collected both results. Each task ran on its own satellite in a separate worktree."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/swarm-workspace.sh"]
async fn desktop_pauses_the_project_then_resumes_and_opens_its_threads() {
    let root = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, thread) = thread_on(&mut client, repo.path(), "sat-0").await;
    client
        .command(Command::Hub(ftll_protocol::hub::Command::Enable {
            project: project.id.clone(),
            machine: Some("sat-0".into()),
            goal: Some("Check the release notes".into()),
        }))
        .await
        .unwrap();
    let row = format!("hub-thread-{}", thread.id);
    let script = json!([
        {"t":0.1,"key":format!("orchestrator-{}", project.id),"wait_s":60},
        {"t":0.4,"key":"hub-full-overview","wait_s":60},
        {"t":0.7,"key":"workspace-pause","wait_s":60},
        {"t":0.8,"type":"move","key":"workspace-resume","wait_s":60},
        {"t":1.2,"type":"mark","name":"before"},
        {"t":1.4,"key":"workspace-resume","wait_s":60},
        {"t":1.6,"type":"move","key":"workspace-pause","wait_s":60},
        {"t":1.9,"key":"panel-tab-swarm-threads","wait_s":60},
        {"t":2.2,"type":"move","key":row,"wait_s":60},
        {"t":2.6,"type":"mark","name":"after"}
    ]);
    let (paused, threads) =
        run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    for (tree, key) in [
        (&paused, "workspace-heading"),
        (&paused, "workspace-resume"),
        (&threads, "hub-threads"),
        (&threads, row.as_str()),
    ] {
        assert!(
            tree.iter().any(|e| e["key"] == key && e["exiting"] != true),
            "missing {key}"
        );
    }
    client.request(Request::SubscribeHub).await.unwrap();
    let hub = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(hubs) = client.next_item_within(WAIT).await
                && let Some(hub) = hubs.get(&project.id)
            {
                break hub.clone();
            }
        }
    })
    .await
    .expect("project swarm after resume");
    assert!(hub.enabled && !hub.paused);
    assert_eq!(hub.pause_revision, 2);
    println!(
        "Desktop paused and resumed the project swarm, then opened its thread list. Construct confirmed revision 2."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/named-swarms.sh"]
async fn desktop_creates_a_named_swarm_and_reads_the_rules_it_saved() {
    use ftll_protocol::{Reply, captain, hub};

    let root = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    git(repo.path(), &["commit", "--allow-empty", "-qm", "initial"]);
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, _) = thread_on(&mut client, repo.path(), "sat-0").await;
    client
        .command(Command::Hub(hub::Command::Enable {
            project: project.id.clone(),
            goal: None,
            machine: Some("sat-0".into()),
        }))
        .await
        .unwrap();
    let rule = "Read the release notes before changing build flags.";
    let script = json!([
        {"t":0.1,"type":"move","key":format!("orchestrator-{}",project.id),"wait_s":60},
        {"t":0.3,"key":"rail-swarms","wait_s":60},
        {"t":0.6,"key":"swarms-by-type","wait_s":60},
        {"t":0.9,"key":"directory-new","wait_s":60},
        {"t":1.2,"key":"named-swarm-name","wait_s":60},
        {"t":1.3,"paste":"Rust upgrades"},
        {"t":1.5,"key":"named-swarm-goal","wait_s":60},
        {"t":1.6,"paste":"Check dependency upgrades."},
        {"t":1.9,"type":"mark","name":"before"},
        {"t":2.1,"key":"named-swarm-create","wait_s":60},
        {"t":2.5,"type":"move","key":"named-agents","wait_s":60},
        {"t":2.8,"key":"panel-tab-named-drive","wait_s":60},
        {"t":3.1,"key":"drive-edit","wait_s":60},
        {"t":3.4,"key":"drive-editor","wait_s":60},
        {"t":3.5,"paste":rule},
        {"t":3.7,"key":"drive-save","wait_s":60},
        {"t":4.0,"key":"drive-history-open","wait_s":60},
        {"t":4.3,"key":"drive-revision-1","wait_s":60},
        {"t":4.5,"type":"move","key":"drive-revision-text","wait_s":60},
        {"t":4.6,"key":"drive-tab-rules","wait_s":60},
        {"t":5.0,"type":"move","key":"drive-text","wait_s":60},
        {"t":5.4,"type":"mark","name":"after"}
    ]);
    let (form, rules) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        form.iter()
            .any(|e| e["key"] == "named-create-repos" && e["exiting"] != true)
    );
    assert!(
        rules
            .iter()
            .any(|e| e["key"] == "drive-history-open" && e["exiting"] != true)
    );
    client.request(Request::SubscribeHub).await.unwrap();
    let lead = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(hubs) = client.next_item_within(WAIT).await
                && let Some(c) = hubs.captains.iter().find(|c| c.name == "Rust upgrades")
            {
                break c.clone();
            }
        }
    })
    .await
    .expect("new swarm");
    assert_eq!(lead.project, project.id);
    let reply = client
        .command(Command::Captain(captain::Command::DriveRead {
            captain: lead.id,
            path: captain::CREW.into(),
            revision: Some(1),
        }))
        .await
        .unwrap();
    assert!(
        matches!(reply, Reply::Captain(captain::Reply::File { text, revision: 1, .. }) if text.trim()==rule)
    );
    println!(
        "Desktop created Rust upgrades, saved a Drive rule and opened its history. Construct returned the same rule at revision 1."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/swarm-memory.sh"]
async fn desktop_saves_a_rule_reads_its_history_and_keeps_a_habit() {
    use ftll_protocol::{
        Reply,
        hub::{self, memory},
    };

    let root = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, _) = thread_on(&mut client, repo.path(), "sat-0").await;
    client
        .command(Command::Hub(hub::Command::Enable {
            project: project.id.clone(),
            machine: Some("sat-0".into()),
            goal: None,
        }))
        .await
        .unwrap();
    let rule = "Review the release notes before changing build flags.";
    let habit = "Check narrow layouts in both themes.";
    let script = json!([
        {"t":0.1,"key":format!("orchestrator-{}", project.id),"wait_s":60},
        {"t":0.4,"key":"panel-tab-swarm-memory","wait_s":60},
        {"t":0.7,"key":"memory-edit","wait_s":60},
        {"t":1.0,"key":"memory-editor","wait_s":60},
        {"t":1.1,"paste":rule},
        {"t":1.3,"key":"memory-save","wait_s":60},
        {"t":1.6,"key":"memory-open-history","wait_s":60},
        {"t":1.9,"key":"memory-revision-1","wait_s":60},
        {"t":2.2,"type":"move","key":"memory-diff-1","wait_s":60},
        {"t":2.6,"type":"mark","name":"before"},
        {"t":2.9,"key":"memory-habits","wait_s":60},
        {"t":3.2,"key":"memory-habit-new","wait_s":60},
        {"t":3.5,"key":"memory-habit-draft","wait_s":60},
        {"t":3.6,"paste":habit},
        {"t":3.9,"key":"memory-habit-save","wait_s":60},
        {"t":4.3,"key":"memory-habit-1-keep","wait_s":60},
        {"t":4.6,"key":"memory-habit-1-edit","wait_s":60},
        {"t":4.9,"key":"memory-habit-draft","wait_s":60},
        {"t":5.0,"type":"key","name":"a","cmd":true},
        {"t":5.1,"paste":format!("{habit} Also check zoom.")},
        {"t":5.3,"key":"memory-habit-save","wait_s":60},
        {"t":5.8,"key":"memory-dreams","wait_s":60},
        {"t":6.1,"type":"move","key":"dream-now","wait_s":60},
        {"t":6.5,"type":"mark","name":"after"}
    ]);
    let (history, dreams) =
        run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        history
            .iter()
            .any(|e| e["key"] == "memory-diff-1" && e["exiting"] != true)
    );
    assert!(
        dreams
            .iter()
            .any(|e| e["key"] == "dream-now" && e["exiting"] != true)
    );
    let rules = client
        .command(Command::Memory(memory::Command::Read {
            project: project.id.clone(),
            path: memory::RULES.into(),
            revision: None,
        }))
        .await
        .unwrap();
    assert!(
        matches!(rules, Reply::Memory(memory::Reply::File { text, revision: 1, .. }) if text.trim()==rule)
    );
    let listed = client
        .command(Command::Memory(memory::Command::List { project: project.id }))
        .await
        .unwrap();
    let Reply::Memory(memory::Reply::Listing { habits, .. }) = listed else {
        panic!("project memory")
    };
    assert_eq!(habits.len(), 1);
    assert_eq!(habits[0].text, format!("{habit} Also check zoom."));
    assert_eq!(habits[0].state, memory::HabitState::Kept);
    println!(
        "Desktop saved revision 1, opened its diff, created, kept and edited a habit, then opened Dreams. The Construct returned the saved rule and kept habit."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/swarm-board.sh"]
async fn desktop_creates_a_board_task_and_replies_to_a_post() {
    use ftll_protocol::hub::{
        self,
        board::{self, BoardView, Tab},
    };

    let root = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, _) = thread_on(&mut client, repo.path(), "sat-0").await;
    client
        .command(Command::Hub(hub::Command::Enable {
            project: project.id.clone(),
            goal: None,
            machine: Some("sat-0".into()),
        }))
        .await
        .unwrap();
    let title = "Refresh release notes";
    let note = "Please check the Linux build.";
    let answer = "Linux passed.";
    let script = json!([
        {"t":0.1,"key":format!("orchestrator-{}",project.id),"wait_s":60},
        {"t":0.4,"key":"panel-tab-swarm-board","wait_s":60},
        {"t":0.7,"type":"move","key":"board-empty","wait_s":60},
        {"t":1.0,"key":"board-new-task","wait_s":60},
        {"t":1.3,"key":"board-title","wait_s":60},
        {"t":1.4,"paste":title},
        {"t":1.7,"key":"board-submit","wait_s":60},
        {"t":2.0,"type":"move","key":"board-task-1","wait_s":60},
        {"t":2.4,"type":"mark","name":"before"},
        {"t":2.7,"key":"board-view-Posts","wait_s":60},
        {"t":3.0,"key":"board-new-post","wait_s":60},
        {"t":3.3,"key":"board-body","wait_s":60},
        {"t":3.4,"paste":note},
        {"t":3.7,"key":"board-submit","wait_s":60},
        {"t":4.0,"key":"board-post-open-1","wait_s":60},
        {"t":4.3,"key":"board-body","wait_s":60},
        {"t":4.4,"paste":answer},
        {"t":4.7,"key":"board-submit","wait_s":60},
        {"t":5.0,"type":"move","key":"board-post-2","wait_s":60},
        {"t":5.4,"type":"mark","name":"after"}
    ]);
    let (tasks, posts) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        tasks
            .iter()
            .any(|e| e["key"] == "board-lane-Ready" && e["exiting"] != true)
    );
    assert!(
        posts
            .iter()
            .any(|e| e["key"] == "board-post-2" && e["exiting"] != true)
    );
    for tab in [Tab::Tasks, Tab::Posts] {
        let mut view = BoardView::tasks(project.id.clone(), 10);
        view.tab = tab;
        let mut watch = fleet.commander().client().await;
        watch.request(Request::SubscribeBoard { view }).await.unwrap();
        let page = tokio::time::timeout(WAIT, async {
            loop {
                if let StreamItem::Board(page) = watch.next_item_within(WAIT).await {
                    break page;
                }
            }
        })
        .await
        .unwrap();
        if tab == Tab::Tasks {
            assert_eq!(page.tasks.len(), 1);
            assert_eq!(page.tasks[0].title, title);
            assert_eq!(page.tasks[0].status, board::TaskStatus::Todo);
        } else {
            assert_eq!(page.posts.len(), 2);
            assert!(page.posts.iter().any(|p| p.id == 1 && p.body == note));
            assert!(page.posts.iter().any(|p| p.id == 2 && p.body == answer));
        }
    }
    println!(
        "Desktop opened an empty Board, created a Ready task, posted and replied. The Construct returned one task and both posts."
    );
    fleet.stop().unwrap();
}

#[tokio::test]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/swarm-board.sh"]
async fn desktop_grants_one_board_review_and_requests_changes_on_another() {
    use ftll_protocol::{
        Event, Reply,
        hub::{
            self,
            board::{self, BoardView, TaskStatus},
        },
    };

    let root = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, worker) = thread_on(&mut client, repo.path(), "sat-0").await;
    client
        .command(Command::Hub(hub::Command::Enable {
            project: project.id.clone(),
            goal: None,
            machine: Some("sat-0".into()),
        }))
        .await
        .unwrap();
    for title in ["Refresh snapshots", "Check the release notes"] {
        client
            .command(Command::Board(board::Command::TaskCreate {
                project: project.id.clone(),
                title: title.into(),
                body: String::new(),
                labels: vec![],
                priority: None,
                depends_on: vec![],
                artifacts: vec![],
            }))
            .await
            .unwrap();
    }
    // The same worker submits #2 for review and reaches the review cap on #1.
    snapshot(&mut client, &worker.id).await;
    for args in [
        json!({"action":"claim_task","task":2}),
        json!({"action":"complete_task","task":2,"head":"aaa1111"}),
        json!({"action":"claim_task","task":1}),
        json!({"action":"complete_task","task":1,"head":"bbb2222"}),
        json!({"action":"reopen_task","task":1}),
        json!({"action":"claim_task","task":1}),
        json!({"action":"complete_task","task":1,"head":"ccc3333"}),
        json!({"action":"reopen_task","task":1}),
        json!({"action":"claim_task","task":1}),
        json!({"action":"complete_task","task":1,"head":"ddd4444"}),
    ] {
        let Reply::MessageSent { run, .. } = client
            .command(super::send(&worker.id, &format!("tool project_board {args}")))
            .await
            .unwrap()
        else {
            panic!("worker did not start {args}")
        };
        tokio::time::timeout(WAIT, async {
            loop {
                if let StreamItem::Event(record) = client.next_item().await
                    && let Event::RunFinished { run: finished, .. } = record.event
                    && finished == run
                {
                    break;
                }
            }
        })
        .await
        .expect("worker finished its Board action");
    }
    let note = "Include the Linux download link.";
    let script = json!([
        {"t":0.1,"key":format!("orchestrator-{}",project.id),"wait_s":60},
        {"t":0.4,"key":"panel-tab-swarm-board","wait_s":60},
        {"t":0.7,"key":"board-task-1","wait_s":60},
        {"t":1.0,"type":"move","key":"board-grant","wait_s":60},
        {"t":1.3,"type":"mark","name":"before"},
        {"t":1.5,"key":"board-grant","wait_s":60},
        {"t":1.9,"key":"board-back","wait_s":60},
        {"t":2.2,"key":"board-task-2","wait_s":60},
        {"t":2.6,"key":"board-review-text","wait_s":60},
        {"t":2.7,"paste":note},
        {"t":3.1,"key":"board-request-changes","wait_s":60},
        {"t":3.5,"type":"move","key":"board-task-2","wait_s":60},
        {"t":3.9,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    assert!(
        before
            .iter()
            .any(|e| e["key"] == "board-grant" && e["exiting"] != true)
    );
    assert!(
        after
            .iter()
            .any(|e| e["key"] == "board-task-2" && e["exiting"] != true)
    );
    let mut watch = fleet.commander().client().await;
    let mut view = BoardView::tasks(project.id, 10);
    view.open = Some(2);
    watch.request(Request::SubscribeBoard { view }).await.unwrap();
    let StreamItem::Board(page) = watch.next_item().await else {
        panic!("Board page")
    };
    let first = page.tasks.iter().find(|t| t.seq == 1).unwrap();
    let review = first.review.as_ref().unwrap();
    assert_eq!((review.round, review.cap, review.waiting), (2, 3, false));
    assert_eq!(first.lease.as_ref().unwrap().thread, worker.id);
    let second = page.detail.as_ref().unwrap();
    assert_eq!(second.task.status, TaskStatus::Todo);
    assert_eq!(second.result.as_deref(), Some(note));
    assert_eq!(second.task.review.as_ref().unwrap().cap, board::REVIEW_CAP);
    println!(
        "Desktop granted round 3 on #1. The worker kept its lease. Request changes returned #2 to Ready with the exact note and unchanged cap."
    );
    fleet.stop().unwrap();
}
