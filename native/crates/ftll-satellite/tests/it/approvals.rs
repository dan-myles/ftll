use std::time::Duration;

use ftll_protocol::RunId;
use ftll_protocol::{
    ApprovalDecision, Command, ErrorCode, ItemStatus, Project, Reply, Request, RuntimeMode, StreamItem,
    Thread, ThreadSnapshot,
};
use ftll_testkit::{Client, Daemon, approval};

async fn thread_in(client: &mut Client, folder: &std::path::Path) -> Thread {
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("the folder is added")
    };
    create_thread(client, &project).await
}

async fn create_thread(client: &mut Client, project: &Project) -> Thread {
    match client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

async fn send(client: &mut Client, thread: &Thread, text: &str) -> RunId {
    let sent = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await;
    let Ok(Reply::MessageSent { run, .. }) = sent else {
        panic!("message.send starts a run, got {sent:?}")
    };
    // Let the backend's request land.
    tokio::time::sleep(Duration::from_millis(100)).await;
    run
}

/// A fresh connection's view of `thread`.
async fn snapshot(daemon: &Daemon, thread: &Thread) -> ThreadSnapshot {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match client.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a snapshot, got {other:?}"),
    }
}

fn approve(thread: &Thread, decision: ApprovalDecision) -> Command {
    Command::ApprovalRespond {
        thread: thread.id.clone(),
        approval: "per_1".into(),
        decision,
    }
}

fn ask(id: &str, resource: &str, subagent: bool) -> ftll_backend::BackendEvent {
    let mut body = approval(None);
    if let ftll_protocol::TurnItemBody::ApprovalRequest {
        approval,
        resources,
        subagent: by,
        ..
    } = &mut body
    {
        *approval = id.into();
        *resources = vec![resource.into()];
        *by = subagent.then(|| "general".into());
    }
    ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::Item {
            parent: None,
            key: format!("approval:{id}"),
            status: ItemStatus::Running,
            body,
        },
    }
}

fn cards(snapshot: &ThreadSnapshot) -> Vec<(String, ItemStatus)> {
    snapshot
        .items
        .iter()
        .filter_map(|item| Some((item.body.request()?.to_string(), item.status)))
        .collect()
}

// Review 1, item 3: always allow is a thread rule FTLL keeps and matches.
#[tokio::test]
async fn always_allow_lets_later_and_waiting_requests_it_covers_through_in_that_thread_only() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_1", "git push", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_waiting", "git push origin", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Always)).await,
        Ok(Reply::Accepted)
    );
    daemon
        .orchestrator
        .on_backend(vec![
            ask("per_later", "git push --tags", false),
            ask("per_other", "rm x", false),
        ])
        .await;
    daemon.orchestrator.replies_done().await;

    let grant = ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: "git push *".into(),
    };
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        after.thread.grants,
        std::slice::from_ref(&grant),
        "the thread shows what it allows"
    );
    let mut answered = daemon.backend.answered.lock().unwrap().clone();
    answered.sort();
    assert_eq!(
        answered,
        ["per_1 Always", "per_later Once", "per_waiting Once"],
        "the waiting card and the later request it covers go through, in any order; `rm x` doesn't"
    );
    assert_eq!(
        cards(&after),
        [
            ("per_1".to_owned(), ItemStatus::Completed),
            ("per_waiting".to_owned(), ItemStatus::Completed),
            ("per_other".to_owned(), ItemStatus::Running)
        ]
    );

    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        unreachable!()
    };
    let sibling = create_thread(&mut client, &project).await;
    assert!(
        snapshot(&daemon, &sibling).await.thread.grants.is_empty(),
        "grants stay in their thread"
    );
}

// Review 3 follow-up: a revoked grant asks again from the next request.
#[tokio::test]
async fn a_revoked_grant_asks_again_from_the_next_request() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_1", "git push", false)])
        .await;
    client
        .command(approve(&thread, ApprovalDecision::Always))
        .await
        .unwrap();
    let grant = ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: "git push *".into(),
    };
    let revoke = Command::ThreadGrantRevoke {
        thread: thread.id.clone(),
        grant: grant.clone(),
    };
    assert_eq!(client.command(revoke.clone()).await, Ok(Reply::Accepted));
    assert_eq!(
        client.command(revoke).await,
        Ok(Reply::Accepted),
        "again changes nothing"
    );
    daemon
        .orchestrator
        .on_backend(vec![ask("per_2", "git push --tags", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert!(after.thread.grants.is_empty());
    assert_eq!(*daemon.backend.answered.lock().unwrap(), ["per_1 Always"]);
    assert_eq!(
        cards(&after),
        [
            ("per_1".to_owned(), ItemStatus::Completed),
            ("per_2".to_owned(), ItemStatus::Running)
        ]
    );
}

/// OpenCode config of the project's own: any at all is enough, here an empty `opencode.json`.
fn with_config(folder: &std::path::Path) {
    std::fs::write(folder.join("opencode.json"), "{}").unwrap();
}

fn trust(project: &Project, trust: ftll_protocol::ProjectTrust) -> Command {
    Command::ProjectTrustSet {
        project: project.id.clone(),
        trust,
    }
}

async fn project_at(client: &mut Client, folder: &std::path::Path) -> Project {
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add")
    };
    project
}

fn create(project: &Project) -> Command {
    Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
    }
}

// Review 5: a project with OpenCode config of its own waits for the user's choice, once per
// project: trust the folder, or run it without its config. Instructions alone need no choice.
#[tokio::test]
async fn a_project_with_its_own_opencode_config_waits_for_the_users_choice() {
    use ftll_protocol::{ErrorCode, ProjectTrust};
    let data = tempfile::tempdir().unwrap();
    let (plain, trusted, without) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    with_config(trusted.path());
    with_config(without.path());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;

    std::fs::write(plain.path().join("AGENTS.md"), "instructions").unwrap();
    let project = project_at(&mut client, plain.path()).await;
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("a project without config needs no choice")
    };
    assert!(thread.project_config);

    let project = project_at(&mut client, trusted.path()).await;
    let refused = client.command(create(&project)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Untrusted);
    assert!(
        refused
            .message
            .ends_with("FTLL's modes cover the agent's tool actions, not what this config runs."),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains('\u{2014}'), "no em dash");
    assert_eq!(
        *daemon.backend.project_config.lock().unwrap(),
        [true],
        "no session started"
    );
    client
        .command(trust(&project, ProjectTrust::Trusted))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("trusted")
    };
    assert!(thread.project_config, "its config runs");

    let project = project_at(&mut client, without.path()).await;
    client
        .command(trust(&project, ProjectTrust::WithoutProjectConfig))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("run without its config")
    };
    assert!(!thread.project_config, "runs without the project's config");
    assert_eq!(
        *daemon.backend.project_config.lock().unwrap(),
        [true, true, false]
    );

    let projects = match client.command(Command::ProjectList).await {
        Ok(Reply::Projects { projects }) => projects,
        other => panic!("{other:?}"),
    };
    let trusts: Vec<ProjectTrust> = projects.iter().map(|p| p.trust).collect();
    assert!(trusts.contains(&ProjectTrust::Trusted) && trusts.contains(&ProjectTrust::WithoutProjectConfig));
}

// Review 5: config can appear after a thread started; its next prompt waits for the choice.
#[tokio::test]
async fn config_added_to_a_project_later_holds_its_next_prompt_for_the_choice() {
    use ftll_protocol::{ErrorCode, ProjectTrust};
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project_at(&mut client, folder.path()).await;
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("thread.create")
    };
    with_config(folder.path());
    let message = |text: &str| Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let refused = client.command(message("go")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Untrusted);
    assert!(
        daemon.backend.sent.lock().unwrap().is_empty(),
        "nothing reached the agent"
    );

    client
        .command(trust(&project, ProjectTrust::WithoutProjectConfig))
        .await
        .unwrap();
    let refused = client.command(message("again")).await.unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "this thread reads the config; a new one won't"
    );
    assert!(refused.message.ends_with("Start a new thread to keep going."));

    client
        .command(trust(&project, ProjectTrust::Trusted))
        .await
        .unwrap();
    assert!(client.command(message("now")).await.is_ok(), "trusted: it goes");
}

#[tokio::test]
async fn managed_policy_caps_defaults_and_stops_existing_threads_until_lowered() {
    use ftll_satellite::approvals::managed;
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let policy = data.path().join("policy.json");
    assert_eq!(managed::read(&policy).await.unwrap(), None);
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let full = Command::DefaultRuntimeModeSet {
        mode: RuntimeMode::FullAccess,
    };
    assert_eq!(client.command(full.clone()).await, Ok(Reply::Accepted));
    let old = thread_in(&mut client, folder.path()).await;
    assert_eq!(old.runtime_mode, RuntimeMode::FullAccess);
    drop(client);
    daemon.stop();

    std::fs::write(
        &policy,
        r#"{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto","oops":1}}"#,
    )
    .unwrap();
    assert!(managed::read(&policy).await.is_err());
    std::fs::write(
        &policy,
        r#"{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto-accept-edits"}}"#,
    )
    .unwrap();
    let options = ftll_satellite::manage::Options {
        max_runtime_mode: managed::read(&policy).await.unwrap(),
        ..Default::default()
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let new = thread_in(&mut client, folder.path()).await;
    assert_eq!(new.runtime_mode, RuntimeMode::AutoAcceptEdits);
    let set = |mode| Command::ThreadRuntimeModeSet {
        thread: old.id.clone(),
        mode,
    };
    let prompt = || Command::MessageSend {
        thread: old.id.clone(),
        text: "hello".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let fork = Command::ThreadFork {
        thread: old.id.clone(),
        item: None,
    };
    let side_chat = Command::ThreadSideChat {
        thread: old.id.clone(),
    };
    for command in [full, set(RuntimeMode::Auto), prompt(), fork, side_chat] {
        let error = client.command(command).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
        assert!(error.message.contains("auto-accept-edits"));
    }
    let before = snapshot(&daemon, &old).await;
    assert!(before.items.is_empty());
    assert_eq!(before.thread.runtime_mode, RuntimeMode::FullAccess);
    assert_eq!(
        client.command(set(RuntimeMode::ApprovalRequired)).await,
        Ok(Reply::Accepted)
    );
    assert!(matches!(
        client.command(prompt()).await,
        Ok(Reply::MessageSent { .. })
    ));
}
