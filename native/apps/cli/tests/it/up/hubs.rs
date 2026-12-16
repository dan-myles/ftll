//! Follow a delegation and a project message across two swarms on one commander.

use std::path::Path;

use ftll_protocol::hub::{self, Hubs, InboxKind, Settings, WakeState, WorkerPreferences, board};
use ftll_protocol::{Command, ProjectId, Reply, Request, Shelf, StreamItem, Thread, ThreadId, TurnItemBody};
use ftll_testkit::Client;
use serde_json::{Value, json};

use super::git::git;
use super::{Up, WAIT, gateway_thread, gateway_tool_turn, local_auth};
use crate::e2e_board::{add_named_gateway, gateway};
use crate::e2e_composer::{run_desktop, snapshot};

async fn hubs(watch: &mut Client, condition: impl Fn(&Hubs) -> bool) -> Hubs {
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(h) = watch.next_item().await
                && condition(&h)
            {
                break *h;
            }
        }
    })
    .await
    .expect("hub update")
}

async fn enable(
    app: &mut Client,
    watch: &mut Client,
    project: &ProjectId,
    model: &str,
    builder: &str,
    reviewer: &str,
) -> ThreadId {
    let goal =
        "Follow explicit user requests. Acknowledge background updates with OK and use no tools on a wake.";
    app.command(Command::Hub(hub::Command::Enable {
        project: project.clone(),
        machine: None,
        goal: Some(goal.into()),
    }))
    .await
    .unwrap();
    app.command(Command::Hub(hub::Command::Configure {
        project: project.clone(),
        settings: Settings {
            model: Some(model.into()),
            coalesce_ms: Some(600_000),
            worker_preferences: Some(Box::new(WorkerPreferences {
                implementation: Some(builder.into()),
                review: Some(reviewer.into()),
            })),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let h = hubs(watch, |h| {
        h.get(project)
            .is_some_and(|p| p.pm.is_some() && p.settings.worker_preferences.is_some())
    })
    .await;
    let pm = h.get(project).unwrap().pm.clone().unwrap();
    app.command(Command::ThreadConfigure {
        thread: pm.clone(),
        model: Some(model.into()),
        variant: None,
    })
    .await
    .unwrap();
    snapshot(app, &pm).await;
    pm
}

async fn exchange(
    app: &mut Client,
    watch: &mut Client,
    pm: &ThreadId,
    source: &ProjectId,
    target: &ProjectId,
) {
    let args = json!({
        "action": "message_project",
        "project": target,
        "subject": "Release 105",
        "body": "Build is ready.",
        "dedupe": "release-105"
    });
    let prompt = format!(
        "Use ftll_project_hub only. First list_hubs. Then call it twice, sequentially with exactly these same arguments to check deduplication: {args}. Say done."
    );
    gateway_tool_turn(app, pm, &prompt, &["ftll_project_hub"]).await;
    let log = snapshot(app, pm).await;
    let calls: Vec<_> = log
        .items
        .iter()
        .filter_map(|i| match &i.body {
            TurnItemBody::Tool {
                name,
                input,
                output: Some(out),
                ..
            } if name.ends_with("project_hub") => Some((input, out)),
            _ => None,
        })
        .collect();
    assert!(calls.iter().any(|(args, out)| args["action"] == "list_hubs"
        && out.contains(source.as_str())
        && out.contains(target.as_str())));
    assert_eq!(
        calls
            .iter()
            .filter(|(input, _)| input["dedupe"] == "release-105")
            .count(),
        2
    );
    assert!(
        calls
            .iter()
            .any(|(_, out)| out.contains("Delivered before under this dedupe key"))
    );
    let h = hubs(watch, |h| {
        h.get(target)
            .is_some_and(|p| p.pending.iter().any(|e| e.kind == InboxKind::ProjectMessage))
    })
    .await;
    let received = &h.get(target).unwrap().pending;
    assert_eq!(received.len(), 1);
    assert!(received[0].summary.contains("Release 105"));
    println!("The orchestrator listed both projects. Its two sends produced one pending release message.");
}

async fn launch(
    app: &mut Client,
    watch: &mut Client,
    pm: &ThreadId,
    project: &ProjectId,
    repo: &Path,
    builder: &str,
    reviewer: &str,
) {
    let prompt = "Follow the delegation charter for a two-part release check. Put two tasks on the Board \
        first with ftll_project_board create_task, titled Build and Review. Then call ftll_thread launch \
        twice, both with worktree true and no model argument. First use purpose implementation and title \
        Build. Second use purpose review and title Review. Give each worker its own task number and only \
        this job: reply OK without tools. Do not wait for results. Do not use any other tools.";
    gateway_tool_turn(app, pm, prompt, &["ftll_project_board", "ftll_thread"]).await;
    let log = snapshot(app, pm).await;
    let calls: Vec<_> = log
        .items
        .iter()
        .filter_map(|i| match &i.body {
            TurnItemBody::Tool { input, .. }
                if matches!(input["action"].as_str(), Some("create_task" | "launch")) =>
            {
                Some(input)
            }
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 4, "two creates and two launches");
    assert!(calls[..2].iter().all(|input| input["action"] == "create_task"));
    assert!(
        calls[2..].iter().all(|input| input["action"] == "launch"
            && input["worktree"] == true
            && input["model"].is_null())
    );
    let view = board::BoardView::tasks(project.clone(), 10);
    watch.request(Request::SubscribeBoard { view }).await.unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Board(page) = watch.next_item().await {
                assert_eq!(page.tasks.len(), 2);
                for title in ["Build", "Review"] {
                    assert!(page.tasks.iter().any(|t| t.title == title));
                }
                break;
            }
        }
    })
    .await
    .unwrap();
    // Reading the Board may have consumed the last worker update. Ask for a fresh snapshot.
    watch.request(Request::SubscribeHub).await.unwrap();
    let h = hubs(watch, |h| {
        h.get(project).is_some_and(|p| {
            p.workers.len() == 2
                && p.pending
                    .iter()
                    .filter(|e| e.kind == InboxKind::ThreadCompleted)
                    .count()
                    == 2
        })
    })
    .await;
    let hub = h.get(project).unwrap();
    let workers = &hub.workers;
    assert_eq!(hub.metrics.finished_day, 2);
    assert_eq!(hub.metrics.failed_day, 0);
    let mut paths = std::collections::HashSet::new();
    for (title, model) in [("Build", builder), ("Review", reviewer)] {
        let worker = workers.iter().find(|w| w.title == title).unwrap();
        let log = snapshot(app, &worker.thread).await;
        assert_eq!(log.thread.model.as_deref(), Some(model));
        let space = log.thread.workspace.unwrap();
        assert!(space.worktree && Path::new(&space.path) != repo);
        assert_eq!(
            git(Path::new(&space.path), &["rev-parse", "HEAD"]),
            git(repo, &["rev-parse", "HEAD"])
        );
        assert!(paths.insert(space.path));
    }
    println!(
        "Both tasks preceded delegation. Each worker finished on the preferred endpoint for its purpose in a separate worktree."
    );
}

async fn shelve(app: &mut Client, base: &Thread, shelf: Shelf) -> ThreadId {
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: base.project.clone(),
            title: Some("Notes".into()),
            model: base.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("additional thread")
    };
    app.command(Command::ThreadShelve {
        thread: thread.id.clone(),
        shelf,
    })
    .await
    .unwrap();
    thread.id
}

fn find<'a>(tree: &'a [Value], key: &str) -> Option<&'a Value> {
    tree.iter().find(|e| e["key"] == key && e["exiting"] != true)
}

async fn desktop(data: &Path, up: &Up, watch: &mut Client, base: &Thread, other: &ProjectId, pm: &ThreadId) {
    let project = &base.project;
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    let done = shelve(&mut app, base, Shelf::Settled).await;
    let later = shelve(
        &mut app,
        base,
        Shelf::Snoozed {
            until: Some(jiff::Timestamp::now().as_millisecond() + 600_000),
        },
    )
    .await;
    app.command(Command::Hub(hub::Command::Reorder {
        projects: vec![project.clone(), other.clone()],
    }))
    .await
    .unwrap();
    let first = format!("orchestrator-{project}");
    let second = format!("orchestrator-{other}");
    let groups = json!([
        {"t":0.2,"type":"move","key":second,"wait_s":60},
        {"t":0.4,"type":"drag","key":first,"to":second,"dur":0.3},
        {"t":1.0,"key":first,"wait_s":60},
        {"t":1.2,"key":"panel-tab-swarm-threads","wait_s":60},
        {"t":1.4,"type":"move","key":"hub-threads-settled","wait_s":60},
        {"t":1.5,"type":"mark","name":"before"},
        {"t":1.7,"key":"hub-threads-settled"},
        {"t":1.9,"type":"move","key":format!("hub-thread-{done}"),"wait_s":60},
        {"t":2.1,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data, up.addr, groups).await;
    let y = |key: &str| find(&before, key).unwrap()["rect"][1].as_f64().unwrap();
    assert!(y(&second) < y(&first));
    for key in ["hub-threads-settled", "hub-threads-idle", "hub-threads-reminder"] {
        assert!(find(&before, key).is_some(), "{key}")
    }
    for id in [&later, &base.id] {
        assert!(find(&before, &format!("hub-thread-{id}")).is_some())
    }
    for id in [&done, pm] {
        assert!(find(&before, &format!("hub-thread-{id}")).is_none())
    }
    assert!(find(&after, &format!("hub-thread-{done}")).is_some());
    hubs(watch, |h| {
        h.get(other).is_some_and(|p| p.rank == Some(0)) && h.get(project).is_some_and(|p| p.rank == Some(1))
    })
    .await;
    println!("The desktop reordered both swarms, grouped idle and reminder threads and unfolded Settled.");
    // Let the other project wake automatically on the pending message.
    app.command(Command::Hub(hub::Command::Configure {
        project: other.clone(),
        settings: Settings {
            coalesce_ms: Some(0),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let h = hubs(watch, |h| {
        h.get(other)
            .is_some_and(|p| p.wakes.first().is_some_and(|w| w.state == WakeState::Done))
    })
    .await;
    let target = h.get(other).unwrap();
    assert_eq!(target.wakes.len(), 1);
    assert_eq!(target.wakes[0].events, 1);
    assert!(target.pending.is_empty());
    let recipient = target.pm.as_ref().unwrap();
    let log = snapshot(&mut app, recipient).await;
    let wake = log
        .items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::UserMessage { text, .. } if text.contains("Release 105")))
        .unwrap();
    let reply = log
        .items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }) && i.run == wake.run)
        .unwrap();
    let turn = format!("turn-{}", wake.run.as_ref().unwrap());
    let row = format!("row-{}", reply.id);
    let script = json!([
        {"t":0.2,"key":second,"wait_s":60},
        {"t":0.4,"type":"move","key":turn,"wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.7,"type":"drag","key":"hub-split-grip","dx":60,"dur":0.25},
        {"t":1.2,"key":"hub-filter-All activity","wait_s":60},
        {"t":1.5,"type":"move","key":row,"wait_s":60},
        {"t":1.8,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data, up.addr, script).await;
    assert!(find(&before, &turn).is_some() && find(&before, &row).is_none());
    assert!(find(&after, &row).is_some() && find(&after, &format!("wake-{}", wake.id)).is_some());
    let width = |tree: &[Value]| find(tree, "hub-chat").unwrap()["rect"][2].as_f64().unwrap();
    assert!(width(&before) - width(&after) > 45.);
    println!("The PM chat shrank as the overview grew. All activity revealed the background reply.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Git, OpenCode and the e2e gateway"]
async fn delegate_exchange_and_read_the_swarm_page() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("alpha");
    git(&root, &["init", "-q", "-b", "main", "alpha"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "Initial"]);
    let (up, mut app, base) = gateway_thread(&data, &repo).await;
    let commander = data.join("commander");
    let mut watch = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    watch.request(Request::SubscribeHub).await.unwrap();
    let model = base.model.as_deref().unwrap();
    // Distinct provider IDs catch either worker falling back to its PM's model.
    let endpoint = gateway().expect("gateway");
    let builder = add_named_gateway(up.addr, &commander, &mut app, &endpoint, "Build gateway").await;
    let reviewer = add_named_gateway(up.addr, &commander, &mut app, &endpoint, "Review gateway").await;
    let pm = enable(&mut app, &mut watch, &base.project, model, &builder, &reviewer).await;
    let beta = root.join("beta");
    std::fs::create_dir(&beta).unwrap();
    let Reply::Project { project: other } = app
        .command(Command::ProjectAdd {
            path: beta.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("second project")
    };
    let mut peer = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    enable(&mut peer, &mut watch, &other.id, model, &builder, &reviewer).await;
    exchange(&mut app, &mut watch, &pm, &base.project, &other.id).await;
    launch(
        &mut app,
        &mut watch,
        &pm,
        &base.project,
        &repo,
        &builder,
        &reviewer,
    )
    .await;
    desktop(&data, &up, &mut watch, &base, &other.id, &pm).await;
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, Git, OpenCode and the e2e gateway"]
async fn rename_one_of_two_worktrees_from_its_swarm_title() {
    use ftll_protocol::sidebar::{ProjectColor, ProjectIcon};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("alpha");
    let beta = root.join("beta");
    git(&root, &["init", "-q", "-b", "main", "alpha"]);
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
    git(&repo, &["worktree", "add", "-qb", "docs", beta.to_str().unwrap()]);
    let (up, mut app, base) = gateway_thread(&data, &repo).await;
    let first = format!("project-header-{}", base.project);
    let add = json!([
        {"t":0.1,"type":"move","key":first,"wait_s":60},
        {"t":0.2,"type":"mark","name":"before"},
        {"t":0.3,"key":"add-project","wait_s":60},
        {"t":0.5,"type":"file-dialog","path":beta},
        {"t":0.8,"type":"mark","name":"after"}
    ]);
    let (before, _) = run_desktop(&data, up.addr, add).await;
    assert!(find(&before, &first).is_some());
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("projects after Add project")
    };
    let other = projects
        .iter()
        .find(|p| Path::new(&p.path) == beta)
        .expect("linked worktree from desktop picker");
    assert_ne!(other.id, base.project);
    super::swarm_ui::start_lead(&mut app, &base).await;
    let second = format!("project-header-{}", other.id);
    let script = json!([
        {"t":0.1,"type":"move","key":second,"wait_s":60},
        {"t":0.2,"type":"move","key":first,"wait_s":60},
        {"t":0.3,"type":"mark","name":"before"},
        {"t":0.4,"key":format!("orchestrator-{}",base.project),"wait_s":60},
        {"t":0.6,"key":"hub-edit-identity","wait_s":60},
        {"t":0.7,"focus_key":"identity-name","wait_s":60},
        {"t":0.8,"type":"key","cmd":true,"name":"a"},
        {"t":0.9,"type":"type","text":"Handbook","every":0.003},
        {"t":1.1,"key":"identity-web","wait_s":60},
        {"t":1.2,"key":"identity-color-mint","wait_s":60},
        {"t":1.3,"key":"identity-save","wait_s":60},
        {"t":1.6,"type":"move","key":"hub-edit-identity","wait_s":60},
        {"t":1.8,"key":format!("project-menu-{}",other.id),"wait_s":60},
        {"t":2.0,"key":"menu-project-identity","wait_s":60},
        {"t":2.1,"key":"identity-edit","wait_s":60},
        {"t":2.2,"focus_key":"identity-name","wait_s":60},
        {"t":2.3,"type":"key","cmd":true,"name":"a"},
        {"t":2.4,"type":"type","text":"Release","every":0.003},
        {"t":2.6,"key":"identity-document","wait_s":60},
        {"t":2.7,"key":"identity-color-coral","wait_s":60},
        {"t":2.8,"key":"identity-save","wait_s":60},
        {"t":3.0,"type":"move","key":second,"wait_s":60},
        {"t":3.3,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(&data, up.addr, script).await;
    for (key, old, new) in [(&first, "alpha", "Handbook"), (&second, "beta", "Release")] {
        assert!(
            find(&before, key).unwrap()["label"]
                .as_str()
                .unwrap()
                .starts_with(old)
        );
        assert!(
            find(&after, key).unwrap()["label"]
                .as_str()
                .unwrap()
                .starts_with(new)
        );
    }
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("projects")
    };
    for (id, folder, name, icon, color) in [
        (
            &base.project,
            &repo,
            "Handbook",
            ProjectIcon::Web,
            ProjectColor::Mint,
        ),
        (
            &other.id,
            &beta,
            "Release",
            ProjectIcon::Docs,
            ProjectColor::Coral,
        ),
    ] {
        let p = projects.iter().find(|p| &p.id == id).unwrap();
        assert_eq!(p.name, name);
        assert_eq!(p.sidebar.icon, Some(icon));
        assert_eq!(p.sidebar.color, Some(color));
        assert_eq!(Path::new(&p.path), folder);
    }
    println!(
        "The desktop kept both linked worktrees. The swarm title and project menu saved separate names, icons and colors without moving either folder."
    );
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn the_project_lead_grooms_old_and_urgent_tasks() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, base) = gateway_thread(data.path(), folder.path()).await;
    let lead = super::swarm_ui::start_lead(&mut app, &base).await;
    for (title, label, priority) in [
        ("Archive notes", "api-docs", 2),
        ("Review release", "api_docs", 0),
        ("New arrival", "api-docs", 0),
    ] {
        app.command(Command::Board(board::Command::TaskCreate {
            project: base.project.clone(),
            title: title.into(),
            body: String::new(),
            priority: Some(priority),
            labels: vec![label.into()],
            depends_on: vec![],
            artifacts: vec![],
        }))
        .await
        .unwrap();
    }
    drop(app);
    up.stop();
    // Age only the two fixtures. The fresh urgent task must stay off the list.
    {
        let db = ftll_store::Store::open(&data.path().join("commander/commander.sqlite"), &[]).unwrap();
        for (seq, days) in [(1, 16), (2, 8)] {
            let updated = ftll_store::now() - days * 86_400_000_i64;
            assert_eq!(
                db.conn()
                    .execute(
                        "UPDATE board_tasks SET updated=?1 WHERE project=?2 AND seq=?3",
                        (updated, base.project.as_str(), seq)
                    )
                    .unwrap(),
                1
            );
        }
    }
    let up = Up::start_with(data.path(), |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file");
    })
    .unwrap();
    let mut app = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    super::home_online(&mut app).await;
    snapshot(&mut app, &lead).await;
    let prompt = r#"Call only ftll_project_hub once with exactly {"action":"groom_board"}. Do not apply any changes. Reply only with done."#;
    gateway_tool_turn(&mut app, &lead, prompt, &["ftll_project_hub"]).await;
    let log = snapshot(&mut app, &lead).await;
    let result = log
        .items
        .iter()
        .find_map(|item| match &item.body {
            TurnItemBody::Tool {
                name,
                input,
                output: Some(out),
                ..
            } if name.ends_with("project_hub") && input["action"] == "groom_board" => Some(out),
            _ => None,
        })
        .expect("recorded groom_board result");
    let reply: Value = serde_json::from_str(result).unwrap_or_else(|e| panic!("groom_board {e}: {result}"));
    let suggestions = reply["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 3, "{suggestions:?}");
    for expected in [
        json!({"kind":"stale","task":1,"title":"Archive notes","days":16}),
        json!({"kind":"reprioritize","task":2,"title":"Review release","priority":0,"suggested":2,"days":8}),
        json!({"kind":"merge_label","from":"api_docs","into":"api-docs","tasks":1,"how":"exact"}),
    ] {
        assert!(suggestions.contains(&expected), "{suggestions:?}");
    }
    println!(
        "The gateway lead saw stale, reprioritize and merge_label suggestions. The new urgent task was left alone."
    );
    up.stop();
}
