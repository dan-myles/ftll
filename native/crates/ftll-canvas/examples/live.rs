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
    let next = |what: &str| -> (Instant, Update) {
        rx.recv_timeout(LIMIT.saturating_sub(start.elapsed()))
            .unwrap_or_else(|_| panic!("no update while waiting for {what}"))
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
                        format!("{e:?}").chars().take(140).collect::<String>()
                    );
                    if matches!(e, Event::RunFinished { thread: t, .. } if *t == thread) {
                        break;
                    }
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
}
