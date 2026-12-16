//! The composer end to end through `ftll up` (the commander routing to its satellite) against a
//! real `opencode serve` on the free `opencode/big-pickle`: a
//! message queued behind a running one, a message steered into a run, an attached file and an
//! `@`-mentioned one the agent reads, `/clear`, plus the model list and file search.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `scripts/e2e-composer.sh`, or
//! `scripts/e2e-composer.sh --gateway` for the real desktop and gateway.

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
pub(super) struct Up(Child, pub(super) std::net::SocketAddr, std::path::PathBuf);

impl Drop for Up {
    fn drop(&mut self) {
        let _ = Process::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status();
        let _ = self.0.wait();
    }
}

pub(super) async fn start(data: &std::path::Path) -> (Up, Client) {
    use ftll_testkit::fleet::{UP_LISTENING, spawn};
    let mut command = Process::new(env!("CARGO_BIN_EXE_ftll"));
    command.args(["up", "--port", "0", "--data-dir"]).arg(data);
    let (child, addr) = spawn(command, UP_LISTENING, "ftll up").expect("ftll up starts");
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
    new_thread_on(client, project, MODEL).await
}

async fn new_thread_on(client: &mut Client, project: &ftll_protocol::Project, model: &str) -> Thread {
    let Reply::Thread { thread } = command(
        client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(model.into()),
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
            log: None,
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
            log: None,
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

/// S4: the coordinator's OpenAI-compatible gateway, added as an endpoint account (K1) on `up`'s
/// commander, its key from `API_KEY_CMD` on stdin, never printed. Returns the model to use, or
/// `None` without the gateway (the test then runs on big-pickle).
fn add_gateway(up: &Up) -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let file = std::path::PathBuf::from(home).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        if let Some((name, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            values.insert(name.trim().to_owned(), value.to_owned());
        }
    }
    let output = Process::new("sh")
        .args(["-c", values.get("API_KEY_CMD")?])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if !output.status.success() || key.is_empty() {
        return None;
    }
    let (base_url, model) = (
        values.get("BASE_URL")?.trim_end_matches('/'),
        values.get("MODEL")?,
    );
    install_endpoint(up, "E2E gateway", base_url, model, &key)?;
    println!("gateway added as an endpoint account; model e2e-gateway/{model}");
    Some(format!("e2e-gateway/{model}"))
}

pub(super) fn install_endpoint(up: &Up, name: &str, base_url: &str, model: &str, key: &str) -> Option<()> {
    let mut add = Process::new(env!("CARGO_BIN_EXE_ftll"))
        .args(["accounts", "--port", &up.1.port().to_string(), "--data-dir"])
        .arg(up.2.join("commander"))
        .args(["add-endpoint", name, "--base-url", base_url, "--models", model])
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    {
        use std::io::Write;
        add.stdin.take()?.write_all(key.as_bytes()).ok()?;
    }
    let done = add.wait_with_output().ok()?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(!said.contains(key), "the key never shows");
    assert!(done.status.success(), "ftll accounts add-endpoint failed: {said}");
    Some(())
}

/// The thread as the commander shows it now, from a fresh subscription.
pub(super) async fn snapshot(client: &mut Client, thread: &ThreadId) -> ftll_protocol::ThreadSnapshot {
    client
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    loop {
        if let StreamItem::Thread(snapshot) = client.next_item().await
            && snapshot.thread.id == *thread
        {
            return snapshot;
        }
    }
}

fn print_snapshot(title: &str, snapshot: &ftll_protocol::ThreadSnapshot) {
    println!("--- {title}");
    for run in &snapshot.runs {
        println!("run {} {:?}", run.id, run.status);
    }
    for item in &snapshot.items {
        let text = match &item.body {
            TurnItemBody::UserMessage { text, .. } => format!("user {text:?}"),
            TurnItemBody::AssistantMessage { text, .. } => format!("agent {:?}", text.trim()),
            other => format!("{other:?}").chars().take(80).collect(),
        };
        println!("  {:?} in {:?}: {text}", item.status, item.run);
    }
}

/// S4: `ftll up` killed (SIGKILL) mid-run and started again on its data: the new daemon reads on
/// from each session's kept checkpoint. Nothing is told twice: no reply shows twice, no finished
/// period comes back as a new run, every run ends, and the thread takes the next message.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn a_killed_ftll_up_reads_on_from_its_checkpoints() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let model = add_gateway(&up).unwrap_or_else(|| MODEL.to_owned());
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
    let thread = new_thread_on(&mut client, &project, &model).await;
    command(
        &mut client,
        send(
            &thread.id,
            "Reply with exactly: first-done",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    let Some(seen) = watch(&mut client, 1).await else {
        return;
    };
    seen.print("before the kills");
    // Mid-run: killed once the reply streams.
    command(
        &mut client,
        send(
            &thread.id,
            "Write the numbers 1 to 60, one per line. No tools.",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        assert!(Instant::now() < deadline, "the second reply never streamed");
        // The agent's reply has begun: streamed text, or its item.
        if let StreamItem::Event(record) = client.next_item_within(Duration::from_secs(180)).await
            && match record.event {
                Event::ItemTextAppended { .. } => true,
                Event::ItemUpserted { item } => {
                    matches!(
                        item.body,
                        TurnItemBody::AssistantMessage { .. } | TurnItemBody::Reasoning { .. }
                    )
                }
                _ => false,
            }
        {
            break;
        }
    }
    let mut up = up;
    let _ = up.0.kill();
    let _ = up.0.wait();
    // Reaped: its Drop would signal a pid another process may have by now.
    std::mem::forget(up);
    drop(client);
    let (again, mut client) = start(data.path()).await;
    // Every run ends, the killed one included, whatever the replay of its message finds.
    let deadline = Instant::now() + Duration::from_secs(240);
    let after = loop {
        let now = snapshot(&mut client, &thread.id).await;
        if now.runs.iter().all(|run| run.ended_at.is_some()) && now.queue.is_empty() {
            break now;
        }
        assert!(Instant::now() < deadline, "a run never ended after the restart");
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    print_snapshot("after the kill and restart", &after);
    command(
        &mut client,
        send(
            &thread.id,
            "Reply with exactly: after-restart",
            Delivery::Queue,
            vec![],
        ),
    )
    .await;
    let Some(seen) = watch(&mut client, 1).await else {
        return;
    };
    seen.print("the next message");
    let last = snapshot(&mut client, &thread.id).await;
    print_snapshot("at the end", &last);
    let replies: Vec<&str> = last
        .items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::AssistantMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        replies.iter().filter(|text| text.contains("first-done")).count(),
        1,
        "the first reply shows once: {replies:?}"
    );
    assert_eq!(
        replies
            .iter()
            .filter(|text| text.contains("after-restart"))
            .count(),
        1,
        "the next message is answered once: {replies:?}"
    );
    assert!(last.runs.iter().all(|run| run.ended_at.is_some()));
    // The finished first run comes back as no new run: the restart added runs only for the
    // killed message (its replay) and the next.
    assert!(
        last.runs.len() <= after.runs.len() + 1,
        "{} runs before the next message, {} after",
        after.runs.len(),
        last.runs.len()
    );
    drop(again);
}

// U6: the composer and app gaps, on the gateway.

/// A 1×1 PNG, for an image the user sends.
pub(super) const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00,
    0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05,
    0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
    0x60, 0x82,
];

/// How a question is answered: its words, then the files that go with them.
type Answer<'a> = &'a dyn Fn(&ftll_protocol::Question) -> (Vec<String>, Vec<Attachment>);

/// Sends `text` and plays the run out: approves what the agent asks once, answers a question
/// with `answer`'s words and files. Returns the agent's last reply and how many questions came.
async fn play(
    client: &mut Client,
    thread: &ThreadId,
    text: &str,
    answer: Answer<'_>,
) -> (String, usize, Option<RunOutcome>) {
    command(client, send(thread, text, Delivery::Queue, Vec::new())).await;
    println!("> {text}");
    let (mut reply, mut asked, mut outcome) = (String::new(), 0, None);
    while outcome.is_none() {
        let item = client.next_item_within(Duration::from_secs(240)).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemUpserted { item } if item.status == ftll_protocol::ItemStatus::Running => {
                match &item.body {
                    TurnItemBody::ApprovalRequest {
                        approval,
                        action,
                        resources,
                        ..
                    } => {
                        println!("  approval: {action} {resources:?} -> once");
                        command(
                            client,
                            Command::ApprovalRespond {
                                thread: thread.clone(),
                                approval: approval.clone(),
                                decision: ftll_protocol::ApprovalDecision::Once,
                            },
                        )
                        .await;
                    }
                    TurnItemBody::UserInputRequest {
                        request, questions, ..
                    } => {
                        asked += 1;
                        let mut answers = ftll_protocol::Answers::new();
                        let mut files = std::collections::BTreeMap::new();
                        for question in questions {
                            let (words, attached) = answer(question);
                            println!(
                                "  question {:?} (custom: {}) -> {words:?}, {} files",
                                question.question,
                                question.custom,
                                attached.len()
                            );
                            answers.insert(question.key.clone(), words);
                            if !attached.is_empty() {
                                files.insert(question.key.clone(), attached);
                            }
                        }
                        let reply = command(
                            client,
                            Command::QuestionRespond {
                                thread: thread.clone(),
                                request: request.clone(),
                                answers: Some(answers),
                                files,
                            },
                        )
                        .await;
                        assert_eq!(reply, Reply::Accepted);
                    }
                    _ => {}
                }
            }
            Event::ItemUpserted { item } => {
                if let TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                } = item.body
                {
                    reply = text;
                }
            }
            Event::RunFinished { outcome: ended, .. } => outcome = Some(ended),
            _ => {}
        }
    }
    println!(
        "  ended {outcome:?}; reply {:?}",
        reply.chars().take(160).collect::<String>()
    );
    (reply, asked, outcome)
}

/// OpenCode can decline a prediction. Give it up to three independent conversations,
/// but never retry an unsuccessful send, a broken script or a failed Tab insertion.
async fn check_suggestion(up: &Up, project: &ftll_protocol::Project, model: &str) {
    std::fs::write(up.2.join("prefs.json"), r#"{"composer":{"suggestions":true}}"#).unwrap();
    for topic in ["a Rust CSV parser", "a TTL cache", "a Markdown link scanner"] {
        let mut client = up.connect().await;
        let thread = new_thread_on(&mut client, project, model).await;
        let prompt = format!(
            "I need a design and tests for {topic}. Give just the design in one sentence. \
             Then ask me if I want the test cases next. No tools."
        );
        let script = serde_json::json!([
            {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
            {"t": 0.2, "type": "move", "key": "transcript-empty", "wait_s": 60},
            {"t": 0.3, "focus_key": "composer-input", "wait_s": 60},
            {"t": 0.4, "type": "type", "text": prompt, "every": 0.002},
            {"t": 0.9, "type": "key", "name": "Enter"},
            {"t": 1.0, "type": "move", "key": "use-suggestion", "wait_s": 60},
            {"t": 1.1, "type": "mark", "name": "before"},
            {"t": 1.2, "type": "key", "name": "Tab"},
            {"t": 1.5, "type": "mark", "name": "after"}
        ]);
        let result = desktop_trees(&up.2, up.1, script, "1180x760").await;
        let state = snapshot(&mut up.connect().await, &thread.id).await;
        print_snapshot(topic, &state);
        assert_eq!(state.runs.len(), 1);
        assert_eq!(state.runs[0].status, ftll_protocol::RunStatus::Completed);
        assert!(state.queue.is_empty() && state.undelivered.is_empty());
        let users: Vec<_> = state
            .items
            .iter()
            .filter_map(|item| match &item.body {
                TurnItemBody::UserMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(users, [&prompt]);
        let (before, after) = match result {
            Err(error) if error.contains(r#"no element with key "use-suggestion" after"#) => {
                println!("No suggestion for {topic}");
                continue;
            }
            other => other.unwrap(),
        };
        let empty = find_key(&before["accessibility"], "composer-input").expect("empty composer");
        assert_eq!(empty["value"], "");
        assert!(find_key(&before["accessibility"], "use-suggestion").is_some());
        let ghost = empty["placeholder"].as_str().expect("ghost text");
        assert!(!ghost.trim().is_empty() && ghost.chars().count() <= 160);
        let draft = find_key(&after["accessibility"], "composer-input").expect("draft");
        assert_eq!(draft["value"], ghost);
        assert!(find_key(&after["accessibility"], "use-suggestion").is_none());
        println!("Ghost {ghost:?}. Tab inserted it verbatim. One user send, one run, nothing queued.");
        return;
    }
    panic!("no next prompt shown in three completed gateway turns");
}

fn find_key<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    if node["key"] == key {
        return Some(node);
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| find_key(child, key))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll, needs opencode 2.x on PATH and the e2e gateway"]
async fn the_composer_gaps_on_the_gateway() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let model = add_gateway(&up).expect("the e2e gateway is required");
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
    // The account reaches the satellite's OpenCode shortly after it's added.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Reply::Models { models, .. } = command(
            &mut client,
            Command::ModelList {
                project: project.id.clone(),
            },
        )
        .await
        else {
            panic!("models")
        };
        if models.iter().any(|m| m.id == model) {
            break;
        }
        assert!(Instant::now() < deadline, "the gateway's model never showed");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let thread = new_thread_on(&mut client, &project, &model).await;

    println!("--- 1. an image the user sends, read back for its thumbnail");
    command(
        &mut client,
        send(
            &thread.id,
            "Reply with the single word ok.",
            Delivery::Queue,
            vec![Attachment::Inline {
                name: "pixel.png".into(),
                mime: "image/png".into(),
                data: PIXEL.to_vec().into(),
            }],
        ),
    )
    .await;
    let seen = watch(&mut client, 1).await.expect("a run");
    seen.print("image");
    // A fresh connection keeps the subscription used by play and watch unique.
    let sent = snapshot(&mut up.connect().await, &thread.id)
        .await
        .items
        .into_iter()
        .find(|i| matches!(&i.body, TurnItemBody::UserMessage { attachments, .. } if !attachments.is_empty()))
        .expect("the message with its image");
    let Reply::Attachment { attachment } = command(
        &mut client,
        Command::AttachmentRead {
            thread: thread.id.clone(),
            item: sent.id.clone(),
            position: 0,
        },
    )
    .await
    else {
        panic!("the image's bytes")
    };
    assert_eq!(
        (attachment.mime.as_str(), attachment.data.as_ref()),
        ("image/png", PIXEL)
    );

    println!("--- 2. a question answered with a file");
    let attach = |q: &ftll_protocol::Question| {
        let file = Attachment::Inline {
            name: "secret.txt".into(),
            mime: "text/plain".into(),
            data: b"The secret word is PELICAN-77.\n".to_vec().into(),
        };
        let files = if q.custom { vec![file] } else { Vec::new() };
        let words = match q.options.first() {
            Some(option) if !q.custom => vec![option.value.clone()],
            _ => vec!["Here is the file.".to_owned()],
        };
        (words, files)
    };
    let ask = "Use the question tool to ask me for a file, letting me type my own answer. My answer will \
name a file path. Then use the read tool to read that file and reply with exactly the secret word in it.";
    let (reply, asked, _) = play(&mut client, &thread.id, ask, &attach).await;
    assert!(asked >= 1, "the agent asked");
    assert!(
        reply.contains("PELICAN-77"),
        "the agent read the attached file: {reply:?}"
    );

    // N2: a bare goal and clear have no model turn. Both must finish and show
    // the state that OpenCode actually kept for this session.
    let objective = "Reply with just GOAL-OK once, then mark this objective complete. No files.";
    for (argument, expected) in [
        ("", Some("No goal is set.")),
        (objective, None),
        ("", Some(objective)),
        ("clear", Some("No goal is set.")),
    ] {
        command(
            &mut client,
            Command::SlashCommandRun {
                thread: thread.id.clone(),
                name: "goal".into(),
                arguments: argument.into(),
            },
        )
        .await;
        let seen = watch(&mut client, 1).await.expect("a goal run");
        seen.print("goal");
        assert_eq!(seen.runs[0].2, Some(RunOutcome::Completed));
        if let Some(expected) = expected {
            let state = snapshot(&mut up.connect().await, &thread.id).await;
            let last = state.runs.last().unwrap();
            assert!(state.items.iter().any(|i| i.run.as_ref() == Some(&last.id)
                && matches!(&i.body, TurnItemBody::SystemNotice { message } if message.contains(expected))),
                "missing {expected} after /goal {argument}");
        }
    }

    println!("--- 3. a switch of model mid-thread says so");
    let other = "opencode/big-pickle";
    command(
        &mut client,
        Command::ThreadConfigure {
            thread: thread.id.clone(),
            model: Some(other.into()),
            variant: None,
        },
    )
    .await;
    let notes: Vec<String> = snapshot(&mut up.connect().await, &thread.id)
        .await
        .items
        .into_iter()
        .filter_map(|i| match i.body {
            TurnItemBody::SystemNotice { message } => Some(message),
            _ => None,
        })
        .collect();
    println!("  notices: {notes:?}");
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with(&format!("Switched from {model} to {other}")))
    );

    println!("--- 4. usage limits, as OpenCode reports them");
    let limits = command(
        &mut client,
        Command::UsageLimits {
            project: project.id.clone(),
        },
    )
    .await;
    println!("  {limits:?}");
    assert!(matches!(limits, Reply::UsageLimits { .. }));

    println!("--- 5. a real next prompt accepted with Tab");
    check_suggestion(&up, &project, &model).await;
    drop(up);
}

/// A read-only GitHub check with the real app, commander and satellite. The
/// disposable repository needs only an origin. No checkout, push or PR write.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and sign in to gh with read access to dan-myles/ftll"]
async fn the_app_inserts_a_real_pull_reference_without_sending() {
    use ftll_protocol::pulls;
    let data = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    super::e2e_bootstrap::git(repo.path(), &["init", "-b", "main"]);
    super::e2e_bootstrap::git(
        repo.path(),
        &["remote", "add", "origin", "https://github.com/dan-myles/ftll.git"],
    );
    let (up, mut client) = start(data.path()).await;
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: repo.path().canonicalize().unwrap().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("a project")
    };
    let thread = new_thread(&mut client, &project).await;
    let mut pulls = Vec::new();
    for filter in [pulls::Filter::Open, pulls::Filter::Closed] {
        let Reply::Pulls(pulls::Reply::List { rows, .. }) = command(
            &mut client,
            Command::Pulls(pulls::Command::List {
                captain: None,
                project: project.id.clone(),
                filter,
                query: String::new(),
                limit: pulls::MAX_LIST,
            }),
        )
        .await
        else {
            panic!("a pull list")
        };
        println!("pr.list {filter:?} returned {} rows", rows.len());
        if !rows.is_empty() {
            pulls = rows;
            break;
        }
    }
    let pr = pulls.first().expect("at least one real PR");
    let number = pr.number;
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
        {"t": 0.2, "focus_key": "composer-input", "wait_s": 60},
        {"t": 0.3, "type": "type", "text": "Review #", "every": 0.005},
        {"t": 0.4, "type": "move", "key": format!("reference-{number}"), "wait_s": 60},
        {"t": 0.5, "type": "mark", "name": "before"},
        {"t": 0.7, "key": format!("reference-{number}")},
        {"t": 0.9, "type": "mark", "name": "after"}
    ]);
    let (menu, picked) = run_desktop(data.path(), up.1, script).await;
    let key = format!("reference-{number}");
    assert!(menu.iter().any(|row| row["key"] == key));
    let input = picked.iter().find(|row| row["key"] == "composer-input").unwrap();
    assert_eq!(input["text"], format!("Review #{number} "));
    let state = snapshot(&mut client, &thread.id).await;
    assert!(state.runs.is_empty() && state.queue.is_empty());
    assert!(
        !state
            .items
            .iter()
            .any(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
    );
    println!(
        "Picked #{number} from dan-myles/ftll. Draft contains Review #{number}. No message, run or queue entry."
    );
}

/// Read Rune's UI tree at the script's before and after marks.
pub(super) async fn run_desktop(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    run_desktop_at_size(data, addr, script, "1180x760").await
}

pub(super) async fn run_desktop_at_size(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
    size: &str,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let (before, after) = desktop_trees(data, addr, script, size).await.unwrap();
    let elements = |tree: serde_json::Value| tree["elements"].as_array().unwrap().clone();
    (elements(before), elements(after))
}

pub(super) async fn desktop_trees(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
    size: &str,
) -> Result<(serde_json::Value, serde_json::Value), String> {
    let out = tempfile::tempdir_in(data).unwrap();
    let out = out.path();
    std::fs::write(out.join("script.json"), script.to_string()).unwrap();
    let desktop = std::path::Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
    let mut app = tokio::process::Command::new(desktop);
    app.current_dir(out)
        .args([
            "--realtime",
            "--script",
            "script.json",
            "--tree",
            "tree.json",
            "--tree-at",
            "mark:before",
            "--snap",
            "picked.png",
            "--size",
            size,
            "--at",
            "mark:after",
        ])
        .env("FTLL_PORT", addr.port().to_string())
        .env("FTLL_DATA_DIR", data)
        .env("FTLL_CONFIG_DIR", data)
        .env("FTLL_KEYCHAIN", "file")
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(260), app.output())
        .await
        .expect("desktop finished")
        .unwrap();
    if let Some(keep) = std::env::var_os("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&keep).unwrap();
        for name in ["picked.png", "tree.json", "tree.0.json"] {
            let _ = std::fs::copy(out.join(name), std::path::Path::new(&keep).join(name));
        }
    }
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let tree = |name: &str| serde_json::from_slice(&std::fs::read(out.join(name)).unwrap()).unwrap();
    Ok((tree("tree.0.json"), tree("tree.json")))
}

/// A disposable commander and project, ready for a turn on the gateway.
pub(super) async fn gateway_project(
    data: &std::path::Path,
    folder: &std::path::Path,
) -> (Up, Client, ftll_protocol::Project, String) {
    let (up, mut client) = start(data).await;
    let model = add_gateway(&up).expect("the e2e gateway is required");
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project")
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Reply::Models { models, .. } = command(
            &mut client,
            Command::ModelList {
                project: project.id.clone(),
            },
        )
        .await
        else {
            panic!("models")
        };
        if models.iter().any(|m| m.id == model) {
            break;
        }
        assert!(Instant::now() < deadline, "gateway model unavailable");
    }
    (up, client, project, model)
}

/// The real app and daemon read a merged PR, save and reopen the search, ask
/// OpenCode for a guide, then open its diff. No GitHub write action is used.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, the e2e gateway and read access to dan-myles/ftll"]
async fn the_app_reviews_a_merged_pull_without_posting() {
    let data = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    super::e2e_bootstrap::git(repo.path(), &["init", "-b", "main"]);
    super::e2e_bootstrap::git(
        repo.path(),
        &["remote", "add", "origin", "https://github.com/dan-myles/ftll.git"],
    );
    let (up, mut client, project, model) = gateway_project(data.path(), repo.path()).await;
    let thread = new_thread_on(&mut client, &project, &model).await;
    let script = serde_json::json!([
        {"t":0.1,"key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"type":"key","cmd":true,"name":"k"},
        {"t":0.4,"focus_key":"palette-query","wait_s":60},
        {"t":0.5,"type":"type","text":"Pull requests","every":0.005},
        {"t":0.7,"key":"palette-action-pulls.show","wait_s":60},
        {"t":0.8,"key":"pulls-filter-Closed","wait_s":60},
        {"t":0.9,"focus_key":"pulls-search","wait_s":60},
        {"t":1.0,"type":"type","text":"is:merged \"save searches\"","every":0.005},
        {"t":1.2,"key":"pulls-views","wait_s":60},
        {"t":1.3,"focus_key":"pulls-view-name","wait_s":60},
        {"t":1.4,"type":"type","text":"Saved reviews","every":0.005},
        {"t":1.6,"key":"pulls-view-save","wait_s":60},
        {"t":1.7,"key":"pulls-view-0","wait_s":60},
        {"t":1.8,"key":"pull-186","wait_s":60},
        {"t":1.9,"key":"pulls-tab-Guide","wait_s":60},
        {"t":2.0,"key":"pulls-guide-write","wait_s":60},
        {"t":2.1,"type":"move","key":"pulls-guide-note","wait_s":150},
        {"t":2.3,"type":"mark","name":"before"},
        // A generated note can wrap past the viewport. The controls end the page.
        {"t":2.4,"type":"wheel","key":"pulls-page","dy":-1600,"precise":true},
        {"t":2.5,"key":"pulls-guide-open","wait_s":60},
        {"t":2.6,"type":"move","key":"pulls-diff","wait_s":60},
        {"t":2.9,"type":"mark","name":"after"}
    ]);
    let (guide, diff) = run_desktop(data.path(), up.1, script).await;
    for key in ["pull-186", "pulls-guide-title", "pulls-guide-note"] {
        let item = guide
            .iter()
            .find(|item| item["key"] == key)
            .expect("a real guide stop");
        if key != "pull-186" {
            let words = item["text"].as_str().expect("guide text");
            assert!(!words.trim().is_empty());
            println!("{key} {words}");
        }
    }
    assert!(diff.iter().any(|item| item["key"] == "pulls-diff"));
    let state = snapshot(&mut client, &thread.id).await;
    assert!(state.runs.is_empty() && state.queue.is_empty());
    println!(
        "Saved search opened dan-myles/ftll #186. OpenCode wrote a guide, Open diff reached Files. No thread runs or queued messages."
    );
}

/// Configure a model with variants without sending it any data. Switch to
/// the gateway for the turn and check how the saved Return preference behaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, the gateway and a catalog model with effort variants"]
async fn choose_effort_then_send_multiline_markdown_on_the_gateway() {
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client, project, gateway) = gateway_project(data.path(), folder.path()).await;
    let Reply::Models { models, .. } = client
        .command(Command::ModelList {
            project: project.id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("models")
    };
    let choice = models
        .iter()
        .find(|m| !m.variants.is_empty() && m.id != gateway)
        .expect("a second model with effort variants");
    let variant = &choice.variants[0];
    let thread = new_thread_on(&mut client, &project, &choice.id).await;
    let key = format!("thread-{}", thread.id);
    let script = json!([
        {"t":0.1,"key":key,"wait_s":60},
        {"t":0.2,"type":"move","key":"effort-chip","wait_s":60},
        {"t":0.3,"type":"key","name":"e","cmd":true,"shift":true},
        {"t":0.4,"type":"move","key":format!("effort-{variant}"),"wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":format!("effort-{variant}")},
        {"t":0.7,"type":"key","name":"m","cmd":true,"shift":true},
        {"t":0.8,"focus_key":"model-search","wait_s":60},
        {"t":0.9,"type":"type","text":gateway,"every":0.002},
        {"t":1.1,"type":"move","key":format!("model-{gateway}"),"wait_s":60},
        {"t":1.2,"type":"mark","name":"after"}
    ]);
    let (efforts, filtered) = run_desktop(data.path(), up.1, script).await;
    assert!(efforts.iter().any(|e| e["key"] == "effort-Default"));
    assert!(filtered.iter().any(|e| e["key"] == "picker-provider-e2e-gateway"));
    assert!(
        !filtered
            .iter()
            .any(|e| e["key"] == format!("model-{}", choice.id))
    );
    let saved = snapshot(&mut up.connect().await, &thread.id).await;
    assert_eq!(saved.thread.variant.as_ref(), Some(variant));
    assert!(saved.runs.is_empty());
    println!(
        "Selected {variant} on {}. The model search narrowed the catalog to {gateway}.",
        choice.id
    );

    std::fs::write(
        data.path().join("prefs.json"),
        r#"{"composer":{"send_key":"mod_enter"}}"#,
    )
    .unwrap();
    let script = json!([
        {"t":0.1,"key":key,"wait_s":60},
        {"t":0.2,"type":"move","key":"effort-chip","wait_s":60},
        {"t":0.3,"type":"key","name":"m","cmd":true,"shift":true},
        {"t":0.4,"focus_key":"model-search","wait_s":60},
        {"t":0.5,"type":"type","text":gateway,"every":0.002},
        {"t":0.7,"key":format!("model-{gateway}"),"wait_s":60},
        {"t":0.8,"type":"mark","name":"before"},
        {"t":0.9,"focus_key":"composer-input","wait_s":60},
        {"t":1.0,"type":"mark","name":"after"}
    ]);
    run_desktop(data.path(), up.1, script).await;
    let saved = snapshot(&mut up.connect().await, &thread.id).await;
    assert_eq!(saved.thread.model.as_ref(), Some(&gateway));
    assert!(saved.runs.is_empty());
    let script = json!([
        {"t":0.1,"key":key,"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"focus_key":"composer-input","wait_s":60},
        {"t":0.9,"type":"type","text":"# Test","every":0.003},
        {"t":1.0,"type":"key","name":"Enter"},
        {"t":1.1,"type":"type","text":"Reply with just Juniper.","every":0.003},
        {"t":1.3,"type":"mark","name":"before"},
        {"t":1.4,"type":"key","name":"Enter","cmd":true},
        {"t":1.5,"type":"move","key":"transcript-items","wait_s":60},
        {"t":1.6,"type":"mark","name":"after"}
    ]);
    let (draft, sent) = run_desktop(data.path(), up.1, script).await;
    let expected = "# Test\nReply with just Juniper.";
    assert!(
        draft
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == expected)
    );
    assert!(
        sent.iter()
            .any(|e| e["key"] == "composer-input" && e["text"].as_str().unwrap_or_default().is_empty())
    );
    let result = watch(&mut client, 1).await.expect("a gateway turn");
    let [(users, answer, outcome)] = result.runs.as_slice() else {
        panic!("one turn")
    };
    assert_eq!(users, &[expected]);
    assert_eq!(*outcome, Some(RunOutcome::Completed));
    assert!(answer.contains("Juniper"), "{answer}");
    let saved = snapshot(&mut up.connect().await, &thread.id).await;
    assert_eq!(saved.thread.model, Some(gateway));
    assert_eq!(saved.runs.len(), 1);
    assert!(saved.queue.is_empty());
    println!(
        "Return inserted a newline. Modified Return sent one Markdown message and the gateway replied Juniper."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/workspace.sh"]
async fn move_a_draft_between_checkouts_and_recall_it_after_sending() {
    use super::e2e_bootstrap::git;
    use super::e2e_delegate::{finished, local_auth};
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    git(repo.path(), &["commit", "-q", "--allow-empty", "-m", "Start"]);
    let (up, mut client, project, model) = gateway_project(data.path(), repo.path()).await;
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Review notes".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert!(thread.workspace.is_none());
    let mut id = thread.id;
    let prompt = "Reply with just Juniper.";
    let mut created = None;
    for choice in ["workspace-new", "workspace-local", "workspace-reuse-0"] {
        let script = json!([
            {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
            {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
            {"t":0.3,"focus_key":"composer-input","wait_s":60},
            {"t":0.4,"type":"type","text":prompt,"every":0.003},
            {"t":0.6,"key":"git-workspace","wait_s":60},
            {"t":0.7,"type":"move","key":choice,"wait_s":60},
            {"t":0.8,"type":"mark","name":"before"},
            {"t":0.9,"key":choice},
            {"t":1.3,"type":"move","key":"git-branch","wait_s":60},
            {"t":1.4,"type":"mark","name":"after"}
        ]);
        let (menu, moved) = run_desktop(data.path(), up.1, script).await;
        assert!(menu.iter().any(|e| e["key"] == choice));
        let mut observer = up.connect().await;
        observer
            .request(Request::SubscribeShell { after: None })
            .await
            .unwrap();
        let StreamItem::Shell(shell) = observer.next_item_within(Duration::from_secs(60)).await else {
            panic!("fresh shell")
        };
        let [next] = shell.threads.as_slice() else {
            panic!("one thread after {choice}")
        };
        assert_ne!(next.id, id);
        assert_eq!(next.model.as_ref(), Some(&model));
        id = next.id.clone();
        assert!(
            moved
                .iter()
                .any(|e| e["key"] == format!("title-of-{id}") && e["inert"] != true)
        );
        assert!(
            moved
                .iter()
                .any(|e| e["key"] == "composer-input" && e["text"] == prompt)
        );
        match choice {
            "workspace-new" => {
                let workspace = next.workspace.as_ref().unwrap();
                assert!(workspace.worktree && std::path::Path::new(&workspace.path).join(".git").is_file());
                created = next.workspace.clone();
            }
            "workspace-local" => assert!(next.workspace.is_none()),
            _ => assert_eq!(next.workspace, created),
        }
        assert!(snapshot(&mut observer, &id).await.runs.is_empty());
        println!("{choice} kept the draft on the replacement thread.");
    }
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":"git-branch","wait_s":60},
        {"t":0.3,"type":"move","key":"branch-0","wait_s":60},
        {"t":0.4,"focus_key":"branch-query"},
        {"t":0.5,"type":"type","text":"review-juniper","every":0.005},
        {"t":0.7,"type":"move","key":"branch-create","wait_s":60},
        {"t":0.8,"type":"mark","name":"before"},
        {"t":0.9,"key":"branch-create"},
        {"t":1.0,"key":"branch-confirm","wait_s":60},
        {"t":1.2,"focus_key":"composer-input","wait_s":60},
        {"t":1.3,"type":"type","text":prompt,"every":0.003},
        {"t":1.5,"type":"key","name":"Enter"},
        {"t":1.6,"type":"move","key":"transcript-items","wait_s":60},
        {"t":1.7,"type":"mark","name":"after"}
    ]);
    let (picker, _) = run_desktop(data.path(), up.1, script).await;
    assert!(
        picker
            .iter()
            .any(|e| e["key"] == "branch-create" && e["label"] == "Create branch review-juniper")
    );
    let answer = finished(up.1, &local_auth(&data.path().join("commander")), &id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert!(answer.said.contains("Juniper"));
    let current = |dir: &std::path::Path| {
        let output = Process::new("git")
            .current_dir(dir)
            .args(["branch", "--show-current"])
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    assert_eq!(current(repo.path()), "main");
    assert_eq!(
        current(std::path::Path::new(&created.unwrap().path)),
        "review-juniper"
    );
    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-items","wait_s":60},
        {"t":0.3,"focus_key":"composer-input","wait_s":60},
        {"t":0.4,"type":"key","name":"Up"},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"type":"key","name":"Down"},
        {"t":0.7,"type":"mark","name":"after"}
    ]);
    let (recalled, cleared) = run_desktop(data.path(), up.1, script).await;
    assert!(
        recalled
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == prompt)
    );
    assert!(
        cleared
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"].as_str().unwrap_or_default().is_empty())
    );
    let saved = snapshot(&mut client, &id).await;
    assert_eq!(saved.runs.len(), 1);
    assert!(saved.queue.is_empty());
    println!(
        "The branch changed only in the reused worktree. Up recalled the sent prompt and Down cleared it without another turn."
    );
}

/// Real URL delivery, including percent decoding. Inspect the title Rune gives the
/// window and verify the linked draft never appeared in the commander's transcript.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode"]
async fn a_prompt_link_changes_the_window_and_leaves_an_unsent_draft() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().canonicalize().unwrap();
    let (up, mut app) = start(&data).await;
    let folder = tempfile::tempdir().unwrap();
    super::e2e_bootstrap::git(folder.path(), &["init", "-q", "-b", "main"]);
    let Reply::Project { project } = command(
        &mut app,
        Command::ProjectAdd {
            path: folder.path().canonicalize().unwrap().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project")
    };
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"type":"mark","name":"before"},
        {"t":0.3,"open_url":format!("ftll://new?project={}&prompt=Discard+this+draft",project.id)},
        {"t":0.4,"key":"prompt-cancel","wait_s":60},
        {"t":0.5,"open_url":format!("ftll://new?project={}&prompt=Check+Juniper%20%26%20Sage%0ASecond+line",project.id)},
        {"t":0.6,"type":"move","key":"prompt-open","wait_s":60},
        {"t":0.7,"type":"key","name":"Enter"},
        {"t":0.8,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.9,"type":"move","key":"send","wait_s":60},
        {"t":1.0,"type":"mark","name":"after"}
    ]);
    let (before, after) = desktop_trees(&data, up.1, script, "1180x760").await.unwrap();
    assert_eq!(before["title"], "FTLL");
    assert_eq!(after["title"], "New thread");
    let draft = after["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "composer-input" && e["exiting"] != true)
        .unwrap();
    assert_eq!(draft["text"], "Check Juniper & Sage\nSecond line");
    app.request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(shell) = app.next_item_within(Duration::from_secs(60)).await else {
        panic!("shell")
    };
    assert_eq!(shell.threads.len(), 1);
    let thread = &shell.threads[0];
    assert_eq!(thread.project, project.id);
    let state = snapshot(&mut app, &thread.id).await;
    assert!(state.items.is_empty() && state.runs.is_empty());
    println!(
        "The prompt URL opened one new thread, decoded the draft and changed the title. No message or run reached the commander."
    );
}

/// The only copy of the answer is in a sibling thread. The agent must follow the
/// reference through ftll_thread, without a filesystem attachment or a model change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e-composer.sh --mentions"]
async fn the_gateway_reads_a_thread_picked_with_a_project_and_model() {
    use ftll_protocol::transcript::{Message, Role};
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("quartz-checkout");
    std::fs::create_dir(&folder).unwrap();
    let (up, mut client, project, model) = gateway_project(data.path(), &folder).await;
    let Reply::Thread { thread: source } = command(
        &mut client,
        Command::ThreadImport {
            project: project.id.clone(),
            model: Some(model.clone()),
            repositories: None,
            messages: vec![
                Message {
                    role: Role::User,
                    text: "What is the release code?".into(),
                },
                Message {
                    role: Role::Assistant,
                    text: "The release code is Heliotrope482.".into(),
                },
            ],
        },
    )
    .await
    else {
        panic!("source thread")
    };
    command(
        &mut client,
        Command::ThreadRename {
            thread: source.id.clone(),
            title: "Sundial release notes".into(),
        },
    )
    .await;
    let thread = new_thread_on(&mut client, &project, &model).await;
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"focus_key":"composer-input","wait_s":60},
        {"t":0.3,"type":"type","text":"Read @sundial","every":0.005},
        {"t":0.4,"type":"move","key":format!("mention-thread-{}", source.id),"wait_s":60},
        {"t":0.5,"type":"key","name":"Tab"},
        {"t":0.6,"type":"type","text":"for @quartz","every":0.005},
        {"t":0.7,"type":"move","key":format!("mention-project-{}",project.path),"wait_s":60},
        {"t":0.8,"type":"key","name":"Tab"},
        {"t":0.9,"type":"type","text":"with @e2e:gate","every":0.005},
        {"t":1.0,"type":"move","key":format!("mention-model-{model}"),"wait_s":60},
        {"t":1.1,"type":"key","name":"Tab"},
        {"t":1.2,"type":"type","text":"and reply with the release code and the exact model: reference above. Use ftll_thread read. Do not open any files.","every":0.002},
        {"t":1.6,"type":"mark","name":"before"},
        {"t":1.7,"type":"key","name":"Enter"},
        {"t":1.8,"type":"move","key":"transcript-items","wait_s":60},
        {"t":1.9,"type":"mark","name":"after"}
    ]);
    let (draft, _) = run_desktop(data.path(), up.1, script).await;
    let input = draft.iter().find(|e| e["key"] == "composer-input").unwrap()["text"]
        .as_str()
        .unwrap();
    assert!(input.contains(&format!("ftll://thread/{}", source.id)), "{input}");
    assert!(input.contains(&project.path), "{input}");
    assert!(input.contains(&format!("model:{model}")), "{input}");
    let result = watch(&mut client, 1).await.expect("a gateway turn");
    result.print("Composer references");
    let [(users, answer, outcome)] = result.runs.as_slice() else {
        panic!("one turn")
    };
    assert_eq!(users, &[input]);
    assert_eq!(outcome, &Some(RunOutcome::Completed));
    assert!(answer.contains("Heliotrope482"), "{answer}");
    assert!(answer.contains(&model), "{answer}");
    let saved = snapshot(&mut up.connect().await, &thread.id).await;
    assert!(
        saved.items.iter().any(|i| matches!(&i.body,
            TurnItemBody::Tool { name, input, output: Some(output), .. }
            if name.ends_with("ftll_thread") && input["action"] == "read"
                && input["thread"] == source.id.0 && output.contains("Heliotrope482")
        )),
        "the gateway must read the picked thread"
    );
    assert_eq!(saved.thread.model.as_ref(), Some(&model));
    assert!(
        saved.items.iter().any(
            |i| matches!(&i.body, TurnItemBody::UserMessage { attachments, .. } if attachments.is_empty())
        )
    );
}
