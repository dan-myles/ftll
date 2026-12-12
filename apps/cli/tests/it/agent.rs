//! An agent outside FTLL (unit M1), every piece a process: `ftll commander`, a scripted satellite
//! dialing it, `ftll pair --agent`, and `ftll mcp serve --agent` spoken to over stdio as Claude
//! Code would. The agent launches a thread, hears back from it in its mailbox, and waits for its
//! result; `ftll call` and `ftll tools` run the same tools from the shell; an agent paired with
//! only `read` can't act. The keychain is the file store and `FTLL_DATA_DIR` a temporary folder,
//! so nothing touches the person's own.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command as Process, Output, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement;
use ftll_protocol::{Command, Reply};
use ftll_testkit::Fleet;
use ftll_testkit::fleet::{KEYCHAIN, Launcher};
use serde_json::{Value, json};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

/// `ftll args…` with the file keychain and `home` as `FTLL_DATA_DIR`, to completion.
fn ftll(home: &Path, args: &[&str]) -> Output {
    Process::new(FTLL)
        .args(args)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .env("FTLL_DATA_DIR", home)
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null())
        .output()
        .expect("ftll runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `ftll mcp serve`, spoken to over its stdin and stdout.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Server {
    fn start(home: &Path, agent: &str) -> Self {
        let mut child = Process::new(FTLL)
            .args(["mcp", "serve", "--agent", agent])
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .env("FTLL_DATA_DIR", home)
            .env("RUST_LOG", "warn")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("ftll mcp serve starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next: 0,
        }
    }

    /// Sends one request and reads its answer. Blocking, on its own thread in async tests.
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let message = json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
        assert_eq!(reply["id"], self.next, "{reply}");
        reply
    }

    /// Calls a tool: its result as JSON, and whether it is an error.
    fn call(&mut self, tool: &str, arguments: Value) -> (Value, bool) {
        let reply = self.ask("tools/call", json!({ "name": tool, "arguments": arguments }));
        let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default();
        let value = serde_json::from_str(text).unwrap_or_else(|_| json!({ "text": text }));
        (value, reply["result"]["isError"] == true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_outside_agent_works_through_ftll_mcp_serve_and_ftll_call() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let mut fleet = Fleet::with_commander(FTLL, root.path())
        .unwrap()
        .launch_with(Launcher::this_test_binary("scripted_satellite"));
    fleet.add_satellite().unwrap();
    let commander = fleet.commander();
    let mut app = commander.client().await;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Ok(Reply::Machines { machines }) = app.command(Command::Machine(machine::Command::List)).await
            && machines
                .iter()
                .any(|m| m.id.as_str() == "sat-0" && m.status == MachineStatus::Online)
        {
            break;
        }
        assert!(Instant::now() < deadline, "sat-0 never came online");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let project = match app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-0".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    };
    let port = commander.addr.port().to_string();
    let data = commander.data_dir.to_str().unwrap().to_owned();

    // Pair the agent on the commander's machine: it may read and act, not administer.
    let paired = ftll(
        &home,
        &["pair", "--agent", "claude", "--port", &port, "--data-dir", &data],
    );
    assert!(
        paired.status.success(),
        "{}{}",
        text(&paired.stdout),
        text(&paired.stderr)
    );
    let said = text(&paired.stdout);
    assert!(
        said.contains("ftll mcp serve --agent claude") && said.contains("read and operate"),
        "{said}"
    );

    let project_id = project.id.as_str().to_owned();
    let found = tokio::task::spawn_blocking(move || {
        let mut server = Server::start(&home, "claude");
        let hello = server.ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(hello["result"]["serverInfo"]["name"], "ftll", "{hello}");
        let listed = server.ask("tools/list", json!({}));
        assert!(
            listed["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "inbox")
        );

        // Launch a thread whose agent answers in the mailbox; hear back; wait for its result.
        let brief = format!(
            "tool thread {}",
            json!({ "action": "send", "thread": "agent:claude", "text": "hello from the thread" })
        );
        let (launched, error) = server.call(
            "thread",
            json!({ "action": "launch", "project": project_id, "brief": brief, "title": "Ping" }),
        );
        assert!(!error, "{launched}");
        let child = launched["launched"]["thread"].as_str().unwrap().to_owned();
        let (mail, error) = server.call("inbox", json!({ "action": "wait", "timeout_secs": 60 }));
        assert!(!error, "{mail}");
        assert_eq!(mail["messages"][0]["text"], "hello from the thread", "{mail}");
        assert_eq!(mail["messages"][0]["from"], child.as_str());
        let (waited, error) = server.call("thread", json!({ "action": "wait", "thread": child }));
        assert!(!error && waited["finished"] == true, "{waited}");
        (home, child)
    })
    .await
    .unwrap();
    let (home, child) = found;

    // The same tools from the shell, printing JSON.
    let called = ftll(&home, &["call", "machine", "--agent", "claude"]);
    assert!(called.status.success(), "{}", text(&called.stderr));
    let machines: Value = serde_json::from_slice(&called.stdout).unwrap();
    assert_eq!(machines["machines"][0]["id"], "sat-0", "{machines}");
    let read = ftll(
        &home,
        &[
            "call",
            "thread",
            &json!({ "action": "read", "thread": child }).to_string(),
            "--agent",
            "claude",
        ],
    );
    assert!(text(&read.stdout).contains("Ping"), "{}", text(&read.stdout));
    let tools = ftll(&home, &["tools"]);
    assert!(
        text(&tools.stdout).contains("thread  launch delegate"),
        "{}",
        text(&tools.stdout)
    );

    // An agent paired with `read` only looks; acting fails, and says why.
    let paired = ftll(
        &home,
        &[
            "pair",
            "--agent",
            "viewer",
            "--scopes",
            "read",
            "--port",
            &port,
            "--data-dir",
            &data,
        ],
    );
    assert!(paired.status.success(), "{}", text(&paired.stderr));
    let refused = ftll(
        &home,
        &[
            "call",
            "thread",
            &json!({ "action": "launch", "project": project.id.as_str(), "brief": "say no" }).to_string(),
            "--agent",
            "viewer",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        text(&refused.stdout).contains("may only read"),
        "{}",
        text(&refused.stdout)
    );
}

/// A device setting must survive a relaunch without reaching an agent. A
/// project setting must be visible to a paired agent and fall back on reset.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/settings.sh"]
async fn desktop_and_mcp_share_project_settings_but_not_device_preferences() {
    use super::e2e_composer::{gateway_project, run_desktop, snapshot};
    use super::e2e_delegate::{finished, local_auth};
    use ftll_protocol::settings::{self, Level, Page};
    use ftll_protocol::{RunOutcome, TurnItemBody};

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, project, model) = gateway_project(data.path(), folder.path()).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Check the branch prefix".into()),
            model: Some(model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let context = format!("context-project-{}", project.id);
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.4,"key":"settings-nav-threads","wait_s":60},
        {"t":0.6,"key":"choice-threads.group-By time","wait_s":60},
        {"t":0.8,"key":"settings-nav-source-control","wait_s":60},
        {"t":1.0,"key":context,"wait_s":60},
        {"t":1.2,"focus_key":"field-git.branch_prefix","wait_s":60},
        {"t":1.3,"type":"key","cmd":true,"name":"a"},
        {"t":1.4,"type":"type","text":"review/","every":0.005},
        {"t":1.6,"key":"save-git.branch_prefix","wait_s":60},
        {"t":1.8,"type":"move","key":"reset-git.branch_prefix","wait_s":60},
        {"t":2.0,"type":"mark","name":"before"},
        {"t":2.2,"key":"settings-nav-general"},
        {"t":2.4,"key":"interface-language-Español","wait_s":60},
        {"t":2.6,"focus_key":"settings-search","wait_s":60},
        {"t":2.7,"type":"type","text":"prefijo de rama","every":0.005},
        {"t":3.0,"type":"move","key":"setting-git.branch_prefix","wait_s":60},
        {"t":3.1,"type":"mark","name":"after"}
    ]);
    let (edited, spanish) = run_desktop(data.path(), up.1, script).await;
    for page in Page::ALL {
        assert!(
            edited
                .iter()
                .any(|e| e["key"] == format!("settings-nav-{}", page.slug())),
            "{page:?}"
        );
    }
    assert!(
        edited
            .iter()
            .any(|e| e["key"] == "field-git.branch_prefix" && e["text"] == "review/")
    );
    assert!(
        spanish
            .iter()
            .any(|e| e["key"] == "settings-search" && e["label"] == "Buscar ajustes")
    );
    assert!(
        spanish
            .iter()
            .any(|e| e["key"] == "field-git.branch_prefix" && e["label"] == "Prefijo de rama")
    );
    let settings = data.path().join("client/settings.json");
    let device = settings::Values::device(&std::fs::read_to_string(settings).unwrap());
    assert_eq!(device.get("threads.group", &Level::Global), Some(&json!("time")));
    assert!(!device.entries.iter().any(|e| e.key == "git.branch_prefix"));
    let level = Level::Project { project: project.id };
    let Reply::Settings(settings::Reply::Values { values }) = app
        .command(Command::Settings(settings::Command::Get))
        .await
        .unwrap()
    else {
        panic!("settings")
    };
    assert_eq!(values.get("git.branch_prefix", &level), Some(&json!("review/")));
    assert!(!values.entries.iter().any(|e| e.key == "threads.group"));
    println!(
        "The desktop listed all {} settings pages and found the project override in Spanish.",
        Page::ALL.len()
    );

    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: "Call only ftll_settings with action get. Reply with just the git.branch_prefix override, including its trailing slash.".into(),
        attachments: vec![],
        delivery: Default::default(),
    }).await.unwrap();
    let turn = finished(up.1, &local_auth(&data.path().join("commander")), &thread.id).await;
    assert_eq!(turn.outcome, RunOutcome::Completed);
    assert!(turn.said.contains("review/"), "{}", turn.said);
    let saved = snapshot(&mut app, &thread.id).await;
    assert!(saved.items.iter().any(|item| matches!(&item.body,
        TurnItemBody::Tool { name, input, output: Some(text), .. }
        if name.contains("ftll_settings") && input["action"] == "get" && text.contains("review/")
    )));
    println!("OpenCode called ftll_settings and reported the project prefix.");

    let home = data.path().join("agent");
    std::fs::create_dir(&home).unwrap();
    let commander = data.path().join("commander");
    let port = up.1.port().to_string();
    let paired = ftll(
        &home,
        &[
            "pair",
            "--agent",
            "audit",
            "--port",
            &port,
            "--data-dir",
            commander.to_str().unwrap(),
        ],
    );
    assert!(paired.status.success(), "{}", text(&paired.stderr));
    tokio::task::spawn_blocking(move || check_agent_settings(&home, values, level))
        .await
        .unwrap();

    let script = json!([
        {"t":0.1,"key":"rail-settings","wait_s":60},
        {"t":0.3,"type":"move","key":"interface-language-English","wait_s":60},
        {"t":0.4,"type":"mark","name":"before"},
        {"t":0.5,"key":"interface-language-English"},
        {"t":0.7,"key":"settings-nav-source-control","wait_s":60},
        {"t":0.9,"key":context,"wait_s":60},
        {"t":1.1,"key":"reset-git.branch_prefix","wait_s":60},
        {"t":1.3,"type":"move","key":"source-text-git.branch_prefix","wait_s":60},
        {"t":1.5,"type":"mark","name":"after"}
    ]);
    let (reopened, reset) = run_desktop(data.path(), up.1, script).await;
    assert!(
        reopened
            .iter()
            .any(|e| e["key"] == "settings" && e["label"] == "Ajustes")
    );
    assert!(
        reset
            .iter()
            .any(|e| e["key"] == "field-git.branch_prefix" && e["text"] == "ftll/")
    );
    let Reply::Settings(settings::Reply::Values { values }) = app
        .command(Command::Settings(settings::Command::Get))
        .await
        .unwrap()
    else {
        panic!("settings")
    };
    assert!(!values.entries.iter().any(|e| e.key == "git.branch_prefix"));
    println!("The desktop reopened in Spanish. Reset restored ftll/ and removed the commander override.");
}

#[cfg(unix)]
fn check_agent_settings(
    home: &std::path::Path,
    values: ftll_protocol::settings::Values,
    level: ftll_protocol::settings::Level,
) {
    use ftll_mcp::coverage::{APP_ACTIONS, COMMANDS, Cover, REQUESTS};
    use ftll_mcp::tools::{THREADS_ONLY, commands::ROWS};
    let mut server = Server::start(home, "audit");
    let hello = server.ask("initialize", json!({"protocolVersion":"2025-06-18"}));
    assert_eq!(hello["result"]["serverInfo"]["name"], "ftll");
    let listed = server.ask("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let mut actions = std::collections::BTreeSet::new();
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(!THREADS_ONLY.contains(&name));
        for action in tool["inputSchema"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
        {
            actions.insert((name, action.as_str().unwrap()));
        }
    }
    let mapped = APP_ACTIONS
        .iter()
        .chain(COMMANDS)
        .chain(REQUESTS)
        .filter_map(|(_, cover)| match cover {
            Cover::Action(tool, action) => Some((*tool, *action)),
            Cover::Excluded(_) => None,
        })
        .chain(ROWS.iter().map(|r| (r.tool, r.action)));
    for (tool, action) in mapped {
        if !THREADS_ONLY.contains(&tool) {
            assert!(actions.contains(&(tool, action)), "missing {tool}.{action}");
        }
    }
    let (reply, error) = server.call("settings", json!({"action":"get"}));
    assert!(!error, "{reply}");
    assert_eq!(reply["values"], json!(values));
    let (reason, denied) = server.call(
        "settings",
        json!({"action":"set","key":"git.branch_prefix","value":"other/","level":level}),
    );
    assert!(denied, "only an admin can change the override: {reason}");
    println!(
        "MCP advertised {} actions across {} tools. The paired agent read the project override and could not change it.",
        actions.len(),
        tools.len()
    );
}
