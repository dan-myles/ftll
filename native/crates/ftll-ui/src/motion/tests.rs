//! Motion (A1): what moves, that it moves without snapping, that it holds the frame budget, and
//! that the window rests after it, in full motion and under Reduce Motion.

use std::time::Instant;

use ftll_client::{Topic, Update};
use ftll_protocol::{Event, ShellSnapshot, StreamItem, ThreadStatus};
use rune::motion_gate::{self, Run};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::scenes::SCENES;
use crate::scenes::motion::machines;

const WINDOW: (f32, f32) = (1180.0, 760.0);

/// Every scene that plays a script: each beat of the app, the dream and the batch.
fn motion_scenes() -> impl Iterator<Item = (&'static str, fn(&mut State))> {
    SCENES
        .iter()
        .filter(|(name, _)| name.starts_with("motion-"))
        .copied()
}

/// Runs `check` on each item over `RUST_TEST_THREADS` threads (4 when unset) and returns the
/// results in the items' order. Each item builds its own runtime; the threads share nothing else.
fn par_map<I: Sync, T: Send>(items: &[I], check: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4usize)
        .clamp(1, items.len().max(1));
    let mut found: Vec<(usize, T)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut found = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return found;
                        };
                        found.push((i, check(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    found.sort_by_key(|(i, _)| *i);
    found.into_iter().map(|(_, t)| t).collect()
}

fn open(scene: fn(&mut State), reduced: bool) -> Runtime<State> {
    let mut state = State::default();
    scene(&mut state);
    let mut rt = Runtime::new(
        state,
        app::view,
        WINDOW,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.poll = Some(app::poll);
    rt.on_key = Some(app::on_key);
    rt.set_system_reduced_motion(reduced);
    rt
}

#[test]
fn beats_are_the_changes_a_user_sees_happen() {
    let store = ftll_client::Store::default();
    let shell = |event| super::event(Topic::Shell, 1, event);
    assert!(super::beat(
        &store,
        &shell(Event::ThreadStatusChanged {
            activity: None,
            thread: "t".into(),
            status: ThreadStatus::NeedsApproval,
        })
    ));
    assert!(super::beat(
        &store,
        &shell(Event::ThreadDeleted { thread: "t".into() })
    ));
    assert!(super::beat(
        &store,
        &super::event(
            Topic::Thread("t".into()),
            1,
            Event::RunFinished {
                thread: "t".into(),
                run: "r".into(),
                outcome: ftll_protocol::RunOutcome::Completed,
            },
        )
    ));
    // A thread's checkout changing, once the app has shown its status, and not before.
    let git = Update::Stream {
        topic: Topic::Thread("t".into()),
        item: StreamItem::Git(ftll_protocol::GitStatus::default()),
    };
    assert!(!super::beat(&store, &git), "a first status lands at once");
    let mut shown = ftll_client::Store::default();
    shown.git.insert("t".into(), ftll_protocol::GitStatus::default());
    assert!(super::beat(&shown, &git), "a new status over one shown moves");
    // A new thread named by its agent: its new title rises in.
    assert!(super::beat(
        &store,
        &shell(Event::ThreadTitled {
            thread: "t".into(),
            title: "Fix the login bug".into(),
        })
    ));
    // Streamed text grows in place; a snapshot (a thread opened, a resync) lands at once.
    assert!(!super::beat(
        &store,
        &super::event(
            Topic::Thread("t".into()),
            2,
            Event::ItemTextAppended {
                thread: "t".into(),
                item: "i".into(),
                text: " more".into(),
            },
        )
    ));
    let snapshot = Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: ftll_protocol::Seq(1),
            projects: Vec::new(),
            threads: Vec::new(),
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    };
    assert!(!super::beat(&store, &snapshot));
    // A whole-value stream moves when it replaces one the app showed, not when it first comes.
    let queue = || Update::Stream {
        topic: Topic::Queue,
        item: StreamItem::Queue(Box::default()),
    };
    let mut store = store;
    assert!(!super::beat(&store, &queue()));
    store.apply(queue());
    assert!(super::beat(&store, &queue()));
    // Export, import, backup (P3): the backups listed again move; their first listing doesn't.
    let backups = || Update::Replied {
        request: ftll_protocol::RequestId("r1".into()),
        reply: ftll_protocol::Reply::Backup(ftll_protocol::backup::Reply::Status {
            status: Default::default(),
        }),
    };
    let mut s = State::default();
    assert!(!super::ui_beat(&s, &backups()));
    s.settings.backups.status = Some(Default::default());
    assert!(super::ui_beat(&s, &backups()));
}

/// Plays a scene's script to its end and 1.5 s past it (springs land well inside that); returns
/// the frames (at 120 Hz) still drawing in the next half second and any timer seen then.
fn play_out(rt: &mut Runtime<State>) -> (usize, Option<std::time::Duration>) {
    let dt = 1.0 / 120.0;
    rt.frame(0.0);
    let mut left = 120 * 30;
    while rt.state.motion.scripted() && left > 0 {
        rt.frame(dt);
        left -= 1;
    }
    assert!(left > 0, "the script ends");
    // The final onboarding illustration loops until it leaves the viewport.
    // Verify that the script and the form can still sleep independently.
    if !rt.state.motion.reduced() && (rt.find("mercury").is_some() || rt.find("mercury-still").is_some()) {
        rt.set_viewport((640., WINDOW.1), 2.);
        rt.frame(0.);
        assert!(rt.find("onboarding-panel").is_none());
    }
    for _ in 0..180 {
        rt.frame(dt);
    }
    let mut drawing = 0;
    let mut wake = rt.next_wake();
    for _ in 0..60 {
        drawing += usize::from(rt.frame(dt));
        wake = wake.or_else(|| rt.next_wake());
    }
    (drawing, wake)
}

#[test]
fn every_motion_scene_comes_to_rest_in_full_and_reduced_motion() {
    // Include static loading, empty and recovery screens. Only a visible
    // activity mark may keep ticking, and never under Reduce Motion.
    let states = SCENES
        .iter()
        .filter(|(name, _)| {
            name.starts_with("state-")
                || matches!(
                    *name,
                    "settings-repositories-edit"
                        | "settings-repository-limit-sheet"
                        | "settings-this-mac-other"
                        | "settings-this-mac-remove"
                        | "settings-this-mac-confirm"
                        | "git-actions-menu"
                        | "git-connect-github"
                        | "git-commit-changes"
                        | "git-actions-sheet-writing"
                        | "git-push-preview"
                        | "git-push-hooks"
                        | "git-hook-preview"
                        | "git-push-inbox"
                        | "restore-confirm"
                        | "git-review-comments"
                )
        })
        .copied();
    let scenes: Vec<_> = motion_scenes().chain(states).collect();
    let wrong = par_map(&scenes, |&(name, scene)| {
        let mut wrong = Vec::new();
        for reduced in [false, true] {
            let mut rt = open(scene, reduced);
            let (drawing, wake) = play_out(&mut rt);
            // A live mark steps 12 times a second. Its reduced pose needs no timer.
            let live = rt.state.live() && !reduced;
            let rests = if live {
                drawing <= 7
            } else {
                drawing == 0 && wake.is_none()
            };
            if !rests {
                wrong.push(format!(
                    "{name} (reduced {reduced}, live {live}): {drawing} frames drawn at rest, next wake {wake:?}"
                ));
            }
        }
        wrong
    })
    .concat();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[track_caller]
fn check_clock(moving: bool, rt: &mut Runtime<State>) {
    let (draws, wake) = play_out(rt);
    let tick = rt.state.appearance.pacer.tick();
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
    }
    let ticks = rt.state.appearance.pacer.tick() - tick;
    if moving {
        assert_eq!(ticks, 6, "the visible sweep steps at 12 Hz");
        assert!(wake.is_some(), "the visible sweep keeps a timer");
    } else {
        assert_eq!(ticks, 0, "the clock itself must stop");
        assert_eq!((draws, wake), (0, None), "a still sweep lets the window sleep");
    }
}

/// A streaming agent can keep working behind another screen. Its sweep wakes the
/// window only while it can be seen moving.
#[test]
fn the_activity_clock_stops_and_resumes_with_the_visible_sweep() {
    let mut rt = open(crate::scenes::streaming, false);
    check_clock(true, &mut rt);
    rt.set_system_reduced_motion(true);
    check_clock(false, &mut rt);
    rt.set_system_reduced_motion(false);
    check_clock(true, &mut rt);
    rt.update(|s, _| s.open_brief());
    check_clock(false, &mut rt);
    rt.update(|s, _| s.close_entry());
    check_clock(true, &mut rt);

    rt.click("rail-issues");
    check_clock(false, &mut rt);
    assert!(rt.state.running() && rt.find("issues").is_some());
    rt.click("rail-issues");
    check_clock(true, &mut rt);

    // Scrolling the sweep out of sight must leave the thread running, but
    // the window can sleep until the reader jumps back down.
    rt.update(|s, _| {
        s.apply(super::event(
            Topic::Thread("t-stream".into()),
            10,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "i4".into(),
                text: "\n\nMore text to scroll above the activity strip.".repeat(40),
            },
        ));
    });
    check_clock(true, &mut rt);
    for _ in 0..4 {
        rt.wheel(900., 300., 240.);
        rt.frame(1. / 60.);
    }
    assert!(rt.state.running() && !rt.state.transcript.at_bottom);
    check_clock(false, &mut rt);
    rt.click("jump-latest");
    check_clock(true, &mut rt);
    rt.set_live_visible(false);
    check_clock(false, &mut rt);
    rt.set_live_visible(true);
    check_clock(true, &mut rt);

    // A status label has no clock of its own, even on the first frame
    // after the sweep stops. Wait out the last scheduled sweep tick.
    let stopped = super::event(
        Topic::Thread("t-stream".into()),
        11,
        Event::ThreadStatusChanged {
            activity: None,
            thread: "t-stream".into(),
            status: ThreadStatus::Failed,
        },
    );
    rt.update(move |s, tx| super::apply(s, stopped, tx));
    rt.frame(1. / 120.);
    rt.frame(0.1);
    assert!(!rt.state.running());
    assert_eq!(rt.next_wake(), None, "a static status scheduled a wake");

    // Even an idle thread shows a live Loading strip until its snapshot arrives.
    let mut rt = open(crate::scenes::sidebar_statuses, false);
    assert!(!rt.state.running());
    check_clock(true, &mut rt);
    assert!(rt.find("transcript-empty").is_some());

    // The shell can still say Running when the transcript failed to load.
    let mut rt = open(crate::scenes::streaming, false);
    rt.frame(0.);
    rt.update(|s, tx| {
        let unavailable = Update::Unavailable {
            topic: Topic::Thread("t-stream".into()),
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Internal, "Too large"),
        };
        super::apply(s, unavailable, tx);
    });
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    let opacity = rt.presented("transcript-status").unwrap().1;
    assert!(opacity > 0. && opacity < 1., "thread error opacity {opacity}");
    check_clock(false, &mut rt);
    assert!(rt.find("retry-load").is_some());

    let mut rt = open(crate::thread::scenes::starting, false);
    check_clock(true, &mut rt);
    assert!(rt.find("live").is_some(), "the first item has yet to arrive");
}

#[test]
fn welcome_returns_with_its_action_and_then_sleeps() {
    for reduced in [false, true] {
        let mut rt = open(crate::onboarding::scenes::welcome_here, reduced);
        rt.frame(0.);
        rt.update(|s, tx| {
            s.onboarding_continue();
            tx.animated();
        });
        for _ in 0..40 {
            rt.frame(1. / 60.);
        }
        assert!(rt.find("welcome").is_none());
        rt.update(|s, tx| {
            s.onboarding_back();
            tx.animated();
        });
        for _ in 0..6 {
            rt.frame(1. / 60.);
            let panel = rt.presented("onboarding-panel").unwrap().0;
            let drag = rt.presented("onboarding-panel-drag").unwrap().0;
            assert!((panel[2] - drag[2]).abs() < 0.5);
        }
        assert!(rt.presented("welcome").unwrap().1 > 0.1, "blank Welcome page");
        check_clock(false, &mut rt);
    }
}

#[test]
fn the_action_changes_without_double_lettering_or_shifting_the_sweep() {
    for reduced in [false, true] {
        let mut rt = open(crate::scenes::motion::thread, reduced);
        rt.frame(0.);
        let anchors =
            |rt: &Runtime<State>| ["live-mark", "dither-1000"].map(|key| rt.presented(key).unwrap().0[0]);
        let start = anchors(&rt);
        let mut writing = false;
        let mut working = false;
        // The last words land at 300 ms, before a tool arrives at 700 ms.
        for _ in 0..40 {
            rt.frame(1. / 60.);
            let elements = rt.elements();
            let mut labels = elements.iter().filter_map(|e| {
                e.text
                    .as_deref()
                    .filter(|t| matches!(*t, "Writing" | "Working") && e.opacity > 0.)
            });
            let label = labels.next().expect("visible action");
            assert!(labels.next().is_none(), "two actions share one line");
            writing |= label == "Writing";
            working |= label == "Working";
            for (x, origin) in anchors(&rt).into_iter().zip(start) {
                assert!((x - origin).abs() < 0.5, "action shifted from {origin} to {x}");
            }
        }
        assert!(writing && working);
    }
}

#[test]
fn a_late_model_keeps_the_selected_file_in_place() {
    for reduced in [false, true] {
        let mut rt = open(crate::composer::scenes::mentions_arrive, reduced);
        rt.frame(0.);
        let mut origin = None;
        let mut faded_in = false;
        // Down picks the second file at 0.6 s, the catalog lands at 1.2 s
        // and Return accepts the highlighted row at 1.9 s.
        for frame in 1..114 {
            rt.frame(1. / 60.);
            if frame < 66 {
                continue;
            }
            let (rect, opacity) = rt
                .presented("mention-file-tests/flash_test.rs")
                .expect("selected file");
            assert_eq!(opacity, 1., "file re-entered at frame {frame}");
            let start = origin.get_or_insert(rect);
            assert!(
                rect.iter().zip(start.iter()).all(|(a, b)| (a - b).abs() < 0.5),
                "file moved at frame {frame}: {start:?} → {rect:?}"
            );
            if let Some((_, opacity)) = rt.presented("mention-model-opencode/deepseek-v4.1-flash-free") {
                faded_in |= opacity > 0. && opacity < 1.;
            }
        }
        assert!(reduced || faded_in, "model appeared without a transition");
        assert!(
            rt.find("mention-model-opencode/deepseek-v4.1-flash-free")
                .is_some()
        );
        rt.frame(1. / 60.);
        assert_eq!(
            rt.state.composer.draft.text,
            "Check the transition in @tests/flash_test.rs "
        );
    }
}

#[test]
fn a_tool_verb_keeps_its_target_in_place_when_it_finishes() {
    use crate::i18n::Translate;
    use crate::theme::Language;

    for (language, scale) in [(Language::English, 1.0), (Language::Spanish, 1.12)] {
        for reduced in [false, true] {
            let mut rt = open(crate::scenes::motion::thread, reduced);
            rt.state.keys.remembered.language = language;
            rt.set_system_text_scale(scale);
            rt.frame(0.);
            // Sample the settled command before and after completion at 1.4 s.
            for _ in 0..72 {
                rt.frame(1. / 60.);
            }
            let target = |rt: &Runtime<State>| {
                let (rect, opacity) = rt.presented("line-i5-detail").expect("command");
                assert_eq!(opacity, 1., "command faded with its verb");
                rect[0]
            };
            let start = target(&rt);
            let mut verbs = Vec::new();
            for frame in 72..102 {
                let x = target(&rt);
                assert!(
                    (x - start).abs() < 0.5,
                    "command moved at frame {frame}: {start} → {x}"
                );
                let verb = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("line-i5-verb") && e.opacity > 0.)
                    .and_then(|e| e.text)
                    .expect("visible verb");
                verbs.push(verb);
                rt.frame(1. / 60.);
            }
            verbs.dedup();
            assert_eq!(verbs, [language.tr("Running"), language.tr("Ran")]);
        }
    }
}

#[test]
fn an_agent_waiting_for_an_answer_can_stop_but_has_no_sweep() {
    use crate::approvals::scenes;
    for scene in [scenes::approval_command, scenes::question] {
        let mut rt = open(scene, false);
        check_clock(false, &mut rt);
        assert!(rt.find("stop").is_some() && rt.find("needs-attention").is_some());
        assert!(rt.find("live").is_none());
    }

    // The card's answer and the change back to Running reach the transcript.
    let mut rt = open(crate::scenes::motion::approval, false);
    check_clock(true, &mut rt);
    assert!(rt.find("needs-attention").is_none() && rt.find("live").is_some());
}

#[test]
fn the_dream_clock_tracks_the_band_and_texture_setting() {
    // Only the band drifts. Stop as soon as it leaves the reader, even
    // while the rest of the card remains on screen.
    let mut rt = open(crate::hub::dreams::scenes::dreaming, false);
    rt.set_viewport((1180., 520.), 2.0);
    check_clock(true, &mut rt);
    rt.click("memory-dreams");
    check_clock(true, &mut rt);
    rt.wheel(850., 320., -140.);
    check_clock(false, &mut rt);
    let top = rt.presented("memory-reader").unwrap().0[1];
    let [_, y, _, h] = rt.presented("dream-card-7").unwrap().0;
    assert!(y + crate::theme::parts::BAND <= top && y + h > top);
    rt.wheel(850., 320., 140.);
    check_clock(true, &mut rt);
    rt.update(|s, _| s.appearance.texture = crate::theme::Texture::Off);
    check_clock(false, &mut rt);
    rt.update(|s, _| s.appearance.texture = crate::theme::Texture::Quiet);
    check_clock(true, &mut rt);
}

/// The kinds of motion-gate finding that mean something snapped, blinked or went the wrong way.
/// The others (`ink-overlap` while a form cross-fades, `excursion` as rows travel, `jerk` as a
/// spring retargets) describe motion that is meant; the test prints them for the report.
const SNAPS: &[&str] = &[
    "snap",
    "flash",
    "pop-in",
    "pop-out",
    "appear-then-jump",
    "jump",
    "offset-jump",
    "reversal",
    "remount",
    "bad-handover",
    "text-swap",
    "wakes-after-end",
];

/// Rune reports intersecting ink even when another layer hides it. Require
/// the moving row's solid panel to paint between the two titles on every frame.
fn check_sidebar_titles(scene: &str, rec: &motion_gate::Recording) {
    let mut frames = vec![(Vec::new(), Vec::new()); rec.frames];
    let mut statuses = vec![std::collections::HashMap::new(); rec.frames];
    for track in &rec.tracks {
        let Some((_, path)) = track.path.split_once("/row-thread-") else {
            continue;
        };
        let Some((id, child)) = path.split_once('/') else {
            continue;
        };
        if let Some((_, label)) = child.split_once("/status-words.") {
            for &(frame, sample) in &track.frames {
                if sample.op > 0.0 && sample.text_rect.is_some() {
                    let shown = statuses[frame].entry(id).or_insert(label);
                    assert_eq!(*shown, label, "{scene} frame {frame}: two status lines on {id}");
                }
            }
        }
        if !child.contains("/title-") && !child.contains("/crossing-") {
            continue;
        }
        for &(frame, sample) in &track.frames {
            let (titles, covers) = &mut frames[frame];
            let paint = track.paint_at(frame).expect("recorded sidebar paint");
            if child.contains("/title-")
                && sample.op > 0.0
                && let Some(rect) = sample.text_rect
            {
                titles.push((id, paint.rank, rect));
            } else if sample.op == 1.0 && paint.colors[motion_gate::check::paint::C_FILL].a == 1.0 {
                covers.push((id, paint.rank, sample.vis));
            }
        }
    }
    if scene == "motion-sidebar" {
        for label in ["needs approval", "needs input", "failed"] {
            assert!(
                statuses.iter().any(|frame| frame.get("t-idle") == Some(&label)),
                "missing sidebar status {label}"
            );
        }
    }
    let mut crossings = 0;
    for (frame, (titles, covers)) in frames.iter().enumerate() {
        for (i, &(a, ar, first)) in titles.iter().enumerate() {
            for &(b, br, second) in &titles[..i] {
                let left = first[0].max(second[0]);
                let right = (first[0] + first[2]).min(second[0] + second[2]);
                let top = first[1].max(second[1]);
                let bottom = (first[1] + first[3]).min(second[1] + second[3]);
                if left >= right || top >= bottom {
                    continue;
                }
                crossings += 1;
                let front = if ar > br { a } else { b };
                let protected = covers.iter().any(|&(id, rank, r)| {
                    id == front
                        && ar.min(br) < rank
                        && rank < ar.max(br)
                        && r[0] <= left
                        && r[0] + r[2] >= right
                        && r[1] <= top
                        && r[1] + r[3] >= bottom
                });
                assert!(
                    a != b && protected,
                    "{scene} frame {frame}: {a} ({ar}) overlaps {b} ({br}) at {top}..{bottom}, covers {covers:?}"
                );
            }
        }
    }
    assert!(crossings > 0, "{scene} never exercised a title crossing");
}

/// Rune's motion gate over each scene's script: nothing snaps, blinks or reverses where it should
/// spring, and nothing asks for frames after the motion ended.
#[test]
fn the_beats_spring_without_snapping() {
    let scenes: Vec<_> = motion_scenes().collect();
    let wrong = par_map(&scenes, |&(name, scene)| {
        let mut wrong = Vec::new();
        let mut run = Run::new(open(scene, false), 60.0);
        run.step();
        while run.rt.state.motion.scripted() && run.rec.frames < 60 * 30 {
            run.step();
        }
        run.play(1.5);
        run.quiet();
        run.play(0.5);
        if matches!(
            name,
            "motion-sidebar" | "motion-approval" | "motion-groups" | "motion-working"
        ) {
            check_sidebar_titles(name, &run.rec);
        }
        if name == "motion-first-run" {
            // Each pairing step moves the signal along the same wire. Replacing
            // the drawing would replay the entrance and skip the travel.
            let signal = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/pairing-signal"))
                .unwrap();
            let xs: Vec<_> = signal.frames.iter().map(|(_, sample)| sample.rect[0]).collect();
            assert!(xs.windows(2).all(|w| w[1] <= w[0] + 0.5), "signal reversed");
            assert!(
                xs.windows(2).filter(|w| w[0] - w[1] > 0.5).count() > 2,
                "signal jumped"
            );
            assert!(run.rt.find("step-Done").is_some());
        }
        if name == "motion-accounts" {
            // Adding a provider leaves the existing account mounted. Ready
            // reveals the second account only after the list reply.
            let track = |key: &str| run.rec.tracks.iter().find(|t| t.path.ends_with(key)).expect(key);
            let saved = track("/ob-saved-work");
            assert!(saved.frames.len() > 90);
            assert!(saved.frames.windows(2).all(|w| w[1].0 == w[0].0 + 1));
            let other = track("/done-account-claude");
            assert!(
                other
                    .frames
                    .iter()
                    .any(|(_, sample)| sample.op > 0. && sample.op < 1.)
            );
            assert!(run.rt.find("done-account-work").is_some());
            assert!(run.rt.find("done-account-claude").is_some());
        }
        if name == "motion-local-setup" {
            let mut knobs = run
                .rec
                .tracks
                .iter()
                .filter(|t| t.path.ends_with("/setup-reach.knob"));
            let knob = knobs.next().expect("local network switch");
            assert!(knobs.next().is_none(), "the switch remounted");
            for direction in [-1., 1.] {
                let steps = knob
                    .frames
                    .windows(2)
                    .filter(|w| (w[1].1.rect[0] - w[0].1.rect[0]) * direction > 0.25)
                    .count();
                assert!(steps > 2, "the switch should slide both ways on confirmation");
            }
            let qr = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/pairing-qr"))
                .unwrap();
            let side = qr.frames[0].1.rect[2];
            assert!(side > 0.);
            assert!(
                qr.frames
                    .iter()
                    .all(|(_, sample)| sample.rect[2..] == [side, side])
            );
            assert!(run.rt.find("done-login").is_none());
            assert!(run.rt.find("step-Done").is_some());
        }
        if name == "motion-pairing-retry" {
            let mut grids = vec![0; run.rec.frames];
            for track in &run.rec.tracks {
                if track.path.ends_with("/pairing-phrase") {
                    for &(i, sample) in &track.frames {
                        grids[i] += usize::from(sample.op > 0.);
                    }
                }
            }
            grids.dedup();
            assert_eq!(grids, [1, 0, 1, 0], "only the current phrase should be visible");
            assert!(run.rt.find("connect-link").is_some());
        }
        if name == "motion-images" {
            let track = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/zoomed-image"))
                .unwrap();
            assert!(
                track
                    .frames
                    .iter()
                    .any(|(_, f)| (134.0..250.0).contains(&f.rect[2])),
                "image snapped to twice its width"
            );
            assert!(run.rt.state.transcript.zoomed.is_none());
        }
        if name == "motion-image-retry" {
            assert!(
                run.rec
                    .tracks
                    .iter()
                    .any(|t| t.path.ends_with("/thumb-retry-u1-1"))
            );
            assert!(run.rt.find("thumb-u1-1").is_some());
        }
        if name == "motion-side" {
            for key in [
                "/side-history",
                "/reading-pause",
                "/reading-speed",
                "/reading-toggle.true",
                "/reading-stop",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            let mut editors = vec![0; run.rec.frames];
            for track in run
                .rec
                .tracks
                .iter()
                .filter(|t| t.path.ends_with("/thread-footer"))
            {
                for &(frame, sample) in &track.frames {
                    editors[frame] += usize::from(sample.op > 0.);
                }
            }
            assert!(
                editors.iter().all(|&n| n == 1),
                "the side chat must keep one editor"
            );
            assert!(run.rt.find("reading-transport").is_none());
            assert!(run.rt.find("side-history").is_some());
        }
        if name == "motion-reading" {
            for key in ["/reasoning-body", "/details", "/find-input", "/find-count"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("find-bar").is_none());
        }
        if name == "motion-goal" {
            let tracks = &run.rec.tracks;
            for key in ["/goal-light.true", "/goal-light.false"] {
                assert!(tracks.iter().any(|t| t.path.ends_with(key)), "missing {key}");
            }
            let goal = tracks.iter().find(|t| t.path.ends_with("/thread-goal")).unwrap();
            assert!(
                goal.frames.windows(2).any(|w| w[1].0 > w[0].0 + 1),
                "Clear did not remove the goal"
            );
            assert!(run.rt.find("edit-goal").is_some());
        }
        if name == "motion-pickers" {
            let field = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/model-search"))
                .unwrap();
            assert!(field.frames.len() > 120);
            assert!(field.frames.windows(2).all(|w| w[1].0 == w[0].0 + 1));
            // An empty search collapses the panel. Clearing it must not
            // draw the returning provider count over the draft, even when
            // there is only placeholder text and no ink box for the field.
            let mut top = vec![None; run.rec.frames];
            for track in &run.rec.tracks {
                if track.path.ends_with("/composer") {
                    for &(frame, sample) in &track.frames {
                        top[frame] = Some(sample.rect[1]);
                    }
                }
            }
            let mut seen = false;
            for track in run
                .rec
                .tracks
                .iter()
                .filter(|t| t.path.contains("/picker-footer/"))
            {
                for &(frame, sample) in &track.frames {
                    if sample.op > 0.
                        && let Some(ink) = sample.text_rect
                    {
                        seen = true;
                        assert!(
                            ink[1] + ink[3] <= top[frame].expect("composer") + 0.5,
                            "frame {frame}: picker footer {ink:?} crossed the draft"
                        );
                    }
                }
            }
            assert!(seen, "missing picker footer");
            for key in ["/model-search-empty", "/effort-high", "/runtime-mode-menu"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
        }
        if name == "motion-recent" {
            let recent = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/project-recents"))
                .unwrap();
            assert!(
                recent
                    .frames
                    .iter()
                    .any(|(_, frame)| frame.op > 0. && frame.op < 1.)
            );
            assert_eq!(run.rt.state.selected.as_ref().unwrap().as_str(), "t-hill");
        }
        if name == "motion-home" {
            assert!(
                run.rec
                    .tracks
                    .iter()
                    .any(|t| t.text.as_deref() == Some("Writing layout.rs"))
            );
            assert!(
                run.rec
                    .tracks
                    .iter()
                    .any(|t| t.path.ends_with("/home-recent-thread-t-hill"))
            );
            assert_eq!(run.rt.state.selected.as_ref().unwrap().as_str(), "t-hill");
        }
        if name == "motion-queue-changes" {
            for key in ["/queue-confirm", "/queue-keep", "/queued-q3", "/queued-error-q2"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("queue-clear").is_some());
            assert!(run.rt.find("queued-q3").is_some());
            assert!(run.rt.find("queued-q1").is_none());
            assert!(run.rt.find("queued-q2").is_none());
        }
        if name == "motion-delivery" {
            for key in ["/retry-u1", "/delivery-actions-u1", "/discard-u1"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("undelivered-u1").is_none());
            assert!(run.rt.find("edit-from-u1").is_some());
        }
        if name == "motion-retry-thread" {
            for key in ["/transcript-empty", "/retry-load", "/back-to-threads"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("retry-load").is_none());
            assert!(run.rt.find("back-to-threads").is_some());
        }
        if name == "motion-capacity" {
            for key in [
                "/error-message-e1",
                "/recover-e1",
                "/usage-limit",
                "/resume-at-reset",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("resume-at-reset").is_some());
            assert!(run.rt.find("error-message-e1").is_none());
        }
        if name == "motion-connection" {
            for key in ["/connection-explanation", "/connection-error", "/connection-back"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert_eq!(run.rt.state.composer.draft.text, "Keep the draft here.");
            assert!(run.rt.find("connection-strip").is_none());
        }
        if name == "motion-tour" {
            assert!(run.rec.tracks.iter().any(|t| t.path.ends_with("/tour-Autopilot")));
            assert!(run.rt.find("tour-Brief").is_some());
        }
        if name == "motion-artifact-comments" {
            // Placeholder text has no ink box. Check the field's edges too, including
            // the first frame of the new reply and the first frame of its editor.
            let track = |key: &str| run.rec.tracks.iter().find(|t| t.path.ends_with(key)).expect(key);
            let field = track("/artifact-reply-1");
            let actions = track("/artifact-actions-1");
            let posted = track("/artifact-comment-6");
            for (top, bottom) in [(field, actions), (posted, field)] {
                let mut seen = false;
                for &(frame, a) in &top.frames {
                    if a.op <= 0.0 {
                        continue;
                    }
                    let Some((_, b)) = bottom.frames.iter().find(|(n, _)| *n == frame) else {
                        continue;
                    };
                    seen = true;
                    assert!(
                        a.rect[1] + a.rect[3] <= b.rect[1] + 0.5,
                        "frame {frame}: {} {:?} crosses {} {:?}",
                        top.path,
                        a.rect,
                        bottom.path,
                        b.rect
                    );
                }
                assert!(seen, "missing handoff for {}", top.path);
            }
            assert!(run.rt.find("artifact-comment-1").is_none(), "the thread resolved");
        }
        if name == "motion-dream-progress" {
            for key in [
                "/dream-7-stop",
                "/dream-7-revert",
                "/dream-summary",
                "/dream-7-habit-2",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("dream-7-stop").is_none());
            assert!(run.rt.find("dream-segment-4").is_some());
        }
        if name == "motion-memory-compare" {
            for key in [
                "/memory-editor",
                "/memory-mine-full-false",
                "/memory-mine-full-true",
                "/memory-habit-draft",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("memory-sheet-glass").is_none());
            assert!(run.rt.find("memory-habit-2").is_some());
            assert!(run.rt.state.notice.is_none());
        }
        if name == "motion-drive-history" {
            for key in ["/drive-revision-2", "/drive-revision-text", "/drive-files"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("drive-text").is_some());
            assert!(run.rt.find("drive-revision-text").is_none());
        }
        if name == "motion-workspace" {
            for key in [
                "/workspace-resume",
                "/workspace-choice-1",
                "/workspace-activity",
                "/hub-chat",
                "/hub-threads",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            let surface = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/hub-threads-list"))
                .unwrap();
            assert_eq!(
                surface.frames[0].1.op, 1.,
                "Threads faded its background under the tab rule"
            );
            assert!(run.rt.find("workspace-overview").is_some());
            assert!(run.rt.find("workspace-send").is_none());
            assert!(run.rt.find("hub-chat").is_none());
        }
        if name == "motion-swarm-filters" {
            let tabs = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/swarms-filter-All"))
                .unwrap();
            assert_eq!(tabs.frames.len(), run.rec.frames, "filtering replaced the tabs");
            for key in ["/placement-host", "/placement-workers"] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            assert!(run.rt.find("named-swarm-form").is_none());
            assert!(run.rt.find("swarms-row-named-snaps").is_some());
        }
        if name == "motion-batch-options" {
            for key in [
                "/batch-advanced",
                "/batch-start-parallel-4",
                "/batch-collect-Review",
                "/collection-help-Review",
            ] {
                assert!(
                    run.rec.tracks.iter().any(|t| t.path.ends_with(key)),
                    "missing {key}"
                );
            }
            let field = run
                .rec
                .tracks
                .iter()
                .find(|t| t.path.ends_with("/batch-start-brief"))
                .unwrap();
            assert!(
                field.frames.windows(2).all(|w| w[1].0 == w[0].0 + 1),
                "disclosure replaced the brief"
            );
            assert!(run.rt.find("batch-start-sheet").is_none());
        }
        if name == "motion-batch-view" {
            // The final six finish out of order. Keep the row the user is
            // reaching for in launch order, including after the last reply.
            let mut results = run
                .rt
                .elements()
                .into_iter()
                .filter_map(|e| {
                    let name = e.key.as_deref()?.strip_prefix("batch-item-ftll-")?;
                    (!name.contains("-meta-")).then(|| (e.rect[1], name.to_owned()))
                })
                .collect::<Vec<_>>();
            results.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(
                results.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(),
                ["opencode", "satellite", "commander", "design", "ui", "keychain"]
            );
            // Both tallies roll through 9 → 10. The words beside each
            // count should hold their left edge for the whole batch.
            for (key, count) in [
                ("batch-card-total", "batch-count."),
                ("batch-view-total", "batch-view-landed."),
            ] {
                let track = run.rec.tracks.iter().find(|t| t.path.ends_with(key)).expect(key);
                let x = track.frames[0].1.rect[0];
                for (frame, sample) in &track.frames {
                    assert!(
                        (sample.rect[0] - x).abs() < 0.5,
                        "{key} moved at frame {frame}: {x} → {}",
                        sample.rect[0]
                    );
                }
                // Even separate columns can briefly read "19 of 12" if the
                // tens arrive before the old ones clear.
                let mut digits = vec![[false; 2]; run.rec.frames];
                for face in run.rec.tracks.iter().filter(|t| t.path.contains(count)) {
                    let digit = match face.text.as_deref() {
                        Some("9") => 0,
                        Some("1") => 1,
                        _ => continue,
                    };
                    for &(frame, sample) in &face.frames {
                        if sample.op > 0.0 && sample.text_rect.is_some() {
                            digits[frame][digit] = true;
                        }
                    }
                }
                assert!(
                    digits.contains(&[true, false]) && digits.contains(&[false, true]),
                    "{count} missed the carry"
                );
                assert!(!digits.contains(&[true, true]), "{count} flashed 19 of 12");
            }
        }
        let findings = run.finish();
        for f in &findings {
            // Rolling digits can share a cell. A result or summary must never
            // share its line with the words it replaces, even for one frame.
            let labels: &[&str] = match name {
                "motion-images" => &["image-zoom/", "image-sheet/", "image-controls/"],
                "motion-image-retry" => &["thumb-caption-", "thumb-u1-1", "thumb-retry-"],
                "motion-side" => &["reading-transport/", "side-parent/", "side-history-items/"],
                "motion-reading" => &["find-slot/", "reasoning-body/", "line-c/", "toggle-turn-"],
                "motion-goal" => &["thread-goal/"],
                "motion-pickers" => &[
                    "picker-list/",
                    "picker-footer/",
                    "model-search-empty",
                    "mode-approval",
                    "mode-auto",
                ],
                "motion-details" => &["details-runs-on/", "details-related/", "details-actions/"],
                "motion-thread" => &["item-", "line-", "/b0", "thread-title-words."],
                "motion-approval" => &["approval-", "needs-attention", "thread-state", "outcome-"],
                "motion-terminal-tabs" => &["terminal-tabs/"],
                "motion-mentions" => &["reference-list/"],
                "motion-prompt-link" => &["home-recent-"],
                "motion-import" => &["session-preview-"],
                "motion-board" | "motion-board-review" => {
                    &["board-task-", "board-detail", "board-grant", "board-sections"]
                }
                "motion-studio" => &[
                    "artifact-studio-",
                    "artifact-reader/",
                    "artifact-head/",
                    "artifact-versions/",
                ],
                "motion-drive-history" => &["drive-reader/"],
                "motion-workspace" => &[
                    "workspace-heading/",
                    "workspace-question/",
                    "hub-event-",
                    "workspace-outbox/",
                    "hub-tabs/",
                ],
                "motion-swarm-filters" => &["swarms-list/", "named-swarm-glass/", "swarm-actions-"],
                "motion-batch-options" => &["batch-start-form/"],
                "motion-batch-review" => &["batch-item-", "batch-overview/", "batch-view-head/"],
                "motion-swarms" => &["swarms-list/", "swarms-working.", "named-swarm-glass/"],
                "motion-frame" => &["chief-summary.", "tab-row/"],
                "motion-home" => &["home-request-", "home-headline/", "home-detail-"],
                "motion-recent" => &["recent-thread-", "project-recents/"],
                "motion-upgrade" => &["app-upgrade/"],
                "motion-queue-changes" => &["queue/", "queue-rows/"],
                "motion-retry-limit" => &["usage-limits/"],
                "motion-delivery" => &["delivery-actions-", "delivery-note-"],
                "motion-retry-thread" => &["transcript-empty/", "transcript-status/"],
                "motion-capacity" => &["item-e1/", "usage-limits/"],
                "motion-connection" => &[
                    "connection-report/",
                    "connection-actions/",
                    "connection-lamp/",
                    "connection-card/",
                    "connection-strip",
                    "connection-back",
                ],
                "motion-artifact-comments" => &[
                    "artifact-rail/",
                    "artifact-comment-",
                    "artifact-reply-",
                    "artifact-resolve-",
                    "artifact-send-reply-",
                ],
                "motion-onboarding" => &["ledger-", "onboarding-progress", "checks-ok/"],
                "motion-first-run" | "motion-pairing-retry" => &[
                    "step-scroll-",
                    "pairing-caption-",
                    "topology-link/",
                    "connect-",
                    "nearby-ask-",
                ],
                "motion-accounts" => &[
                    "step-scroll-",
                    "ob-provider-",
                    "ob-saved-",
                    "done-account-",
                    "done-facts/",
                    "onboarding-foot/",
                ],
                "motion-local-setup" => &[
                    "step-scroll-",
                    "check-details/",
                    "found-",
                    "onboarding-foot/",
                    "login-detail-",
                    "machine-online/",
                ],
                "motion-usage" | "motion-setup-usage" => {
                    &["reading-", "account-usage-", "ob-detail-", "ob-saved-"]
                }
                "motion-tour" => &["step-scroll-", "tour-", "topology-"],
                "motion-dream-progress" => &["dream-card-7/", "dream-6/", "dream-config/"],
                "motion-memory-compare" => &["memory-reader/", "memory-conflict/", "memory-habit-form/"],
                "motion-dream" => &["dream-word.", "dream-sentence.", "dream-meta-"],
                "motion-ssh" => &["ssh-step-", "ssh-transfer"],
                "motion-backup" => &["backup-control."],
                "motion-pulls" => &["pulls-actions", "pulls-said", "pulls-rows/"],
                name if name.starts_with("motion-batch") => &[
                    "batch-view-head/",
                    "batch-landed-",
                    "batch-foot.",
                    "batch-count.",
                    "batch-view-landed.",
                ],
                _ => &[],
            };
            let overlap = f.kind == "ink-overlap"
                && labels
                    .iter()
                    .any(|key| f.element.contains(key) || f.detail.contains(key));
            if SNAPS.contains(&f.kind) || overlap {
                wrong.push(format!("{name}: {f}"));
            } else {
                println!("noted {name}: {f}");
            }
        }
        wrong
    })
    .concat();
    assert!(wrong.is_empty(), "{} snaps:\n{}", wrong.len(), wrong.join("\n"));
}

/// The frame budget while each beat moves: CPU per frame at 120 Hz, the whole window. DESIGN §8:
/// 8.33 ms a frame, and the window at rest after.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib motion::"
)]
fn motion_holds_the_frame_budget() {
    const BUDGET_MS: f64 = 8.0;
    // Wall clock on a shared machine: a run the scheduler stalls shows its stall, not the frame.
    // Each script runs three times; every run is reported and the median run's p99 is judged, as
    // the streaming budget in ftll-design does.
    const RUNS: usize = 3;
    let mut over = Vec::new();
    for (name, scene) in motion_scenes() {
        let mut p99s = Vec::new();
        for run in 1..=RUNS {
            let mut rt = open(scene, false);
            rt.frame(0.0);
            // Warm the glyph atlas and the caches the first frame fills.
            for _ in 0..10 {
                rt.frame(1.0 / 120.0);
            }
            let mut samples = Vec::new();
            let mut left = 120 * 30;
            while (rt.state.motion.scripted() || samples.len() < 120) && left > 0 {
                let t = Instant::now();
                let drew = rt.frame(1.0 / 120.0);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if drew {
                    samples.push(ms);
                }
                left -= 1;
            }
            samples.sort_by(f64::total_cmp);
            let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
            let (p50, p95, p99, max) = (at(0.5), at(0.95), at(0.99), at(1.0));
            println!(
                "motion {name} run {run}: {} frames, p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms, max {max:.3} ms",
                samples.len()
            );
            p99s.push(p99);
        }
        p99s.sort_by(f64::total_cmp);
        let median = p99s[RUNS / 2];
        println!("motion {name}: median p99 {median:.3} ms");
        if median > BUDGET_MS {
            over.push(format!("{name}: median p99 {median:.3} ms"));
        }
    }
    assert!(over.is_empty(), "over {BUDGET_MS} ms: {}", over.join(", "));
}

#[test]
fn an_inbox_arrival_above_the_view_keeps_the_reader_in_place() {
    let mut rt = open(
        |s| {
            crate::queue::scenes::inbox(s);
            let queue = s.store.queue.as_mut().unwrap();
            queue.entries.extend((0..80).map(|i| {
                let mut entry = crate::queue::scenes::dream_question();
                entry.key = format!("reader-{i}");
                entry
            }));
            queue.total = queue.entries.len() as u32;
        },
        false,
    );
    let dt = 1.0 / 60.0;
    rt.frame(0.0);
    rt.wheel(160.0, 400.0, -1200.0);
    rt.frame(dt);
    rt.settle_all();
    rt.frame(dt);
    let reader = rt
        .elements()
        .into_iter()
        .find_map(|e| {
            e.key
                .filter(|k| k.starts_with("row-queue-reader-") && (300.0..400.0).contains(&e.rect[1]))
        })
        .expect("scrolled into the long queue");
    let y = rt.presented(&reader).unwrap().0[1];
    let mut queue = rt.state.store.queue.clone().unwrap();
    queue.entries.insert(0, crate::queue::scenes::dream_question());
    queue.total += 1;
    let update = Update::Stream {
        topic: Topic::Queue,
        item: StreamItem::Queue(Box::new(queue)),
    };
    rt.update(|s, tx| super::apply(s, update, tx));
    for frame in 0..60 {
        rt.frame(dt);
        let now = rt.presented(&reader).unwrap().0[1];
        assert!(
            (now - y).abs() < 0.5,
            "{reader} moved from {y} to {now} in frame {frame}"
        );
    }
}

/// The sidebar's two paths (Q2): a status change that leaves its thread in place keeps the list's
/// index. Its mark replaces the clock in place. A new thread rebuilds the
/// index, and its row rises in.
#[test]
fn a_kept_row_clears_its_clock_and_a_new_row_rises_in() {
    let mut rt = open(crate::scenes::sidebar_statuses, false);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    // The store's first thread, as Q2's own test steps it: its status changes until one leaves it
    // where the list has it.
    let top = rt.state.store.shell.threads[0].id.clone();
    let meta = |rt: &Runtime<State>| -> Vec<(String, bool, f32)> {
        rt.elements()
            .into_iter()
            .filter(|e| {
                e.path.contains(&format!("thread-{top}/"))
                    && e.key.as_deref().is_some_and(|k| k.starts_with("meta."))
            })
            .map(|e| (e.key.unwrap_or_default(), e.exiting, e.opacity))
            .collect()
    };
    let mut kept = None;
    for (n, status) in [
        ThreadStatus::Running,
        ThreadStatus::Interrupted,
        ThreadStatus::Running,
        ThreadStatus::Failed,
        ThreadStatus::Idle,
    ]
    .into_iter()
    .enumerate()
    {
        let was = meta(&rt);
        let at = rt
            .state
            .store
            .shell
            .thread(&top)
            .map(|t| t.updated_at)
            .expect("the first thread");
        let before = rt.state.sidebar.list.changes();
        let change = Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq: ftll_protocol::Seq(900 + n as u64),
                at,
                event: Event::ThreadStatusChanged {
                    activity: None,
                    thread: top.clone(),
                    status,
                },
            }),
        };
        rt.update(move |s, tx| super::apply(s, change, tx));
        rt.frame(1.0 / 60.0);
        let now = meta(&rt);
        let changed_words = was.first().is_some_and(|w| now.iter().any(|(k, ..)| *k != w.0));
        if rt.state.sidebar.list.changes() == before && changed_words {
            kept = Some((was, now));
            break;
        }
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }
    let (was, now) = kept.expect("a status change on the first thread kept the list's index");
    assert!(
        now.iter().all(|(k, ..)| *k != was[0].0),
        "the previous time must clear before the mark appears: {now:?}"
    );
    assert!(
        now.iter()
            .any(|(k, exiting, o)| *k != was[0].0 && !*exiting && *o < 1.0),
        "and the new words fade in: {now:?}"
    );

    // A thread the commander creates goes through the rebuild, and its row rises in.
    let mut thread = rt
        .state
        .store
        .shell
        .thread(&top)
        .cloned()
        .expect("the top thread");
    thread.id = "t-arrives".into();
    thread.title = "Arrives with a rise".into();
    thread.updated_at += 3_600_000;
    let before = rt.state.sidebar.list.changes();
    let created = super::event(Topic::Shell, 901, Event::ThreadCreated { thread });
    rt.update(move |s, tx| super::apply(s, created, tx));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.sidebar.list.changes() > before,
        "a new thread rebuilds the index"
    );
    let row = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("row-thread-t-arrives"))
        .expect("the new row is built");
    assert!(
        row.opacity < 1.0,
        "the new row is still rising in: {}",
        row.opacity
    );
}

/// A thread moving between the home's sections (Q2's repro: a big shell with no thread open, the
/// top thread toggled Running and Idle, slowly and then quickly). Each section keys its own rows
/// and the thread is matched, so the row flies from its old section to its new one: no key is
/// shared between the row leaving and the row arriving (Rune renamed one `#dup`), and the row never
/// heads the wrong way or wanders off through other sections. The flight's target may move as rows
/// around it enter and leave the sections in the same commit; the row retargets on its spring.
#[test]
fn a_thread_moving_between_home_sections_keeps_one_identity() {
    let mut rt = Runtime::new(
        crate::sidebar::tests::big_shell(200),
        app::view,
        WINDOW,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.poll = Some(app::poll);
    let mut run = Run::new(rt, 60.0);
    run.idle(1.0);
    run.step();
    let id = run.rt.state.store.shell.threads[0].id.clone();
    for n in 0..8u64 {
        let status = if n % 2 == 0 {
            ThreadStatus::Running
        } else {
            ThreadStatus::Idle
        };
        let change = super::event(
            Topic::Shell,
            990 + n,
            Event::ThreadStatusChanged {
                activity: None,
                thread: id.clone(),
                status,
            },
        );
        run.rt.update(move |s, tx| super::apply(s, change, tx));
        // Slowly at first, then two frames apart while the last move still flies.
        run.step_n(if n < 4 { 20 } else { 2 });
    }
    run.play(1.0);
    let row = format!("-thread-{id}");
    let wrong: Vec<String> = run
        .finish()
        .into_iter()
        .filter(|f| {
            f.element.contains("#dup")
                || (f.element.ends_with(&row)
                    && matches!(f.kind, "reversal" | "jump" | "excursion" | "pop-in" | "pop-out"))
        })
        .map(|f| f.to_string())
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        run.rt.elements().iter().all(|e| !e.path.contains("#dup")),
        "no duplicate keys at rest"
    );
}

/// A moment a user causes: what it does, done once and then again, which undoes it.
type Act = fn(&mut State, &mut rune::Tx);

/// The moments people make most, with the scene each starts from.
fn common_moments() -> Vec<(&'static str, &'static str, Act)> {
    let project_override: Act = |s, _| {
        use ftll_protocol::settings::Level;
        s.settings_context(if s.settings.context == Level::Global {
            Level::Project {
                project: "p-site".into(),
            }
        } else {
            Level::Global
        });
    };
    let parent: Act = |s, _| {
        if s.selected.as_ref().is_some_and(|t| t.as_str() == "t-sqlite") {
            s.go_back();
        } else {
            s.open_thread("t-sqlite".into());
        }
    };
    vec![
        ("visual-diagram", "expand visual", |s, _| {
            s.expand_visual(s.visuals.expanded.is_none().then(|| "v1".into()));
        }),
        ("visual-failed", "view source", |s, _| {
            s.toggle("visual-source-v1")
        }),
        ("state-accounts-failed", "retry", |s, _| {
            let accounts = &mut s.settings.accounts;
            accounts.loading = accounts.loading.is_none().then(|| "account-list".into());
        }),
        ("github-browser", "show split view", |s, _| {
            s.toggle_pulls_layout()
        }),
        ("github-files", "review changes", |s, tx| {
            crate::pulls::review::toggle(s, tx);
        }),
        ("github-changes", "work on a pull request", |s, _| {
            if s.git.actions.work.is_some() {
                s.close_work_on_pr()
            } else {
                s.work_from_review()
            }
        }),
        ("github-stack", "review tabs", |s, _| {
            use crate::pulls::Tab;
            s.pulls_tab(if s.pulls.tab == Tab::Stack {
                Tab::Conversation
            } else {
                Tab::Stack
            });
        }),
        ("github-guide", "walk files", |s, _| {
            s.pulls_step_guide();
        }),
        ("state-pulls-loading", "empty", |s, _| {
            s.pulls.listed = !s.pulls.listed;
            s.pulls.listing = (!s.pulls.listed).then(|| "pull-list".into());
        }),
        ("state-issues-empty", "loading", |s, _| {
            let issues = &mut s.pulls.issues;
            issues.listed = !issues.listed;
            issues.listing = (!issues.listed).then(|| "issue-list".into());
        }),
        ("state-pulls-filtered", "search again", |s, _| {
            s.pulls.listing = s.pulls.listing.is_none().then(|| "pull-list".into());
        }),
        ("state-issues-filtered", "search again", |s, _| {
            let issues = &mut s.pulls.issues;
            issues.listing = issues.listing.is_none().then(|| "issue-list".into());
        }),
        ("state-disconnected", "details", |s, _| {
            s.offline.details = !s.offline.details;
        }),
        ("state-thread-unreachable", "retry", |s, _| {
            let id = s.selected.clone().unwrap();
            if s.store.unavailable.remove(&id).is_none() {
                s.apply(Update::Unavailable {
                    topic: Topic::Thread(id),
                    error: ftll_protocol::RpcError::new(
                        ftll_protocol::ErrorCode::Unreachable,
                        "Can’t reach studio.",
                    ),
                });
            }
        }),
        ("state-files-loading", "retry", |s, _| {
            use crate::files::Dir;
            let root = s.files.dirs.get_mut("").unwrap();
            *root = match root {
                Dir::Loading => Dir::Failed("The machine is offline.".into()),
                _ => Dir::Loading,
            };
        }),
        ("state-unauthorized", "details", |s, _| {
            s.toggle("error-details-e1")
        }),
        ("state-stopped", "details", |s, _| s.toggle("error-details-e1")),
        ("state-resuming", "details", |s, _| s.toggle("error-details-e1")),
        ("state-connecting", "timeout", |s, _| {
            use crate::home::FirstContact;
            s.first_contact = if s.first_contact == FirstContact::Unreachable {
                FirstContact::New
            } else {
                FirstContact::Unreachable
            }
        }),
        ("side-chat", "parent-thread", parent),
        ("side-nested", "parent-thread", parent),
        ("ob-welcome", "start-setup", |s, _| {
            if s.onboarding.step == ftll_protocol::setup::Step::Welcome {
                s.onboarding_continue()
            } else {
                s.onboarding_back()
            }
        }),
        ("hill", "palette", |s, tx| s.toggle_palette(tx)),
        ("hill", "panel", |s, _| s.toggle_panel(crate::git::Tab::Diff)),
        ("hill", "sidebar", |s, _| s.toggle_sidebar()),
        ("hill", "settings", |s, _| s.toggle_settings()),
        ("streaming", "panel", |s, _| s.toggle_panel(crate::git::Tab::Diff)),
        ("hill", "inbox-view", |s, tx| {
            s.show_view(crate::sidebar::View::Inbox, tx)
        }),
        ("hill", "threads-view", |s, tx| {
            s.show_view(crate::sidebar::View::Threads, tx)
        }),
        ("hill", "open-thread", |s, _| {
            let id = s
                .store
                .shell
                .threads
                .iter()
                .find(|t| Some(&t.id) != s.selected.as_ref())
                .map(|t| t.id.clone());
            if let Some(id) = id {
                s.open_thread(id)
            }
        }),
        ("streaming", "model-picker", |s, _| {
            if s.composer.picker.take().is_none() {
                s.open_model_picker()
            }
        }),
        ("sidebar-grouped", "projects-index", |s, _| {
            if s.projects_visible() {
                s.go_back();
            } else {
                s.open_projects();
            }
        }),
        ("sidebar-grouped", "project-details", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                s.project_details("p-ftll".into());
            }
        }),
        ("project-identity", "edit-project", |s, _| {
            if s.organize.identity.is_some() {
                s.close_organize();
            } else {
                s.edit_identity("p-ftll".into());
            }
        }),
        ("batch-start", "batch-form", |s, _| {
            if s.hub.batches.start.is_some() {
                s.close_start_batch();
            } else {
                s.start_batch(None);
            }
        }),
        ("sidebar-groups", "group-dialog", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                s.ask_group("t-stream".into());
            }
        }),
        ("rename-thread", "thread-title", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                s.ask_rename("t-stream".into());
            }
        }),
        ("sidebar-archived", "restore", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                s.ask_restore("t-stream".into());
            }
        }),
        ("archive-thread", "confirm-archive", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                s.ask_archive("t-stream".into());
            }
        }),
        ("thread-copy-menu", "copy", |s, _| {
            if s.sidebar.menu.take().is_none() {
                let mut menu = crate::sidebar::MenuState::new(
                    crate::sidebar::Target::Thread("t-stream".into()),
                    crate::widgets::MenuAt::Point(263., 238.),
                );
                menu.page = crate::sidebar::MenuPage::Copy;
                s.sidebar.menu = Some(menu);
            }
        }),
        ("tools", "tool-output", |s, _| s.toggle("tool-t6")),
        ("reasoning", "reasoning", |s, _| s.toggle("reasoning-r1b")),
        ("subagent", "subagent", |s, _| s.toggle("subagent-s1")),
        ("markdown", "details", |s, _| s.toggle("details-a1-1")),
        ("streaming", "find", |s, _| {
            if s.transcript.find.is_some() {
                s.close_find()
            } else {
                s.open_find()
            }
        }),
        ("composer-idle", "slash-menu", |s, _| {
            let open = s.composer.draft.text.is_empty();
            s.composer.set_draft(if open { "/" } else { "" });
            s.draft_changed();
        }),
        ("composer-idle", "attachment", |s, _| {
            if s.composer.attachments.is_empty() {
                s.composer
                    .attachments
                    .push(crate::composer::Pending::path(1, "docs".into()));
            } else {
                s.remove_attachment(1)
            }
        }),
        ("composer-queue", "queue-steer", |s, _| {
            s.composer.prefs.follow_up = s.composer.prefs.follow_up.other();
        }),
        ("sidebar", "menu", |s, _| {
            if s.sidebar.menu.take().is_some() {
                return;
            }
            let id = s.store.shell.threads[1].id.clone();
            s.sidebar.menu = Some(crate::sidebar::MenuState::new(
                crate::sidebar::Target::Thread(id.clone()),
                crate::widgets::MenuAt::Below(format!("thread-menu-{id}")),
            ));
        }),
        // Hub finish (H11): the Threads tab, and For me against All activity.
        ("hub", "threads-tab", |s, _| {
            let on = !s.hub.threads.shown;
            s.show_threads(on)
        }),
        ("hub", "for-me", |s, _| {
            let all = !s.hub.all_activity;
            s.show_all_activity(all)
        }),
        // Thread extras (U4): an image opened full size, and closed.
        ("images", "zoom", |s, _| {
            if s.transcript.zoomed.is_some() {
                s.transcript.zoom(None);
            } else {
                s.transcript
                    .zoom(Some(crate::thread::scenes::header_uri().into()));
                // The scene has already decoded and announced its thumbnail. Finish the
                // full image before the zoom's first frame, at a fixed point in the run.
                let limit = Instant::now() + std::time::Duration::from_secs(60);
                while !s.transcript.images.poll() {
                    assert!(Instant::now() < limit, "images/zoom: full image did not decode");
                    std::thread::yield_now();
                }
            }
        }),
        // Organize (N1): Snooze until…, opened over a thread and closed.
        ("sidebar", "snooze-dialog", |s, _| {
            if s.organize.dialog() {
                s.close_organize();
            } else {
                let id = s.store.shell.threads[1].id.clone();
                s.ask_custom_snooze(id);
            }
        }),
        ("sidebar-settled", "toggle-settled", |s, _| {
            s.toggle_fold(crate::sidebar::Fold::Settled)
        }),
        ("snooze-custom", "refused", |s, _| {
            if let Some(d) = &mut s.organize.snooze {
                d.field = rune::TextEdit::new(if d.field.text == "tomorrow 9am" {
                    "yesterday-ish"
                } else {
                    "tomorrow 9am"
                });
            }
        }),
        ("home", "open-thread", |s, _| {
            let id = s.store.shell.threads[0].id.clone();
            s.open_thread(id)
        }),
        // Pull requests (N3): its tabs, the merge and close cards, another pull request, a filter.
        ("pulls-swarm", "swarm-menu", |s, _| {
            s.pulls.choose_swarm = !s.pulls.choose_swarm
        }),
        ("pulls-stack", "layers", |s, _| {
            s.pulls.stack_open = !s.pulls.stack_open
        }),
        ("pulls", "checks-tab", |s, _| {
            use crate::pulls::Tab;
            let tab = if s.pulls.tab == Tab::Checks {
                Tab::Conversation
            } else {
                Tab::Checks
            };
            s.pulls_tab(tab)
        }),
        ("pulls", "files-tab", |s, _| {
            use crate::pulls::Tab;
            let tab = if s.pulls.tab == Tab::Files {
                Tab::Conversation
            } else {
                Tab::Files
            };
            s.pulls_tab(tab);
            // Headless has no machine to ask: its "not connected" banner isn't the moment.
            s.notice = None;
        }),
        ("pulls", "merge-card", |s, _| {
            let open = s.pulls.merge.is_none();
            s.pulls_ask_merge(open)
        }),
        ("pulls", "close-card", |s, _| {
            s.pulls.confirm_close = !s.pulls.confirm_close;
            s.pulls.merge = None;
        }),
        ("pulls", "select", |s, _| {
            let other = s
                .pulls
                .rows
                .iter()
                .map(|r| r.number)
                .find(|n| Some(*n) != s.pulls.number);
            if let Some(n) = other {
                s.pulls_select(n);
                s.notice = None;
            }
        }),
        ("pulls", "filter", |s, _| {
            use ftll_protocol::pulls::Filter;
            let f = if s.pulls.filter == Filter::Open {
                Filter::Mine
            } else {
                Filter::Open
            };
            s.pulls_filter(f);
            s.notice = None;
        }),
        ("pulls-merge", "method", |s, _| {
            use ftll_protocol::pulls::Method;
            if let Some(ask) = &mut s.pulls.merge {
                ask.method = if ask.method == Method::Squash {
                    Method::Rebase
                } else {
                    Method::Squash
                };
            }
        }),
        // Quote (N2): the toolbar over a settled selection, and the chip it leaves in the
        // composer.
        ("diagrams", "quote-toolbar", |s, tx| {
            if s.transcript.quoting {
                s.transcript.quoting = false;
                tx.clear_text_selection();
            } else {
                s.transcript.select_once = Some(("item-a1/b0".into(), 4.."The reconnect path".len()));
            }
        }),
        ("quote-chip", "chip", |s, _| {
            use crate::composer::context::Source;
            match s.composer.contexts.iter().find(|c| c.source == Source::Quote) {
                Some(c) => {
                    let id = c.id;
                    s.remove_context(id)
                }
                None => s.add_context(Source::Quote, "reconnect path".into()),
            }
        }),
        // New project and Publish (N1): sending, refused, published, and whose account.
        ("new-project", "machines", |s, _| {
            if let Some(d) = &mut s.create.new {
                d.choosing_machine = !d.choosing_machine;
            }
        }),
        ("new-project", "sending", |s, _| {
            if let Some(d) = &mut s.create.new {
                d.sending = match d.sending {
                    Some(_) => None,
                    None => Some(ftll_protocol::RequestId("new".into())),
                };
            }
        }),
        ("new-project", "error", |s, _| {
            if let Some(d) = &mut s.create.new {
                d.error = match d.error {
                    Some(_) => None,
                    None => Some("A folder by that name is already there.".into()),
                };
            }
        }),
        ("publish", "published", |s, _| {
            if let Some(d) = &mut s.create.publish {
                d.url = match d.url {
                    Some(_) => None,
                    None => Some("https://github.com/you/ftll".into()),
                };
            }
        }),
        ("publish", "owners", |s, _| {
            use crate::create::Owners;
            if let Some(d) = &mut s.create.publish {
                d.owners = match d.owners {
                    Owners::Asking(_) => Owners::Known {
                        login: Some("you".into()),
                        orgs: vec!["acme".into(), "weather-labs".into()],
                    },
                    _ => Owners::Asking(None),
                };
            }
        }),
        // Issues (N3): Pull requests against Issues, the close card, another issue.
        ("issues", "kind", |s, _| {
            use crate::pulls::Kind;
            let kind = if s.pulls.kind == Kind::Issues {
                Kind::Pulls
            } else {
                Kind::Issues
            };
            s.pulls_kind(kind);
            s.notice = None;
        }),
        ("issues", "close-card", |s, _| {
            s.pulls.issues.closing = !s.pulls.issues.closing
        }),
        ("issues", "select", |s, _| {
            let i = &s.pulls.issues;
            let other = i.rows.iter().map(|r| r.number).find(|n| Some(*n) != i.number);
            if let Some(n) = other {
                s.issues_select(n);
                s.notice = None;
            }
        }),
        // F6 (N2): focus moves region to region, the ring with it.
        ("hill", "f6", |s, tx| crate::a11y::step_region(s, tx, 1)),
        // Self-update (U6): a machine's Update becoming Updating, and back.
        ("machines-update", "updating", |s, _| {
            let behind: Vec<_> = crate::machines::fleet(s)
                .map(|f| {
                    f.machines
                        .iter()
                        .filter(|m| crate::machines::update::behind(s, &m.machine))
                        .map(|m| m.machine.id.clone())
                        .collect()
                })
                .unwrap_or_default();
            if let Some(id) = behind.first()
                && s.machines.updating.remove(id).is_none()
            {
                s.machines.updating.insert(id.clone(), false);
            }
        }),
        // The open thread named again (the agent titling it, a rename from another device):
        // the bar's title and the row's cross-fade.
        ("streaming", "rename-open", |s, _| {
            let Some(id) = s.selected.clone() else { return };
            if let Some(t) = s.store.shell.threads.iter_mut().find(|t| t.id == id) {
                t.title = if t.title.ends_with(" (renamed)") {
                    t.title.trim_end_matches(" (renamed)").to_owned()
                } else {
                    format!("{} (renamed)", t.title)
                };
            }
        }),
        // Read aloud (N2): Read aloud becoming Stop, and back.
        ("read-aloud", "read", |s, _| s.read_aloud("r1".into())),
        // The composer: the field grows as a draft runs to four lines, and shrinks back.
        ("composer-idle", "grow", |s, _| {
            s.composer.draft = if s.composer.draft.text.is_empty() {
                rune::TextEdit::new(
                    "Move the event log to WAL mode.\nThen run the migration on staging.\nCheck the backup restores.\nPush the branch.",
                )
            } else {
                rune::TextEdit::default()
            };
        }),
        // H1's Artifact Studio: its live page fades out under the palette and back after.
        ("hub-artifacts-studio", "palette", |s, tx| s.toggle_palette(tx)),
        // Machines: the pairing sheet with its numbered phrase, open and closed.
        ("machines", "pair-sheet", |s, _| {
            if s.machines.pair.is_some() {
                s.close_machines_dialog();
            } else {
                crate::machines::scenes::pair(s);
            }
        }),
        // The palette: opening it dismisses an open popover, and a toast stays up under
        // it, drawn solid, since the palette holds the window's one blur.
        ("mode-picker", "palette-over-popover", |s, tx| {
            s.toggle_palette(tx)
        }),
        ("sidebar-toast", "palette-over-toast", |s, tx| {
            s.toggle_palette(tx)
        }),
        // Joining: asking a commander on this network, its six words arriving, and
        // stopping.
        ("machines-connect-asking", "words", |s, _| {
            if let Some(asking) = s.machines.connect.as_mut().and_then(|c| c.asking.as_mut()) {
                asking.words = match asking.words {
                    Some(_) => None,
                    None => Some("amber orbit canvas delta ember fjord".into()),
                };
            }
        }),
        ("machines-connect-asking", "stop-asking", |s, _| {
            if s.machines.connect.as_ref().is_some_and(|c| c.asking.is_some()) {
                s.stop_asking();
            } else {
                crate::machines::scenes::connect_asking(s);
            }
        }),
        ("settings-repositories-limit", "repository-limit", |s, _| {
            if s.settings_sheet_visible() {
                crate::settings::repositories::dismiss(s);
            } else {
                crate::settings::repositories::choose(s);
            }
        }),
        ("settings-this-mac-remove", "confirm-data", |s, _| {
            s.settings.this_mac.erase = !s.settings.this_mac.erase;
        }),
        ("settings-this-mac-change", "change-role", |s, _| {
            s.settings.this_mac.changing = !s.settings.this_mac.changing;
        }),
        ("settings-this-mac", "remove-confirm", |s, _| {
            if s.settings.this_mac.confirming {
                s.close_remove_confirm();
            } else {
                s.open_remove_confirm();
            }
        }),
        // Settings: Secrets. The commander authorised on the vault (its card leaves and every
        // secret turns readable), and back; Replace's field; Remove's first press.
        ("settings-secrets-helper", "change-vault", |s, _| {
            s.settings.secrets.changing_store = !s.settings.secrets.changing_store;
        }),
        ("settings-secrets-moved", "authorised", |s, _| {
            let authorised = s
                .settings
                .secrets
                .overview
                .as_ref()
                .is_some_and(|o| matches!(o.status, ftll_protocol::secret::Status::Ok));
            s.settings.secrets.overview = Some(crate::settings::scenes::secrets_overview(!authorised));
        }),
        ("settings-secrets", "replace", |s, _| {
            let open = s.settings.secrets.replacing.is_some();
            s.replace_secret((!open).then(|| "provider/boat/api-key".to_owned()));
        }),
        ("settings-secrets", "remove-press", |s, _| {
            if s.settings.secrets.removing.is_some() {
                s.settings.secrets.removing = None;
            } else {
                s.remove_secret("provider/boat/api-key".into());
            }
        }),
        ("pulls-merge", "delete-branch", |s, _| {
            if let Some(ask) = &mut s.pulls.merge {
                ask.delete_branch = !ask.delete_branch;
            }
        }),
        // The Machines page (scripted in `scenes::motion`): a tile's switches flipping with the
        // caption under each changing, a capability moving between on, off and unavailable,
        // Baku installing and retrying, Boat's machines, readouts, spend, confirms and a joining machine, and a
        // machine asking to join.
        ("fleet-machines", "drain", |s, _| machines::drain(fleet(s))),
        ("fleet-machines", "builds", |s, _| machines::builds(fleet(s))),
        ("fleet-machines", "threads", |s, _| machines::threads(fleet(s))),
        ("fleet-machines", "three-d", |s, _| machines::three_d(fleet(s))),
        ("fleet-machines", "capability", |s, _| {
            machines::capability(fleet(s))
        }),
        ("fleet-machines", "join-request", |s, _| {
            machines::join_request(fleet(s))
        }),
        // Onboarding, the first thing anyone sees: choosing a role, a commander found on this
        // network, asking it and being refused, the agent check, the steps forward and back,
        // and making a pairing link.
        ("ob-welcome", "pick-commander", |s, _| {
            s.onboarding.pick = match s.onboarding.pick {
                Some(ftll_client::role::Role::Commander) => Some(ftll_client::role::Role::Client),
                _ => Some(ftll_client::role::Role::Commander),
            };
        }),
        ("ob-welcome-commander", "starting", |s, _| {
            s.onboarding.starting = match s.onboarding.starting {
                Some(_) => None,
                None => Some(0.0),
            };
        }),
        ("ob-connect", "asking", |s, _| {
            if s.machines.connect.as_ref().is_some_and(|c| c.asking.is_some()) {
                s.stop_asking();
            } else {
                s.ask_nearby(0);
            }
        }),
        ("ob-connect-asking", "refused", |s, _| {
            if s.machines.connect.as_ref().is_some_and(|c| c.asking.is_some()) {
                s.joined(1, Err("The construct denied this device.".into()));
            } else {
                crate::onboarding::scenes::connect_asking(s);
            }
        }),
        ("ob-agent-checking", "ready", |s, _| {
            if s.onboarding.report.is_some() {
                crate::onboarding::scenes::agent_checking(s);
            } else {
                crate::onboarding::scenes::agent_ready(s);
            }
        }),
        ("ob-commander", "join", |s, _| {
            s.onboarding.join = !s.onboarding.join
        }),
        ("ob-machines", "next-step", |s, _| {
            // Forward from Machines and back to it.
            if s.onboarding.step == ftll_protocol::setup::Step::Machines {
                s.finish_machines(false);
            } else {
                s.onboarding_back();
            }
        }),
        ("ob-machines-lan", "pairing", |s, _| {
            if s.onboarding.pairing.is_some() {
                s.onboarding.pairing = None;
            } else {
                crate::onboarding::scenes::machines_pairing(s);
            }
        }),
        // Swarms: a named swarm's tabs (Chat, Board, Drive), its Drive's editor, the create
        // sheet and its state in the sidebar.
        ("named-swarm", "tab-board", |s, _| {
            // A connected app: the Drive and Board ask the commander, as they do for real.
            s.outbox
                .get_or_insert_with(|| std::sync::Arc::new(crate::scenes::motion::Asked::default()));
            let tab = if s.hub.captains.tab == crate::captains::Tab::Board {
                crate::captains::Tab::Chat
            } else {
                crate::captains::Tab::Board
            };
            s.captain_tab(tab)
        }),
        ("named-swarm", "tab-drive", |s, _| {
            // A connected app: the Drive and Board ask the commander, as they do for real.
            s.outbox
                .get_or_insert_with(|| std::sync::Arc::new(crate::scenes::motion::Asked::default()));
            let tab = if s.hub.captains.tab == crate::captains::Tab::Drive {
                crate::captains::Tab::Chat
            } else {
                crate::captains::Tab::Drive
            };
            s.captain_tab(tab)
        }),
        ("named-swarm-drive", "edit", |s, _| {
            if s.hub.captains.drive.editing.is_some() {
                s.drive_cancel();
            } else {
                s.drive_edit();
            }
        }),
        ("named-swarm", "create-sheet", |s, _| {
            if s.hub.captains.create.is_some() {
                s.close_create();
            } else {
                crate::captains::scenes::create(s);
            }
        }),
        ("named-swarms", "state", |s, _| {
            use ftll_protocol::hub::HubState;
            if let Some(c) = s.store.hubs.captains.first_mut() {
                c.state = if c.state == HubState::Working {
                    HubState::Idle
                } else {
                    HubState::Working
                };
            }
        }),
        ("settings-notifications", "hours", |s, _| {
            s.settings.toggle_preference("attention.quiet_from")
        }),
        ("settings-diagnostics", "report", |s, _| {
            s.settings.toggle_preference("diagnostics-report")
        }),
        ("settings-providers", "text", |s, _| {
            s.settings.toggle_preference("models.text")
        }),
        ("settings-tools", "manage", |s, _| {
            s.settings.tools.managing = Some("github".into())
        }),
        ("settings-machines", "limits", |s, _| {
            s.settings_context(ftll_protocol::settings::Level::Machine {
                machine: "studio".into(),
            });
            s.settings.preference = Some("machine");
        }),
        ("settings-source-control", "project-prefix", project_override),
        ("settings-worktrees", "project-layout", project_override),
        ("settings-diffs", "split", |s, _| s.set_split(!s.git.split())),
        ("settings-keybindings", "conflict", |s, _| {
            if s.keys.keymap.conflicts.is_empty() {
                let chord = rune::Chord::parse("mod+k").unwrap();
                s.set_keybindings(s.keys.keymap.rebound("thread.pin", &chord));
            } else {
                s.set_keybindings(s.keys.keymap.reset("thread.pin"));
            }
        }),
        ("settings-appearance", "theme-picker", |s, _| {
            s.settings.toggle_preference("appearance.theme");
        }),
        ("settings-usage", "empty-period", |s, _| {
            if s.settings.usage.models.as_ref().is_some_and(Vec::is_empty) {
                crate::settings::scenes::usage(s);
            } else {
                crate::settings::scenes::usage_empty(s);
            }
        }),
        // Settings › Backups: a backup running and done, a new one arriving as the oldest kept
        // is pruned, and a failure.
        ("settings-backups", "running", |s, _| {
            if s.settings.backups.running() {
                crate::settings::scenes::backups(s);
            } else {
                crate::scenes::motion::backup_running(s);
            }
        }),
        ("settings-backups", "taken", |s, _| {
            let taken = s
                .settings
                .backups
                .status
                .as_ref()
                .is_some_and(|st| st.backups.first().is_some_and(|b| b.name.ends_with("manual")));
            if taken {
                crate::settings::scenes::backups(s);
            } else {
                crate::scenes::motion::backup_taken(s);
            }
        }),
        ("settings-backups", "failed", |s, _| {
            if let Some(status) = s.settings.backups.status.as_mut() {
                status.error = match status.error {
                    Some(_) => None,
                    None => Some("the disk is full. Free some space, then back up again".into()),
                };
            }
        }),
        // Settings › Updates: checking, a release found, its progress, the commander restarted
        // and its machines following, a failed update, the channel.
        ("settings-updates", "checking", |s, _| {
            crate::settings::scenes::updates_checking(s)
        }),
        ("settings-updates", "found", |s, _| {
            crate::settings::scenes::updates_found(s)
        }),
        ("settings-updates-ready", "progress", |s, _| {
            crate::settings::scenes::updates_progress(s)
        }),
        ("settings-updates", "restarted", |s, _| {
            crate::settings::scenes::updates_restarted(s)
        }),
        ("settings-updates-following", "followed", |s, _| {
            crate::settings::scenes::updates_followed(s)
        }),
        ("settings-updates", "failed", |s, _| {
            crate::settings::scenes::updates_failed(s)
        }),
        ("settings-updates", "channel", |s, _| {
            crate::settings::scenes::updates_channel(s)
        }),
        // Settings › Machines, the Boat card: Replace key, the key checked, the spend,
        // Disconnect's confirm, a refusal.
        ("boat-settings", "replace", |s, _| {
            crate::boat::scenes::card_replace(s)
        }),
        ("boat-settings", "checking", |s, _| {
            crate::boat::scenes::card_checking(s)
        }),
        ("boat-settings", "spend", |s, _| {
            crate::boat::scenes::card_spend(s)
        }),
        ("boat-settings", "disconnect", |s, _| {
            crate::boat::scenes::card_disconnect(s)
        }),
        ("boat-settings", "refused", |s, _| {
            crate::boat::scenes::card_refused(s)
        }),
        // The Issues screen: an issue arriving, another report of one, sorting and filtering,
        // an issue's page opened and back, triage, and Make a task.
        ("fleet-issues", "new-issue", |s, _| {
            crate::feedback::scenes::new_issue(s)
        }),
        ("fleet-issues", "another-report", |s, _| {
            crate::feedback::scenes::another_report(s)
        }),
        ("fleet-issues", "sort", |s, _| crate::feedback::scenes::sort(s)),
        ("fleet-issues", "filter", |s, _| {
            crate::feedback::scenes::filter(s)
        }),
        ("fleet-issues", "open", |s, _| {
            crate::feedback::scenes::open_close(s)
        }),
        ("fleet-issues-page", "triage", |s, _| {
            crate::feedback::scenes::triage(s)
        }),
        ("fleet-issues-page", "make-task", |s, _| {
            crate::feedback::scenes::make_task(s)
        }),
        // Settings › Worker tools: the default flipping (each following machine in turn), a
        // machine set its own way and back, a figure, a cell becoming unavailable.
        ("settings-worker-tools", "default-flip", |s, _| {
            crate::settings::scenes::tools_default_flip(s)
        }),
        ("settings-worker-tools", "set-here", |s, _| {
            crate::settings::scenes::tools_set_here(s)
        }),
        ("settings-worker-tools", "figure", |s, _| {
            crate::settings::scenes::tools_figure(s)
        }),
        ("settings-worker-tools", "unavailable", |s, _| {
            crate::settings::scenes::tools_unavailable(s)
        }),
        // A tile's Details unfolding and folding, its chevron cross-fading.
        ("fleet-machines", "details", |s, _| {
            s.toggle_machine_details(&"studio".into())
        }),
        ("fleet-baku-installing", "ready", |s, _| {
            machines::baku_ready(fleet(s))
        }),
        ("fleet-baku-failed", "retry", |s, _| {
            machines::baku_retry(fleet(s))
        }),
        ("boat", "arrive", |s, _| machines::boat_arrive(fleet(s))),
        ("boat", "readouts", |s, _| machines::boat_readouts(fleet(s))),
        ("boat", "spend", |s, _| machines::boat_spend(fleet(s))),
        // The 3D tab: a new take over the last, stepping back and to live, the hint fading.
        ("thread-3d-building", "new-take", |s, _| {
            crate::three_d::scenes::next_take(s)
        }),
        ("thread-3d-building", "reframed-take", |s, _| {
            crate::three_d::scenes::next_take_reframed(s)
        }),
        ("thread-3d", "step-back", |s, _| {
            let back = s.three_d.watch.as_ref().is_some_and(|w| w.picked.is_none());
            s.scene_step(if back { -1 } else { 9 });
        }),
        ("thread-3d", "orbit", |s, _| {
            if let Some(w) = s.three_d.watch.as_mut() {
                w.orbited = !w.orbited;
            }
        }),
        // The tab strip gaining 3D the first time the agent uses ftll_3d, and losing it.
        ("thread-3d", "tab-appears", |s, _| {
            let has = s.thread_has_scene();
            crate::three_d::scenes::scene_tab(s, !has);
        }),
        ("boat", "stop-confirm", |s, _| {
            machines::boat_confirm(s, crate::boat::Act::Stop)
        }),
        ("boat", "delete-confirm", |s, _| {
            machines::boat_confirm(s, crate::boat::Act::Delete)
        }),
        ("boat-setting-up", "join", |s, _| machines::boat_join(fleet(s))),
    ]
}

/// The scene's fleet, to change as the commander would.
fn fleet(s: &mut State) -> &mut ftll_protocol::machine::Fleet {
    s.store.fleet.as_mut().expect("a fleet")
}

/// Plays `act` from `scene` and back again, as input, with the window at rest before and after.
fn play_moment(scene: &str, what: &str, act: Act, reduced: bool) -> Run<State> {
    let setter = SCENES
        .iter()
        .find(|(n, _)| *n == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"))
        .1;
    let mut run = Run::new(open(setter, reduced), 60.0);
    // These scenes share a formula rendered by a worker. The simulated clock can
    // run through a whole second of idle frames before that worker gets a turn.
    if matches!(scene, "diagrams" | "quote-chip" | "read-aloud") {
        let limit = Instant::now() + std::time::Duration::from_secs(60);
        while run.rt.find("math").is_none() {
            assert!(Instant::now() < limit, "{scene}/{what}: formula did not render");
            std::thread::yield_now();
            run.rt.frame(0.);
        }
    }
    run.idle(1.0);
    run.step();
    for step in [what, "again"] {
        run.act(step, move |rt| {
            rt.update(move |s, tx| {
                act(s, tx);
                tx.animated();
            })
        });
        run.play(1.0);
    }
    run.quiet();
    run.play(0.5);
    run
}

/// The moments people make most (the palette, the right panel, the sidebar folding, Settings,
/// the Inbox and Threads views, opening a thread, the model picker, a row's menu), each done and
/// undone under Rune's motion gate: nothing snaps, blinks or pops. Opening another thread names it
/// at once by design (its title carries `MotionIntent::CUT`).
#[test]
fn the_common_moments_spring_without_snapping() {
    let wrong = par_map(&common_moments(), |&(scene, what, act)| {
        let mut wrong = Vec::new();
        let run = play_moment(scene, what, act, false);
        for f in run.finish() {
            if SNAPS.contains(&f.kind) {
                let name = f.element.trim_end_matches(" (pixels)");
                let mut detail = format!("{scene}/{what}: {f}");
                for track in &run.rec.tracks {
                    if motion_gate::short(&track.path) == name {
                        for (frame, snap) in &track.frames {
                            if frame.abs_diff(f.frame) <= 1 {
                                detail.push_str(&format!(
                                    "\n  frame {frame} rect {:?} opacity {:.3} scale {:.3}",
                                    snap.rect, snap.op, snap.scale
                                ));
                            }
                        }
                    }
                }
                wrong.push(detail);
            }
        }
        wrong
    })
    .concat();
    assert!(
        wrong.is_empty(),
        "{} motion failures\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_ready_print_resolves_once_per_theme_and_never_under_reduced_motion() {
    use crate::theme::dither::{self, Mode, Reveals};
    let mut rt = open(
        |s| {
            crate::scenes::hill::hill(s);
            s.appearance.look.backdrop = Some(ftll_design::theme::backdrop::Backdrop::Default);
        },
        false,
    );
    let mask = |rt: &Runtime<State>| {
        rt.instances.iter().find_map(|instance| {
            let id = instance.effect_mark()?;
            let spec = dither::registered(id)?;
            (spec.mode == Mode::PrintMask).then_some((id, spec.reveal))
        })
    };
    let mut clock = Reveals::default();
    for dark in [true, false, true] {
        rt.set_system_dark(dark);
        rt.frame(0.);
        let (id, duration) = mask(&rt).expect("the prepared print owns a reveal");
        assert_eq!(duration, crate::theme::motion::PRINT_REVEAL);
        for frame in 0..=60 {
            clock.begin(1. / 120.);
            let progress = clock.print(id, duration).1;
            assert_eq!(progress == 0., frame == 0);
            assert_eq!(clock.animating(), frame < 48);
            clock.end();
        }
        clock.begin(1. / 120.);
        clock.end();
        clock.begin(1. / 120.);
        assert_eq!(
            clock.print(id, duration).1,
            1.,
            "folding the sidebar must not replay the print"
        );
        clock.end();
    }
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    assert!(rt.find("backdrop").is_some());
    assert_eq!(mask(&rt), None);
    rt.set_system_reduced_transparency(true);
    rt.frame(0.);
    assert!(rt.find("backdrop").is_none());
    assert_eq!(mask(&rt), None);
}

#[test]
fn the_horizon_sweeps_once_without_rebuilding_the_list_or_replaying_when_hidden() {
    let connect = |rt: &mut Runtime<State>| {
        rt.update(|s, tx| {
            super::apply(
                s,
                Update::Connected {
                    machine: crate::scenes::EXAMPLE_HOST.into(),
                    log: "log_demo".into(),
                },
                tx,
            )
        });
        rt.frame(1. / 120.);
    };
    for reduced in [false, true] {
        let mut rt = open(
            |s| {
                crate::scenes::empty(s);
                s.appearance.look = crate::APP_LOOK;
                s.store.connection = ftll_client::Connection::Connecting;
            },
            reduced,
        );
        rt.frame(0.);
        connect(&mut rt);
        let image = rt.state.motion.routes.header.image();
        if reduced {
            assert!(image.is_none());
            assert!(rt.find("header-still").is_some());
        } else {
            let image = image.unwrap();
            image.wait().unwrap();
            assert_eq!(image.frame_count(), 60);
            rt.frame(0.);
            assert!(rt.state.motion.routes.header.playing());
            assert!(rt.find("header-sweep").is_some());
        }
        let builds = || crate::sidebar::BUILDS.with(std::cell::Cell::get);
        let before = builds();
        let mut offsets = vec![rt.state.motion.horizon];
        for _ in 0..90 {
            rt.frame(1. / 120.);
            offsets.push(rt.state.motion.horizon);
        }
        offsets.dedup();
        assert_eq!(
            offsets,
            if reduced {
                vec![0]
            } else {
                vec![1, 2, 3, 4, 3, 2, 1, 0]
            }
        );
        assert_eq!(builds(), before);
        rt.frame(3.);
        assert!(rt.state.motion.routes.header.image().is_none());
        assert!(rt.find("header-still").is_some());
        assert_eq!(rt.next_wake(), None);
        connect(&mut rt);
        assert!(
            rt.state.motion.connected.is_none(),
            "a duplicate update replayed the sweep"
        );
        rt.update(|s, _| s.store.connection = ftll_client::Connection::Connecting);
        connect(&mut rt);
        rt.set_live_visible(false);
        rt.frame(0.1);
        rt.set_live_visible(true);
        rt.frame(0.1);
        assert_eq!(rt.state.motion.horizon, 0);
        assert_eq!(play_out(&mut rt), (0, None));
    }
}

#[test]
fn the_rail_highlight_retargets_in_flight_and_rests_on_the_selected_button() {
    for reduced in [false, true] {
        let mut rt = open(
            |s| {
                crate::scenes::projects(s);
                s.appearance.look = crate::APP_LOOK;
            },
            reduced,
        );
        rt.frame(0.);
        rt.settle_all();
        let rect = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap().0;
        let start = rect(&rt, "rail-lit");
        assert_eq!(start, rect(&rt, "rail-threads"));
        rt.click("rail-search");
        for _ in 0..3 {
            rt.frame(1. / 60.);
        }
        let search = rect(&rt, "rail-search");
        let mid = rect(&rt, "rail-lit");
        if reduced {
            assert_eq!(mid, search);
        } else {
            assert!(
                mid[1] > start[1] && mid[1] < search[1],
                "{start:?} -> {mid:?} -> {search:?}"
            );
        }
        rt.click("rail-inbox");
        rt.frame(1. / 60.);
        let inbox = rect(&rt, "rail-inbox");
        let next = rect(&rt, "rail-lit");
        if reduced {
            assert_eq!(next, inbox);
        } else {
            assert!(
                next[1] > inbox[1] && next[1] < search[1],
                "{mid:?} -> {next:?} -> {inbox:?}"
            );
        }
        for button in [
            "rail-inbox",
            "rail-threads",
            "rail-swarms",
            "rail-issues",
            "rail-settings",
            "rail-machines",
        ] {
            if button != "rail-inbox" {
                rt.click(button);
            }
            assert_eq!(play_out(&mut rt), (0, None), "{button}");
            assert_eq!(rect(&rt, "rail-lit"), rect(&rt, button));
        }
    }
}

#[test]
fn editing_a_project_keeps_the_caret_and_actions_in_place() {
    for reduced in [false, true] {
        let mut rt = open(crate::organize::identity::edit_scene, reduced);
        rt.frame(0.);
        rt.settle_all();
        let anchors = |rt: &Runtime<State>| {
            ["identity-name", "identity-tools", "identity-save"].map(|key| rt.presented(key).unwrap().0)
        };
        let start = anchors(&rt);
        for key in [rune::Key::Backspace, rune::Key::Text("Beacon".into())] {
            let empty = key == rune::Key::Backspace;
            rt.key(rune::KeyEvent {
                key,
                mods: Default::default(),
            });
            for _ in 0..12 {
                rt.frame(1. / 60.);
                assert_eq!(anchors(&rt), start);
            }
            assert_eq!(rt.find("identity-error").is_some(), empty);
        }

        // A second choice retargets the same highlight, even mid-slide.
        for target in ["identity-tools", "identity-web"] {
            rt.click(target);
            rt.frame(1. / 60.);
            if reduced {
                assert_eq!(
                    rt.presented("identity-lit").unwrap().0,
                    rt.presented(target).unwrap().0
                );
            }
        }
        for _ in 0..30 {
            rt.frame(1. / 60.);
        }
        assert_eq!(
            rt.presented("identity-lit").unwrap().0,
            rt.presented("identity-web").unwrap().0
        );
    }
}

/// A segmented control's pill and a tab strip's rule are one element each, drawn under the strip
/// and placed by the strip: they must land exactly on the segment and the tab they mark, at rest
/// and after a pick has slid them over.
#[test]
fn a_pill_and_a_tab_rule_sit_exactly_under_what_they_mark() {
    let mut rt = open(crate::pulls::scenes::merge, false);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let rect = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("no {key}"))
    };
    let check = |rt: &Runtime<State>| {
        let s = &rt.state.pulls;
        let method = s.merge.map(|m| m.method.name()).unwrap_or_default();
        let marks = [
            (
                "pulls-filter-lit",
                format!("pulls-filter-{}", s.filter.name()),
                false,
            ),
            ("pulls-method-lit", format!("pulls-method-{method}"), false),
            ("pulls-tab-rule", format!("pulls-tab-{}", s.tab.name()), true),
        ];
        for (mark, under, rule) in marks {
            let (m, u) = (rect(rt, mark), rect(rt, &under));
            let close = |a: f32, b: f32| (a - b).abs() < 0.5;
            assert!(
                close(m[0], u[0]) && close(m[2], u[2]),
                "{mark} {m:?} isn't under {under} {u:?}"
            );
            if rule {
                assert!(
                    close(m[1] + m[3], u[1] + u[3]),
                    "{mark} {m:?} isn't at the foot of {under} {u:?}"
                );
            } else {
                assert!(
                    close(m[1], u[1]) && close(m[3], u[3]),
                    "{mark} {m:?} isn't on {under} {u:?}"
                );
            }
        }
    };
    check(&rt);
    rt.update(|s, tx| {
        use ftll_protocol::pulls::{Filter, Method};
        s.pulls.filter = Filter::Closed;
        if let Some(ask) = &mut s.pulls.merge {
            ask.method = Method::Rebase;
        }
        s.pulls.tab = crate::pulls::Tab::Checks;
        tx.animated();
    });
    rt.frame(2.0 / 60.0);
    rt.settle_all();
    rt.frame(3.0 / 60.0);
    check(&rt);
}

/// A group change can interrupt a trip to Working. Only the moving row gets a backing,
/// and it must leave the rendered tree even if there are no more shell events.
#[test]
fn a_crossing_row_stays_lifted_until_it_lands() {
    for reduced in [false, true] {
        let mut rt = open(crate::organize::scenes::working, reduced);
        rt.frame(0.0);
        rt.settle_all();
        let lifted = |rt: &Runtime<State>| {
            rt.elements()
                .into_iter()
                .filter_map(|e| e.key)
                .filter(|k| k.starts_with("crossing-"))
                .collect::<Vec<_>>()
        };
        let sqlite: ftll_protocol::ThreadId = "t-sqlite".into();
        for (seq, event) in [
            (
                901,
                Event::ThreadStatusChanged {
                    activity: None,
                    thread: sqlite.clone(),
                    status: ThreadStatus::Running,
                },
            ),
            (
                902,
                Event::ThreadGroupSet {
                    thread: sqlite.clone(),
                    group: Some("Launch week".into()),
                },
            ),
        ] {
            rt.update(|s, tx| super::apply(s, super::event(Topic::Shell, seq, event), tx));
            for _ in 0..10 {
                rt.frame(1.0 / 60.0);
                if !reduced {
                    let elements = rt.elements();
                    let rect = |key: &str| {
                        elements
                            .iter()
                            .find(|e| e.key.as_deref() == Some(key))
                            .unwrap()
                            .rect
                    };
                    let row = rect("thread-t-sqlite");
                    let cover = rect("crossing-t-sqlite");
                    assert!(
                        cover[1] < row[1] && cover[1] + cover[3] > row[1] + row[3],
                        "the backing extends past both edges of the row"
                    );
                }
            }
            if reduced {
                assert!(lifted(&rt).is_empty());
            } else {
                assert_eq!(lifted(&rt), ["crossing-t-sqlite"]);
            }
        }
        for _ in 0..36 {
            rt.frame(1.0 / 60.0);
        }
        assert!(lifted(&rt).is_empty(), "set down after its travel");
    }
}

/// What still travels in `rec`: an element whose box or scale changes on two frames in a row
/// (a cut changes it on one). Only the outermost that moves is named, once.
fn travels(rec: &motion_gate::Recording) -> Vec<String> {
    let moving = |t: &motion_gate::Track, k: usize| -> bool {
        let at = |k: usize| t.frames.iter().find(|(f, _)| *f == k).map(|(_, s)| s);
        match (at(k - 1), at(k)) {
            (Some(a), Some(b)) => {
                (0..4).any(|i| (a.rect[i] - b.rect[i]).abs() > 0.5) && a.scrolled == b.scrolled
                    || (a.scale - b.scale).abs() > 0.005
            }
            _ => false,
        }
    };
    let mut out = Vec::new();
    for t in &rec.tracks {
        let frames: Vec<usize> = t.frames.iter().map(|(k, _)| *k).filter(|k| *k > 0).collect();
        let travelled = frames.windows(2).any(|w| {
            w[1] == w[0] + 1
                && moving(t, w[0])
                && moving(t, w[1])
                && !t
                    .parent
                    .is_some_and(|p| moving(&rec.tracks[p], w[0]) && moving(&rec.tracks[p], w[1]))
        });
        if travelled {
            out.push(motion_gate::short(&t.path));
        }
    }
    out
}

/// Reduce Motion: every scripted scene and every common moment cross-fades or cuts. Nothing
/// travels, grows or scales on its way, and nothing is left moving.
#[test]
fn under_reduce_motion_nothing_travels() {
    // The check sees travel where there is some: the right panel and the palette in full motion.
    for (scene, what, act) in common_moments()
        .into_iter()
        .filter(|(_, what, _)| ["panel", "palette"].contains(what))
    {
        let run = play_moment(scene, what, act, false);
        assert!(
            !travels(&run.rec).is_empty(),
            "{scene}/{what} travels in full motion"
        );
    }
    let scenes: Vec<_> = motion_scenes().collect();
    let mut wrong = par_map(&scenes, |&(name, scene)| {
        let mut run = Run::new(open(scene, true), 60.0);
        run.step();
        while run.rt.state.motion.scripted() && run.rec.frames < 60 * 30 {
            run.step();
        }
        run.play(1.5);
        travels(&run.rec)
            .into_iter()
            .map(|e| format!("{name}: {e}"))
            .collect::<Vec<_>>()
    })
    .concat();
    wrong.extend(
        par_map(&common_moments(), |&(scene, what, act)| {
            let run = play_moment(scene, what, act, true);
            travels(&run.rec)
                .into_iter()
                .map(|e| format!("{scene}/{what}: {e}"))
                .collect::<Vec<_>>()
        })
        .concat(),
    );
    assert!(wrong.is_empty(), "{} travel:\n{}", wrong.len(), wrong.join("\n"));
}

/// The result of an act the user waits on is a beat wherever it lands: a push answered is, and a
/// reply nobody waits on (a read the app made on its own) isn't.
#[test]
fn an_answered_act_is_a_beat_and_an_unasked_reply_is_not() {
    #[derive(Default)]
    struct Numbered(std::sync::atomic::AtomicU64);
    impl ftll_client::Outbox for Numbered {
        fn send(&self, _: ftll_protocol::Command) -> ftll_protocol::RequestId {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            ftll_protocol::RequestId(format!("r{n}"))
        }
        fn watch(&self, _: ftll_protocol::ThreadId) {}
        fn unwatch(&self, _: ftll_protocol::ThreadId) {}
    }
    let mut s = State::default();
    crate::scenes::streaming(&mut s);
    s.outbox = Some(std::sync::Arc::new(Numbered::default()));
    s.git_act(ftll_protocol::git::GitAction::Push);
    let replied = |request: &str| Update::Replied {
        request: ftll_protocol::RequestId(request.into()),
        reply: ftll_protocol::Reply::Accepted,
    };
    assert!(super::ui_beat(&s, &replied("r0")), "the push answered");
    assert!(
        !super::ui_beat(&s, &replied("elsewhere")),
        "a reply nobody waits on"
    );
}

#[test]
fn closing_accounts_cancels_the_refresh_and_timestamp_timers() {
    let mut rt = open(
        |s| {
            crate::settings::scenes::account_usage(s);
            s.sidebar.clock = None;
            s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
        },
        false,
    );
    rt.frame(0.);
    assert!(rt.next_wake().is_some());
    rt.update(|s, _| s.close_settings());
    check_clock(false, &mut rt);
}

#[test]
fn only_the_visible_setup_list_moves_when_its_answer_arrives() {
    let mut s = State::default();
    crate::onboarding::scenes::done_one(&mut s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    let answer = |s: &State| Update::Replied {
        request: s.settings.accounts.loading.clone().unwrap(),
        reply: ftll_protocol::Reply::Account(ftll_protocol::credential::Reply::Accounts { accounts: vec![] }),
    };
    s.list_accounts();
    let stale = answer(&s);
    s.list_accounts();
    let current = answer(&s);
    assert!(!super::ui_beat(&s, &stale));
    assert!(super::ui_beat(&s, &current));
    s.onboarding_continue();
    assert!(!super::ui_beat(&s, &current), "the tour covers Ready");

    let mut s = State::default();
    crate::settings::scenes::setup_limits(&mut s);
    let reading = Update::Replied {
        request: "usage".into(),
        reply: ftll_protocol::Reply::Account(ftll_protocol::credential::Reply::Usage { reports: vec![] }),
    };
    assert!(super::ui_beat(&s, &reading));
    s.manage_account(&"work".into());
    assert!(!super::ui_beat(&s, &reading), "Manage covers the readings");
}

/// An approval holding the run: once the card has landed the agent isn't working, so the
/// transcript drops its live "Working" line and the live pacer rests. The amber card is the only
/// live signal.
#[test]
fn an_approval_holding_the_run_leaves_the_card_the_only_live_signal() {
    let mut rt = open(crate::approvals::scenes::approval_arrives, false);
    rt.frame(0.0);
    assert!(rt.find("live").is_some(), "working before the approval");
    let mut t = 0.0;
    while rt.state.motion.scripted() && t < 5.0 {
        t += 1.0 / 60.0;
        rt.frame(t);
    }
    rt.settle_all();
    rt.frame(t + 1.0 / 60.0);
    assert!(rt.find("live").is_none(), "no Working line under the card");
    assert!(
        !rt.state.live(),
        "the live pacer rests while the run waits on you"
    );
}
