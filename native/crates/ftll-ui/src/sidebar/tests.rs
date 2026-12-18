//! The sidebar driven like a user: keys, presses, right-clicks and drags on a headless runtime.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{
    Command, Event, EventRecord, Placement, Project, Reply, RequestId, SearchHit, Seq, Shelf, ShellSnapshot,
    StreamItem, Thread, ThreadId, ThreadStatus,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::{scenes, theme, view};

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    /// What was sent, but for the composer's catalog fetches (models and slash commands) that
    /// opening a project's thread starts: they aren't the sidebar's.
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.lock().unwrap())
            .into_iter()
            .filter(|command| {
                !matches!(
                    command,
                    Command::ModelList { .. }
                        | Command::SlashCommandList { .. }
                        // Usage limits (U6)
                        | Command::UsageLimits { .. }
                )
            })
            .collect()
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    // Tall enough that every fixture row shows above the pinned folds.
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    recorder.take();
    (rt, recorder)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    frame(rt);
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}

fn command(c: char) -> (Key, Mods) {
    (
        Key::Command(c),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    )
}

#[test]
fn f2_renames_the_open_thread_in_place_and_return_saves_it() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-idle");
    recorder.take();
    key(&mut rt, Key::Function(2), Mods::default());
    assert!(rt.find("rename").is_some(), "the title became a field");
    key(&mut rt, Key::Text("Protocol modules".into()), Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        recorder.take(),
        [Command::ThreadRename {
            thread: "t-idle".into(),
            title: "Protocol modules".into(),
        }],
        "typing replaced the selected title"
    );
    assert!(rt.find("rename").is_none());

    key(&mut rt, Key::Function(2), Mods::default());
    key(&mut rt, Key::Text("never mind".into()), Mods::default());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("rename").is_none());
    assert!(recorder.take().is_empty(), "Escape keeps the old title");
}

#[test]
fn rename_sheet_keeps_its_target_and_rejects_an_empty_title() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-idle");
    recorder.take();
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-rename");
    assert_eq!(
        field_text(&rt, "thread-name").as_deref(),
        Some("Hero image variants")
    );
    key(&mut rt, Key::Text("  ".into()), Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("rename-thread").is_some());
    assert!(recorder.take().is_empty());
    key(&mut rt, Key::Text("New header".into()), Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        recorder.take(),
        [Command::ThreadRename {
            thread: "t-hero".into(),
            title: "New header".into()
        }]
    );
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-rename");
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("rename-thread").is_none());
    assert!(recorder.take().is_empty());
}

fn placed(rt: &mut Runtime<State>, request: &str, before: Placement, after: Placement) {
    let revision = 7;
    let request = RequestId::from(request);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: request.clone(),
            reply: Reply::Placed {
                before,
                after,
                revision,
            },
        });
    });
    frame(rt);
}

const ACTIVE: Placement = Placement {
    shelf: Shelf::Active,
    rank: Some(4),
};
const ARCHIVED: Placement = Placement {
    shelf: Shelf::Archived,
    rank: None,
};

fn restore() -> Command {
    Command::ThreadRestore {
        thread: "t-hero".into(),
        place: ACTIVE,
        revision: 7,
    }
}

#[test]
fn archiving_from_the_menu_shows_a_toast_whose_undo_restores_the_place_it_reported() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    let (shortcut, mods) = command('e');
    key(&mut rt, shortcut, mods);
    assert!(rt.find("archive-thread").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(recorder.take().is_empty());
    let (x, y) = rt.find("thread-t-hero").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    assert!(rt.find("context-menu").is_some(), "right-click opens the menu");
    press(&mut rt, "menu-archive");
    assert!(rt.find("archive-thread").is_some());
    assert!(recorder.take().is_empty(), "archive requires confirmation");
    press(&mut rt, "archive-cancel");
    assert!(recorder.take().is_empty());
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-archive");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("context-menu").is_none());
    let archive = Command::ThreadShelve {
        thread: "t-hero".into(),
        shelf: Shelf::Archived,
    };
    assert_eq!(recorder.take(), std::slice::from_ref(&archive));
    assert!(rt.find("toast").is_some());

    assert_eq!(
        field_text(&rt, "archive-status").as_deref(),
        Some("Archiving thread…")
    );
    placed(&mut rt, "r1", ACTIVE, ARCHIVED);
    assert_eq!(
        field_text(&rt, "archive-status").as_deref(),
        Some("Thread archived")
    );
    assert_eq!(
        field_text(&rt, "archive-title").unwrap(),
        rt.state.sidebar_thread(&"t-hero".into()).unwrap().title
    );
    let (k, mods) = command('z');
    key(&mut rt, k.clone(), mods);
    assert_eq!(
        recorder.take(),
        [restore()],
        "the drag rank comes back with the shelf"
    );
    assert!(rt.find("toast").is_none());
    key(&mut rt, k, mods);
    assert!(recorder.take().is_empty(), "one undo per toast");
}

#[test]
fn an_undo_pressed_before_the_change_is_answered_waits_for_the_answer() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-archive");
    press(&mut rt, "archive-go");
    recorder.take();
    let (k, mods) = command('z');
    key(&mut rt, k, mods);
    assert!(
        recorder.take().is_empty(),
        "nothing can be undone before the archive is answered"
    );
    placed(&mut rt, "r1", ACTIVE, ARCHIVED);
    assert_eq!(recorder.take(), [restore()], "it goes out once the archive is in");
    assert!(rt.find("toast").is_none());
}

#[test]
fn the_undo_toast_leaves_after_five_seconds() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-archive");
    press(&mut rt, "archive-go");
    recorder.take();
    for _ in 0..=(60.0 * crate::sidebar::TOAST_SECONDS) as usize {
        frame(&mut rt);
    }
    assert!(rt.find("toast").is_none());
}

#[test]
fn snooze_opens_its_presets_and_a_preset_snoozes() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-idle");
    press(&mut rt, "menu-snooze");
    assert!(
        rt.find("context-menu").is_some(),
        "the menu stays open on its presets"
    );
    press(&mut rt, "snooze-forever");
    assert_eq!(
        recorder.take(),
        [Command::ThreadShelve {
            thread: "t-idle".into(),
            shelf: Shelf::Snoozed { until: None },
        }]
    );
    assert!(rt.find("context-menu").is_none());
}

#[test]
fn marking_the_open_thread_unread_keeps_it_unread_until_it_is_opened_again() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-idle");
    recorder.take();
    press(&mut rt, "thread-menu-t-idle");
    press(&mut rt, "menu-unread");
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkUnread {
            thread: "t-idle".into()
        }]
    );
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(500),
                at: 500,
                event: Event::ThreadUnreadSet {
                    thread: "t-idle".into(),
                    unread: true,
                },
            }),
        });
    });
    frame(&mut rt);
    frame(&mut rt);
    assert!(
        recorder.take().is_empty(),
        "the open thread isn't marked read straight back"
    );
    press(&mut rt, "thread-t-copy");
    recorder.take();
    press(&mut rt, "thread-t-idle");
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkRead {
            thread: "t-idle".into(),
            through: 0,
        }],
        "opening it again reads it"
    );
}

#[test]
fn a_thread_deleted_elsewhere_closes_here() {
    let (mut rt, _) = runtime(scenes::streaming);
    let open = rt.state.selected.clone().unwrap();
    assert!(rt.state.thread().is_some());
    let deleted = EventRecord {
        seq: Seq(10_000),
        at: 10_000,
        event: Event::ThreadDeleted { thread: open.clone() },
    };
    let shell = deleted.clone();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(shell.clone()),
        });
    });
    frame(&mut rt);
    assert_eq!(rt.state.selected, None);
    assert!(
        !rt.state.store.threads.contains_key(&open),
        "its transcript is dropped"
    );
    assert!(rt.state.composer.draft.text.is_empty());
}

#[test]
fn streaming_text_into_the_open_thread_never_rebuilds_the_sidebar() {
    let (mut rt, _) = runtime(scenes::streaming);
    frame(&mut rt);
    let open = rt.state.selected.clone().unwrap();
    let reply = rt
        .state
        .thread()
        .unwrap()
        .items
        .iter()
        .rev()
        .find(|i| matches!(i.body, ftll_protocol::TurnItemBody::AssistantMessage { .. }))
        .unwrap()
        .id
        .clone();
    let before = crate::sidebar::BUILDS.with(std::cell::Cell::get);
    for n in 0..10 {
        let (thread, item) = (open.clone(), reply.clone());
        rt.update(move |s: &mut State, _| {
            s.apply(Update::Stream {
                topic: Topic::Thread(thread.clone()),
                item: StreamItem::Event(EventRecord {
                    seq: Seq(1_000 + n),
                    at: 1_000,
                    event: Event::ItemTextAppended {
                        thread: thread.clone(),
                        item: item.clone(),
                        text: " more".into(),
                    },
                }),
            });
        });
        frame(&mut rt);
    }
    assert_eq!(crate::sidebar::BUILDS.with(std::cell::Cell::get), before);
    assert!(
        matches!(&rt.state.thread().unwrap().items.iter().find(|i| i.id == reply).unwrap().body,
            ftll_protocol::TurnItemBody::AssistantMessage { text, .. } if text.ends_with("more")),
        "the deltas did land"
    );
}

#[test]
fn regenerate_and_fork_are_hidden_where_the_backend_cannot_do_them() {
    let (mut rt, _) = runtime(|s: &mut State| {
        scenes::sidebar_statuses(s);
        for thread in &mut s.store.shell.threads {
            thread.sidebar.can = ftll_protocol::Abilities::default();
        }
    });
    press(&mut rt, "thread-menu-t-idle");
    assert!(rt.find("menu-rename").is_some());
    assert!(rt.find("menu-regenerate").is_none());
    assert!(rt.find("menu-fork").is_none());
}

#[test]
fn dragging_a_row_down_two_places_reorders_its_section() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    let (x, y) = rt.find("thread-t-run").unwrap();
    let travel = 2.0 * crate::sidebar::threads::ROW_HEIGHT;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1..=6 {
        rt.pointer_move(x, y + travel * step as f32 / 6.0);
        frame(&mut rt);
    }
    assert!(rt.find("drop-line").is_some(), "the landing place shows");
    rt.pointer_up(x, y + travel);
    frame(&mut rt);
    let ids = |list: &[&str]| list.iter().map(|id| ThreadId::from(*id)).collect::<Vec<_>>();
    assert_eq!(
        recorder.take(),
        [Command::ThreadReorder {
            // The section is ftll's active threads, newest first: t-run moves below two.
            threads: ids(&[
                "t-approve",
                "t-input",
                "t-run",
                "t-fail",
                "t-unread",
                "t-stop",
                "t-idle"
            ]),
        }]
    );
    assert_ne!(rt.state.selected, Some("t-run".into()), "a drag isn't a press");

    // Another client removes a neighbour while this pointer is still down.
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + travel);
    frame(&mut rt);
    assert!(rt.find("drop-line").is_some());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(501),
                at: 501,
                event: Event::ThreadDeleted {
                    thread: "t-input".into(),
                },
            }),
        });
    });
    frame(&mut rt);
    rt.pointer_up(x, y + travel);
    frame(&mut rt);
    assert!(
        recorder.take().is_empty(),
        "a stale drop cannot reorder the new list"
    );
}

#[test]
fn mod_digits_jump_and_mod_shift_brackets_step_through_threads() {
    let (mut rt, _) = runtime(scenes::sidebar_statuses);
    let (k, mods) = command('3');
    key(&mut rt, k, mods);
    // ftll, pinned, first: its pinned thread, then the newest.
    assert_eq!(rt.state.selected, Some("t-approve".into()));
    let (k, mods) = command('9');
    key(&mut rt, k, mods);
    assert_eq!(
        rt.state.selected,
        Some("t-copy".into()),
        "ninth row, in the next project"
    );

    let shift = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    key(&mut rt, Key::Command('}'), shift);
    assert_eq!(rt.state.selected, Some("t-hero".into()));
    key(&mut rt, Key::Command('{'), shift);
    key(&mut rt, Key::Command('{'), shift);
    assert_eq!(rt.state.selected, Some("t-idle".into()));
}

#[test]
fn filtering_uses_the_live_sidebar_without_expanding_groups_or_searching_messages() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "project-header-p-ftll");
    press(&mut rt, "filter-threads");
    key(&mut rt, Key::Text("EVENT".into()), Mods::default());
    assert!(rt.find("thread-t-unread").is_some());
    assert!(rt.find("thread-t-hero").is_none());
    assert!(rt.find("thread-t-old").is_none());
    assert!(recorder.take().is_empty());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq: Seq(41),
                at: 100,
                event: Event::ThreadRenamed {
                    thread: "t-unread".into(),
                    title: "Trace the log".into(),
                },
            }),
        })
    });
    frame(&mut rt);
    assert!(rt.find("filter-empty").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("sidebar-filter").is_none());
    assert!(rt.find("thread-t-unread").is_none());
    press(&mut rt, "filter-threads");
    key(&mut rt, Key::Text("marketing-site".into()), Mods::default());
    assert!(rt.find("thread-t-old").is_none());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.selected, Some("t-hero".into()));
    assert!(rt.find("thread-t-unread").is_none());
}

#[test]
fn search_sends_each_query_and_arrows_and_return_open_a_result() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "rail-search");
    press(&mut rt, "sidebar-search");
    key(&mut rt, Key::Text("event".into()), Mods::default());
    let sent = recorder.take();
    assert!(
        matches!(&sent[..], [Command::ThreadSearch { query, limit, channel: Some(_) }]
            if query == "event" && *limit == crate::sidebar::search::RESULT_LIMIT),
        "{sent:?}"
    );
    assert!(
        rt.find("hit-t-unread").is_some(),
        "title matches show before the daemon answers"
    );
    let hit = |thread: &str, title: &str| SearchHit {
        thread: thread.into(),
        project: "p-ftll".into(),
        title: title.into(),
        snippet: Some("…event…".into()),
        item: None,
        field: Default::default(),
        marks: Vec::new(),
        machine: None,
        title_marks: Vec::new(),
    };
    let hits = vec![
        hit("t-unread", "Explain the event log"),
        hit("t-run", "Stream replies"),
    ];
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r1".into(),
            reply: Reply::SearchResults {
                query: "event".into(),
                hits: hits.clone(),
            },
        });
    });
    frame(&mut rt);
    assert!(rt.find("hit-t-run").is_some(), "content matches from the index");
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Up, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.selected, Some("t-run".into()));
    assert!(
        rt.state.sidebar.search.query.text.is_empty(),
        "opening clears the search"
    );
    assert!(rt.find("hit-t-run").is_none());
}

#[test]
fn deleting_asks_first_and_resume_continues_an_interrupted_run() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-fail");
    press(&mut rt, "menu-delete");
    assert!(recorder.take().is_empty(), "nothing is deleted before the answer");
    press(&mut rt, "confirm-delete-cancel");
    assert!(rt.find("confirm-delete").is_none());
    press(&mut rt, "thread-menu-t-fail");
    press(&mut rt, "menu-delete");
    press(&mut rt, "confirm-delete-yes");
    assert_eq!(
        recorder.take(),
        [Command::ThreadDelete {
            thread: "t-fail".into()
        }]
    );

    press(&mut rt, "thread-menu-t-stop");
    press(&mut rt, "menu-resume");
    assert_eq!(
        recorder.take(),
        [Command::ThreadResume {
            thread: "t-stop".into(),
            after: 0,
        }]
    );
}

#[test]
fn opening_an_unread_thread_marks_it_read_once() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-copy");
    frame(&mut rt);
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkRead {
            thread: "t-copy".into(),
            through: 1,
        }]
    );
}

pub(crate) fn big_shell(threads: usize) -> State {
    let mut s = State::default();
    let projects: Vec<Project> = (0..10)
        .map(|i| Project {
            trust: Default::default(),
            id: format!("p{i}").as_str().into(),
            name: format!("project-{i}"),
            path: format!("/src/project-{i}"),
            created_at: 0,
            sidebar: Default::default(),
            checkouts: Vec::new(),
            git: None,
            remote: None,
            repo: None,
        })
        .collect();
    let statuses = [
        ThreadStatus::Idle,
        ThreadStatus::Running,
        ThreadStatus::NeedsApproval,
        ThreadStatus::Failed,
    ];
    let threads: Vec<Thread> = (0..threads)
        .map(|i| Thread {
            group: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            id: format!("t{i}").as_str().into(),
            project: format!("p{}", i % 10).as_str().into(),
            title: format!("Thread number {i} with a reasonably long title"),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: statuses[i % statuses.len()],
            created_at: 0,
            updated_at: i64::try_from(i).unwrap(),
            workspace: None,
            pr: None,
            issue: None,
            sidebar: ftll_protocol::ThreadSidebar {
                shelf: if i % 7 == 0 { Shelf::Pinned } else { Shelf::Active },
                unread: i % 3 == 0,
                ..ftll_protocol::ThreadSidebar::default()
            },
            machine: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        })
        .collect();
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(1),
            projects,
            threads,
        }),
    });
    s
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib a_sidebar_of_500_threads"
)]
fn a_sidebar_of_500_threads_builds_in_under_2_ms() {
    let _alone = budget_alone();
    let s = big_shell(500);
    let th = theme::Theme::new(true);
    for _ in 0..3 {
        drop(crate::sidebar::view(&s, &th));
    }
    // The fastest of several builds: what the code costs, without the scheduler's noise.
    let each = (0..20)
        .map(|_| {
            let started = Instant::now();
            drop(crate::sidebar::view(&s, &th));
            started.elapsed()
        })
        .min()
        .unwrap();
    println!("sidebar with 500 threads builds in {each:?}");
    assert!(each.as_secs_f64() < 0.002, "took {each:?}");
}

/// Wall-clock budgets in this module run one at a time: run side by side in one test process,
/// they measure each other.
fn budget_alone() -> std::sync::MutexGuard<'static, ()> {
    static BUDGET: Mutex<()> = Mutex::new(());
    BUDGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The median of `n` frames, each after `step` changes the state or input: the CPU work of one
/// frame of the whole window, headless.
fn median_frame(rt: &mut Runtime<State>, n: usize, mut step: impl FnMut(&mut Runtime<State>, usize)) -> f64 {
    let mut took: Vec<f64> = (0..n)
        .map(|i| {
            step(rt, i);
            let started = Instant::now();
            rt.frame(1.0 / 60.0);
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    took.sort_by(f64::total_cmp);
    took[n / 2]
}

/// U1: an overlay over 10,000 threads took ~690 ms a frame, because the sidebar built and drew
/// every row whatever was open. With the list virtualised, a frame that opens or closes an
/// overlay, and a scroll step, each cost the rows in view: under 2 ms at 10k and 50k threads.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib frames_over_a_huge_sidebar -- --nocapture"
)]
fn frames_over_a_huge_sidebar_stay_under_2_ms() {
    let _alone = budget_alone();
    for n in [10_000, 50_000] {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut state = big_shell(n);
        // A few swarms above the threads, one waiting and one paused, as H1 has them.
        state.orchestrators = (0..4)
            .map(|i| crate::sidebar::orchestrators::Orchestrator {
                id: format!("swarm-{i}"),
                name: format!("Swarm {i}"),
                goal: "Keep the sidebar fast".into(),
                agents: 3 + i,
                waiting: u32::from(i == 0),
                paused: i == 1,
                running: i > 1,
                captain: None,
                // Hub finish (H11)
                unread: 0,
            })
            .collect();
        let mut rt = Runtime::new(state, view, (1440.0, 904.0), env);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("orchestrator-swarm-0").is_some(), "the swarms are drawn");
        let rows = |rt: &Runtime<State>| {
            rt.elements()
                .iter()
                .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("row-thread-")))
                .count()
        };
        assert!(rows(&rt) > 10, "{n} threads: the list draws its rows");
        assert!(
            rows(&rt) < 200,
            "{n} threads: only the rows near the view are built"
        );
        let overlay = median_frame(&mut rt, 21, |rt, _| rt.update(|s, _| s.toggle_settings()));
        assert!(
            rt.state.sidebar.settings,
            "an odd number of toggles leaves Settings open"
        );
        assert!(rt.find("settings").is_some(), "the overlay is drawn");
        rt.update(|s, _| s.close_settings());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let scroll = median_frame(&mut rt, 21, |rt, i| {
            let dy = if i % 2 == 0 { -120.0 } else { 120.0 };
            rt.wheel(200.0, 500.0, dy);
        });
        println!("{n} threads: overlay frame {overlay:.2} ms, scroll frame {scroll:.2} ms");
        assert!(
            overlay < 2.0,
            "{n} threads: an overlay frame took {overlay:.2} ms"
        );
        assert!(scroll < 2.0, "{n} threads: a scroll frame took {scroll:.2} ms");
    }
}

/// Shell events over a huge sidebar, from the event arriving to the frame that paints it, median
/// of 21, at 10,000 and 50,000 threads:
///
/// - the thread on top changing status, as the thread at work does all the time: its row redraws
///   and the list keeps its index (no re-sort, no new keys for the virtual rows);
/// - the thread on top asking for an approval, then working again: its row and the waiting counts
///   change in the list, which isn't built again;
/// - an idle thread far down starting a run: its row moves to the top of its project inside the
///   list, which isn't built again;
/// - a thread that waits on you starting a run (an approval answered), which takes it out of the
///   Inbox: its row moves and the counts change, in the list.
///
/// At 10,000 threads all four fit one 120 Hz frame. At 50,000 the first two keep their
/// keys and have the same budget. A move still gives Rune all 50,000 keys again, so the
/// last two have one 60 Hz frame. All were 97 ms at 10,000 threads and 4.1 s at 50,000
/// (2026-12-10); the third was 19 ms at 50,000 (2026-12-11); the second and fourth built the list
/// again, 14 to 21 ms (2026-12-11).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib shell_events_over -- --nocapture"
)]
fn shell_events_over_a_huge_sidebar_paint_within_a_frame() {
    let _alone = budget_alone();
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        TopStatus,
        TopAsks,
        IdleStarts,
        WaitingStarts,
    }
    let mut over = Vec::new();
    for n in [10_000, 50_000] {
        for case in [
            Case::TopStatus,
            Case::TopAsks,
            Case::IdleStarts,
            Case::WaitingStarts,
        ] {
            // The median of three runs' medians: one stall on a loaded machine moves one run.
            let run = || {
                let env = Env {
                    system_dark: true,
                    scale: 2.0,
                };
                let mut rt = Runtime::new(big_shell(n), view, (1440.0, 904.0), env);
                rt.frame(0.0);
                rt.settle_all();
                rt.frame(1.0 / 60.0);
                let (changes, moves) = (rt.state.sidebar.list.changes(), rt.state.sidebar.list.moves());
                // `big_shell` gives thread i the status i % 4: idle, running, waiting, failed.
                let far = |i: u64, status: usize| format!("t{}", n - 4 + status - (i as usize) * 36);
                let mut took: Vec<f64> = (0..21u64)
                    .map(|i| {
                        let event = match case {
                            Case::TopStatus => Event::ThreadStatusChanged {
                                activity: None,
                                thread: rt.state.store.shell.threads[0].id.clone(),
                                status: if i % 2 == 0 {
                                    ThreadStatus::Running
                                } else {
                                    ThreadStatus::Idle
                                },
                            },
                            Case::TopAsks => Event::ThreadStatusChanged {
                                activity: None,
                                thread: rt.state.store.shell.threads[0].id.clone(),
                                status: if i % 2 == 0 {
                                    ThreadStatus::NeedsApproval
                                } else {
                                    ThreadStatus::Running
                                },
                            },
                            Case::IdleStarts | Case::WaitingStarts => Event::RunStarted {
                                run: ftll_protocol::Run {
                                    login: None,
                                    id: format!("r{i}").as_str().into(),
                                    thread: far(i, if case == Case::IdleStarts { 0 } else { 2 })
                                        .as_str()
                                        .into(),
                                    status: ftll_protocol::RunStatus::Running,
                                    started_at: 0,
                                    ended_at: None,
                                },
                            },
                        };
                        let update = Update::Stream {
                            topic: Topic::Shell,
                            item: StreamItem::Event(EventRecord {
                                seq: Seq(10 + i),
                                at: 1_000_000 + i as i64,
                                event,
                            }),
                        };
                        let started = Instant::now();
                        rt.update(move |s, _| s.apply(update));
                        rt.frame(1.0 / 60.0);
                        started.elapsed().as_secs_f64() * 1000.0
                    })
                    .collect();
                let list = &rt.state.sidebar.list;
                match case {
                    // The first event moved the top thread's time on, from its place on top.
                    Case::TopStatus => assert!(
                        list.changes() <= changes + 1,
                        "{n} threads: the top thread's status changes rebuilt the list"
                    ),
                    Case::IdleStarts => {
                        assert_eq!(rt.state.store.shell.threads[0].id.to_string(), far(20, 0));
                        assert_eq!(
                            list.moves() - moves,
                            21,
                            "{n} threads: every idle start moved a row"
                        );
                    }
                    // Waiting on you or not, the thread stays where it was: its row and the counts
                    // change, and the list is kept (Q2).
                    Case::TopAsks | Case::WaitingStarts => assert_eq!(
                        list.moves() - moves,
                        21,
                        "{n} threads: every change to waiting moved a row"
                    ),
                }
                took.sort_by(f64::total_cmp);
                took[took.len() / 2]
            };
            let mut medians = [run(), run(), run()];
            medians.sort_by(f64::total_cmp);
            let median = medians[1];
            let what = match case {
                Case::TopStatus => "the top row's status",
                Case::TopAsks => "the top thread asking, then working",
                Case::IdleStarts => "an idle thread starting a run",
                Case::WaitingStarts => "a waiting thread starting a run",
            };
            println!("{n} threads, {what}: {median:.2} ms (median of three runs of 21)");
            let budget = match (case, n) {
                (Case::IdleStarts | Case::WaitingStarts, 50_000) => 16.7,
                _ => 8.33,
            };
            if median >= budget {
                over.push(format!("{n} threads, {what}: {median:.2} ms"));
            }
        }
    }
    assert!(over.is_empty(), "{}", over.join("; "));
}

/// A1's motion over a huge sidebar: after a shell event (the top thread starting to wait, or a
/// thread far down starting a run), the frames that draw its rows rising in, its words
/// cross-fading and its counts rolling, until the window rests. Each is under DESIGN §7.1's 2 ms
/// CPU p99 at 10,000 and 50,000 threads (0.6 ms at p99 when A1 landed).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib motion_after_shell_events -- --nocapture"
)]
fn motion_after_shell_events_over_a_huge_sidebar_stays_under_2_ms() {
    let _alone = budget_alone();
    let mut over = Vec::new();
    for n in [10_000, 50_000] {
        for moves in [false, true] {
            let env = Env {
                system_dark: true,
                scale: 2.0,
            };
            let mut rt = Runtime::new(big_shell(n), view, (1440.0, 904.0), env);
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(1.0 / 120.0);
            let mut frames = Vec::new();
            for i in 0..6u64 {
                let event = if moves {
                    Event::RunStarted {
                        run: ftll_protocol::Run {
                            login: None,
                            id: format!("r{i}").as_str().into(),
                            thread: format!("t{}", n - 4 - (i as usize) * 36).as_str().into(),
                            status: ftll_protocol::RunStatus::Running,
                            started_at: 0,
                            ended_at: None,
                        },
                    }
                } else {
                    Event::ThreadStatusChanged {
                        activity: None,
                        thread: rt.state.store.shell.threads[0].id.clone(),
                        status: if i % 2 == 0 {
                            ThreadStatus::NeedsApproval
                        } else {
                            ThreadStatus::Running
                        },
                    }
                };
                let update = Update::Stream {
                    topic: Topic::Shell,
                    item: StreamItem::Event(EventRecord {
                        seq: Seq(10 + i),
                        at: 1_000_000 + i as i64,
                        event,
                    }),
                };
                rt.update(move |s, _| s.apply(update));
                rt.frame(1.0 / 120.0);
                // Every frame the event's motion draws, at 120 Hz, until the window rests.
                for _ in 0..240 {
                    let started = Instant::now();
                    let animating = rt.frame(1.0 / 120.0);
                    frames.push(started.elapsed().as_secs_f64() * 1000.0);
                    if !animating && rt.next_wake().is_none() {
                        break;
                    }
                }
            }
            assert!(
                frames.len() > 30,
                "{n} threads: the events drew motion ({} frames)",
                frames.len()
            );
            frames.sort_by(f64::total_cmp);
            let p99 = frames[(frames.len() - 1) * 99 / 100];
            let what = if moves {
                "a row moving"
            } else {
                "a row changing state"
            };
            println!(
                "{n} threads, {what}: {} motion frames, p50 {:.2} ms, p99 {p99:.2} ms",
                frames.len(),
                frames[frames.len() / 2]
            );
            if p99 >= 2.0 {
                over.push(format!("{n} threads, {what}: p99 {p99:.2} ms"));
            }
        }
    }
    assert!(over.is_empty(), "{}", over.join("; "));
}

/// A shell event that leaves its thread where the list has it keeps the list's index, and one that
/// lifts it to the top of its section moves its row in the list (Q2): random
/// runs, statuses, titles and unread marks on threads at the top, at the top of a group and
/// anywhere, with clocks that sometimes run back, over both views and both groupings with the
/// folds open, with the Working section on and off and threads in groups (N1). After every event the list must be
/// the one a build from scratch makes, and a third
/// or more of the events on the thread on top must keep it (half of the random statuses here move
/// a thread into or out of the Inbox, which a real stream does far less).
#[test]
fn a_kept_list_is_the_list_a_rebuild_makes() {
    use crate::sidebar::View;
    use crate::sidebar::layout::{Fold, Grouping};
    use crate::sidebar::list::{self, Index};
    let same = |a: &Index, b: &Index| {
        format!(
            "{:?}",
            (
                &a.items,
                &a.keys,
                &a.sections,
                &a.heads,
                &a.order,
                &a.waiting,
                &a.snoozed,
                &a.settled,
                a.archived,
                &a.heights
            )
        ) == format!(
            "{:?}",
            (
                &b.items,
                &b.keys,
                &b.sections,
                &b.heads,
                &b.order,
                &b.waiting,
                &b.snoozed,
                &b.settled,
                b.archived,
                &b.heights
            )
        )
    };
    let (mut kept, mut events, mut moved, mut moves) = (0, 0, 0, 0);
    let (mut refolded, mut folded) = (0, 0);
    for seed in 0..24u64 {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % n as u64) as usize
        };
        let mut s = big_shell(300);
        s.sidebar.clock = Some(1_000_000);
        s.sidebar.view = if seed % 3 == 0 { View::Inbox } else { View::Threads };
        s.sidebar.grouping = if seed % 2 == 0 {
            Grouping::Project
        } else {
            Grouping::Time
        };
        // Threads in the folds, open on half the seeds: a thread in a closed fold has no row, and
        // an event that lifts it keeps the list (Q2).
        for (i, thread) in s.store.shell.threads.iter_mut().enumerate() {
            if i % 5 == 3 {
                thread.sidebar.shelf = Shelf::Settled;
            } else if i % 11 == 4 {
                thread.sidebar.shelf = Shelf::Snoozed { until: None };
            } else if i % 17 == 6 {
                thread.sidebar.shelf = Shelf::Archived;
            }
        }
        // Working section (N1): on for some seeds, where a thread starting, stopping or starting
        // to wait on you moves between it and its project.
        s.sidebar.working = (seed / 2) % 2 == 1;
        // Thread groups (N1): on some seeds, threads from many projects in two groups.
        if seed % 3 == 1 {
            for (i, thread) in s.store.shell.threads.iter_mut().enumerate() {
                thread.group = match i % 9 {
                    2 => Some("Launch".into()),
                    6 => Some("Docs".into()),
                    _ => None,
                };
            }
        }
        // The shelves were set under the list `big_shell` cached: it is built again.
        s.sidebar.list = Default::default();
        if (seed / 4) % 2 == 0 {
            s.sidebar.open_folds.extend([Fold::Snoozed, Fold::Settled]);
        }
        // Exercise both uniform and mixed heights.
        if seed % 4 < 2 {
            s.sidebar.bare = crate::sidebar::threads::Bare::TimeLeft;
        }
        let mut at = 400_000i64;
        let mut keys = list::index(&s).keys.clone();
        for step in 0..300u64 {
            let shell = &s.store.shell.threads;
            let thread = match next(4) {
                0 | 1 => shell[0].id.clone(),
                2 => shell[next(5).min(shell.len() - 1)].id.clone(),
                _ => shell[next(shell.len())].id.clone(),
            };
            // The clock mostly moves on; now and then it stands or runs back.
            at += [1_000, 0, -5_000, 60_000][next(4).min(next(4))];
            let event = match next(6) {
                0 => Event::RunStarted {
                    run: ftll_protocol::Run {
                        login: None,
                        id: format!("r{step}").as_str().into(),
                        thread: thread.clone(),
                        status: ftll_protocol::RunStatus::Running,
                        started_at: at,
                        ended_at: None,
                    },
                },
                1 => Event::ThreadRenamed {
                    thread: thread.clone(),
                    title: format!("Renamed {step}"),
                },
                2 => Event::ThreadUnreadSet {
                    thread: thread.clone(),
                    unread: next(2) == 0,
                },
                _ => Event::ThreadStatusChanged {
                    activity: None,
                    thread: thread.clone(),
                    status: [
                        ThreadStatus::Idle,
                        ThreadStatus::Running,
                        ThreadStatus::NeedsApproval,
                        ThreadStatus::Failed,
                        ThreadStatus::Interrupted,
                    ][next(5)],
                },
            };
            let before = s.sidebar.list.changes();
            let moves_before = s.sidebar.list.moves();
            let top = s.store.shell.threads[0].id == thread;
            let in_closed_fold = s
                .store
                .shell
                .thread(&thread)
                .is_some_and(|t| match t.sidebar.shelf {
                    Shelf::Settled => !s.sidebar.open_folds.contains(&Fold::Settled),
                    Shelf::Snoozed { .. } => !s.sidebar.open_folds.contains(&Fold::Snoozed),
                    _ => false,
                })
                && s.sidebar.view == View::Threads;
            let keys_version = list::index(&s).keys_version;
            s.apply(Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(EventRecord {
                    seq: Seq(10 + step),
                    at,
                    event,
                }),
            });
            if top {
                events += 1;
                kept += usize::from(s.sidebar.list.changes() == before);
            } else if in_closed_fold {
                folded += 1;
                refolded += usize::from(s.sidebar.list.changes() == before);
            } else {
                moves += 1;
                moved += usize::from(s.sidebar.list.moves() > moves_before);
            }
            let current = list::index(&s);
            let fresh = list::built_fresh(&s);
            if current.keys_version == keys_version {
                assert_eq!(
                    keys, fresh.keys,
                    "seed {seed}, step {step}: stale virtual row keys"
                );
            }
            assert!(
                same(&current, &fresh),
                "seed {seed}, step {step}: the kept list differs from a rebuild"
            );
            keys = fresh.keys;
        }
    }
    println!("{kept} of {events} events on the top thread kept the list");
    println!("{moved} of {moves} events on other threads moved a row in the list");
    println!("{refolded} of {folded} events on threads in a closed fold kept the list");
    assert!(
        refolded * 3 > folded,
        "{refolded} of {folded} events on threads in a closed fold kept the list"
    );
    assert!(
        moved * 8 > moves,
        "{moved} of {moves} events on other threads moved a row in the list"
    );
    assert!(
        kept * 3 > events,
        "{kept} of {events} events on the top thread kept the list"
    );
}

// Regressions: each failed before its fix.

#[test]
fn an_undo_asked_for_in_time_still_happens_when_the_change_replies_after_the_toast_left() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-archive");
    press(&mut rt, "archive-go");
    recorder.take();
    let (k, mods) = command('z');
    key(&mut rt, k, mods);
    for _ in 0..=(60.0 * (crate::sidebar::TOAST_SECONDS + 1.0)) as usize {
        frame(&mut rt);
    }
    assert!(rt.find("toast").is_none());
    placed(&mut rt, "r1", ACTIVE, ARCHIVED);
    assert_eq!(recorder.take(), [restore()]);
}

#[test]
fn a_toast_that_left_unclicked_undoes_nothing_when_its_change_replies() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-archive");
    press(&mut rt, "archive-go");
    recorder.take();
    for _ in 0..=(60.0 * (crate::sidebar::TOAST_SECONDS + 1.0)) as usize {
        frame(&mut rt);
    }
    placed(&mut rt, "r1", ACTIVE, ARCHIVED);
    let (k, mods) = command('z');
    key(&mut rt, k, mods);
    assert!(recorder.take().is_empty());
}

fn unread_event(rt: &mut Runtime<State>, seq: u64, unread: bool) {
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(seq),
                at: i64::try_from(seq).unwrap(),
                event: Event::ThreadUnreadSet {
                    thread: "t-idle".into(),
                    unread,
                },
            }),
        });
    });
    frame(rt);
}

#[test]
fn reopening_a_thread_marked_unread_by_hand_reads_it_again() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    unread_event(&mut rt, 500, true);
    press(&mut rt, "thread-t-idle");
    assert!(matches!(
        recorder.take().last(),
        Some(Command::ThreadMarkRead { through: 0, .. })
    ));
    unread_event(&mut rt, 501, false);
    rt.update(|s: &mut State, _| s.mark_unread("t-idle".into()));
    frame(&mut rt);
    unread_event(&mut rt, 502, true);
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkUnread {
            thread: "t-idle".into()
        }],
        "it stays unread while the user leaves it so"
    );
    rt.update(|s: &mut State, _| s.open_thread("t-idle".into()));
    frame(&mut rt);
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkRead {
            thread: "t-idle".into(),
            through: 0
        }],
        "opening it again reads it, at the same run count as before"
    );
}

fn field_text(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
}

#[test]
fn ime_composition_shows_in_every_sidebar_field() {
    let preedit = || rune::Ime::Preedit("かな".into(), Some((6, 6)), Vec::new());
    for field in ["sidebar-search", "rename", "archive-search"] {
        let (mut rt, _) = runtime(scenes::sidebar_statuses);
        if field == "archive-search" {
            press(&mut rt, "show-archived");
        }
        if field == "rename" {
            press(&mut rt, "thread-t-idle");
            key(&mut rt, Key::Function(2), Mods::default());
            rt.update(|s: &mut State, _| s.sidebar.rename = rune::TextEdit::default());
            frame(&mut rt);
        }
        if field == "sidebar-search" {
            // Search is the rail's.
            press(&mut rt, "rail-search");
        }
        press(&mut rt, field);
        rt.ime(preedit());
        frame(&mut rt);
        assert_eq!(
            field_text(&rt, field).as_deref(),
            Some("かな"),
            "{field} shows what's being composed"
        );
    }
}

#[test]
fn a_thread_from_before_forks_says_why_it_has_no_fork() {
    let (mut rt, _) = runtime(|s: &mut State| {
        scenes::sidebar_statuses(s);
        for thread in &mut s.store.shell.threads {
            thread.sidebar.can = ftll_protocol::Abilities {
                generate_title: true,
                fork: false,
                predates_forks: true,
            };
        }
    });
    press(&mut rt, "thread-menu-t-idle");
    assert!(rt.find("menu-fork").is_none());
    let menu = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .any(|text| text == crate::sidebar::PREDATES_FORKS);
    assert!(menu, "the menu says why");
    press(&mut rt, "fork-unavailable");
    assert!(rt.find("context-menu").is_some());
    press(&mut rt, "menu-copy-link");
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        "ftll://thread/t-idle"
    );
    assert!(!crate::sidebar::PREDATES_FORKS.contains('—'));
}

#[test]
fn archive_find_select_and_restore_check_the_saved_checkout_again_at_confirmation() {
    let (mut rt, recorder) = runtime(
        scenes::SCENES
            .iter()
            .find(|(name, _)| *name == "sidebar-archived")
            .unwrap()
            .1,
    );
    let (k, mods) = command('f');
    key(&mut rt, k, mods);
    key(&mut rt, Key::Text("LOOP".into()), Mods::default());
    assert!(rt.find("archive-open-t-stream").is_none());
    press(&mut rt, "archive-open-t-map");
    assert_eq!(rt.state.selected, Some("t-map".into()));
    press(&mut rt, "composer-input");
    key(&mut rt, Key::Text("Check the event loop".into()), Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.composer.draft.text, "Check the event loop");
    assert!(!field_text(&rt, "restore-detail").unwrap().contains("recreate"));
    press(&mut rt, "restore-cancel");
    assert_eq!(
        field_text(&rt, "composer-input").as_deref(),
        Some("Check the event loop")
    );
    press(&mut rt, "archive-search-clear");
    press(&mut rt, "unarchive-t-stream");
    assert_eq!(
        field_text(&rt, "restore-detail").as_deref(),
        Some("Restore the thread and recreate its worktree from ftll/diff-view on Iris.")
    );
    rt.update(|s: &mut State, _| {
        let thread = &mut s.store.shell.threads[0];
        thread.machine = Some("cedar".into());
        thread.sidebar.placement_revision = 7;
    });
    key(&mut rt, Key::Enter, Mods::default());
    assert!(recorder.take().is_empty(), "a stale confirmation cannot restore");
    press(&mut rt, "unarchive-t-stream");
    assert!(field_text(&rt, "restore-detail").unwrap().contains("on cedar."));
    press(&mut rt, "restore-go");
    assert_eq!(
        recorder.take(),
        [Command::ThreadRestore {
            thread: "t-stream".into(),
            place: Placement::default(),
            revision: 7
        }]
    );
    assert!(rt.find("toast-undo").is_none());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r1".into(),
            reply: Reply::Accepted,
        })
    });
    frame(&mut rt);
    press(&mut rt, "toast-undo");
    assert_eq!(
        recorder.take(),
        [Command::ThreadRestore {
            thread: "t-stream".into(),
            place: ARCHIVED,
            revision: 8
        }]
    );
}

#[test]
fn a_window_that_only_has_the_thread_selected_leaves_another_windows_unread_alone() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    unread_event(&mut rt, 500, true);
    press(&mut rt, "thread-t-idle");
    unread_event(&mut rt, 501, false);
    recorder.take();
    // Another window marks it unread while this one sits on it.
    unread_event(&mut rt, 502, true);
    frame(&mut rt);
    frame(&mut rt);
    assert!(recorder.take().is_empty(), "a passive window doesn't read it");
    press(&mut rt, "thread-t-idle");
    assert_eq!(
        recorder.take(),
        [Command::ThreadMarkRead {
            thread: "t-idle".into(),
            through: 0
        }],
        "clicking it here does"
    );
}

#[test]
fn past_the_limit_of_waiting_undos_a_change_offers_none_and_none_is_dropped() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    let threads = ["t-hero", "t-idle"];
    for n in 0..crate::sidebar::UNDO_LIMIT {
        let thread = threads[n % 2];
        let shelf = if n % 4 < 2 { Shelf::Pinned } else { Shelf::Active };
        rt.update(move |s: &mut State, _| {
            s.store
                .shell
                .threads
                .iter_mut()
                .find(|t| t.id.as_str() == thread)
                .unwrap()
                .sidebar
                .shelf = Shelf::Settled;
            s.shelve(thread.into(), shelf);
            assert!(s.undo(), "the click is accepted");
        });
        frame(&mut rt);
    }
    rt.update(|s: &mut State, _| {
        s.store
            .shell
            .threads
            .iter_mut()
            .find(|t| t.id.as_str() == "t-hero")
            .unwrap()
            .sidebar
            .shelf = Shelf::Settled;
        s.shelve("t-hero".into(), Shelf::Archived);
    });
    frame(&mut rt);
    assert!(rt.find("toast").is_some());
    assert!(
        rt.find("toast-undo").is_none(),
        "no Undo is offered while 32 wait"
    );
    let message = rt.state.sidebar.toast.as_ref().unwrap().message.clone();
    assert_eq!(
        message,
        "Archived. Undo is unavailable while earlier changes finish."
    );
    assert_eq!(
        rt.state.sidebar.undos.len(),
        crate::sidebar::UNDO_LIMIT,
        "every accepted click is kept"
    );
    recorder.take();
}

#[test]
fn a_window_that_opened_a_read_thread_leaves_another_windows_unread_alone() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    unread_event(&mut rt, 500, false);
    rt.update(|s: &mut State, _| s.open_thread("t-idle".into()));
    frame(&mut rt);
    recorder.take();
    // Another window marks it unread while this one sits on it, already read.
    unread_event(&mut rt, 501, true);
    frame(&mut rt);
    frame(&mut rt);
    assert!(
        recorder.take().is_empty(),
        "a passive window keeps another window's unread"
    );
}

#[test]
fn renaming_to_a_title_the_backend_just_gave_still_sends_the_rename() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-idle");
    key(&mut rt, Key::Function(2), Mods::default());
    key(&mut rt, Key::Text("Chosen".into()), Mods::default());
    // The backend's own title arrives while the field is still open, with the same text.
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(600),
                at: 600,
                event: Event::ThreadRenamed {
                    thread: "t-idle".into(),
                    title: "Chosen".into(),
                },
            }),
        });
    });
    frame(&mut rt);
    recorder.take();
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        recorder.take(),
        [Command::ThreadRename {
            thread: "t-idle".into(),
            title: "Chosen".into(),
        }],
        "the rename goes out, so the title becomes the user's"
    );
    let titled = EventRecord {
        seq: Seq(601),
        at: 601,
        event: Event::ThreadTitled {
            thread: "t-idle".into(),
            title: "Chosen".into(),
        },
    };
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(titled.clone()),
        });
    });
    frame(&mut rt);
    let thread = rt.state.store.shell.thread(&"t-idle".into()).unwrap();
    assert_eq!(thread.sidebar.title_source, ftll_protocol::TitleSource::User);
}

// Sidebar rails

#[test]
fn showing_the_sidebar_returns_to_the_same_draft() {
    let (mut rt, _) = runtime(crate::thread::scenes::long_message);
    press(&mut rt, "composer-input");
    key(&mut rt, Key::Text("next question".into()), Mods::default());
    press(&mut rt, "sidebar-toggle");
    rt.settle_all();
    frame(&mut rt);
    assert!(rt.state.sidebar.closed);
    press(&mut rt, "sidebar-toggle");
    rt.settle_all();
    frame(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("composer-input"));
    assert_eq!(rt.state.composer.draft.text, "next question");
}

#[test]
fn a_settled_thread_reopens_and_can_return_to_the_active_list() {
    let (mut rt, recorder) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "fold-settled");
    rt.settle_all();
    frame(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Settled, 2"))
    );
    press(&mut rt, "thread-t-done1");
    assert_eq!(rt.state.selected, Some("t-done1".into()));
    press(&mut rt, "thread-menu-t-done1");
    press(&mut rt, "menu-settle");
    assert!(recorder.take().contains(&Command::ThreadShelve {
        thread: "t-done1".into(),
        shelf: Shelf::Active
    }));
}

#[test]
fn mod_b_folds_the_sidebar_into_tabs_and_mod_w_closes_the_open_tab() {
    let (mut rt, _) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-run");
    press(&mut rt, "thread-t-idle");
    assert_eq!(
        rt.state.sidebar.tabs,
        ["t-run".into(), "t-idle".into()] as [ThreadId; 2]
    );

    let (b, mods) = command('b');
    key(&mut rt, b.clone(), mods);
    for _ in 0..30 {
        frame(&mut rt);
    }
    assert!(rt.state.sidebar.closed);
    assert!(rt.find("sidebar-brand").is_none(), "the sidebar panel is gone");
    assert!(
        rt.find("rail").is_some(),
        "the rail stays: it is the L's left leg"
    );
    assert!(rt.find("tab-row").is_some(), "the tabs are in the top bar");
    assert!(rt.find("tab-t-run").is_some() && rt.find("tab-t-idle").is_some());

    press(&mut rt, "tab-t-run");
    assert_eq!(rt.state.selected, Some("t-run".into()));
    // ⌘W closes the open tab and opens its neighbour to the right.
    let (w, mods) = command('w');
    key(&mut rt, w.clone(), mods);
    assert_eq!(rt.state.sidebar.tabs, ["t-idle".into()] as [ThreadId; 1]);
    assert_eq!(rt.state.selected, Some("t-idle".into()));
    let name = &rt.state.store.shell.thread(&"t-idle".into()).unwrap().title;
    let title = format!("ftll / {name}");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(title.as_str()))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Show sidebar"))
    );
    press(&mut rt, "sidebar-toggle");
    rt.settle_all();
    frame(&mut rt);
    assert!(!rt.state.sidebar.closed);
    assert_eq!(rt.state.selected, Some("t-idle".into()));
    press(&mut rt, "sidebar-toggle");
    rt.settle_all();
    frame(&mut rt);
    // A tab's close button closes it without opening it.
    press(&mut rt, "tab-close-t-idle");
    assert!(rt.state.sidebar.tabs.is_empty());
    assert_eq!(rt.state.selected, None, "the last tab leaves no thread open");

    key(&mut rt, b, mods);
    for _ in 0..30 {
        frame(&mut rt);
    }
    assert!(rt.find("sidebar-brand").is_some(), "⌘B brings the sidebar back");
    assert!(rt.find("tab-row").is_none());
}

#[test]
fn the_sidebar_rests_after_it_folds_and_unfolds() {
    // An unloaded transcript keeps the Loading sweep awake independently
    // of the sidebar. Fold beside a thread whose snapshot has arrived.
    let (mut rt, _) = runtime(|s| crate::thread::scenes::Script::default().apply(s, "Ready"));
    let (b, mods) = command('b');
    for _ in 0..2 {
        key(&mut rt, b.clone(), mods);
        // The slide plays, then nothing draws.
        let mut moving = 0;
        for _ in 0..120 {
            if rt.frame(1.0 / 120.0) {
                moving += 1;
            }
        }
        assert!(moving > 0, "the fold animates");
        assert!(!rt.frame(1.0 / 120.0), "and comes to rest");
        assert!(rt.next_wake().is_none(), "with no wake asked for");
    }
}

#[test]
fn the_inbox_gathers_what_waits_on_you_across_projects() {
    let (mut rt, _) = runtime(scenes::sidebar_statuses);
    let count = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("rail-inbox-count"))
            // Motion (A1): the count rolls, so its digits are columns and its label the number.
            .and_then(|e| e.text.or(e.label))
    };
    // The badge counts what waits on you: an approval and a question. The failed run is in the
    // Inbox's list but isn't waiting on you.
    assert_eq!(
        count(&rt).as_deref(),
        Some("2"),
        "an approval and a question, not the failed run"
    );
    press(&mut rt, "rail-inbox");
    for id in ["t-approve", "t-input", "t-fail"] {
        assert!(rt.find(&format!("thread-{id}")).is_some(), "{id} is in the Inbox");
    }
    assert!(rt.find("thread-t-idle").is_none(), "what needs nothing stays out");
    assert!(rt.find("projects").is_none(), "the Inbox replaces the threads");
    // ⌘1 opens the Inbox's first row: the newest that waits.
    let (one, mods) = command('1');
    key(&mut rt, one, mods);
    assert_eq!(rt.state.selected, Some("t-approve".into()));
    press(&mut rt, "rail-threads");
    assert!(rt.find("projects").is_some());
}

#[test]
fn back_and_forward_walk_the_threads_opened() {
    let (mut rt, _) = runtime(scenes::sidebar_statuses);
    press(&mut rt, "thread-t-run");
    press(&mut rt, "thread-t-idle");
    press(&mut rt, "history-back");
    assert_eq!(rt.state.selected, Some("t-run".into()));
    press(&mut rt, "history-back");
    assert_eq!(
        rt.state.selected,
        Some("t-unread".into()),
        "the scene's open thread"
    );
    let (fwd, mods) = (
        Key::Command(']'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    key(&mut rt, fwd, mods);
    assert_eq!(rt.state.selected, Some("t-run".into()));
    // Opening another forgets the way forward.
    press(&mut rt, "thread-t-hero");
    assert!(rt.state.sidebar.forward.is_empty());
}

#[test]
fn the_rails_gear_opens_settings_where_texture_grouping_and_the_backdrop_are_set() {
    let (mut rt, _) = runtime(scenes::sidebar_statuses);
    let inbox = rt.presented("rail-inbox").unwrap().0;
    for key in ["rail-threads", "rail-search", "rail-machines", "rail-settings"] {
        let button = rt.presented(key).unwrap().0;
        assert_eq!(inbox[0], button[0]);
        assert!(button[1] > inbox[1]);
    }
    press(&mut rt, "rail-settings");
    assert!(rt.find("settings").is_some());
    // Settings and providers: the screen's pages hold what the sheet did.
    press(&mut rt, "settings-nav-appearance");
    press(&mut rt, "choose-appearance.texture");
    press(&mut rt, "choice-appearance.texture-Quiet");
    assert_eq!(rt.state.appearance.texture, crate::theme::Texture::Quiet);
    assert!(rt.find("connection-flow").is_some());
    press(&mut rt, "toggle-connection-activity");
    assert!(rt.find("connection-flow").is_none());
    assert!(rt.find("connection-lamp").is_some());
    press(&mut rt, "toggle-connection-activity");
    assert!(rt.find("connection-flow").is_some());
    press(&mut rt, "choose-appearance.backdrop");
    // Changing the picture rebuilds the panel even if the shell has not moved.
    press(&mut rt, "settings-backdrop-4");
    assert_eq!(
        crate::settings::backdrop_name(rt.state.appearance.look.backdrop),
        "lookout"
    );
    assert!(rt.find("backdrop").is_none());
    press(&mut rt, "settings-backdrop-0");
    assert!(rt.find("backdrop").is_some());
    rt.set_system_reduced_transparency(true);
    frame(&mut rt);
    assert!(rt.find("backdrop").is_none());
    rt.set_system_reduced_transparency(false);
    frame(&mut rt);
    assert!(rt.find("backdrop").is_some());
    // The list's last choice is None; its second is the generated space.
    press(&mut rt, "settings-backdrop-1");
    assert_eq!(
        rt.state.appearance.look.backdrop,
        Some(ftll_design::theme::backdrop::Backdrop::Rise)
    );
    press(&mut rt, "settings-nav-threads");
    press(&mut rt, "choose-threads.group");
    press(&mut rt, "choice-threads.group-By time");
    assert_eq!(rt.state.sidebar.grouping, crate::sidebar::layout::Grouping::Time);
    key(&mut rt, Key::Escape, Mods::default());
    for _ in 0..30 {
        frame(&mut rt);
    }
    assert!(!rt.state.sidebar.settings);
}

/// A sidebar of `n` threads in a runtime with the window `height` tall, settled.
fn big_runtime(n: usize, height: f32) -> Runtime<State> {
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(big_shell(n), view, (1180.0, height), env);
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    rt.settle_all();
    frame(&mut rt);
    rt
}

fn y_of(rt: &Runtime<State>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.rect[1])
}

/// U1: an overlay over the sidebar never rebuilds it, and the list builds only the rows near
/// the view however many threads there are.
#[test]
fn opening_settings_over_a_long_sidebar_rebuilds_nothing_and_builds_only_what_shows() {
    let mut rt = big_runtime(2_000, 760.0);
    let built = rt
        .elements()
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("row-thread-")))
        .count();
    assert!((5..120).contains(&built), "{built} of 2,000 rows built");
    let before = crate::sidebar::BUILDS.with(std::cell::Cell::get);
    rt.update(|s, _| s.toggle_settings());
    frame(&mut rt);
    assert!(rt.find("settings").is_some());
    rt.update(|s, _| s.close_settings());
    frame(&mut rt);
    assert_eq!(crate::sidebar::BUILDS.with(std::cell::Cell::get), before);
}

#[test]
fn the_archive_count_tracks_projects_and_threads_independently() {
    let mut rt = big_runtime(20, 760.);
    let mut project = rt.state.store.shell.projects[0].clone();
    let mut send = |event, expected: Option<&str>| {
        rt.update(move |s, _| {
            let seq = s.store.shell.seq.unwrap().0 + 1;
            s.apply(Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(EventRecord {
                    seq: Seq(seq),
                    at: seq as i64,
                    event,
                }),
            });
        });
        frame(&mut rt);
        // A disappearing button stays mounted until its exit motion ends.
        rt.settle_all();
        frame(&mut rt);
        let label = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("show-archived"))
            .and_then(|e| e.label);
        assert_eq!(label.as_deref(), expected);
    };
    project.sidebar.archived = true;
    send(
        Event::ProjectUpdated {
            project: project.clone(),
        },
        Some("Archived, 1"),
    );
    let place = |place| Event::ThreadPlaced {
        thread: "t0".into(),
        place,
    };
    send(place(ARCHIVED), Some("Archived, 2"));
    send(
        Event::ThreadStatusChanged {
            activity: None,
            thread: "t1".into(),
            status: ThreadStatus::Idle,
        },
        Some("Archived, 2"),
    );
    project.sidebar.archived = false;
    send(Event::ProjectUpdated { project }, Some("Archived, 1"));
    send(place(ACTIVE), None);
}

/// A thread arriving above the view, or one settling out of it, leaves the rows the reader is
/// looking at where they were.
#[test]
fn rows_coming_and_going_above_the_view_leave_the_reader_in_place() {
    let mut rt = big_runtime(600, 760.0);
    for _ in 0..12 {
        rt.wheel(200.0, 400.0, -300.0);
        frame(&mut rt);
    }
    rt.settle_all();
    frame(&mut rt);
    let reader = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("thread-t") && !k.contains("menu"))
        })
        .find(|e| e.rect[1] > 300.0)
        .and_then(|e| e.key)
        .unwrap();
    let y = y_of(&rt, &reader).unwrap();
    assert!(
        y_of(&rt, "projects-heading").is_none_or(|top| top < -1_000.0),
        "the reader scrolled well down the list"
    );
    // The newest thread arrives (top of its project), then the first thread settles away.
    rt.update(|s, _| {
        let mut threads = s.store.shell.threads.clone();
        let mut new = threads[0].clone();
        new.id = "t-new".into();
        new.updated_at = i64::MAX / 2;
        threads.insert(0, new);
        threads[1].sidebar.shelf = Shelf::Settled;
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Shell(ShellSnapshot {
                default_runtime_mode: Default::default(),
                agents: Vec::new(),
                seq: Seq(2),
                projects: s.store.shell.projects.clone(),
                threads,
            }),
        });
    });
    for _ in 0..30 {
        frame(&mut rt);
    }
    rt.settle_all();
    frame(&mut rt);
    let after = y_of(&rt, &reader).unwrap();
    assert!(
        (after - y).abs() < 1.0,
        "{reader} moved from {y:.1} to {after:.1}"
    );
}

/// A wheel step can cross the entire margin in one frame. The list still
/// covers the visible area without mounting several screens of extra rows.
#[test]
fn large_wheel_steps_keep_the_viewport_covered() {
    let mut rt = big_runtime(2_000, 760.0);
    rt.update(|s, _| s.appearance.look = crate::APP_LOOK);
    frame(&mut rt);
    for delta in [-3_000., -9_000., 6_000., -4_500., 1_500.] {
        rt.wheel(160., 400., delta);
        frame(&mut rt);
        let elements = rt.elements();
        let rows: Vec<_> = elements
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("row-thread-")))
            .collect();
        assert!(rows.len() < 120, "{} mounted", rows.len());
        for y in [240., 400., 560.] {
            assert!(
                rows.iter().any(|e| e.rect[1] <= y && e.rect[1] + e.rect[3] >= y),
                "no row at {y} after wheel step {delta}"
            );
        }
    }
}

/// Stepping through threads with the keyboard past the bottom of the view keeps the selected
/// row in view.
#[test]
fn stepping_past_the_view_brings_the_selected_row_into_it() {
    let mut rt = big_runtime(600, 760.0);
    let next = (
        Key::Command(']'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    for _ in 0..40 {
        key(&mut rt, next.0.clone(), next.1);
    }
    rt.settle_all();
    frame(&mut rt);
    let selected = rt.state.selected.clone().unwrap();
    let y = y_of(&rt, &format!("thread-{selected}")).expect("the selected row is built");
    assert!(
        (0.0..760.0).contains(&y),
        "{selected} is at {y:.1}, outside the window"
    );
}

/// The virtual list places the rows it hasn't built by heights it knows without laying them out
/// (`list::Index::height`), so a scroll offset maps to rows without measuring 10,000 of them. In
/// every section style, by project and by time and in the Inbox, each built row measures exactly
/// what the list knew.
#[test]
fn every_row_measures_the_height_the_list_knows_for_it() {
    for scene in [
        crate::scenes::hill::hill as fn(&mut State),
        crate::scenes::hill::sections_plain,
        crate::scenes::hill::sections_rule,
        crate::scenes::hill::by_time,
        crate::scenes::hill::inbox,
        scenes::sidebar_grouped,
        scenes::sidebar_filtered,
    ] {
        let (rt, _) = runtime(scene);
        let index = crate::sidebar::list::index(&rt.state);
        let mut checked = 0;
        for e in rt.elements() {
            let Some(i) = e
                .key
                .as_ref()
                .and_then(|k| index.keys.iter().position(|x| x == k))
            else {
                continue;
            };
            if let Some(known) = index.height(&rt.state, i) {
                assert!(
                    (e.rect[3] - known).abs() < 0.5,
                    "{} measures {:.1}, the list knew {known:.1}",
                    index.keys[i],
                    e.rect[3]
                );
                checked += 1;
            }
        }
        assert!(checked > 1, "the list draws its rows");
    }
}

/// An open Settled fold of thousands builds only the rows in its short scroll, not all of them on
/// every panel rebuild.
#[test]
fn an_open_fold_of_thousands_builds_only_the_rows_in_view() {
    let mut rt = big_runtime(2_000, 760.0);
    rt.update(|s, _| {
        let mut threads = s.store.shell.threads.clone();
        for thread in &mut threads {
            thread.sidebar.shelf = Shelf::Settled;
        }
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Shell(ShellSnapshot {
                default_runtime_mode: Default::default(),
                agents: Vec::new(),
                seq: Seq(2),
                projects: s.store.shell.projects.clone(),
                threads,
            }),
        });
    });
    frame(&mut rt);
    press(&mut rt, "fold-settled");
    rt.settle_all();
    frame(&mut rt);
    let element = |key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} is drawn"))
    };
    assert_eq!(element("fold-settled").label.as_deref(), Some("Settled, 2000"));
    let built = rt
        .elements()
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("row-fold-")))
        .count();
    assert!((1..20).contains(&built), "{built} of 2,000 settled rows built");
    let rows = element("fold-settled-rows");
    assert!(
        rows.rect[3] <= 6.0 * crate::theme::size::THREAD_TWO + 0.5,
        "the open fold scrolls past six rows: {:?}",
        rows.rect
    );
}

#[test]
fn a_scratch_folder_reads_scratch_wherever_a_list_names_its_project() {
    let mut s = State::default();
    scenes::sidebar_statuses(&mut s);
    let scratch = "p-scratch".into();
    assert_eq!(super::project_label(&s, &scratch).as_deref(), Some("Scratch"));
    assert_eq!(
        super::project_label(&s, &"p-ftll".into()).as_deref(),
        Some("ftll")
    );
    let hit = ftll_protocol::sidebar::SearchHit {
        thread: "t-scratch".into(),
        project: scratch,
        title: String::new(),
        snippet: None,
        item: None,
        field: Default::default(),
        marks: Vec::new(),
        machine: None,
        title_marks: Vec::new(),
    };
    assert_eq!(
        crate::search::place(&s, &hit),
        "Scratch",
        "a search hit, as Home's Recent and Archived"
    );
}

#[test]
fn working_precedes_groups_and_filtered_threads_open_on_their_machine() {
    let (mut rt, _) = runtime(scenes::sidebar_grouped);
    let top = |key: &str| rt.find(key).unwrap().1;
    assert!(top("group-working") < top("group-named-launch-week"));
    assert!(top("group-named-launch-week") < top("thread-t-build"));
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("thread-t-build"))
            .count(),
        1
    );
    press(&mut rt, "filter-threads");
    key(&mut rt, Key::Text("launch WEEK".into()), Mods::default());
    assert!(rt.find("thread-t-stream").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.contains("thread-t-build/") && e.text.as_deref() == Some("forge"))
    );
    press(&mut rt, "thread-t-build");
    assert_eq!(rt.state.selected, Some("t-build".into()));
    assert!(rt.find("sidebar-filter").is_none());
    press(&mut rt, "filter-threads");
    press(&mut rt, "filter-close");
    assert!(rt.find("group-working").is_some());
}

#[test]
fn project_identity_lists_each_checkout_and_never_exposes_origin_credentials() {
    use ftll_protocol::placement::Checkout;
    let (mut rt, sent) = runtime(|s| {
        scenes::sidebar_grouped(s);
        let project = &mut s.store.shell.projects[0];
        project.remote = Some("https://private@example.org/team/repo.git?token=secret".into());
        project.checkouts = vec![
            Checkout {
                machine: "forge".into(),
                path: "/src/one".into(),
            },
            Checkout {
                machine: "studio".into(),
                path: "/dev/two".into(),
            },
        ];
    });
    press(&mut rt, "project-menu-p-ftll");
    press(&mut rt, "menu-project-details");
    let rows = rt.elements();
    for label in ["example.org/team/repo", "/src/one", "forge", "/dev/two", "studio"] {
        assert!(
            rows.iter()
                .any(|e| e.path.contains("project-details/") && e.text.as_deref() == Some(label)),
            "{label}"
        );
    }
    assert!(
        rows.iter()
            .filter_map(|e| e.text.as_deref())
            .all(|t| !t.contains("private") && !t.contains("secret"))
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("identity-name").is_some());
    press(&mut rt, "identity-cancel");
    assert!(sent.take().is_empty());
    press(&mut rt, "project-menu-p-rune");
    press(&mut rt, "menu-project-setup");
    assert_eq!(
        rt.state.settings.context,
        ftll_protocol::settings::Level::Project {
            project: "p-rune".into()
        }
    );
}

#[test]
fn the_editor_picker_ignores_a_reply_for_the_previous_project() {
    use ftll_protocol::files::{self, Scope};
    let (mut rt, sent) = runtime(scenes::sidebar_grouped);
    press(&mut rt, "project-menu-p-ftll");
    press(&mut rt, "menu-project-editor");
    key(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, "project-menu-p-rune");
    press(&mut rt, "menu-project-editor");
    let scope = Scope::Project("p-rune".into());
    assert_eq!(
        sent.take(),
        [
            Command::Files(files::Command::Editors {
                scope: Scope::Project("p-ftll".into())
            }),
            Command::Files(files::Command::Editors { scope: scope.clone() }),
        ]
    );
    for (request, id) in [("r1", "cursor"), ("r2", "zed")] {
        rt.update(|s: &mut State, _| {
            s.apply(Update::Replied {
                request: RequestId(request.into()),
                reply: Reply::Workspace(files::Reply::Editors {
                    editors: vec![files::Editor {
                        id: id.into(),
                        name: id.into(),
                    }],
                }),
            })
        });
        frame(&mut rt);
        assert!(rt.find("project-editor-cursor").is_none());
    }
    press(&mut rt, "project-editor-zed");
    assert_eq!(
        sent.take(),
        [Command::Files(files::Command::Open {
            scope,
            path: String::new(),
            editor: "zed".into(),
            line: None
        })]
    );
}

#[test]
fn project_index_keeps_each_checkout_branch_and_saves_only_the_chosen_color() {
    use ftll_protocol::{git::WorktreeInfo, placement::Checkout, sidebar::ProjectColor};
    let (mut rt, sent) = runtime(|s| {
        scenes::sidebar_grouped(s);
        s.store.shell.projects.truncate(1);
        s.store.shell.threads.retain(|t| t.project.as_str() == "p-ftll");
        s.store.shell.projects[0].checkouts = [
            (crate::scenes::EXAMPLE_HOST, "/src/ftll"),
            ("studio", "/linked/ftll"),
        ]
        .map(|(host, path)| Checkout {
            machine: host.into(),
            path: path.into(),
        })
        .into();
    });
    press(&mut rt, "all-projects");
    assert!(rt.find("projects-index").is_some());
    let reply = |rt: &mut Runtime<State>, request: &str, path: &str, branch: &str| {
        let tree = |path: &str, branch: &str, main| WorktreeInfo {
            path: path.into(),
            branch: Some(branch.into()),
            head: None,
            main,
            ours: false,
        };
        rt.update(|s: &mut State, _| {
            s.apply(Update::Replied {
                request: request.into(),
                reply: Reply::Worktrees {
                    worktrees: vec![tree("/other", "unrelated", true), tree(path, branch, false)],
                },
            })
        });
        frame(rt);
    };
    rt.update(|s: &mut State, _| s.refresh_projects());
    reply(&mut rt, "r4", "/linked/ftll", "topic");
    reply(&mut rt, "r3", "/src/ftll", "main");
    reply(&mut rt, "r2", "/linked/ftll", "stale");
    let studio = "project-row-p-ftll-studio";
    let local = format!("project-row-p-ftll-{}", crate::scenes::EXAMPLE_HOST);
    for (key, words) in [(studio, ["topic", "1"]), (local.as_str(), ["main", "3"])] {
        for word in words {
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.path.contains(key) && e.text.as_deref() == Some(word)),
                "{key} missing {word}"
            );
        }
    }
    let (find, mods) = command('f');
    key(&mut rt, find, mods);
    key(&mut rt, Key::Text("TOPIC".into()), Mods::default());
    assert!(rt.find(&local).is_none() && rt.find(studio).is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find(&local).is_some());
    press(&mut rt, studio);
    press(&mut rt, "identity-edit");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.contains("identity-color-mint/") && e.key.as_deref() == Some("color-check"))
    );
    press(&mut rt, "identity-color-coral");
    sent.take();
    press(&mut rt, "identity-save");
    assert_eq!(
        sent.take(),
        [Command::ProjectIdentity {
            project: "p-ftll".into(),
            name: "ftll".into(),
            icon: None,
            color: Some(ProjectColor::Coral),
        }]
    );
    assert_eq!(rt.state.store.shell.projects[0].sidebar.color, ProjectColor::Mint);
    rt.update(|s: &mut State, _| {
        let mut project = s.store.shell.projects[0].clone();
        project.sidebar.color = ProjectColor::Coral;
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(20),
                at: 20,
                event: Event::ProjectUpdated { project },
            }),
        });
    });
    frame(&mut rt);
    rt.settle_all();
    frame(&mut rt);
    let mark = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("project-mark-p-ftll"))
        .unwrap();
    assert_eq!(
        mark.text_color,
        Some(crate::organize::identity::color(
            &theme::Theme::new(true),
            ProjectColor::Coral
        ))
    );
    press(&mut rt, studio);
    press(&mut rt, "identity-edit");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.contains("identity-color-coral/") && e.key.as_deref() == Some("color-check"))
    );
    key(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, "projects-new");
    assert!(rt.find("new-project-name").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, "projects-add");
    assert!(rt.state.scripts.clone.is_some());
    key(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, "history-back");
    assert!(rt.find("projects-index").is_none());
    press(&mut rt, "all-projects");
    assert!(rt.find("projects-index").is_some());
    press(&mut rt, "thread-t-stream");
    assert!(rt.find("projects-index").is_none());
}
