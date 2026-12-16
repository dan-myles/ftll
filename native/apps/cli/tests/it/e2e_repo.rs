//! Projects and scripts end to end, through a real `ftll up` (its commander, satellite and
//! `opencode serve`), driven through FTLL's own tools (`tool.call`, what agents and `ftll call`
//! use) wherever it can be:
//!
//! 1. Clone github.com/octocat/Hello-World with `project clone`, following `project clones`,
//!    until it is a project.
//! 2. A model endpoint is added as an account (BYOK), and a real turn on it writes a file.
//! 3. The repository's `ftll.json` script runs `python3 -m http.server 0`: `project run_script`,
//!    the port `project scripts` finds answers, and `project stop_script` ends it.
//! 4. `git restore_plan`, `git restore` and `git restore_undo` put the turn's file away and back.
//!
//! The endpoint comes from an env file with BASE_URL (OpenAI-style, ending in /v1), MODEL and
//! API_KEY_CMD (a command printing the key, read at run time and never stored or printed):
//! `$FTLL_E2E_GATEWAY`, by default ~/.ftll-coord/secrets/e2e-gateway.env.
//!
//! Needs `opencode` 2.x, `git` and `python3` on `PATH` and network access, so it's ignored by
//! default: `cargo test -p ftll-cli --test it e2e_repo:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::credential::{self, Endpoint, EndpointModel, Secret};
use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::{
    ApprovalDecision, Command, Event, Reply, Request, RunOutcome, RuntimeMode, StreamItem, TurnItemBody, tool,
};
use ftll_testkit::Client;
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(120);
const MODEL_WAIT: Duration = Duration::from_secs(300);
const PROMPT: &str = "Create a file named hello.txt in the current directory containing exactly the text: hi from the agent. Use your write tool. Do not ask questions, and do nothing else.";

struct Up {
    child: Child,
    port: u16,
}

impl Up {
    fn start(data: &Path) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Process::new(env!("CARGO_BIN_EXE_ftll"))
            .args([
                "up",
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("RUST_LOG", "warn")
            .env("FTLL_KEYCHAIN", "file")
            .stdin(Stdio::null())
            .spawn()
            .expect("ftll up starts");
        Self { child, port }
    }

    async fn connect(&self, data: &Path) -> Client {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                .await
                .is_ok()
            {
                let auth = super::e2e_delegate::local_auth(&data.join("commander"));
                return Client::connect_as(([127, 0, 0, 1], self.port).into(), Some(auth)).await;
            }
            assert!(Instant::now() < deadline, "ftll up never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status();
            let _ = self.child.wait();
        }
    }
}

/// Commands can wait on the satellite and OpenCode starting; retry what they refuse meanwhile.
async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

/// `tool.call`, as an agent's call reaches the commander: the result's JSON, or its error text.
async fn call(client: &mut Client, tool: &str, arguments: Value) -> Result<Value, String> {
    match client
        .command(Command::Tool(tool::Command::Call {
            tool: tool.into(),
            arguments,
        }))
        .await
    {
        Ok(Reply::ToolResult { result }) if result.error => Err(result.text),
        Ok(Reply::ToolResult { result }) => {
            Ok(serde_json::from_str(&result.text).unwrap_or(Value::String(result.text)))
        }
        other => panic!("expected a tool result, got {other:?}"),
    }
}

/// [`call`] until it succeeds, for what waits on something starting.
async fn call_ok(client: &mut Client, tool: &str, arguments: Value) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match call(client, tool, arguments.clone()).await {
            Ok(value) => return value,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying {tool} {}: {error}", arguments["action"]);
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{tool} {arguments} failed: {error}"),
        }
    }
}

fn get(port: u16) -> Option<String> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream
        .write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    answer.lines().next().map(str::to_owned)
}

/// The gateway's address, model and key command, from the env file.
fn gateway() -> Option<(String, String, String)> {
    let file = std::env::var_os("FTLL_E2E_GATEWAY")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".ftll-coord/secrets/e2e-gateway.env"))
        })?;
    let text = std::fs::read_to_string(file).ok()?;
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(|v| v.trim().to_owned())
    };
    Some((value("BASE_URL")?, value("MODEL")?, value("API_KEY_CMD")?))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs opencode 2.x, git, python3, network access and the e2e gateway env file"]
async fn clone_a_turn_on_the_gateway_a_server_script_and_a_restore_through_ftlls_tools() {
    let (base_url, model, key_command) = gateway().expect("the e2e gateway env file");
    let data = tempfile::tempdir().unwrap();
    let clones = tempfile::tempdir().unwrap();
    let up = Up::start(data.path());
    let mut client = up.connect(data.path()).await;

    println!("$ project clone https://github.com/octocat/Hello-World");
    let started = call_ok(
        &mut client,
        "project",
        json!({ "action": "clone", "url": "https://github.com/octocat/Hello-World", "parent": clones.path() }),
    )
    .await;
    let job = started["job"]["id"].as_str().expect("a clone job").to_owned();
    println!("  job {job} into {}", started["job"]["path"]);
    let deadline = Instant::now() + WAIT;
    let mut said = String::new();
    let done = loop {
        let list = call_ok(&mut client, "project", json!({ "action": "clones" })).await;
        let now = list["jobs"]
            .as_array()
            .and_then(|jobs| jobs.iter().find(|j| j["id"] == job.as_str()))
            .cloned()
            .expect("listed");
        let line = format!(
            "  {} on {}: {} {}",
            now["state"], now["machine"], now["stage"], now["percent"]
        );
        if line != said {
            println!("{line}");
            said = line;
        }
        if now["state"] != "running" {
            break now;
        }
        assert!(Instant::now() < deadline, "the clone took too long");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(done["state"], "done", "{done}");
    println!("  git's last progress line: {}", done["detail"]);
    let project = done["project"].as_str().expect("added as a project").to_owned();
    let folder = PathBuf::from(done["path"].as_str().unwrap());
    println!("  added as project {project}");

    // The endpoint as an account every machine gets; the key goes from the helper to the command.
    let key = Process::new("sh")
        .args(["-c", &key_command])
        .output()
        .expect("the key command runs");
    let key = String::from_utf8(key.stdout).unwrap().trim().to_owned();
    assert!(!key.is_empty(), "the key command printed a key");
    command(
        &mut client,
        Command::Account(credential::Command::AddEndpoint {
            endpoint: Endpoint {
                id: "gateway".into(),
                name: "Gateway".into(),
                base_url,
                models: vec![EndpointModel {
                    id: model.clone(),
                    name: String::new(),
                }],
            },
            key: Secret::new(key),
            scope: Default::default(),
        }),
    )
    .await;
    let model = format!("gateway/{model}");
    println!("$ account added; the turn runs on {model}");

    let setup = call_ok(
        &mut client,
        "project",
        json!({ "action": "setup", "project": project }),
    )
    .await;
    let server = "python3 -m http.server 0 --bind 127.0.0.1";
    let saved = call(
        &mut client,
        "project",
        json!({
            "action": "save_setup", "project": project, "expect": setup["scripts"]["revision"],
            "setup": "", "run": server
        }),
    )
    .await
    .unwrap();
    assert_eq!(saved["scripts"]["run"], server);
    assert_eq!(saved["scripts"]["file"], "ftll.json");
    println!("  project save_setup wrote Run to ftll.json before the trust decision");
    call_ok(
        &mut client,
        "project",
        json!({ "action": "trust", "project": project, "trust": "trusted" }),
    )
    .await;
    command(
        &mut client,
        Command::DefaultRuntimeModeSet {
            mode: RuntimeMode::FullAccess,
        },
    )
    .await;
    let Reply::Thread { thread } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.as_str().into(),
            title: Some("Write hello".into()),
            model: Some(model),
            workspace: WorkspaceChoice::Local,
        },
    )
    .await
    else {
        panic!("a thread");
    };

    println!("$ message.send {PROMPT:?}");
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    )
    .await;
    let clock = Instant::now();
    let mut run = None;
    let outcome = loop {
        if let StreamItem::Event(record) = client.next_item_within(MODEL_WAIT).await {
            match record.event {
                Event::RunStarted { run: r } => run = Some(r.id),
                Event::ItemUpserted { item } => match &item.body {
                    TurnItemBody::ApprovalRequest {
                        approval,
                        decision: None,
                        ..
                    } => {
                        let _ = client
                            .command(Command::ApprovalRespond {
                                thread: thread.id.clone(),
                                approval: approval.clone(),
                                decision: ApprovalDecision::Once,
                            })
                            .await;
                    }
                    TurnItemBody::FileChange { path, .. } => println!("  file change: {path}"),
                    _ => {}
                },
                Event::RunFinished { outcome, .. } => break outcome,
                _ => {}
            }
        }
    };
    println!(
        "  run.finished -> {outcome:?} after {} ms",
        clock.elapsed().as_millis()
    );
    assert_eq!(outcome, RunOutcome::Completed);
    let hello = folder.join("hello.txt");
    assert!(hello.exists(), "the agent wrote hello.txt");
    let run = run.expect("a run started");

    println!("$ project run_script run");
    let ran = call_ok(
        &mut client,
        "project",
        json!({ "action": "run_script", "thread": thread.id, "script": "run" }),
    )
    .await;
    println!(
        "  running in terminal {}: {}",
        ran["run"]["terminal"], ran["run"]["status"]["state"]
    );
    let deadline = Instant::now() + WAIT;
    let port = loop {
        let listed = call_ok(
            &mut client,
            "project",
            json!({ "action": "scripts", "thread": thread.id }),
        )
        .await;
        if let Some(port) = listed["scripts"]["runs"].as_array().and_then(|runs| {
            runs.iter()
                .find_map(|r| r["ports"].get(0).and_then(Value::as_u64))
        }) {
            break port as u16;
        }
        assert!(Instant::now() < deadline, "no port found");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!("  project scripts found port {port}: http://localhost:{port}");
    let page = get(port).expect("the server answers");
    println!("  GET / -> {page}");
    assert!(page.contains("200"), "{page}");
    println!("$ project stop_script run");
    call_ok(
        &mut client,
        "project",
        json!({ "action": "stop_script", "thread": thread.id, "script": "run" }),
    )
    .await;
    let deadline = Instant::now() + WAIT;
    while get(port).is_some() {
        assert!(Instant::now() < deadline, "the server outlived Stop");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("  port {port} closed: the server's process group is gone");

    println!("$ git restore_plan {run}");
    // The turn's checkpoint follows its end.
    let plan = call_ok(
        &mut client,
        "git",
        json!({ "action": "restore_plan", "thread": thread.id, "run": run }),
    )
    .await;
    let files: Vec<String> = plan["plan"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| format!("{} {}", f["path"].as_str().unwrap(), f["change"]))
        .collect();
    println!("  {} file(s) change: {files:?}", files.len());
    assert!(files.iter().any(|f| f.starts_with("hello.txt")), "{files:?}");
    println!("$ git restore");
    let restored = call_ok(
        &mut client,
        "git",
        json!({ "action": "restore", "thread": thread.id, "run": run, "expect": plan["plan"]["now"] }),
    )
    .await;
    let kept = restored["restored"]["kept"].as_str().unwrap().to_owned();
    println!(
        "  restored {} file(s); the replaced versions are at {kept}; hello.txt exists: {}",
        restored["restored"]["files"],
        hello.exists()
    );
    assert!(!hello.exists(), "the turn's file went back to not existing");
    println!("$ git restore_undo {kept}");
    call_ok(
        &mut client,
        "git",
        json!({ "action": "restore_undo", "thread": thread.id, "kept": kept }),
    )
    .await;
    let back = std::fs::read_to_string(&hello).expect("hello.txt is back");
    println!("  hello.txt is back: {:?}", back.trim());
    assert!(back.contains("hi from the agent"), "{back}");
}
