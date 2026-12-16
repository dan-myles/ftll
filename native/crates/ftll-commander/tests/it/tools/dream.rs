//! Dreaming through a commander over real links (H8's evidence, `docs/COMMANDER.md` §7.2): a
//! person starts a dream from the app, the commander makes its worker on a satellite and briefs
//! it, and the worker (the scripted backend) calls `project_memory` over its satellite's MCP
//! endpoint, its role taken from its link.
//!
//! - The worker's session gets the read-only role; it can't write `INSTRUCTIONS.md` or the
//!   journal.
//! - A scripted dream reads its inputs, edits two facts files and proposes one task and one
//!   habit; the proposals wait in the Inbox, and keeping them keeps the habit.
//! - Reverting the run puts both files back to their revisions before it, as the user's.
//! - A later dream whose file a person edited after it is not reverted, and says why.

use ftll_commander::hub;
use ftll_protocol::hub::dream::{self as dream_wire, RunState};
use ftll_protocol::hub::memory::{self as wire, Actor, HabitState};

use super::*;

async fn memory(app: &mut Client, command: wire::Command) -> wire::Reply {
    match app.command(Command::Memory(command)).await {
        Ok(Reply::Memory(reply)) => reply,
        other => panic!("expected a memory reply, got {other:?}"),
    }
}

async fn dreams(app: &mut Client, project: &Project) -> Vec<dream_wire::Run> {
    match app
        .command(Command::Dream(dream_wire::Command::List {
            project: project.id.clone(),
        }))
        .await
    {
        Ok(Reply::Dream(dream_wire::Reply::Runs { runs, .. })) => runs,
        other => panic!("expected the dreams, got {other:?}"),
    }
}

async fn write(app: &mut Client, project: &Project, path: &str, text: &str, expected: u64) {
    let reply = memory(
        app,
        wire::Command::Write {
            project: project.id.clone(),
            path: path.into(),
            text: text.into(),
            expected_revision: expected,
        },
    )
    .await;
    assert!(matches!(reply, wire::Reply::Written { .. }), "{reply:?}");
}

async fn read(app: &mut Client, project: &Project, path: &str) -> (u64, String) {
    match memory(
        app,
        wire::Command::Read {
            project: project.id.clone(),
            path: path.into(),
            revision: None,
        },
    )
    .await
    {
        wire::Reply::File { revision, text, .. } => (revision, text),
        other => panic!("{other:?}"),
    }
}

/// Starts a dream and waits for its worker to be briefed: the run and its worker.
pub(super) async fn dream_now(
    app: &mut Client,
    commander: &Commander,
    project: &ftll_protocol::ProjectId,
) -> (u64, Thread) {
    let run = match app
        .command(Command::Dream(dream_wire::Command::Start {
            project: project.clone(),
        }))
        .await
    {
        Ok(Reply::Dream(dream_wire::Reply::Started { run, .. })) => run,
        other => panic!("expected a dream, got {other:?}"),
    };
    let worker = until("the dream's worker briefed", async || {
        let runs = commander.read(hub::dream::audit).await.ok()?;
        let found = runs.into_iter().find(|r| r.id == run)?;
        assert!(found.state.live(), "dream ended before its brief: {found:?}");
        (found.state == RunState::Running).then_some(found.thread?)
    })
    .await;
    let worker = until("the worker mirrored", async || {
        let worker = worker.clone();
        commander.read(move |core| hub::mirrored(core, &worker)).await
    })
    .await;
    // The brief's own turn (the scripted backend answers it plainly) ends before the next call.
    until("the brief's turn to end", async || {
        let id = worker.id.clone();
        let busy = commander.read(move |core| hub::busy(core, &id)).await.ok()?;
        (!busy).then_some(())
    })
    .await;
    (run, worker)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scripted_dream_folds_two_facts_proposes_a_task_and_a_habit_and_reverts_as_a_unit() {
    // The fleet's folder lives as long as the test.
    let Fleet {
        commander,
        mut app,
        project,
        _root,
        ..
    } = fleet().await;
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    // What memory holds, and what came in since: a worker's journal entry.
    write(
        &mut app,
        &project,
        "facts/build.md",
        "The build runs with make.\n",
        0,
    )
    .await;
    write(&mut app, &project, "facts/tests.md", "Tests run one by one.\n", 0).await;
    let member = create(&mut app, &project, "sat-1").await;
    let (noted, error) = agent(
        &mut app,
        &commander,
        &member,
        "project_memory",
        json!({ "action": "append", "path": "episodic/2026-12-11.md", "text": "- Moved the build to cargo; tests run in parallel now." }),
    )
    .await;
    assert!(!error, "{noted}");

    let (run, worker) = dream_now(&mut app, &commander, &project.id).await;
    // Its session runs read-only: the planner's denies, with the dream's own role line.
    let context = {
        let (machine, id) = (worker.machine.clone().unwrap(), worker.id.clone());
        commander
            .read(move |core| hub::context::context(core, &machine, &id))
            .await
            .unwrap()
            .expect("the worker's context")
    };
    assert!(context.planner(), "{context:?}");
    assert!(context.text.contains(dream_wire::DREAM_LINE), "{}", context.text);

    let (inputs, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "dream_inputs" }),
    )
    .await;
    assert!(!error && inputs.contains("Moved the build to cargo"), "{inputs}");
    // The rules are the user's, and the journal is what it reads.
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "write", "path": "INSTRUCTIONS.md", "text": "Dream freely.", "expected_revision": 0 }),
    )
    .await;
    assert!(error && refused.contains("only the user changes it"), "{refused}");
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "append", "path": "episodic/2026-12-11.md", "text": "x" }),
    )
    .await;
    assert!(error && refused.contains("journal"), "{refused}");
    for (path, old, new) in [
        ("facts/build.md", "make", "cargo"),
        ("facts/tests.md", "one by one", "in parallel"),
    ] {
        let (edited, error) = agent(
            &mut app,
            &commander,
            &worker,
            "project_memory",
            json!({ "action": "edit", "path": path, "old": old, "new": new, "expected_revision": 1 }),
        )
        .await;
        assert!(!error && json_of(&edited)["revision"] == 2, "{edited}");
    }
    let (finished, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({
            "action": "dream_finish",
            "summary": "The build and the tests moved to cargo.",
            "tasks": [{ "title": "Pin the cargo toolchain", "body": "The journal says the build moved to cargo." }],
            "habits": ["Run cargo test before handing work back."]
        }),
    )
    .await;
    assert!(!error, "{finished}");

    let ended = dreams(&mut app, &project).await.remove(0);
    assert_eq!((ended.id, ended.state), (run, RunState::Finished));
    let revised: Vec<(&str, u64, u64)> = ended
        .revised()
        .map(|s| (s.path.as_str(), s.before, s.after))
        .collect();
    assert_eq!(revised, [("facts/build.md", 1, 2), ("facts/tests.md", 1, 2)]);
    assert_eq!(ended.tasks.len(), 1);
    assert_eq!(ended.habits.len(), 1);
    assert_eq!(ended.inputs, 1);
    // Its proposals wait in the Inbox; keeping them keeps the habit.
    let entry = format!("dream:{}:{run}", project.id);
    let keep = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry,
        answer: ftll_protocol::queue::Answer::Text {
            text: "Keep them".into(),
        },
    });
    assert_eq!(app.command(keep).await, Ok(Reply::Accepted));
    let listing = memory(
        &mut app,
        wire::Command::List {
            project: project.id.clone(),
        },
    )
    .await;
    let wire::Reply::Listing { habits, .. } = listing else {
        panic!("{listing:?}")
    };
    assert_eq!(
        (habits[0].state, habits[0].actor),
        (HabitState::Kept, Actor::Dream)
    );

    // Reverting the run puts both files back, as the user's revisions.
    let reverted = app
        .command(Command::Dream(dream_wire::Command::Revert {
            project: project.id.clone(),
            run,
        }))
        .await;
    let Ok(Reply::Dream(dream_wire::Reply::Reverted { files, .. })) = reverted else {
        panic!("{reverted:?}")
    };
    assert_eq!(
        files,
        [("facts/build.md".to_owned(), 3), ("facts/tests.md".to_owned(), 3)]
    );
    assert_eq!(
        read(&mut app, &project, "facts/build.md").await,
        (3, "The build runs with make.\n".into())
    );
    assert_eq!(
        read(&mut app, &project, "facts/tests.md").await,
        (3, "Tests run one by one.\n".into())
    );
    assert_eq!(dreams(&mut app, &project).await[0].state, RunState::Reverted);

    // A second dream edits a fact; the person edits it after; reverting that dream is refused.
    let (second, worker) = dream_now(&mut app, &commander, &project.id).await;
    let (edited, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "append", "path": "facts/build.md", "text": "Release builds use --release.", "expected_revision": 3 }),
    )
    .await;
    assert!(!error, "{edited}");
    let (_, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "dream_finish", "summary": "Noted release builds." }),
    )
    .await;
    assert!(!error);
    write(&mut app, &project, "facts/build.md", "Mine now.\n", 4).await;
    let refused = app
        .command(Command::Dream(dream_wire::Command::Revert {
            project: project.id.clone(),
            run: second,
        }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ftll_protocol::ErrorCode::Conflict);
    assert!(
        refused.message.contains("facts/build.md") && refused.message.contains("by you"),
        "{}",
        refused.message
    );
    assert_eq!(
        read(&mut app, &project, "facts/build.md").await,
        (5, "Mine now.\n".into())
    );
}

// Code drift (N3/S5)
/// A dream's first inputs name the memory that cites code no longer in the repo, as the worker's
/// machine's checkout has it now; what is still there, and memory's own paths, are not named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dream_hears_which_memory_cites_code_that_is_gone() {
    let Fleet {
        commander,
        mut app,
        project,
        _root,
        ..
    } = fleet().await;
    let checkout = project
        .checkouts
        .iter()
        .find(|c| c.machine.as_str() == "sat-1")
        .map(|c| std::path::PathBuf::from(&c.path))
        .expect("sat-1's checkout");
    std::fs::create_dir_all(checkout.join("src/auth")).unwrap();
    std::fs::write(checkout.join("src/auth/session.rs"), "pub struct Session;\n").unwrap();
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    write(
        &mut app,
        &project,
        "facts/auth.md",
        "Sessions live in `src/auth/session.rs`; logins in src/auth/login.rs:12. See facts/build.md.\n\
         Check `src/auth/session.rs::Session` and `src/auth/session.rs::Sess`. Ignore `module::Name`.\n",
        0,
    )
    .await;
    write(
        &mut app,
        &project,
        "MEMORY.md",
        "- auth: facts/auth.md. The old router was `src/router.ts`.\n",
        0,
    )
    .await;
    write(
        &mut app,
        &project,
        "facts/build.md",
        "The build runs with cargo.\n",
        0,
    )
    .await;

    // Together the entries exceed an MCP reply. The next page must pick up
    // exactly where the first stopped, without sacrificing the drift report.
    let journal: Vec<_> = (1..=6)
        .map(|day| format!("episodic/2026-12-{day:02}.md"))
        .collect();
    for path in &journal {
        write(&mut app, &project, path, &"🌙".repeat(4000), 0).await;
    }
    let (run, worker) = dream_now(&mut app, &commander, &project.id).await;
    let (inputs, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "dream_inputs" }),
    )
    .await;
    assert!(!error, "{inputs}");
    let page = json_of(&inputs);
    assert_eq!(
        page["drift"],
        json!([
            { "file": "MEMORY.md", "missing": ["src/router.ts"] },
            { "file": "facts/auth.md", "missing": ["src/auth/login.rs", "src/auth/session.rs::Sess"] },
        ]),
        "{inputs}"
    );
    assert!(page["note"].as_str().unwrap().contains("drift"), "{inputs}");
    assert_eq!(page["more"], true);
    let mut page = page;
    let mut seen = Vec::new();
    for _ in 0..=journal.len() {
        for entry in page["journal"].as_array().unwrap() {
            seen.push(entry["path"].as_str().unwrap().to_owned());
        }
        if page["more"] == false {
            break;
        }
        let (again, error) = agent(
            &mut app,
            &commander,
            &worker,
            "project_memory",
            json!({ "action": "dream_inputs" }),
        )
        .await;
        assert!(!error, "{again}");
        page = json_of(&again);
        assert!(page.get("drift").is_none(), "{again}");
    }
    assert_eq!(page["more"], false);
    assert_eq!(seen, journal);
    let stop = Command::Dream(dream_wire::Command::Stop {
        project: project.id.clone(),
        run,
    });
    assert_eq!(app.command(stop).await, Ok(Reply::Accepted));
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "list" }),
    )
    .await;
    assert!(error && refused.contains("dream has ended"), "{refused}");
}
