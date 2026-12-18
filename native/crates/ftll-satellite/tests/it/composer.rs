//! The composer's commands through the protocol, on a scripted backend: queue and steer while a
//! run goes, the queue's edits, attachments, the thread's model, `/clear`, rewind, models and
//! file search.

use ftll_backend::PromptFile;
use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    Attachment, AttachmentKind, Command, ErrorCode, Event, QueuedId, Reply, Request, RunOutcome, StreamItem,
    Thread, ThreadSnapshot, TurnItemBody, TurnItemId,
};
use ftll_testkit::{Client, Daemon};

struct Setup {
    daemon: Daemon,
    client: Client,
    thread: Thread,
    folder: tempfile::TempDir,
    _data: tempfile::TempDir,
}

async fn setup() -> Setup {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = match client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    };
    let thread = match client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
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
    Setup {
        daemon,
        client,
        thread,
        folder,
        _data: data,
    }
}

fn send(thread: &Thread, text: &str, delivery: Delivery) -> Command {
    Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery,
    }
}

/// Stream events until `stop` says so, returning all of them.
async fn events_until(client: &mut Client, mut stop: impl FnMut(&Event) -> bool) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        if let StreamItem::Event(record) = client.next_item().await {
            let done = stop(&record.event);
            seen.push(record.event);
            if done {
                return seen;
            }
        }
    }
}

fn user_texts(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ItemUpserted { item } => match &item.body {
                TurnItemBody::UserMessage { text, .. } => Some(text.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

async fn snapshot(addr: std::net::SocketAddr, thread: &Thread) -> ThreadSnapshot {
    let mut fresh = Client::connect(addr).await;
    fresh
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match fresh.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a snapshot, got {other:?}"),
    }
}

#[tokio::test]
async fn a_restart_excludes_new_work_only_after_the_last_turn_finishes() {
    use futures_util::FutureExt;

    let mut s = setup().await;
    let admission = ftll_satellite::update::Admission::new(&s.daemon.orchestrator, None);
    let gate = &s.daemon.orchestrator.gate;
    let starting = gate.admit().await;
    assert_eq!(
        admission.try_idle().await.unwrap_err(),
        (0, 0),
        "a start is in flight"
    );
    drop(starting);
    s.client
        .command(send(&s.thread, "hang", Delivery::Queue))
        .await
        .unwrap();
    assert_eq!(admission.try_idle().await.unwrap_err(), (1, 0));
    s.daemon.backend.complete(&s.daemon.backend.last_session());
    events_until(&mut s.client, |event| matches!(event, Event::RunFinished { .. })).await;
    let closed = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            if let Ok(guard) = admission.try_idle().await {
                break guard;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("turn drained");
    let mut next = std::pin::pin!(gate.admit());
    assert!(next.as_mut().now_or_never().is_none(), "closed through handover");
    drop(closed);
    assert!(
        next.now_or_never().is_some(),
        "a failed handover reopens admission"
    );
}

#[tokio::test]
async fn a_queued_message_is_sent_when_the_run_completes() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    client
        .command(send(&thread, "hang", Delivery::Queue))
        .await
        .unwrap();
    let queued = client
        .command(send(&thread, "second", Delivery::Queue))
        .await
        .unwrap();
    assert!(matches!(queued, Reply::MessageQueued { .. }), "got {queued:?}");
    assert_eq!(snapshot(daemon.addr, &thread).await.queue.len(), 1);

    daemon.backend.complete(&daemon.backend.last_session());
    let mut finished = 0;
    let events = events_until(&mut client, |e| {
        if matches!(e, Event::RunFinished { .. }) {
            finished += 1;
        }
        finished == 2
    })
    .await;
    assert_eq!(user_texts(&events), ["hang", "second"]);
    assert!(events.iter().any(|e| matches!(e, Event::QueueRemoved { .. })));
    assert_eq!(*daemon.backend.sent.lock().unwrap(), ["hang", "second"]);
    assert!(snapshot(daemon.addr, &thread).await.queue.is_empty());
}

#[tokio::test]
async fn a_steered_message_reaches_the_agent_in_the_running_run() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    let run = match client.command(send(&thread, "hang", Delivery::Queue)).await {
        Ok(Reply::MessageSent { run, .. }) => run,
        other => panic!("expected a run, got {other:?}"),
    };
    let steered = client
        .command(send(&thread, "also check the tests", Delivery::Steer))
        .await;
    assert_eq!(steered, Ok(Reply::Accepted));
    assert_eq!(
        *daemon.backend.sent.lock().unwrap(),
        ["hang", "also check the tests"]
    );
    let events = events_until(&mut client, |e| {
        matches!(e, Event::ItemUpserted { item } if matches!(&item.body, TurnItemBody::UserMessage { text, .. } if text == "also check the tests"))
    })
    .await;
    let Some(Event::ItemUpserted { item }) = events.last() else {
        unreachable!()
    };
    assert_eq!(item.run.as_ref(), Some(&run), "the steer joins the running run");
}

#[tokio::test]
async fn the_queue_can_be_edited_reordered_emptied_and_sent_now() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    client
        .command(send(&thread, "hang", Delivery::Queue))
        .await
        .unwrap();
    let mut ids: Vec<QueuedId> = Vec::new();
    for text in ["a", "b", "c"] {
        match client.command(send(&thread, text, Delivery::Queue)).await {
            Ok(Reply::MessageQueued { id }) => ids.push(id),
            other => panic!("expected queued, got {other:?}"),
        }
    }
    let ok = |result: Result<Reply, ftll_protocol::RpcError>| assert_eq!(result, Ok(Reply::Accepted));
    ok(client
        .command(Command::QueueUpdate {
            thread: thread.id.clone(),
            id: ids[0].clone(),
            text: "a, edited to hang".into(),
        })
        .await);
    ok(client
        .command(Command::QueueMove {
            thread: thread.id.clone(),
            id: ids[2].clone(),
            to: 0,
        })
        .await);
    ok(client
        .command(Command::QueueRemove {
            thread: thread.id.clone(),
            id: ids[1].clone(),
        })
        .await);
    let texts: Vec<String> = snapshot(daemon.addr, &thread)
        .await
        .queue
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts, ["c", "a, edited to hang"]);

    // Sending a queued message now steers it into the running run.
    ok(client
        .command(Command::QueueSendNow {
            thread: thread.id.clone(),
            id: ids[0].clone(),
        })
        .await);
    assert_eq!(
        *daemon.backend.sent.lock().unwrap(),
        ["hang", "a, edited to hang"]
    );
    let texts: Vec<String> = snapshot(daemon.addr, &thread)
        .await
        .queue
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts, ["c"]);

    let gone = client
        .command(Command::QueueRemove {
            thread: thread.id.clone(),
            id: ids[1].clone(),
        })
        .await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn attachments_reach_the_backend_and_the_transcript_names_them() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder,
        _data,
    } = setup().await;
    std::fs::write(folder.path().join("notes.txt"), "secret").unwrap();
    std::fs::create_dir(folder.path().join("docs")).unwrap();
    let command = Command::MessageSend {
        thread: thread.id.clone(),
        text: "read these".into(),
        attachments: vec![
            Attachment::Path { path: "docs".into() },
            Attachment::Inline {
                name: "shot.png".into(),
                mime: "image/png".into(),
                data: vec![137, 80, 78, 71].into(),
            },
            Attachment::Path {
                path: "notes.txt".into(),
            },
            // `$` skills (U6)
            Attachment::Skill {
                id: "skl_pdf".into(),
                name: "pdf".into(),
            },
        ],
        delivery: Delivery::Queue,
    };
    client.command(command).await.unwrap();
    let prompt = daemon.backend.sent_prompts.lock().unwrap()[0].1.clone();
    assert_eq!(prompt.skills, ["skl_pdf"], "the skill loads with the message");
    assert_eq!(
        prompt.files,
        [
            PromptFile::Bytes {
                name: "shot.png".into(),
                mime: "image/png".into(),
                data: vec![137, 80, 78, 71].into(),
            },
            PromptFile::Bytes {
                name: "notes.txt".into(),
                mime: "text/plain".into(),
                data: b"secret".to_vec().into(),
            },
        ],
        "a mentioned file is read in the project and goes as bytes"
    );

    let events = events_until(&mut client, |e| matches!(e, Event::RunFinished { .. })).await;
    let (item, metas) = events
        .iter()
        .find_map(|e| match e {
            Event::ItemUpserted { item } => match &item.body {
                TurnItemBody::UserMessage { attachments, .. } => Some((item.id.clone(), attachments.clone())),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    let shown: Vec<(&str, AttachmentKind)> = metas.iter().map(|a| (a.name.as_str(), a.kind)).collect();
    assert_eq!(
        shown,
        [
            ("shot.png", AttachmentKind::Image),
            ("notes.txt", AttachmentKind::File),
            ("pdf", AttachmentKind::Skill),
            ("docs/", AttachmentKind::Path)
        ],
        "what went, files in the order their bytes are kept, then folders"
    );

    // The transcript names attachments; their bytes come one at a time, on
    // request, for a preview.
    let snapshot = snapshot(daemon.addr, &thread).await;
    let line = serde_json::to_string(&snapshot).unwrap();
    assert!(!line.contains("c2VjcmV0"), "no attachment bytes in a snapshot");
    let read = |position| Command::AttachmentRead {
        thread: thread.id.clone(),
        item: item.clone(),
        position,
    };
    match client.command(read(1)).await {
        Ok(Reply::Attachment { attachment }) => {
            assert_eq!(attachment.name, "notes.txt");
            assert_eq!(attachment.mime, "text/plain");
            assert_eq!(attachment.data.as_ref(), b"secret", "kept after delivery");
        }
        other => panic!("expected the attachment, got {other:?}"),
    }
    assert_eq!(
        client.command(read(3)).await.unwrap_err().code,
        ErrorCode::NotFound,
        "a folder went by name; it has no bytes"
    );

    let missing = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "x".into(),
            attachments: vec![Attachment::Path {
                path: "nope.txt".into(),
            }],
            delivery: Delivery::Queue,
        })
        .await;
    assert_eq!(missing.unwrap_err().code, ErrorCode::BadRequest);
}

#[tokio::test]
async fn configuring_sets_the_model_and_variant() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    let configure = Command::ThreadConfigure {
        thread: thread.id.clone(),
        model: Some("scripted/deep".into()),
        variant: Some("high".into()),
    };
    assert_eq!(client.command(configure).await, Ok(Reply::Accepted));
    let config = daemon.backend.configured.lock().unwrap()[0].clone();
    assert_eq!(
        (config.model.as_deref(), config.variant.as_deref()),
        (Some("scripted/deep"), Some("high"))
    );
    let stored = snapshot(daemon.addr, &thread).await.thread;
    assert_eq!(stored.model.as_deref(), Some("scripted/deep"));
    assert_eq!(stored.variant.as_deref(), Some("high"));

    // Model switch (U6): once under way, a switch says so in the transcript; the session stays.
    let session = daemon.backend.last_session();
    client
        .command(send(&thread, "hello", Delivery::Queue))
        .await
        .unwrap();
    events_until(&mut client, |e| matches!(e, Event::RunFinished { .. })).await;
    let switch = Command::ThreadConfigure {
        thread: thread.id.clone(),
        model: Some("scripted/fast".into()),
        variant: None,
    };
    assert_eq!(client.command(switch).await, Ok(Reply::Accepted));
    let notices: Vec<String> = snapshot(daemon.addr, &thread)
        .await
        .items
        .into_iter()
        .filter_map(|i| match i.body {
            TurnItemBody::SystemNotice { message } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        ["Switched from scripted/deep to scripted/fast. The agent keeps the conversation."],
        "the first choice, before any message, says nothing"
    );
    assert_eq!(
        daemon.backend.last_session(),
        session,
        "same session, same conversation"
    );
}

#[tokio::test]
async fn clear_starts_a_fresh_session_in_the_same_thread() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    let before = daemon.backend.last_session();
    assert_eq!(
        client
            .command(Command::ThreadClear {
                thread: thread.id.clone()
            })
            .await,
        Ok(Reply::Accepted)
    );
    let after = daemon.backend.last_session();
    assert_ne!(before, after);
    assert_eq!(
        *daemon.backend.forgotten.lock().unwrap(),
        [before],
        "the cleared session is no longer kept up to date, the new one is"
    );
    client
        .command(send(&thread, "hello again", Delivery::Queue))
        .await
        .unwrap();
    let events = events_until(&mut client, |e| matches!(e, Event::RunFinished { .. })).await;
    assert!(
        events.iter().any(|e| matches!(
            e,
            Event::RunFinished {
                outcome: RunOutcome::Completed,
                ..
            }
        )),
        "the new session's events reach the same thread"
    );
    assert!(events.iter().any(|e| matches!(e, Event::ItemUpserted { item } if matches!(&item.body, TurnItemBody::SystemNotice { .. }))));
}

#[tokio::test]
async fn rewinding_drops_the_message_and_what_followed() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    let mut items: Vec<TurnItemId> = Vec::new();
    for text in ["first", "second"] {
        match client.command(send(&thread, text, Delivery::Queue)).await {
            Ok(Reply::MessageSent { item, .. }) => items.push(item),
            other => panic!("expected a run, got {other:?}"),
        }
        events_until(&mut client, |e| matches!(e, Event::RunFinished { .. })).await;
    }
    let rewound = client
        .command(Command::ThreadRewind {
            thread: thread.id.clone(),
            item: items[1].clone(),
        })
        .await;
    assert_eq!(rewound, Ok(Reply::Accepted));
    let second = daemon.backend.sent_prompts.lock().unwrap()[1].0.clone();
    assert_eq!(
        *daemon.backend.rewound.lock().unwrap(),
        [second],
        "the rewind names the id the second message was sent with"
    );
    let left = snapshot(daemon.addr, &thread).await.items;
    let texts: Vec<&str> = left
        .iter()
        .map(|i| match &i.body {
            TurnItemBody::UserMessage { text, .. } => text.as_str(),
            TurnItemBody::AssistantMessage { text, .. } => text.as_str(),
            _ => "?",
        })
        .collect();
    assert_eq!(texts, ["first", "pong"]);
}

#[tokio::test]
async fn models_and_workspace_files_come_from_the_daemon() {
    let Setup {
        mut client,
        thread,
        folder,
        daemon: _daemon,
        _data,
    } = setup().await;
    std::fs::create_dir_all(folder.path().join("src")).unwrap();
    std::fs::write(folder.path().join("src/orchestrator.rs"), "").unwrap();
    std::fs::write(folder.path().join("README.md"), "").unwrap();
    match client
        .command(Command::ModelList {
            project: thread.project.clone(),
        })
        .await
    {
        Ok(Reply::Models { models, default }) => {
            assert_eq!(default.as_deref(), Some("scripted/fast"));
            assert_eq!(models[1].variants, ["low", "high"]);
        }
        other => panic!("expected models, got {other:?}"),
    }
    match client
        .command(Command::FileSearch {
            project: thread.project.clone(),
            query: "orch".into(),
            limit: 5,
        })
        .await
    {
        Ok(Reply::Files { files }) => assert_eq!(files[0].path, "src/orchestrator.rs"),
        other => panic!("expected files, got {other:?}"),
    }
}

#[tokio::test]
async fn next_prompt_replays_one_generation_and_skips_a_stale_turn() {
    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    let Reply::MessageSent { run, .. } = client
        .command(send(&thread, "review", Delivery::Queue))
        .await
        .unwrap()
    else {
        panic!("sent")
    };
    events_until(&mut client, |e| matches!(e, Event::RunFinished { .. })).await;
    daemon
        .backend
        .texts
        .lock()
        .unwrap()
        .push_back("Add a test.".into());
    let ask = Command::ThreadSuggest {
        thread: thread.id.clone(),
        run,
    };
    for _ in 0..2 {
        let result = client
            .request_as("prediction".into(), Request::Command(ask.clone()))
            .await
            .unwrap();
        assert_eq!(
            result,
            Reply::Suggestion {
                text: Some("Add a test.".into())
            }
        );
    }
    client
        .command(send(&thread, "another turn", Delivery::Queue))
        .await
        .unwrap();
    assert_eq!(
        client.command(ask).await.unwrap(),
        Reply::Suggestion { text: None }
    );
    assert_eq!(daemon.backend.generated.lock().unwrap().len(), 1);
}

/// OpenCode reports cumulative totals under the same key in every turn.
#[tokio::test]
async fn usage_updates_replace_only_their_own_runs_total() {
    use ftll_backend::{BackendEvent, BackendEventKind};
    use ftll_protocol::{ItemStatus, TokenUsage};

    let Setup {
        daemon,
        mut client,
        thread,
        folder: _folder,
        _data,
    } = setup().await;
    for total in [11, 27] {
        let Reply::MessageSent { run, .. } = client
            .command(send(&thread, "hang", Delivery::Queue))
            .await
            .unwrap()
        else {
            panic!("started a turn")
        };
        let session = daemon.backend.last_session();
        let report = |output| BackendEvent {
            session: session.clone(),
            run: Some(run.clone()),
            kind: BackendEventKind::Item {
                key: "usage".into(),
                status: ItemStatus::Completed,
                body: TurnItemBody::Usage {
                    usage: TokenUsage {
                        output,
                        ..Default::default()
                    },
                },
                parent: None,
            },
        };
        daemon
            .orchestrator
            .on_backend(vec![report(3), report(total)])
            .await;
        daemon.backend.complete(&session);
        events_until(&mut client, |event| matches!(event, Event::RunFinished { .. })).await;
    }
    let state = snapshot(daemon.addr, &thread).await;
    let totals: Vec<_> = state
        .items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::Usage { usage } => Some((item.run.as_ref().unwrap(), usage.output)),
            _ => None,
        })
        .collect();
    assert_eq!(totals, [(&state.runs[0].id, 11), (&state.runs[1].id, 27)]);
}

#[cfg(unix)]
#[tokio::test]
async fn login_selection_serializes_with_sends_and_moves_and_replays_its_receipt() {
    use ftll_protocol::credential::{AccountId, Kind, Pin, Push, Selection, Value, Wanted, push_hash};
    use ftll_protocol::{RequestId, provider::Server, transfer};

    let mut s = setup().await;
    let o = &s.daemon.orchestrator;
    o.settings.set_server(Server::Managed);
    let id = s.thread.id.clone();
    let model = "openai/gpt-4.1";
    s.client
        .command(Command::ThreadConfigure {
            thread: id.clone(),
            model: Some(model.into()),
            variant: None,
        })
        .await
        .unwrap();
    let accounts: Vec<_> = ["acc_work", "acc_personal"]
        .into_iter()
        .map(|name| Wanted {
            id: AccountId(name.into()),
            integration: "openai".into(),
            label: name.into(),
            kind: Kind::Key,
            version: 7,
            active: name == "acc_work",
            value: Value::key(name),
        })
        .collect();
    s.daemon
        .credentials
        .push(Push::Apply {
            hash: push_hash(&accounts, &[], &[]),
            accounts,
            endpoints: vec![],
            release: vec![],
        })
        .await
        .unwrap();
    let list = || Command::ThreadLogins { thread: id.clone() };
    let Reply::ThreadLogins { current, choices } = s.client.command(list()).await.unwrap() else {
        panic!("expected logins")
    };
    assert_eq!(current, Default::default());
    assert_eq!(choices.len(), 2);
    let set = |revision, selection| Command::ThreadLoginSet {
        thread: id.clone(),
        revision,
        selection,
    };
    let pick = |account: &str, version| {
        set(
            0,
            Selection::Pin(Pin {
                account: AccountId(account.into()),
                version,
            }),
        )
    };
    assert_eq!(
        s.client.command(pick("acc_work", 6)).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let first = pick("acc_work", 7);
    let second = pick("acc_personal", 7);
    let handle = async |request: &str, command| o.handle(RequestId(request.into()), command).await;
    let (one, two) = tokio::join!(handle("one", first.clone()), handle("two", second.clone()));
    assert_ne!(one.is_ok(), two.is_ok());
    let (winner, other, request, expected) = if one.is_ok() {
        (first, two, "one", "acc_work")
    } else {
        (second, one, "two", "acc_personal")
    };
    assert_eq!(other.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(handle(request, winner).await.unwrap(), Reply::Accepted);
    let stored = snapshot(s.daemon.addr, &s.thread).await.thread.login;
    assert_eq!(stored.revision, 1);
    assert_eq!(stored.pin.as_ref().unwrap().account.as_str(), expected);
    let clear = || set(1, Selection::Default);
    let (sent, changed) = tokio::join!(
        handle("turn", send(&s.thread, "hang", Delivery::Queue)),
        handle("clear", clear()),
    );
    let Reply::MessageSent { run, item } = sent.unwrap() else {
        panic!("expected a turn")
    };
    let effective = if changed.is_ok() {
        None
    } else {
        assert_eq!(changed.unwrap_err().code, ErrorCode::Conflict);
        stored.pin.clone()
    };
    let expected = Some(effective.clone().unwrap_or_else(|| Pin {
        account: AccountId("acc_work".into()),
        version: 7,
    }));
    let Reply::MessageQueued { id: queued } = handle("queue", send(&s.thread, "later", Delivery::Queue))
        .await
        .unwrap()
    else {
        panic!("expected a queued message")
    };
    let active = snapshot(s.daemon.addr, &s.thread).await;
    assert_eq!(active.runs[0].id, run);
    assert_eq!(active.runs[0].login, expected);
    assert_eq!(active.queue[0].login, expected);
    assert_eq!(
        o.read(move |store| store.outbound(&item).unwrap().unwrap().0.login)
            .await,
        expected
    );
    handle(
        "remove",
        Command::QueueRemove {
            thread: id.clone(),
            id: queued,
        },
    )
    .await
    .unwrap();
    s.daemon.backend.complete(&s.daemon.backend.last_session());
    events_until(&mut s.client, |e| matches!(e, Event::RunFinished { .. })).await;
    let next = if effective.is_some() {
        clear()
    } else {
        set(2, Selection::Pin(stored.pin.unwrap()))
    };
    let freeze = Command::Transfer(transfer::Command::Freeze {
        thread: id.clone(),
        transfer: "login_move".into(),
        to: "other".into(),
        interrupt: false,
    });
    let (frozen, selected) = tokio::join!(handle("freeze", freeze), handle("select", next));
    frozen.unwrap();
    let state = snapshot(s.daemon.addr, &s.thread).await.thread.login;
    assert_eq!(
        state.revision,
        if effective.is_some() { 1 } else { 2 } + u64::from(selected.is_ok())
    );
    assert_eq!(
        handle("frozen", set(state.revision, Selection::Default))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    o.settings.set_server(Server::External {
        url: "http://localhost".into(),
    });
    assert_eq!(
        s.client.command(list()).await.unwrap_err().code,
        ErrorCode::Unsupported
    );
}
