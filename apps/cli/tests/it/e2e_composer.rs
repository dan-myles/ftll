//! The composer end to end through `ftll up` (the commander routing to its satellite) against a
//! real `opencode serve` on the free `opencode/big-pickle`: a
//! message queued behind a running one, a message steered into a run, an attached file and an
//! `@`-mentioned one the agent reads, `/clear`, plus the model list and file search.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `scripts/e2e-composer.sh`, or
//! `cargo test -p ftll-cli --test it e2e_composer:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    Attachment, Command, Event, Reply, Request, RunOutcome, StreamItem, Thread, ThreadId, TurnItemBody,
};
use ftll_testkit::Client;

const MODEL: &str = "opencode/big-pickle";

/// `ftll up`, and where it listens.
struct Up(Child, std::net::SocketAddr, std::path::PathBuf);

impl Drop for Up {
    fn drop(&mut self) {
        let _ = Process::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status();
        let _ = self.0.wait();
    }
}

async fn start(data: &std::path::Path) -> (Up, Client) {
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
    let deadline = Instant::now() + Duration::from_secs(30);
    while tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err() {
        assert!(Instant::now() < deadline, "ftll up never listened");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = ([127, 0, 0, 1], port).into();
    let up = Up(child, addr, data.to_owned());
    let client = up.connect().await;
    (up, client)
}

impl Up {
    /// A client of the commander in `ftll up`, with the local token it wrote before listening.
    async fn connect(&self) -> Client {
        let path = self.2.join("commander").join(ftll_link::pairing::LOCAL_TOKEN);
        let token = ftll_link::pairing::read_local_token(&path)
            .unwrap()
            .expect("a local token");
        let auth = ftll_protocol::machine::Credential::Local(token).to_auth();
        Client::connect_as(self.1, Some(auth)).await
    }
}

/// Commands can wait on OpenCode starting up; retry the ones it refuses while it boots.
async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline && error.code == ftll_protocol::ErrorCode::Backend => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

fn send(thread: &ThreadId, text: &str, delivery: Delivery, attachments: Vec<Attachment>) -> Command {
    Command::MessageSend {
        thread: thread.clone(),
        text: text.into(),
        attachments,
        delivery,
    }
}

/// What a thread's stream shows, as the runs come and go.
#[derive(Default)]
struct Watch {
    /// `(user text, assistant replies)` per run, in order.
    runs: Vec<(Vec<String>, String, Option<RunOutcome>)>,
}

impl Watch {
    fn print(&self, title: &str) {
        println!("--- {title}");
        for (at, (users, reply, outcome)) in self.runs.iter().enumerate() {
            println!("run {}: user {:?}", at + 1, users);
            println!("       agent {:?}", reply.trim());
            println!("       ended {outcome:?}");
        }
    }
}

/// OpenCode's free models answer with this once the day's free usage is spent (a 429). Nothing
/// FTLL does can change that, so the run reports itself skipped rather than failed.
fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// Reads the thread's events until `finished` runs have ended. `None` when OpenCode's free tier
/// is spent: the test then stops, skipped.
async fn watch(client: &mut Client, finished: usize) -> Option<Watch> {
    let mut seen = Watch::default();
    let mut texts: std::collections::HashMap<String, String> = Default::default();
    let mut ended = 0;
    while ended < finished {
        // A real model can be quiet for a while between events.
        let item = client.next_item_within(Duration::from_secs(180)).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::RunStarted { .. } => seen.runs.push((Vec::new(), String::new(), None)),
            Event::ItemUpserted { item } => match item.body {
                TurnItemBody::UserMessage { text, .. } => {
                    if let Some(run) = seen.runs.last_mut() {
                        run.0.push(text);
                    }
                }
                TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                } => {
                    texts.insert(item.id.0.clone(), text.clone());
                    if let Some(run) = seen.runs.last_mut() {
                        run.1 = texts.values().cloned().collect::<Vec<_>>().join(" ");
                    }
                }
                _ => {}
            },
            Event::RunFinished { outcome, .. } => {
                if free_tier_spent(&outcome) {
                    println!("skipped: free tier limit ({outcome:?})");
                    return None;
                }
                if let Some(run) = seen.runs.last_mut() {
                    run.2 = Some(outcome);
                }
                texts.clear();
                ended += 1;
            }
            _ => {}
        }
    }
    Some(seen)
}

async fn new_thread(client: &mut Client, project: &ftll_protocol::Project) -> Thread {
    let Reply::Thread { thread } = command(
        client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("expected a thread")
    };
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
        })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Thread(_)));
    thread
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn the_composer_against_real_opencode() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("notes.txt"),
        "The secret word is PERIWINKLE-42.\n",
    )
    .unwrap();
    std::fs::create_dir_all(folder.path().join("src")).unwrap();
    std::fs::write(folder.path().join("src/orchestrator.rs"), "// empty\n").unwrap();
    let (up, mut client) = start(data.path()).await;
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("expected a project")
    };

    let Reply::Models { models, default } = command(
        &mut client,
        Command::ModelList {
            project: project.id.clone(),
        },
    )
    .await
    else {
        panic!("expected models")
    };
    let with_variants = models.iter().filter(|m| !m.variants.is_empty()).count();
    println!(
        "model.list: {} models, {with_variants} with variants, default {default:?}",
        models.len()
    );
    assert!(models.iter().any(|m| m.id == MODEL));
    let Reply::Files { files } = command(
        &mut client,
        Command::FileSearch {
            project: project.id.clone(),
            query: "orch".into(),
            limit: 5,
        },
    )
    .await
    else {
        panic!("expected files")
    };
    println!(
        "file.search \"orch\": {:?}",
        files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    assert_eq!(files[0].path, "src/orchestrator.rs");

    // 1. Queue: a second message sent while the first runs waits, then runs after it.
    let thread = new_thread(&mut client, &project).await;
    let first = command(
        &mut client,
        send(
            &thread.id,
            "Write the numbers 1 to 30, one per line. No tools.",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    assert!(matches!(first, Reply::MessageSent { .. }), "got {first:?}");
    let second = command(
        &mut client,
        send(
            &thread.id,
            "Now reply with exactly: queued-second",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    println!("second message while running -> {second:?}");
    assert!(matches!(second, Reply::MessageQueued { .. }), "got {second:?}");
    let Some(queued) = watch(&mut client, 2).await else {
        return;
    };
    queued.print("1. queue");
    assert_eq!(queued.runs.len(), 2);
    assert_eq!(queued.runs[1].0, ["Now reply with exactly: queued-second"]);
    assert!(queued.runs.iter().all(|r| r.2 == Some(RunOutcome::Completed)));
    assert!(queued.runs[1].1.contains("queued-second"));

    // 2. Steer: a message delivered into the running turn.
    let thread = new_thread(&mut client, &project).await;
    command(
        &mut client,
        send(
            &thread.id,
            "Write a numbered list of 40 fruits, one per line. No tools.",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let steered = command(
        &mut client,
        send(
            &thread.id,
            "Change of plan: after that, reply with only the word BANANA.",
            Delivery::Steer,
            vec![],
        ),
    )
    .await;
    println!("steer while running -> {steered:?}");
    let Some(mut seen) = watch(&mut client, 1).await else {
        return;
    };
    // OpenCode runs a steer that missed the last model call as its own execution right after.
    if !seen.runs.iter().any(|r| r.1.contains("BANANA")) {
        let Some(more) = watch(&mut client, 1).await else {
            return;
        };
        seen.runs.extend(more.runs);
    }
    seen.print("2. steer");
    assert!(
        seen.runs.iter().any(|r| r.1.contains("BANANA")),
        "the agent acted on the steered message"
    );

    // 3. An attached file (bytes) and an @-mentioned workspace file.
    let thread = new_thread(&mut client, &project).await;
    let attached = Attachment::Inline {
        name: "attached.txt".into(),
        mime: "text/plain".into(),
        data: b"The password is TANGERINE-7.".to_vec().into(),
    };
    let mentioned = Attachment::Path {
        path: "notes.txt".into(),
    };
    command(
        &mut client,
        send(
            &thread.id,
            "In one line: the secret word in @notes.txt and the password in attached.txt. No tools.",
            Delivery::Queue,
            vec![attached, mentioned],
        ),
    )
    .await;
    let Some(read) = watch(&mut client, 1).await else {
        return;
    };
    read.print("3. attachments");
    let reply = &read.runs[0].1;
    assert!(
        reply.contains("PERIWINKLE-42") && reply.contains("TANGERINE-7"),
        "got {reply:?}"
    );

    // 4. /clear: a fresh OpenCode session in the same thread.
    command(
        &mut client,
        send(
            &thread.id,
            "Remember the word KUMQUAT. Reply with just: ok",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    let Some(seen) = watch(&mut client, 1).await else {
        return;
    };
    seen.print("4a. before /clear");
    let cleared = command(
        &mut client,
        Command::ThreadClear {
            thread: thread.id.clone(),
        },
    )
    .await;
    println!("thread.clear -> {cleared:?}");
    command(
        &mut client,
        send(
            &thread.id,
            "What word did I ask you to remember earlier? If you were never told one, reply with just: NONE",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    let Some(after) = watch(&mut client, 1).await else {
        return;
    };
    after.print("4b. after /clear");
    assert!(
        !after.runs[0].1.contains("KUMQUAT"),
        "the fresh session doesn't know the old conversation"
    );

    // 5. /compact: OpenCode summarizes the session, as a run of its own.
    let compacted = command(
        &mut client,
        Command::ThreadCompact {
            thread: thread.id.clone(),
        },
    )
    .await;
    println!("thread.compact -> {compacted:?}");
    let Some(compaction) = watch(&mut client, 1).await else {
        return;
    };
    compaction.print("5. compact");
    assert_eq!(compaction.runs[0].2, Some(RunOutcome::Completed));

    // 6. Edit from here: rewind the conversation to before a message.
    let Reply::MessageSent { item, .. } = command(
        &mut client,
        send(&thread.id, "Reply with just: rewind-me", Delivery::Queue, vec![]),
    )
    .await
    else {
        panic!("expected a run")
    };
    let Some(seen) = watch(&mut client, 1).await else {
        return;
    };
    seen.print("6a. before rewind");
    let rewound = command(
        &mut client,
        Command::ThreadRewind {
            thread: thread.id.clone(),
            item,
        },
    )
    .await;
    println!("thread.rewind -> {rewound:?}");
    let mut fresh = up.connect().await;
    fresh
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
        })
        .await
        .unwrap();
    let StreamItem::Thread(snapshot) = fresh.next_item().await else {
        panic!("expected a snapshot")
    };
    let users: Vec<String> = snapshot
        .items
        .iter()
        .filter_map(|i| match &i.body {
            TurnItemBody::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    println!("--- 6b. after rewind, user messages left: {users:?}");
    assert!(!users.iter().any(|u| u.contains("rewind-me")));
}
