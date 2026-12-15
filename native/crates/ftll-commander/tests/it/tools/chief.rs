//! The Chief of Staff (C1, `docs/CHIEF.md`, PR 1a: a chief that reads), over real links: a
//! commander whose home satellite is the captain host, a repository project on it, and an app.
//!
//! - Commander starts off. Opening it makes its scratch project on the captain host, its named
//!   swarm (hidden from the named swarms) and its thread; opening again changes nothing.
//! - Its thread reads across projects and answers `ftll_chief today`; a thread it launches has an
//!   ordinary thread's reach and no `ftll_chief`.
//! - Apps can't make scratch projects or change the chief as a named swarm.

use ftll_protocol::chief::{self as wire, Chief, State};

use super::*;

fn chief_reply(reply: Result<Reply, ftll_protocol::RpcError>) -> Chief {
    match reply {
        Ok(Reply::Chief(wire::Reply::Chief(chief))) => *chief,
        other => panic!("expected the chief, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commander_opens_once_reads_everything_and_its_crew_does_not() {
    let root = tempfile::tempdir().unwrap();
    let commander = Commander::open_with(
        &root.path().join("commander"),
        "hq",
        Some(MachineId("sat-1".into())),
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _serve = tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    // The captain host has a scratch folder, as `ftll up`'s satellite does.
    let data = prepared(root.path(), "one");
    let mut sat = Daemon::start_with(
        &data,
        ftll_satellite::manage::Options {
            scratch_dir: Some(data.join("scratch")),
            ..Default::default()
        },
    )
    .await;
    sat.dial_commander("sat-1", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-1").await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let project = add(&mut app, &folder(root.path(), "repo"), "sat-1", None).await;
    let other = create(&mut app, &project, "sat-1").await;

    // Off until opened; opened once.
    let off = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await);
    assert_eq!(off.state, State::Off);
    let opened = chief_reply(app.command(Command::Chief(wire::Command::Open)).await);
    let chief_project = opened.project.clone().expect("its scratch project");
    let again = chief_reply(app.command(Command::Chief(wire::Command::Open)).await);
    assert_eq!(
        again.project.as_ref(),
        Some(&chief_project),
        "opening again changes nothing"
    );
    let thread_id = until("Commander's thread", async || {
        let chief = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await);
        chief.thread
    })
    .await;
    let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
    let made = shell
        .projects
        .iter()
        .find(|p| p.id == chief_project)
        .expect("the project is mirrored");
    assert!(made.sidebar.scratch, "a scratch project, not a repository");
    let scratch_threads = shell
        .threads
        .iter()
        .filter(|t| t.project == chief_project)
        .count();
    assert_eq!(
        scratch_threads, 1,
        "only Commander's own thread: the one scratch.create made is gone"
    );
    let chief = commander
        .read({
            let thread = thread_id.clone();
            move |core| ftll_commander::hub::mirrored(core, &thread)
        })
        .await
        .unwrap();

    // It reads across projects, and sees Today.
    let (text, error) = agent(
        &mut app,
        &commander,
        &chief,
        "chief",
        json!({ "action": "today" }),
    )
    .await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["online"], 1, "{text}");
    let (text, error) = agent(
        &mut app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "read", "thread": other.id.as_str() }),
    )
    .await;
    assert!(!error, "Commander reads another project's thread: {text}");

    // Its crew has an ordinary thread's reach.
    let (launched, error) = agent(
        &mut app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "launch", "brief": "say done" }),
    )
    .await;
    assert!(!error, "{launched}");
    let worker_id = ThreadId(
        json_of(&launched)["launched"]["thread"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let worker = until("the worker mirrored", async || {
        let thread = worker_id.clone();
        commander
            .read(move |core| ftll_commander::hub::mirrored(core, &thread))
            .await
    })
    .await;
    let (text, error) = agent(
        &mut app,
        &commander,
        &worker,
        "chief",
        json!({ "action": "today" }),
    )
    .await;
    assert!(error && text.contains("Commander's own tool"), "{text}");
    let (text, error) = agent(
        &mut app,
        &commander,
        &worker,
        "thread",
        json!({ "action": "read", "thread": other.id.as_str() }),
    )
    .await;
    assert!(error, "a crew thread can't read another project's thread: {text}");

    // Only the commander makes scratch projects, and the chief isn't a named swarm to apps.
    let scratch = app
        .command(Command::ScratchCreate { model: None })
        .await
        .unwrap_err();
    assert!(
        scratch.message.contains("Only Commander makes scratch projects"),
        "{scratch:?}"
    );
    let delete = Command::Captain(ftll_protocol::captain::Command::Delete {
        captain: ftll_protocol::captain::CaptainId(wire::ID.into()),
    });
    let refused = app.command(delete).await.unwrap_err();
    assert!(
        refused
            .message
            .contains("Commander is changed from its own screen"),
        "{refused:?}"
    );
}
