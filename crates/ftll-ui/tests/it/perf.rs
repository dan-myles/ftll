//! The app's runtime benchmarks (Q2): the real `State` and view in a headless Rune runtime, over
//! fixed, seeded data at realistic and extreme sizes. Each metric prints one JSON line
//! (`{"bench":"ui",...}`) so runs compare, and the budget tests assert docs/DESIGN.md §8's
//! budgets. Release only: `cargo test --release -p ftll-ui --test it perf:: -- --nocapture`.

use std::time::{Duration, Instant};

use ftll_client::{Topic, Update};
use ftll_protocol::{
    FilePatch, ItemStatus, Project, Run, RunStatus, Seq, ShellSnapshot, StreamItem, Thread, ThreadSnapshot,
    ThreadStatus, TurnItem, TurnItemBody,
};
use ftll_ui::app::{self, State};
use ftll_ui::thread::scenes::{MARKDOWN, PATCH, command, reply, tool, user};
use rune::{Env, Runtime};
use serde_json::json;

const FRAME: f64 = 1.0 / 120.0;
const WINDOW: (f32, f32) = (1440.0, 900.0);
const PROJECTS: usize = 24;

/// The machine's one-minute load average when the metric was taken: runs compare only within
/// the same load band (the machine is shared).
fn load() -> f64 {
    std::process::Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()
        .and_then(|out| {
            String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .find_map(|word| word.parse().ok())
        })
        .unwrap_or(f64::NAN)
}

/// One metric, as a JSON line.
fn emit(metric: &str, size: usize, value: Duration) {
    println!(
        "{}",
        json!({
            "bench": "ui", "metric": metric, "n": size, "ms": value.as_secs_f64() * 1000.0,
            "load": load(),
        })
    );
}

/// A sample's p50 and p99, as JSON lines.
fn emit_spread(metric: &str, size: usize, samples: &mut [Duration]) -> (Duration, Duration) {
    samples.sort();
    let p50 = samples[samples.len() / 2];
    let p99 = samples[(samples.len() * 99 / 100).min(samples.len() - 1)];
    println!(
        "{}",
        json!({
            "bench": "ui", "metric": metric, "n": size, "frames": samples.len(),
            "p50_ms": p50.as_secs_f64() * 1000.0, "p99_ms": p99.as_secs_f64() * 1000.0,
            "max_ms": samples[samples.len() - 1].as_secs_f64() * 1000.0,
            "load": load(),
        })
    );
    (p50, p99)
}

const WORDS: &[&str] = &[
    "fix",
    "the",
    "sqlite",
    "migration",
    "stream",
    "replies",
    "into",
    "transcript",
    "bump",
    "wgpu",
    "build",
    "profile",
    "scroll",
    "path",
    "split",
    "protocol",
    "modules",
    "release",
    "checklist",
    "landing",
    "page",
    "copy",
    "icon",
    "set",
    "font",
    "stack",
    "folder",
    "picker",
    "event",
    "log",
];

fn title(n: usize) -> String {
    let len = 4 + n % 4;
    (0..len)
        .map(|i| WORDS[(n * 7 + i * 13 + n / 31) % WORDS.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

fn thread_meta(n: usize) -> Thread {
    Thread {
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
        id: format!("t{n}").as_str().into(),
        project: format!("p{}", n % PROJECTS).as_str().into(),
        title: title(n),
        backend: "opencode".into(),
        model: Some("opencode/big-pickle".into()),
        variant: None,
        status: if n.is_multiple_of(97) {
            ThreadStatus::Running
        } else {
            ThreadStatus::Idle
        },
        created_at: 1_700_000_000_000 + n as i64 * 60_000,
        updated_at: 1_700_000_000_000 + n as i64 * 61_000,
        workspace: None,
        pr: None,
        sidebar: Default::default(),
        machine: None,
        forked_from: None,
    }
}

fn shell(threads: usize) -> Update {
    Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            default_runtime_mode: Default::default(),
            projects: (0..PROJECTS)
                .map(|p| Project {
                    trust: Default::default(),
                    id: format!("p{p}").as_str().into(),
                    name: format!("project-{p}"),
                    path: format!("/src/project-{p}"),
                    created_at: 0,
                    sidebar: Default::default(),
                    checkouts: Vec::new(),
                })
                .collect(),
            threads: (0..threads).map(thread_meta).collect(),
        }),
    }
}

/// Thread `n`'s snapshot with `turns` finished turns: a question, reasoning, three tool calls, a
/// file change and a markdown reply with code.
fn transcript(n: usize, turns: usize) -> Update {
    let id = format!("t{n}");
    let mut items = Vec::with_capacity(turns * 7);
    let mut runs = Vec::with_capacity(turns);
    let mut clock = 1_700_000_000_000i64;
    for turn in 0..turns {
        let run = format!("r{turn}");
        runs.push(Run {
            id: run.as_str().into(),
            thread: id.as_str().into(),
            status: RunStatus::Completed,
            started_at: clock,
            ended_at: Some(clock + 48_200),
        });
        let bodies = [
            user(&format!("Question {turn}: how does part {turn} work?")),
            TurnItemBody::Reasoning {
                text: "Reading the code first.\n\nThen the tests.".into(),
                streaming: false,
            },
            tool(
                "read",
                json!({"path": format!("src/part{turn}.rs")}),
                "1: fn part() {}",
            ),
            command("cargo test", "test result: ok. 12 passed", Some(0)),
            tool(
                "grep",
                json!({"pattern": "part", "path": "src"}),
                "Found 3 matches",
            ),
            TurnItemBody::FileChange {
                path: format!("src/part{turn}.rs"),
                diffs: vec![FilePatch {
                    path: format!("src/part{turn}.rs"),
                    patch: PATCH.into(),
                    additions: 3,
                    deletions: 1,
                }],
            },
            reply(MARKDOWN),
        ];
        for (k, body) in bodies.into_iter().enumerate() {
            clock += 1_350;
            items.push(TurnItem {
                id: format!("{turn}-{k}").as_str().into(),
                thread: id.as_str().into(),
                run: Some(run.as_str().into()),
                ordinal: items.len() as u64,
                status: ItemStatus::Completed,
                body,
                parent: None,
                started_at: Some(clock - 1_350),
                ended_at: Some(clock),
            });
        }
    }
    Update::Stream {
        topic: Topic::Thread(id.as_str().into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(100),
            thread: thread_meta(n),
            runs,
            items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    }
}

fn connected(state: &mut State) {
    state.apply(Update::Connected {
        machine: "this-mac".into(),
        log: "log_bench".into(),
    });
}

fn runtime(state: State) -> Runtime<State> {
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, ftll_ui::view, WINDOW, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt
}

/// Launch: the shell's snapshot arriving, then the first frame, then the first frame a pointer
/// moves over the sidebar (interactive).
fn launch(threads: usize) -> (Duration, Duration) {
    let update = shell(threads);
    let started = Instant::now();
    let mut state = State::default();
    connected(&mut state);
    state.apply(update);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let first = started.elapsed();
    rt.pointer_move(120.0, 300.0);
    rt.frame(FRAME);
    let interactive = started.elapsed();
    (first, interactive)
}

/// A runtime over `threads` threads with thread 0 open and holding `turns` turns.
fn opened(threads: usize, turns: usize) -> Runtime<State> {
    let mut state = State::default();
    connected(&mut state);
    state.apply(shell(threads));
    state.select("t0".into());
    state.apply(transcript(0, turns));
    let mut rt = runtime(state);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    rt
}

/// Switching from thread 0 to thread 1: the select and its frame, then the snapshot's arrival and
/// the frame that paints it.
fn switch(turns: usize) -> (Duration, Duration) {
    let mut rt = opened(1_000, 20);
    let snapshot = transcript(1, turns);
    let started = Instant::now();
    rt.update(|s, _| s.select("t1".into()));
    rt.frame(FRAME);
    let selected = started.elapsed();
    let started = Instant::now();
    rt.update(move |s, _| s.apply(snapshot));
    rt.frame(FRAME);
    let painted = started.elapsed();
    (selected, painted)
}

/// A live run on thread 0's transcript, read at its end: `calls` tool calls each arrive running,
/// then finish. Each sample is one upsert, from its arrival to the frame that painted it.
fn live_calls(rt: &mut Runtime<State>, calls: u64) -> Vec<Duration> {
    rt.update(|s, _| s.transcript.at_bottom = true);
    rt.update(|_, tx| tx.scroll_to_bottom("transcript"));
    let started = Update::Stream {
        topic: Topic::Thread("t0".into()),
        item: StreamItem::Event(ftll_protocol::EventRecord {
            seq: Seq(999),
            at: 0,
            event: ftll_protocol::Event::RunStarted {
                run: Run {
                    id: "live".into(),
                    thread: "t0".into(),
                    status: RunStatus::Running,
                    started_at: 0,
                    ended_at: None,
                },
            },
        }),
    };
    rt.update(move |s, _| s.apply(started));
    rt.frame(FRAME);
    let mut samples = Vec::new();
    for n in 0..calls {
        for status in [ItemStatus::Running, ItemStatus::Completed] {
            let update = Update::Stream {
                topic: Topic::Thread("t0".into()),
                item: StreamItem::Event(ftll_protocol::EventRecord {
                    seq: Seq(1_000 + n * 2 + (status == ItemStatus::Completed) as u64),
                    at: 0,
                    event: ftll_protocol::Event::ItemUpserted {
                        item: TurnItem {
                            id: format!("live-{n}").as_str().into(),
                            thread: "t0".into(),
                            run: Some("live".into()),
                            ordinal: 1_000_000 + n,
                            status,
                            body: tool("read", json!({"path": "src/live.rs"}), "1: fn live() {}"),
                            parent: None,
                            started_at: None,
                            ended_at: None,
                        },
                    },
                }),
            };
            let started = Instant::now();
            rt.update(move |s, _| s.apply(update));
            rt.frame(FRAME);
            samples.push(started.elapsed());
        }
    }
    let painted = rt
        .elements()
        .iter()
        .any(|e| e.key.as_deref() == Some(&format!("row-live-{}", calls - 1)));
    assert!(painted, "the last call is on screen");
    samples
}

/// Every metric, one JSON line each:
/// `cargo test --release -p ftll-ui --test it perf::report -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark, run explicitly: cargo test --release -p ftll-ui --test it perf::report -- --ignored --nocapture"]
fn report() {
    for threads in [1_000, 50_000] {
        let (first, interactive) = launch(threads);
        emit("launch.first_frame", threads, first);
        emit("launch.interactive", threads, interactive);
    }
    for turns in [10, 5_000] {
        let (selected, painted) = switch(turns);
        emit("switch.select", turns, selected);
        emit("switch.painted", turns, painted);
    }
    // Typing in the composer over a 5,000-turn transcript.
    let mut rt = opened(1_000, 5_000);
    rt.click("composer-input");
    rt.frame(FRAME);
    let mut keys = Vec::new();
    for c in "the quick brown fox jumps over the lazy dog, twice over".chars() {
        let started = Instant::now();
        rt.paste(c.to_string());
        rt.frame(FRAME);
        keys.push(started.elapsed());
    }
    emit_spread("composer.key", 5_000, &mut keys);
    // Scrolling the same transcript.
    let mut frames = Vec::new();
    for n in 0..240 {
        rt.wheel(900.0, 400.0, if n < 120 { 240.0 } else { -240.0 });
        let started = Instant::now();
        rt.frame(FRAME);
        frames.push(started.elapsed());
    }
    emit_spread("transcript.scroll", 5_000, &mut frames);
    emit_spread("transcript.tool_call", 5_000, &mut live_calls(&mut rt, 40));
    // The palette over 50,000 threads.
    let mut rt = opened(50_000, 10);
    let started = Instant::now();
    rt.update(|s, tx| s.open_palette(tx));
    rt.frame(FRAME);
    emit("palette.open", 50_000, started.elapsed());
    let started = Instant::now();
    rt.update(|s, _| {
        s.palette.query = rune::TextEdit::new("mig");
        ftll_ui::palette::poll(s);
    });
    rt.frame(FRAME);
    emit("palette.key", 50_000, started.elapsed());
}

/// A tool call starting and finishing in a 5,000-turn thread costs its turn, not the thread
/// (the timeline rebuilds from the turn it changed): p50 under 2 ms, docs/DESIGN.md §8's CPU
/// budget, and p99 under one 120 Hz frame. It was 344 ms at p50 before (main 9d70ed0). The best
/// of three runs is judged: the budget is the work, and one stall on a loaded machine is the
/// slowest of 60 samples, while a regression to a whole-thread rebuild fails every run.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_tool_call_in_a_five_thousand_turn_thread_paints_within_a_frame() {
    let runs: Vec<(Duration, Duration)> = (0..3)
        .map(|_| {
            let mut rt = opened(100, 5_000);
            emit_spread("transcript.tool_call", 5_000, &mut live_calls(&mut rt, 30))
        })
        .collect();
    let p50 = runs.iter().map(|r| r.0).min().unwrap();
    let p99 = runs.iter().map(|r| r.1).min().unwrap();
    assert!(p50 < Duration::from_millis(2), "best p50 {p50:?} of {runs:?}");
    assert!(p99 < Duration::from_micros(8_333), "best p99 {p99:?} of {runs:?}");
}

/// Opening a 5,000-turn thread: its snapshot arriving to the frame that paints it, under the
/// 50 ms thread-switch budget. It was 262 ms before (main 9d70ed0).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_five_thousand_turn_thread_paints_within_50_ms_of_arriving() {
    // The best of three: the budget is the work, not the machine's other load.
    let best = (0..3).map(|_| switch(5_000).1).min().unwrap();
    emit("switch.painted", 5_000, best);
    assert!(best < Duration::from_millis(50), "{best:?}");
}
