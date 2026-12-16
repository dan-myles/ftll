//! Approvals and questions end to end, against a real `opencode serve` on a free OpenCode model.
//!
//! In approval-required mode: an approved write lands, a declined one doesn't and the run still
//! ends, "always allow" lets the next write through without asking, and in full access nothing
//! asks. Then the question tool: the agent asks, FTLL answers, the agent hears it.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `scripts/e2e-approvals.sh`, or
//! `cargo test -p ftll-cli --test it e2e_approvals:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::{
    Answers, ApprovalDecision, Command, Event, ItemStatus, Reply, Request, RunOutcome, RuntimeMode,
    StreamItem, Thread, TurnItemBody,
};
use ftll_testkit::Client;

/// The free model every run uses unless `FTLL_E2E_MODEL` names another, such as when its free
/// quota is spent.
fn model() -> String {
    std::env::var("FTLL_E2E_MODEL").unwrap_or_else(|_| "opencode/big-pickle".into())
}
const RUN_LIMIT: Duration = Duration::from_secs(240);

struct Satellite {
    child: Child,
    port: u16,
}

impl Satellite {
    fn start(data: &Path) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Process::new(env!("CARGO_BIN_EXE_ftll"))
            .args([
                "satellite",
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("RUST_LOG", "warn")
            .stdin(Stdio::null())
            .spawn()
            .expect("the satellite starts");
        Self { child, port }
    }

    async fn connect(&self) -> Client {
        let deadline = Instant::now() + Duration::from_secs(30);
        while tokio::net::TcpStream::connect(("127.0.0.1", self.port))
            .await
            .is_err()
        {
            assert!(Instant::now() < deadline, "the satellite never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Client::connect(([127, 0, 0, 1], self.port).into()).await
    }

    fn stop(mut self) {
        let pid = self.child.id().to_string();
        Process::new("kill").args(["-TERM", &pid]).status().unwrap();
        self.child.wait().unwrap();
    }
}

/// A failed assertion mustn't leave the satellite (and its `opencode serve`) running behind the test.
impl Drop for Satellite {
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
                println!("  retrying: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

async fn open_thread(client: &mut Client, folder: &Path) -> Thread {
    let Reply::Project { project } = command(
        client,
        Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project.add returns a project")
    };
    let Reply::Thread { thread } = command(
        client,
        Command::ThreadCreate {
            project: project.id,
            title: None,
            model: Some(model()),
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
    println!(
        "thread {} in {} ({:?})",
        thread.id,
        folder.display(),
        thread.runtime_mode
    );
    thread
}

/// What happened in one run.
#[derive(Debug, Default)]
struct Run {
    approvals: Vec<String>,
    questions: usize,
    /// The tools the agent called, by name.
    tools: Vec<String>,
    reply: String,
    outcome: Option<RunOutcome>,
}

/// OpenCode's free models answer with this once the day's free usage is spent (a 429). Nothing
/// FTLL does can change that, so the test reports itself skipped rather than failed.
struct Spent;

fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// A run's result, or a skip (the satellite stops on drop) when the free tier is spent.
macro_rules! or_skip {
    ($run:expr) => {
        match $run {
            Ok(done) => done,
            Err(Spent) => {
                println!("skipped: free tier limit");
                return;
            }
        }
    };
}

/// Sends `text` and answers every approval with `decision` and every question with `answer`,
/// until the run ends.
async fn run(
    client: &mut Client,
    thread: &Thread,
    text: &str,
    decision: ApprovalDecision,
    answer: impl Fn(&TurnItemBody) -> Option<Answers>,
) -> Result<Run, Spent> {
    command(
        client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    )
    .await;
    println!("> {text}");
    let started = Instant::now();
    let mut seen = Run::default();
    while seen.outcome.is_none() {
        // A model can think for longer than a client's default wait between two events; the run as
        // a whole gets RUN_LIMIT.
        let left = RUN_LIMIT.saturating_sub(started.elapsed());
        let item = client.next_item_within(left).await;
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemUpserted { item } if item.status == ItemStatus::Running => match &item.body {
                TurnItemBody::ApprovalRequest {
                    approval,
                    action,
                    resources,
                    always,
                    diff,
                    ..
                } => {
                    println!(
                        "  approval {approval}: {action} {resources:?} (always: {always:?}, diff: {} lines) -> {decision:?}",
                        diff.as_deref().map_or(0, |d| d.lines().count())
                    );
                    seen.approvals.push(format!("{action} {}", resources.join(" ")));
                    let reply = command(
                        client,
                        Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval: approval.clone(),
                            decision,
                        },
                    )
                    .await;
                    assert_eq!(reply, Reply::Accepted);
                    let again = client
                        .command(Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval: approval.clone(),
                            decision,
                        })
                        .await;
                    println!("    answering again: {again:?}");
                    assert_eq!(again, Ok(Reply::Accepted), "answering twice is idempotent");
                }
                TurnItemBody::UserInputRequest {
                    request, questions, ..
                } => {
                    seen.questions += 1;
                    let answers = answer(&item.body);
                    let asked: Vec<_> = questions.iter().map(|q| q.question.as_str()).collect();
                    println!("  question {request}: {asked:?} -> {answers:?}");
                    let reply = command(
                        client,
                        Command::QuestionRespond {
                            thread: thread.id.clone(),
                            request: request.clone(),
                            answers,
                            files: Default::default(),
                        },
                    )
                    .await;
                    assert_eq!(reply, Reply::Accepted);
                }
                _ => {}
            },
            Event::ItemUpserted { item } => match item.body {
                TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                } => seen.reply = text,
                TurnItemBody::Tool { name, .. } if !seen.tools.contains(&name) => seen.tools.push(name),
                _ => {}
            },
            Event::ThreadStatusChanged { status, .. } => println!("  thread status -> {status:?}"),
            Event::RunFinished { outcome, .. } => seen.outcome = Some(outcome),
            _ => {}
        }
    }
    println!(
        "  run ended {:?} after {}s; reply: {:?}",
        seen.outcome.as_ref().unwrap(),
        started.elapsed().as_secs(),
        seen.reply.chars().take(160).collect::<String>()
    );
    if seen.outcome.as_ref().is_some_and(free_tier_spent) {
        return Err(Spent);
    }
    Ok(seen)
}

fn write(name: &str, content: &str) -> String {
    format!(
        "Use the write tool to create a file named {name} containing exactly the word {content}. Do nothing else."
    )
}

const QUESTION: &str = "Before anything else, use the question tool to ask me which color I prefer, with the \
options red, green and blue. Then reply with exactly the color I picked and nothing else.";
const QUESTION_AGAIN: &str = "Call the tool named `question` now, with one question: \"Which color do you \
prefer?\" and the options red, green and blue. Do not answer for me. After I answer, reply with exactly the \
color I picked.";

fn no_questions(_: &TurnItemBody) -> Option<Answers> {
    None
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn approvals_and_questions_against_opencode() {
    let data = tempfile::tempdir().unwrap();
    let satellite = Satellite::start(data.path());
    let mut client = satellite.connect().await;

    println!("\n1. approval-required: approve once");
    let folder = tempfile::tempdir().unwrap();
    let thread = open_thread(&mut client, folder.path()).await;
    assert_eq!(thread.runtime_mode, RuntimeMode::ApprovalRequired);
    let approved = or_skip!(
        run(
            &mut client,
            &thread,
            &write("one.txt", "one"),
            ApprovalDecision::Once,
            no_questions,
        )
        .await
    );
    assert!(!approved.approvals.is_empty(), "the write asked first");
    let one = std::fs::read_to_string(folder.path().join("one.txt"));
    println!("  one.txt: {one:?}");
    assert!(one.is_ok_and(|text| text.contains("one")));

    println!("\n2. decline");
    let declined = or_skip!(
        run(
            &mut client,
            &thread,
            &write("two.txt", "two"),
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    assert!(!declined.approvals.is_empty());
    println!("  two.txt exists: {}", folder.path().join("two.txt").exists());
    assert!(
        !folder.path().join("two.txt").exists(),
        "a declined write never lands"
    );
    assert_eq!(
        declined.outcome,
        Some(RunOutcome::Completed),
        "the agent went on without it"
    );

    println!(
        "\n3. always allow, then a second write in the thread asks nothing, and a new thread still asks"
    );
    let always = or_skip!(
        run(
            &mut client,
            &thread,
            &write("three.txt", "three"),
            ApprovalDecision::Always,
            no_questions,
        )
        .await
    );
    assert!(!always.approvals.is_empty());
    assert!(folder.path().join("three.txt").exists());
    let after = or_skip!(
        run(
            &mut client,
            &thread,
            &write("four.txt", "four"),
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    println!(
        "  approvals asked: {:?}; four.txt exists: {}",
        after.approvals,
        folder.path().join("four.txt").exists()
    );
    assert!(
        after.approvals.is_empty(),
        "the thread's grant answered for the user"
    );
    assert!(folder.path().join("four.txt").exists());
    let sibling = open_thread(&mut client, folder.path()).await;
    let elsewhere = or_skip!(
        run(
            &mut client,
            &sibling,
            &write("four-b.txt", "four"),
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    println!(
        "  a new thread in the same project asked: {:?}; four-b.txt exists: {}",
        elsewhere.approvals,
        folder.path().join("four-b.txt").exists()
    );
    assert!(
        !elsewhere.approvals.is_empty(),
        "always allow stays in its thread, not the repository"
    );
    assert!(!folder.path().join("four-b.txt").exists());

    println!("\n4. a fresh project with no saved grants asks, then full access mid-thread doesn't");
    let fresh = tempfile::tempdir().unwrap();
    let thread = open_thread(&mut client, fresh.path()).await;
    let control = or_skip!(
        run(
            &mut client,
            &thread,
            &write("control.txt", "control"),
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    assert!(
        !control.approvals.is_empty(),
        "this project has no grant, so approval-required asks"
    );
    let set = Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode: RuntimeMode::FullAccess,
    };
    assert_eq!(command(&mut client, set).await, Reply::Accepted);
    let mut free = or_skip!(
        run(
            &mut client,
            &thread,
            &write("five.txt", "five"),
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    // A model that saw its last write declined may not try again: tell it once what changed.
    if !fresh.path().join("five.txt").exists() {
        println!(
            "  no five.txt (reply: {:?}); telling the model the access changed",
            free.reply
        );
        free = or_skip!(
            run(
                &mut client,
                &thread,
                &format!(
                    "You have full access now: nothing needs approval. {}",
                    write("five.txt", "five")
                ),
                ApprovalDecision::Reject,
                no_questions,
            )
            .await
        );
    }
    println!(
        "  approvals asked: {:?}; five.txt exists: {}",
        free.approvals,
        fresh.path().join("five.txt").exists()
    );
    assert!(free.approvals.is_empty(), "full access never asks");
    if !fresh.path().join("five.txt").exists() {
        // Nothing was asked and nothing refused it: the model didn't try.
        println!(
            "  skipped the file check: the model never wrote it ({:?})",
            free.reply
        );
    }
    let shell = or_skip!(
        run(
            &mut client,
            &thread,
            "Use the shell tool to run exactly this command and nothing else: touch six.txt",
            ApprovalDecision::Reject,
            no_questions,
        )
        .await
    );
    println!(
        "  approvals asked: {:?}; six.txt exists: {}",
        shell.approvals,
        fresh.path().join("six.txt").exists()
    );
    assert!(
        shell.approvals.is_empty(),
        "full access runs commands without asking"
    );
    assert!(fresh.path().join("six.txt").exists());

    println!("\n5. the question tool");
    let pick_green = |body: &TurnItemBody| {
        let TurnItemBody::UserInputRequest { questions, .. } = body else {
            return None;
        };
        let first = questions.first()?;
        let green = first
            .options
            .iter()
            .find(|o| o.label.eq_ignore_ascii_case("green"))?;
        Some(Answers::from([(first.key.clone(), vec![green.value.clone()])]))
    };
    let mut asked = or_skip!(run(&mut client, &thread, QUESTION, ApprovalDecision::Once, pick_green).await);
    if asked.questions == 0 && !asked.tools.iter().any(|t| t == "question") {
        // The model answered without the tool: say it again, plainer, once.
        asked = or_skip!(
            run(
                &mut client,
                &thread,
                QUESTION_AGAIN,
                ApprovalDecision::Once,
                pick_green,
            )
            .await
        );
    }
    if asked.questions == 0 && !asked.tools.iter().any(|t| t == "question") {
        println!(
            "  skipped: the model never called the question tool (tools: {:?})",
            asked.tools
        );
    } else {
        // The tool ran, so its question must have reached the client.
        assert_eq!(
            asked.questions, 1,
            "the question tool's question reached the client"
        );
        assert!(
            asked.reply.to_lowercase().contains("green"),
            "the agent heard the answer"
        );
    }

    println!("\n6. a subagent's request, answered on the parent thread");
    let nested = tempfile::tempdir().unwrap();
    let thread = open_thread(&mut client, nested.path()).await;
    let target = nested.path().join("sub.txt");
    let asked_by = or_skip!(subagent_write(&mut client, &thread, &target).await);
    println!(
        "  approved {asked_by:?}; sub.txt: {:?}",
        std::fs::read_to_string(&target)
    );
    assert_eq!(
        asked_by.as_deref(),
        Some("general"),
        "the card names the subagent"
    );
    assert!(target.exists(), "the answer reached the subagent's session");
    satellite.stop();
}

/// Has a `general` subagent write `target`, approving its request on `thread`, and returns the
/// subagent name the request showed. Subagents run in the background, so this waits for the
/// file rather than the thread's run.
async fn subagent_write(
    client: &mut Client,
    thread: &Thread,
    target: &Path,
) -> Result<Option<String>, Spent> {
    let name = target.file_name().unwrap().to_str().unwrap();
    let text = format!(
        "Use the subagent tool with the general agent and ask it to create a file named {name} containing \
         the word sub using its write tool. Do not create the file yourself."
    );
    command(
        client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: text.clone(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    )
    .await;
    println!("> {text}");
    let started = Instant::now();
    let mut asked_by = None;
    while !(asked_by.is_some() && target.exists()) {
        assert!(
            started.elapsed() < RUN_LIMIT,
            "the subagent's write lands in time"
        );
        let Ok(item) = tokio::time::timeout(Duration::from_secs(2), client.next_item()).await else {
            continue;
        };
        let StreamItem::Event(record) = item else { continue };
        match record.event {
            Event::ItemUpserted { item } if item.status == ItemStatus::Running => {
                if let TurnItemBody::ApprovalRequest {
                    approval,
                    action,
                    resources,
                    subagent,
                    ..
                } = &item.body
                {
                    println!("  approval {approval} from {subagent:?}: {action} {resources:?} -> Once");
                    let reply = command(
                        client,
                        Command::ApprovalRespond {
                            thread: thread.id.clone(),
                            approval: approval.clone(),
                            decision: ApprovalDecision::Once,
                        },
                    )
                    .await;
                    assert_eq!(reply, Reply::Accepted);
                    asked_by = asked_by.or(subagent.clone());
                }
            }
            Event::ThreadStatusChanged { status, .. } => println!("  thread status -> {status:?}"),
            Event::RunFinished { outcome, .. } => {
                println!("  the thread's run ended {outcome:?}");
                if free_tier_spent(&outcome) {
                    return Err(Spent);
                }
                // The subagent may still be writing after a completed run, but not after a failed one.
                assert!(
                    !matches!(outcome, RunOutcome::Failed { .. }) || target.exists(),
                    "the run failed before the subagent's write landed: {outcome:?}"
                );
            }
            _ => {}
        }
    }
    Ok(asked_by)
}

/// The commander asks in the Inbox, then the satellite asks before writing.
/// Stop while the approval is pending, so the test never races a fast reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway"]
async fn answer_in_the_inbox_then_stop_at_a_write_approval() {
    use super::e2e_composer::{gateway_project, run_desktop, snapshot};
    use ftll_protocol::{RunStatus, ThreadStatus};
    use serde_json::json;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client, project, model) = gateway_project(data.path(), folder.path()).await;
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Pick a label".into()),
            model: Some(model),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("a thread")
    };
    let id = thread.id;
    assert_eq!(thread.runtime_mode, RuntimeMode::ApprovalRequired);
    client.request(Request::SubscribeQueue).await.unwrap();
    client
        .request(Request::SubscribeThread {
            thread: id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let prompt = "Use ftll_ask_user (not the question tool) to ask exactly \"Which label?\" \
                  with options Red and Blue. Include a decision_card with context, why_human, a source link and consequences for both labels. Then use the write tool to create label.txt \
                  containing the user's answer. Do not use any other tools.";
    client
        .command(Command::MessageSend {
            thread: id.clone(),
            text: prompt.into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();

    let deadline = Instant::now() + RUN_LIMIT;
    let mut answered = false;
    let mut stopped = false;
    let mut cleared = false;
    let mut saw_reply = false;
    loop {
        match client
            .next_item_within(deadline.saturating_duration_since(Instant::now()))
            .await
        {
            StreamItem::Queue(queue) if answered => {
                // The next approval can replace the question without an empty Inbox frame.
                cleared |= !queue
                    .entries
                    .iter()
                    .any(|e| e.thread.as_ref() == Some(&id) && e.key.starts_with("ask:"));
            }
            StreamItem::Queue(queue) => {
                let Some(entry) = queue
                    .entries
                    .iter()
                    .find(|e| e.thread.as_ref() == Some(&id) && e.key.starts_with("ask:"))
                else {
                    continue;
                };
                assert_eq!(entry.title, "Which label?");
                assert_eq!(entry.options, ["Red", "Blue"]);
                let key = &entry.key;
                let script = json!([
                    {"t":0.1,"key":"rail-inbox","wait_s":60},
                    {"t":0.2,"key":format!("queue-{key}"),"wait_s":60},
                    {"t":0.3,"focus_key":format!("typed-{key}-0"),"wait_s":60},
                    {"t":0.4,"type":"type","text":"Saffron","every":0.005},
                    {"t":0.6,"type":"mark","name":"before"},
                    {"t":0.7,"key":format!("submit-{key}"),"wait_s":60},
                    {"t":0.9,"type":"mark","name":"after"}
                ]);
                let (draft, _) = run_desktop(data.path(), up.1, script).await;
                assert!(
                    draft
                        .iter()
                        .any(|e| e["key"] == format!("typed-{key}-0") && e["text"] == "Saffron")
                );
                answered = true;
                println!("Answered Which label? in the desktop Inbox with Saffron.");
            }
            StreamItem::Event(record) => match record.event {
                Event::ItemUpserted { item } => match item.body {
                    TurnItemBody::Tool {
                        name,
                        output: Some(text),
                        ..
                    } if name.ends_with("ask_user") && item.status == ItemStatus::Completed => {
                        assert!(text.contains("Saffron"), "{text}");
                        saw_reply = true;
                    }
                    TurnItemBody::ApprovalRequest {
                        approval,
                        resources,
                        diff,
                        ..
                    } if item.status == ItemStatus::Running && !stopped => {
                        assert!(answered);
                        assert!(
                            resources.iter().any(|s| s.ends_with("label.txt")),
                            "{resources:?}"
                        );
                        assert!(diff.as_deref().is_some_and(|d| d.contains("Saffron")), "{diff:?}");
                        let script = json!([
                            {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
                            {"t":0.2,"type":"move","key":format!("approve-{approval}"),"wait_s":60},
                            {"t":0.3,"type":"mark","name":"before"},
                            {"t":0.4,"key":"stop","wait_s":60},
                            {"t":0.5,"type":"move","key":format!("outcome-{approval}"),"wait_s":60},
                            {"t":0.6,"type":"mark","name":"after"}
                        ]);
                        let (before, after) =
                            super::e2e_composer::desktop_trees(data.path(), up.1, script, "1180x760")
                                .await
                                .unwrap();
                        assert_eq!(before["title"], "(1) Pick a label, waits for approval");
                        assert_eq!(after["title"], "Pick a label");
                        let pending = before["elements"].as_array().unwrap();
                        let done = after["elements"].as_array().unwrap();
                        assert!(pending.iter().any(|e| e["key"] == format!("thread-{id}")
                            && e["label"] == "Pick a label, needs approval"));
                        assert!(
                            !done
                                .iter()
                                .any(|e| e["key"] == format!("approve-{approval}") && e["inert"] != true)
                        );
                        stopped = true;
                    }
                    _ => {}
                },
                Event::RunFinished { outcome, .. } => {
                    assert!(matches!(outcome, RunOutcome::Interrupted { .. }), "{outcome:?}");
                    break;
                }
                _ => {}
            },
            _ => {}
        }
    }
    assert!(answered && cleared && saw_reply && stopped);
    let state = snapshot(&mut client, &id).await;
    assert_eq!(state.thread.status, ThreadStatus::Interrupted);
    assert_eq!(state.runs.last().unwrap().status, RunStatus::Interrupted);
    assert!(!folder.path().join("label.txt").exists());
    println!("The tool returned Saffron. Stop interrupted the pending write and left no file.");
}
