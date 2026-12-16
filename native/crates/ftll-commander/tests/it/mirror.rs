//! The commander in this process, with satellites in this process on the scripted backend, over
//! loopback TCP: registration, the mirror, serving clients from it, and an uplink that drops.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, Reply, Request, RequestId, Seq, StreamItem, Thread, ThreadId,
};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use tokio::task::JoinHandle;

const WAIT: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_millis(50);

async fn commander(dir: &std::path::Path) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
    let commander = Commander::open(dir, "hq").await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    (commander, addr, serve)
}

/// A satellite on this machine dials the commander with its local token.
fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

/// An app on this machine, linked to the commander with its local token.
async fn linked(commander: &Commander, addr: SocketAddr) -> Client {
    Client::connect_as(addr, Some(commander.trust().local_credential())).await
}

/// Polls the registry until `until` holds for machine `id`.
async fn wait_machine(
    commander: &Commander,
    id: &str,
    until: impl Fn(&machine::Machine) -> bool,
) -> machine::Machine {
    let deadline = Instant::now() + WAIT;
    loop {
        // The link is looked at on both sides of the read: the commander changes it in the same
        // turn of the core as the registry, so one of the two sees it when the read shows the
        // machine online.
        let before = commander.is_online(&ftll_protocol::MachineId::from(id));
        let machines = commander.read(|core| core.machines()).await;
        let after = commander.is_online(&ftll_protocol::MachineId::from(id));
        if let Some(found) = machines.into_iter().find(|m| m.id.as_str() == id)
            && until(&found)
        {
            // From F1: a machine shown online has its link, for whatever is routed to it.
            if found.status == MachineStatus::Online {
                assert!(before || after, "{id} is online without a link");
            }
            return found;
        }
        assert!(Instant::now() < deadline, "machine {id} never got there");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the commander's mirror of `daemon`'s log has every event the satellite has.
async fn wait_mirrored(commander: &Commander, daemon: &Daemon) -> Vec<EventRecord> {
    let log = daemon.orchestrator.log().clone();
    let deadline = Instant::now() + WAIT;
    loop {
        let origin = daemon
            .orchestrator
            .read(|store| store.log_after(Seq(0), usize::MAX))
            .await
            .unwrap();
        let log = log.clone();
        let mirror = commander
            .read(move |core| core.mirror_events(&log).unwrap_or_default())
            .await;
        if mirror == origin {
            return mirror;
        }
        assert!(
            Instant::now() < deadline,
            "the mirror has {} events, the satellite {}",
            mirror.len(),
            origin.len()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn thread_on(client: &mut Client, folder: &std::path::Path) -> Thread {
    let Reply::Project { project } = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("a project")
    };
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("a thread")
    };
    thread
}

/// Reads `subscription`'s items until `until` accepts one, checking events come in strictly
/// increasing seq order with none repeated.
async fn read_until(
    client: &mut Client,
    subscription: &RequestId,
    seen: &mut Vec<StreamItem>,
    until: impl Fn(&StreamItem) -> bool,
) {
    loop {
        let (id, item) = client.next_stream_within(WAIT).await;
        if id != *subscription {
            continue;
        }
        if let (StreamItem::Event(record), Some(last)) = (&item, last_seq(seen)) {
            assert!(record.seq > last, "event {} after {}", record.seq.0, last.0);
        }
        let done = until(&item);
        seen.push(item);
        if done {
            return;
        }
    }
}

fn last_seq(items: &[StreamItem]) -> Option<Seq> {
    // Git status rides the thread stream without a seq.
    items.iter().rev().find_map(|item| match item {
        StreamItem::Event(record) => Some(record.seq),
        StreamItem::Thread(snapshot) => Some(snapshot.seq),
        StreamItem::Shell(snapshot) => Some(snapshot.seq),
        StreamItem::Git(_)
        | StreamItem::Fleet(_)
        | StreamItem::Hub(_)
        | StreamItem::Grep(_)
        | StreamItem::Automations(_)
        | StreamItem::Queue(_)
        | StreamItem::Board(_)
        | StreamItem::Flows(_) => None,
    })
}

fn finished(item: &StreamItem) -> bool {
    matches!(
        item,
        StreamItem::Event(EventRecord {
            event: Event::RunFinished { .. },
            ..
        })
    )
}

/// The thread's assistant text as a client folds it from what it was sent.
fn folded_text(items: &[StreamItem]) -> String {
    let mut view = None;
    for item in items {
        match item {
            StreamItem::Thread(snapshot) => {
                view = Some(ftll_client::ThreadView::from_snapshot(snapshot.clone()))
            }
            StreamItem::Event(record) => view.as_mut().expect("a snapshot first").apply(record),
            StreamItem::Shell(_)
            | StreamItem::Git(_)
            | StreamItem::Fleet(_)
            | StreamItem::Hub(_)
            | StreamItem::Grep(_)
            | StreamItem::Automations(_)
            | StreamItem::Queue(_)
            | StreamItem::Board(_)
            | StreamItem::Flows(_) => {}
        }
    }
    let view = view.expect("a snapshot");
    view.items
        .iter()
        .filter_map(|item| match &item.body {
            ftll_protocol::TurnItemBody::AssistantMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_a_satellite_streams_to_a_client_through_the_commander() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let mut one = Daemon::start(&prepared(root.path(), "one")).await;
    let mut two = Daemon::start(&prepared(root.path(), "two")).await;
    one.dial_commander("sat-1", local(&commander, addr), HEARTBEAT);
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    let registered = wait_machine(&commander, "sat-2", |m| m.status == MachineStatus::Online).await;
    assert_eq!(&registered.log, two.orchestrator.log());
    assert_eq!(registered.os, std::env::consts::OS);
    wait_machine(&commander, "sat-1", |m| m.status == MachineStatus::Online).await;

    let mut app = linked(&commander, addr).await;
    assert_eq!(app.welcome.role, ftll_protocol::link::Role::Commander);
    assert_eq!(app.welcome.log.as_ref(), Some(commander.log()));
    let shell = app.id();
    assert_eq!(
        app.request_as(shell.clone(), Request::SubscribeShell { after: None })
            .await,
        Ok(Reply::Subscribed)
    );
    let mut shell_items = Vec::new();
    read_until(&mut app, &shell, &mut shell_items, |item| {
        matches!(item, StreamItem::Shell(_))
    })
    .await;

    // A thread made directly on satellite 2 reaches the app's sidebar through the commander.
    let mut direct = Client::connect(two.addr).await;
    let thread = thread_on(&mut direct, folder.path()).await;
    read_until(&mut app, &shell, &mut shell_items, |item| {
        matches!(item, StreamItem::Event(EventRecord { event: Event::ThreadCreated { thread: t }, .. }) if t.id == thread.id)
    })
    .await;

    // Its transcript streams from the mirror, in satellite 2's log. (A second app, so each reads
    // one subscription.)
    let mut reader = linked(&commander, addr).await;
    let watch = reader.id();
    reader
        .request_as(
            watch.clone(),
            Request::SubscribeThread {
                thread: thread.id.clone(),
                after: None,
                log: None,
            },
        )
        .await
        .unwrap();
    let mut items = Vec::new();
    read_until(&mut reader, &watch, &mut items, |item| {
        matches!(item, StreamItem::Thread(_))
    })
    .await;
    let StreamItem::Thread(snapshot) = &items[0] else {
        panic!()
    };
    assert_eq!(snapshot.log.as_ref(), Some(two.orchestrator.log()));
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 40".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    read_until(&mut reader, &watch, &mut items, finished).await;
    let expected: String = (0..40).map(|i| format!("{i} ")).collect();
    assert_eq!(folded_text(&items), expected);

    // The mirror is the satellite's log, event for event; the other satellite's is apart.
    wait_mirrored(&commander, &two).await;
    wait_mirrored(&commander, &one).await;

    // The shell now has the run's start and end too, at commander seqs, once each.
    read_until(&mut app, &shell, &mut shell_items, finished).await;
    let relayed: Vec<_> = shell_items
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(record) => Some(record.event.clone()),
            _ => None,
        })
        .collect();
    assert!(relayed.iter().all(Event::in_shell));
    assert_eq!(
        relayed
            .iter()
            .filter(|e| matches!(e, Event::RunStarted { .. }))
            .count(),
        1
    );

    // A fresh shell snapshot has satellite 2's project and thread.
    let mut late = linked(&commander, addr).await;
    let id = late.id();
    late.request_as(id.clone(), Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(snapshot) = late.next_item().await else {
        panic!("a shell snapshot")
    };
    assert!(snapshot.threads.iter().any(|t| t.id == thread.id));
    assert_eq!(snapshot.projects.len(), 1);

    // The registry: both machines, with a load reported.
    let Ok(Reply::Machines { machines }) = app.command(Command::Machine(machine::Command::List)).await else {
        panic!("machines")
    };
    let _ = reader;
    let ids: Vec<_> = machines.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["sat-1", "sat-2"]);
    assert!(machines.iter().all(|m| m.load.is_some()));

    // Commands for a machine go to it through the commander.
    let sent = app
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hi".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    assert!(matches!(sent, Reply::MessageSent { .. }), "{sent:?}");
}

/// A data folder of its own for an in-process satellite.
fn prepared(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uplink_that_drops_mid_run_resumes_without_a_gap_or_a_repeat() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Online).await;

    let mut direct = Client::connect(sat.addr).await;
    let thread = thread_on(&mut direct, folder.path()).await;
    let mut app = linked(&commander, addr).await;
    let deadline = Instant::now() + WAIT;
    while commander
        .read({
            let id = thread.id.clone();
            move |core| core.thread_log(&id).is_none()
        })
        .await
    {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let watch = app.id();
    app.request_as(
        watch.clone(),
        Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        },
    )
    .await
    .unwrap();
    let mut items = Vec::new();
    read_until(&mut app, &watch, &mut items, |item| {
        matches!(item, StreamItem::Thread(_))
    })
    .await;

    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 200".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    // Some deltas through, then the uplink goes; the run carries on on the satellite.
    read_until(&mut app, &watch, &mut items, |_| true).await;
    read_until(&mut app, &watch, &mut items, |_| true).await;
    uplink.abort();
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Offline).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Back again: the mirror resumes from its cursor.
    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    read_until(&mut app, &watch, &mut items, finished).await;
    let expected: String = (0..200).map(|i| format!("{i} ")).collect();
    assert_eq!(folded_text(&items), expected, "the client saw every delta once");
    let mirror = wait_mirrored(&commander, &sat).await;
    let seqs: HashSet<Seq> = mirror.iter().map(|record| record.seq).collect();
    assert_eq!(seqs.len(), mirror.len());

    // The client's events are exactly the mirror's for this thread after its snapshot.
    let StreamItem::Thread(snapshot) = &items[0] else {
        panic!()
    };
    let got: Vec<&EventRecord> = items
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(record) => Some(record),
            _ => None,
        })
        .collect();
    let want: Vec<&EventRecord> = mirror
        .iter()
        .filter(|record| record.seq > snapshot.seq && record.event.thread() == Some(&thread.id))
        .collect();
    assert_eq!(got, want);

    // The machine's registry entry went offline and came back.
    let events = commander.read(|core| core.events().unwrap()).await;
    let changes: Vec<&str> = events
        .iter()
        .filter_map(|record| match &record.event {
            Event::Machine(machine::Event::Registered { .. }) => Some("registered"),
            Event::Machine(machine::Event::Online { .. }) => Some("online"),
            Event::Machine(machine::Event::Offline { .. }) => Some("offline"),
            _ => None,
        })
        .collect();
    assert_eq!(changes, ["registered", "offline", "online"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_stays_readable_while_its_satellite_is_offline_and_after_a_commander_restart() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let (commander, addr, serve) = commander(&dir).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Online).await;
    let mut direct = Client::connect(sat.addr).await;
    let thread = thread_on(&mut direct, folder.path()).await;
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "say hello there".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    // Wait for the run to end on the satellite, then for the mirror.
    let deadline = Instant::now() + WAIT;
    while !sat
        .orchestrator
        .read(|store| store.running_runs().map(|runs| runs.is_empty()))
        .await
        .unwrap()
    {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    wait_mirrored(&commander, &sat).await;
    uplink.abort();
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Offline).await;

    // The local token outlives the commander process: it is in the data folder.
    let local = commander.trust().local_credential();
    let read = |addr| {
        let thread = thread.id.clone();
        let local = local.clone();
        async move {
            let mut app = Client::connect_as(addr, Some(local)).await;
            let id = app.id();
            app.request_as(
                id,
                Request::SubscribeThread {
                    thread,
                    after: None,
                    log: None,
                },
            )
            .await
            .unwrap();
            let StreamItem::Thread(snapshot) = app.next_item().await else {
                panic!("a snapshot")
            };
            snapshot
        }
    };
    let offline = read(addr).await;
    assert!(offline.items.iter().any(|item| matches!(&item.body,
        ftll_protocol::TurnItemBody::AssistantMessage { text, .. } if text == "hello there")));
    let original = sat
        .orchestrator
        .read({
            let id = thread.id.clone();
            move |store| store.thread_snapshot(&id)
        })
        .await
        .unwrap()
        .unwrap();
    // As the satellite has it, naming the machine it runs on.
    let mut original = original;
    original.thread.machine = Some("sat".into());
    assert_eq!(offline, original);

    // The commander restarts on its data folder: the mirror and directory come back.
    serve.abort();
    drop(commander);
    let (commander, addr, _serve) = self::commander(&dir).await;
    assert_eq!(read(addr).await, original);
    let machine = wait_machine(&commander, "sat", |_| true).await;
    assert_eq!(machine.status, MachineStatus::Offline);
    // And an unknown thread is not found.
    let mut app = linked(&commander, addr).await;
    let missing = app
        .request(Request::SubscribeThread {
            thread: ThreadId("nope".into()),
            after: None,
            log: None,
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

/// C4a: a satellite restored from an older backup comes back under the same log id, its log
/// behind the mirror, and moves on (here past the mirror's cursor, the case only the cursor's
/// timestamp tells). The commander sees its history went backwards and stops following it, with
/// the machine linked and saying so; on the user's word it starts the mirror over from the log's
/// start, keeping the old mirror's file, and a client's old cursor gets a fresh snapshot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_satellite_restored_from_an_old_backup_is_flagged_then_re_mirrored_on_request() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let (commander, addr, _serve) = commander(&dir).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Online).await;
    let mut direct = Client::connect(sat.addr).await;
    let first = thread_on(&mut direct, folder.path()).await;
    wait_mirrored(&commander, &sat).await;

    // The backup, then more work the mirror takes and the backup lacks.
    let restored = prepared(root.path(), "restored");
    let source =
        rusqlite::Connection::open(root.path().join("sat").join(ftll_satellite::config::DATABASE)).unwrap();
    source
        .execute(
            "VACUUM INTO ?1",
            [restored.join(ftll_satellite::config::DATABASE).to_str().unwrap()],
        )
        .unwrap();
    drop(source);
    thread_on(&mut direct, folder.path()).await;
    let mirrored = wait_mirrored(&commander, &sat).await.last().unwrap().seq;
    uplink.abort();
    drop(direct);
    sat.stop();
    wait_machine(&commander, "sat", |m| m.status == MachineStatus::Offline).await;

    // Restored, it works on before it links again: its log passes the mirror's cursor.
    let mut sat = Daemon::start(&restored).await;
    let mut direct = Client::connect(sat.addr).await;
    while sat.orchestrator.read(|store| store.last_seq()).await.unwrap() <= mirrored {
        thread_on(&mut direct, folder.path()).await;
    }
    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    let flagged = wait_machine(&commander, "sat", |m| m.diverged.is_some()).await;
    let diverged = flagged.diverged.unwrap();
    assert_eq!(diverged.mirrored, mirrored);
    assert!(
        diverged.reason.contains("restored from an older backup"),
        "{}",
        diverged.reason
    );
    assert_eq!(flagged.status, MachineStatus::Online, "it stays linked");
    let log = sat.orchestrator.log().clone();
    let stale = commander
        .read({
            let log = log.clone();
            move |core| core.mirror_cursor(&log)
        })
        .await;
    assert_eq!(
        stale,
        Some(mirrored),
        "nothing of the new history is mirrored over the old"
    );

    // The user says so: the mirror starts over, and catches up with the machine's log.
    let mut app = linked(&commander, addr).await;
    let reply = app
        .command(Command::Machine(machine::Command::Remirror {
            machine: "sat".into(),
        }))
        .await
        .unwrap();
    assert_eq!(reply, Reply::Accepted);
    // Its link ended in the turn that took it offline: right after the reply, it is offline or
    // linked again, never online with a closed link (`wait_machine` checks that).
    wait_machine(&commander, "sat", |_| true).await;
    wait_machine(&commander, "sat", |m| {
        m.diverged.is_none() && m.status == MachineStatus::Online
    })
    .await;
    wait_mirrored(&commander, &sat).await;
    let set_aside = std::fs::read_dir(dir.join("mirrors"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().contains(".diverged-"))
        .count();
    assert!(set_aside >= 1, "the old mirror is kept");
    let again = app
        .command(Command::Machine(machine::Command::Remirror {
            machine: "sat".into(),
        }))
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::Conflict, "in step: nothing to re-mirror");
    // The sidebar lists what the machine has: the thread only the lost history held is gone,
    // and each other is listed once.
    let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
    let mut listed: Vec<_> = shell.threads.iter().map(|thread| thread.id.clone()).collect();
    let mut kept: Vec<_> = sat
        .orchestrator
        .read(|store| store.threads().unwrap())
        .await
        .into_iter()
        .map(|thread| thread.id)
        .collect();
    listed.sort();
    kept.sort();
    assert_eq!(listed, kept);

    // A cursor from the old mirror gets a snapshot of the thread as it is now.
    let watch = app.id();
    app.request_as(
        watch.clone(),
        Request::SubscribeThread {
            thread: first.id.clone(),
            after: Some(mirrored),
            log: None,
        },
    )
    .await
    .unwrap();
    let mut items = Vec::new();
    read_until(&mut app, &watch, &mut items, |_| true).await;
    assert!(
        matches!(&items[0], StreamItem::Thread(snapshot) if snapshot.thread.id == first.id),
        "{:?}",
        items[0]
    );
}

// Build hosts and device mirrors (F1)
/// A satellite's detected labels reach the fleet after it registers, and a role an admin sets
/// for that machine alone shows on it and on no other machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_shows_the_labels_it_finds_and_the_roles_it_is_given() {
    use ftll_protocol::fleet;
    use ftll_protocol::settings::{self, Level};

    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let mut one = Daemon::start(&prepared(root.path(), "one")).await;
    let mut two = Daemon::start(&prepared(root.path(), "two")).await;
    one.dial_commander("sat-1", local(&commander, addr), HEARTBEAT);
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    wait_machine(&commander, "sat-1", |m| m.status == MachineStatus::Online).await;
    wait_machine(&commander, "sat-2", |m| m.status == MachineStatus::Online).await;

    let mut app = linked(&commander, addr).await;
    let set = app
        .request(Request::Command(Command::Settings(settings::Command::Set {
            key: fleet::BUILD.into(),
            level: Level::Machine {
                machine: "sat-1".into(),
            },
            value: Some(serde_json::Value::Bool(true)),
            expect: None,
        })))
        .await;
    assert!(set.is_ok(), "{set:?}");
    let refused = app
        .request(Request::Command(Command::Settings(settings::Command::Set {
            key: fleet::LABELS.into(),
            level: Level::Machine {
                machine: "sat-1".into(),
            },
            value: Some(serde_json::Value::from("GPU!")),
            expect: None,
        })))
        .await;
    assert!(refused.is_err(), "a label must be lowercase: {refused:?}");

    let fleet_id = app.id();
    assert_eq!(
        app.request_as(fleet_id.clone(), Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    let mut seen = Vec::new();
    read_until(&mut app, &fleet_id, &mut seen, |item| {
        let StreamItem::Fleet(f) = item else { return false };
        let host = |id: &str| f.machine(&id.into()).and_then(|m| m.host.clone());
        host("sat-1").is_some_and(|h| {
            h.roles.build
                && h.labels.iter().any(|l| l.key == "os" && l.detected)
                && h.labels.iter().any(|l| l.key == "arch")
        }) && host("sat-2").is_some_and(|h| !h.roles.build && !h.roles.devices)
    })
    .await;
}
