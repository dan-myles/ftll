//! The palette driven like a user: ⌘K, typing, arrows, return, and what it remembers.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::{Command, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::keys::Files;
use crate::{scenes, view};

#[derive(Default)]
struct Sent(Mutex<Vec<Command>>);

impl Outbox for Sent {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

#[derive(Default)]
struct Saved(Mutex<Vec<(&'static str, String)>>);

impl Files for Saved {
    fn save(&self, name: &'static str, contents: String) {
        self.0.lock().unwrap().push((name, contents));
    }
    fn save_now(&self, name: &'static str, contents: String) {
        self.save(name, contents);
    }
}

fn runtime() -> (Runtime<State>, Arc<Saved>) {
    let saved = Arc::new(Saved::default());
    let mut state = State::default();
    scenes::sidebar_statuses(&mut state);
    state.outbox = Some(Arc::new(Sent::default()));
    state.keys.files = Some(saved.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, saved)
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn command_k(rt: &mut Runtime<State>) {
    key(
        rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
}

#[test]
fn the_palette_opens_in_a_frame_filters_runs_and_remembers() {
    let (mut rt, saved) = runtime();
    rt.update(|s: &mut State, _| s.deselect());
    rt.frame(1.0 / 60.0);
    rt.check_live_only(false);
    let rebuilds = rt.stats.rebuilds;
    command_k(&mut rt);
    assert_eq!(rt.stats.rebuilds - rebuilds, 1, "the glass needs no second build");
    assert_eq!(
        rt.state.appearance.blur.holder(),
        Some(super::view::PALETTE_GLASS)
    );
    assert!(rt.state.palette.open);
    assert!(
        rt.find("palette-query").is_some(),
        "the query field is drawn in the frame ⌘K opened it"
    );
    // Before typing: what waits on you comes first, under its heading.
    assert!(rt.find("palette-thread-t-approve").is_some());
    // Without an open thread, actions that need one aren't offered.
    let offers = |s: &State, id: &str| {
        s.palette
            .items
            .iter()
            .any(|it| matches!(it.pick, super::Pick::Action(i) if crate::keys::registry()[i].id == id))
    };
    assert!(!offers(&rt.state, "thread.pin"));
    assert!(offers(&rt.state, "sidebar.toggle"));

    key(&mut rt, Key::Text(">zzzzzz".into()), Mods::default());
    assert!(rt.state.palette.shown.is_empty());
    assert!(rt.find("palette-no-command").is_some());
    assert!(rt.find("palette-new-draft").is_none());
    rt.click("palette-query-clear");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("palette-thread-t-approve").is_some());
    key(&mut rt, Key::Text("migration".into()), Mods::default());
    let first = rt.state.palette.shown[0].1 as usize;
    assert_eq!(
        rt.state.palette.items[first].label,
        "Run the migration on staging"
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(!rt.state.palette.open);
    assert_eq!(rt.state.selected, Some("t-approve".into()));

    // A command, chosen with the arrows, through `>`.
    command_k(&mut rt);
    assert!(offers(&rt.state, "thread.pin"), "with a thread open, Pin applies");
    key(&mut rt, Key::Text(">hide sidebar".into()), Mods::default());
    assert!(
        rt.state
            .palette
            .shown
            .iter()
            .all(|&(_, i)| matches!(rt.state.palette.items[i as usize].pick, super::Pick::Action(_))),
        "`>` lists actions only"
    );
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Up, Mods::default());
    let closed = rt.state.sidebar.closed;
    key(&mut rt, Key::Enter, Mods::default());
    assert_ne!(rt.state.sidebar.closed, closed, "Show or hide the sidebar ran");

    // Both picks are recent, newest first, and saved for the next launch.
    assert_eq!(
        rt.state.palette.recents,
        ["action:sidebar.toggle", "thread:t-approve"]
    );
    let window = saved
        .0
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(n, _)| *n == ftll_client::userdata::WINDOW)
        .map(|(_, c)| c.clone())
        .unwrap();
    assert_eq!(
        crate::keys::Remembered::parse(&window).recents,
        rt.state.palette.recents
    );
    command_k(&mut rt);
    assert_eq!(rt.state.palette.shown[0].0, super::Section::Recent);
    let first = rt.state.palette.shown[0].1 as usize;
    assert_eq!(rt.state.palette.items[first].label, "Show or hide the sidebar");
    // The waiting thread moves to Recent exactly once. Switching to commands reuses the
    // same index, but only the action remains in Recent.
    let recent = |s: &State| {
        s.palette
            .shown
            .iter()
            .take_while(|(section, _)| *section == super::Section::Recent)
            .map(|&(_, i)| s.palette.items[i as usize].pick.key())
            .collect::<Vec<_>>()
    };
    assert_eq!(recent(&rt.state), rt.state.palette.recents);
    assert_eq!(
        rt.state
            .palette
            .shown
            .iter()
            .filter(|&&(_, i)| rt.state.palette.items[i as usize].pick.is("thread:t-approve"))
            .count(),
        1
    );
    key(&mut rt, Key::Text(">".into()), Mods::default());
    assert_eq!(recent(&rt.state), ["action:sidebar.toggle"]);
    // ⌘K again closes it; escape does too.
    command_k(&mut rt);
    assert!(!rt.state.palette.open);
}

/// Recents are matched without making each item's key (Q2): a pick is its own key and no other.
#[test]
fn a_pick_is_its_key_and_no_other() {
    use super::Pick;
    let picks = [
        Pick::Thread("t:1".into()),
        Pick::Thread("t".into()),
        Pick::Project("t:1".into()),
        Pick::Action(0),
        Pick::Action(1),
        Pick::Machine("m".into()),
        Pick::Swarm("t:1".into()),
        Pick::Message(3),
    ];
    for (i, a) in picks.iter().enumerate() {
        for (j, b) in picks.iter().enumerate() {
            assert_eq!(
                a.is(&b.key()),
                i == j,
                "{:?} against the key of {:?}",
                a.key(),
                b.key()
            );
        }
    }
    assert!(!Pick::Thread("t".into()).is("thread"));
}

#[test]
fn the_palette_can_reach_every_waiting_thread_without_building_them_all() {
    // One thread in four needs approval, and the empty query offers every one.
    let state = crate::sidebar::tests::big_shell(4_000);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    command_k(&mut rt);
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|key| key.starts_with("palette-thread-"))
        })
        .count();
    assert!(rt.find("palette-thread-t2").is_some());
    assert!(mounted < 100, "{mounted} thread rows mounted");
    rt.update(|s, _| s.palette_move(998));
    key(&mut rt, Key::Down, Mods::default());
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("palette-thread-t3998").is_some());
    rt.click("palette-thread-t3998");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, Some("t3998".into()));
}

#[test]
fn a_search_finds_unlisted_threads_and_tracks_a_replaced_shell() {
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Seq, ShellSnapshot, StreamItem};

    let mut s = crate::sidebar::tests::big_shell(400);
    for thread in &mut s.store.shell.threads[..100] {
        thread.title = "Hide sidebar".into();
    }
    s.store.shell.threads[395].title = "Zürich schedule".into();
    s.store.shell.threads[394].sidebar.shelf = ftll_protocol::Shelf::Archived;
    s.palette.recents = vec!["thread:t394".into(), "thread:t399".into()];
    let mut rt = Runtime::new(s, view, (1180.0, 900.0), Env::new(true, 2.0));
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    command_k(&mut rt);
    assert!(rt.find("palette-thread-t399").is_some());
    assert!(rt.find("palette-thread-t394").is_none());
    assert!(
        !rt.state
            .palette
            .items
            .iter()
            .any(|item| item.pick.is("thread:t395"))
    );
    // A full page of exact thread names must not crowd the command out of > results.
    key(&mut rt, Key::Text(">hide sidebar".into()), Mods::default());
    assert!(rt.find("palette-action-sidebar.toggle").is_some());
    rt.click("palette-query-clear");
    rt.frame(1. / 60.);
    key(&mut rt, Key::Text("zürich".into()), Mods::default());
    assert!(rt.find("palette-thread-t395").is_some());

    // A reconnect can replace the shell between keystrokes without advancing its cursor.
    rt.update(|s, _| {
        let shell = &s.store.shell;
        let mut threads = shell.threads.clone();
        threads.swap(0, 395);
        threads[0].title = "Zürich timetable".into();
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Shell(ShellSnapshot {
                seq: Seq(1),
                default_runtime_mode: Default::default(),
                agents: Vec::new(),
                projects: shell.projects.clone(),
                threads,
            }),
        });
    });
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Text(" timetable".into()), Mods::default());
    assert!(rt.find("palette-thread-t395").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.selected, Some("t395".into()));
}

#[test]
fn live_status_search_matches_a_fresh_index_after_each_batch() {
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Event, EventRecord, Seq, Shelf, StreamItem, ThreadStatus};

    let mut s = crate::sidebar::tests::big_shell(400);
    s.store.shell.projects[1].sidebar.archived = true;
    for (i, thread) in s.store.shell.threads.iter_mut().enumerate() {
        if i % 13 == 0 {
            thread.sidebar.shelf = Shelf::Archived;
        }
        // More than LIMIT tied waiting rows. When t2 stops waiting, an
        // unseen match must replace it even though t2 is now first.
        thread.status = if i % 3 == 2 {
            ThreadStatus::NeedsApproval
        } else {
            ThreadStatus::Idle
        };
    }
    s.palette.open = true;
    s.palette.recents = vec!["thread:t399".into(), "thread:t13".into(), "thread:t3".into()];
    let queries = ["thread", "project-3", "", ">new", "number 9", "absent"];
    let mut seed = 23u32;
    let mut seq = 1;
    for batch in 0..120 {
        let query = queries[batch / 20];
        s.palette.query = rune::TextEdit::new(query);
        s.palette_refresh();
        let closed = batch % 5 == 4;
        if closed {
            if let Some(&(_, item)) = s.palette.shown.last() {
                let key = s.palette.items[item as usize].pick.key();
                s.palette.remember_pick(item as usize, key);
            }
            s.close_palette();
        }
        // Some updates land together before a frame, including ties outside
        // the top 60, archived rows and transitions into and out of Waiting.
        for _ in 0..1 + batch % 3 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let thread = format!("t{}", if batch < 3 { 2 } else { seed % 400 });
            let status = match batch % 11 {
                1 => ThreadStatus::NeedsApproval,
                8 => ThreadStatus::NeedsInput,
                9 => ThreadStatus::Failed,
                _ => ThreadStatus::Running,
            };
            seq += 1;
            s.apply(Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(EventRecord {
                    seq: Seq(seq),
                    at: seq as i64,
                    event: Event::ThreadStatusChanged {
                        activity: None,
                        thread: thread.as_str().into(),
                        status,
                    },
                }),
            });
        }
        assert!(s.palette.reordered, "batch {batch} rebuilt the index");
        // Mentions need the shell's order, independent of palette ranking and the result cap.
        let project = &s.store.shell.projects[2].id;
        let word = ["thread", "number 3", "project-2", "/"][batch % 4];
        let titles = super::matching_titles(&s, Some(project), word).unwrap();
        let expected = s
            .store
            .shell
            .threads_in(project)
            .filter(|t| t.sidebar.shelf != Shelf::Archived && t.title.to_lowercase().contains(word));
        assert!(titles.eq(expected), "mention order at batch {batch}");
        // The palette omits an archived project. Sidebar search still needs its active threads.
        assert!(super::matching_titles(&s, None, word).is_none());
        if closed {
            assert_eq!(s.palette.indexed, Some(super::thread_source(&s)));
            s.palette.open = true;
            s.palette.query = rune::TextEdit::new(query);
        }
        assert!(s.palette_refresh());
        let kept = std::mem::take(&mut s.palette);
        s.palette.open = true;
        s.palette.query = kept.query.clone();
        s.palette.recents.clone_from(&kept.recents);
        s.palette_refresh();
        assert_eq!(kept.items, s.palette.items, "batch {batch}");
        assert_eq!(kept.shown, s.palette.shown, "batch {batch}");
        if !kept.folded.is_empty() {
            let limit = super::index::LIMIT;
            assert!(kept.hits.len() <= limit + 1);
            assert_eq!(
                &kept.hits[..kept.hits.len().min(limit)],
                s.palette.hits,
                "batch {batch}"
            );
        }
        assert_eq!(kept.recent_rows, s.palette.recent_rows);
        assert_eq!(kept.waiting_rows, s.palette.waiting_rows, "batch {batch}");
        s.palette = kept;
    }
}

#[test]
fn the_palette_keeps_a_contested_blur_solid_until_it_closes() {
    use crate::theme::glass::Admission;
    let view = |s: &State, cx: &mut rune::Cx<State>| {
        let menu = s.sidebar.closed.then(|| {
            rune::el()
                .key(crate::appearance::MENU_GLASS)
                .size(20., 20.)
                .on_mount(|s: &mut State, _| s.admit_menu())
        });
        rune::col()
            .w_full()
            .h_full()
            .children(menu)
            .child(super::view::view(s, &s.theme(cx), cx.window_size()))
    };
    let mut rt = Runtime::new(State::default(), view, (1180., 900.), Env::new(true, 2.));
    rt.poll = Some(app::poll);
    let blur = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("palette"))
            .unwrap()
            .backdrop_blur
    };
    // Both request the same slot in one frame. The menu mounts first.
    rt.update(|s, tx| {
        s.sidebar.closed = true;
        s.open_palette(tx);
    });
    rt.frame(0.);
    assert_eq!(rt.state.palette.admission, Admission::Solid);
    assert_eq!(blur(&rt), 0.);
    rt.update(|s, _| s.sidebar.closed = false);
    rt.settle_all();
    for _ in 0..4 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.appearance.blur.holder(), None);
    assert_eq!(blur(&rt), 0.);
    rt.update(|s, _| s.close_palette());
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.update(|s, tx| s.open_palette(tx));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.palette.admission, Admission::Blur);
    assert!(blur(&rt) > 0.);
    rt.check_live_only(false);
    rt.settle_all();
    rt.frame(1. / 60.);
    let commits = rt.stats.commits;
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.stats.commits, commits, "open glass rebuilt at rest");
    rt.update(|s, _| s.close_palette());
    for _ in 0..90 {
        rt.frame(1. / 60.);
    }
    assert_eq!(
        rt.state.appearance.blur.holder(),
        None,
        "the exit released the slot"
    );
}

/// A modal sheet holds the screen, so ⌘K does nothing over one. Over a popover the palette opens,
/// dismisses it, and holds the window's one blur, so nothing frosted sits over its rows (Q2). The
/// sheet's glass drawn over the palette blurred again on every palette frame.
#[test]
fn command_k_waits_for_a_sheet_and_the_palette_holds_the_blur_over_a_popover() {
    let scene = |name: &str| scenes::SCENES.iter().find(|(n, _)| *n == name).unwrap().1;
    let open = |name: &str| {
        let mut state = State::default();
        scene(name)(&mut state);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view, (1440.0, 900.0), env);
        rt.on_key = Some(app::on_key);
        rt.poll = Some(app::poll);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        rt
    };
    let mut rt = open("machines-pair");
    assert!(rt.find("pair-dialog").is_some());
    command_k(&mut rt);
    assert!(!rt.state.palette.open, "⌘K over a sheet opens nothing");
    assert!(rt.find("pair-dialog").is_some());

    let mut rt = open("git-workspace-menu");
    assert!(rt.state.git.menu.is_some(), "the popover is open");
    command_k(&mut rt);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.palette.open, "a popover leaves ⌘K alone");
    assert!(
        rt.state.git.menu.is_none(),
        "and goes, as on macOS: anchored, it drew over the palette"
    );
    let frosted: Vec<_> = rt
        .elements()
        .iter()
        .filter(|e| e.backdrop_blur > 0.0)
        .map(|e| e.key.clone())
        .collect();
    assert_eq!(frosted, [Some(crate::palette::view::PALETTE_GLASS.to_owned())]);

    // A toast stays up under the palette, drawn solid.
    let mut rt = open("sidebar-toast");
    let toast = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some(crate::appearance::TOAST_GLASS))
            .map(|e| e.backdrop_blur)
    };
    assert!(
        toast(&rt).is_some_and(|blur| blur > 0.0),
        "the toast holds the blur"
    );
    command_k(&mut rt);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.palette.open);
    assert_eq!(toast(&rt), Some(0.0), "the toast stays, solid under the palette");
}
