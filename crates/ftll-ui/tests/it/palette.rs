//! The palette's budgets, release only: it opens in one frame over 10,000 threads, and a
//! keystroke filters them in under a millisecond.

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
    for typed in ["m", "mi", "mig", "migr", "migration", "fxsq", "stream rep", "zzz"] {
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
    let mut state = State::default();
    state.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            default_runtime_mode: Default::default(),
            projects: vec![Project {
                trust: Default::default(),
                id: "p".into(),
                name: "ftll".into(),
                path: "/src/ftll".into(),
                created_at: 0,
                sidebar: Default::default(),
                checkouts: Vec::new(),
            }],
            threads: (0..ITEMS)
                .map(|n| Thread {
                    runtime_mode: Default::default(),
                    grants: Vec::new(),
                    project_config: true,
                    id: format!("t{n}").as_str().into(),
                    project: "p".into(),
                    title: title(n),
                    backend: "opencode".into(),
                    model: None,
                    variant: None,
                    mode: Default::default(),
                    status: Default::default(),
                    created_at: 0,
                    updated_at: n as i64,
                    workspace: None,
                    pr: None,
                    sidebar: Default::default(),
                    machine: None,
                })
                .collect(),
        }),
    });
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, ftll_ui::view, (1180.0, 760.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    // Opening: the items, the index and the first rows, in the key's own handler; the frame
    // that follows draws it. (That frame's time is the window's: over 10,000 threads the
    // sidebar draws every row, whatever overlay opens.)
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
    let open = timed(&mut rt, |s, tx| s.open_palette(tx));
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
