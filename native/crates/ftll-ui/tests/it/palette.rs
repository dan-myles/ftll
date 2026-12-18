//! The palette's budgets, release only: it opens in one frame over 10,000 threads, and over
//! 50,000 after the shell changed, and a keystroke filters them in under a millisecond.

use std::time::{Duration, Instant};

use ftll_client::{Topic, Update};
use ftll_protocol::{Project, Seq, ShellSnapshot, StreamItem, Thread};
use ftll_ui::app::{self, State};
use ftll_ui::palette::index::{Index, fold_into};
use rune::{Env, Runtime};

const ITEMS: usize = 10_000;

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

/// A title of four to seven words, different for each `n`.
fn title(n: usize) -> String {
    let len = 4 + n % 4;
    (0..len)
        .map(|i| WORDS[(n * 7 + i * 13 + n / 31) % WORDS.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

/// A state holding `threads` threads in one project.
fn shell(threads: usize) -> State {
    let mut state = State::default();
    state.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            projects: vec![Project {
                trust: Default::default(),
                id: "p".into(),
                name: "ftll".into(),
                path: "/src/ftll".into(),
                created_at: 0,
                sidebar: Default::default(),
                checkouts: Vec::new(),
                git: None,
                remote: None,
                repo: None,
            }],
            threads: (0..threads)
                .map(|n| Thread {
                    group: None,
                    runtime_mode: Default::default(),
                    grants: Vec::new(),
                    project_config: true,
                    id: format!("t{n}").as_str().into(),
                    project: "p".into(),
                    title: title(n),
                    backend: "opencode".into(),
                    model: None,
                    variant: None,
                    status: Default::default(),
                    created_at: 0,
                    updated_at: n as i64,
                    workspace: None,
                    pr: None,
                    issue: None,
                    sidebar: Default::default(),
                    machine: None,
                    resume_at: None,
                    login: Default::default(),
                    activity: None,
                    forked_from: None,
                })
                .collect(),
        }),
    });
    state
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it palette::"
)]
fn a_keystroke_filters_ten_thousand_items_in_under_a_millisecond() {
    let mut index = Index::default();
    for n in 0..ITEMS {
        index.push(&title(n), "ftll", 0);
    }
    let mut out = Vec::with_capacity(ITEMS);
    let mut query = Vec::new();
    for typed in [
        "m",
        "mi",
        "mig",
        "migr",
        "migration",
        "fxsq",
        "stream rep",
        "zzz",
        "ftll",
    ] {
        query.clear();
        fold_into(&mut query, typed);
        // The best of a few runs: the budget is the work, not the machine's other load.
        let best = (0..5)
            .map(|_| {
                let at = Instant::now();
                index.search(&query, &mut out);
                at.elapsed()
            })
            .min()
            .unwrap();
        assert!(best < Duration::from_millis(1), "“{typed}” took {best:?}");
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it palette::"
)]
fn the_palette_opens_in_one_frame_over_ten_thousand_threads() {
    let state = shell(ITEMS);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, ftll_ui::view, (1180.0, 760.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    // Time the handler with the shell already indexed. The following frame draws the rows.
    let timed = |rt: &mut Runtime<State>, f: fn(&mut State, &mut rune::Tx)| {
        let took = std::sync::Arc::new(std::sync::Mutex::new(Duration::ZERO));
        let out = took.clone();
        rt.update(move |s: &mut State, tx| {
            let at = Instant::now();
            f(s, tx);
            *out.lock().unwrap() = at.elapsed();
        });
        rt.frame(1.0 / 60.0);
        *took.lock().unwrap()
    };
    // What ⌘K runs, guard included: a sheet that holds the screen keeps the palette shut.
    let open = timed(&mut rt, |s, tx| s.toggle_palette(tx));
    assert!(
        rt.find("palette-query").is_some(),
        "drawn in the frame that opened it"
    );
    assert!(open < Duration::from_millis(4), "opening took {open:?}");
    // A keystroke: the rows for the new query, before the frame draws them.
    let typed = timed(&mut rt, |s, _| {
        s.palette.query = rune::TextEdit::new("mig");
        ftll_ui::palette::poll(s);
    });
    assert!(!rt.state.palette.shown.is_empty());
    assert!(typed < Duration::from_millis(1), "a keystroke took {typed:?}");
    eprintln!("open {open:?}, keystroke {typed:?}");
}

/// Open over 50,000 threads after a status change, from the key to the frame that draws it.
/// Keeping the index warm leaves room for the GPU in a 120 Hz frame. It was 10.5 to
/// 17 ms (2026-12-10): a scan of the projects twice per thread, a key made per item to check
/// the recents, every project name copied per thread, and folding case a character at a time.
/// The best of three opens, each after a thread's status changed.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it palette::"
)]
fn the_palette_opens_in_one_frame_over_fifty_thousand_threads_after_a_change() {
    const THREADS: usize = 50_000;
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut state = shell(THREADS);
    // The window remembers picks across launches. These threads are near the end of the list.
    state.palette.recents = (1..=ftll_ui::keys::RECENTS)
        .map(|n| format!("thread:t{}", THREADS - n))
        .collect();
    let mut rt = Runtime::new(state, ftll_ui::view, (1440.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    let best = (0..3u64)
        .map(|n| {
            let change = Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(ftll_protocol::EventRecord {
                    seq: Seq(2 + n),
                    at: 0,
                    event: ftll_protocol::Event::ThreadStatusChanged {
                        activity: None,
                        thread: format!("t{}", n * 997).as_str().into(),
                        status: ftll_protocol::ThreadStatus::Running,
                    },
                }),
            };
            rt.update(move |s, _| s.apply(change));
            rt.frame(1.0 / 60.0);
            let started = Instant::now();
            rt.update(|s, tx| s.toggle_palette(tx));
            rt.frame(1.0 / 60.0);
            let took = started.elapsed();
            assert!(
                rt.find("palette-query").is_some(),
                "drawn in the frame that opened it"
            );
            assert_eq!(rt.state.palette.indexed_threads(), THREADS);
            let copies = rt
                .state
                .palette
                .items
                .iter()
                .filter(|item| matches!(item.pick, ftll_ui::palette::Pick::Thread(_)))
                .count();
            assert_eq!(copies, ftll_ui::keys::RECENTS + 8, "recent and opening threads");
            eprintln!("{copies} thread rows for {THREADS} indexed threads");
            rt.update(|s, _| s.close_palette());
            rt.frame(1.0 / 60.0);
            took
        })
        .min()
        .unwrap();
    eprintln!("open over {THREADS} threads after a change: {best:?}");
    assert!(best < Duration::from_micros(8_333), "opening took {best:?}");
}
