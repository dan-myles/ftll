//! Transcript items through the daemon on a scripted backend: a child session's work points at its
//! subagent item, and items carry when they started and stopped.

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{Command, Event, ItemStatus, Reply, Request, StreamItem, TurnItem, TurnItemBody};
use ftll_testkit::{Client, Daemon};

async fn run(text: &str) -> Vec<TurnItem> {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add returns a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create returns a thread")
    };
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Thread(_)));
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();

    let mut items: Vec<TurnItem> = Vec::new();
    loop {
        let StreamItem::Event(record) = client.next_item().await else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } => match items.iter_mut().find(|i| i.id == item.id) {
                Some(slot) => *slot = item,
                None => items.push(item),
            },
            Event::RunFinished { .. } => break,
            _ => {}
        }
    }
    items
}

#[tokio::test]
async fn a_child_item_points_at_its_subagent_and_items_are_timed() {
    let items = run("use a subagent").await;
    let card = items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::Subagent { .. }))
        .expect("the subagent item");
    let child = items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::Tool { name, .. } if name == "read"))
        .expect("the child's read");
    assert_eq!(
        child.parent.as_ref(),
        Some(&card.id),
        "the child's parent key became the card's id"
    );
    assert_eq!(card.parent, None);
    assert_eq!(card.status, ItemStatus::Completed);
    for item in &items {
        let (Some(started), Some(ended)) = (item.started_at, item.ended_at) else {
            panic!("{:?} is timed", item.body)
        };
        assert!(ended >= started);
    }
}

#[tokio::test]
async fn a_child_reported_before_its_card_gets_its_parent_once_the_card_lands() {
    let items = run("use a subagent, orphan").await;
    let card = items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::Subagent { .. }))
        .expect("the subagent item");
    let child = items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::Tool { name, .. } if name == "read"))
        .expect("the child's read");
    assert_eq!(child.status, ItemStatus::Completed);
    assert_eq!(
        child.parent.as_ref(),
        Some(&card.id),
        "a later upsert resolved the parent"
    );
    assert!(child.ordinal < card.ordinal, "the child kept its place");
}

/// Review M3: a parent the backend corrects (an exact binding replacing a guess from the title)
/// replaces the one stored, rather than the first guess sticking forever.
#[tokio::test]
async fn a_corrected_parent_replaces_the_guessed_one() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add returns a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create returns a thread")
    };
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    let session = SessionId("ses_0".into());
    let item = |key: &str, parent: Option<&str>| BackendEvent {
        session: session.clone(),
        run: None,
        kind: BackendEventKind::Item {
            key: key.into(),
            status: ItemStatus::Running,
            body: TurnItemBody::Tool {
                name: "read".into(),
                input: serde_json::json!({}),
                output: None,
                images: vec![],
                metadata: serde_json::Value::Null,
            },
            parent: parent.map(Into::into),
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![
            item("one", None),
            item("two", None),
            item("work", Some("one")),
            item("work", Some("two")),
            item("work", Some("not-yet-known")),
        ])
        .await;
    let t = thread.id.clone();
    let (two, work) = daemon
        .orchestrator
        .read(move |store| (store.slot(&t, "two").unwrap(), store.slot(&t, "work").unwrap()))
        .await;
    assert_eq!(
        work.expect("the work's slot").parent,
        Some(two.expect("the second card's slot").id),
        "the correction replaced the guess, and an unknown key left it alone"
    );
    daemon.stop();
}

/// Re-review 3, item 3, through the real mapper and daemon: a corrected child stays with its card
/// when the card guessed first finishes late.
#[tokio::test]
async fn a_late_guessed_card_never_moves_a_corrected_child_back() {
    use ftll_opencode::mapper::Mapper;
    use serde_json::json;
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add returns a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create returns a thread")
    };
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    let mut mapper = Mapper::default();
    let ev = |kind: &str, data: serde_json::Value| json!({ "type": kind, "data": data });
    for event in [
        ev(
            "session.tool.input.started",
            json!({"sessionID": "ses_0", "id": "guess", "name": "subagent"}),
        ),
        ev(
            "session.tool.called",
            json!({"sessionID": "ses_0", "id": "guess", "input": {"description": "review", "prompt": "read"}}),
        ),
        ev(
            "session.created",
            json!({"sessionID": "child", "parentID": "ses_0", "title": "review"}),
        ),
        ev(
            "session.tool.input.started",
            json!({"sessionID": "child", "id": "work", "name": "read"}),
        ),
        ev(
            "session.tool.input.started",
            json!({"sessionID": "ses_0", "id": "exact", "name": "subagent"}),
        ),
        ev(
            "session.tool.called",
            json!({"sessionID": "ses_0", "id": "exact", "input": {"description": "review", "prompt": "read"}}),
        ),
        ev(
            "session.tool.progress",
            json!({"sessionID": "ses_0", "id": "exact", "metadata": {"sessionID": "child"}}),
        ),
        ev(
            "session.tool.called",
            json!({"sessionID": "child", "id": "work", "input": {"path": "README.md"}}),
        ),
        ev(
            "session.tool.success",
            json!({"sessionID": "ses_0", "id": "guess", "content": []}),
        ),
        ev(
            "session.tool.success",
            json!({"sessionID": "child", "id": "work", "content": [{"type": "text", "text": "read"}]}),
        ),
    ] {
        daemon.orchestrator.on_backend(mapper.map(&event)).await;
    }
    let t = thread.id.clone();
    let (exact, work) = daemon
        .orchestrator
        .read(move |store| {
            (
                store.slot(&t, "tool:exact").unwrap().unwrap(),
                store.slot(&t, "child/tool:work").unwrap().unwrap(),
            )
        })
        .await;
    daemon.stop();
    assert_eq!(
        work.parent,
        Some(exact.id),
        "the child stayed with the card its call named"
    );
}

/// Seed 9585: a shell's streamed output and a later update without output landed in one batch;
/// the update was merged against the item as it was before the output, and the output was lost.
#[tokio::test]
async fn output_streamed_in_the_same_batch_survives_a_sparse_update() {
    let items = run("run a shell").await;
    let shell = items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::CommandExecution { .. }))
        .expect("the shell");
    assert!(
        matches!(&shell.body, TurnItemBody::CommandExecution { output: Some(output), .. } if output == "README.md\n"),
        "{:?}",
        shell.body
    );
}

/// Review 8, finding 3: the parent's run ending doesn't close the card of a background subagent
/// still working; the backend closes it when the child ends.
#[tokio::test]
async fn a_background_card_stays_running_after_its_parents_run_ends() {
    use ftll_opencode::{held::HeldStore, mapper::Mapper};
    use ftll_protocol::{Command, RunOutcome};
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add returns a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create returns a thread")
    };
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    let mut mapper = Mapper::for_root("ses_0", HeldStore::default());
    let mut batch = Vec::new();
    for (kind, data) in [
        (
            "session.tool.input.started",
            json!({"sessionID": "ses_0", "id": "first", "name": "subagent"}),
        ),
        (
            "session.tool.called",
            json!({"sessionID": "ses_0", "id": "first", "input": {"agent": "explore", "description": "first", "prompt": "work"}}),
        ),
        (
            "session.tool.progress",
            json!({"sessionID": "ses_0", "id": "first", "metadata": {"sessionID": "child", "status": "running"}}),
        ),
        (
            "session.tool.success",
            json!({"sessionID": "ses_0", "id": "first", "metadata": {"sessionID": "child", "status": "running"},
                   "content": [{"type": "text", "text": "working in the background"}]}),
        ),
    ] {
        batch.extend(mapper.map(&json!({ "type": kind, "data": data })));
    }
    daemon.orchestrator.on_backend(batch).await;
    let mut end: Vec<BackendEvent> = mapper
        .ended(&RunOutcome::Completed)
        .into_iter()
        .map(|kind| BackendEvent {
            session: SessionId("ses_0".into()),
            run: None,
            kind,
        })
        .collect();
    end.push(BackendEvent {
        session: SessionId("ses_0".into()),
        run: None,
        kind: BackendEventKind::RunFinished {
            outcome: RunOutcome::Completed,
        },
    });
    daemon.orchestrator.on_backend(end).await;
    let orchestrator = daemon.orchestrator.clone();
    let card = || {
        let t = thread.id.clone();
        let orchestrator = orchestrator.clone();
        async move {
            orchestrator
                .read(move |store| {
                    let slot = store.slot(&t, "tool:first").unwrap().unwrap();
                    store.item(&slot.id).unwrap().unwrap()
                })
                .await
        }
    };
    let item = card().await;
    assert!(matches!(item.body, TurnItemBody::Subagent { .. }));
    assert_eq!(item.status, ItemStatus::Running, "the child still runs: {item:?}");
    assert_eq!(item.ended_at, None);
    // The child fails: its card says so.
    let failed = mapper.map(&json!({ "type": "session.execution.failed",
        "data": { "sessionID": "child", "error": { "message": "provider failed" } } }));
    daemon.orchestrator.on_backend(failed).await;
    let item = card().await;
    daemon.stop();
    assert_eq!(item.status, ItemStatus::Failed, "{item:?}");
    assert!(item.ended_at.is_some());
}
