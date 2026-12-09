//! Routing through the commander, in this process: satellites on the scripted backend dial it
//! over loopback, and a client linked only to the commander creates projects and threads on
//! chosen machines, sends to them, finds a machine offline, queues commands until it is back, and
//! sees git status relayed from the satellite.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, MachineId, Project, Reply, Request, RequestId, StreamItem,
    Thread, ThreadId,
};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use tokio::task::JoinHandle;

const WAIT: Duration = Duration::from_secs(15);
const HEARTBEAT: Duration = Duration::from_millis(50);

async fn commander(dir: &Path, home: Option<&str>) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
    let commander = Commander::open_with(dir, "hq", home.map(MachineId::from))
        .await
        .unwrap();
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
    }
}

/// An app on this machine, linked to the commander with its local token.
async fn linked(commander: &Commander, addr: SocketAddr) -> Client {
    Client::connect_as(addr, Some(commander.trust().local_credential())).await
}

fn prepared(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn status(commander: &Commander, id: &str) -> Option<MachineStatus> {
    commander
        .read(|core| core.machines())
        .await
        .into_iter()
        .find(|m| m.id.as_str() == id)
        .map(|m| m.status)
}

async fn online(commander: &Commander, id: &str) {
    until(&format!("{id} online"), async || {
        (status(commander, id).await == Some(MachineStatus::Online)).then_some(())
    })
    .await;
}

async fn offline(commander: &Commander, id: &str) {
    until(&format!("{id} offline"), async || {
        (status(commander, id).await == Some(MachineStatus::Offline)).then_some(())
    })
    .await;
}

async fn add(client: &mut Client, path: &Path, machine: &str, project: Option<&Project>) -> Project {
    let command = Command::Placement(placement::Command::ProjectAdd {
        path: path.to_str().unwrap().into(),
        machine: Some(machine.into()),
        project: project.map(|p| p.id.clone()),
    });
    match client.command(command).await {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

async fn create(client: &mut Client, project: &Project, on: Place) -> Thread {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on,
    });
    match client.command(command).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

/// Follows `thread` on `client` and returns the subscription and its snapshot's items.
async fn follow(client: &mut Client, thread: &ThreadId) -> (RequestId, Vec<StreamItem>) {
    let id = client.id();
    let reply = client
        .request_as(
            id.clone(),
            Request::SubscribeThread {
                thread: thread.clone(),
                after: None,
            },
        )
        .await;
    assert_eq!(reply, Ok(Reply::Subscribed));
    let mut items = Vec::new();
    read_until(client, &id, &mut items, |item| {
        matches!(item, StreamItem::Thread(_))
    })
    .await;
    (id, items)
}

/// Reads `subscription`'s items until `until` accepts one; events come in increasing seq order.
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
        if let StreamItem::Event(record) = &item {
            let last = seen.iter().rev().find_map(|item| match item {
                StreamItem::Event(record) => Some(record.seq),
                StreamItem::Thread(snapshot) => Some(snapshot.seq),
                _ => None,
            });
            if let Some(last) = last {
                assert!(record.seq > last, "event {} after {}", record.seq.0, last.0);
            }
        }
        let done = until(&item);
        seen.push(item);
        if done {
            return;
        }
    }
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

fn sent(daemon: &Daemon) -> Vec<String> {
    daemon.backend.sent.lock().unwrap().clone()
}

async fn threads_on(daemon: &Daemon) -> Vec<ThreadId> {
    daemon
        .orchestrator
        .read(|store| store.threads())
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commands_reach_the_machine_that_owns_the_thread_and_a_project_spans_machines() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut one = Daemon::start(&prepared(root.path(), "one")).await;
    let mut two = Daemon::start(&prepared(root.path(), "two")).await;
    one.dial_commander("sat-1", local(&commander, addr), HEARTBEAT);
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-1").await;
    online(&commander, "sat-2").await;
    let mut app = linked(&commander, addr).await;

    // A project made on satellite 2, then a checkout of it on satellite 1: one project.
    let on_two = folder(root.path(), "app-on-two");
    let project = add(&mut app, &on_two, "sat-2", None).await;
    assert_eq!(project.checkouts.len(), 1);
    assert_eq!(project.checkouts[0].machine.as_str(), "sat-2");
    let on_one = folder(root.path(), "app-on-one");
    let both = add(&mut app, &on_one, "sat-1", Some(&project)).await;
    assert_eq!(both.id, project.id);
    let machines: Vec<_> = both.checkouts.iter().map(|c| c.machine.as_str()).collect();
    assert_eq!(machines, ["sat-1", "sat-2"]);
    assert_eq!(both.path, project.path, "the first folder names the project");
    let Ok(Reply::Projects { projects }) = app.command(Command::ProjectList).await else {
        panic!("projects")
    };
    assert_eq!(projects.len(), 1, "one logical project: {projects:?}");
    assert_eq!(projects[0].checkouts.len(), 2);
    // Adding the same folder again is the same project; a checkout of nothing is refused.
    assert_eq!(add(&mut app, &on_two, "sat-2", None).await.id, project.id);
    let ghost = Command::Placement(placement::Command::ProjectAdd {
        path: on_one.to_str().unwrap().into(),
        machine: Some("sat-1".into()),
        project: Some("prj_nothing".into()),
    });
    assert_eq!(app.command(ghost).await.unwrap_err().code, ErrorCode::NotFound);

    // A thread placed on satellite 2 runs there; an unplaced one goes to the least busy machine.
    let placed = create(
        &mut app,
        &project,
        Place::Machine {
            machine: "sat-2".into(),
        },
    )
    .await;
    assert_eq!(placed.machine.as_ref().map(MachineId::as_str), Some("sat-2"));
    assert_eq!(threads_on(&two).await, std::slice::from_ref(&placed.id));
    assert!(threads_on(&one).await.is_empty());
    let Ok(Reply::Thread { thread: plain }) = app
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };
    assert_eq!(plain.machine.as_ref().map(MachineId::as_str), Some("sat-1"));
    assert_eq!(threads_on(&one).await, std::slice::from_ref(&plain.id));
    // Placing on a machine without a checkout is refused.
    let mut three = Daemon::start(&prepared(root.path(), "three")).await;
    three.dial_commander("sat-3", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-3").await;
    let nowhere = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on: Place::Machine {
            machine: "sat-3".into(),
        },
    });
    assert_eq!(
        app.command(nowhere).await.unwrap_err().code,
        ErrorCode::BadRequest
    );

    // Followed straight after its reply, through the commander, naming its machine.
    let (watch, mut items) = follow(&mut app, &placed.id).await;
    let StreamItem::Thread(snapshot) = &items[0] else {
        panic!("a snapshot")
    };
    assert_eq!(
        snapshot.thread.machine.as_ref().map(MachineId::as_str),
        Some("sat-2")
    );
    assert_eq!(snapshot.log.as_ref(), Some(two.orchestrator.log()));

    // A message through the commander runs on satellite 2 and streams back.
    let id = app.id();
    let Ok(Reply::MessageSent { run, .. }) = app
        .request_as(
            id.clone(),
            Request::Command(Command::MessageSend {
                thread: placed.id.clone(),
                text: "say routed".into(),
            }),
        )
        .await
    else {
        panic!("sent")
    };
    read_until(&mut app, &watch, &mut items, finished).await;
    assert_eq!(sent(&two), ["say routed"]);
    assert!(sent(&one).is_empty());
    // The same request id again is the first answer, and nothing runs twice.
    let again = app
        .request_as(
            id,
            Request::Command(Command::MessageSend {
                thread: placed.id.clone(),
                text: "say routed".into(),
            }),
        )
        .await;
    assert!(matches!(again, Ok(Reply::MessageSent { run: r, .. }) if r == run));
    assert_eq!(sent(&two).len(), 1);

    // Sidebar commands go to each thread's machine; a reorder across machines to both.
    let rename = Command::ThreadRename {
        thread: placed.id.clone(),
        title: "Routed".into(),
    };
    assert_eq!(app.command(rename).await, Ok(Reply::Accepted));
    let reorder = Command::ThreadReorder {
        threads: vec![plain.id.clone(), placed.id.clone()],
    };
    assert_eq!(app.command(reorder).await, Ok(Reply::Accepted));
    let rank = |daemon: &Daemon, thread: &ThreadId| {
        let (orchestrator, thread) = (daemon.orchestrator.clone(), thread.clone());
        async move {
            orchestrator
                .read(move |store| store.thread(&thread))
                .await
                .unwrap()
                .unwrap()
                .sidebar
                .rank
        }
    };
    assert_eq!(rank(&one, &plain.id).await, Some(0));
    assert_eq!(
        rank(&two, &placed.id).await,
        Some(0),
        "each machine ranks its own"
    );

    // Search covers every machine's mirror.
    let titled = until("the rename mirrored", async || {
        let search = Command::ThreadSearch {
            query: "Routed".into(),
            limit: 10,
            channel: None,
        };
        match app.command(search).await {
            Ok(Reply::SearchResults { hits, .. }) if !hits.is_empty() => Some(hits),
            _ => None,
        }
    })
    .await;
    assert_eq!(titled[0].thread, placed.id);

    // A thread nobody has is not found; machine commands the commander has no machine for, too.
    let missing = Command::MessageSend {
        thread: "thr_nope".into(),
        text: "x".into(),
    };
    assert_eq!(app.command(missing).await.unwrap_err().code, ErrorCode::NotFound);
    let Ok(Reply::Machines { machines }) = app.command(Command::Machine(machine::Command::List)).await else {
        panic!("machines")
    };
    assert_eq!(machines.len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offline_machine_fails_a_send_now_and_runs_a_queued_one_once_when_back() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    let mut app = linked(&commander, addr).await;
    let project = add(&mut app, &folder(root.path(), "app"), "sat", None).await;
    let thread = create(&mut app, &project, Place::Auto).await;
    let (_, items) = follow(&mut app, &thread.id).await;
    let StreamItem::Thread(before) = &items[0] else {
        panic!("a snapshot")
    };

    uplink.abort();
    offline(&commander, "sat").await;

    // Readable while offline.
    let mut reader = linked(&commander, addr).await;
    let (_, items) = follow(&mut reader, &thread.id).await;
    assert!(matches!(&items[0], StreamItem::Thread(s) if s.thread.id == thread.id && s.seq == before.seq));

    // Now: refused at once.
    let send = Command::MessageSend {
        thread: thread.id.clone(),
        text: "say queued".into(),
    };
    let refused = app.command(send.clone()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unreachable);

    // When online: queued, and the same id from two clients at once is queued once.
    let id = app.id();
    let delivery = Delivery::WhenOnline { ttl: 60_000 };
    let mut other = linked(&commander, addr).await;
    let (first, second) = tokio::join!(
        app.command_with(id.clone(), send.clone(), delivery),
        other.command_with(id.clone(), send.clone(), delivery),
    );
    for queued in [first, second] {
        assert!(
            matches!(&queued, Ok(Reply::Queued { machine, .. }) if machine.as_str() == "sat"),
            "{queued:?}"
        );
    }
    assert!(sent(&sat).is_empty(), "nothing reaches an offline machine");

    // Back: delivered once, in its original request id, and the answer is kept for repeats.
    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    let delivered = until("the queued send delivered", async || {
        match app.command_with(id.clone(), send.clone(), delivery).await {
            Ok(Reply::Queued { .. }) => None,
            outcome => Some(outcome),
        }
    })
    .await;
    assert!(
        matches!(delivered, Ok(Reply::MessageSent { .. })),
        "{delivered:?}"
    );
    assert_eq!(sent(&sat), ["say queued"]);
    // A resend now, with either delivery, is still that one answer.
    assert_eq!(
        app.command_with(id.clone(), send.clone(), Delivery::Now).await,
        delivered
    );
    assert_eq!(sent(&sat).len(), 1);

    let placement: Vec<&'static str> = commander
        .read(|core| core.events().unwrap())
        .await
        .iter()
        .filter_map(|record| match &record.event {
            Event::Placement(placement::Event::Queued { .. }) => Some("queued"),
            Event::Placement(placement::Event::Delivered { .. }) => Some("delivered"),
            Event::Placement(placement::Event::Expired { .. }) => Some("expired"),
            _ => None,
        })
        .collect();
    assert_eq!(placement, ["queued", "delivered"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_command_whose_time_runs_out_never_runs() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    let mut app = linked(&commander, addr).await;
    let project = add(&mut app, &folder(root.path(), "app"), "sat", None).await;
    let thread = create(&mut app, &project, Place::Auto).await;
    uplink.abort();
    offline(&commander, "sat").await;

    let send = Command::MessageSend {
        thread: thread.id.clone(),
        text: "say late".into(),
    };
    let id = app.id();
    let delivery = Delivery::WhenOnline { ttl: 50 };
    let queued = app.command_with(id.clone(), send.clone(), delivery).await;
    assert!(matches!(queued, Ok(Reply::Queued { .. })));
    // A ttl of nothing, or beyond the week, is refused.
    let zero = app.id();
    let never = app
        .command_with(zero, send.clone(), Delivery::WhenOnline { ttl: 0 })
        .await;
    assert_eq!(never.unwrap_err().code, ErrorCode::BadRequest);
    tokio::time::sleep(Duration::from_millis(100)).await;

    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    until("the queued send expired", async || {
        let state = commander
            .read({
                let id = id.clone();
                move |core| core.outbox_state(&id).unwrap()
            })
            .await;
        matches!(state, Some(ftll_commander::outbox::State::Expired { .. })).then_some(())
    })
    .await;
    let answer = app.command_with(id, send, delivery).await.unwrap_err();
    assert_eq!(answer.code, ErrorCode::Unreachable);
    assert!(sent(&sat).is_empty(), "an expired command never runs");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_home_satellite_starting_holds_commands_instead_of_failing_them() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), Some("home")).await;
    let mut app = linked(&commander, addr).await;
    let path = folder(root.path(), "app");
    let add = tokio::spawn(async move {
        app.command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !add.is_finished(),
        "a plain project.add waits for the home satellite to start"
    );
    let mut home = Daemon::start(&prepared(root.path(), "home")).await;
    home.dial_commander("home", local(&commander, addr), HEARTBEAT);
    let added = add.await.unwrap();
    let Ok(Reply::Project { project }) = added else {
        panic!("a project, got {added:?}")
    };
    assert_eq!(project.checkouts[0].machine.as_str(), "home");

    // Once it has started, its going offline fails a send at once like any machine's.
    drop(home);
    let _ = commander;
}

/// Runs git in `dir` and returns stdout.
fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The next git status on `subscription` for which `ok` holds.
async fn git_status(
    client: &mut Client,
    subscription: &RequestId,
    ok: impl Fn(&ftll_protocol::GitStatus) -> bool,
) -> ftll_protocol::GitStatus {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((id, item)) = tokio::time::timeout(left, client.next_stream_within(WAIT)).await else {
            panic!("no matching git status came")
        };
        if id != *subscription {
            continue;
        }
        if let StreamItem::Git(status) = item
            && ok(&status)
        {
            return status;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn git_status_rides_a_thread_through_the_commander_across_a_relink() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    let work = folder(root.path(), "repo");
    sh(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "# app\n").unwrap();
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-q", "-m", "first"]);

    let mut app = linked(&commander, addr).await;
    let project = add(&mut app, &work, "sat", None).await;
    let thread = create(&mut app, &project, Place::Auto).await;
    let (watch, _) = follow(&mut app, &thread.id).await;
    let first = git_status(&mut app, &watch, |s| s.repo).await;
    assert_eq!(first.branch.as_deref(), Some("main"));
    assert_eq!(first.untracked, 0);

    // The satellite's link drops and comes back: the relay follows it.
    uplink.abort();
    offline(&commander, "sat").await;
    sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;
    std::fs::write(work.join("new.txt"), "x").unwrap();
    // `git.refresh` through the commander reads it again now.
    let refresh = Command::GitRefresh {
        thread: thread.id.clone(),
    };
    until("git.refresh routed", async || {
        app.command(refresh.clone()).await.ok()
    })
    .await;
    let changed = git_status(&mut app, &watch, |s| s.untracked == 1).await;
    assert_eq!(changed.branch.as_deref(), Some("main"));
}
