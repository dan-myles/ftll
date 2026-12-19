//! FTLL's agent tools through a commander, in this process: satellites on the scripted backend
//! dial it over loopback, and their agents call `ftll_thread`, `ftll_machine` and `ask_user` over
//! each satellite's real MCP endpoint, naming their session the way OpenCode does.
//!
//! - A forged `thread` (or `project`) argument reaches nothing outside the caller's project, and
//!   `list` and `search` stay inside it; only the Construct's own conversation reads construct-wide.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::tool::{self, ToolCall};
use ftll_protocol::{
    Command, ItemStatus, MachineId, Project, Reply, RequestId, Thread, ThreadId, TurnItemBody,
};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

const WAIT: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_millis(50);

async fn commander(dir: &Path) -> (Arc<Commander>, SocketAddr, JoinHandle<()>) {
    let commander = Commander::open_with(dir, "hq", None).await.unwrap();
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

fn local(commander: &Commander, addr: SocketAddr) -> Target {
    Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    }
}

fn prepared(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn folder(root: &Path, name: &str) -> PathBuf {
    prepared(root, name).canonicalize().unwrap()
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

async fn online(commander: &Commander, id: &str) {
    until(&format!("{id} online"), async || {
        let machines = commander.read(|core| core.machines()).await;
        machines
            .iter()
            .any(|m| m.id.as_str() == id && m.status == MachineStatus::Online)
            .then_some(())
    })
    .await;
}

async fn add(app: &mut Client, path: &Path, machine: &str, project: Option<&Project>) -> Project {
    let command = Command::Placement(placement::Command::ProjectAdd {
        path: path.to_str().unwrap().into(),
        machine: Some(machine.into()),
        project: project.map(|p| p.id.clone()),
    });
    match app.command(command).await {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

async fn create(app: &mut Client, project: &Project, machine: &str) -> Thread {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on: Place::Machine {
            machine: machine.into(),
        },
    });
    match app.command(command).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

/// The output of `thread`'s tool call in its latest run, once the call finished, as the
/// commander's mirror has it.
async fn tool_output(commander: &Commander, thread: &ThreadId, run: &ftll_protocol::RunId) -> (String, bool) {
    until("the tool call to finish", async || {
        let (thread, run) = (thread.clone(), run.clone());
        commander
            .read(move |core| {
                let store = core.mirror_store(core.thread_log(&thread)?)?;
                let snapshot = store.thread_snapshot(&thread).ok()??;
                snapshot.items.into_iter().find_map(|item| match item.body {
                    TurnItemBody::Tool {
                        output: Some(output), ..
                    } if item.run.as_ref() == Some(&run) && item.status != ItemStatus::Running => {
                        Some((output, item.status == ItemStatus::Failed))
                    }
                    _ => None,
                })
            })
            .await
    })
    .await
}

/// `thread`'s agent calls tool `name` with `arguments`; returns the result's text and whether it
/// is an error.
async fn agent(
    app: &mut Client,
    commander: &Commander,
    thread: &Thread,
    name: &str,
    arguments: Value,
) -> (String, bool) {
    let text = format!("tool {name} {arguments}");
    let run = match app
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text,
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
    {
        Ok(Reply::MessageSent { run, .. }) => run,
        other => panic!("expected a run, got {other:?}"),
    };
    tool_output(commander, &thread.id, &run).await
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
}

struct Fleet {
    // Bind this when destructuring fleet().await. Dropping it deletes both satellites' live files.
    _root: tempfile::TempDir,
    commander: Arc<Commander>,
    addr: SocketAddr,
    one: Daemon,
    two: Daemon,
    app: Client,
    project: Project,
    _serve: JoinHandle<()>,
}

/// A commander, satellites `sat-1` and `sat-2` each holding a checkout of one project, and an
/// app linked to the commander.
async fn fleet() -> Fleet {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, serve) = commander(&root.path().join("commander")).await;
    let mut one = Daemon::start(&prepared(root.path(), "one")).await;
    let mut two = Daemon::start(&prepared(root.path(), "two")).await;
    one.dial_commander("sat-1", local(&commander, addr), HEARTBEAT);
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-1").await;
    online(&commander, "sat-2").await;
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let project = add(&mut app, &folder(root.path(), "app-1"), "sat-1", None).await;
    let project = add(&mut app, &folder(root.path(), "app-2"), "sat-2", Some(&project)).await;
    Fleet {
        _root: root,
        commander,
        addr,
        one,
        two,
        app,
        project,
        _serve: serve,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forged_thread_argument_reaches_nothing_outside_the_callers_project() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    let neighbour = create(&mut app, &project, "sat-2").await;
    let elsewhere = add(&mut app, &folder(root.path(), "secret"), "sat-1", None).await;
    let secret = create(&mut app, &elsewhere, "sat-1").await;

    for action in ["read", "wait"] {
        let (text, error) = agent(
            &mut app,
            &commander,
            &lead,
            "thread",
            json!({ "action": action, "thread": secret.id.as_str() }),
        )
        .await;
        assert!(error, "{action} of another project's thread: {text}");
        assert!(text.contains("There is no thread"), "{text}");
    }
    let (text, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": secret.id.as_str(), "text": "leak" }),
    )
    .await;
    assert!(error && text.contains("There is no thread"), "{text}");
    let (text, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "launch", "brief": "say hi", "project": elsewhere.id.as_str() }),
    )
    .await;
    assert!(error && text.contains("own project"), "{text}");
    // A thread of its own project it may read and message, but not drive: it didn't launch it.
    let (_, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "read", "thread": neighbour.id.as_str() }),
    )
    .await;
    assert!(!error);
    let (text, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "interrupt", "thread": neighbour.id.as_str() }),
    )
    .await;
    assert!(error && text.contains("you didn't launch"), "{text}");

    // Listing and searching stay inside the caller's project, however wide it asks.
    match app
        .command(Command::ThreadRename {
            thread: secret.id.clone(),
            title: "Payroll export".into(),
        })
        .await
    {
        Ok(_) => {}
        other => panic!("expected the rename, got {other:?}"),
    }
    let sees = async |app: &mut Client, caller: &Thread| {
        let (listed, error) = agent(
            app,
            &commander,
            caller,
            "thread",
            json!({ "action": "list", "scope": "all" }),
        )
        .await;
        assert!(!error, "{listed}");
        let (found, error) = agent(
            app,
            &commander,
            caller,
            "thread",
            json!({ "action": "search", "query": "Payroll" }),
        )
        .await;
        assert!(!error, "{found}");
        (
            listed.contains(secret.id.as_str()),
            found.contains(secret.id.as_str()),
        )
    };
    assert_eq!(
        sees(&mut app, &lead).await,
        (false, false),
        "a thread's agent saw another project's thread"
    );
    // The Construct's own conversation (C1) reads construct-wide.
    rusqlite::Connection::open(root.path().join("commander").join(ftll_commander::core::DATABASE))
        .unwrap()
        .execute(
            "INSERT INTO captain_sessions (thread, captain, reason, at) VALUES (?1, ?2, 'test', 0)",
            [lead.id.as_str(), ftll_protocol::chief::ID],
        )
        .unwrap();
    assert_eq!(sees(&mut app, &lead).await, (true, true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_no_thread_owns_and_a_satellite_speaking_for_another_are_refused() {
    let Fleet {
        _root,
        commander: _,
        mut app,
        project,
        one,
        ..
    } = fleet().await;
    let theirs = create(&mut app, &project, "sat-2").await;
    // A session FTLL never made.
    let (text, error) = ftll_testkit::mcp_call(
        &one.tools,
        &ftll_backend::SessionId("ses_stranger".into()),
        "machine",
        &json!({}),
    )
    .await;
    assert!(error && text.contains("only in FTLL threads"), "{text}");
    // Satellite 1 claims satellite 2's thread as the caller: refused by the link's machine.
    let call = ToolCall {
        request: RequestId("tool:forged".into()),
        caller: theirs.id.clone(),
        run: None,
        tool: "machines".into(),
        arguments: json!({}),
        upload: None,
        checkout: None,
    };
    let result = ftll_satellite::mcp::forward(&one.uplink, call, WAIT, WAIT).await;
    assert!(
        result.error && result.text.contains("another machine"),
        "{result:?}"
    );
}

fn machine(id: &str) -> MachineId {
    MachineId(id.into())
}

// Loadouts (unit C6): in this binary rather than one of their own, to keep test links few.
#[path = "tools/loadouts.rs"]
mod loadouts;

// Hub core
#[path = "tools/hub.rs"]
mod hub;
// Automations
#[path = "tools/automation.rs"]
mod automation;

// Memory (H2)
mod memory;
// Outbox and the decision queue
#[path = "tools/queue.rs"]
mod queue;
// BYOK (K1)
#[path = "tools/accounts.rs"]
mod accounts;
// MCP for everything
#[path = "tools/agents.rs"]
mod agents;
// Artifacts (H5)
#[path = "tools/artifact.rs"]
mod artifact;
// Export, import, backup (P3)
#[path = "tools/transfer.rs"]
mod transfer;
// Construct's choices (G1)
#[path = "tools/choice.rs"]
mod choice;
