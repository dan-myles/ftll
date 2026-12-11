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
    let out = std::env::var("FTLL_E2E_SNAPSHOT")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/e2e-transcript.json").into());
    std::fs::write(&out, serde_json::to_string_pretty(&snapshot).unwrap()).unwrap();
    println!("snapshot -> {out}");
    up.stop();
}
