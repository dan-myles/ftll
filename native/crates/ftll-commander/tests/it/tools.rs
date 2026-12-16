//! FTLL's agent tools through a commander, in this process: satellites on the scripted backend
//! dial it over loopback, and their agents call `ftll_thread`, `ftll_machine` and `ask_user` over
//! each satellite's real MCP endpoint, naming their session the way OpenCode does.
//!
//! - A thread on satellite 1 launches a child on satellite 2, waits for it, and reads it.
//! - A forged `thread` (or `project`) argument reaches nothing outside the caller's project.
//! - `ask_user` waits for the user's answer, given from a client.
//! - With the uplink down a tool says so, retryably, and nothing runs.
//! - A call runs once however its uplink drops ([`a_tool_call_runs_once_across_uplink_drops`]).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_commander::tools::{BoxFuture, Ctx, Done, Handler};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::tool::{self, ToolCall, ToolResult};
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
    /// Satellite 2's uplink, to take it offline.
    two_uplink: tokio::task::AbortHandle,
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
    let two_uplink = two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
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
        two_uplink,
        app,
        project,
        _serve: serve,
    }
}

async fn offline(commander: &Commander, id: &str) {
    until(&format!("{id} offline"), async || {
        let machines = commander.read(|core| core.machines()).await;
        machines
            .iter()
            .any(|m| m.id.as_str() == id && m.status == MachineStatus::Offline)
            .then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_follow_up_waits_for_an_offline_machine_but_a_launch_there_does_not() {
    let Fleet {
        _root,
        commander,
        addr,
        mut app,
        project,
        mut two,
        two_uplink,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    let (launched, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "launch", "brief": "say first", "machine": "sat-2" }),
    )
    .await;
    assert!(!error, "{launched}");
    let child = json_of(&launched)["launched"]["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child }),
    )
    .await;
    assert_eq!(json_of(&waited)["last_message"], "first");

    two_uplink.abort();
    offline(&commander, "sat-2").await;
    let before = two.orchestrator.read(|s| s.threads()).await.unwrap().len();
    let (text, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "launch", "brief": "say nothing", "machine": "sat-2" }),
    )
    .await;
    assert!(
        error && text.contains("sat-2 is offline, so no thread was started"),
        "{text}"
    );
    let (queued, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": child, "text": "say later" }),
    )
    .await;
    assert!(!error, "{queued}");
    assert!(
        json_of(&queued)["status"].as_str().unwrap().starts_with("queued"),
        "{queued}"
    );
    // While it is away the child reads from the mirror, and wait doesn't take it as done.
    let (read, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "read", "thread": child }),
    )
    .await;
    assert!(!error && read.contains("Assistant: first"), "{read}");

    // Back online, but its queued follow-up not delivered yet (held here): a wait in that gap
    // doesn't take the reply before it as the answer.
    let deliveries = commander.delivery_lock(&"sat-2".into());
    let held = deliveries.lock().await;
    two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
    online(&commander, "sat-2").await;
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child, "timeout_secs": 1 }),
    )
    .await;
    let waited = json_of(&waited);
    assert!(
        waited["note"]
            .as_str()
            .is_some_and(|note| note.starts_with("Still going")),
        "{waited}"
    );
    drop(held);
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child }),
    )
    .await;
    assert_eq!(json_of(&waited)["last_message"], "later");
    assert_eq!(
        two.orchestrator.read(|s| s.threads()).await.unwrap().len(),
        before,
        "nothing was launched there"
    );
    let sent = two.backend.sent.lock().unwrap().clone();
    // Attributed to the agent that sent it.
    assert_eq!(
        sent.iter()
            .filter(|m| m.starts_with("[FTLL: the agent in thread") && m.ends_with("\n\nsay later"))
            .count(),
        1,
        "{sent:?}"
    );
}

// The follow-up's run can finish, and its last batch be mirrored, before the commander records
// the delivery that started it. A `wait` already waiting must still hear of it then: it reads the
// outbox as well as the mirror. (Hosted CI caught it hanging, once.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_hears_of_a_follow_up_recorded_after_its_run_finished() {
    let Fleet {
        _root,
        commander,
        addr,
        mut app,
        project,
        mut two,
        two_uplink,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    let (launched, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "launch", "brief": "say first", "machine": "sat-2" }),
    )
    .await;
    assert!(!error, "{launched}");
    let child = ThreadId(
        json_of(&launched)["launched"]["thread"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child.as_str() }),
    )
    .await;
    assert_eq!(json_of(&waited)["last_message"], "first");

    // A follow-up queued while sat-2 is away, and a wait for it.
    two_uplink.abort();
    offline(&commander, "sat-2").await;
    let (queued, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": child.as_str(), "text": "say later" }),
    )
    .await;
    assert!(!error, "{queued}");
    let gate = commander.hold_delivery_records();
    let mut other = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let waiting = agent(
        &mut other,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child.as_str() }),
    );
    let returning = async {
        // Back: the follow-up runs to the end and is mirrored, its delivery not recorded yet.
        two.dial_commander("sat-2", local(&commander, addr), HEARTBEAT);
        online(&commander, "sat-2").await;
        until("the follow-up's reply mirrored", async || {
            let child = child.clone();
            commander
                .read(move |core| {
                    let store = core.mirror_store(core.thread_log(&child)?)?;
                    let snapshot = store.thread_snapshot(&child).ok()??;
                    let replied = snapshot.items.iter().any(|item| {
                        matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if text == "later")
                    });
                    (replied && snapshot.thread.status != ftll_protocol::ThreadStatus::Running).then_some(())
                })
                .await
        })
        .await;
        // Recorded now, with no batch mirrored after it: the wait must still finish, on that reply.
        gate.add_permits(1);
    };
    let ((waited, error), ()) = tokio::join!(waiting, returning);
    assert!(!error, "{waited}");
    assert_eq!(json_of(&waited)["last_message"], "later", "{waited}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_launches_a_child_on_another_machine_waits_for_it_and_reads_it() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        one,
        two,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;

    let (machines, error) = agent(&mut app, &commander, &lead, "machine", json!({})).await;
    assert!(!error, "{machines}");
    let machines = json_of(&machines);
    let listed: Vec<_> = machines["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["id"].as_str().unwrap(),
                m["online"].as_bool().unwrap(),
                m["yours"] == true,
            )
        })
        .collect();
    assert_eq!(listed, [("sat-1", true, true), ("sat-2", true, false)]);

    let (launched, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "launch", "brief": "say pong from two", "machine": "sat-2" }),
    )
    .await;
    assert!(!error, "{launched}");
    let launched = json_of(&launched);
    let child = ThreadId(launched["launched"]["thread"].as_str().unwrap().to_owned());
    assert_eq!(launched["launched"]["machine"], "sat-2");
    assert!(
        two.orchestrator
            .read(|s| s.threads())
            .await
            .unwrap()
            .iter()
            .any(|t| t.id == child),
        "the child runs on satellite 2"
    );
    assert!(
        !one.orchestrator
            .read(|s| s.threads())
            .await
            .unwrap()
            .iter()
            .any(|t| t.id == child),
        "and not on satellite 1"
    );
    assert!(
        two.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|m| m == "say pong from two")
    );

    let (waited, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child.as_str() }),
    )
    .await;
    assert!(!error, "{waited}");
    let waited = json_of(&waited);
    assert_eq!(waited["last_message"], "pong from two");
    assert_eq!(waited["finished"], true);
    assert_eq!(waited["machine"], "sat-2");

    let (read, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "read", "thread": child.as_str() }),
    )
    .await;
    assert!(!error, "{read}");
    assert!(
        read.contains("- User: say pong from two\n- Assistant: pong from two\n"),
        "{read}"
    );

    let (listed, _) = agent(&mut app, &commander, &lead, "thread", json!({ "action": "list" })).await;
    let listed = json_of(&listed);
    assert_eq!(listed["threads"][0]["thread"], child.as_str());

    // A follow-up reaches the child, and wait waits for that run.
    let (sent, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": child.as_str(), "text": "say again" }),
    )
    .await;
    assert!(!error, "{sent}");
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child.as_str() }),
    )
    .await;
    assert_eq!(json_of(&waited)["last_message"], "again");

    // A user can relocate that child, but the parent cannot take its access along.
    let dir = tempfile::tempdir().unwrap();
    let destination = add(&mut app, dir.path(), "sat-2", None).await;
    let (answer, refused) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "move_project", "thread": child, "project": destination.id, "machine": "sat-2" }),
    )
    .await;
    assert!(refused, "{answer}");
    let request = RequestId("move-child".into());
    let command = Command::ThreadMoveProject {
        model: None,
        thread: child.clone(),
        project: destination.id.clone(),
        machine: Some("sat-2".into()),
    };
    let reply = app
        .command_with(request.clone(), command.clone(), Default::default())
        .await
        .unwrap();
    let Reply::Thread { thread: moved } = &reply else {
        panic!("move reply {reply:?}")
    };
    assert_eq!(moved.project, destination.id);
    assert_eq!(
        app.command_with(request, command, Default::default())
            .await
            .unwrap(),
        reply
    );
    for id in [&child, &moved.id] {
        let (answer, refused) = agent(
            &mut app,
            &commander,
            &lead,
            "thread",
            json!({ "action": "read", "thread": id }),
        )
        .await;
        assert!(refused, "the former parent could read {id}: {answer}");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ask_user_waits_for_the_users_answer() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        addr,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-2").await;
    let run = match app
        .command(Command::MessageSend {
            thread: lead.id.clone(),
            text: format!(
                "tool ask_user {}",
                json!({
                    "question":"Ship it?","options":["yes","no"],
                    "decision_card":{"context":"The build passed.", "why_human":"You own the release.",
                        "links":[{"kind":"source","label":"Release build"}],
                        "options":[{"label":"yes","consequence":"Publish this build."},
                                   {"label":"no","consequence":"Hold this build."}]}
                })
            ),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    {
        Ok(Reply::MessageSent { run, .. }) => run,
        other => panic!("{other:?}"),
    };
    let mut user = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let question = until("the question in the inbox", async || {
        match user.command(Command::Tool(tool::Command::Questions)).await {
            Ok(Reply::Questions { questions }) => questions.into_iter().next(),
            other => panic!("{other:?}"),
        }
    })
    .await;
    assert_eq!(question.thread, lead.id);
    assert_eq!(question.machine.as_str(), "sat-2");
    assert_eq!(question.project, project.id);
    assert_eq!(question.text, "Ship it?");
    assert_eq!(question.options, ["yes", "no"]);
    let answer = |text: &str| {
        Command::Tool(tool::Command::Answer {
            question: question.id.clone(),
            answer: text.into(),
        })
    };
    assert_eq!(user.command(answer("yes")).await, Ok(Reply::Accepted));
    assert_eq!(
        user.command(answer("yes")).await,
        Ok(Reply::Accepted),
        "the same answer again"
    );
    assert_eq!(
        user.command(answer("no")).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    let (text, error) = tool_output(&commander, &lead.id, &run).await;
    assert!(!error);
    assert_eq!(text, "The user answered: yes");
    let Ok(Reply::Questions { questions }) = user.command(Command::Tool(tool::Command::Questions)).await
    else {
        panic!("questions")
    };
    assert!(questions.is_empty(), "an answered question no longer waits");
    // The question and its answer are in the commander's log.
    let events = commander.read(|core| core.events()).await.unwrap();
    let asked = events
        .iter()
        .filter(|r| matches!(r.event, ftll_protocol::Event::Tool(tool::Event::Asked { .. })))
        .count();
    let answered = events
        .iter()
        .filter(|r| matches!(r.event, ftll_protocol::Event::Tool(tool::Event::Answered { .. })))
        .count();
    assert_eq!((asked, answered), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_the_uplink_down_a_tool_says_so_and_nothing_runs() {
    let root = tempfile::tempdir().unwrap();
    let mut daemon = Daemon::start(&prepared(root.path(), "alone")).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder(root.path(), "app").to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };
    let session = daemon
        .orchestrator
        .read({
            let id = thread.id.clone();
            move |store| store.session(&id)
        })
        .await
        .unwrap()
        .unwrap();
    // Never linked: refused at once, and nothing was sent anywhere.
    let started = Instant::now();
    let (text, error) = ftll_testkit::mcp_call(
        &daemon.tools,
        &session,
        "thread",
        &json!({ "action": "launch", "brief": "say hi" }),
    )
    .await;
    assert!(error, "{text}");
    assert_eq!(text, ftll_satellite::mcp::UNREACHABLE);
    assert!(started.elapsed() < Duration::from_secs(5), "it fails soon");
    // The machine's commander is unreachable: the same.
    let _uplink = daemon.dial_commander("sat-1", SocketAddr::from(([127, 0, 0, 1], 9)), HEARTBEAT);
    let (text, error) = ftll_testkit::mcp_call(&daemon.tools, &session, "machine", &json!({})).await;
    assert!(error && text.contains("unreachable"), "{text}");
}

/// Counts its runs and holds each until released: a tool whose call an uplink drop can cut.
#[derive(Default)]
struct Counting {
    runs: AtomicUsize,
    started: tokio::sync::Notify,
    release: tokio::sync::watch::Sender<bool>,
}

struct CountingTool(Arc<Counting>);

impl Handler for CountingTool {
    fn name(&self) -> &'static str {
        "count"
    }

    fn run<'a>(&'a self, _: &'a Ctx, _: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let n = self.0.runs.fetch_add(1, Ordering::SeqCst) + 1;
            self.0.started.notify_one();
            let mut release = self.0.release.subscribe();
            let _ = release.wait_for(|go| *go).await;
            Done::kept(ToolResult::ok(format!("ran {n}")))
        })
    }
}

/// A TCP proxy whose connections can all be cut at once, as a network drop would.
struct Proxy {
    addr: SocketAddr,
    cut: tokio::sync::watch::Sender<u64>,
}

impl Proxy {
    async fn to(target: SocketAddr) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cut = tokio::sync::watch::channel(0u64).0;
        let cuts = cut.clone();
        tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                let mut cut = cuts.subscribe();
                tokio::spawn(async move {
                    let Ok(mut outbound) = tokio::net::TcpStream::connect(target).await else {
                        return;
                    };
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound) => {}
                        _ = cut.changed() => {}
                    }
                });
            }
        });
        Self { addr, cut }
    }

    fn cut(&self) {
        self.cut.send_modify(|n| *n += 1);
    }
}

/// A satellite's call is resent on each new link after a drop; however the drops fall (before
/// the call arrives, while the tool runs, after it finished), the tool runs at most once, and once
/// exactly when the caller is told it ran. A seed picks where each drop falls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_call_runs_once_across_uplink_drops() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander")).await;
    let counting = Arc::new(Counting::default());
    commander.tools().add(Arc::new(CountingTool(counting.clone())));
    let proxy = Proxy::to(addr).await;
    let mut daemon = Daemon::start(&prepared(root.path(), "sat")).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder(root.path(), "app").to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };

    let seeds: u64 = std::env::var("FTLL_TOOL_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(12);
    for seed in 0..seeds {
        let uplink = daemon.dial_commander("sat-1", local_via(&commander, proxy.addr), HEARTBEAT);
        online(&commander, "sat-1").await;
        until("the uplink in its slot", async || uplinked(&daemon).then_some(())).await;
        counting.runs.store(0, Ordering::SeqCst);
        counting.release.send_replace(false);
        let call = ToolCall {
            request: RequestId(format!("tool:seed-{seed}")),
            caller: thread.id.clone(),
            run: None,
            tool: "count".into(),
            arguments: json!({}),
            upload: None,
            checkout: None,
        };
        let slot = daemon.uplink.clone();
        let calling =
            tokio::spawn(async move { ftll_satellite::mcp::forward(&slot, call, WAIT, WAIT).await });
        // Where the drops fall, by seed.
        match seed % 4 {
            // Straight away: the call may not have gone at all.
            0 => proxy.cut(),
            // While the tool runs; released after the satellite is back.
            1 => {
                counting.started.notified().await;
                proxy.cut();
                online(&commander, "sat-1").await;
                counting.release.send_replace(true);
            }
            // While the tool runs, twice; released while the link is down.
            2 => {
                counting.started.notified().await;
                proxy.cut();
                counting.release.send_replace(true);
                tokio::time::sleep(Duration::from_millis(5 * (seed + 1))).await;
                proxy.cut();
            }
            // Just as it finishes: the answer may be lost on the way back.
            _ => {
                counting.started.notified().await;
                counting.release.send_replace(true);
                proxy.cut();
            }
        }
        counting.release.send_replace(true);
        let result = tokio::time::timeout(WAIT * 2, calling).await.unwrap().unwrap();
        let runs = counting.runs.load(Ordering::SeqCst);
        if result.text == ftll_satellite::mcp::UNREACHABLE {
            assert_eq!(runs, 0, "seed {seed}: refused unsent, yet it ran");
        } else {
            assert_eq!(result, ToolResult::ok("ran 1"), "seed {seed}");
            assert_eq!(runs, 1, "seed {seed}: the tool ran {runs} times");
        }
        // Resends after the fact get the kept answer, and run nothing.
        if runs == 1 {
            let again = ToolCall {
                request: RequestId(format!("tool:seed-{seed}")),
                caller: thread.id.clone(),
                run: None,
                tool: "count".into(),
                arguments: json!({}),
                upload: None,
                checkout: None,
            };
            online(&commander, "sat-1").await;
            until("the uplink back", async || uplinked(&daemon).then_some(())).await;
            let repeat = ftll_satellite::mcp::forward(&daemon.uplink, again, WAIT, WAIT).await;
            assert_eq!(repeat, ToolResult::ok("ran 1"), "seed {seed}");
            assert_eq!(counting.runs.load(Ordering::SeqCst), 1, "seed {seed}");
        }
        uplink.abort();
    }
}

/// Concurrent resends of one call join it: the tool runs once and every resend gets its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_resends_of_a_call_join_it() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        one,
        ..
    } = fleet().await;
    let counting = Arc::new(Counting::default());
    commander.tools().add(Arc::new(CountingTool(counting.clone())));
    let lead = create(&mut app, &project, "sat-1").await;
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let call = ToolCall {
                request: RequestId("tool:same".into()),
                caller: lead.id.clone(),
                run: None,
                tool: "count".into(),
                arguments: json!({}),
                upload: None,
                checkout: None,
            };
            let slot = one.uplink.clone();
            tokio::spawn(async move { ftll_satellite::mcp::forward(&slot, call, WAIT, WAIT).await })
        })
        .collect();
    counting.started.notified().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    counting.release.send_replace(true);
    for call in calls {
        assert_eq!(call.await.unwrap(), ToolResult::ok("ran 1"));
    }
    assert_eq!(counting.runs.load(Ordering::SeqCst), 1);
}

/// Whether the daemon's uplink holds a link that is open.
fn uplinked(daemon: &Daemon) -> bool {
    daemon
        .uplink
        .watch()
        .borrow()
        .as_ref()
        .is_some_and(|(_, link)| !link.is_closed())
}

fn local_via(commander: &Commander, addr: SocketAddr) -> Target {
    local(commander, addr)
}

#[allow(dead_code)]
fn machine(id: &str) -> MachineId {
    MachineId(id.into())
}

// Loadouts (unit C6): in this binary rather than one of their own, to keep test links few.
#[path = "tools/loadouts.rs"]
mod loadouts;
// Executor (unit E1), for the same reason.
#[path = "tools/executor.rs"]
mod executor;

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
// Board
#[path = "tools/board.rs"]
mod board;
// Issues agents file (I1)
#[path = "tools/issues.rs"]
mod issues;
// The Chief of Staff (C1)
#[path = "tools/chief.rs"]
mod chief;
// Agents' visuals (V1)
#[path = "tools/visual.rs"]
mod visual;
// Build hosts and device mirrors (F1)
mod devices;
// Artifacts (H5)
#[path = "tools/artifact.rs"]
mod artifact;
// Dreaming (H8)
#[path = "tools/dream.rs"]
mod dream;
// Named swarms (H7)
#[path = "tools/captain.rs"]
mod captain;
// Export, import, backup (P3)
#[path = "tools/transfer.rs"]
mod transfer;
// Hub finish (H11)
#[path = "tools/federation.rs"]
mod federation;
// Batches (H10)
#[path = "tools/swarm.rs"]
mod swarm;
