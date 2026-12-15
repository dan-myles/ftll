//! A tool-using session end to end against a real `opencode serve` on a free OpenCode model: the
//! agent lists a folder and reads a file, and every item it produces arrives as a known kind.
//! Writes the finished thread's snapshot to `$FTLL_E2E_SNAPSHOT` (default
//! `target/e2e-transcript.json`) for the transcript to render (`scripts/e2e-transcript.sh`).
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default.

#![cfg(unix)]

use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, Reply, Request, RunOutcome, StreamItem, TurnItemBody,
};
use ftll_testkit::Client;

const MODEL: &str = "opencode/big-pickle";
const PROMPT: &str = "list the files here and show me the first 5 lines of Cargo.toml";

struct Up {
    child: Child,
    port: u16,
    data: std::path::PathBuf,
}

impl Up {
    fn start(data: &std::path::Path) -> Self {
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
            .stdin(Stdio::null())
            .spawn()
            .expect("ftll up starts");
        Self {
            child,
            port,
            data: data.to_owned(),
        }
    }

    /// Links as an app on this machine does: with the commander's local token, which `ftll up`
    /// writes before it listens.
    async fn connect(&self) -> Client {
        let deadline = Instant::now() + Duration::from_secs(30);
        while tokio::net::TcpStream::connect(("127.0.0.1", self.port))
            .await
            .is_err()
        {
            assert!(Instant::now() < deadline, "ftll up never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let path = self.data.join("commander").join(ftll_link::pairing::LOCAL_TOKEN);
        let token = ftll_link::pairing::read_local_token(&path)
            .unwrap()
            .expect("a local token");
        let auth = ftll_protocol::machine::Credential::Local(token).to_auth();
        Client::connect_as(([127, 0, 0, 1], self.port).into(), Some(auth)).await
    }

    fn stop(mut self) {
        let pid = self.child.id().to_string();
        Process::new("kill").args(["-TERM", &pid]).status().unwrap();
        self.child.wait().unwrap();
    }
}

/// A failed assertion mustn't leave `ftll up` (and its `opencode serve`) running behind the test.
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

async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(60);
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

/// OpenCode's free models answer with this once the day's free usage is spent (a 429). Nothing
/// FTLL does can change that, so the run reports itself skipped rather than failed.
fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

fn kind(body: &TurnItemBody) -> String {
    match body {
        TurnItemBody::Tool { name, .. } => format!("tool:{name}"),
        other => serde_json::to_value(other).unwrap()["type"]
            .as_str()
            .unwrap()
            .to_owned(),
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn a_tool_using_run_produces_only_known_items() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::create_dir(folder.path().join("src")).unwrap();
    std::fs::write(
        folder.path().join("src/main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )
    .unwrap();

    let up = Up::start(data.path());
    let mut client = up.connect().await;
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project.add returns a project")
    };
    let Reply::Thread { thread } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("thread.create returns a thread")
    };
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Thread(_)));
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
    println!("message.send -> {PROMPT:?} on {MODEL}");

    let started = Instant::now();
    let outcome = loop {
        let item = client.next_item_within(Duration::from_secs(180)).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemUpserted { item } => {
                println!(
                    "  +{:>5}ms {:?} {}",
                    started.elapsed().as_millis(),
                    item.status,
                    kind(&item.body)
                );
                // A new thread asks before commands, so approve each one, as a person would.
                if let (ItemStatus::Running, TurnItemBody::ApprovalRequest { approval, .. }) =
                    (item.status, &item.body)
                {
                    let reply = command(
                        &mut client,
                        Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval: approval.clone(),
                            decision: ApprovalDecision::Once,
                        },
                    )
                    .await;
                    assert_eq!(reply, Reply::Accepted);
                }
            }
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        up.stop();
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);

    let mut fresh = up.connect().await;
    fresh
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let StreamItem::Thread(snapshot) = fresh.next_item().await else {
        panic!("a fresh subscription starts with the snapshot")
    };
    let kinds: Vec<String> = snapshot.items.iter().map(|i| kind(&i.body)).collect();
    println!("items: {kinds:?}");
    assert!(
        kinds
            .iter()
            .any(|k| k.starts_with("tool:") || k == "command_execution"),
        "the agent used a tool"
    );
    assert!(
        snapshot.items.iter().all(|i| i.started_at.is_some()),
        "every item has its start time"
    );
    let out = std::env::var("FTLL_E2E_SNAPSHOT").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../target/e2e-transcript.json").into()
    });
    std::fs::write(&out, serde_json::to_string_pretty(&snapshot).unwrap()).unwrap();
    println!("snapshot -> {out}");
    up.stop();
}

/// Put a known Markdown exchange at the beginning of a long imported history.
/// A new gateway turn puts the desktop at the other end of the timeline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway"]
async fn find_an_imported_code_block_after_a_live_turn() {
    use super::e2e_composer::{gateway_project, run_desktop, snapshot};
    use super::e2e_delegate::{finished, local_auth};
    use ftll_protocol::transcript::{Message, Role};
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client, project, model) = gateway_project(data.path(), folder.path()).await;
    let markdown = r#"| Name | Status |
| --- | --- |
| Preview | Ready |

- [x] Build complete

```rust
fn main() { println!("hello"); }
```

<details><summary>Release notes</summary>

Only Saffron made the cut.

</details>"#;
    let mut messages = vec![
        Message {
            role: Role::User,
            text: "Show the release report.".into(),
        },
        Message {
            role: Role::Assistant,
            text: markdown.into(),
        },
    ];
    for n in 1..=120 {
        messages.push(Message {
            role: Role::User,
            text: format!("Check build {n}."),
        });
        messages.push(Message {
            role: Role::Assistant,
            text: format!("Build {n} passed."),
        });
    }
    let Reply::Thread { thread } = client
        .command(Command::ThreadImport {
            project: project.id,
            model: Some(model),
            messages,
            repositories: None,
        })
        .await
        .unwrap()
    else {
        panic!("imported history")
    };
    let id = thread.id;
    client
        .command(Command::MessageSend {
            thread: id.clone(),
            text: "Reply with only the word Indigo.".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let answer = finished(up.1, &local_auth(&data.path().join("commander")), &id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert!(answer.said.contains("Indigo"));
    let state = snapshot(&mut client, &id).await;
    let key = |at: usize| format!("item-{}", state.items[at].id);
    let notice = key(242);
    assert!(matches!(state.items[242].body, TurnItemBody::SystemNotice { .. }));
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":notice,"wait_s":60},
        {"t":0.3,"type":"mark","name":"before"},
        {"t":0.4,"type":"key","cmd":true,"name":"f"},
        {"t":0.5,"focus_key":"find-input","wait_s":60},
        {"t":0.6,"type":"type","text":"saffron","every":0.005},
        {"t":0.7,"type":"key","name":"Enter"},
        {"t":0.8,"type":"move","key":key(1),"wait_s":60},
        {"t":1.0,"key":"copy","wait_s":60},
        {"t":1.1,"type":"move","key":"toast","wait_s":60},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (end, first) = run_desktop(data.path(), up.1, script).await;
    for tree in [&end, &first] {
        let active: std::collections::HashSet<_> = tree
            .iter()
            .filter(|e| e["inert"] != true)
            .filter_map(|e| e["key"].as_str())
            .collect();
        let mounted = (0..state.items.len())
            .filter(|&n| active.contains(key(n).as_str()))
            .count();
        assert!((1..state.items.len() / 2).contains(&mounted), "{mounted} mounted");
        println!("Desktop mounted {mounted} of {} items.", state.items.len());
    }
    let has = |tree: &[serde_json::Value], text: &str| {
        tree.iter()
            .any(|e| e["text"].as_str().is_some_and(|s| s.contains(text)))
    };
    assert!(!end.iter().any(|e| e["key"] == key(1)));
    assert!(has(&end, "Imported conversation.") && has(&end, "Indigo"));
    assert!(!first.iter().any(|e| e["key"] == notice && e["inert"] != true));
    for text in [
        "Preview",
        "Ready",
        "Build complete",
        "Release notes",
        "Only Saffron made the cut.",
        "1 of 1",
        "rust",
        "Copied code",
    ] {
        assert!(has(&first, text), "missing {text}");
    }
    assert!(
        first
            .iter()
            .any(|e| e["key"] == "copy" && e["label"] == "Copy code")
    );
    println!(
        "Find opened the hidden match in the first reply. The table, task, Rust block and Copy confirmation rendered."
    );
}

/// A provider may omit reasoning. Use known, synthetic text for the disclosure
/// and keep both turns on the same real FTLL and OpenCode processes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/turn-details.sh"]
async fn inspect_a_gateway_turn_and_expand_a_sample_reasoning_part() {
    use super::e2e_bootstrap::git;
    use super::e2e_composer::{gateway_project, install_endpoint, run_desktop, snapshot};
    use super::e2e_delegate::{finished, local_auth};
    use super::e2e_two_satellites::accounts::{STAND_IN_KEY, stand_in};
    use serde_json::{Value, json};

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    git(folder.path(), &["init", "-q", "-b", "release"]);
    git(folder.path(), &["commit", "-q", "--allow-empty", "-m", "Start"]);
    let (up, mut client, project, gateway) = gateway_project(data.path(), folder.path()).await;
    let auth = local_auth(&data.path().join("commander"));
    let turn = async |client: &mut Client, model: &str, word: &str| {
        let Reply::Thread { thread } = client
            .command(Command::ThreadCreate {
                project: project.id.clone(),
                title: Some(format!("Check {word}")),
                model: Some(model.into()),
                workspace: Default::default(),
            })
            .await
            .unwrap()
        else {
            panic!("thread")
        };
        client
            .command(Command::MessageSend {
                thread: thread.id.clone(),
                text: format!("Reply with exactly {word}."),
                attachments: vec![],
                delivery: Default::default(),
            })
            .await
            .unwrap();
        let answer = finished(up.1, &auth, &thread.id).await;
        assert_eq!(answer.outcome, RunOutcome::Completed);
        assert!(answer.said.contains(word));
        snapshot(client, &thread.id).await
    };
    let has = |tree: &[Value], word: &str| {
        tree.iter()
            .any(|e| e["inert"] != true && e["text"].as_str().is_some_and(|s| s.contains(word)))
    };
    let real = turn(&mut client, &gateway, "Saffron").await;
    assert!(real.usage.is_some_and(|u| u.context_tokens > 0));
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",real.thread.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"git-branch","wait_s":60},
        {"t":0.3,"type":"move","key":"context-usage","wait_s":60},
        {"t":0.4,"key":format!("copy-{}",real.runs[0].id),"wait_s":60},
        {"t":0.5,"type":"move","key":"toast","wait_s":60},
        {"t":0.6,"type":"mark","name":"before"},
        {"t":0.7,"type":"key","name":"i","cmd":true},
        {"t":0.8,"type":"move","key":"details-usage","wait_s":60},
        {"t":0.9,"type":"mark","name":"after"}
    ]);
    let (copied, details) = run_desktop(data.path(), up.1, script).await;
    assert!(has(&copied, "Copied the reply"));
    assert!(copied.iter().any(|e| {
        e["key"] == "turn-facts"
            && e["text"]
                .as_str()
                .is_some_and(|s| s.contains("s · ") && s.contains(" in · ") && s.contains(" out"))
    }));
    assert!(
        copied
            .iter()
            .any(|e| e["key"] == "context-usage" && e["text"].as_str().is_some_and(|s| s.contains('/')))
    );
    for expected in [&gateway[..], "release", "tokens in context", " in · "] {
        assert!(
            details
                .iter()
                .any(|e| e["path"].as_str().is_some_and(|p| p.contains("details"))
                    && e["text"].as_str().is_some_and(|s| s.contains(expected))),
            "missing {expected}"
        );
    }
    println!(
        "The gateway reply showed duration, token counts and the context meter. Copy confirmed. Details showed the model, branch and usage."
    );

    let (url, _) = stand_in(true).await;
    install_endpoint(&up, "Reasoning fixture", &url, "stand-in", STAND_IN_KEY).unwrap();
    let model = "reasoning-fixture/stand-in";
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Reply::Models { models, .. } = client
            .command(Command::ModelList {
                project: project.id.clone(),
            })
            .await
            .unwrap()
        else {
            panic!("models")
        };
        if models.iter().any(|m| m.id == model) {
            break;
        }
        assert!(Instant::now() < deadline, "sample model unavailable");
    }
    let sample = turn(&mut client, model, "pong").await;
    let item = sample
        .items
        .iter()
        .find(
            |it| matches!(&it.body,TurnItemBody::Reasoning{text,streaming:false} if text.contains("Juniper")),
        )
        .expect("OpenCode mapped the sample reasoning");
    let toggle = format!("reasoning-toggle-{}", item.id);
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",sample.thread.id),"wait_s":60},
        {"t":0.3,"type":"move","key":format!("title-of-{}",sample.thread.id),"wait_s":60},
        {"t":0.4,"type":"move","key":format!("copy-{}",sample.runs[0].id),"wait_s":60},
        {"t":0.5,"key":format!("toggle-turn-{}",sample.runs[0].id),"wait_s":60},
        {"t":0.7,"type":"move","key":toggle,"wait_s":60},
        {"t":0.8,"type":"mark","name":"before"},
        {"t":0.9,"key":toggle},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (folded, expanded) = run_desktop(data.path(), up.1, script).await;
    assert!(has(&folded, "Thought") && has(&folded, "pong") && !has(&folded, "Juniper"));
    assert!(has(&expanded, "Juniper") && has(&expanded, "pong"));
    println!("OpenCode delivered the local sample. The desktop hid Juniper until the disclosure opened.");
}
