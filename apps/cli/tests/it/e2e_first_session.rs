//! The first session end to end, against a real `opencode serve` and a free OpenCode model:
//! add a folder, create a thread, stream a reply, restart `ftll up`, find it all again.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `scripts/e2e-first-session.sh`, or
//! `cargo test -p ftll-cli --test it e2e_first_session:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::composer::Delivery;
use ftll_protocol::{Command, Event, Reply, Request, RunOutcome, StreamItem, TurnItemBody};
use ftll_testkit::Client;

const MODEL: &str = "opencode/big-pickle";
const PROMPT: &str = "Reply with exactly: pong";
/// OpenCode's free models answer with this once the day's free usage is spent (a 429). Nothing
/// FTLL does can change that, so the run reports itself skipped rather than failed.
fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// How long to wait for each stream item from a real model. A free model can be slow.
const MODEL_WAIT: Duration = Duration::from_secs(180);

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
        println!("started ftll up pid {} on port {port}", child.id());
        Self {
            child,
            port,
            data: data.to_owned(),
        }
    }

    async fn connect(&self) -> Client {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                .await
                .is_ok()
            {
                // The commander's local token, which `ftll up` wrote before it listened.
                let path = self.data.join("commander").join(ftll_link::pairing::LOCAL_TOKEN);
                let token = ftll_link::pairing::read_local_token(&path)
                    .unwrap()
                    .expect("a local token");
                let auth = ftll_protocol::machine::Credential::Local(token).to_auth();
                return Client::connect_as(([127, 0, 0, 1], self.port).into(), Some(auth)).await;
            }
            assert!(Instant::now() < deadline, "ftll up never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// SIGKILL: no destructors run. The `opencode serve` it started must die anyway.
    async fn crash(mut self, data: &std::path::Path) {
        let record = std::fs::read_to_string(data.join("satellite").join("opencode.pid"))
            .expect("ftll up records its opencode");
        let record: serde_json::Value = serde_json::from_str(&record).expect("the record is JSON");
        let opencode = record["pid"]
            .as_u64()
            .expect("the record names a pid")
            .to_string();
        assert!(
            Process::new("kill")
                .args(["-0", &opencode])
                .status()
                .unwrap()
                .success(),
            "opencode serve {opencode} is running before the crash"
        );
        let pid = self.child.id().to_string();
        assert!(
            Process::new("kill")
                .args(["-KILL", &pid])
                .status()
                .unwrap()
                .success()
        );
        println!("killed ftll up pid {pid}: {}", self.child.wait().unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let alive = Process::new("kill")
                .args(["-0", &opencode])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            if !alive {
                println!("its opencode serve pid {opencode} exited too");
                return;
            }
            assert!(
                Instant::now() < deadline,
                "opencode serve {opencode} outlived a killed ftll up"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// SIGTERM, so ftll up stops its `opencode serve` on the way out.
    fn stop(mut self) {
        let pid = self.child.id().to_string();
        let status = Process::new("kill").args(["-TERM", &pid]).status().unwrap();
        assert!(status.success());
        let status = self.child.wait().unwrap();
        println!("stopped ftll up pid {pid}: {status}");
    }
}

/// A failed assertion mustn't leave a daemon (and its `opencode serve`) running behind the test.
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

/// Commands can wait on OpenCode starting up; retry the ones it refuses while it boots.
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

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn first_session_survives_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();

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
    println!("project.add -> {} ({})", project.name, project.id);

    let Reply::Thread { thread } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("thread.create returns a thread")
    };
    println!("thread.create -> {} on {MODEL}", thread.id);

    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    assert!(matches!(
        client.next_item_within(MODEL_WAIT).await,
        StreamItem::Thread(_)
    ));

    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Vec::new(),
            delivery: Delivery::Queue,
        },
    )
    .await;
    println!("message.send -> {PROMPT:?}");

    let started = Instant::now();
    let mut streamed = String::new();
    let mut deltas = 0;
    let outcome = loop {
        let item = client.next_item_within(MODEL_WAIT).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemTextAppended { text, .. } => {
                deltas += 1;
                streamed.push_str(&text);
                println!("  +{:>5}ms delta {text:?}", started.elapsed().as_millis());
            }
            Event::ItemUpserted { item } => {
                if let TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                } = &item.body
                {
                    println!("  assistant message done: {text:?}");
                }
            }
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    println!(
        "run.finished -> {outcome:?} after {}ms, {deltas} deltas",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    assert!(deltas > 0, "the reply streamed");
    assert!(streamed.to_lowercase().contains("pong"), "streamed {streamed:?}");

    drop(client);
    up.crash(data.path()).await;

    let up = Up::start(data.path());
    let mut client = up.connect().await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(shell) = client.next_item_within(MODEL_WAIT).await else {
        panic!("a fresh shell subscription starts with a snapshot")
    };
    assert!(
        shell.threads.iter().any(|t| t.id == thread.id),
        "the thread is still listed"
    );
    println!(
        "after restart: shell lists {} project(s), {} thread(s)",
        shell.projects.len(),
        shell.threads.len()
    );

    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let StreamItem::Thread(snapshot) = client.next_item_within(MODEL_WAIT).await else {
        panic!("a fresh thread subscription starts with a snapshot")
    };
    let user = snapshot.items.iter().find_map(|i| match &i.body {
        TurnItemBody::UserMessage { text, .. } => Some(text.clone()),
        _ => None,
    });
    let assistant = snapshot.items.iter().find_map(|i| match &i.body {
        TurnItemBody::AssistantMessage { text, .. } => Some(text.clone()),
        _ => None,
    });
    println!(
        "after restart: thread {:?} has user {user:?} and assistant {assistant:?}",
        snapshot.thread.title
    );
    assert_eq!(user.as_deref(), Some(PROMPT));
    assert!(assistant.unwrap_or_default().to_lowercase().contains("pong"));

    // The thread keeps its OpenCode session across the restart, so the conversation continues.
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: "Reply with exactly: ping".into(),
            attachments: Vec::new(),
            delivery: Delivery::Queue,
        },
    )
    .await;
    let mut streamed = String::new();
    let outcome = loop {
        let item = client.next_item_within(MODEL_WAIT).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemTextAppended { text, .. } => streamed.push_str(&text),
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    println!("after restart: a second message streamed {streamed:?} and ended {outcome:?}");
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    assert!(streamed.to_lowercase().contains("ping"), "streamed {streamed:?}");
    up.stop();
}
