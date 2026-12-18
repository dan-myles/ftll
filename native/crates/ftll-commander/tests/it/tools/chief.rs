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
    addr: SocketAddr,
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
        addr,
        _sat: sat,
        _serve: serve,
    }
}

/// Opens Commander and waits for its thread.
async fn open(world: &mut World) -> Thread {
    let opened = chief_reply(world.app.command(Command::Chief(wire::Command::Open)).await);
    assert!(opened.project.is_some());
    let thread_id = until("Construct's thread", async || {
        chief_reply(world.app.command(Command::Chief(wire::Command::Snapshot)).await).thread
    })
    .await;
    let commander = world.commander.clone();
    until("Construct's thread mirrored", async || {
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
    let thread_id = until("Construct's thread", async || {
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
        "only Construct's own thread: the one scratch.create made is gone"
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
    assert!(!error, "Construct reads another project's thread: {text}");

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
    assert!(error && text.contains("Construct's own tool"), "{text}");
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
        scratch.message.contains("Only Construct makes scratch projects"),
        "{scratch:?}"
    );
    let delete = Command::Captain(ftll_protocol::captain::Command::Delete {
        captain: ftll_protocol::captain::CaptainId(wire::ID.into()),
    });
    let refused = app.command(delete).await.unwrap_err();
    assert!(
        refused
            .message
            .contains("Construct is changed from its own screen"),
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

    // An expired timer must not turn into an indefinite pause.
    let timed = |until| {
        Command::Chief(wire::Command::PauseUntil {
            until,
            stop_work: false,
        })
    };
    assert_eq!(
        app.command(timed(1)).await.unwrap_err().code,
        ftll_protocol::ErrorCode::BadRequest
    );
    let pause_id = app.id();
    let deadline = ftll_store::now() + 3_600_000;
    let paused = chief_reply(
        app.command_with(pause_id.clone(), timed(deadline), Default::default())
            .await,
    );
    assert_eq!(paused.state, State::Paused);
    // A manual pause supersedes the timer. Resuming still works immediately.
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

    let retry = chief_reply(
        app.command_with(pause_id, timed(deadline), Default::default())
            .await,
    );
    assert_ne!(retry.state, State::Paused, "a late retry must not pause it again");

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
    let (why, error) = agent(
        app,
        &commander,
        &chief,
        "thread",
        json!({"action":"delete","thread":other.id,"reason":"stale experiment"}),
    )
    .await;
    assert!(error && why.contains("decision_card"), "{why}");
    assert_eq!(
        db().query_row("SELECT count(*) FROM chief_decisions", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let ask = async |app: &mut Client, thread: &Thread| {
        let (text, error) = agent(
            app,
            &commander,
            &chief,
            "thread",
            json!({ "action": "delete", "thread": thread.id.as_str(), "reason": "it is a stale experiment",
            "decision_card": {
                "question": "Delete the experiment?", "context": "The experiment ended without changes.",
                "links": [{"kind":"thread","thread":thread.id,"label":"Experiment"}],
                "why_human":"Deleting the transcript is permanent.",
                "options":[{"label":"Approve","consequence":"Remove the experiment thread."},
                           {"label":"Decline","consequence":"Keep the transcript."}]
            } }),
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
    let card = entry.decision_card.as_ref().unwrap();
    assert_eq!(card.options[1].consequence, "Keep the transcript.");
    assert_eq!(entry.thread.as_ref(), Some(&chief.id));
    assert!(!entry.detail.contains("decision_card"));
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

    let (refusal, error) = agent(
        app,
        &commander,
        &chief,
        "queue",
        json!({"action":"answer","entry":entry.key,"answer":{"answer":"text","text":"Approve"}}),
    )
    .await;
    assert!(error && refusal.contains("Only a person"), "{refusal}");
    // Older Inbox clients sent a thread question instead of an option.
    // Reject that shape and keep the decision open for the person.
    let malformed = Command::Queue(queue::Command::Answer {
        entry: entry.key.clone(),
        answer: Answer::Answers {
            answers: [("answer".into(), vec!["Approve".into()])].into(),
        },
    });
    assert_eq!(
        app.command(malformed).await.unwrap_err().code,
        ftll_protocol::ErrorCode::BadRequest
    );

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
    ftll_commander::chief::decide::run(commander.clone())
        .await
        .unwrap();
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

fn approve_with_broken_inbox(root: &tempfile::TempDir, command: Command) -> rusqlite::Connection {
    use sha2::{Digest, Sha256};

    let db = rusqlite::Connection::open(world_db(root)).unwrap();
    let json = serde_json::to_string(&command).unwrap();
    let digest = format!("{:x}", Sha256::digest(json.as_bytes()));
    db.execute(
        "INSERT INTO chief_decisions (request, name, command, digest, reason, state, at)
         VALUES (?1, ?1, ?2, ?3, 'test', 'approved', ?4)",
        rusqlite::params![
            ftll_commander::tools::agent::name_of(&command),
            json,
            digest,
            ftll_store::now()
        ],
    )
    .unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_note BEFORE INSERT ON captain_inbox WHEN NEW.origin LIKE 'decision:%'
         BEGIN SELECT RAISE(ABORT, 'decision note failed'); END;",
    )
    .unwrap();
    db
}

// Handle::block_on lets us drive one pass without scheduling the background queue driver.
fn decision_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn decision_runner_returns_storage_errors() {
    use ftll_commander::chief::decide::run;

    let root = tempfile::tempdir().unwrap();
    decision_runtime().handle().block_on(async {
        let commander = Commander::open(&root.path().join("commander"), "hq")
            .await
            .unwrap();
        let db = approve_with_broken_inbox(&root, Command::ProjectList);
        let (first, second) = tokio::join!(run(commander.clone()), run(commander.clone()));
        let error = match (first, second) {
            (Err(error), Ok(())) | (Ok(()), Err(error)) => error,
            outcomes => panic!("only the winner should report the failed write: {outcomes:?}"),
        };
        assert!(error.to_string().contains("decision note failed"), "{error}");
        db.execute_batch("DROP TABLE chief_decisions").unwrap();
        let error = run(commander).await.unwrap_err();
        assert!(
            error.to_string().contains("no such table: chief_decisions"),
            "{error}"
        );
    });
}

#[test]
fn interrupted_decision_is_reported_once_without_repeating_the_command() {
    use ftll_protocol::{Event, queue};

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("commander");
    let pauses = |core: &ftll_commander::Core| {
        core.events()
            .unwrap()
            .iter()
            .filter(|row| matches!(row.event, Event::Queue(queue::Event::Paused { .. })))
            .count()
    };
    decision_runtime().handle().block_on(async {
        let commander = Commander::open(&dir, "hq").await.unwrap();
        approve_with_broken_inbox(&root, Command::Queue(queue::Command::Pause { until: None }));
        ftll_commander::chief::decide::run(commander.clone())
            .await
            .unwrap_err();
        assert_eq!(commander.read(pauses).await, 1);
    });

    let db = rusqlite::Connection::open(world_db(&root)).unwrap();
    db.execute_batch("DROP TRIGGER fail_note").unwrap();
    decision_runtime().handle().block_on(async {
        let commander = Commander::open(&dir, "hq").await.unwrap();
        ftll_commander::chief::decide::run(commander.clone())
            .await
            .unwrap();
        assert_eq!(commander.read(pauses).await, 1);
        let (state, result): (String, String) = db
            .query_row(
                "SELECT state, result FROM chief_decisions WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "failed");
        assert_eq!(result, "interrupted before FTLL could confirm it ran");
        let (audits, outcome): (i64, String) = db
            .query_row(
                "SELECT count(*), min(outcome) FROM chief_audit WHERE request = 'decision/1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(outcome, result);
        let notes: i64 = db
            .query_row(
                "SELECT count(*) FROM captain_inbox WHERE origin = 'decision:1' AND instr(summary, ?1) > 0",
                [result],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((audits, notes), (1, 1));
    });
}

/// A real scratch job over the tool link, then a pair of busy jobs from the app.
/// Redeliver the same request, race a third claim, and expire the two workers
/// while they are waiting. No wall clock has to pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn errands_use_separate_folders_and_report_once_even_at_the_limit() {
    use wire::ErrandState;
    let mut world = world().await;
    let chief = open(&mut world).await;
    let commander = &world.commander;
    let app = &mut world.app;
    let db = || rusqlite::Connection::open(world_db(&world.root)).unwrap();
    let model = "fixture/selected";
    app.command(Command::ThreadConfigure {
        thread: chief.id.clone(),
        model: Some(model.into()),
        variant: None,
    })
    .await
    .unwrap();
    until("Construct mirrored the model choice", async || {
        let id = chief.id.clone();
        commander
            .read(move |core| ftll_commander::hub::mirrored(core, &id))
            .await
            .filter(|t| t.model.as_deref() == Some(model))
    })
    .await;
    // A draining home takes no errand; turned back on, it does.
    let drain = |on: bool| {
        Command::Settings(ftll_protocol::settings::Command::Set {
            key: ftll_protocol::fleet::CORDON.into(),
            level: ftll_protocol::settings::Level::Machine {
                machine: "sat-1".into(),
            },
            value: Some(json!(on)),
            expect: None,
        })
    };
    app.command(drain(true)).await.unwrap();
    let (text, error) = agent(
        app,
        commander,
        &chief,
        "chief",
        json!({"action":"errand", "brief":"say a draft while draining", "reason":"the user asked"}),
    )
    .await;
    assert!(
        error && text.contains("draining"),
        "a draining home refuses the errand: {text}"
    );
    app.command(drain(false)).await.unwrap();
    let (text, error) = agent(
        app,
        commander,
        &chief,
        "chief",
        json!({"action":"errand", "brief":"say a complete draft", "reason":"the user asked for a draft"}),
    )
    .await;
    assert!(!error, "{text}");
    let id = json_of(&text)["id"].as_str().unwrap().to_owned();
    let finished = until("the errand result in Today", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        today
            .errands
            .into_iter()
            .find(|e| e.id == id && e.state == ErrandState::Finished)
    })
    .await;
    let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
    let thread = shell
        .threads
        .iter()
        .find(|t| Some(&t.id) == finished.thread.as_ref())
        .unwrap();
    let project = shell.projects.iter().find(|p| p.id == thread.project).unwrap();
    assert_eq!(thread.model.as_deref(), Some(model));
    assert!(project.sidebar.scratch && project.id != chief.project);
    let folder = Path::new(&project.path);
    assert!(folder.starts_with(world.root.path().join("one/scratch").canonicalize().unwrap()));
    assert!(!folder.join("AGENTS.md").exists());
    let path = format!("errands/{id}.md");
    let (text, error) = agent(
        app,
        commander,
        &chief,
        "captain_drive",
        json!({"action":"read","path":path}),
    )
    .await;
    assert!(!error, "{text}");
    let result = json_of(&text);
    let body = result["text"].as_str().unwrap();
    assert!(
        body.contains("not the user")
            && body.contains("say a complete draft")
            && body.contains("## Result\n\na complete draft"),
        "{body}"
    );
    assert_eq!(result["revision"], 1);
    let events: Vec<String> = db()
        .prepare("SELECT kind FROM captain_inbox WHERE thread = ?1")
        .unwrap()
        .query_map([thread.id.as_str()], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(events, ["errand_finished"]);

    // The satellite reads the named file inside this worker's scratch folder.
    let spec = wire::ErrandSpec {
        brief: "hang until the file is ready".into(),
        output: Some("report.md".into()),
        minutes: 30,
        turns: 30,
    };
    let Ok(Reply::Chief(wire::Reply::Errand { id })) =
        app.command(Command::Chief(wire::Command::Errand { spec })).await
    else {
        panic!("expected the file errand")
    };
    let directory = until("the file worker to start", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        let worker = today.errands.iter().find(|e| e.id == id)?.thread.as_ref()?;
        let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
        let thread = shell
            .threads
            .iter()
            .find(|t| t.id == *worker && t.status == ftll_protocol::ThreadStatus::Running)?;
        shell
            .projects
            .into_iter()
            .find(|p| p.id == thread.project)
            .map(|p| p.path)
    })
    .await;
    assert_ne!(Path::new(&directory), folder);
    std::fs::write(Path::new(&directory).join("report.md"), "the answer in the file").unwrap();
    world._sat.backend.complete(&world._sat.backend.last_session());
    until("the file in the Drive", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        let job = today.errands.iter().find(|e| e.id == id)?;
        assert_ne!(job.state, ErrandState::Failed);
        (job.state == ErrandState::Finished).then_some(())
    })
    .await;
    let file: String = db()
        .query_row(
            "SELECT text FROM captain_drive WHERE path = ?1",
            [format!("errands/{id}.md")],
            |r| r.get(0),
        )
        .unwrap();
    assert!(file.ends_with("the answer in the file"), "{file}");

    let hang = |what: &str| {
        Command::Chief(wire::Command::Errand {
            spec: wire::ErrandSpec {
                brief: format!("hang {what}"),
                minutes: 30,
                turns: 30,
                output: None,
            },
        })
    };
    let request = RequestId("one-errand".into());
    let first = app
        .command_with(request.clone(), hang("first"), Default::default())
        .await
        .unwrap();
    assert_eq!(
        app.command_with(request, hang("first"), Default::default())
            .await
            .unwrap(),
        first
    );
    assert!(matches!(first, Reply::Chief(wire::Reply::Errand { .. })));
    let mut other = Client::connect_as(world.addr, Some(commander.trust().local_credential())).await;
    assert_eq!(app.command(hang("first")).await.unwrap(), first);
    let (a, b) = tokio::join!(
        app.command_with("second".into(), hang("second"), Default::default()),
        other.command_with("third".into(), hang("third"), Default::default())
    );
    let (lost, refused) = match (a, b) {
        (Ok(_), Err(e)) => ("third", e),
        (Err(e), Ok(_)) => ("second", e),
        outcomes => panic!("only one slot remained: {outcomes:?}"),
    };
    assert!(refused.message.contains("two errands"), "{refused}");
    until("both workers running", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        let mirrored = commander.read(|core| core.shell_snapshot().unwrap()).await;
        (today
            .errands
            .iter()
            .filter(|e| {
                e.state == ErrandState::Running
                    && mirrored.threads.iter().any(|t| {
                        Some(&t.id) == e.thread.as_ref() && t.status == ftll_protocol::ThreadStatus::Running
                    })
            })
            .count()
            == 2)
            .then_some(())
    })
    .await;
    db().execute("UPDATE chief_errands SET deadline = 0 WHERE settled IS NULL", [])
        .unwrap();
    commander.hub_signal().bump();
    until("both stops confirmed by the mirror", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        (today
            .errands
            .iter()
            .filter(|e| e.state == ErrandState::Partial)
            .count()
            == 2
            && today.reserved == 0)
            .then_some(())
    })
    .await;
    assert_eq!(world._sat.backend.interrupts.load(Ordering::SeqCst), 2);
    let count: usize = db()
        .query_row(
            "SELECT count(*) FROM captain_drive WHERE actor = 'errand'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 4);
    assert_eq!(
        app.command_with(lost.into(), hang(lost), Default::default())
            .await
            .unwrap_err(),
        refused
    );

    // Crash after scratch creation with no send receipt. After the deadline
    // the driver can ask again, but the satellite must not start a late run.
    db().execute(
        "INSERT INTO chief_errands (id, machine, parent, thread, brief, state, at, deadline, turns)
         VALUES ('late', 'sat-1', ?1, ?2, 'hang forever', 'sending', 0, 1, 1)",
        rusqlite::params![chief.id.as_str(), world.other.id.as_str()],
    )
    .unwrap();
    commander.hub_signal().bump();
    until("the satellite to confirm the missed deadline", async || {
        let today = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await).today;
        today
            .errands
            .into_iter()
            .find(|e| e.id == "late" && e.state == ErrandState::Partial)
    })
    .await;
    let worker = world.other.id.clone();
    assert_eq!(
        commander
            .read(move |core| ftll_commander::hub::turns(core, &worker).unwrap())
            .await,
        0
    );
    let saved: String = db()
        .query_row(
            "SELECT text FROM captain_drive WHERE path = 'errands/late.md'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(saved.contains("after its deadline"), "{saved}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commander_owns_its_notices_and_the_user_owns_its_orders() {
    use ftll_protocol::{captain, queue};
    let mut world = world().await;
    let chief = open(&mut world).await;
    let app = &mut world.app;
    let (sent, error) = agent(
        app,
        &world.commander,
        &chief,
        "project_hub",
        json!({
            "action": "notify_user", "title": "Ship today?", "options": ["Ship", "Wait"], "recommended": 0,
            "decision_card": {
                "context":"All checks passed.", "why_human":"You own the release window.",
                "links":[{"kind":"source","label":"Release checks"}],
                "options":[{"label":"Ship","consequence":"Publish today."},
                           {"label":"Wait","consequence":"Keep the current version live."}]
            },
            "reason": "The release is ready"
        }),
    )
    .await;
    assert!(!error, "{sent}");
    let key = world
        .commander
        .read(|core| {
            ftll_commander::queue::snapshot(core, ftll_store::now())
                .unwrap()
                .0
                .entries
                .into_iter()
                .find(|e| e.title == "Ship today?")
                .unwrap()
                .key
        })
        .await;
    for _ in 0..2 {
        app.command(Command::Queue(queue::Command::Answer {
            entry: key.clone(),
            answer: queue::Answer::Text { text: "Wait".into() },
        }))
        .await
        .unwrap();
    }
    let db = rusqlite::Connection::open(world_db(&world.root)).unwrap();
    let n: i64 = db.query_row(
        "SELECT count(*) FROM captain_inbox WHERE captain = 'chief' AND origin = ?1 AND summary LIKE '%Wait%'",
        [&key], |row| row.get(0)).unwrap();
    assert_eq!(n, 1);
    let Ok(Reply::Chief(wire::Reply::Activity { entries })) =
        app.command(Command::Chief(wire::Command::Activity)).await
    else {
        panic!("no activity")
    };
    assert!(
        entries
            .iter()
            .any(|e| e.action == "notify_user" && e.reason == "The release is ready")
    );
    app.command(Command::Captain(captain::Command::DriveWrite {
        captain: captain::CaptainId(wire::ID.into()),
        path: wire::PROFILE.into(),
        text: "I prefer short briefs.".into(),
        expected_revision: 0,
    }))
    .await
    .unwrap();
    for path in [wire::PROFILE, captain::AGENTS] {
        let (reply, error) = agent(
            app,
            &world.commander,
            &chief,
            "captain_drive",
            json!({"action":"write", "path":path, "text":"overwrite", "expected_revision":1}),
        )
        .await;
        assert!(error && reply.contains("Only you"), "{reply}");
        let (reply, error) = agent(
            app, &world.commander, &chief, "swarm",
            json!({"action":"drive_write", "captain":wire::ID, "path":path, "text":"overwrite", "expected_revision":1}),
        ).await;
        assert!(error && reply.contains("Only you"), "{reply}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dream_proposes_profile_and_order_changes_and_a_person_decides() {
    use ftll_protocol::captain::{self, CaptainId};
    let mut w = world().await;
    let chief = open(&mut w).await;
    let app = &mut w.app;
    let (run, worker) = super::dream::dream_now(app, &w.commander, &chief.project).await;
    let (facts, error) = agent(
        app,
        &w.commander,
        &worker,
        "project_memory",
        json!({"action":"dream_inputs"}),
    )
    .await;
    assert!(
        !error && facts.contains("orders") && facts.contains("followups"),
        "{facts}"
    );
    let (result, error) = agent(
        app,
        &w.commander,
        &worker,
        "project_memory",
        json!({
            "action":"dream_finish", "summary":"The user prefers a short report.",
            "habits":["profile: Keep reports short.", "order: Ask before merging."]
        }),
    )
    .await;
    assert!(!error, "{result}");
    let snapshot = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await);
    assert_eq!(snapshot.proposals.len(), 2);
    let db = rusqlite::Connection::open(world_db(&w.root)).unwrap();
    let read = |path: &str| {
        ftll_commander::captain::drive::read(&db, &CaptainId(wire::ID.into()), path, None).unwrap()
    };
    assert_eq!(read(wire::PROFILE).0, 0);
    for p in snapshot.proposals {
        assert_eq!(p.run, run);
        let review = wire::Command::Review {
            proposal: p.id,
            revision: (p.path == wire::PROFILE).then_some(0),
        };
        for _ in 0..2 {
            let _ = chief_reply(app.command(Command::Chief(review.clone())).await);
        }
    }
    assert_eq!(read(wire::PROFILE), (1, "Keep reports short.\n".into()));
    assert_eq!(read(captain::AGENTS).0, 1);
    let current = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await);
    assert!(current.proposals.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn coming_back_delivers_one_brief_and_keeps_the_facts() {
    use ftll_protocol::queue;
    let mut w = world().await;
    let chief = open(&mut w).await;
    let app = &mut w.app;
    app.command(Command::Queue(queue::Command::Pause {
        until: Some(ftll_store::now() + 3_600_000),
    }))
    .await
    .unwrap();
    let (sent, error) = agent(
        app,
        &w.commander,
        &chief,
        "project_hub",
        json!({
            "action":"notify_user", "level":"silent", "title":"The build passed"
        }),
    )
    .await;
    assert!(!error, "{sent}");
    // The interval excludes its upper bound. Wait for the next clock tick.
    let sent_at = ftll_store::now();
    until("end of the notice millisecond", async || {
        (ftll_store::now() > sent_at).then_some(())
    })
    .await;
    app.command(Command::Queue(queue::Command::Pause { until: None }))
        .await
        .unwrap();
    app.command(Command::Queue(queue::Command::Seen)).await.unwrap();
    let db = rusqlite::Connection::open(world_db(&w.root)).unwrap();
    let count: i64 = db.query_row("SELECT count(*) FROM captain_inbox WHERE captain = 'chief' AND kind = 'brief_due' AND detail LIKE '%The build passed%'", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1);
    let facts = w
        .commander
        .read(|core| {
            ftll_commander::queue::snapshot(core, ftll_store::now())
                .unwrap()
                .0
                .brief
        })
        .await
        .unwrap();
    assert!(
        facts
            .unread
            .iter()
            .any(|line| line.text.contains("The build passed"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cleanup_decisions_respect_repository_settings_and_only_people_can_answer() {
    use ftll_protocol::{
        feedback,
        queue::{self, Answer},
    };
    let mut world = world().await;
    let chief = open(&mut world).await;
    let World {
        app,
        commander,
        project,
        other,
        root,
        ..
    } = &mut world;
    commander.set_secrets(Arc::new(ftll_secrets::memory::MemoryStore::new()));
    let second = add(app, &folder(root.path(), "second"), "sat-1", None).await;
    let elsewhere = create(app, &second, "sat-1").await;
    let automatic = |enabled| {
        Command::Feedback(feedback::Command::Cleanup {
            project: project.id.clone(),
            enabled,
        })
    };
    let off = RequestId::from("cleanup-off");
    assert_eq!(
        app.request_as(off.clone(), ftll_protocol::Request::Command(automatic(false)))
            .await,
        Ok(Reply::Accepted)
    );
    let report = json!({"action":"report","title":"Package isolation in this monorepo",
        "intent":"Run tests","details":"Packages load each other's config.","decision":"architecture"});
    let (text, failed) = agent(app, commander, other, "issue", report.clone()).await;
    assert!(!failed, "{text}");
    assert_eq!(json_of(&text)["filed"], "#1");
    let (text, failed) = agent(
        app,
        commander,
        &elsewhere,
        "issue",
        json!({"action":"search","query":"isolation"}),
    )
    .await;
    assert!(!failed && json_of(&text)["open"] == json!([]), "{text}");
    let (text, failed) = agent(app, commander, &elsewhere, "issue", report).await;
    assert!(!failed && json_of(&text)["filed"] == "#2", "{text}");
    let get = async |app: &mut Client, seq| {
        let Reply::Feedback(feedback::Reply::Issue(issue)) = app
            .command(Command::Feedback(feedback::Command::Get { seq }))
            .await
            .unwrap()
        else {
            panic!("missing issue")
        };
        issue.summary
    };
    assert!(!get(app, 1).await.automatic_cleanup);
    assert!(get(app, 1).await.cleanup.is_none());
    assert!(
        app.command(Command::Feedback(feedback::Command::Merge { seq: 2, into: 1 }))
            .await
            .is_err()
    );
    assert_eq!(app.command(automatic(true)).await, Ok(Reply::Accepted));
    assert_eq!(
        app.request_as(off, ftll_protocol::Request::Command(automatic(false)))
            .await,
        Ok(Reply::Accepted)
    );
    let entry = until("a decision for the first project", async || {
        commander
            .read(|core| {
                ftll_commander::queue::snapshot(core, core.now())
                    .unwrap()
                    .0
                    .entries
                    .into_iter()
                    .find(|e| e.key.starts_with("cleanup:1:"))
            })
            .await
    })
    .await;
    assert_eq!(entry.thread.as_ref(), Some(&other.id));
    assert_eq!(entry.project.as_ref(), Some(&project.id));
    assert!(get(app, 1).await.task.is_none());
    let (text, failed) = agent(
        app,
        commander,
        &chief,
        "queue",
        json!({"action":"answer","entry":entry.key,
        "answer":{"answer":"text","text":entry.options[1]}, "reason":"test the guard"}),
    )
    .await;
    assert!(failed && text.contains("Only a person"), "{text}");
    let answer = Command::Queue(queue::Command::Answer {
        entry: entry.key,
        answer: Answer::Text {
            text: entry.options[1].clone(),
        },
    });
    chief_reply(
        app.command(Command::Chief(wire::Command::Pause { stop_work: false }))
            .await,
    );
    assert!(app.command(answer.clone()).await.is_err());
    assert!(
        app.command(Command::Feedback(feedback::Command::Triage {
            seq: 1,
            triage: feedback::Triage {
                status: Some(feedback::Status::Closed),
                ..Default::default()
            }
        }))
        .await
        .is_ok()
    );
    chief_reply(app.command(Command::Chief(wire::Command::Resume)).await);
    assert!(app.command(answer).await.is_err());
    assert!(get(app, 1).await.task.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ideas_reach_the_owning_lead_or_ask_once_before_delivery() {
    use ftll_protocol::queue::{self, Answer};
    let mut world = world().await;
    let chief = open(&mut world).await;
    let World {
        root,
        app,
        commander,
        other,
        project,
        ..
    } = &mut world;
    let website = add(app, &folder(root.path(), "website"), "sat-1", None).await;
    let ledger = add(app, &folder(root.path(), "ledger"), "sat-1", None).await;
    for (p, goal) in [
        (&*project, "Editor and drafts"),
        (&website, "Pricing pages and customer notifications"),
        (&ledger, "Invoices, refunds and customer notifications"),
    ] {
        assert_eq!(
            app.command(Command::Hub(ftll_protocol::hub::Command::Enable {
                project: p.id.clone(),
                machine: Some("sat-1".into()),
                goal: Some(goal.into()),
            }))
            .await,
            Ok(Reply::Accepted)
        );
    }
    let send = async |app: &mut Client, thread: &Thread, text: &str| {
        let (result, error) = agent(
            app,
            commander,
            thread,
            "commander",
            json!({"action":"idea","text":text}),
        )
        .await;
        assert!(!error, "{result}");
        let receipt = json_of(&result);
        assert!(receipt.get("project").is_none());
        receipt["idea"].as_u64().unwrap()
    };
    let site = send(app, other, "Add a dark mode toggle to the website").await;
    let accounts = send(app, &chief, "Group refunds by currency").await;
    let ask = send(app, &chief, "Translate customer notifications").await;
    assert_eq!(send(app, &chief, "Translate customer notifications").await, ask);
    let db = rusqlite::Connection::open(world_db(root)).unwrap();
    let delivery = |id| {
        db.query_row(
            "SELECT project FROM hub_inbox WHERE origin = ?1",
            [format!("idea:{id}")],
            |r| r.get::<_, String>(0),
        )
        .ok()
    };
    assert_eq!(delivery(site).as_deref(), Some(website.id.as_str()));
    assert_eq!(delivery(accounts).as_deref(), Some(ledger.id.as_str()));
    assert_eq!(delivery(ask), None);
    let snapshot = chief_reply(app.command(Command::Chief(wire::Command::Snapshot)).await);
    assert_eq!(snapshot.today.ideas_today, 2);
    let queue = commander
        .read(|core| {
            ftll_commander::queue::snapshot(core, ftll_store::now())
                .unwrap()
                .0
        })
        .await;
    let entries: Vec<_> = queue
        .entries
        .iter()
        .filter(|e| e.key.starts_with("idea:"))
        .collect();
    assert_eq!(entries.len(), 1);
    let entry = entries[0];
    assert_eq!(entry.key, format!("idea:{ask}"));
    assert_eq!(
        entry.options,
        ["1. ledger", "2. website", "Plan a new swarm", "Leave unassigned"]
    );
    let mut card = entry.decision_card.clone().unwrap();
    card.check(Some(&entry.title), &entry.options).unwrap();
    let (refusal, error) = agent(
        app,
        commander,
        &chief,
        "queue",
        json!({"action":"answer","entry":entry.key,"answer":{"answer":"text","text":entry.options[1]}}),
    )
    .await;
    assert!(error && refusal.contains("Only a person"), "{refusal}");
    let pick = Command::Queue(queue::Command::Answer {
        entry: entry.key.clone(),
        answer: Answer::Text {
            text: entry.options[1].clone(),
        },
    });
    app.command(pick.clone()).await.unwrap();
    app.command(pick).await.unwrap();
    assert_eq!(delivery(ask).as_deref(), Some(website.id.as_str()));
    assert_eq!(
        db.query_row("SELECT count(*) FROM board_tasks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let Ok(Reply::Chief(wire::Reply::Activity { entries })) =
        app.command(Command::Chief(wire::Command::Activity)).await
    else {
        panic!("expected Activity")
    };
    assert!(
        entries
            .iter()
            .any(|a| a.idea == Some(ask) && a.summary.contains("website"))
    );
    for _ in 0..2 {
        let updated = chief_reply(
            app.command(Command::Chief(wire::Command::UndoIdea { idea: ask }))
                .await,
        );
        assert_eq!(updated.today.ideas_today, 2);
    }
    // One long-running responsibility can span repositories. Its lead,
    // not the hub of the project that hosts it, gets the handoff.
    use ftll_protocol::captain::{self, CaptainId, RunsOn};
    app.command(Command::Captain(captain::Command::Create {
        repositories: Vec::new(),
        captain: CaptainId("localization".into()),
        name: "Localization".into(),
        project: website.id.clone(),
        settings: Default::default(),
        runs_on: RunsOn::Any,
    }))
    .await
    .unwrap();
    let cross_project = send(app, other, "Audit localization across all clients").await;
    assert_eq!(delivery(cross_project), None);
    assert_eq!(
        db.query_row(
            "SELECT captain FROM captain_inbox WHERE origin = ?1",
            [format!("idea:{cross_project}")],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "localization"
    );
    let unmatched = send(app, &chief, "Catalog meteorite samples").await;
    app.command(Command::Queue(queue::Command::Answer {
        entry: format!("idea:{unmatched}"),
        answer: Answer::Text {
            text: "Plan a new swarm".into(),
        },
    }))
    .await
    .unwrap();
    assert_eq!(delivery(unmatched), None);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM captain_inbox WHERE origin = ?1",
            [format!("idea:plan:{unmatched}")],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    chief_reply(
        app.command(Command::Chief(wire::Command::Pause { stop_work: false }))
            .await,
    );
    let (result, error) = agent(
        app,
        commander,
        other,
        "commander",
        json!({"action":"idea","text":"Save drafts automatically"}),
    )
    .await;
    assert!(error && result.contains("paused"), "{result}");
}
