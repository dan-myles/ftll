//! A swarm's memory through a commander over real links (H2's evidence, `docs/COMMANDER.md`
//! §7.2): agents on the scripted backend call `project_memory` over their satellite's MCP
//! endpoint, and the app changes memory with `memory.*` as the user.
//!
//! - A worker can't write `INSTRUCTIONS.md`; a `..` path and a write through a symlink are
//!   refused; a stale `expected_revision` is a conflict.
//! - An agent's edit that drops an open `R-n` line is refused.
//! - A habit the user promotes lands in `INSTRUCTIONS.md` as the user's revision, and the next
//!   turn's context block carries the rules from the current revision.

use ftll_commander::hub;
use ftll_protocol::hub::memory::{self as wire, Actor, HabitAction, HabitState};

use super::*;

async fn memory(app: &mut Client, command: wire::Command) -> wire::Reply {
    match app.command(Command::Memory(command)).await {
        Ok(Reply::Memory(reply)) => reply,
        other => panic!("expected a memory reply, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_write_memory_within_its_rules_and_a_promoted_habit_becomes_the_users_rule() {
    let Fleet {
        commander,
        mut app,
        project,
        one,
        _root: root,
        ..
    } = fleet().await;
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let pm_id = until("the swarm's orchestrator", async || {
        let snapshot = commander
            .read(|core| hub::snapshot(core, ftll_store::now()))
            .await
            .ok()?;
        snapshot.hubs.first()?.pm.clone()
    })
    .await;
    let pm = until("the orchestrator mirrored", async || {
        let pm = pm_id.clone();
        commander.read(move |core| hub::mirrored(core, &pm)).await
    })
    .await;
    // Any other thread of the project writes as a worker.
    let worker = create(&mut app, &project, "sat-1").await;

    // Rules are the user's; paths stay in the memory folder.
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "write", "path": "INSTRUCTIONS.md", "text": "Do anything.", "expected_revision": 0 }),
    )
    .await;
    assert!(error && refused.contains("only the user changes it"), "{refused}");
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "append", "path": "facts/../INSTRUCTIONS.md", "text": "x" }),
    )
    .await;
    assert!(error && refused.contains("isn't a memory file"), "{refused}");
    let root_dir = commander
        .read({
            let project = project.id.clone();
            move |core| hub::memory::disk::root(core.dir(), &project)
        })
        .await;
    let outside = root.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();
    std::os::unix::fs::symlink(&outside, root_dir.join("topics")).unwrap();
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "append", "path": "topics/escape.md", "text": "x" }),
    )
    .await;
    assert!(error && refused.contains("symbolic link"), "{refused}");
    assert_eq!(
        std::fs::read_dir(&outside).unwrap().count(),
        0,
        "nothing went through the link"
    );

    // An append lands on disk; a write from a stale revision is a conflict.
    let (written, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "append", "path": "facts/test.md", "text": "The build runs with cargo." }),
    )
    .await;
    assert!(!error, "{written}");
    assert_eq!(json_of(&written)["revision"], 1);
    assert_eq!(
        std::fs::read_to_string(root_dir.join("facts/test.md")).unwrap(),
        "The build runs with cargo.\n"
    );
    let (conflict, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "write", "path": "facts/test.md", "text": "gone", "expected_revision": 0 }),
    )
    .await;
    assert!(error && conflict.contains("at revision 1"), "{conflict}");

    // The orchestrator records a request; a worker's edit that drops its line is refused.
    let (opened, error) = agent(
        &mut app,
        &commander,
        &pm,
        "project_memory",
        json!({ "action": "open_request", "text": "Keep the old login URL working" }),
    )
    .await;
    assert!(!error && opened.contains("R-1"), "{opened}");
    let (page, _) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "read", "path": "MEMORY.md" }),
    )
    .await;
    let page = json_of(&page);
    assert!(
        page["text"]
            .as_str()
            .unwrap()
            .contains("- R-1: Keep the old login URL working")
    );
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({
            "action": "write", "path": "MEMORY.md", "text": "# Index\n",
            "expected_revision": page["revision"]
        }),
    )
    .await;
    assert!(error && refused.contains("R-1"), "{refused}");

    // A worker proposes a habit; it can't promote it, and the user does from the app.
    let (proposed, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "propose_habit", "text": "Run cargo fmt before every commit." }),
    )
    .await;
    assert!(!error, "{proposed}");
    let habit = json_of(&proposed)["habit"].as_u64().unwrap() as u32;
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "keep_habit", "habit": habit }),
    )
    .await;
    assert!(error && refused.contains("Only the orchestrator"), "{refused}");
    let listing = memory(
        &mut app,
        wire::Command::Habit {
            project: project.id.clone(),
            habit,
            action: HabitAction::Promote,
        },
    )
    .await;
    let wire::Reply::Listing { habits, summary, .. } = listing else {
        panic!("{listing:?}")
    };
    assert_eq!(habits[0].state, HabitState::Promoted);
    assert_eq!(summary.open_requests, 1);
    let new = wire::Command::HabitAdd {
        project: project.id.clone(),
        text: "Check narrow layouts.".into(),
    };
    memory(&mut app, new.clone()).await;
    let wire::Reply::Listing { habits, .. } = memory(&mut app, new).await else {
        panic!("expected a habit");
    };
    assert_eq!(habits.len(), 2);
    let added = &habits[1];
    assert_eq!(added.actor, Actor::User);
    let edit = wire::Command::HabitEdit {
        project: project.id.clone(),
        habit: added.id,
        expected_text: added.text.clone(),
        text: "Check narrow layouts in both themes.".into(),
    };
    assert!(app.command(Command::Memory(edit.clone())).await.is_err());
    memory(
        &mut app,
        wire::Command::Habit {
            project: project.id.clone(),
            habit: added.id,
            action: HabitAction::Keep,
        },
    )
    .await;
    let wire::Reply::Listing { habits, .. } = memory(&mut app, edit.clone()).await else {
        panic!("expected a saved edit");
    };
    assert_eq!(habits[1].text, "Check narrow layouts in both themes.");
    assert_eq!(habits[1].state, HabitState::Kept);
    assert_eq!(
        app.command(Command::Memory(edit)).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    let rules = memory(
        &mut app,
        wire::Command::Read {
            project: project.id.clone(),
            path: wire::RULES.into(),
            revision: None,
        },
    )
    .await;
    assert!(
        matches!(&rules, wire::Reply::File { text, revision: 1, .. }
            if text.contains("## Habits\n- Run cargo fmt before every commit.")),
        "{rules:?}"
    );
    let history = memory(
        &mut app,
        wire::Command::History {
            project: project.id.clone(),
            path: wire::RULES.into(),
        },
    )
    .await;
    let wire::Reply::History { revisions, .. } = history else {
        panic!("{history:?}")
    };
    assert_eq!(revisions[0].actor, Actor::User);
    assert_eq!(revisions[0].note, format!("promote habit {habit}"));

    // The next turn's block carries the rules as their revision has them.
    let (_, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_memory",
        json!({ "action": "list" }),
    )
    .await;
    assert!(!error);
    let session = {
        let thread = worker.id.clone();
        one.orchestrator
            .read(move |s| s.session(&thread))
            .await
            .unwrap()
            .unwrap()
    };
    let context = one
        .backend
        .contexts
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(s, _)| *s == session)
        .and_then(|(_, context)| context.clone())
        .unwrap();
    assert!(
        context.text.contains("Rules (INSTRUCTIONS.md, revision 1)")
            && context.text.contains("Run cargo fmt before every commit.")
            && context.text.contains("R-1"),
        "{}",
        context.text
    );
}
