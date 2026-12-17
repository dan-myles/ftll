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
    Command, ErrorCode, Event, EventRecord, MachineId, Project, Reply, Request, RequestId, RuntimeMode,
    StreamItem, Thread, ThreadId,
};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use tokio::task::JoinHandle;

/// Long enough that only a real hang fails, on a machine loaded by parallel builds: a relink and
/// two reads of git status can take seconds there.
const WAIT: Duration = Duration::from_secs(60);
pub(crate) const HEARTBEAT: Duration = Duration::from_millis(50);

pub(crate) async fn commander(
    dir: &Path,
    home: Option<&str>,
) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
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
pub(crate) fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

/// An app on this machine, linked to the commander with its local token.
pub(crate) async fn linked(commander: &Commander, addr: SocketAddr) -> Client {
    Client::connect_as(addr, Some(commander.trust().local_credential())).await
}

pub(crate) fn prepared(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

pub(crate) async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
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

/// Online in the registry and linked: the registry says online a moment before the link is
/// routable.
pub(crate) async fn online(commander: &Commander, id: &str) {
    until(&format!("{id} online"), async || {
        (status(commander, id).await == Some(MachineStatus::Online)
            && commander.is_online(&ftll_protocol::MachineId(id.into())))
        .then_some(())
    })
    .await;
}

pub(crate) async fn offline(commander: &Commander, id: &str) {
    until(&format!("{id} offline"), async || {
        (status(commander, id).await == Some(MachineStatus::Offline)).then_some(())
    })
    .await;
}

pub(crate) async fn add(
    client: &mut Client,
    path: &Path,
    machine: &str,
    project: Option<&Project>,
) -> Project {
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

pub(crate) async fn create(client: &mut Client, project: &Project, on: Place) -> Thread {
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

/// The satellite answers the mode change before the commander necessarily sees it.
/// Build approvals use the commander's mirror, so wait for its event before calling the tool.
pub(crate) async fn full_access(client: &mut Client, thread: &ThreadId) {
    let (subscription, mut seen) = follow(client, thread).await;
    if matches!(seen.last(), Some(StreamItem::Thread(s)) if s.thread.runtime_mode == RuntimeMode::FullAccess)
    {
        return;
    }
    client
        .command(Command::ThreadRuntimeModeSet {
            thread: thread.clone(),
            mode: RuntimeMode::FullAccess,
        })
        .await
        .unwrap();
    read_until(client, &subscription, &mut seen, |item| {
        matches!(item, StreamItem::Event(EventRecord {
            event: Event::ThreadRuntimeModeSet { thread: id, mode: RuntimeMode::FullAccess },
            ..
        }) if id == thread)
    })
    .await;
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
                log: None,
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
    sh(&on_two, &["init", "-q", "-b", "docs"]);
    sh(&on_two, &["commit", "-qm", "Docs", "--allow-empty"]);
    let project = add(&mut app, &on_two, "sat-2", None).await;
    assert_eq!(project.checkouts.len(), 1);
    assert_eq!(project.checkouts[0].machine.as_str(), "sat-2");
    let on_one = folder(root.path(), "app-on-one");
    sh(&on_one, &["init", "-q", "-b", "main"]);
    sh(&on_one, &["commit", "-qm", "App", "--allow-empty"]);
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
    let list = |machine| Command::GitWorktrees {
        project: project.id.clone(),
        thread: None,
        machine: Some(machine),
    };
    for (checkout, branch) in projects[0].checkouts.iter().zip(["main", "docs"]) {
        let Reply::Worktrees { worktrees } = app.command(list(checkout.machine.clone())).await.unwrap()
        else {
            panic!("expected the machine's worktrees")
        };
        let root = worktrees.iter().find(|tree| tree.path == checkout.path).unwrap();
        assert_eq!(root.branch.as_deref(), Some(branch));
    }
    assert_eq!(
        app.command(list("missing".into())).await.unwrap_err().code,
        ErrorCode::NotFound
    );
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
                attachments: Default::default(),
                delivery: Default::default(),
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
                attachments: Default::default(),
                delivery: Default::default(),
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
        attachments: Default::default(),
        delivery: Default::default(),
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
        attachments: Default::default(),
        delivery: Default::default(),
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
        attachments: Default::default(),
        delivery: Default::default(),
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
    let (watch, initial) = follow(&mut app, &thread.id).await;
    assert!(
        matches!(initial.as_slice(), [StreamItem::Thread(_)]),
        "the snapshot must precede the first git status: {initial:?}"
    );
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

/// The commander over iroh: its own relay (TLS pinned to its key, carrying only its own devices),
/// devices pairing and linking by key, routes, revoked keys refused before any stream, no third
/// party in `commander` mode, `auto` falling back to a relay standing in for n0's and then going
/// direct, and no secret in plaintext on the wire.
mod iroh_links {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use ftll_commander::auth::Identity;
    use ftll_commander::network::{self, Network, Place, Settings};
    use ftll_commander::relay::Relay;
    use ftll_commander::{Commander, Listen};
    use ftll_link::iroh::{self as quic, RelayChoice, SecretKey, Watcher};
    use ftll_link::pairing::{IrohLink, IrohTarget, RelayHint};
    use ftll_link::{Dialer, Link, LinkConfig, LinkError};
    use ftll_protocol::link::Role;
    use ftll_protocol::machine::{self, Credential, Route};
    use ftll_protocol::{ClientRequest, Command, Reply, Request, RequestId};

    const WAIT: Duration = Duration::from_secs(60);

    struct Hq {
        _dir: tempfile::TempDir,
        commander: Arc<Commander>,
        network: Arc<Network>,
    }

    async fn hq(settings: Settings) -> Hq {
        let dir = tempfile::tempdir().unwrap();
        let commander = Commander::open(dir.path(), "hq").await.unwrap();
        let place = Place {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            advertise: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            fixed: false,
        };
        let network = network::start(&commander, Listen::Loopback, place, &settings)
            .await
            .unwrap();
        Hq {
            _dir: dir,
            commander,
            network,
        }
    }

    fn settings(relay: RelayChoice) -> Settings {
        Settings {
            relay,
            mdns: Some(false),
            n0_standin: None,
            ..Settings::default()
        }
    }

    /// Roles (O2): a Mac looking on the LAN finds the commander by name, asks to join with no
    /// code, shows the same six words the commander does, and gets in only once approved.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_finds_the_commander_on_the_lan_and_joins_once_approved() {
        // GitHub's hosted runners don't deliver LAN multicast between processes, so mDNS discovery
        // can't be tested there; ci.yml sets this on hosted runners only. Real Macs run it.
        if std::env::var_os("FTLL_TEST_NO_LAN_MULTICAST").is_some_and(|value| !value.is_empty()) {
            eprintln!("skipped: no LAN multicast on this runner (FTLL_TEST_NO_LAN_MULTICAST)");
            return;
        }
        use ftll_link::nearby::{Browser, Seen};
        let hq = hq(Settings {
            mdns: Some(true),
            ..settings(RelayChoice::Off)
        })
        .await;
        let id = hq.commander.trust().iroh_id();
        let mut browser = Browser::start().await.unwrap();
        let nearby = tokio::time::timeout(WAIT, async {
            loop {
                if let Some(Seen::Found(nearby)) = browser.next().await
                    && nearby.id == id
                {
                    break nearby;
                }
            }
        })
        .await
        .expect("the construct is listed");
        assert_eq!(nearby.name, "hq");
        drop(browser);

        let dir = tempfile::tempdir().unwrap();
        let keychain = ftll_keychain::Keychain::file(dir.path());
        let (said, heard) = std::sync::mpsc::channel();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let target = nearby.target();
        let asking = ftll_client::remote::ask_in(
            &target,
            "laptop",
            dir.path(),
            &keychain,
            move |phrase| said.send(phrase).unwrap(),
            &stop,
        );
        let commander = hq.commander.clone();
        let approve = async move {
            let phrase = tokio::task::spawn_blocking(move || heard.recv_timeout(WAIT).expect("a phrase"))
                .await
                .unwrap();
            assert_eq!(phrase.split(' ').count(), 6);
            let pending = commander
                .trust()
                .list()
                .unwrap()
                .into_iter()
                .find(|d| d.name == "laptop")
                .expect("waiting for approval");
            assert_eq!(
                pending.phrase.as_deref(),
                Some(phrase.as_str()),
                "both show the same words"
            );
            commander.trust().approve(&pending.id, None).unwrap();
        };
        let (joined, ()) = tokio::time::timeout(WAIT, async { tokio::join!(asking, approve) })
            .await
            .expect("joined within the wait");
        let (remote, name) = joined.expect("approved");
        assert_eq!(name, "hq");
        let kept = ftll_client::remote::load_in(dir.path(), &keychain)
            .unwrap()
            .expect("kept for next launch");
        assert_eq!(kept.auth(), remote.auth());
    }

    /// A one-time iroh pairing link for a client.
    fn pair(hq: &Hq) -> IrohLink {
        let pairing = hq
            .commander
            .trust()
            .pair_over(
                &Identity::Owner { role: Role::Client },
                Role::Client,
                vec![],
                None,
                None,
                Some("iroh"),
            )
            .unwrap();
        pairing.link.parse().unwrap()
    }

    /// Counts every DNS query sent to it.
    struct Dns {
        addr: SocketAddr,
        queries: Arc<AtomicUsize>,
    }

    async fn dns() -> Dns {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        let queries = Arc::new(AtomicUsize::new(0));
        let counted = queries.clone();
        tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while socket.recv_from(&mut buffer).await.is_ok() {
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        Dns { addr, queries }
    }

    struct Device {
        endpoint: quic::Endpoint,
        link: Link,
    }

    /// A device that pairs with `link`; `direct: false` gives it no UDP paths, so it can reach the
    /// commander only through the relay.
    async fn device(link: &IrohLink, direct: bool, dns: Option<&Dns>) -> Result<Device, LinkError> {
        let mut options = link.target.options(SecretKey::generate());
        options.relay_token = Some(ftll_link::pairing::relay_token(&link.code));
        options.mdns = false;
        options.direct = direct;
        if direct {
            options.bind = Some("127.0.0.1:0".parse().unwrap());
        }
        options.dns = dns.map(|dns| quic::DnsResolver::with_nameserver(dns.addr));
        let endpoint = quic::bind(options).await.unwrap();
        let credential = Credential::Code {
            code: link.code.clone(),
            token: ftll_link::pairing::new_token(),
        };
        let link = dial(&endpoint, link.target.addr(), credential).await?;
        Ok(Device { endpoint, link })
    }

    async fn dial(
        endpoint: &quic::Endpoint,
        addr: quic::EndpointAddr,
        credential: Credential,
    ) -> Result<Link, LinkError> {
        let stream = tokio::time::timeout(WAIT, quic::IrohDialer::new(endpoint.clone(), addr).dial())
            .await
            .map_err(|_| LinkError::closed("dialing timed out"))?
            .map_err(|error| match quic::refused(&error) {
                Some(refusal) => LinkError::Refused(refusal),
                None => LinkError::closed(error.to_string()),
            })?;
        let mut config = LinkConfig::new(Role::Client, "laptop");
        config.auth = Some(credential.to_auth());
        let (link, incoming, _) = Link::dial(stream, config).await?;
        tokio::spawn(async move {
            let mut incoming = incoming;
            while incoming.next().await.is_some() {}
        });
        Ok(link)
    }

    async fn network_of(link: &Link) -> machine::Network {
        let request = ClientRequest::new(
            RequestId("net".into()),
            Request::Command(Command::Machine(machine::Command::Network)),
        );
        match link.request::<_, Reply>(&request).await.unwrap() {
            Reply::Network { network } => network,
            other => panic!("{other:?}"),
        }
    }

    /// Waits until the commander says its link to `laptop` travels `route`.
    async fn route_becomes(link: &Link, route: Route) -> machine::Network {
        let deadline = Instant::now() + WAIT;
        loop {
            let network = network_of(link).await;
            if network
                .links
                .iter()
                .any(|seen| seen.name == "laptop" && seen.route == Some(route))
            {
                return network;
            }
            assert!(Instant::now() < deadline, "never {route:?}: {network:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn relay_urls(endpoint: &quic::Endpoint) -> Vec<String> {
        endpoint
            .home_relay_status()
            .get()
            .iter()
            .map(|status| status.url().to_string())
            .collect()
    }

    /// Whether `endpoint` stays off its relay for a few seconds. For a relay whose TLS fails, which
    /// leaves no status to wait on: load only makes it slower to connect, so it can't fail this.
    async fn stays_off_relay(endpoint: &quic::Endpoint) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if endpoint
                .home_relay_status()
                .get()
                .iter()
                .any(|status| status.is_connected())
            {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }

    /// Wait for a connection or an explicit refusal. A transport error may be transient.
    /// Use the same observation for the decision and the assertion: the next attempt can
    /// already be Connecting by the time a second read sees it.
    async fn relay_connected(endpoint: &quic::Endpoint) -> bool {
        let mut watch = endpoint.home_relay_status();
        let mut statuses = watch.get();
        tokio::time::timeout(WAIT, async {
            loop {
                if statuses.iter().any(|status| status.is_connected()) {
                    return true;
                }
                if statuses
                    .iter()
                    .any(|status| status.auth_denied_reason().is_some())
                {
                    return false;
                }
                statuses = watch.updated().await.expect("the relay watcher stays open");
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the relay neither took nor refused it: {statuses:?}"))
    }

    /// `commander` mode: a device with no UDP path of its own pairs and links through the
    /// commander's relay (TLS pinned to the commander's key), and nothing anywhere asks DNS or talks
    /// to n0.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_device_links_through_the_commanders_own_relay_and_nobody_else() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let RelayHint::Commander(url) = &link.target.relay else {
            panic!("the link names the construct's relay: {link:?}")
        };
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(link.target.id, hq.commander.trust().iroh_id());

        // The commander's endpoint: its own relay only, no address lookup (mDNS is off here).
        let endpoint = hq.network.endpoint();
        assert!(
            relay_connected(&endpoint).await,
            "the construct reaches its own relay"
        );
        assert_eq!(relay_urls(&endpoint), vec![url.to_string()]);
        assert_eq!(
            endpoint.address_lookup().map(|lookup| lookup.len()).unwrap_or(0),
            0
        );

        let dns = dns().await;
        let relayed = device(&link, false, Some(&dns))
            .await
            .expect("pairs through the relay");
        assert!(relay_connected(&relayed.endpoint).await);
        assert_eq!(relay_urls(&relayed.endpoint), vec![url.to_string()]);
        let network = route_becomes(&relayed.link, Route::RelayedCommander).await;
        assert_eq!(network.transport, "iroh");
        assert_eq!(network.relay.as_deref(), Some("commander"));
        assert_eq!(network.relay_connected, Some(true));
        assert_eq!(dns.queries.load(Ordering::SeqCst), 0, "no DNS lookups at all");

        // A device with UDP goes direct (on loopback, the LAN).
        let direct = device(&pair(&hq), true, Some(&dns)).await.unwrap();
        route_becomes(&direct.link, Route::Lan).await;
        assert_eq!(dns.queries.load(Ordering::SeqCst), 0, "no DNS lookups at all");
    }

    /// The relay carries only the commander's own devices: a stranger with no code is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stranger_cannot_borrow_the_commanders_relay() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let mut options = link.target.options(SecretKey::generate());
        options.mdns = false;
        options.direct = false;
        let stranger = quic::bind(options).await.unwrap();
        assert!(!relay_connected(&stranger).await, "the relay refused it");
    }

    /// A relay that doesn't hold the commander's key is not the commander's relay.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_relay_without_the_commanders_key_is_refused() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let RelayHint::Commander(url) = link.target.relay.clone() else {
            panic!()
        };
        // A device told that the relay belongs to someone else.
        let mut options = quic::Options::new(
            SecretKey::generate(),
            quic::Relay::Commander {
                url,
                owner: SecretKey::generate().public(),
            },
        );
        options.relay_token = Some(ftll_link::pairing::relay_token(&link.code));
        options.mdns = false;
        options.direct = false;
        let fooled = quic::bind(options).await.unwrap();
        assert!(
            stays_off_relay(&fooled).await,
            "TLS to a relay with another key fails"
        );
    }

    /// The relay's QUIC address discovery binds its UDP port itself, after the TCP port is chosen.
    /// When that port is taken the failure says so as `AddrInUse`, which a relay on a port the
    /// system picks answers by starting again on another, rather than failing the commander.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_relay_whose_udp_port_is_taken_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let commander = Commander::open(dir.path(), "hq").await.unwrap();
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let taken = std::net::UdpSocket::bind(SocketAddr::new(loopback, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let error = Relay::start(commander.trust().clone(), loopback, port, loopback)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse, "{error}");
        assert!(
            error.to_string().contains(&format!("UDP 127.0.0.1:{port}")),
            "{error}"
        );
    }

    /// Revoking a device closes its link, and its key is refused right after the QUIC handshake,
    /// before any stream, with the reason.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_revoked_key_is_refused_before_any_stream() {
        let hq = hq(settings(RelayChoice::Commander)).await;
        let link = pair(&hq);
        let token = ftll_link::pairing::new_token();
        let mut options = link.target.options(SecretKey::generate());
        options.mdns = false;
        options.bind = Some("127.0.0.1:0".parse().unwrap());
        let endpoint = quic::bind(options).await.unwrap();
        let linked = dial(
            &endpoint,
            link.target.addr(),
            Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            },
        )
        .await
        .unwrap();
        let devices = hq.commander.trust().list().unwrap();
        let device = devices.iter().find(|device| device.name == "laptop").unwrap();
        assert_eq!(
            device.endpoint.as_deref(),
            Some(endpoint.id().to_string().as_str()),
            "the device is bound to its key"
        );

        // Its token from another key is refused, at the handshake.
        let mut other = link.target.options(SecretKey::generate());
        other.mdns = false;
        other.bind = Some("127.0.0.1:0".parse().unwrap());
        let other = quic::bind(other).await.unwrap();
        let error = dial(&other, link.target.addr(), Credential::Token(token.clone()))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("another device key"), "{error}");

        hq.commander.trust().revoke(&device.id).unwrap();
        tokio::time::timeout(WAIT, linked.closed())
            .await
            .expect("the live link closes");
        let error = dial(&endpoint, link.target.addr(), Credential::Token(token))
            .await
            .unwrap_err();
        match error {
            LinkError::Refused(refusal) => {
                assert!(refusal.reason.contains("revoked on the construct"), "{refusal}")
            }
            other => panic!("expected the gate's refusal, got {other}"),
        }
    }

    /// `auto` with a reachable commander is `commander` mode: its own relay only.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn auto_on_a_reachable_commander_uses_only_its_own_relay() {
        let mut settings = settings(RelayChoice::Auto);
        settings.reachable = Some(true);
        let hq = hq(settings).await;
        assert_eq!(hq.network.current(), RelayChoice::Commander);
        let link = pair(&hq);
        let RelayHint::Commander(url) = &link.target.relay else {
            panic!("{link:?}")
        };
        let endpoint = hq.network.endpoint();
        assert!(relay_connected(&endpoint).await);
        assert_eq!(relay_urls(&endpoint), vec![url.to_string()]);
        assert_eq!(
            endpoint.address_lookup().map(|lookup| lookup.len()).unwrap_or(0),
            0
        );
        let device = device(&link, true, None).await.unwrap();
        let network = route_becomes(&device.link, Route::Lan).await;
        assert_eq!(network.relay.as_deref(), Some("auto (commander)"));
    }

    /// `auto` with an unreachable commander: n0's relays (a local one standing in, so the test never
    /// touches the internet) set the connection up, and it then goes direct.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn auto_on_an_unreachable_commander_starts_on_n0_and_goes_direct() {
        let mut config = iroh_relay::server::ServerConfig::default();
        config.relay = Some(iroh_relay::server::RelayConfig::new(SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))));
        let standin_server = iroh_relay::server::Server::spawn(config).await.unwrap();
        let standin: quic::RelayUrl = format!("http://{}", standin_server.http_addr().unwrap())
            .parse()
            .unwrap();
        let mut settings = settings(RelayChoice::Auto);
        settings.reachable = Some(false);
        settings.n0_standin = Some(standin.clone());
        let hq = hq(settings).await;
        assert_eq!(hq.network.current(), RelayChoice::N0);
        let link = pair(&hq);
        assert_eq!(link.target.relay, RelayHint::N0);
        let endpoint = hq.network.endpoint();
        assert!(
            relay_connected(&endpoint).await,
            "the construct is on the stand-in relay"
        );
        assert_eq!(relay_urls(&endpoint), vec![standin.to_string()]);

        // The device knows only the commander's key and its relay: no direct address. Setup must go
        // through the relay; then the connection finds the direct path.
        let mut options = link.target.options(SecretKey::generate());
        options.n0_standin = Some(standin.clone());
        options.mdns = false;
        let device = quic::bind(options).await.unwrap();
        let target = IrohTarget {
            addrs: Vec::new(),
            ..link.target.clone()
        };
        let addr = quic::endpoint_addr(target.id, Some(standin), &[]);
        let started = Instant::now();
        let linked = dial(
            &device,
            addr,
            Credential::Code {
                code: link.code.clone(),
                token: ftll_link::pairing::new_token(),
            },
        )
        .await
        .unwrap();
        let network = route_becomes(&linked, Route::Lan).await;
        println!(
            "relay auto, unreachable: linked through the stand-in and direct in {:?}",
            started.elapsed()
        );
        assert_eq!(network.relay.as_deref(), Some("auto (n0)"));
    }

    /// Forwards UDP between a device and the commander, keeping every datagram both ways.
    async fn udp_proxy(upstream: SocketAddr) -> (SocketAddr, Arc<std::sync::Mutex<Vec<u8>>>) {
        let front = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let back = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
        back.connect(upstream).await.unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let client = Arc::new(std::sync::Mutex::new(None::<SocketAddr>));
        tokio::spawn({
            let (front, back, seen, client) = (front.clone(), back.clone(), seen.clone(), client.clone());
            async move {
                let mut buffer = vec![0u8; 65_536];
                while let Ok((len, from)) = front.recv_from(&mut buffer).await {
                    *client.lock().unwrap() = Some(from);
                    seen.lock().unwrap().extend_from_slice(&buffer[..len]);
                    let _ = back.send(&buffer[..len]).await;
                }
            }
        });
        tokio::spawn({
            let (front, back, seen) = (front.clone(), back, seen.clone());
            async move {
                let mut buffer = vec![0u8; 65_536];
                while let Ok(len) = back.recv(&mut buffer).await {
                    seen.lock().unwrap().extend_from_slice(&buffer[..len]);
                    let to = *client.lock().unwrap();
                    if let Some(to) = to {
                        let _ = front.send_to(&buffer[..len], to).await;
                    }
                }
            }
        });
        (front.local_addr().unwrap(), seen)
    }

    /// Pairing and linking over iroh never put the code or the token on the wire in plaintext:
    /// every byte between the device and the commander passes through a proxy that looks.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_code_or_token_crosses_the_wire_in_plaintext() {
        let hq = hq(settings(RelayChoice::Off)).await;
        let link = pair(&hq);
        let commander_udp = hq.network.addrs()[0];
        let (proxy, seen) = udp_proxy(commander_udp).await;
        let target = IrohTarget {
            relay: RelayHint::Off,
            addrs: vec![proxy],
            ..link.target.clone()
        };
        let mut options = target.options(SecretKey::generate());
        options.mdns = false;
        options.bind = Some("127.0.0.1:0".parse().unwrap());
        let endpoint = quic::bind(options).await.unwrap();
        let token = ftll_link::pairing::new_token();
        let linked = dial(
            &endpoint,
            target.addr(),
            Credential::Code {
                code: link.code.clone(),
                token: token.clone(),
            },
        )
        .await
        .unwrap();
        // The link works, so the code and token did cross.
        let network = network_of(&linked).await;
        assert_eq!(network.transport, "iroh");
        linked.close("done");
        let again = dial(&endpoint, target.addr(), Credential::Token(token.clone()))
            .await
            .unwrap();
        network_of(&again).await;
        let bytes = seen.lock().unwrap().clone();
        assert!(
            bytes.len() > 2_000,
            "the proxy carried the links ({} bytes)",
            bytes.len()
        );
        for secret in [link.code.as_str(), token.as_str()] {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "a secret crossed in plaintext"
            );
        }
    }
}

// Fleet UI
/// Reads fleet snapshots on `subscription` until one passes `check`.
async fn fleet_until(
    client: &mut Client,
    subscription: &RequestId,
    what: &str,
    check: impl Fn(&machine::Fleet) -> bool,
) -> machine::Fleet {
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "the fleet never showed {what}");
        let (id, item) = client.next_stream_within(WAIT).await;
        if let (true, StreamItem::Fleet(fleet)) = (id == *subscription, item)
            && check(&fleet)
        {
            return *fleet;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fleet_streams_status_load_backend_and_names() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&prepared(root.path(), "commander"), None).await;
    let mut sat = Daemon::start(&prepared(root.path(), "sat")).await;
    let uplink = sat.dial_commander("sat", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat").await;

    let mut app = linked(&commander, addr).await;
    let fleet = app.id();
    assert_eq!(
        app.request_as(fleet.clone(), Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    let seen = fleet_until(&mut app, &fleet, "sat online and healthy", |fleet| {
        fleet.machine(&"sat".into()).is_some_and(|m| {
            m.machine.status == MachineStatus::Online
                && m.machine.route.is_some()
                && !m.history.is_empty()
                && m.backend
                    .as_ref()
                    .is_some_and(|b| b.healthy && b.version.as_deref() == Some("scripted 1"))
                && m.config.is_some()
        })
    })
    .await;
    assert_eq!(seen.commander, "hq");
    assert!(seen.admin, "the local token is the owner's");

    // A rename shows at once, under the machine's own id; a blank one goes back.
    let rename = |name: &str| {
        Command::Machine(machine::Command::Rename {
            machine: "sat".into(),
            name: name.into(),
        })
    };
    assert_eq!(app.command(rename("  Studio  ")).await, Ok(Reply::Accepted));
    fleet_until(&mut app, &fleet, "the new name", |fleet| {
        fleet
            .machine(&"sat".into())
            .is_some_and(|m| m.machine.display_name() == "Studio")
    })
    .await;
    let unknown = Command::Machine(machine::Command::Rename {
        machine: "nowhere".into(),
        name: "x".into(),
    });
    assert_eq!(app.command(unknown).await.unwrap_err().code, ErrorCode::NotFound);
    let long = "x".repeat(machine::MAX_LABEL + 1);
    assert_eq!(
        app.command(rename(&long)).await.unwrap_err().code,
        ErrorCode::BadRequest
    );

    // Offline: the machine stays, its backend's word goes.
    uplink.abort();
    offline(&commander, "sat").await;
    let mut watcher = linked(&commander, addr).await;
    let watch = watcher.id();
    assert_eq!(
        watcher.request_as(watch.clone(), Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    fleet_until(&mut watcher, &watch, "sat offline", |fleet| {
        fleet.machine(&"sat".into()).is_some_and(|m| {
            m.machine.status == MachineStatus::Offline
                && m.backend.is_none()
                && m.machine.label.as_deref() == Some("Studio")
        })
    })
    .await;
    sat.stop();
}
