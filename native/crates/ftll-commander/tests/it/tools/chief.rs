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

struct World {
    root: tempfile::TempDir,
    commander: Arc<Commander>,
    app: Client,
    project: Project,
    other: Thread,
    _sat: Daemon,
    _serve: JoinHandle<()>,
}

/// A commander whose home satellite is the captain host (with a scratch folder, as `ftll up`'s
/// is), a repository project on it with one thread, and an app.
async fn world() -> World {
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
    let serve = tokio::spawn({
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

    World {
        root,
        commander,
        app,
        project,
        other,
        _sat: sat,
        _serve: serve,
    }
}

/// Opens Commander and waits for its thread.
async fn open(world: &mut World) -> Thread {
    let opened = chief_reply(world.app.command(Command::Chief(wire::Command::Open)).await);
    assert!(opened.project.is_some());
    let thread_id = until("Commander's thread", async || {
        chief_reply(world.app.command(Command::Chief(wire::Command::Snapshot)).await).thread
    })
    .await;
    let commander = world.commander.clone();
    until("Commander's thread mirrored", async || {
        let thread = thread_id.clone();
        commander
            .read(move |core| ftll_commander::hub::mirrored(core, &thread))
            .await
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commander_opens_once_reads_everything_and_its_crew_does_not() {
    let mut world = world().await;
    let (commander, other) = (world.commander.clone(), world.other.clone());
    let app = &mut world.app;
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
    let (text, error) = agent(app, &commander, &chief, "chief", json!({ "action": "today" })).await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["online"], 1, "{text}");
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "read", "thread": other.id.as_str() }),
    )
    .await;
    assert!(!error, "Commander reads another project's thread: {text}");

    // Its crew has an ordinary thread's reach.
    let (launched, error) = agent(
        app,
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
    let (text, error) = agent(app, &commander, &worker, "chief", json!({ "action": "today" })).await;
    assert!(error && text.contains("Commander's own tool"), "{text}");
    let (text, error) = agent(
        app,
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

/// C1 1b, a chief that acts, safely: it launches in a repository's project with a reason, and
/// each act is an audit row; a launch past today's token budget is refused (work in flight counts
/// through its reservation); a batch over its item cap is refused; paused, it starts nothing and
/// isn't woken, and resumes when a person says; its follow-ups are a ledger it reads back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commander_acts_within_its_budgets_is_audited_and_pauses() {
    let mut world = world().await;
    let chief = open(&mut world).await;
    let (commander, project) = (world.commander.clone(), world.project.clone());
    let app = &mut world.app;
    let db = || rusqlite::Connection::open(world_db(&world.root)).unwrap();

    // It launches in the repository's project, saying why.
    let (launched, error) = agent(
        app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "launch", "brief": "say done", "project": project.id.as_str(), "reason": "the user asked for a check" }),
    )
    .await;
    assert!(!error, "{launched}");
    let (text, _) = agent(app, &commander, &chief, "chief", json!({ "action": "activity" })).await;
    let activity = json_of(&text);
    assert!(
        activity["activity"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["action"] == "thread.launch" && row["reason"] == "the user asked for a check"),
        "{text}"
    );

    // Past today's budget, nothing more starts.
    db().execute(
        "INSERT INTO chief_usage (run, thread, tokens, at) VALUES ('earlier', 't', 1950000, ?1)",
        [ftll_store::now()],
    )
    .unwrap();
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "launch", "brief": "say done", "project": project.id.as_str(), "reason": "more" }),
    )
    .await;
    assert!(error && text.contains("today's budget"), "{text}");
    db().execute("DELETE FROM chief_usage WHERE run = 'earlier'", [])
        .unwrap();

    // A batch over its item cap is refused.
    let items: Vec<_> = (0..21).map(|n| json!({ "key": format!("item-{n}") })).collect();
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "swarm",
        json!({ "action": "launch", "project": project.id.as_str(), "brief": "say done", "items": items, "reason": "too big" }),
    )
    .await;
    assert!(error && text.contains("at most 20"), "{text}");

    // Paused, it starts nothing; resumed, it can again.
    let paused = chief_reply(
        app.command(Command::Chief(wire::Command::Pause { stop_work: true }))
            .await,
    );
    assert_eq!(paused.state, State::Paused);
    assert!(paused.today.paused.is_some());
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "thread",
        json!({ "action": "launch", "brief": "say done", "project": project.id.as_str(), "reason": "while paused" }),
    )
    .await;
    assert!(error && text.contains("paused"), "{text}");
    let resumed = chief_reply(app.command(Command::Chief(wire::Command::Resume)).await);
    assert_ne!(resumed.state, State::Paused);

    // Its follow-ups: added, listed, closed.
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "chief",
        json!({ "action": "follow_up", "what": "check the nightly", "owner": "the repo's swarm", "check_in_minutes": 60, "reason": "the user asked" }),
    )
    .await;
    assert!(!error, "{text}");
    let id = json_of(&text)["follow_up"].as_i64().unwrap();
    let (text, _) = agent(
        app,
        &commander,
        &chief,
        "chief",
        json!({ "action": "follow_ups" }),
    )
    .await;
    assert_eq!(
        json_of(&text)["follow_ups"][0]["what"],
        "check the nightly",
        "{text}"
    );
    let (text, error) = agent(
        app,
        &commander,
        &chief,
        "chief",
        json!({ "action": "close_follow_up", "id": id, "reason": "done" }),
    )
    .await;
    assert!(!error, "{text}");
    let (text, _) = agent(
        app,
        &commander,
        &chief,
        "chief",
        json!({ "action": "follow_ups" }),
    )
    .await;
    assert!(
        json_of(&text)["follow_ups"].as_array().unwrap().is_empty(),
        "{text}"
    );
}

fn world_db(root: &tempfile::TempDir) -> std::path::PathBuf {
    root.path().join("commander").join("commander.sqlite")
}

/// C1 1c, decisions: what Commander may not do alone (deleting a thread, here) becomes a decision
/// in the user's queue that shows the exact command; approving runs exactly that, once; a command
/// changed after it was asked is refused; approving while Commander is paused is refused; declining
/// doesn't run it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commander_asks_the_user_before_outward_acts() {
    use ftll_protocol::queue::{self, Answer};

    let mut world = world().await;
    let chief = open(&mut world).await;
    let (commander, project, other) = (
        world.commander.clone(),
        world.project.clone(),
        world.other.clone(),
    );
    let app = &mut world.app;
    let db = || rusqlite::Connection::open(world_db(&world.root)).unwrap();
    let ask = async |app: &mut Client, thread: &Thread| {
        let (text, error) = agent(
            app,
            &commander,
            &chief,
            "thread",
            json!({ "action": "delete", "thread": thread.id.as_str(), "reason": "it is a stale experiment" }),
        )
        .await;
        assert!(error && text.contains("Asked the user"), "{text}");
        text.split("decision chief:")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .unwrap()
            .to_owned()
    };
    let answer = async |app: &mut Client, id: &str, text: &str| {
        app.command(Command::Queue(queue::Command::Answer {
            entry: format!("chief:{id}"),
            answer: Answer::Text { text: text.into() },
        }))
        .await
    };

    // Asked: the queue shows the exact command, and nothing ran.
    let first = ask(app, &other).await;
    let queue = commander
        .read(|core| {
            ftll_commander::queue::snapshot(core, ftll_store::now())
                .unwrap()
                .0
        })
        .await;
    let entry = queue
        .entries
        .iter()
        .find(|e| e.key == format!("chief:{first}"))
        .unwrap();
    assert!(
        entry.detail.contains("thread.delete") && entry.detail.contains(other.id.as_str()),
        "{}",
        entry.detail
    );
    assert!(
        entry.detail.contains("it is a stale experiment"),
        "{}",
        entry.detail
    );
    assert_eq!(entry.options, ["Approve", "Decline"]);

    // Paused, approving is refused and it keeps waiting.
    chief_reply(
        app.command(Command::Chief(wire::Command::Pause { stop_work: false }))
            .await,
    );
    let refused = answer(app, &first, "Approve").await.unwrap_err();
    assert!(refused.message.contains("paused"), "{refused:?}");
    chief_reply(app.command(Command::Chief(wire::Command::Resume)).await);

    // A command changed after it was asked never runs.
    let tampered = create(app, &project, "sat-1").await;
    let second = ask(app, &tampered).await;
    db().execute(
        "UPDATE chief_decisions SET command = replace(command, ?2, ?3) WHERE id = ?1",
        rusqlite::params![second, tampered.id.as_str(), other.id.as_str()],
    )
    .unwrap();
    let refused = answer(app, &second, "Approve").await.unwrap_err();
    assert!(refused.message.contains("changed"), "{refused:?}");
    assert!(answer(app, &second, "Decline").await.is_ok());

    // Recover an approved row after a restart. A change between approval and dispatch also
    // invalidates it, even though the original approval would have passed.
    let third = ask(app, &tampered).await;
    db().execute(
        "UPDATE chief_decisions SET state = 'approved', command = replace(command, ?2, ?3) WHERE id = ?1",
        rusqlite::params![third, tampered.id.as_str(), other.id.as_str()],
    )
    .unwrap();
    ftll_commander::chief::decide::run(commander.clone()).await;
    let state: String = db()
        .query_row("SELECT state FROM chief_decisions WHERE id = ?1", [&third], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(state, "failed");

    // Approved, it runs exactly once.
    assert!(answer(app, &first, "Approve").await.is_ok());
    until("the approved delete to run", async || {
        let state: String = db()
            .query_row("SELECT state FROM chief_decisions WHERE id = ?1", [&first], |r| {
                r.get(0)
            })
            .unwrap();
        (state == "ran").then_some(())
    })
    .await;
    let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
    assert!(
        !shell.threads.iter().any(|t| t.id == other.id),
        "the thread is gone"
    );
    assert!(
        shell.threads.iter().any(|t| t.id == tampered.id),
        "the declined one is not"
    );
    // Answering again runs nothing more: one run in the audit.
    let _ = answer(app, &first, "Approve").await;
    let ran: i64 = db()
        .query_row(
            "SELECT count(*) FROM chief_audit WHERE outcome = 'it ran'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ran, 1);
}
