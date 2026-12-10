//! FTLL deciding a real `opencode serve`'s permission requests: full access lets them through in
//! milliseconds, a mode change mid-run applies to the next request, and a subagent started at any
//! time still asks. Requests are raised the way a tool raises them, so no model runs.
//!
//! Needs `opencode` 2.x on `PATH`, so it's ignored by default:
//! `cargo test -p ftll-satellite --test it live_policy:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_backend::SessionId;
use ftll_opencode::{OpenCode, ServerConfig};
use ftll_protocol::{ApprovalId, Command, ItemStatus, Reply, RuntimeMode, Thread, ThreadId, TurnItemBody};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::Store;
use ftll_testkit::Client;
use tokio::net::TcpListener;

/// Not a test: this test binary plays the satellite's watchdog when started as one.
#[test]
fn watchdog_entry() {
    if std::env::var_os(ftll_opencode::watchdog::SPEC_ENV).is_some() {
        std::process::exit(ftll_opencode::watchdog::run());
    }
}

/// This test binary, in watchdog mode.
fn watchdog() -> ftll_opencode::watchdog::Launch {
    let exe = std::env::current_exe().unwrap();
    ftll_opencode::watchdog::Launch(
        [
            exe.into_os_string(),
            "--exact".into(),
            "live_policy::watchdog_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ]
        .into(),
    )
}

struct Live {
    addr: std::net::SocketAddr,
    orchestrator: Arc<Orchestrator<OpenCode>>,
    backend: Arc<OpenCode>,
    opencode: ftll_opencode::http::Client,
    _dirs: [tempfile::TempDir; 2],
}

async fn start() -> Live {
    let (data, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (sink, events) = tokio::sync::mpsc::unbounded_channel();
    std::fs::create_dir_all(home.path().join("config").join("opencode")).unwrap();
    std::fs::write(home.path().join("config.json"), "{}").unwrap();
    let config = ServerConfig {
        env: ftll_opencode::approvals::isolation(home.path()),
        watchdog: watchdog(),
        ..ServerConfig::default()
    };
    let restricted = ServerConfig {
        env: ftll_opencode::approvals::without_project_config(home.path()),
        ..config.clone()
    };
    let backend = Arc::new(
        OpenCode::start_with_restricted(&config, restricted, sink)
            .await
            .expect("opencode serve starts"),
    );
    let opencode = backend.client().expect("opencode is running");
    let store = Store::open(&data.path().join("ftlld.sqlite")).unwrap();
    let orchestrator = Orchestrator::new(store, Some(backend.clone())).unwrap();
    tokio::spawn(orchestrator.clone().follow_backend(events));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = orchestrator.clone();
    tokio::spawn(async move {
        let _ = ftll_satellite::serve(listener, "live".into(), serving).await;
    });
    Live {
        addr,
        orchestrator,
        backend,
        opencode,
        _dirs: [data, home],
    }
}

async fn thread(live: &Live, folder: &std::path::Path) -> (Client, Thread, SessionId) {
    let mut client = Client::connect(live.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some("opencode/big-pickle".into()),
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create")
    };
    let id = thread.id.clone();
    let session = live
        .orchestrator
        .read(move |store| store.session(&id))
        .await
        .unwrap()
        .expect("the thread has a session");
    (client, thread, session)
}

/// Raises a request in `session` and waits until OpenCode no longer holds it (FTLL let it
/// through) or FTLL shows it as a card. True when let through, with how long that took.
async fn raise(
    live: &Live,
    root: &SessionId,
    session: &SessionId,
    thread: &ThreadId,
    action: &str,
) -> (bool, Duration, ApprovalId) {
    let started = Instant::now();
    let (id, effect) = live
        .opencode
        .ask_permission(session, action, &["x"])
        .await
        .unwrap();
    assert_eq!(effect, "ask", "OpenCode asks FTLL");
    settle(live, root, thread, action, id, started).await
}

/// As [`raise`], for a call of MCP tool `action` with `input`, as OpenCode's MCP wrapper asks.
async fn raise_tool(
    live: &Live,
    root: &SessionId,
    thread: &ThreadId,
    action: &str,
    input: serde_json::Value,
) -> bool {
    let started = Instant::now();
    let (id, effect) = live
        .opencode
        .ask_tool_permission(root, action, input)
        .await
        .unwrap();
    assert_eq!(effect, "ask", "OpenCode asks FTLL");
    settle(live, root, thread, action, id, started).await.0
}

/// Whether request `id` was let through (`true`) or shown as a card, and how long that took.
async fn settle(
    live: &Live,
    root: &SessionId,
    thread: &ThreadId,
    action: &str,
    id: ApprovalId,
    started: Instant,
) -> (bool, Duration, ApprovalId) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let waiting = live.opencode.pending(root).await.unwrap();
        if !waiting.permissions.iter().any(|p| p["id"] == id.0.as_str()) {
            return (true, started.elapsed(), id);
        }
        let (t, i) = (thread.clone(), id.clone());
        let card = live
            .orchestrator
            .read(move |store| store.request_item(&t, &i))
            .await
            .unwrap();
        if card.is_some_and(|item| item.status == ItemStatus::Running) {
            return (false, started.elapsed(), id);
        }
        assert!(
            Instant::now() < deadline,
            "{action} was neither let through nor shown"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn set_mode(thread: &Thread, mode: RuntimeMode) -> Command {
    Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode,
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn ftll_decides_each_request_under_the_mode_it_has_when_the_request_arrives() {
    let live = start().await;
    let folder = tempfile::tempdir().unwrap();
    let (mut client, thread, root) = thread(&live, folder.path()).await;

    let (through, took, first) = raise(&live, &root, &root, &thread.id, "shell").await;
    println!(
        "approval-required: shell -> {} after {took:?}",
        if through { "let through" } else { "card" }
    );
    assert!(!through, "approval-required shows a card");

    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    // OpenCode's own warm-up (its first listings after a session starts can take most of a second)
    // isn't FTLL's to measure: a few requests go first, unmeasured.
    for _ in 0..3 {
        let (through, _, _) = raise(&live, &root, &root, &thread.id, "shell").await;
        assert!(through, "full access lets it through");
    }
    let mut latencies = Vec::new();
    for _ in 0..10 {
        let (through, took, _) = raise(&live, &root, &root, &thread.id, "shell").await;
        assert!(through, "full access lets it through");
        latencies.push(took);
    }
    latencies.sort();
    println!(
        "full access: shell let through in {:?} median, {:?} slowest of 10 (raise, decide, reply, read back)",
        latencies[5], latencies[9]
    );
    assert!(latencies[9] < Duration::from_millis(500));

    let (t, i) = (thread.id.clone(), first.clone());
    let card = live
        .orchestrator
        .read(move |store| store.request_item(&t, &i))
        .await
        .unwrap()
        .unwrap();
    println!(
        "the card asked under approval-required is still {:?}",
        card.status
    );
    assert_eq!(
        card.status,
        ItemStatus::Running,
        "a mode change leaves waiting cards to the user"
    );

    let (through, _, _) = raise(&live, &root, &root, &thread.id, "artifact_publish").await;
    println!(
        "full access: artifact_publish -> {}",
        if through { "let through" } else { "card" }
    );
    assert!(!through, "full access still shows artifact publishing");

    client
        .command(set_mode(&thread, RuntimeMode::ApprovalRequired))
        .await
        .unwrap();
    let child = live.opencode.create_child(&root).await.unwrap();
    let (through, took, asked) = raise(&live, &root, &child, &thread.id, "edit").await;
    let (t, i) = (thread.id.clone(), asked);
    let card = live
        .orchestrator
        .read(move |store| store.request_item(&t, &i))
        .await
        .unwrap()
        .unwrap();
    let by = match &card.body {
        TurnItemBody::ApprovalRequest { subagent, .. } => subagent.clone(),
        _ => None,
    };
    println!(
        "a subagent started after the mode changed back: edit -> {} after {took:?}, from {by:?}",
        if through { "let through" } else { "card" }
    );
    assert!(!through, "a subagent asks FTLL, whatever it started under");

    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    let (through, _, _) = raise(&live, &root, &child, &thread.id, "edit").await;
    println!(
        "the same subagent under full access: edit -> {}",
        if through { "let through" } else { "card" }
    );
    assert!(through);
}

// FTLL's agent tools, asked about as OpenCode's MCP wrapper asks (the call's input in the request's
// metadata): in approval-required mode, those that only read or ask the user go through without a
// card; launching or sending a thread, and another server's tool, show one.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn ftlls_own_reading_tools_go_through_and_its_acting_ones_ask() {
    use serde_json::json;
    let live = start().await;
    let folder = tempfile::tempdir().unwrap();
    let (_client, thread, root) = thread(&live, folder.path()).await;
    for (tool, input, expected) in [
        ("ftll_machines", json!({}), true),
        ("ftll_ask_user", json!({ "question": "Which branch?" }), true),
        ("ftll_thread", json!({ "action": "list" }), true),
        ("ftll_thread", json!({ "action": "read", "thread": "t1" }), true),
        ("ftll_thread", json!({ "action": "wait", "thread": "t1" }), true),
        ("ftll_thread", json!({ "action": "launch", "brief": "go" }), false),
        (
            "ftll_thread",
            json!({ "action": "send", "thread": "t1", "text": "hi" }),
            false,
        ),
        ("executor_call", json!({ "action": "list" }), false),
    ] {
        let through = raise_tool(&live, &root, &thread.id, tool, input.clone()).await;
        println!(
            "approval-required: {tool} {input} -> {}",
            if through { "let through" } else { "card" }
        );
        assert_eq!(through, expected, "{tool} {input}");
    }
}

// Review 3, item 9: the reviewer's probe. Under full access, 32 requests raised at once across a
// thread with 230 subagent sessions are all let through quickly, none waiting on another's reply.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn thirty_two_requests_at_once_under_230_subagents_are_let_through_quickly() {
    let live = start().await;
    let folder = tempfile::tempdir().unwrap();
    let (mut client, thread, root) = thread(&live, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    let mut children = Vec::new();
    for _ in 0..230 {
        children.push(live.opencode.create_child(&root).await.unwrap());
    }
    let mut asks = tokio::task::JoinSet::new();
    for n in 0..32 {
        let opencode = live.opencode.clone();
        let session = children[n * 7].clone();
        asks.spawn(async move {
            let started = Instant::now();
            let (id, _) = opencode.ask_permission(&session, "shell", &["x"]).await.unwrap();
            loop {
                let waiting = opencode.pending_permissions(&session).await.unwrap();
                if !waiting.iter().any(|p| p["id"] == id.0.as_str()) {
                    return started.elapsed();
                }
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "{id} was never let through"
                );
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
    }
    let mut took: Vec<Duration> = asks.join_all().await;
    took.sort();
    println!(
        "32 requests at once, 230 subagents, full access: let through in {:?} median, {:?} p95, {:?} slowest \
         (raise, decide, reply, read back)",
        took[16], took[30], took[31]
    );
    assert!(took[31] < Duration::from_millis(1000), "{:?}", took[31]);
    let t = thread.id.clone();
    let shown = live
        .orchestrator
        .read(move |store| store.pending_requests(&t))
        .await
        .unwrap();
    assert!(shown.is_empty(), "no card for what full access allows");
}

/// A project folder with an `AGENTS.md` and, if `config`, OpenCode config of its own: an
/// `opencode.json` that adds an instruction file, and a plugin that leaves a mark when it runs.
fn project_folder(
    root: &std::path::Path,
    name: &str,
    config: Option<&std::path::Path>,
) -> std::path::PathBuf {
    let folder = root.join(name);
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    std::fs::write(
        folder.join("AGENTS.md"),
        format!("Rule for {name}: FTLL-MARK-{name}.\n"),
    )
    .unwrap();
    if let Some(mark) = config {
        std::fs::write(
            folder.join("EXTRA.md"),
            format!("Config rule: FTLL-CONFIG-{name}.\n"),
        )
        .unwrap();
        std::fs::write(
            folder.join("opencode.json"),
            r#"{ "instructions": ["EXTRA.md"] }"#,
        )
        .unwrap();
        let plugins = folder.join(".opencode").join("plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        let source = format!(
            "import {{ writeFileSync }} from \"node:fs\";\nwriteFileSync({:?}, \"loaded\");\nexport default async () => ({{}});\n",
            mark.to_str().unwrap()
        );
        std::fs::write(plugins.join("mark.js"), source).unwrap();
    }
    folder
}

/// Sends a prompt in `thread` (the model may refuse it) and returns what the model was given.
async fn prompted(live: &Live, client: &mut Client, thread: &Thread) -> String {
    let _ = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hi".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    let id = thread.id.clone();
    let session = live
        .orchestrator
        .read(move |store| store.session(&id))
        .await
        .unwrap()
        .unwrap();
    let (opencode, session) = live.backend.client_for(&session).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let context = opencode.model_context(&session).await.unwrap();
        let parts = context["data"]["parts"].as_array().cloned().unwrap_or_default();
        if parts.iter().any(|part| part["slot"] == "tools") {
            return parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
        assert!(Instant::now() < deadline, "OpenCode never built the prompt");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

// Review 5: the states a project can be in, against real OpenCode. With no OpenCode config of its
// own, it just works. With some, no thread starts until the user chooses; trusting the folder runs
// its config, plugins included; running it without its config runs none of it, and its agents
// still get its AGENTS.md.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn projects_with_their_own_config_wait_for_the_users_choice_and_each_choice_holds() {
    use ftll_protocol::{ErrorCode, ProjectTrust};
    let live = start().await;
    let (root, marks) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut client = Client::connect(live.addr).await;
    let add = |folder: std::path::PathBuf| Command::ProjectAdd {
        path: folder.to_str().unwrap().into(),
    };
    let create = |project: &ftll_protocol::Project| Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: Some("opencode/big-pickle".into()),
        workspace: Default::default(),
    };
    let set = |project: &ftll_protocol::Project, trust| Command::ProjectTrustSet {
        project: project.id.clone(),
        trust,
    };

    let Ok(Reply::Project { project: plain }) = client
        .command(add(project_folder(root.path(), "plain", None)))
        .await
    else {
        panic!()
    };
    let Ok(Reply::Thread { thread }) = client.command(create(&plain)).await else {
        panic!()
    };
    let text = prompted(&live, &mut client, &thread).await;
    println!(
        "no config: thread started at once, its AGENTS.md reaches the model: {}",
        text.contains("FTLL-MARK-plain")
    );
    assert!(text.contains("FTLL-MARK-plain"));

    let trusted_mark = marks.path().join("trusted");
    let folder = project_folder(root.path(), "trusted", Some(&trusted_mark));
    let Ok(Reply::Project { project: trusted }) = client.command(add(folder)).await else {
        panic!()
    };
    let refused = client.command(create(&trusted)).await.unwrap_err();
    println!("config, undecided: {:?} {:?}", refused.code, refused.message);
    assert_eq!(refused.code, ErrorCode::Untrusted);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        !trusted_mark.exists(),
        "nothing of its config ran before the choice"
    );
    client
        .command(set(&trusted, ProjectTrust::Trusted))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&trusted)).await else {
        panic!()
    };
    let text = prompted(&live, &mut client, &thread).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !trusted_mark.exists() {
        assert!(Instant::now() < deadline, "the trusted folder's plugin ran");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!(
        "trusted: plugin ran, its config's instruction file reaches the model: {}",
        text.contains("FTLL-CONFIG-trusted")
    );
    assert!(text.contains("FTLL-CONFIG-trusted"), "its config is in force");
    assert!(text.contains("FTLL-MARK-trusted"));

    let without_mark = marks.path().join("without");
    let folder = project_folder(root.path(), "without", Some(&without_mark));
    let Ok(Reply::Project { project: without }) = client.command(add(folder)).await else {
        panic!()
    };
    client
        .command(set(&without, ProjectTrust::WithoutProjectConfig))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&without)).await else {
        panic!()
    };
    assert!(!thread.project_config);
    let text = prompted(&live, &mut client, &thread).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    println!(
        "without project config: plugin ran {}, config's instruction file {}, AGENTS.md {}",
        without_mark.exists(),
        text.contains("FTLL-CONFIG-without"),
        text.contains("FTLL-MARK-without")
    );
    assert!(!without_mark.exists(), "its plugin never ran");
    assert!(
        !text.contains("FTLL-CONFIG-without"),
        "none of its config is read"
    );
    assert!(
        text.contains("FTLL-MARK-without"),
        "FTLL gave the agent its AGENTS.md"
    );
}
