//! A live run of the canvas against a running Construct (`docs/GENERATIVE-CANVAS.md` §7.2): opens
//! the Construct's conversation, asks it a question, and times each canvas line from the delta
//! that finished it in Iris's streamed reply to its patch arriving at this client. Writes the
//! reply, the canvas as language and the timings to OUT.
//!
//! ```sh
//! FTLL_DATA_DIR=… cargo run -p ftll-canvas --no-default-features --example live -- \
//!     127.0.0.1:PORT OUT "the question"
//! ```
//!
//! Run it against a throwaway `ftll up` only (`scripts/canvas-live.sh` starts one).

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_canvas::lang::Stream;
use ftll_client::{Client, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::canvas::{Document, Down, Origin};
use ftll_protocol::{Command, Event, StreamItem, ThreadId, TurnItemId};

fn kind(item: &StreamItem) -> String {
    format!("{item:?}").chars().take(60).collect()
}

const LIMIT: Duration = Duration::from_secs(600);

fn main() {
    let mut args = std::env::args().skip(1);
    let addr = args
        .next()
        .expect("ADDR")
        .parse()
        .expect("an address such as 127.0.0.1:7531");
    let out = std::path::PathBuf::from(args.next().expect("OUT"));
    let question = args.next().expect("the question");
    std::fs::create_dir_all(&out).expect("OUT");

    let (tx, rx) = mpsc::channel::<(Instant, Update)>();
    let config = ClientConfig {
        addr,
        launch: None,
        name: "canvas-live".into(),
        handshake_timeout: Duration::from_secs(10),
        auth: ftll_client::local::local_auth(),
        remote: None,
    };
    let client = Client::start(config, move |update| {
        let _ = tx.send((Instant::now(), update));
    })
    .expect("a client");
    let start = Instant::now();
    // The queue as the commander last sent it: a press on a wired option answers its entry.
    let queue: std::cell::RefCell<Vec<ftll_protocol::queue::Entry>> = Default::default();
    let next = |what: &str| -> (Instant, Update) {
        let (at, update) = rx
            .recv_timeout(LIMIT.saturating_sub(start.elapsed()))
            .unwrap_or_else(|_| panic!("no update while waiting for {what}"));
        if let Update::Stream {
            item: StreamItem::Queue(q),
            ..
        } = &update
        {
            queue.borrow_mut().clone_from(&q.entries);
        }
        (at, update)
    };

    // The canvas as this client folds it, from the snapshot on.
    let mut doc = Document::default();
    let fold = |doc: &mut Document, down: Down| match down {
        Down::Snapshot { document, .. } => *doc = *document,
        Down::Patch { patch, .. } => {
            if doc.apply(&patch).is_err() {
                eprintln!("a patch didn't follow; the run's document may be partial");
            }
        }
    };
    // The Construct's conversation: open it, and wait for its thread on the hub stream.
    let mut opened = false;
    let thread: ThreadId = loop {
        let (_, update) = next("the Construct's thread");
        match update {
            Update::Connected { .. } if !opened => {
                client.send(Command::Chief(ftll_protocol::chief::Command::Open));
                opened = true;
            }
            Update::Stream {
                item: StreamItem::Hub(hubs),
                ..
            } => {
                eprintln!("the Construct: {:?}", hubs.chief.as_ref().map(|c| c.state));
                if let Some(thread) = hubs.chief.and_then(|c| c.thread) {
                    break thread;
                }
            }
            Update::Failed { error, .. } => eprintln!("refused: {}", error.message),
            Update::Replied { reply, .. } => eprintln!("replied: {reply:?}"),
            Update::Disconnected { reason } => eprintln!("disconnected: {reason}"),
            Update::Stream {
                item: StreamItem::Canvas(down),
                ..
            } => fold(&mut doc, *down),
            _ => {}
        }
    };
    eprintln!("the Construct's thread: {thread}");
    client.watch(thread.clone());

    // Wait for the thread's snapshot before asking, so only the new reply's items are timed.
    loop {
        let (_, update) = next("the thread");
        if let Update::Stream {
            item: StreamItem::Canvas(down),
            ..
        } = &update
        {
            fold(&mut doc, (**down).clone());
            continue;
        }
        match &update {
            Update::Stream {
                item: StreamItem::Thread(snapshot),
                ..
            } => eprintln!(
                "the thread runs {:?} (variant {:?})",
                snapshot.thread.model, snapshot.thread.variant
            ),
            Update::Stream { topic, item } => eprintln!("stream {topic:?}: {}", kind(item)),
            other => eprintln!("{}", format!("{other:?}").chars().take(160).collect::<String>()),
        }
        if matches!(
            update,
            Update::Stream {
                topic: Topic::Thread(_),
                item: StreamItem::Thread(_)
            }
        ) {
            break;
        }
    }
    // A throwaway Construct: nothing waits on an approval card nobody is there to answer.
    client.send(Command::ThreadRuntimeModeSet {
        thread: thread.clone(),
        mode: ftll_protocol::RuntimeMode::FullAccess,
    });
    // The model to ask: the gateway as an OpenAI-compatible endpoint account, the way a person
    // brings their own key, and the Construct's thread on its model. Without it the thread runs
    // on OpenCode's free fallback model.
    if let (Ok(url), Ok(key), Ok(model)) = (
        std::env::var("FTLL_LIVE_ENDPOINT"),
        std::env::var("FTLL_LIVE_KEY"),
        std::env::var("FTLL_LIVE_MODEL"),
    ) {
        use ftll_protocol::credential::{self, Applied, Endpoint, EndpointModel, Scope, Secret};
        client.send(Command::Account(credential::Command::AddEndpoint {
            endpoint: Endpoint {
                id: "gateway".into(),
                name: "Gateway".into(),
                base_url: url,
                models: vec![EndpointModel {
                    id: model.clone(),
                    name: String::new(),
                }],
            },
            key: Secret::new(key),
            scope: Scope::All,
        }));
        // Until every machine's OpenCode has the account.
        loop {
            let (_, update) = next("the endpoint account");
            let accounts = match update {
                Update::Replied {
                    reply: ftll_protocol::Reply::Account(credential::Reply::Account { account }),
                    ..
                } => vec![*account],
                Update::Replied {
                    reply: ftll_protocol::Reply::Account(credential::Reply::Accounts { accounts }),
                    ..
                } => accounts,
                Update::Failed { error, .. } => panic!("the endpoint was refused: {}", error.message),
                Update::Stream {
                    item: StreamItem::Canvas(down),
                    ..
                } => {
                    fold(&mut doc, *down);
                    continue;
                }
                _ => continue,
            };
            let Some(account) = accounts.iter().find(|a| a.integration == "gateway") else {
                continue;
            };
            if let Some(failed) = account.machines.iter().find_map(|m| match &m.applied {
                Applied::Failed { reason } => Some(reason.clone()),
                _ => None,
            }) {
                panic!("a machine couldn't take the endpoint: {failed}");
            }
            if !account.machines.is_empty() && account.machines.iter().all(|m| m.applied == Applied::Applied)
            {
                break;
            }
            // Pushed but not applied yet: ask again shortly (a live run, not a test).
            std::thread::sleep(Duration::from_millis(250));
            client.send(Command::Account(credential::Command::List));
        }
        eprintln!("the gateway endpoint is on every machine");
        client.send(Command::ThreadConfigure {
            thread: thread.clone(),
            model: Some(format!("gateway/{model}")),
            variant: None,
        });
    }
    // A fleet with something real in flight: the repo at FTLL_LIVE_SEED as a project, and the
    // thread that made its fix, imported with its history, so Iris has a change to find and bind.
    let mut fix_thread: Option<ThreadId> = None;
    if let Ok(repo) = std::env::var("FTLL_LIVE_SEED") {
        use ftll_protocol::transcript::{Message, Role};
        let reply = |what: &str, doc: &mut Document| loop {
            match next(what).1 {
                Update::Replied { reply, .. } if !matches!(reply, ftll_protocol::Reply::Accepted) => {
                    return reply;
                }
                Update::Failed { error, .. } => panic!("{what} was refused: {}", error.message),
                Update::Stream {
                    item: StreamItem::Canvas(down),
                    ..
                } => fold(doc, *down),
                _ => {}
            }
        };
        client.send(Command::ProjectAdd { path: repo });
        let ftll_protocol::Reply::Project { project } = reply("the project", &mut doc) else {
            panic!("project.add answers with the project");
        };
        let say = |role, text: &str| Message {
            role,
            text: text.into(),
        };
        client.send(Command::ThreadImport {
            project: project.id.clone(),
            model: None,
            messages: vec![
                say(
                    Role::User,
                    "Customers on iOS are charged twice when they tap Pay twice quickly. Fix it on \
                     a branch and tell me how sure you are.",
                ),
                say(
                    Role::Assistant,
                    "Fixed on branch fix/checkout-double-charge (one commit, 2 files): the Pay \
                     button now disables itself until the payment call returns, and the payment \
                     request carries an idempotency key, so a second tap can't charge again. \
                     CheckoutTests.testPayTwice passes 8 of 10 runs on the simulator; the 2 \
                     failures are a timing race in the test's mock, not the app. Sam is reviewing \
                     and said the review will be done tomorrow by 9:00. The next App Store release \
                     goes out tomorrow at 10:00. Support logged 14 double charges this week.",
                ),
            ],
            repositories: None,
        });
        let ftll_protocol::Reply::Thread { thread: fix } = reply("the imported thread", &mut doc) else {
            panic!("thread.import answers with the thread");
        };
        // Its title, as the agent's would read after a first run.
        client.send(Command::ThreadRename {
            thread: fix.id.clone(),
            title: "Fix iOS checkout double charge".into(),
        });
        eprintln!("seeded {} with thread {}", project.id, fix.id);
        // FTLL_LIVE_RUN: the fix thread at work while Iris is asked, a real run on the gateway's
        // model that reruns the flaky test, so there is a run, a thread state and a load to bind.
        if std::env::var_os("FTLL_LIVE_RUN").is_some()
            && let Ok(model) = std::env::var("FTLL_LIVE_MODEL")
        {
            client.watch(fix.id.clone());
            client.send(Command::ThreadRuntimeModeSet {
                thread: fix.id.clone(),
                mode: ftll_protocol::RuntimeMode::FullAccess,
            });
            client.send(Command::ThreadConfigure {
                thread: fix.id.clone(),
                model: Some(format!("gateway/{model}")),
                variant: None,
            });
            client.send(Command::MessageSend {
                thread: fix.id.clone(),
                text: "Rerun the flaky test: run `sh flaky.sh` in the repo (about 90 s) and tell me how \
                       many of the 30 runs pass."
                    .into(),
                attachments: Vec::new(),
                delivery: ftll_protocol::composer::Delivery::Queue,
            });
            loop {
                if let Update::Stream {
                    item: StreamItem::Event(record),
                    ..
                } = next("the fix thread's run").1
                    && matches!(&record.event, Event::RunStarted { run } if run.thread == fix.id)
                {
                    break;
                }
            }
            eprintln!("the fix thread is running");
        }
        fix_thread = Some(fix.id.clone());
    }
    let asked = Instant::now();
    client.send(Command::MessageSend {
        thread: thread.clone(),
        text: question,
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    });

    let mut streams: BTreeMap<TurnItemId, (Stream, String)> = BTreeMap::new();
    let mut finished: BTreeMap<(TurnItemId, u32), Instant> = BTreeMap::new();
    let mut painted: BTreeMap<(TurnItemId, u32), Instant> = BTreeMap::new();
    let mut first_text: Option<Instant> = None;
    // When the run starts: the canvas shows Iris working from here (its working layer).
    let mut working: Option<Instant> = None;
    let mut refused = 0usize;
    let mut tool_patches = 0usize;
    loop {
        let (at, update) = next("the reply");
        match update {
            Update::Stream {
                item: StreamItem::Event(record),
                ..
            } => match record.event {
                ref e
                    if std::env::var_os("FTLL_LIVE_TRACE").is_some()
                        && !matches!(e, Event::ItemTextAppended { .. }) =>
                {
                    eprintln!(
                        "{:>7.1}s {}",
                        at.duration_since(asked).as_secs_f64(),
                        format!("{e:?}").chars().take(900).collect::<String>()
                    );
                    if matches!(e, Event::RunFinished { thread: t, .. } if *t == thread) {
                        break;
                    }
                }
                Event::RunStarted { ref run } if run.thread == thread => {
                    working.get_or_insert(at);
                }
                Event::ItemTextAppended {
                    thread: t,
                    item,
                    text,
                } if t == thread => {
                    first_text.get_or_insert(at);
                    let (stream, all) = streams.entry(item.clone()).or_default();
                    all.push_str(&text);
                    for line in stream.push(&text) {
                        finished.insert((item.clone(), line.n), at);
                    }
                }
                Event::RunFinished { thread: t, .. } if t == thread => break,
                _ => {}
            },
            Update::Failed { error, .. } => eprintln!("refused: {}", error.message),
            Update::Replied { reply, .. } => eprintln!(
                "{}",
                format!("replied: {reply:?}")
                    .chars()
                    .take(160)
                    .collect::<String>()
            ),
            Update::Stream {
                item: StreamItem::Canvas(down),
                ..
            } => {
                if let Down::Patch { patch, .. } = &*down {
                    match &patch.origin {
                        Origin::Line { item, line } => {
                            painted.entry((item.clone(), *line)).or_insert(at);
                            if patch
                                .ops
                                .iter()
                                .any(|op| matches!(op, ftll_protocol::canvas::Op::Note { .. }))
                            {
                                refused += 1;
                            }
                        }
                        Origin::Tool => tool_patches += 1,
                        _ => {}
                    }
                }
                fold(&mut doc, *down);
            }
            _ => {}
        }
    }
    // Patches for the last lines can arrive just after the run ends.
    while let Ok((at, update)) = rx.recv_timeout(Duration::from_secs(3)) {
        if let Update::Stream {
            item: StreamItem::Canvas(down),
            ..
        } = update
            && let Down::Patch { patch, .. } = *down
        {
            if let Origin::Line { item, line } = &patch.origin {
                painted.entry((item.clone(), *line)).or_insert(at);
            }
            if doc.apply(&patch).is_err() {
                eprintln!("a patch didn't follow; the run's document may be partial");
            }
        }
    }

    let mut gaps: Vec<f64> = finished
        .iter()
        .filter_map(|(key, done)| {
            painted
                .get(key)
                .map(|p| p.duration_since(*done).as_secs_f64() * 1e3)
        })
        .collect();
    gaps.sort_by(f64::total_cmp);
    let pct = |p: f64| {
        gaps.get(((gaps.len().max(1) - 1) as f64 * p).round() as usize)
            .copied()
            .unwrap_or(f64::NAN)
    };
    let first_line = finished.values().min().copied();
    let first_paint = painted.values().min().copied();
    let last_paint = painted.values().max().copied();
    let reply: String = streams
        .values()
        .map(|(_, all)| all.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(out.join("reply.md"), &reply).expect("reply");
    std::fs::write(out.join("canvas.canvas"), ftll_canvas::lang::write(&doc)).expect("canvas");
    let ms = |a: Option<Instant>| a.map(|a| a.duration_since(asked).as_secs_f64() * 1e3);
    let report = serde_json::json!({
        "canvas_lines": finished.len(),
        "patched_lines": painted.len(),
        "refused_lines": refused,
        "patches_from_the_tool": tool_patches,
        "line_to_patch_ms": { "p50": pct(0.5), "p99": pct(0.99), "max": gaps.last() },
        "asked_to_working_ms": ms(working),
        "asked_to_first_text_ms": ms(first_text),
        "asked_to_first_canvas_line_ms": ms(first_line),
        "asked_to_first_patch_ms": ms(first_paint),
        "asked_to_last_patch_ms": ms(last_paint),
        "nodes": doc.nodes.len(),
        "notes": doc.notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>(),
    });
    std::fs::write(
        out.join("timings.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("timings");
    println!("{}", serde_json::to_string_pretty(&report).unwrap());

    // FTLL_LIVE_PRESS: the user presses the recommended option's confirm, the way the app does.
    if std::env::var_os("FTLL_LIVE_PRESS").is_some() {
        press(
            &client,
            &next,
            &queue,
            &rx,
            &mut doc,
            &thread,
            fix_thread.as_ref(),
            addr.port(),
            &out,
        );
    }
}

/// The app, headless, on this Construct (scene `construct-live` over `--realtime`), snapped to
/// `out/name.png` after `at` seconds. Needs FTLL_LIVE_SNAP, the ftll-desktop binary.
fn snap(port: u16, out: &std::path::Path, scene: &str, name: &str, at: &str) {
    let Ok(desktop) = std::env::var("FTLL_LIVE_SNAP") else {
        return;
    };
    let path = out.join(format!("{name}.png"));
    let status = std::process::Command::new(desktop)
        .args(["--scene", scene, "--realtime", "--snap"])
        .arg(&path)
        .args(["--at", at])
        .env("FTLL_PORT", port.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    eprintln!("snapped {} ({status:?})", path.display());
}

/// The recommended option's confirm pressed through the real path: `act::press` on the canvas
/// and queue as this client holds them, then the command it makes, as the app does. An option
/// wired to Construct's choice (`entry=`) answers the queue entry; one without an entry sends its
/// words through `canvas.act`. Checks the stale press is refused (an older revision for
/// `canvas.act`, a second answer for an entry), times the press to its effects (the answer, the
/// trail, the user's words reaching Iris, Iris's message to the fix thread) and snaps the canvas and
/// the Inbox before and after.
#[allow(clippy::too_many_arguments, reason = "an example's driver, called once")]
fn press(
    client: &Client,
    next: &dyn Fn(&str) -> (Instant, Update),
    queue: &std::cell::RefCell<Vec<ftll_protocol::queue::Entry>>,
    rx: &mpsc::Receiver<(Instant, Update)>,
    doc: &mut Document,
    chief: &ThreadId,
    fix: Option<&ThreadId>,
    port: u16,
    out: &std::path::Path,
) {
    use ftll_canvas::act::{self, EffectKind};
    use ftll_protocol::canvas::{Command as Canvas, Intent, Value};
    use ftll_protocol::queue::{Answer, Command as Queue};
    // Let the canvas settle in the app first: the bound values moving, before the press.
    drain(rx, doc, Duration::from_millis(500));
    let Some(option) = doc
        .nodes
        .iter()
        .find(|n| n.kind == "option" && matches!(n.props.get("recommended"), Some(Value::Bool(true))))
        .cloned()
    else {
        // Still a picture of the live Construct: the canvas Iris left, with no press.
        eprintln!("no recommended option to press");
        snap(port, out, "construct-live", "unpressed", "4");
        return;
    };
    let entry = match &option.act {
        Some(Intent::Decide { entry, .. }) => Some(entry.clone()),
        _ => None,
    };
    eprintln!("pressing {} ({:?})", option.id, entry);
    snap(port, out, "construct-live", "before", "4");
    if entry.is_some() {
        snap(port, out, "inbox-live", "inbox-before", "3");
    }
    let act = |node, revision| {
        client.send(Command::Canvas(Canvas::Act {
            conversation: ftll_protocol::canvas::CHIEF.into(),
            node,
            revision,
        }))
    };
    let answered = |words: &str, until: &dyn Fn(&Update) -> bool| loop {
        let update = next(words).1;
        if until(&update) {
            return update;
        }
    };
    // Stale, for canvas.act: the person saw the option before its last change.
    let mut stale = None;
    if entry.is_none() {
        act(option.id.clone(), option.rev.saturating_sub(1));
        if let Update::Failed { error, .. } = answered("the stale press", &|u| {
            matches!(u, Update::Failed { .. } | Update::Replied { .. })
        }) {
            stale = Some(error.message);
        }
    }
    // The press, armed (the option has been on screen far longer than ARM_MS).
    let entries = queue.borrow().clone();
    let Some(effect) = act::press(&option, doc.revision, &entries, true) else {
        eprintln!(
            "the option makes no effect (its entry isn't in the queue: {:?})",
            entries.iter().map(|e| &e.key).collect::<Vec<_>>()
        );
        return;
    };
    let pressed = Instant::now();
    let words = match effect.kind().clone() {
        EffectKind::Say { node, revision } => {
            act(node, revision);
            option.text.first().cloned().unwrap_or_default()
        }
        EffectKind::Answer { entry, option } => {
            client.send(Command::Queue(Queue::Answer {
                entry,
                answer: Answer::Text { text: option.clone() },
            }));
            option
        }
        other => {
            eprintln!("the option's effect is {other:?}");
            return;
        }
    };
    let (mut accepted, mut landed, mut reached, mut decided, mut left) = (None, None, None, None, None);
    let mut iris_ran = false;
    loop {
        let (at, update) = next("Iris's answer to the press");
        match update {
            Update::Replied { .. } if accepted.is_none() => accepted = Some(at),
            Update::Failed { error, .. } => eprintln!("refused: {}", error.message),
            Update::Stream {
                item: StreamItem::Queue(q),
                ..
            } if entry
                .as_ref()
                .is_some_and(|e| !q.entries.iter().any(|x| &x.key == e)) =>
            {
                left.get_or_insert(at);
            }
            Update::Stream {
                item: StreamItem::Event(record),
                ..
            } => match &record.event {
                Event::ItemUpserted { item }
                    if item.thread == *chief
                        && matches!(&item.body, ftll_protocol::TurnItemBody::UserMessage { text, .. } if text.contains(&words)) =>
                {
                    landed.get_or_insert(at);
                }
                Event::ItemUpserted { item }
                    if Some(&item.thread) == fix
                        && matches!(item.body, ftll_protocol::TurnItemBody::UserMessage { .. }) =>
                {
                    reached.get_or_insert(at);
                }
                Event::RunStarted { run } if run.thread == *chief => iris_ran = true,
                Event::RunFinished { thread, .. } if thread == chief && iris_ran => break,
                _ => {}
            },
            Update::Stream {
                item: StreamItem::Canvas(down),
                ..
            } => {
                if let Down::Patch { patch, .. } = &*down
                    && patch.ops.iter().any(|op| format!("{op:?}").contains("decided"))
                {
                    decided.get_or_insert(at);
                }
                fold_into(doc, *down);
            }
            _ => {}
        }
    }
    // A second answer to the same entry, as a person pressing an older canvas would send it.
    let mut second = None;
    if let Some(entry) = &entry {
        let other = entries
            .iter()
            .find(|e| &e.key == entry)
            .and_then(|e| e.options.iter().find(|o| **o != words).cloned())
            .unwrap_or_else(|| "something else".into());
        client.send(Command::Queue(Queue::Answer {
            entry: entry.clone(),
            answer: Answer::Text { text: other },
        }));
        if let Update::Failed { error, .. } = answered("the second answer", &|u| {
            matches!(u, Update::Failed { .. } | Update::Replied { .. })
        }) {
            second = Some(error.message);
        }
        stale = second.clone();
    }
    drain(rx, doc, Duration::from_secs(3));
    snap(port, out, "construct-live", "after", "2");
    if entry.is_some() {
        snap(port, out, "inbox-live", "inbox-after", "3");
    }
    let ms = |a: Option<Instant>| a.map(|a| a.duration_since(pressed).as_secs_f64() * 1e3);
    let report = serde_json::json!({
        "pressed": words,
        "entry": entry,
        "stale_press_refused": stale,
        "press_to_answer_ms": ms(accepted),
        "press_to_entry_left_queue_ms": ms(left),
        "press_to_decided_patch_ms": ms(decided),
        "press_to_words_in_iris_thread_ms": ms(landed),
        "press_to_message_in_fix_thread_ms": ms(reached),
    });
    std::fs::write(
        out.join("press.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("press");
    std::fs::write(out.join("after.canvas"), ftll_canvas::lang::write(doc)).expect("after");
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

/// Folds canvas patches until nothing arrives for `quiet`.
fn drain(rx: &mpsc::Receiver<(Instant, Update)>, doc: &mut Document, quiet: Duration) {
    while let Ok((_, update)) = rx.recv_timeout(quiet) {
        if let Update::Stream {
            item: StreamItem::Canvas(down),
            ..
        } = update
        {
            fold_into(doc, *down);
        }
    }
}

fn fold_into(doc: &mut Document, down: Down) {
    match down {
        Down::Snapshot { document, .. } => *doc = *document,
        Down::Patch { patch, .. } => {
            if doc.apply(&patch).is_err() {
                eprintln!("a patch didn't follow; the document may be partial");
            }
        }
    }
}
