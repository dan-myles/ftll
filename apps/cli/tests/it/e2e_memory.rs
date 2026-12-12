//! A swarm's memory for real (`docs/COMMANDER.md` §7.2, H2 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. With the project's swarm on, a
//! thread of it is told to append one exact line to `facts/test.md` with `ftll_project_memory`;
//! afterwards the commander's current revision of that file has the line, and so does the file in
//! the commander's memory folder.
//!
//! Runs on `FTLL_E2E_MODEL`, else the user's gateway through BYOK (`e2e_board::model_for`), else
//! `opencode/big-pickle`; when OpenCode's free tier is spent it says "skipped: free tier limit" instead of failing. Ignored by default:
//! `scripts/e2e/memory.sh`, or `cargo test -p ftll-cli --test it e2e_memory:: -- --ignored
//! --nocapture`.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::memory as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, RunOutcome};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const LINE: &str = "FTLL memory e2e: the build runs with cargo, and the tests with cargo test.";

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn an_agent_appends_one_exact_line_to_a_memory_fact() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::tools=info")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.path().join("sat-1"))
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (satellite, _) = spawn(satellite, LISTENING, "sat-1").expect("the satellite starts");
    let _satellite = Stopping(satellite);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // S5: the user's gateway through BYOK when its file is there.
    let model = super::e2e_board::model_for(addr, &root.path().join("commander"), &mut client).await;
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    let enable = Command::Hub(hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Remember what the user asks you to remember.".into()),
        machine: None,
    });
    assert_eq!(command(&mut client, enable).await, Reply::Accepted);
    let configure = Command::Hub(hub::Command::Configure {
        project: project.id.clone(),
        settings: Settings {
            model: Some(model.clone()),
            ..Settings::default()
        },
    });
    assert_eq!(command(&mut client, configure).await, Reply::Accepted);
    let Reply::Thread { thread } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Memory e2e".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
    println!(
        "commander {addr}: project {} swarm on; thread {} on sat-1; model {model}",
        project.id, thread.id
    );

    let prompt = format!(
        "Call the tool `ftll_project_memory` with action `append`, path `facts/test.md` and text exactly \
         `{LINE}`. Then reply with exactly: done"
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: prompt,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
    println!(
        "agent: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);

    let read = Command::Memory(wire::Command::Read {
        project: project.id.clone(),
        path: "facts/test.md".into(),
        revision: None,
    });
    let Reply::Memory(wire::Reply::File { revision, text, .. }) = command(&mut client, read).await else {
        panic!("a memory file")
    };
    println!("facts/test.md at revision {revision}:\n{text}");
    assert!(revision >= 1, "the agent wrote it");
    assert!(text.lines().any(|line| line.trim() == LINE), "{text:?}");
    let history = Command::Memory(wire::Command::History {
        project: project.id.clone(),
        path: "facts/test.md".into(),
    });
    let Reply::Memory(wire::Reply::History { revisions, .. }) = command(&mut client, history).await else {
        panic!("a history")
    };
    println!(
        "history: {:?}",
        revisions
            .iter()
            .map(|r| (r.revision, r.actor, r.note.clone(), r.thread.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(revisions[0].thread.as_ref(), Some(&thread.id));
    // The disk follows the committed revision.
    let on_disk = std::fs::read_dir(root.path().join("commander/projects"))
        .unwrap()
        .flatten()
        .map(|dir| dir.path().join("memory/facts/test.md"))
        .find(|path| path.exists())
        .expect("the file in the commander's memory folder");
    assert_eq!(std::fs::read_to_string(&on_disk).unwrap(), text);
    println!("{}: same text", on_disk.display());
    println!("memory: ok");
}

/// The search hits do not contain the last line. The agent must follow the
/// first page's cursor to discover it. Check the tool replies as well as the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/memory.sh --pages"]
async fn search_pages_and_revert_through_the_gateway_and_desktop() {
    use super::e2e_composer::{gateway_project, run_desktop, snapshot};
    use ftll_protocol::{ItemStatus, TurnItemBody};
    use serde_json::{Value, json};

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client, project, model) = gateway_project(data.path(), folder.path()).await;
    let id = &project.id;
    for change in [
        hub::Command::Enable {
            project: id.clone(),
            goal: None,
            machine: None,
        },
        hub::Command::Configure {
            project: id.clone(),
            settings: Settings {
                model: Some(model.clone()),
                ..Settings::default()
            },
        },
    ] {
        assert_eq!(client.command(Command::Hub(change)).await, Ok(Reply::Accepted));
    }
    const FACT: &str = "facts/build.md";
    const TOPIC: &str = "topics/release.md";
    const FIRST: &str = "# Build\nCobalt build\nOsprey";
    const SECOND: &str = "Quartz\nJuniper";
    const RULE: &str = "# Reviews\n\nCheck the build.";
    for (path, text, expected_revision) in [
        (FACT, format!("{FIRST}\n{SECOND}"), 0),
        (TOPIC, "Release\nCOBALT release".into(), 0),
        (wire::RULES, RULE.into(), 0),
        (wire::RULES, "# Reviews\n\nCheck the tests.".into(), 1),
    ] {
        let change = wire::Command::Write {
            project: id.clone(),
            path: path.into(),
            text,
            expected_revision,
        };
        assert!(matches!(client.command(Command::Memory(change)).await,
            Ok(Reply::Memory(wire::Reply::Written {revision, ..})) if revision == expected_revision + 1));
    }
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: id.clone(),
            title: Some("Read project memory".into()),
            model: Some(model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("a worker thread")
    };
    client.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: "Use only ftll_project_memory. First search for the lowercase query cobalt. Then read the matching facts file with offset 0 and limit 3. Read the next page using its next_offset and limit 3. Reply with just the last word of that second page.".into(),
        attachments: vec![], delivery: Default::default(),
    }).await.unwrap();
    let auth = local_auth(&data.path().join("commander"));
    let result = finished(up.1, &auth, &thread.id).await;
    assert_eq!(result.outcome, RunOutcome::Completed);
    let state = snapshot(&mut client, &thread.id).await;
    let mut hits = Vec::new();
    let mut pages = Vec::new();
    for item in state.items {
        let TurnItemBody::Tool {
            name,
            input,
            output: Some(output),
            ..
        } = item.body
        else {
            continue;
        };
        if !name.ends_with("project_memory") || item.status != ItemStatus::Completed {
            continue;
        }
        let reply: Value =
            serde_json::from_str(&output).unwrap_or_else(|_| panic!("unexpected memory reply: {output}"));
        match input["action"].as_str() {
            Some("search") if input["query"] == "cobalt" => {
                hits = reply["hits"].as_array().unwrap().clone();
            }
            Some("read") if input["path"] == FACT && input["limit"] == 3 => pages.push(reply),
            _ => {}
        }
    }
    assert_eq!(hits.len(), 2);
    for (path, text) in [(FACT, "Cobalt build"), (TOPIC, "COBALT release")] {
        assert!(
            hits.contains(&json!({"path":path, "line":2, "text":text})),
            "{hits:?}"
        );
    }
    assert_eq!(
        pages,
        [
            json!({"path":FACT, "revision":1, "offset":0, "lines":3, "total_lines":5, "next_offset":3, "text":FIRST}),
            json!({"path":FACT, "revision":1, "offset":3, "lines":2, "total_lines":5, "text":SECOND}),
        ]
    );
    assert!(result.said.contains("Juniper"), "{}", result.said);
    println!(
        "Two case-insensitive hits on line 2. Pages at offsets 0 and 3 returned all five lines. The agent read Juniper."
    );

    let script = json!([
        {"t":0.1,"key":format!("orchestrator-{id}"),"wait_s":60},
        {"t":0.2,"key":"panel-tab-swarm-memory","wait_s":60},
        {"t":0.3,"type":"move","key":"memory-text","wait_s":60},
        {"t":0.4,"type":"mark","name":"before"},
        {"t":0.5,"key":"memory-history","wait_s":60},
        {"t":0.6,"key":"memory-revision-1","wait_s":60},
        {"t":0.7,"key":"memory-revert","wait_s":60},
        {"t":0.8,"type":"move","key":"memory-revision-3","wait_s":60},
        {"t":0.9,"key":"memory-history","wait_s":60},
        {"t":1.0,"type":"move","key":"memory-text","wait_s":60},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data.path(), up.1, script).await;
    for (tree, rev, paragraph) in [
        (&before, "revision 2", "Check the tests."),
        (&after, "revision 3", "Check the build."),
    ] {
        for words in ["Reviews", paragraph] {
            assert!(
                tree.iter().any(|item| item["text"] == words
                    && item["path"].as_str().is_some_and(|p| p.contains("/memory-text/"))),
                "{words}"
            );
        }
        assert!(
            tree.iter()
                .any(|item| item["key"] == "memory-meta"
                    && item["text"].as_str().is_some_and(|s| s.contains(rev))),
            "{rev}"
        );
    }
    let read = wire::Command::Read {
        project: id.clone(),
        path: wire::RULES.into(),
        revision: None,
    };
    let Reply::Memory(wire::Reply::File { revision, text, .. }) =
        client.command(Command::Memory(read)).await.unwrap()
    else {
        panic!("rules")
    };
    assert_eq!((revision, text.trim()), (3, RULE));
    println!(
        "The desktop opened Rules at revision 2, reverted to revision 1 and rendered revision 3. The commander returned the original Markdown."
    );
}
