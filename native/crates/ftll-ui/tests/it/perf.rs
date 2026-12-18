//! The app's runtime benchmarks (Q2): the real `State` and view in a headless Rune runtime, over
//! fixed, seeded data at realistic and extreme sizes. Each metric prints one JSON line
//! (`{"bench":"ui",...}`) so runs compare, and the budget tests assert docs/DESIGN.md §8's
//! budgets. Release only: `cargo test --release -p ftll-ui --test it perf:: -- --nocapture`.

mod paper;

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
        group: None,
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
        issue: None,
        sidebar: Default::default(),
        machine: None,
        resume_at: None,
        login: Default::default(),
        activity: None,
        forked_from: None,
    }
}

fn shell(threads: usize) -> Update {
    Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            projects: (0..PROJECTS)
                .map(|p| Project {
                    trust: Default::default(),
                    id: format!("p{p}").as_str().into(),
                    name: format!("project-{p}"),
                    path: format!("/src/project-{p}"),
                    created_at: 0,
                    sidebar: Default::default(),
                    checkouts: Vec::new(),
                    git: None,
                    remote: None,
                    repo: None,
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
            login: None,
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

/// Wall-clock budgets here run one at a time: run side by side in one test process, they
/// measure each other.
fn budget_alone() -> std::sync::MutexGuard<'static, ()> {
    static BUDGET: std::sync::Mutex<()> = std::sync::Mutex::new(());
    BUDGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn connected(state: &mut State) {
    state.apply(Update::Connected {
        machine: "this-mac".into(),
        log: "log_bench".into(),
    });
}

/// Opens the palette as a person does, with ⌘K through the keymap, and draws the frame it opens
/// in: a sheet that holds the screen keeps it shut, and a probe that would time a palette nobody
/// can open there fails instead.
fn command_k(rt: &mut Runtime<State>) {
    rt.key(rune::KeyEvent {
        key: rune::Key::Command('k'),
        mods: rune::Mods {
            cmd: true,
            ..rune::Mods::default()
        },
    });
    // The keymap runs in the frame: the palette shows in this one.
    rt.frame(FRAME);
    assert!(rt.state.palette.open, "⌘K opened the palette");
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
                    login: None,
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
    command_k(&mut rt);
    emit("palette.open", 50_000, started.elapsed());
    palette_keys(&mut rt);
    waiting_keys();
    emit("palette.open_over_thread", 50_000, open_over_thread());
    // Scrolling a long run's work: pictures, visuals, code and diffs, every turn open.
    let mut rt = opened_rich(100, 5_000);
    emit_spread("transcript.scroll_rich", 5_000, &mut scroll(&mut rt, 480));
    // A swarm's Artifacts tab, a few and the most a swarm keeps.
    for n in [5, 1_000] {
        let mut rt = artifacts(n);
        emit_spread("artifacts.rebuild", n, &mut hover(&mut rt));
    }
    // A thread's status changing over 50,000 threads, on a thread's page.
    let mut rt = opened(50_000, 10);
    emit_spread("thread.event", 50_000, &mut events(&mut rt));
    emit_spread("queue.event", 50_000, &mut decisions(&mut rt));
    open_inbox(&mut rt);
    emit_spread("inbox.event", 50_000, &mut decisions(&mut rt));
    // A swarm's page over 50,000 threads, 5,000 of them its own: the overview, its Threads tab,
    // and the tab with Settled open.
    for (metric, tab, settled) in [
        ("swarm.overview", false, false),
        ("swarm.threads", true, false),
        ("swarm.threads_settled", true, true),
    ] {
        let mut rt = swarm(50_000, tab, settled);
        emit_spread(metric, 50_000, &mut hover(&mut rt));
        emit_spread(&format!("{metric}.event"), 50_000, &mut events(&mut rt));
    }
}

/// A fresh open over a long conversation after a status change while closed.
fn open_over_thread() -> Duration {
    let mut rt = opened(50_000, 5_000);
    assert_eq!(rt.state.palette.indexed_threads(), 50_000);
    let change = Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(ftll_protocol::EventRecord {
            seq: Seq(50),
            at: 0,
            event: ftll_protocol::Event::ThreadStatusChanged {
                activity: None,
                thread: "t100".into(),
                status: ThreadStatus::Running,
            },
        }),
    };
    rt.update(move |s, _| s.apply(change));
    rt.frame(FRAME);
    let started = Instant::now();
    command_k(&mut rt);
    let elapsed = started.elapsed();
    assert!(rt.find("palette-query").is_some());
    elapsed
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn the_first_palette_frame_over_a_long_thread_takes_under_five_ms() {
    let _alone = budget_alone();
    let best = (0..3).map(|_| open_over_thread()).min().unwrap();
    emit("palette.open_over_thread", 50_000, best);
    assert!(best < Duration::from_millis(5), "best first frame {best:?}");
}

/// A status event while typing used to lowercase and search every title again.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::status_during_search"
)]
fn status_during_search() {
    let _alone = budget_alone();
    let best = (0..3)
        .map(|_| {
            let mut rt = opened(50_000, 10);
            command_k(&mut rt);
            rt.update(|s, _| s.palette.query = rune::TextEdit::new("mig"));
            rt.frame(FRAME);
            rt.settle_all();
            rt.frame(FRAME);
            let mut samples = events(&mut rt);
            samples.extend(events(&mut rt));
            let mut approvals = status_events(
                &mut rt,
                |_| 10,
                |i| {
                    if i % 2 == 0 {
                        ThreadStatus::NeedsApproval
                    } else {
                        ThreadStatus::Running
                    }
                },
            );
            assert!(rt.find("palette-query").is_some());
            let moving = emit_spread("palette.status_during_search", 50_000, &mut samples).1;
            let waiting = emit_spread("palette.approval_during_search", 50_000, &mut approvals).1;
            moving.max(waiting)
        })
        .min()
        .unwrap();
    assert!(best < Duration::from_micros(8_333), "best p99 {best:?}");
}

/// An approval can push the last hit out of a full result list. Clearing it should
/// restore that hit without matching all 50,000 titles again.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::approval_cutoff"
)]
fn approval_cutoff() {
    let _alone = budget_alone();
    let mut s = State::default();
    connected(&mut s);
    let mut snapshot = shell(50_000);
    let Update::Stream {
        item: StreamItem::Shell(data),
        ..
    } = &mut snapshot
    else {
        unreachable!()
    };
    for thread in &mut data.threads[..3_000] {
        thread.status = ThreadStatus::NeedsApproval;
    }
    data.threads[9].status = ThreadStatus::Idle;
    s.apply(snapshot);
    s.palette.open = true;
    s.palette.query = rune::TextEdit::new("mig");
    ftll_ui::palette::poll(&mut s);
    // Measure the live cutoff separately from the reconnect replay below.
    let latest = s.store.shell.threads.iter().map(|t| t.updated_at).max().unwrap();
    let mut samples = Vec::new();
    for seq in 2..42 {
        let waiting = seq % 2 == 0;
        let change = Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq: Seq(seq),
                at: latest + seq as i64,
                event: ftll_protocol::Event::ThreadStatusChanged {
                    activity: None,
                    thread: "t9".into(),
                    status: if waiting {
                        ThreadStatus::NeedsApproval
                    } else {
                        ThreadStatus::Running
                    },
                },
            }),
        };
        let started = Instant::now();
        s.apply(change);
        ftll_ui::palette::poll(&mut s);
        if !waiting {
            samples.push(started.elapsed());
        }
        assert_eq!(
            ftll_ui::sidebar::list::waiting_on_you(&s),
            2_999 + usize::from(waiting)
        );
        assert_eq!(s.palette.shown.len(), ftll_ui::palette::index::LIMIT);
        assert_eq!(
            s.palette.items.iter().any(|item| item.pick.is("thread:t9")),
            waiting
        );
    }
    let (median, _) = emit_spread("palette.approval_cutoff", 50_000, &mut samples);
    assert!(median < Duration::from_micros(500), "median {median:?}");
}

/// A reconnect delivers older satellite events before the next paint. Exercise
/// ordered moves in Threads and a structural change per event in the Inbox.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::backdated_replay"
)]
fn backdated_replay() {
    use ftll_ui::sidebar::{View, list};
    let _alone = budget_alone();
    for view in [View::Threads, View::Inbox] {
        let mut rt = opened(50_000, 10);
        rt.update(move |s, _| s.sidebar.view = view);
        rt.frame(FRAME);
        rt.settle_all();
        rt.frame(FRAME);
        let moves = rt.state.sidebar.list.moves();
        let updates: Vec<_> = (0..3_000u64)
            .map(|i| Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(ftll_protocol::EventRecord {
                    seq: Seq(2 + i),
                    at: 1_700_000_000_000 + (25_000 + (i * 37 % 1000) as i64) * 61_000,
                    event: ftll_protocol::Event::ThreadStatusChanged {
                        activity: None,
                        thread: format!("t{}", i % 120).as_str().into(),
                        status: if (i / 120) % 2 == 0 {
                            ThreadStatus::NeedsApproval
                        } else {
                            ThreadStatus::Idle
                        },
                    },
                }),
            })
            .collect();
        let started = Instant::now();
        rt.update(move |s, tx| {
            for change in updates {
                ftll_ui::motion::apply(s, change, tx);
            }
        });
        rt.frame(FRAME);
        let elapsed = started.elapsed();
        emit(&format!("sidebar.backdated_replay.{view:?}"), 50_000, elapsed);
        assert_eq!(list::waiting_on_you(&rt.state), 120);
        if view == View::Threads {
            let moved = rt.state.sidebar.list.moves() - moves;
            assert!(
                (1..3_000).contains(&moved),
                "expected ordered moves followed by one rebuild, got {moved}"
            );
        }
        assert!(
            elapsed < Duration::from_millis(100),
            "{view:?} replay {elapsed:?}"
        );
    }
}

/// Type and erase a title, a miss and a project name. Time through the frame showing the results.
fn palette_keys(rt: &mut Runtime<State>) -> Duration {
    use rune::{Key, KeyEvent, Mods};
    let mut keys = Vec::new();
    for word in ["migration", "zzz", "project-2"].into_iter().cycle().take(15) {
        let typing = word.chars().map(|c| Key::Text(c.to_string()));
        let erasing = word.chars().map(|_| Key::Backspace);
        for (i, key) in typing.chain(erasing).enumerate() {
            let started = Instant::now();
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            rt.frame(FRAME);
            keys.push(started.elapsed());
            if i + 1 == word.len() {
                assert_eq!(rt.state.palette.query.text, word);
                assert_eq!(rt.state.palette.shown.is_empty(), word == "zzz");
            }
        }
        assert!(rt.state.palette.query.text.is_empty());
    }
    emit_spread("palette.key", 50_000, &mut keys).1
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::typing_over_fifty_thousand_threads"
)]
fn typing_over_fifty_thousand_threads() {
    let _alone = budget_alone();
    let mut rt = opened(50_000, 10);
    command_k(&mut rt);
    let best = (0..3).map(|_| palette_keys(&mut rt)).min().unwrap();
    assert!(best < Duration::from_micros(8_333), "best p99 {best:?}");
}

/// Arrow down through the empty query's waiting section, past the first screenful.
fn waiting_keys() -> Duration {
    let mut state = State::default();
    connected(&mut state);
    state.apply(shell(1_000));
    for thread in &mut state.store.shell.threads {
        thread.status = ThreadStatus::NeedsApproval;
    }
    let mut rt = runtime(state);
    rt.frame(FRAME);
    command_k(&mut rt);
    let mut keys = Vec::with_capacity(180);
    for _ in 0..180 {
        let started = Instant::now();
        rt.key(rune::KeyEvent {
            key: rune::Key::Down,
            mods: rune::Mods::default(),
        });
        rt.frame(FRAME);
        keys.push(started.elapsed());
    }
    assert_eq!(rt.state.palette.cursor, keys.len());
    emit_spread("palette.waiting_key", 1_000, &mut keys).1
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn moving_through_a_thousand_waiting_threads_costs_under_one_frame() {
    let _alone = budget_alone();
    let best = (0..3).map(|_| waiting_keys()).min().unwrap();
    assert!(best < Duration::from_micros(8_333), "best p99 {best:?}");
}

/// A tool call starting and finishing in a 5,000-turn thread costs its turn, not the thread
/// (the timeline rebuilds from the turn it changed): p50 under 2 ms, docs/DESIGN.md §8's CPU
/// budget, and p99 under one 120 Hz frame. It was 344 ms at p50 before (2026-12-10). The best
/// of three runs is judged: the budget is the work, and one stall on a loaded machine is the
/// slowest of 60 samples, while a regression to a whole-thread rebuild fails every run.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_tool_call_in_a_five_thousand_turn_thread_paints_within_a_frame() {
    let _alone = budget_alone();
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

/// Opening a 5,000-turn thread: its snapshot arriving to the frame that paints it. The product
/// budget is 50 ms (docs/DESIGN.md §8.1), and quiet it is 14 to 16 ms. The guard here is twice the
/// budget, best of three runs under the module's lock: a gate machine loaded by other builds read
/// 49.5 ms for this work, and the rebuild this guards against (quadratic in the thread's items)
/// cost 262 ms (2026-12-10).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_five_thousand_turn_thread_paints_well_within_its_budget() {
    let _alone = budget_alone();
    // The best of three: the budget is the work, not the machine's other load.
    let best = (0..3).map(|_| switch(5_000).1).min().unwrap();
    emit("switch.painted", 5_000, best);
    assert!(best < Duration::from_millis(100), "{best:?}");
}

/// Thread 0 of `threads` holding `turns` turns with a picture read and an agent's visual every
/// fifth turn, every turn open: what scrolls when a reader goes through a long run's work.
fn opened_rich(threads: usize, turns: usize) -> Runtime<State> {
    use ftll_protocol::ImagePart;
    let mut state = State::default();
    connected(&mut state);
    state.apply(shell(threads));
    state
        .transcript
        .set_image_cache(rune::ImageCache::new(std::sync::Arc::new(|| {})));
    state.select("t0".into());
    let mut update = transcript(0, turns);
    if let Update::Stream {
        item: StreamItem::Thread(snapshot),
        ..
    } = &mut update
    {
        let mut extra = Vec::new();
        for (i, item) in snapshot.items.iter().enumerate() {
            if i % 35 == 2 {
                let mut image = item.clone();
                image.id = format!("{}-img", item.id).as_str().into();
                image.body = TurnItemBody::Tool {
                    name: "read".into(),
                    input: json!({"path": "/work/header.png"}),
                    output: Some("Image read successfully".into()),
                    images: vec![ImagePart {
                        mime: "image/png".into(),
                        uri: ftll_ui::thread::scenes::header_uri().into(),
                        name: None,
                        size: None,
                    }],
                    metadata: serde_json::Value::Null,
                };
                let mut visual = item.clone();
                visual.id = format!("{}-vis", item.id).as_str().into();
                visual.body = ftll_ui::visual::scenes::visual(ftll_ui::visual::scenes::bar_chart());
                extra.push((i, image, visual));
            }
        }
        for (i, image, visual) in extra.into_iter().rev() {
            snapshot.items.insert(i + 1, visual);
            snapshot.items.insert(i + 1, image);
        }
        for (n, item) in snapshot.items.iter_mut().enumerate() {
            item.ordinal = n as u64;
        }
    }
    state.apply(update);
    ftll_ui::thread::scenes::open_turns(&mut state);
    let mut rt = runtime(state);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    rt
}

/// Wheel steps down then up through `rt`'s transcript, each frame's time.
fn scroll(rt: &mut Runtime<State>, steps: usize) -> Vec<Duration> {
    (0..steps)
        .map(|n| {
            rt.wheel(900.0, 400.0, if n < steps / 2 { 240.0 } else { -240.0 });
            let started = Instant::now();
            rt.frame(FRAME);
            started.elapsed()
        })
        .collect()
}

/// A swarm's Artifacts tab holding `n` artifacts (the most a swarm keeps is 1,000).
fn artifacts(n: usize) -> Runtime<State> {
    let mut state = State::default();
    ftll_ui::hub::artifacts::scenes::markdown(&mut state);
    if let Some(listing) = state.hub.artifacts.listing.as_mut() {
        let first = listing.artifacts[0].clone();
        while listing.artifacts.len() < n {
            let mut a = first.clone();
            a.slug = format!("a-{}", listing.artifacts.len()).as_str().into();
            a.title = format!("Artifact number {}", listing.artifacts.len());
            a.pinned = false;
            listing.artifacts.push(a);
        }
    }
    let mut rt = runtime(state);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    rt
}

/// A swarm's page among `threads` threads, a tenth of them its project's and most of those settled
/// (a long-lived swarm's history), showing its Threads tab when `tab`, its Settled group open when
/// `settled`.
fn swarm(threads: usize, tab: bool, settled: bool) -> Runtime<State> {
    use ftll_protocol::sidebar::Shelf;
    let mut state = State::default();
    ftll_ui::hub::scenes::threads(&mut state);
    let project = state.hub.open.clone().unwrap();
    let mut all = state.store.shell.threads.clone();
    for n in 0..threads {
        let mut t = thread_meta(n);
        if n.is_multiple_of(10) {
            t.project = project.clone();
            if !n.is_multiple_of(100) {
                t.sidebar.shelf = Shelf::Settled;
            }
        }
        all.push(t);
    }
    let snapshot = ShellSnapshot {
        seq: Seq(2),
        default_runtime_mode: Default::default(),
        agents: Vec::new(),
        projects: state.store.shell.projects.clone(),
        threads: all,
    };
    state.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(snapshot),
    });
    state.show_threads(tab);
    if settled {
        state
            .hub
            .threads
            .open
            .insert(ftll_ui::hub::threads::Group::Settled);
    }
    let mut rt = runtime(state);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    rt
}

/// Frames after a shell event: a thread's status changing, each from its arrival to its frame.
/// Each event is the shell's next and happens now, after every thread's last activity (an event
/// from the past moves its thread down the list, and one the shell has seen is dropped).
fn events(rt: &mut Runtime<State>) -> Vec<Duration> {
    events_on(rt, |i| 10 + i * 10)
}

/// [`events`] on thread `thread(i)` for the `i`th.
fn events_on(rt: &mut Runtime<State>, thread: impl Fn(u64) -> u64) -> Vec<Duration> {
    status_events(rt, thread, |i| {
        if i % 2 == 0 {
            ThreadStatus::Running
        } else {
            ThreadStatus::Idle
        }
    })
}

fn status_events(
    rt: &mut Runtime<State>,
    thread: impl Fn(u64) -> u64,
    status: impl Fn(u64) -> ThreadStatus,
) -> Vec<Duration> {
    (0..60u64)
        .map(|i| {
            let seq = rt.state.store.shell.seq.map_or(0, |s| s.0) + 1;
            let change = Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(ftll_protocol::EventRecord {
                    seq: Seq(seq),
                    at: 1_800_000_000_000 + seq as i64,
                    event: ftll_protocol::Event::ThreadStatusChanged {
                        activity: None,
                        thread: format!("t{}", thread(i)).as_str().into(),
                        status: status(i),
                    },
                }),
            };
            let started = Instant::now();
            rt.update(move |s, _| s.apply(change));
            rt.frame(FRAME);
            started.elapsed()
        })
        .collect()
}

fn open_inbox(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.show_view(ftll_ui::sidebar::View::Inbox, tx));
    rt.frame(FRAME);
    rt.settle_all();
}

/// Decisions arrive and leave while the user reads a thread, with either sidebar open.
fn decisions(rt: &mut Runtime<State>) -> Vec<Duration> {
    let mut fixture = State::default();
    ftll_ui::queue::scenes::inbox(&mut fixture);
    let queue = fixture.store.queue.unwrap();
    (0..120)
        .map(|i| {
            let mut next = queue.clone();
            next.entries.truncate(i % (queue.entries.len() + 1));
            next.total = next.entries.len() as u32;
            let update = Update::Stream {
                topic: Topic::Queue,
                item: StreamItem::Queue(Box::new(next)),
            };
            let started = Instant::now();
            rt.update(move |s, tx| ftll_ui::motion::apply(s, update, tx));
            rt.frame(FRAME);
            started.elapsed()
        })
        .collect()
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_decision_arriving_over_fifty_thousand_threads_paints_within_a_frame() {
    let _alone = budget_alone();
    let mut rt = opened(50_000, 10);
    let best = |metric: &str, rt: &mut Runtime<State>| {
        (0..3)
            .map(|_| emit_spread(metric, 50_000, &mut decisions(rt)).1)
            .min()
            .unwrap()
    };
    let threads = best("queue.event", &mut rt);
    open_inbox(&mut rt);
    let inbox = best("inbox.event", &mut rt);
    assert!(
        threads.max(inbox) < Duration::from_micros(8_333),
        "best p99 with Threads {threads:?}, with Inbox {inbox:?}"
    );
}

/// Frames that rebuild the page: the pointer moving over the index.
fn hover(rt: &mut Runtime<State>) -> Vec<Duration> {
    (0..60)
        .map(|i| {
            rt.pointer_move(300.0, 150.0 + (i % 30) as f32 * 12.0);
            let started = Instant::now();
            rt.frame(FRAME);
            started.elapsed()
        })
        .collect()
}

/// Scrolling a 5,000-turn transcript with every turn open, a picture and a visual every fifth
/// turn, code and a diff in every one: p99 under one 120 Hz frame, best of three runs. Quiet, it is
/// 1.2 to 2.0 ms (most of it Rune laying out and painting the rows coming into view); a gate
/// machine shared with other builds measured up to 6 ms. Work per frame that grew with the
/// transcript would cost tens of milliseconds.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_long_transcript_with_pictures_and_visuals_scrolls_within_a_frame() {
    let _alone = budget_alone();
    // The best of three runs: the budget is the work, not one stall on a loaded machine.
    let mut rt = opened_rich(100, 5_000);
    let p99 = (0..3)
        .map(|_| emit_spread("transcript.scroll_rich", 5_000, &mut scroll(&mut rt, 480)).1)
        .min()
        .unwrap();
    assert!(p99 < Duration::from_micros(8_333), "best p99 {p99:?}");
}

/// A swarm's Artifacts tab at the most artifacts a swarm keeps (1,000): the index is virtual, so a
/// rebuild of its page costs the rows in view, p99 under 1 ms (0.22 to 0.28 ms; it was 0.7 to
/// 1.2 ms when every row was built, 2026-12-11).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn the_artifacts_tab_rebuilds_within_1_ms_at_a_thousand_artifacts() {
    let _alone = budget_alone();
    let mut rt = artifacts(1_000);
    let p99 = (0..3)
        .map(|_| emit_spread("artifacts.rebuild", 1_000, &mut hover(&mut rt)).1)
        .min()
        .unwrap();
    assert!(p99 < Duration::from_millis(1), "best p99 {p99:?}");
}

/// A long-lived swarm's Threads tab with Settled open, 4,500 settled threads among 50,000: the rows
/// are virtual, so a frame costs the rows in view, p99 under 2 ms (0.2 ms quiet). Every row built,
/// it was 4.0 to 4.5 ms a frame, and 76 ms for a frame after a shell event (2026-12-11).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn a_swarm_with_thousands_of_settled_threads_shows_them_within_2_ms() {
    let _alone = budget_alone();
    let mut rt = swarm(50_000, true, true);
    let settled = ftll_ui::hub::threads::Group::Settled;
    assert!(rt.state.hub.threads.open.contains(&settled), "Settled is open");
    let p99 = (0..3)
        .map(|_| emit_spread("swarm.threads_settled", 50_000, &mut hover(&mut rt)).1)
        .min()
        .unwrap();
    assert!(p99 < Duration::from_millis(2), "best p99 {p99:?}");
}

/// Threads changing under a long-lived swarm's page, 50,000 threads, most of the swarm's settled:
/// a thread in the sidebar's closed Settled fold has no row, so the list is kept and no row's key
/// changes, and the frame costs the page, p99 under one 120 Hz frame (1.0 ms at p50 on a loaded
/// machine). Each one built the sidebar's list again before, 11 to 12 ms at p50 (2026-12-11).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn settled_threads_changing_under_a_swarm_page_paint_within_a_frame() {
    let _alone = budget_alone();
    let mut rt = swarm(50_000, false, false);
    let changes = rt.state.sidebar.list.changes();
    // The swarm's settled threads: `swarm` settles every tenth thread but every hundredth.
    let settled = |i: u64| 100 * (i / 9) + 10 * (i % 9 + 1);
    let p99 = (0..3)
        .map(|_| emit_spread("swarm.settled_event", 50_000, &mut events_on(&mut rt, settled)).1)
        .min()
        .unwrap();
    assert_eq!(
        rt.state.sidebar.list.changes(),
        changes,
        "the list was built again"
    );
    assert!(p99 < Duration::from_micros(8_333), "best p99 {p99:?}");
}

fn install_models(rt: &mut Runtime<State>, n: usize) {
    use ftll_protocol::ModelInfo;
    use ftll_ui::composer::Models;
    let models = (0..n)
        .map(|i| {
            let provider = format!("provider-{}", i / 32);
            ModelInfo {
                id: format!("{provider}/model-{i:04}"),
                name: format!("Model {i:04}"),
                provider: provider.clone(),
                provider_name: provider,
                variants: vec!["low".into(), "medium".into(), "high".into()],
                context: Some(200_000),
                images: true,
            }
        })
        .collect();
    rt.state.composer.models.insert(
        "p0".into(),
        Models {
            models,
            default: None,
        },
    );
}

/// Local mention matching, from a keystroke through the frame that displays the choices.
/// A path prefix misses every thread title. A common substring fills all four slots.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::mention_keys"
)]
fn mention_keys() {
    use ftll_ui::composer::Popover;
    use rune::{Key, KeyEvent, Mods};
    let _alone = budget_alone();
    for projects in [PROJECTS, 1] {
        let mut state = State::default();
        connected(&mut state);
        let mut snapshot = shell(50_000);
        if let Update::Stream {
            item: StreamItem::Shell(shell),
            ..
        } = &mut snapshot
        {
            for (i, thread) in shell.threads.iter_mut().enumerate() {
                thread.project = format!("p{}", i % projects).as_str().into();
            }
        }
        state.apply(snapshot);
        state.select("t0".into());
        state.apply(transcript(0, 10));
        let mut rt = runtime(state);
        install_models(&mut rt, 1_024);
        rt.frame(0.0);
        rt.click("composer-input");
        rt.frame(FRAME);
        let press = |rt: &mut Runtime<State>, key| {
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            rt.frame(FRAME);
        };
        press(&mut rt, Key::Text("@".into()));
        // Alternate misses so the previous prefix cannot answer the next query.
        let mut misses = Vec::new();
        for word in ["/", "z", "missing/path", "zz", "?"]
            .into_iter()
            .cycle()
            .take(100)
        {
            let started = Instant::now();
            press(&mut rt, Key::Text(word.into()));
            misses.push(started.elapsed());
            assert!(
                matches!(&rt.state.composer.popover, Popover::Files { query, local, .. }
                if query == word && local.is_empty())
            );
            for _ in word.chars() {
                press(&mut rt, Key::Backspace);
            }
        }
        let (_, p99) = emit_spread(
            &format!("composer.mentions.{projects}.first_miss"),
            50_000,
            &mut misses,
        );
        assert!(p99 < Duration::from_micros(8_333), "first miss {p99:?}");
        for word in ["/src/lib.rs", "migration", "model-0007"] {
            let mut times = Vec::new();
            for _ in 0..8 {
                let typing = word.chars().map(|c| Key::Text(c.to_string()));
                let erasing = word.chars().map(|_| Key::Backspace);
                for (i, key) in typing.chain(erasing).enumerate() {
                    let started = Instant::now();
                    press(&mut rt, key);
                    times.push(started.elapsed());
                    if i + 1 == word.len() {
                        let Popover::Files { query, local, .. } = &rt.state.composer.popover else {
                            panic!("missing menu for {word}");
                        };
                        assert_eq!(query, word);
                        if word == "model-0007" {
                            assert!(rt.find("mention-model-provider-0/model-0007").is_some());
                        } else {
                            assert_eq!(local.len(), if word.starts_with('/') { 0 } else { 4 });
                        }
                    }
                }
                assert_eq!(rt.state.composer.draft.text, "@");
            }
            let (_, p99) = emit_spread(
                &format!("composer.mentions.{projects}.{word}"),
                50_000,
                &mut times,
            );
            assert!(
                p99 < Duration::from_micros(8_333),
                "{projects} projects, {word}: {p99:?}"
            );
        }
    }
}

/// The picker should build only the visible rows, even with a large model catalog.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::model_catalog_keys"
)]
fn model_catalog_keys() {
    use ftll_ui::composer::Picker;
    use rune::{Key, KeyEvent, Mods};
    let _alone = budget_alone();
    let n = 1024;
    let mut runs = Vec::new();
    for _ in 0..3 {
        let mut rt = opened(100, 10);
        install_models(&mut rt, n);
        let press = |rt: &mut Runtime<State>, key, mods| {
            let t = Instant::now();
            rt.key(KeyEvent { key, mods });
            rt.frame(FRAME);
            t.elapsed()
        };
        let opened = press(
            &mut rt,
            Key::Command('m'),
            Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            },
        );
        assert!(matches!(rt.state.composer.picker, Some(Picker::Model { .. })));
        emit("composer.catalog.open", n, opened);
        for _ in 0..50 {
            rt.frame(FRAME);
        }
        let mut steps = Vec::new();
        for _ in 0..64 {
            steps.push(press(&mut rt, Key::Down, Mods::default()));
        }
        let down = emit_spread("composer.catalog.down", n, &mut steps).1;
        assert!(matches!(
            rt.state.composer.picker,
            Some(Picker::Model { selected: 64, .. })
        ));
        let mut search = Vec::new();
        for _ in 0..6 {
            let word = "model-0007";
            for c in word.chars() {
                search.push(press(&mut rt, Key::Text(c.to_string()), Mods::default()));
            }
            assert!(rt.find("model-provider-0/model-0007").is_some());
            assert!(rt.find("model-provider-0/model-0001").is_none());
            for _ in word.chars() {
                search.push(press(&mut rt, Key::Backspace, Mods::default()));
            }
        }
        let search = emit_spread("composer.catalog.search", n, &mut search).1;
        // Filter to a hundred matches and move beyond the first viewport.
        press(&mut rt, Key::Text("model-00".into()), Mods::default());
        steps.clear();
        for _ in 0..64 {
            steps.push(press(&mut rt, Key::Down, Mods::default()));
        }
        let filtered = emit_spread("composer.catalog.filtered_down", n, &mut steps).1;
        for _ in 0..120 {
            rt.frame(FRAME);
        }
        let (_, y) = rt.find("model-provider-2/model-0064").unwrap();
        let [_, top, _, height] = rt.presented("picker").unwrap().0;
        assert!((top..top + height).contains(&y));
        runs.push(opened.max(down).max(search).max(filtered));
    }
    assert!(
        runs.iter().min().unwrap() < &Duration::from_micros(8_333),
        "picker open and key p99 {runs:?}"
    );
}

/// Frames that build `page` again after a change each, and how many frames it draws in two seconds
/// of nothing changing after them.
fn page_frames(page: &str) -> (Vec<Duration>, usize) {
    let mut state = State::default();
    (ftll_ui::scenes::SCENES
        .iter()
        .find(|(n, _)| *n == page)
        .unwrap()
        .1)(&mut state);
    let mut rt = runtime(state);
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    rt.settle_all();
    if matches!(page, "machines-pair" | "ob-machines-pairing") {
        assert!(rt.find("pairing-qr").is_some(), "{page} shows a QR code");
    }
    let rebuilds = rt.stats.rebuilds;
    let frames = (0..60)
        .map(|_| {
            let started = Instant::now();
            rt.update(|_, _| {});
            rt.frame(FRAME);
            started.elapsed()
        })
        .collect();
    assert_eq!(
        rt.stats.rebuilds - rebuilds,
        60,
        "{page}: each change built the page again"
    );
    rt.settle_all();
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let drawn = (0..120).filter(|_| rt.frame(FRAME)).count();
    (frames, drawn)
}

/// The Settings pages added on 2026-12-15 (Worker tools, This Mac, Secrets, Updates): building one again
/// costs under 2 ms at p99, best of three runs, and each rests, drawing nothing while nothing
/// changes. Quiet, they took 0.16 to 0.19 ms at p50 and at most 0.48 ms at p99.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn the_new_settings_pages_build_within_2_ms_and_rest() {
    let _alone = budget_alone();
    for page in [
        "settings-worker-tools",
        "settings-this-mac",
        "settings-secrets",
        "settings-updates",
    ] {
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let (mut frames, drawn) = page_frames(page);
            assert_eq!(drawn, 0, "{page} draws while nothing changes");
            best = best.min(emit_spread(&format!("settings.{page}"), 1, &mut frames).1);
        }
        assert!(best < Duration::from_millis(2), "{page}: best p99 {best:?}");
    }
}

/// The Issues screen added on 2026-12-15: the list (a page holds at most `feedback::MAX_SHOWN`
/// issues) and an open issue build again under 2 ms at p99, best of three runs, and rest. Quiet,
/// they took 0.29 to 0.40 ms at p50 and at most 0.88 ms at p99.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn the_issues_screen_builds_within_2_ms_and_rests() {
    let _alone = budget_alone();
    for page in ["fleet-issues", "fleet-issues-page"] {
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let (mut frames, drawn) = page_frames(page);
            assert_eq!(drawn, 0, "{page} draws while nothing changes");
            best = best.min(emit_spread(&format!("issues.{page}"), 1, &mut frames).1);
        }
        assert!(best < Duration::from_millis(2), "{page}: best p99 {best:?}");
    }
}

/// Rebuilding a pairing dialog must reuse the QR drawing as its countdown changes.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::"
)]
fn the_pairing_dialogs_build_within_budget_and_rest() {
    let _alone = budget_alone();
    for (page, budget) in [("machines-pair", 2.0), ("ob-machines-pairing", 0.5)] {
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let (mut frames, drawn) = page_frames(page);
            assert_eq!(drawn, 0, "{page} draws while nothing changes");
            best = best.min(emit_spread(&format!("pairing.{page}"), 1, &mut frames).1);
        }
        assert!(
            best < Duration::from_secs_f64(budget / 1e3),
            "{page}: best p99 {best:?}"
        );
    }
}

/// The commander, the app watching it and 48 satellites. Every link carries enough traffic in
/// both directions to reach the map's particle cap.
fn busy_fleet_map() -> Runtime<State> {
    use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer, Rate};
    use ftll_protocol::machine::Route;
    use ftll_ui::fleet::map;

    let mut rt = paper::window(|state| {
        map::scenes::one(state);
        let fleet = state.store.fleet.as_mut().unwrap();
        let mut peers = vec![Peer::Viewer];
        for i in 0..48 {
            let mut satellite = fleet.machines[0].clone();
            let name = format!("busy-{i:02}");
            satellite.machine.id = name.as_str().into();
            satellite.machine.name = name;
            satellite.machine.route = Some(Route::Direct);
            peers.push(Peer::Machine(satellite.machine.id.clone()));
            fleet.machines.push(satellite);
        }
        let links = peers
            .into_iter()
            .map(|peer| LinkFlow {
                peer,
                route: Some(Route::Direct),
                rtt_ms: Some(20),
                rates: FlowKind::ALL
                    .map(|kind| Rate {
                        kind,
                        out_bytes: 200_000_000,
                        in_bytes: 200_000_000,
                        out_messages: 10_000,
                        in_messages: 10_000,
                    })
                    .into(),
            })
            .collect();
        state.apply(Update::Stream {
            topic: Topic::Flows,
            item: StreamItem::Flows(Box::new(Flows { at: 1, links })),
        });
    });
    for _ in 0..60 {
        rt.frame(MAP_FRAME);
    }
    assert_eq!(map::placed(&rt.state, [WINDOW.0 / 2., WINDOW.1 / 2.]).len(), 50);
    assert!(rt.find("map-node-you").is_some());
    assert!(rt.find("map-traffic").is_some());
    rt
}

/// The map wakes at 60 Hz while traffic flows.
const MAP_FRAME: f64 = 1.0 / 60.0;

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::the_fleet_map_ -- --nocapture --test-threads=1"
)]
fn the_fleet_map_moves_its_dots_within_2_ms_without_rebuilding_the_page() {
    use ftll_ui::fleet::map::MAX_PARTICLES;
    let _alone = budget_alone();
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let mut rt = busy_fleet_map();
        let hub = rt.presented("map-construct").expect("Construct at the hub");
        assert!(hub.1 > 0.);
        let before: Vec<_> = rt.instances.iter().map(|i| i.rect).collect();
        let rebuilds = rt.stats.rebuilds;
        let mut frames = Vec::with_capacity(240);
        for _ in 0..240 {
            // The live canvas asks for a timed wake. Runtime::frame returns whether
            // continuous animation is active, which can be false even as the dots move.
            assert!(
                rt.next_wake()
                    .is_some_and(|d| d <= Duration::from_secs_f64(MAP_FRAME))
            );
            let clock = rt.state.fleet.map.clock;
            let started = Instant::now();
            rt.frame(MAP_FRAME);
            frames.push(started.elapsed());
            assert!(rt.state.fleet.map.clock > clock, "the traffic clock advanced");
        }
        assert_eq!(rt.stats.rebuilds, rebuilds, "only the canvas needs to change");
        assert_eq!(rt.presented("map-construct"), Some(hub));
        let moved = rt
            .instances
            .iter()
            .zip(before)
            .filter(|(i, rect)| i.rect != *rect)
            .count();
        assert!(moved >= MAX_PARTICLES, "only {moved} instances moved");
        best = best.min(emit_spread("map.flowing_frame", MAX_PARTICLES, &mut frames).1);
    }
    assert!(best < Duration::from_millis(2), "fleet map best p99 {best:?}");
}

#[test]
fn the_fleet_map_rests_without_traffic_and_off_screen() {
    let mut quiet = State::default();
    ftll_ui::fleet::map::scenes::quiet(&mut quiet);
    let mut away = busy_fleet_map();
    away.update(|s, _| s.fleet_tab(ftll_ui::fleet::Tab::Machines));
    for (name, mut rt, visible) in [("quiet", runtime(quiet), true), ("off screen", away, false)] {
        for _ in 0..60 {
            rt.frame(MAP_FRAME);
        }
        rt.settle_all();
        rt.frame(MAP_FRAME);
        assert_eq!(rt.find("fleet-map").is_some(), visible, "{name}");
        assert!(rt.find("map-traffic").is_none());
        let rebuilds = rt.stats.rebuilds;
        let clock = rt.state.fleet.map.clock;
        for _ in 0..120 {
            assert_eq!(rt.next_wake(), None, "{name} scheduled a wake");
            assert!(!rt.frame(MAP_FRAME), "{name} is animating");
            assert_eq!(rt.state.fleet.map.clock, clock, "{name} advanced the clock");
        }
        assert_eq!(rt.stats.rebuilds, rebuilds, "{name} rebuilt");
    }
}
