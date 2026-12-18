use ftll_protocol::composer::Delivery;
use ftll_protocol::{Command, ErrorCode, Event, Reply, Request, StreamItem, Thread, ThreadSnapshot};
use ftll_testkit::{Client, Daemon};

struct Setup {
    daemon: Daemon,
    client: Client,
    thread: Thread,
    _folder: tempfile::TempDir,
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
        _folder: folder,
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
