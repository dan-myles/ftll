//! The endpoints the headless scripted fleet can't measure. Run with
//! scripts/e2e/perf.sh in a logged-in macOS session. No model is asked to generate text.

use super::{Bench, FTLL, WAIT, Watcher, emit, ms, online, thread_on};
use crate::up::macos::Inspector;
use ftll_client::Update;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, Reply, StreamItem, TurnItemBody};
use ftll_testkit::fleet::{UP_LISTENING, spawn};
use ftll_testkit::{Client, Fleet};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::time::timeout;

/// The regular startup budget deliberately disables OpenCode. Time a default
/// launch separately, through registration and then its first usable session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "real OpenCode process, release only: scripts/e2e/perf.sh"]
async fn cold_start_with_opencode() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    let folder = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(FTLL);
    command
        .args(["up", "--port", "0", "--name", "home", "--data-dir"])
        .arg(&data)
        .env("HOME", home.path())
        .env("FTLL_DATA_DIR", &data)
        .env("FTLL_CONFIG_DIR", home.path().join("config"));
    let start = Instant::now();
    let (child, addr) = spawn(command, UP_LISTENING, "ftll up").unwrap();
    let listening = start.elapsed();
    let up = crate::e2e_delegate::Stopping(child);
    let auth = crate::e2e_delegate::local_auth(&data.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth)).await;
    online(&mut client, "home").await;
    let ready = start.elapsed();
    let thread = thread_on(&mut client, folder.path()).await;
    let session = start.elapsed();
    assert_eq!(thread.backend, "opencode");
    let db = ftll_satellite::store::Store::open(&data.join("satellite/ftlld.sqlite")).unwrap();
    assert!(db.session(&thread.id).unwrap().is_some());
    drop(up);
    emit(
        "up.opencode",
        json!({"listening_ms":ms(listening),"ready_ms":ms(ready),"session_ms":ms(session)}),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "real OpenCode session, release only: scripts/e2e/perf.sh"]
async fn remote_session() {
    let root = tempfile::tempdir().unwrap();
    let fleet = Fleet::with_commander(FTLL, root.path()).unwrap();
    let addr = fleet.commander().addr;
    let satellite = crate::e2e_delegate::satellite(root.path(), "sat-1", addr);
    let mut client = fleet.commander().client().await;
    online(&mut client, "sat-1").await;
    let folder = root.path().join("work");
    std::fs::create_dir(&folder).unwrap();
    let added = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            project: None,
            machine: Some("sat-1".into()),
        }))
        .await
        .unwrap();
    let Reply::Project { project } = added else {
        panic!("add project: {added:?}")
    };
    let watcher = Watcher::start(addr, fleet.commander().credential());
    watcher.until("initial shell", |u| {
        matches!(
            u,
            Update::Stream {
                item: StreamItem::Shell(_),
                ..
            }
        )
    });
    let db = ftll_satellite::store::Store::open(&root.path().join("sat-1/ftlld.sqlite")).unwrap();
    let mut sessions = std::collections::HashSet::new();
    // First use can start a restricted OpenCode server. Keep it out of the warm distribution.
    for i in 0..=5 {
        let place = Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some(format!("session {i}")),
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        });
        let start = Instant::now();
        let reply = client.command(place).await.unwrap();
        let replied = start.elapsed();
        let Reply::Thread { thread } = reply else {
            panic!("create thread: {reply:?}")
        };
        let created = watcher.until("thread creation", |u| {
            matches!(u, Update::Stream {item:StreamItem::Event(record),..}
                if matches!(&record.event, Event::ThreadCreated {thread: t} if t.id == thread.id))
        });
        assert_eq!(thread.backend, "opencode");
        let session = db.session(&thread.id).unwrap().unwrap();
        assert!(!session.0.is_empty() && sessions.insert(session.0));
        emit(
            "placement.session",
            json!({"cold":i==0,"event_ms":ms(created - start),"reply_ms":ms(replied)}),
        );
    }
    drop(watcher);
    drop(satellite);
    fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "real desktop, release only: scripts/e2e/perf.sh"]
async fn send_to_presented_reply() {
    let bench = Bench::start().await;
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("app.sock");
    let mut desktop = tokio::process::Command::new(Path::new(FTLL).with_file_name("ftll-desktop"))
        .current_dir(dir.path())
        .args(["--inspect-socket", "app.sock"])
        .env("FTLL_DATA_DIR", bench.root.path())
        .env("FTLL_CONFIG_DIR", bench.root.path())
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_PORT", bench.fleet.commander().addr.port().to_string())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let socket = timeout(WAIT, async {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        loop {
            tick.tick().await;
            if let Ok(conn) = UnixStream::connect(&socket).await {
                return conn;
            }
            assert!(desktop.try_wait().unwrap().is_none(), "desktop exited");
        }
    })
    .await
    .expect("desktop socket");
    let mut ui = Inspector(BufReader::new(socket));
    for key in [format!("thread-{}", bench.thread.id), "composer-input".into()] {
        ui.call("wait", json!({"window":"main","key":key})).await;
        ui.call("input", json!({"window":"main","type":"click","key":key}))
            .await;
    }
    ui.call("input", json!({"window":"main","type":"type","text":"ping"}))
        .await;
    ui.call("wait", json!({"window":"main","key":"send","text":"ping"}))
        .await;
    // One word, in an empty thread. Rune's wait predicate runs on the presented
    // tree. Unlike an echo, the prompt cannot satisfy the reply predicate.
    let started = Instant::now();
    ui.call("input", json!({"window":"main","type":"click","key":"send"}))
        .await;
    ui.call("wait", json!({"window":"main","text":"pong"})).await;
    let shown = started.elapsed();
    let token = bench.watcher.until("first token", |u| {
        Watcher::event(u, &bench.thread, |e| matches!(e, Event::ItemTextAppended { .. }))
    });
    bench.watcher.until("finished run", |u| {
        Watcher::event(u, &bench.thread, |e| matches!(e, Event::RunFinished { .. }))
    });
    let snapshot = bench
        .satellite_log()
        .thread_snapshot(&bench.thread.id)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.runs.len(), 1);
    assert!(snapshot.items.iter().any(|item| matches!(&item.body, TurnItemBody::AssistantMessage { text, streaming: false } if text == "pong")));
    emit(
        "desktop.send",
        json!({"client_ms":ms(token-started),"shown_ms":ms(shown)}),
    );
    desktop.kill().await.unwrap();
    drop(bench.watcher);
    bench.fleet.stop().unwrap();
}
