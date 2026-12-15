//! The commander's runtime benchmarks (Q2): a Board of 10,000 tasks (`docs/COMMANDER.md` §3.3),
//! read one page at a time as the app's Board tab asks for it and as every change asks for it
//! again for each watcher. Each metric prints one JSON line with the load average. Release only:
//!
//! `cargo test --release -p ftll-commander --test it perf:: -- --nocapture`

use std::time::{Duration, Instant};

use ftll_commander::hub::board::{self, Op, Who};
use ftll_commander::{Core, Error};
use ftll_protocol::hub::board::{BoardView, PostKind, Sort, Tab, TaskStatus};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{Event, Project, ProjectId, RequestId, Seq};

const PROJECT: &str = "p-app";
const TASKS: u64 = 10_000;
const POSTS: u64 = 2_000;
const LABELS: u64 = 40;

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

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// A commander holding `PROJECT` with a Board of `TASKS` tasks and `POSTS` posts.
fn board() -> (tempfile::TempDir, Core) {
    board_of(TASKS, POSTS)
}

/// A commander holding `PROJECT` with a Board of `tasks` tasks and `posts` posts: priorities 0 to
/// 3, two or three of `LABELS` labels each, a tenth done, a tenth cancelled, some depending on an
/// earlier one.
fn board_of(tasks: u64, posts: u64) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let mut origin = ftll_store::Store::open_in_memory(&[]).unwrap();
    let registered = core
        .register(
            Registration {
                machine: "sat-1".into(),
                log: origin.log().clone(),
                os: "bench".into(),
                arch: "bench".into(),
                software: "ftll bench".into(),
                load: Load::default(),
                backend: None,
                labels: Vec::new(),
                fleet: None,
            },
            "sat-1".into(),
            1,
        )
        .unwrap();
    origin
        .append_events(vec![Event::ProjectAdded {
            project: Project {
                id: PROJECT.into(),
                name: "app".into(),
                path: "/app".into(),
                created_at: 1,
                sidebar: Default::default(),
                checkouts: Vec::new(),
                trust: Default::default(),
                git: None,
                remote: None,
                repo: None,
            },
        }])
        .unwrap();
    let records = origin.log_after(Seq(0), usize::MAX).unwrap();
    match core.ingest(origin.log(), registered.generation, records) {
        Ok(_) | Err(Error::Crashed) => {}
        Err(error) => panic!("ingest failed: {error}"),
    }
    let project: ProjectId = PROJECT.into();
    let mut request = 0u64;
    let mut apply = |core: &mut Core, op: Op| {
        request += 1;
        board::apply(core, &RequestId(format!("r{request}")), &Who::User, &project, op)
    };
    for n in 0..tasks {
        apply(
            &mut core,
            Op::Create {
                title: format!("Task {n}: make part {} faster", n % 97),
                body: "What to do, and why.".into(),
                priority: Some((n % 4) as u8),
                labels: (0..2 + n % 2)
                    .map(|k| format!("label-{}", (n * 7 + k * 13) % LABELS))
                    .collect(),
                depends_on: if n % 9 == 0 && n > 0 { vec![n] } else { Vec::new() },
                artifacts: Vec::new(),
            },
        )
        .expect("a task");
    }
    for n in (1..=tasks).step_by(10) {
        // A task with an open blocker can't be done; those stay to do.
        let _ = apply(
            &mut core,
            Op::SetStatus {
                seq: n,
                status: TaskStatus::Cancelled,
            },
        );
        let _ = apply(
            &mut core,
            Op::SetStatus {
                seq: n + 1,
                status: TaskStatus::Done,
            },
        );
    }
    for n in 0..posts {
        apply(
            &mut core,
            Op::Post {
                channel: Some(format!("channel-{}", n % 5)),
                kind: PostKind::Note,
                body: format!("Note {n}"),
                task: None,
                mentions: Vec::new(),
                answers: None,
            },
        )
        .expect("a post");
    }
    (dir, core)
}

fn view(tab: Tab) -> BoardView {
    BoardView {
        project: PROJECT.into(),
        tab,
        labels: Vec::new(),
        status: None,
        sort: Sort::default(),
        channel: None,
        offset: 0,
        limit: 50,
        open: None,
    }
}

/// Every page the Board tab can ask for, each read the way a watcher's page is after a change,
/// best of five: under 5 ms each over 10,000 tasks.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-commander --test it perf:: -- --nocapture"
)]
fn a_board_page_over_ten_thousand_tasks_reads_in_under_5_ms() {
    let (_dir, core) = board();
    let views: Vec<(&str, BoardView)> = vec![
        ("tasks.priority", view(Tab::Tasks)),
        (
            "tasks.newest",
            BoardView {
                sort: Sort::Newest,
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.updated",
            BoardView {
                sort: Sort::Updated,
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.todo",
            BoardView {
                status: Some(TaskStatus::Todo),
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.label",
            BoardView {
                labels: vec!["label-3".into()],
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.two_labels",
            BoardView {
                labels: vec!["label-3".into(), "label-16".into()],
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.last_page",
            BoardView {
                offset: 9_950,
                ..view(Tab::Tasks)
            },
        ),
        (
            "tasks.open",
            BoardView {
                open: Some(5_000),
                ..view(Tab::Tasks)
            },
        ),
        ("posts", view(Tab::Posts)),
        (
            "posts.channel",
            BoardView {
                channel: Some("channel-2".into()),
                ..view(Tab::Posts)
            },
        ),
    ];
    let mut over = Vec::new();
    for (name, view) in views {
        let mut page = None;
        let best = (0..5)
            .map(|_| {
                let started = Instant::now();
                page = Some(board::view::page(&core, &view).unwrap());
                started.elapsed()
            })
            .min()
            .unwrap();
        let page = page.unwrap();
        assert!(
            !page.tasks.is_empty() || !page.posts.is_empty(),
            "{name}: the page holds rows"
        );
        println!(
            "{}",
            serde_json::json!({
                "bench": "commander", "metric": format!("board.page.{name}"), "n": TASKS,
                "ms": ms(best), "total": page.total, "load": load(),
            })
        );
        if best >= Duration::from_millis(5) {
            over.push(format!("{name}: {best:?}"));
        }
    }
    assert!(over.is_empty(), "pages over 5 ms: {}", over.join(", "));
}

/// The page's reads, rewritten for speed (Q2), read what the plain queries read: for every status,
/// one and two labels, each sort and a deep offset, the same tasks in the same order, the same
/// total and the same label counts in the same order, against the queries the Board shipped with.
#[test]
fn every_board_page_reads_what_the_plain_queries_read() {
    let (dir, core) = board_of(600, 0);
    let conn = rusqlite::Connection::open(dir.path().join("commander.sqlite")).unwrap();
    // Populate the two active statuses and give a few tasks with tied priorities a rare label.
    conn.execute_batch(
        "UPDATE board_tasks SET status = 'in_progress' WHERE seq % 40 = 3;
         UPDATE board_tasks SET status = 'in_review' WHERE seq % 40 = 4;
         INSERT INTO board_labels SELECT project, seq, 'rare' FROM board_tasks WHERE seq % 53 = 0;",
    )
    .unwrap();
    let plain = |view: &BoardView| -> (Vec<u64>, u32, Vec<(String, u32)>) {
        let mut filter = String::from("t.project = ?1");
        let mut values: Vec<rusqlite::types::Value> = vec![PROJECT.to_owned().into()];
        if let Some(status) = view.status {
            values.push(status.name().to_owned().into());
            filter.push_str(&format!(" AND t.status = ?{}", values.len()));
        }
        for label in &view.labels {
            values.push(label.clone().into());
            filter.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM board_labels l WHERE l.project = t.project AND l.seq = t.seq AND l.label = ?{})",
                values.len()
            ));
        }
        let order = match view.sort {
            Sort::Priority => "(t.status IN ('done', 'cancelled')), t.priority, t.seq",
            Sort::Newest => "t.seq DESC",
            Sort::Updated => "t.updated DESC, t.seq DESC",
        };
        let params = rusqlite::params_from_iter(values.iter());
        let total: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM board_tasks t WHERE {filter}"),
                params,
                |r| r.get(0),
            )
            .unwrap();
        let seqs: Vec<u64> = conn
            .prepare(&format!(
                "SELECT t.seq FROM board_tasks t WHERE {filter} ORDER BY {order} LIMIT {} OFFSET {}",
                view.limit, view.offset
            ))
            .unwrap()
            .query_map(rusqlite::params_from_iter(values.iter()), |r| r.get::<_, i64>(0))
            .unwrap()
            .map(|seq| seq.unwrap() as u64)
            .collect();
        let facets: Vec<(String, u32)> = conn
            .prepare(&format!(
                "SELECT f.label, count(*) FROM board_labels f JOIN board_tasks t ON t.project = f.project AND t.seq = f.seq
                  WHERE {filter} GROUP BY f.label ORDER BY count(*) DESC, f.label LIMIT 50"
            ))
            .unwrap()
            .query_map(rusqlite::params_from_iter(values.iter()), |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? as u32))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        (seqs, total as u32, facets)
    };
    let mut views = Vec::new();
    for status in std::iter::once(None).chain(TaskStatus::ALL.map(Some)) {
        for labels in [
            vec![],
            vec!["rare".to_owned()],
            vec!["label-3".to_owned()],
            vec!["label-3".to_owned(), "label-16".to_owned()],
        ] {
            for sort in Sort::ALL {
                for offset in [0, 5, 420, 520] {
                    views.push(BoardView {
                        status,
                        labels: labels.clone(),
                        sort,
                        offset,
                        ..view(Tab::Tasks)
                    });
                }
            }
        }
    }
    for view in views {
        let page = board::view::page(&core, &view).unwrap();
        let (seqs, total, facets) = plain(&view);
        let got: Vec<u64> = page.tasks.iter().map(|t| t.seq).collect();
        assert_eq!(got, seqs, "tasks of {view:?}");
        assert_eq!(page.total, total, "total of {view:?}");
        let mut labels: Vec<(String, u32)> = page.labels.iter().map(|f| (f.label.clone(), f.count)).collect();
        // A chosen label the filters leave no task of shows at zero, after the counts.
        labels.retain(|(label, n)| *n > 0 || !view.labels.contains(label));
        assert_eq!(labels, facets, "label counts of {view:?}");
    }
}

/// A commander with 20 projects, each a swarm with a long history: 5,000 runs' usage, 5,000 wakes
/// and 10,000 inbox events, the wakes each holding two of them. Returns it and the clock.
fn swarms() -> (tempfile::TempDir, Core, i64) {
    use ftll_commander::hub;
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let mut origin = ftll_store::Store::open_in_memory(&[]).unwrap();
    let registered = core
        .register(
            Registration {
                machine: "sat-1".into(),
                log: origin.log().clone(),
                os: "bench".into(),
                arch: "bench".into(),
                software: "ftll bench".into(),
                load: Load::default(),
                backend: None,
                labels: Vec::new(),
                fleet: None,
            },
            "sat-1".into(),
            1,
        )
        .unwrap();
    let projects: Vec<String> = (0..20).map(|p| format!("p-{p}")).collect();
    origin
        .append_events(
            projects
                .iter()
                .map(|id| Event::ProjectAdded {
                    project: Project {
                        id: id.as_str().into(),
                        name: id.clone(),
                        path: format!("/{id}"),
                        created_at: 1,
                        sidebar: Default::default(),
                        checkouts: Vec::new(),
                        trust: Default::default(),
                        git: None,
                        remote: None,
                        repo: None,
                    },
                })
                .collect(),
        )
        .unwrap();
    let records = origin.log_after(Seq(0), usize::MAX).unwrap();
    match core.ingest(origin.log(), registered.generation, records) {
        Ok(_) | Err(Error::Crashed) => {}
        Err(error) => panic!("ingest failed: {error}"),
    }
    let now = 1_800_000_000_000i64;
    for id in &projects {
        let enable = ftll_protocol::hub::Command::Enable {
            project: id.as_str().into(),
            goal: Some("Ship".into()),
            machine: None,
        };
        hub::apply(&mut core, &RequestId(format!("enable-{id}")), enable, now).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(dir.path().join("commander.sqlite")).unwrap();
        conn.execute_batch("BEGIN").unwrap();
        for id in &projects {
            for n in 0..5_000i64 {
                let at = now - n * 60_000;
                conn.execute(
                    "INSERT INTO hub_usage (run, project, role, input, output, cost, at) VALUES (?1, ?2, ?3, 1000, 200, 0.01, ?4)",
                    rusqlite::params![format!("{id}-r{n}"), id, ["pm", "worker", "dream"][(n % 3) as usize], at],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO hub_wakes (project, at, sources, events, churn, text, state) VALUES (?1, ?2, '[]', 2, 0, 'wake', 'done')",
                    rusqlite::params![id, at],
                )
                .unwrap();
                let wake = conn.last_insert_rowid();
                for k in 0..2 {
                    conn.execute(
                        "INSERT INTO hub_inbox (project, kind, summary, at, wake) VALUES (?1, ?2, 'done', ?3, ?4)",
                        rusqlite::params![id, ["thread_completed", "thread_failed"][k], at, wake],
                    )
                    .unwrap();
                }
            }
        }
        conn.execute_batch("COMMIT").unwrap();
    }
    (dir, core, now)
}

/// Every hub as a client's `subscribe_hub` reads it again after a change, under the commander's
/// lock, over 20 swarms with a long history each: best of five under 50 ms. It was 2.2 to 3.5 s
/// (2026-12-11): the summaries of each shown wake read the whole inbox, every project's;
/// then 53 ms, the overview's usage, day and dream counts reading history (hub step 3: 16 ms).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-commander --test it perf:: -- --nocapture"
)]
fn a_hub_snapshot_over_twenty_long_lived_swarms_reads_in_under_50_ms() {
    let (_dir, core, now) = swarms();
    let mut hubs = None;
    let best = (0..5)
        .map(|_| {
            let started = Instant::now();
            hubs = Some(ftll_commander::hub::snapshot(&core, now).unwrap());
            started.elapsed()
        })
        .min()
        .unwrap();
    let hubs = hubs.unwrap();
    assert_eq!(hubs.hubs.len(), 20, "every swarm is in the snapshot");
    println!(
        "{}",
        serde_json::json!({
            "bench": "commander", "metric": "hub.snapshot", "swarms": 20, "ms": ms(best), "load": load(),
        })
    );
    assert!(best < Duration::from_millis(50), "a hub snapshot took {best:?}");
}
