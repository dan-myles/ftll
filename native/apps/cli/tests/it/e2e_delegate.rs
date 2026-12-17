//! An agent delegates to another machine (`docs/COMMANDER.md` §7.2, C7 evidence): an
//! `ftll commander` and two `ftll satellite --commander` processes, each with its own
//! `opencode serve`. A thread on `sat-1` is told to call `ftll_thread` to launch a thread with the
//! brief "Reply with exactly: pong" on `sat-2`; a thread appears on `sat-2` and its last assistant
//! message is `pong`.
//!
//! The model is `opencode/big-pickle` unless `FTLL_E2E_MODEL` names another. With
//! `FTLL_E2E_FAKE_MODEL=1` the test serves a stand-in model itself, as LM Studio on
//! `127.0.0.1:1234` (which OpenCode finds on its own), that calls the tool and answers briefs
//! exactly: everything else (OpenCode, its MCP client, the satellites, the commander) is real.
//! The run is retried once if the model doesn't call the tool, and skipped with a message if it
//! still doesn't; a call that launches no thread fails.
//!
//! Needs `opencode` 2.x on `PATH`, and network access for a hosted model, so it's ignored by
//! default: `scripts/e2e/delegate.sh`, or
//! `cargo test -p ftll-cli --test it e2e_delegate:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, MachineId, Project, Reply, Request, RunOutcome, StreamItem,
    Thread, ThreadId, TurnItemBody,
};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, LISTENING, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
pub(super) const MODEL: &str = "opencode/big-pickle";
const FAKE_MODEL: &str = "lmstudio/ftll-stand-in";
const PROMPT: &str = "Call the tool `ftll_thread` with action `launch`, brief `Reply with exactly: pong` and \
machine `sat-2`. Then reply with the thread id it returns.";
const MODEL_WAIT: Duration = Duration::from_secs(240);

pub(super) fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// A child process, stopped with SIGTERM (so a satellite stops its `opencode serve`) when dropped.
pub(super) struct Stopping(pub(super) Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.0.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn satellite(root: &Path, name: &str, commander: std::net::SocketAddr) -> Stopping {
    let mut command = Process::new(FTLL);
    command
        .args(["satellite", "--port", "0", "--name", name, "--commander"])
        .arg(commander.to_string())
        .arg("--data-dir")
        .arg(root.join(name))
        .env("RUST_LOG", "warn,ftll_satellite::mcp=debug");
    // The Autopilot rehearsal maps GitHub to a local bare repo on the Construct alone.
    if std::env::var_os("FTLL_AP_TEST").is_some() {
        command.env("GIT_CONFIG_GLOBAL", "/dev/null");
    }
    let (child, _) = spawn(command, LISTENING, name).expect("the satellite starts");
    Stopping(child)
}

pub(super) fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path)
        .unwrap()
        .unwrap_or_else(|| panic!("no local token at {}", path.display()));
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

pub(super) async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying {command:?}: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

/// Every thread the commander serves, from a fresh shell snapshot.
pub(super) async fn threads(addr: std::net::SocketAddr, auth: &str) -> Vec<Thread> {
    let mut client = Client::connect_as(addr, Some(auth.to_owned())).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    loop {
        if let StreamItem::Shell(shell) = client.next_item_within(Duration::from_secs(10)).await {
            return shell.threads;
        }
    }
}

/// A new thread asks before tools run, `ftll_thread` included: approves a request once, as a
/// person would.
async fn approve(client: &mut Client, thread: &ThreadId, approval: &ftll_protocol::ApprovalId, action: &str) {
    println!("  {thread}: approving {approval} ({action})");
    let reply = command(
        client,
        Command::ApprovalRespond {
            thread: thread.clone(),
            approval: approval.clone(),
            decision: ApprovalDecision::Once,
        },
    )
    .await;
    assert_eq!(reply, Reply::Accepted);
}

/// How a thread's run went.
pub(super) struct Finished {
    pub(super) outcome: RunOutcome,
    /// Its last assistant message.
    pub(super) said: String,
    /// Whether the agent called `ftll_thread` (a tool item or an approval for it).
    called: bool,
}

fn is_ftll_thread(name: &str) -> bool {
    name.contains("ftll_thread")
}

/// Follows `thread` until its run finishes.
pub(super) async fn finished(addr: std::net::SocketAddr, auth: &str, thread: &ThreadId) -> Finished {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let mut last = String::new();
    let mut called = false;
    let mut running = false;
    let deadline = Instant::now() + MODEL_WAIT;
    loop {
        assert!(Instant::now() < deadline, "thread {thread} never finished a run");
        let left = deadline.saturating_duration_since(Instant::now());
        match watcher.next_item_within(left).await {
            StreamItem::Thread(snapshot) => {
                for item in &snapshot.items {
                    match &item.body {
                        TurnItemBody::AssistantMessage { text, .. } => last = text.clone(),
                        TurnItemBody::Tool { name, .. } => called |= is_ftll_thread(name),
                        TurnItemBody::ApprovalRequest { approval, action, .. }
                            if item.status == ItemStatus::Running =>
                        {
                            called |= is_ftll_thread(action);
                            approve(&mut watcher, thread, approval, action).await;
                        }
                        _ => {}
                    }
                }
                let ended = snapshot.runs.iter().rev().find(|run| run.ended_at.is_some());
                running = snapshot.runs.iter().any(|run| run.ended_at.is_none());
                if !running && let Some(run) = ended {
                    let outcome = match run.status {
                        ftll_protocol::RunStatus::Completed => RunOutcome::Completed,
                        status => RunOutcome::Failed {
                            message: format!("{status:?}"),
                        },
                    };
                    return Finished {
                        outcome,
                        said: last,
                        called,
                    };
                }
            }
            StreamItem::Event(record) => match record.event {
                Event::RunStarted { .. } => running = true,
                Event::ItemUpserted { item } => match item.body {
                    TurnItemBody::AssistantMessage { text, .. } => last = text,
                    TurnItemBody::Tool { name, .. } => called |= is_ftll_thread(&name),
                    // A new thread asks before tools run, `ftll_thread` included: approve each
                    // request once, as a person would.
                    TurnItemBody::ApprovalRequest { approval, action, .. }
                        if item.status == ItemStatus::Running =>
                    {
                        called |= is_ftll_thread(&action);
                        approve(&mut watcher, thread, &approval, &action).await;
                    }
                    _ => {}
                },
                Event::ItemTextAppended { text, .. } => last.push_str(&text),
                Event::RunFinished { outcome, .. } if running => {
                    return Finished {
                        outcome,
                        said: last,
                        called,
                    };
                }
                _ => {}
            },
            _ => {}
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn an_agent_on_one_satellite_launches_a_thread_on_another() {
    let fake = std::env::var("FTLL_E2E_FAKE_MODEL").is_ok_and(|v| v == "1");
    let model =
        std::env::var("FTLL_E2E_MODEL").unwrap_or_else(|_| if fake { FAKE_MODEL } else { MODEL }.into());
    if fake {
        tokio::spawn(stand_in_model());
    }
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::tools=info");
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let _one = satellite(root.path(), "sat-1", addr);
    let _two = satellite(root.path(), "sat-2", addr);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines
            .iter()
            .filter(|m| m.status == MachineStatus::Online)
            .count()
            == 2
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "both satellites register: {machines:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("commander {addr}: sat-1 and sat-2 online; model {model}");

    // One project with a checkout on each machine.
    let mut project: Option<Project> = None;
    for name in ["sat-1", "sat-2"] {
        let folder = root.path().join(format!("{name}-project"));
        std::fs::create_dir_all(&folder).unwrap();
        let Reply::Project { project: added } = command(
            &mut client,
            Command::Placement(placement::Command::ProjectAdd {
                path: folder.to_str().unwrap().into(),
                machine: Some(name.into()),
                project: project.as_ref().map(|p| p.id.clone()),
            }),
        )
        .await
        else {
            panic!("a project")
        };
        project = Some(added);
    }
    let project = project.unwrap();
    println!("project {} on {:?}", project.id, project.checkouts);

    for attempt in 1..=2 {
        let Reply::Thread { thread: lead } = command(
            &mut client,
            Command::Placement(placement::Command::ThreadCreate {
                project: project.id.clone(),
                title: Some("Delegate".into()),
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
        println!("attempt {attempt}: lead thread {} on sat-1", lead.id);
        let before: Vec<ThreadId> = threads(addr, &auth).await.into_iter().map(|t| t.id).collect();
        command(
            &mut client,
            Command::MessageSend {
                thread: lead.id.clone(),
                text: PROMPT.into(),
                attachments: Vec::new(),
                delivery: ftll_protocol::composer::Delivery::Queue,
            },
        )
        .await;
        let started = Instant::now();
        let Finished {
            outcome,
            said,
            called,
        } = finished(addr, &auth, &lead.id).await;
        println!(
            "lead: run.finished {outcome:?} after {}ms, called ftll_thread: {called}, said {said:?}",
            started.elapsed().as_millis()
        );
        if free_tier_spent(&outcome) {
            println!("skipped: free tier limit ({outcome:?})");
            return;
        }
        let launched: Vec<Thread> = threads(addr, &auth)
            .await
            .into_iter()
            .filter(|t| !before.contains(&t.id) && t.id != lead.id)
            .collect();
        let Some(child) = launched.first() else {
            // The tool ran and no thread appeared: that is FTLL's failure, not the model's.
            assert!(
                !called,
                "the agent called ftll_thread but no thread appeared on sat-2"
            );
            println!("attempt {attempt}: the model never called ftll_thread");
            continue;
        };
        println!(
            "launched thread {} on {:?} titled {:?}",
            child.id, child.machine, child.title
        );
        assert_eq!(child.machine.as_ref().map(MachineId::as_str), Some("sat-2"));
        assert_eq!(child.project, project.id);
        let Finished { outcome, said, .. } = finished(addr, &auth, &child.id).await;
        println!("child: run.finished {outcome:?}, last assistant message {said:?}");
        if free_tier_spent(&outcome) {
            println!("skipped: free tier limit ({outcome:?})");
            return;
        }
        assert_eq!(outcome, RunOutcome::Completed);
        assert_eq!(said.trim().trim_end_matches('.').to_lowercase(), "pong");
        println!("delegate: ok");
        return;
    }
    // The stand-in always calls the tool, so there a missing call is FTLL's (the MCP attach, say).
    assert!(!fake, "the stand-in model never called ftll_thread");
    println!("skipped: the model never called ftll_thread in two attempts");
}

// A stand-in model, as LM Studio would serve one.

/// Serves LM Studio's model list and OpenAI's chat completions on `127.0.0.1:1234`: a request
/// whose last message is a tool's result gets a reply naming it; a user asking for `ftll_thread`
/// gets that tool called; "Reply with exactly: X" gets `X`.
async fn stand_in_model() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:1234")
        .await
        .expect("port 1234 is free for the stand-in model");
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        tokio::spawn(async move {
            let Some((path, body)) = read_request(&mut stream).await else {
                return;
            };
            let (kind, reply) = if path.starts_with("/api/v1/models") {
                (
                    "application/json",
                    json!({ "models": [{
                    "type": "llm", "key": "ftll-stand-in", "display_name": "FTLL stand-in",
                    "loaded_instances": [], "max_context_length": 32000,
                    "capabilities": { "vision": false, "trained_for_tool_use": true }
                }] })
                    .to_string(),
                )
            } else if path.ends_with("/chat/completions") {
                (
                    "text/event-stream",
                    completion(&serde_json::from_slice(&body).unwrap_or(Value::Null)),
                )
            } else {
                ("application/json", "{}".into())
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                reply.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(reply.as_bytes()).await;
        });
    }
}

pub(super) async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    read_http_request(stream)
        .await
        .map(|(_, path, body)| (path, body))
}

pub(super) async fn read_http_request(
    stream: &mut tokio::net::TcpStream,
) -> Option<(String, String, Vec<u8>)> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    let path = head.split_whitespace().nth(1)?.to_owned();
    let length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())?
        })
        .unwrap_or(0);
    while buffer.len() < end + length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
    Some((
        head.split_whitespace().next()?.to_owned(),
        path,
        buffer[end..].to_vec(),
    ))
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// One streamed completion, as server-sent events.
fn completion(request: &Value) -> String {
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    let tools: Vec<String> = request["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t["function"]["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let last = messages.last().cloned().unwrap_or(Value::Null);
    let user = messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(|m| text_of(&m["content"]))
        .unwrap_or_default();
    let delta = if last["role"] == "tool" {
        let result: Value = serde_json::from_str(&text_of(&last["content"])).unwrap_or(Value::Null);
        let thread = result["launched"]["thread"].as_str().unwrap_or("unknown");
        json!({ "role": "assistant", "content": format!("Launched {thread}.") })
    } else if user.contains("`ftll_thread`") && tools.iter().any(|t| t == "ftll_thread") {
        let arguments =
            json!({ "action": "launch", "brief": "Reply with exactly: pong", "machine": "sat-2" });
        json!({ "role": "assistant", "tool_calls": [{
            "index": 0, "id": "call_1", "type": "function",
            "function": { "name": "ftll_thread", "arguments": arguments.to_string() }
        }] })
    } else if let Some((_, exact)) = user.split_once("Reply with exactly: ") {
        json!({ "role": "assistant", "content": exact.trim().trim_end_matches('`') })
    } else {
        json!({ "role": "assistant", "content": "Delegation" })
    };
    let finish = if delta.get("tool_calls").is_some() {
        "tool_calls"
    } else {
        "stop"
    };
    let chunk = |delta: Value, finish: Value| {
        json!({ "id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "ftll-stand-in",
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
    };
    let usage = json!({ "id": "c1", "object": "chat.completion.chunk", "created": 1, "model": "ftll-stand-in",
                        "choices": [], "usage": { "prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2 } });
    format!(
        "data: {}\n\ndata: {}\n\ndata: {usage}\n\ndata: [DONE]\n\n",
        chunk(delta, Value::Null),
        chunk(json!({}), json!(finish)),
    )
}
