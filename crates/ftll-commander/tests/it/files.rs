//! Workspace files through the commander: an app linked only to the commander lists, finds and
//! reads files on the machine that has the thread, and a content search is relayed from that
//! machine as it streams; unsubscribing at the commander stops the search on the machine.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::files::{self, Body, GrepQuery, Scope};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, MachineId, Reply, Request, RequestId, StreamItem};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(60);

async fn online(commander: &Commander, id: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        let status = commander
            .read(|core| core.machines())
            .await
            .into_iter()
            .find(|m| m.id.as_str() == id)
            .map(|m| m.status);
        if status == Some(MachineStatus::Online) {
            return;
        }
        assert!(Instant::now() < deadline, "{id} never came online");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A folder of `count` small files, each with `needle` once on its second line.
fn folder(root: &Path, count: usize) {
    for dir in 0..count.div_ceil(1000) {
        let folder = root.join(format!("pkg{dir:02}"));
        std::fs::create_dir_all(&folder).unwrap();
        for n in 0..1000.min(count - dir * 1000) {
            std::fs::write(folder.join(format!("m{n:04}.rs")), "// file\nfn needle() {}\n").unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_and_search_reach_the_threads_machine_through_the_commander() {
    let root = tempfile::tempdir().unwrap();
    let commander = Commander::open_with(&root.path().join("commander"), "hq", None)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander: Arc<Commander> = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let mut satellites = Vec::new();
    for name in ["sat-1", "sat-2"] {
        let data = root.path().join(name);
        std::fs::create_dir_all(&data).unwrap();
        let mut daemon = Daemon::start(&data).await;
        let target = Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(commander.trust().local_credential()),
            iroh: None,
        };
        daemon.dial_commander(name, target, Duration::from_millis(50));
        online(&commander, name).await;
        satellites.push(daemon);
    }
    let app_folder = root.path().join("app");
    folder(&app_folder, 20_000);
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let Ok(Reply::Project { project }) = app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: app_folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-2".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: MachineId::from("sat-2"),
            },
        }))
        .await
    else {
        panic!("a thread")
    };
    let scope = Scope::Thread(thread.id.clone());

    // Find and read route to sat-2, which has the files.
    let found = app
        .command(Command::Files(files::Command::Find {
            scope: scope.clone(),
            query: "pkg03/m0042".into(),
            limit: 5,
        }))
        .await
        .unwrap();
    let Reply::Workspace(files::Reply::Found { matches, indexed, .. }) = found else {
        panic!("{found:?}")
    };
    assert_eq!(matches[0].path, "pkg03/m0042.rs");
    assert!(indexed > 20_000);
    let read = app
        .command(Command::Files(files::Command::Read {
            scope: scope.clone(),
            path: "pkg03/m0042.rs".into(),
        }))
        .await
        .unwrap();
    assert!(matches!(
        read,
        Reply::Workspace(files::Reply::Content { file }) if matches!(file.body, Body::Text { .. })
    ));

    // A search streams through the commander to its last batch.
    let query = |pattern: &str| Request::SubscribeGrep {
        scope: scope.clone(),
        query: GrepQuery {
            pattern: pattern.into(),
            regex: false,
            case_sensitive: false,
        },
    };
    let id: RequestId = "grep-through".into();
    assert_eq!(
        app.request_as(id.clone(), query("needle")).await.unwrap(),
        Reply::Subscribed
    );
    let mut matched = 0;
    loop {
        let (from, item) = app.next_stream_within(WAIT).await;
        let StreamItem::Grep(batch) = item else { continue };
        assert_eq!(from, id);
        matched += batch.files.len();
        if let Some(done) = batch.done {
            assert_eq!(done.stopped, Some(files::GrepStop::Matches));
            break;
        }
    }
    assert!(matched >= files::MAX_GREP_MATCHES as usize);

    // Unsubscribing at the commander stops a search that would read every file on sat-2.
    let sat2 = &satellites[1];
    let before = sat2
        .orchestrator
        .files
        .greps
        .read
        .load(std::sync::atomic::Ordering::SeqCst);
    let id: RequestId = "grep-stopped".into();
    app.request_as(id.clone(), query("nowhere in these files"))
        .await
        .unwrap();
    app.request(Request::Unsubscribe { subscription: id })
        .await
        .unwrap();
    tokio::time::timeout(WAIT, sat2.orchestrator.files.greps.idle())
        .await
        .expect("the search on sat-2 stopped");
    let read = sat2
        .orchestrator
        .files
        .greps
        .read
        .load(std::sync::atomic::Ordering::SeqCst)
        - before;
    assert!(read < 20_000, "stopped early, after {read} files");
    assert_eq!(
        satellites[0]
            .orchestrator
            .files
            .greps
            .read
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "sat-1 never searched"
    );
    for daemon in satellites {
        daemon.stop();
    }
}
