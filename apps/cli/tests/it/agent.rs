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
