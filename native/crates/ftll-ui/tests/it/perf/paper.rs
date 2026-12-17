//! Frame budgets for the Paper screens. Drive the app's clocks and inputs with the
//! desktop fonts and compositor marks. Timings end when Rune has built the instances.

mod thread;

use std::time::{Duration, Instant};

use ftll_design::theme::{brand, dither};
use ftll_design::window::{FAMILIES, FONTS};
use ftll_ui::app::State;
use ftll_ui::onboarding::scenes;
use rune::Runtime;

use super::{FRAME, budget_alone, emit, emit_spread, runtime};

pub(super) fn window(scene: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    state.appearance.look = ftll_ui::APP_LOOK;
    state.apply_device();
    scene(&mut state);
    let mut rt = runtime(state);
    rt.track_marks = true;
    for font in FONTS {
        rt.add_font(*font);
    }
    rt.set_font_families(FAMILIES.0, FAMILIES.1);
    rt
}

/// Let transitions finish on their own. A timer can keep the window awake even
/// when Rune reports no continuous animation.
fn rests(rt: &mut Runtime<State>, page: &str) {
    for _ in 0..180 {
        rt.frame(FRAME);
    }
    let commits = rt.stats.commits;
    for _ in 0..60 {
        assert_eq!(rt.next_wake(), None, "{page} scheduled a wake");
        assert!(!rt.frame(FRAME), "{page} is animating");
    }
    assert_eq!(rt.stats.commits, commits, "{page} still commits views");
}

fn strand(rt: &mut Runtime<State>, page: &str, frames: usize) -> Duration {
    let limit = Instant::now() + Duration::from_secs(60);
    while rt.find("mercury").is_none() {
        assert!(Instant::now() < limit, "{page} did not load");
        std::thread::yield_now();
        rt.frame(0.);
    }
    rt.settle_all();
    rt.frame(1.);
    let commits = rt.stats.commits;
    let mut samples = Vec::new();
    for _ in 0..frames {
        let wake = rt.next_wake().expect("visible strand plays");
        let start = Instant::now();
        rt.frame(wake.as_secs_f64() + 0.001);
        samples.push(start.elapsed());
    }
    assert_eq!(rt.stats.commits, commits, "strand rebuilt {page}");
    let p99 = emit_spread(&format!("{page}.strand"), 1, &mut samples).1;
    rt.set_live_visible(false);
    rests(rt, page);
    rt.set_live_visible(true);
    rt.frame(0.);
    p99
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper:: -- --nocapture --test-threads=1"
)]
fn onboarding_launch_reaches_the_role_choice_and_rests() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(scenes::launch);
        rt.frame(0.);
        assert!(rt.find("onboarding-launch").is_some());
        let mut frames = Vec::new();
        let mut progress = 0.;
        // Sample each 60 Hz update, including the first frame that builds Welcome.
        let welcome = loop {
            let dt = 1. / 60.;
            assert!(rt.clock() < brand::LAUNCH_SECONDS + dt);
            assert!(rt.next_wake().is_some_and(|d| d <= Duration::from_secs_f64(dt)));
            let start = Instant::now();
            rt.frame(dt);
            let elapsed = start.elapsed();
            if rt.find("welcome").is_some() {
                break elapsed;
            }
            assert!(
                rt.instances
                    .iter()
                    .any(|i| i.effect_mark() == Some(dither::id::SAND))
            );
            let sand = dither::registered(dither::id::SAND).unwrap();
            assert!(sand.seed > progress, "the sand must advance");
            progress = sand.seed;
            frames.push(elapsed);
        };
        assert!(progress > 0.9 * brand::LAUNCH_SECONDS as f32);
        assert!(rt.find("role-client").is_some());
        emit("onboarding.welcome", 1, welcome);
        let p99 = emit_spread("onboarding.sand", 1, &mut frames).1;
        *run = p99.max(welcome).max(strand(&mut rt, "Welcome", 72));
        for (key, target, metric) in [
            (rune::Key::Down, "topology-Local", "onboarding.local"),
            (rune::Key::Up, "topology-Welcome", "onboarding.viewer"),
        ] {
            let start = Instant::now();
            rt.key(rune::KeyEvent {
                key,
                mods: rune::Mods::default(),
            });
            rt.frame(FRAME);
            let first = start.elapsed();
            assert!(rt.find(target).is_some(), "missing {target}");
            frames.clear();
            for _ in 0..60 {
                let start = Instant::now();
                rt.frame(FRAME);
                frames.push(start.elapsed());
            }
            emit(&format!("{metric}.first"), 1, first);
            *run = (*run).max(first).max(emit_spread(metric, 1, &mut frames).1);
            if target == "topology-Welcome" {
                *run = (*run).max(strand(&mut rt, "Welcome", 72));
            } else {
                rests(&mut rt, target);
            }
        }
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "launch and Welcome {runs:?}");
}

/// Follow Return through the tour. A slow first paint of one illustration
/// would disappear in a percentile over all the intervening animation frames.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper:: -- --nocapture --test-threads=1"
)]
fn onboarding_tour_changes_pages_within_a_frame_and_rests() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(scenes::paired);
        rt.frame(0.);
        *run = strand(&mut rt, "Paired", 60);
        let mut frames = Vec::new();
        for (name, _) in scenes::SCENES
            .iter()
            .filter(|(name, _)| name.starts_with("ob-tour-"))
        {
            let started = Instant::now();
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::default(),
            });
            rt.frame(FRAME);
            let first = started.elapsed();
            *run = (*run).max(first);
            for _ in 0..60 {
                let started = Instant::now();
                rt.frame(FRAME);
                frames.push(started.elapsed());
            }
            assert!(
                rt.elements().iter().any(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|key| key.eq_ignore_ascii_case(&name[3..]))
                }),
                "{name} did not open"
            );
            emit(name, 1, first);
            if rt.find("mercury").is_some() || rt.find("mercury-still").is_some() {
                *run = (*run).max(strand(&mut rt, name, 60));
            } else {
                rests(&mut rt, name);
            }
        }
        let p99 = emit_spread("onboarding.tour", frames.len() / 60, &mut frames).1;
        *run = (*run).max(p99);
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "tour {runs:?}");
}

/// Split the post-launch mark and pairing frames out of the general motion
/// sweep. At 120 Hz a single slow handoff can disappear from the whole tour's p99.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::onboarding_first_run -- --nocapture --test-threads=1"
)]
fn onboarding_first_run_hands_off_the_wordmark_and_pairs() {
    let _alone = budget_alone();
    for reduced in [false, true] {
        let mut worst = [Duration::ZERO; 3];
        for run in &mut worst {
            let mut rt = window(scenes::first_run);
            rt.set_system_reduced_motion(reduced);
            let stages = [
                ("welcome", "wordmark"),
                ("pairing-signal", "pair"),
                ("topology-Connecting", "connecting"),
                ("step-Done", "paired"),
            ];
            let mut samples = stages.map(|_| Vec::new());
            let mut next = 0;
            for frame in 0..1200 {
                let start = Instant::now();
                rt.frame(if frame == 0 { 0. } else { FRAME });
                let elapsed = start.elapsed();
                if next < stages.len() && rt.find(stages[next].0).is_some() {
                    next += 1;
                }
                if next > 0 {
                    samples[next - 1].push(elapsed);
                }
            }
            assert!(!rt.state.motion.scripted());
            assert!(rt.find("step-Done").is_some());
            for ((key, label), mut frames) in stages.into_iter().zip(samples) {
                assert!(!frames.is_empty(), "missing {key}");
                let metric = format!("onboarding.{label}.{}", if reduced { "reduced" } else { "full" });
                let first = frames[0];
                emit(&format!("{metric}.first"), 1, first);
                *run = (*run).max(first).max(emit_spread(&metric, 1, &mut frames).1);
            }
            if reduced {
                rests(&mut rt, "Paired");
            } else {
                *run = (*run).max(strand(&mut rt, "Paired", 60));
            }
        }
        worst.sort();
        assert!(worst[1] < Duration::from_millis(8), "first run {worst:?}");
    }
}

/// Only a pending approval or a live connection attempt runs the 12 Hz
/// indicator. The independent strand must stop when the window is hidden.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::onboarding_pairing -- --nocapture --test-threads=1"
)]
fn onboarding_pairing_pages_only_tick_while_waiting() {
    let _alone = budget_alone();
    for (name, key, activity) in [
        ("ob-connect", "connect-nearby", Activity::Still),
        ("ob-connect-link", "connect-link", Activity::Still),
        ("ob-connect-asking", "connect-phrase", Activity::Setup),
        ("ob-connect-refused", "connect-ask-again", Activity::Still),
        ("ob-connecting", "connecting", Activity::Setup),
        ("ob-paired", "step-Done", Activity::Still),
    ] {
        page_budget(name, key, activity);
    }
}

/// Waiting for a browser or showing a saved subscription needs no live clock.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::onboarding_accounts -- --nocapture --test-threads=1"
)]
fn onboarding_accounts_and_ready_pages_paint_and_rest() {
    let _alone = budget_alone();
    for (name, key) in [
        ("ob-accounts", "account-provider-openai"),
        ("ob-accounts-key", "account-key"),
        ("ob-accounts-browser", "sign-in-code"),
        ("ob-accounts-chatgpt", "sign-in-open"),
        ("ob-accounts-first-model", "ob-add-account"),
        ("ob-accounts-choose", "ob-manage-work"),
        ("ob-accounts-more", "account-provider-openai"),
        ("ob-done-free", "done-facts"),
        ("ob-done-one", "done-facts"),
        ("ob-done-both", "done-facts"),
        ("ob-done", "step-Done"),
        ("ob-done-login", "done-login"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::account_usage -- --nocapture --test-threads=1"
)]
fn account_usage_in_settings_and_setup_paints_and_rests() {
    let _alone = budget_alone();
    for (name, key) in [
        ("settings-account-manager", "account-subscriptions"),
        ("settings-subscriptions", "subscriptions-list"),
        ("settings-accounts-empty", "accounts-empty"),
        ("settings-accounts-failed", "accounts-retry"),
        ("settings-account-usage", "account-usage-acc_work"),
        ("settings-accounts-manage", "account-done"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    page_budget_at(
        "ob-account-usage",
        "ob-usage-work",
        Activity::Still,
        (1350., 900.),
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::account_sheets -- --nocapture --test-threads=1"
)]
fn account_sheets_wait_for_input_or_a_provider_reply() {
    let _alone = budget_alone();
    for (name, key) in [
        ("settings-accounts-choose", "account-continue"),
        ("settings-accounts-key", "account-key"),
        ("settings-accounts-codex", "account-submit"),
        ("settings-accounts-sign-in", "account-answer-enterpriseUrl"),
        ("settings-accounts-signing-in", "sign-in-code"),
        ("settings-accounts-endpoint", "endpoint-url"),
        ("settings-accounts-import", "import-list"),
        ("settings-sign-in-starting", "sign-in-close"),
        ("settings-sign-in-code", "sign-in-code"),
        ("settings-sign-in-paste", "sign-in-paste"),
        ("settings-sign-in-done", "sign-in-done"),
        ("settings-sign-in-expired", "sign-in-again"),
        ("settings-sign-in-failed", "sign-in-failed"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

/// A joined machine can sit beside a fresh invitation. The new invitation
/// keeps the timer running until it expires, even with the join confirmed.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::onboarding_local -- --nocapture --test-threads=1"
)]
fn onboarding_local_setup_only_ticks_during_work_or_an_invitation() {
    let _alone = budget_alone();
    for (name, key, activity) in [
        ("ob-welcome-starting", "starting", Activity::Setup),
        ("ob-agent-checking", "onboarding-progress", Activity::Setup),
        ("ob-agent", "checks-ok", Activity::Still),
        ("ob-agent-missing", "checks", Activity::Still),
        ("ob-agent-restart", "checks", Activity::Still),
        ("ob-agent-failed", "checks", Activity::Still),
        ("ob-agent-fixing", "onboarding-progress", Activity::Setup),
        ("ob-import", "found", Activity::Still),
        ("ob-import-copying", "onboarding-progress", Activity::Setup),
        ("ob-import-done", "imported", Activity::Still),
        ("ob-import-empty", "step-Import", Activity::Still),
        ("ob-tools", "tools-options", Activity::Still),
        ("ob-tools-installing", "onboarding-progress", Activity::Setup),
        ("ob-project", "project-repo", Activity::Still),
        ("ob-project-chosen", "project-facts", Activity::Still),
        ("ob-machines", "machine-reach", Activity::Still),
        ("ob-machines-lan", "machine-reach", Activity::Still),
        ("ob-machines-pairing", "pairing-command", Activity::Setup),
        ("ob-machines-joined", "machine-joined", Activity::Setup),
        ("ob-done-installing", "setup-hide", Activity::Setup),
    ] {
        page_budget(name, key, activity);
    }
}

#[derive(Clone, Copy)]
enum Activity {
    Still,
    Setup,
    Thread,
    Clone,
    Reconnecting,
    Back,
    Loading,
    Resuming,
    Traffic,
}

fn finish_thread(rt: &mut Runtime<State>) {
    assert!(rt.state.running());
    let view = rt.state.thread().unwrap();
    let thread = view.thread.id.clone();
    let done = ftll_ui::motion::event(
        ftll_client::Topic::Thread(thread.clone()),
        view.seq.0 + 1,
        ftll_protocol::Event::ThreadStatusChanged {
            activity: None,
            thread,
            status: ftll_protocol::ThreadStatus::Idle,
        },
    );
    rt.update(move |s, tx| ftll_ui::motion::apply(s, done, tx));
    assert!(!rt.state.running());
}

/// Time first paint separately so one slow frame cannot disappear among the
/// settling frames. Only pages with visible activity may run the 12 Hz clock.
fn page_budget(name: &str, key: &str, activity: Activity) {
    page_budget_at(name, key, activity, super::WINDOW);
}

fn page_budget_at(name: &str, key: &str, activity: Activity, size: (f32, f32)) {
    let setup = ftll_ui::scenes::SCENES
        .iter()
        .find(|(scene, _)| *scene == name)
        .unwrap()
        .1;
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(|s| {
            if name == "files-image" {
                s.files.set_waker(std::sync::Arc::new(|| {}));
            }
            setup(s);
        });
        rt.set_viewport(size, 2.);
        let start = Instant::now();
        rt.frame(0.);
        let first = start.elapsed();
        // Virtual frames can outrun the worker. Measure the paint that picks up
        // the decoded image, leaving the worker's wait outside the frame.
        if let Some(image) = rt.state.files.viewer.as_ref().and_then(|v| v.image.as_ref()) {
            image.wait().unwrap();
        }
        let mut frames = Vec::with_capacity(120);
        for _ in 0..120 {
            let start = Instant::now();
            rt.frame(FRAME);
            frames.push(start.elapsed());
        }
        assert!(rt.find(key).is_some(), "{name} never drew {key}");
        emit(&format!("{name}.first"), 1, first);
        *run = first.max(emit_spread(name, 1, &mut frames).1);
        // Isolate the indicator from a streaming thread behind it.
        if matches!(activity, Activity::Clone)
            || matches!(activity, Activity::Reconnecting) && rt.state.running()
        {
            finish_thread(&mut rt);
            rt.frame(FRAME);
        }
        if !matches!(activity, Activity::Still | Activity::Traffic) {
            let tick = rt.state.appearance.pacer.tick();
            for _ in 0..120 {
                rt.frame(FRAME);
            }
            assert_eq!(rt.state.appearance.pacer.tick() - tick, 12, "{name}");
        }
        match activity {
            Activity::Still => {}
            Activity::Traffic => {
                let rebuilds = rt.stats.rebuilds;
                assert!(rt.find("map-traffic").is_some());
                for _ in 0..60 {
                    let clock = rt.state.fleet.map.clock;
                    rt.frame(super::MAP_FRAME);
                    assert!(rt.state.fleet.map.clock > clock);
                }
                assert_eq!(rt.stats.rebuilds, rebuilds, "{name} rebuilt with each sample");
                let mut sample = rt.state.store.flows.clone().unwrap();
                sample.at += 1_000;
                for link in &mut sample.links {
                    link.rates.clear();
                }
                rt.update(move |s, tx| {
                    let update = ftll_client::Update::Stream {
                        topic: ftll_client::Topic::Flows,
                        item: ftll_protocol::StreamItem::Flows(Box::new(sample)),
                    };
                    ftll_ui::motion::apply(s, update, tx);
                });
            }
            Activity::Setup => rt.set_system_reduced_motion(true),
            Activity::Thread | Activity::Resuming => finish_thread(&mut rt),
            Activity::Loading => rt.update(|s, _| {
                s.apply(ftll_client::Update::Unavailable {
                    topic: ftll_client::Topic::Thread(s.selected.clone().unwrap()),
                    error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Unreachable, "Offline"),
                });
            }),
            Activity::Reconnecting => {
                let draft = rt.state.composer.draft.text.clone();
                let lost = rt.state.offline.lost_at.unwrap();
                rt.update(move |s, _| s.sidebar.clock = Some(lost + ftll_ui::connection::OFFLINE_AFTER));
                rt.frame(FRAME);
                if rt.find("connection-error").is_some() {
                    rt.click("connection-details");
                    rt.frame(FRAME);
                }
                assert_eq!(rt.state.composer.draft.text, draft);
            }
            Activity::Back => {
                finish_thread(&mut rt);
                rt.frame(FRAME);
                let back = rt.state.offline.back_at.unwrap();
                rt.state.sidebar.clock = Some(back + ftll_ui::connection::BACK_FOR);
            }
            Activity::Clone => rt.update(|s, _| {
                s.scripts.clones[0].state = ftll_protocol::repo::CloneState::Done;
            }),
        }
        if matches!(activity, Activity::Still)
            && (rt.find("mercury").is_some() || rt.find("mercury-still").is_some())
        {
            *run = (*run).max(strand(&mut rt, name, 60));
        } else {
            rests(&mut rt, name);
        }
        let settled = match activity {
            Activity::Back => {
                assert!(rt.find(key).is_none(), "Back did not leave");
                "connection-route"
            }
            Activity::Traffic => {
                assert!(rt.find("map-traffic").is_none());
                key
            }
            Activity::Reconnecting => "connection-strip",
            Activity::Loading => "retry-load",
            Activity::Resuming => {
                assert!(rt.find(key).is_none(), "still showing a live continuation");
                "composer-input"
            }
            _ => key,
        };
        assert!(rt.find(settled).is_some(), "{name} closed before the idle check");
        if !rt.state.onboarding.open && !rt.state.sidebar.closed {
            pinned_mark(&rt);
        }
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "{name} {runs:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::issues_ -- --nocapture --test-threads=1"
)]
fn issues_and_cleanup_results_paint_within_a_frame_and_rest() {
    let _alone = budget_alone();
    for (name, key) in [
        ("fleet-issues", "issue-42"),
        ("fleet-issues-page", "issue-page-42"),
        ("fleet-issues-activation", "issue-decision"),
        ("fleet-issues-decision", "decision-summary"),
        ("fleet-issues-queued", "issue-cleanup-on"),
        ("fleet-issues-waiting", "issue-decision"),
        ("fleet-issues-fixing", "issue-worker"),
        ("fleet-issues-fixed", "issue-fix"),
        ("fleet-issues-off", "issue-cleanup-off"),
        ("fleet-issues-empty", "issues-refresh"),
        ("fleet-issues-assigned", "issue-view-board"),
        ("fleet-issues-task", "issue-close"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::construct_ -- --nocapture --test-threads=1"
)]
fn construct_conversation_and_inspector_paint_and_rest() {
    let _alone = budget_alone();
    for (name, key) in [
        ("commander", "chief-cleanup"),
        ("commander-memory", "chief-add-memory"),
        ("commander-activity", "chief-event-0"),
        ("commander-pause", "chief-pause-options"),
        ("commander-catch-up", "chief-brief-signature"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::map_ -- --nocapture --test-threads=1"
)]
fn map_and_machine_list_rest_without_remote_traffic() {
    let _alone = budget_alone();
    for (name, key) in [
        ("machines-map-local", "map-construct"),
        ("machines-map-quiet", "map-construct"),
        ("machines-map-four", "map-node-m-forge"),
        ("machines-list", "machine-studio"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    for (name, key) in [
        ("machines-map-node", "machine-studio"),
        ("machines-map-link", "map-link-card-you"),
    ] {
        page_budget_at(name, key, Activity::Traffic, (1180., 760.));
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::add_repo_ -- --nocapture --test-threads=1"
)]
fn add_repo_sheets_rest_after_the_thread_and_clone_finish() {
    let _alone = budget_alone();
    for (name, key, activity) in [
        ("clone-dialog", "clone-preview", Activity::Thread),
        ("clone-github", "clone-repo-octocat/Hello-World", Activity::Thread),
        ("clone-limited", "clone-repos-note", Activity::Thread),
        ("clone-progress", "clone-progress", Activity::Clone),
    ] {
        page_budget(name, key, activity);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::connection_ -- --nocapture --test-threads=1"
)]
fn connection_routes_and_cards_rest_after_streaming() {
    let _alone = budget_alone();
    for (name, key) in [
        ("conn-client", "connection-route"),
        ("conn-relay", "connection-route"),
        ("conn-here", "connection-route"),
        ("conn-card", "connection-version"),
        ("conn-relay-card", "connection-card"),
        ("conn-here-card", "connection-card"),
        ("conn-offline", "connection-strip"),
    ] {
        page_budget(name, key, Activity::Thread);
    }
    page_budget("conn-back", "connection-back", Activity::Back);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::connection_ -- --nocapture --test-threads=1"
)]
fn connection_attempts_and_recovery_rest_when_the_countdown_ends() {
    let _alone = budget_alone();
    for (name, key) in [
        ("conn-connecting", "commander-route"),
        ("state-connecting", "contact-connecting"),
        ("state-unavailable", "contact-unavailable"),
        ("client-upgrade", "app-upgrade"),
        ("client-upgrade-installing", "app-upgrade"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    for (name, key) in [
        ("conn-reconnecting", "connection-strip"),
        ("state-disconnected", "connection-strip"),
        ("state-disconnected-draft", "retry-connection"),
        ("state-disconnected-details", "connection-error"),
    ] {
        page_budget(name, key, Activity::Reconnecting);
    }
}

/// The inspector shares the transcript's clock. Opening a decision hides the
/// running thread and should stop that clock even before the run finishes.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::inspector_ -- --nocapture --test-threads=1"
)]
fn inspector_and_autopilot_rest_between_updates() {
    let _alone = budget_alone();
    for (name, key) in [
        ("git-pr-details", "pr-check-2"),
        ("git-pr-unavailable", "pr-recheck"),
        ("git-pr-tab-empty", "pr-create"),
        ("autopilot-off", "ap-switch"),
        ("autopilot-working", "autopilot-activity"),
        ("autopilot-waiting", "ap-branch"),
        ("autopilot-needs-you", "ap-decision"),
        ("autopilot-paused", "ap-pause"),
        ("autopilot-ready", "ap-panel"),
        ("autopilot-settings", "ap-save"),
    ] {
        page_budget(name, key, Activity::Thread);
    }
    page_budget("autopilot-decision", "candidate-review", Activity::Still);
    page_budget("git-pr-create", "git-pr-title", Activity::Thread);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::swarms_ -- --nocapture --test-threads=1"
)]
fn swarms_and_batch_results_rest_between_updates() {
    let _alone = budget_alone();
    for (name, key) in [
        ("swarms", "swarms-list"),
        ("swarms-empty", "swarms-empty"),
        ("swarms-no-repo", "swarms-no-repo"),
        ("swarms-new", "named-swarm-name"),
        ("batch-view", "batch-host-studio"),
        ("batch-view-settled", "batch-report-text"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::swarms_ -- --nocapture --test-threads=1"
)]
fn swarms_batch_sheets_only_tick_with_a_visible_running_thread() {
    let _alone = budget_alone();
    page_budget("batch-repos", "batch-repos", Activity::Still);
    page_budget("batch-start", "batch-start-title", Activity::Thread);
    page_budget("batch-review", "batch-collect", Activity::Thread);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::project_workspace -- --nocapture --test-threads=1"
)]
fn project_workspace_rests_while_the_chat_is_hidden() {
    let _alone = budget_alone();
    for (name, key) in [
        ("hub-overview", "workspace-overview"),
        ("hub-threads", "hub-threads"),
        ("hub-decision", "workspace-choice-1"),
        ("hub-empty", "hub-start-state"),
        ("hub-activity", "hub-activity-chart"),
        ("hub-activity-tools", "workspace-filter"),
        ("hub-paused", "workspace-resume"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    page_budget("hub", "hub-chat", Activity::Thread);
    page_budget("hub-split", "hub-split-grip", Activity::Thread);

    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(ftll_ui::hub::scenes::split);
        rt.frame(0.);
        for _ in 0..120 {
            rt.frame(FRAME);
        }
        let (x, y) = rt.find("hub-split-grip").unwrap();
        let width = ftll_ui::hub::split_width(&rt.state, super::WINDOW.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        let mut frames = Vec::with_capacity(120);
        for step in 1..=120 {
            let start = Instant::now();
            rt.pointer_move(x + step as f32, y);
            rt.frame(FRAME);
            frames.push(start.elapsed());
        }
        rt.pointer_up(x + 120., y);
        rt.frame(FRAME);
        assert_eq!(rt.state.hub.split, Some(width - 120.));
        *run = emit_spread("hub.split.drag", 120, &mut frames).1;

        // The chat keeps running while the full overview covers it.
        rt.click("hub-full-overview");
        rt.frame(FRAME);
        rests(&mut rt, "full overview");
        assert!(rt.state.running() && rt.find("workspace-overview").is_some());
        rt.click("panel-tab-swarm-chat");
        rt.frame(FRAME);
        assert!(rt.find("hub-chat").is_some());
        let tick = rt.state.appearance.pacer.tick();
        for _ in 0..120 {
            rt.frame(FRAME);
        }
        assert_eq!(rt.state.appearance.pacer.tick() - tick, 12);
        finish_thread(&mut rt);
        rests(&mut rt, "finished swarm chat");
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "split drag p99 {runs:?}");
}

/// The Files panel sits beside a streaming transcript. The transcript drives
/// the clock until the agent finishes, then the same file must stay open at rest.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::files_ -- --nocapture --test-threads=1"
)]
fn files_and_previews_rest_when_the_thread_finishes() {
    let _alone = budget_alone();
    for (name, key) in [
        ("state-files-empty", "files-up"),
        ("files-tree", "tree-crates"),
        ("files-search", "files-results"),
        ("files-code", "chunk-0"),
        ("files-edit", "files-editor"),
        ("files-markdown", "files-markdown"),
        ("files-image", "files-image"),
    ] {
        page_budget(name, key, Activity::Thread);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::files_ -- --nocapture --test-threads=1"
)]
fn files_folder_states_wait_for_a_reply_or_a_click() {
    let _alone = budget_alone();
    for (name, key) in [
        ("state-files-loading", "files-loading"),
        ("state-files-error", "files-missing"),
        ("state-files-unavailable", "files-retry"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::files_ -- --nocapture --test-threads=1"
)]
fn files_open_in_rests_over_the_preview() {
    let _alone = budget_alone();
    page_budget("files-open-in", "open-in-files", Activity::Thread);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::files_ -- --nocapture --test-threads=1"
)]
fn files_goto_rests_between_queries() {
    let _alone = budget_alone();
    page_budget("files-goto", "goto", Activity::Thread);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::named_swarm -- --nocapture --test-threads=1"
)]
fn named_swarm_only_ticks_while_the_running_chat_is_visible() {
    let _alone = budget_alone();
    page_budget("named-directory", "named-directory", Activity::Still);
    page_budget("named-create", "named-create-repos", Activity::Still);
    page_budget("named-swarm", "hub-chat", Activity::Thread);
    page_budget("named-swarm-drive", "drive-reader", Activity::Still);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::approvals_ -- --nocapture --test-threads=1"
)]
fn approvals_and_questions_rest_while_waiting_for_an_answer() {
    let _alone = budget_alone();
    for (name, key) in [
        ("approval-command", "approve-per_push"),
        ("approval-offline", "approve-per_push"),
        ("approval-edit", "diff-more-per_wal"),
        ("approval-edit-expanded", "diff-per_wal-1-0-15"),
        ("question", "question-frm_sync-1"),
        ("question-single", "submit-ask_1"),
        ("question-files", "answer-file-frm_sync-902"),
        ("requests-resolved", "outcome-per_push"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::approvals_ -- --nocapture --test-threads=1"
)]
fn approvals_wait_for_permission_or_private_input_without_redrawing() {
    let _alone = budget_alone();
    for (name, key) in [
        ("mode-picker", "runtime-mode-menu"),
        ("trust", "trust-card"),
        ("prompt-review", "prompt-preview"),
        ("secret-manual", "secret-input"),
        ("secret-request", "secret-source-1Password"),
        ("secret-reference", "secret-source-Enter a value"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

/// Measure the whole window. A mixed list changes how many titles and machine
/// labels have to enter on each scroll. A finished conversation stays in view.
fn sidebar(threads: usize) -> Runtime<State> {
    window(|s| {
        super::connected(s);
        let mut shell = super::shell(threads);
        let ftll_client::Update::Stream {
            item: ftll_protocol::StreamItem::Shell(snapshot),
            ..
        } = &mut shell
        else {
            unreachable!()
        };
        for row in snapshot.threads.iter_mut().skip(4).step_by(5) {
            row.machine = Some("build-mac".into());
        }
        s.apply(shell);
        s.select("t1".into());
        s.apply(super::transcript(1, 10));
    })
}

/// The 22 pt drawing stays above the scroll area on every desktop page.
fn pinned_mark(rt: &Runtime<State>) -> [f32; 4] {
    let (rect, opacity) = rt.presented("chief-mark").expect("pinned Construct");
    assert!(opacity > 0.);
    assert_eq!(rect[2..], [22., 22.]);
    rect
}

fn scroll_sidebar(rt: &mut Runtime<State>) -> Vec<Duration> {
    use ftll_design::theme::size;
    let pinned = pinned_mark(rt);
    let mut seen = std::collections::HashSet::new();
    let mut heights = std::collections::BTreeSet::new();
    let mut times = Vec::with_capacity(240);
    for step in 0..240 {
        let start = Instant::now();
        rt.wheel(160., 500., if step < 120 { -240. } else { 240. });
        rt.frame(FRAME);
        times.push(start.elapsed());
        if step % 10 == 0 {
            assert_eq!(pinned_mark(rt), pinned, "Construct scrolled with the rows");
            for e in rt.elements() {
                if (180.0..800.).contains(&e.rect[1])
                    && let Some(k) = e.key.filter(|k| k.starts_with("row-thread-"))
                {
                    seen.insert(k);
                    heights.insert(e.rect[3].round() as u32);
                }
            }
        }
    }
    assert!(seen.len() > 100, "only saw {} threads", seen.len());
    for h in [size::THREAD, size::THREAD_TWO] {
        assert!(
            heights.contains(&(h as u32)),
            "missing {h} pt rows in {heights:?}"
        );
    }
    times
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::sidebar_ -- --nocapture --test-threads=1"
)]
fn sidebar_scrolls_moves_rows_and_rests() {
    let _alone = budget_alone();
    for n in [1_000, 50_000] {
        let mut scroll = [Duration::ZERO; 3];
        let mut events = scroll;
        for i in 0..3 {
            let mut rt = sidebar(n);
            rt.frame(0.);
            assert!(rt.find("rail-search").is_some());
            rests(&mut rt, "Threads");
            scroll[i] = emit_spread("sidebar.scroll", n, &mut scroll_sidebar(&mut rt)).1;
            rests(&mut rt, "Threads after scroll");
            let before = rt.state.sidebar.list.moves();
            events[i] = emit_spread("sidebar.move", n, &mut super::events(&mut rt)).1;
            assert!(rt.state.sidebar.list.moves() > before, "no rows moved");
            rests(&mut rt, "Threads after updates");
        }
        scroll.sort();
        events.sort();
        assert!(
            scroll[1] < Duration::from_millis(2),
            "{n} threads, scroll p99 {scroll:?}"
        );
        assert!(
            events[1] < Duration::from_millis(8),
            "{n} threads, move p99 {events:?}"
        );
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::search_ -- --nocapture --test-threads=1"
)]
fn search_and_command_results_paint_within_a_frame_and_rest() {
    let _alone = budget_alone();
    for (scene, key) in [
        ("search-pull", "pulls-open-github"),
        ("state-searching", "search-pending"),
        ("state-no-matches", "search-recent-0"),
        ("search-message", "find-count"),
        ("palette", "palette-thread-t-approve"),
        ("search-palette", "palette-message-3"),
        ("palette-action", "palette-action-sidebar.toggle"),
        ("palette-no-command", "palette-no-command"),
    ] {
        page_budget(scene, key, Activity::Still);
    }
}

/// A missing title forces local search to reach the last of 50k rows. Each
/// keystroke arrives before the Construct has answered the previous one.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::search_ -- --nocapture --test-threads=1"
)]
fn search_keeps_typing_while_fleet_results_are_pending() {
    use rune::{Key, KeyEvent, Mods};

    struct Delayed;
    impl ftll_client::Outbox for Delayed {
        fn send(&self, _: ftll_protocol::Command) -> ftll_protocol::RequestId {
            ftll_client::new_request_id()
        }
        fn watch(&self, _: ftll_protocol::ThreadId) {}
        fn unwatch(&self, _: ftll_protocol::ThreadId) {}
    }
    let _alone = budget_alone();
    let mut rt = sidebar(50_000);
    rt.update(|s, _| s.outbox = Some(std::sync::Arc::new(Delayed)));
    rt.frame(0.);
    rt.click("rail-search");
    rt.frame(FRAME);
    rests(&mut rt, "Search");
    assert!(rt.find("sidebar-search").is_some());
    rt.key(KeyEvent {
        key: Key::Text("no-hit".into()),
        mods: Mods::default(),
    });
    rt.frame(FRAME);
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut frames = Vec::with_capacity(120);
        for i in 0..120 {
            let (key, query) = match i % 4 {
                0 => (Key::Text("x".into()), "no-hitx"),
                1 => (Key::Text("y".into()), "no-hitxy"),
                2 => (Key::Backspace, "no-hitx"),
                _ => (Key::Backspace, "no-hit"),
            };
            let start = Instant::now();
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            rt.frame(FRAME);
            frames.push(start.elapsed());
            assert_eq!(rt.state.sidebar.search.sent, query);
        }
        assert!(rt.find("search-pending").is_some());
        *run = emit_spread("sidebar.search_miss", 50_000, &mut frames).1;
    }
    rests(&mut rt, "Local search");
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "search p99 {runs:?}");

    // The palette adds activity times to incoming hits. Exercise the case
    // where every answer names threads at the far end of the shell.
    super::command_k(&mut rt);
    let hits: Vec<_> = rt
        .state
        .store
        .shell
        .threads
        .iter()
        .rev()
        .take(ftll_ui::search::PALETTE_LIMIT as usize)
        .map(|t| ftll_protocol::SearchHit {
            thread: t.id.clone(),
            project: t.project.clone(),
            title: t.title.clone(),
            item: Some("answer".into()),
            field: ftll_protocol::SearchField::Message,
            snippet: Some("tourmaline".into()),
            title_marks: Vec::new(),
            marks: vec![[0, 10]],
            machine: t.machine.clone(),
        })
        .collect();
    for run in &mut runs {
        let mut frames = Vec::with_capacity(120);
        for query in ["tourmaline", "tourmalin"].into_iter().cycle().take(120) {
            rt.update(|s, _| s.palette.query = rune::TextEdit::new(query));
            rt.frame(FRAME);
            let update = ftll_client::Update::Replied {
                request: rt.state.search_ui.palette_pending.clone().unwrap(),
                reply: ftll_protocol::Reply::SearchResults {
                    query: query.into(),
                    hits: hits.clone(),
                },
            };
            let start = Instant::now();
            rt.update(move |s, _| s.apply(update));
            rt.frame(FRAME);
            frames.push(start.elapsed());
            assert!(rt.find("palette-message-3").is_some());
        }
        *run = emit_spread("palette.fleet_reply", 50_000, &mut frames).1;
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "fleet reply p99 {runs:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::changes_ -- --nocapture --test-threads=1"
)]
fn changes_rest_when_the_chat_is_covered_or_finished() {
    let _alone = budget_alone();
    page_budget("git-repositories", "worktree-current-1", Activity::Still);
    for (name, key) in [
        ("git-diff-turn", "diff-turn"),
        ("git-diff-split", "diff-mode-Split"),
        ("git-diff-uncommitted", "diff-review"),
        ("git-diff-branch", "diff-content"),
        ("git-diff-commits", "commit-1f2e3d7"),
        ("git-diff-commit", "diff-commits-back"),
        ("git-diff-find", "diff-find"),
        ("git-diff-empty", "diff-view-branch"),
        ("git-diff-large", "diff-more"),
    ] {
        page_budget(name, key, Activity::Thread);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::changes_ -- --nocapture --test-threads=1"
)]
fn changes_scroll_a_large_split_and_find_the_last_file_beyond_the_preview() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    let mut searches = [Duration::ZERO; 3];
    for (run, search) in runs.iter_mut().zip(&mut searches) {
        let mut rt = window(ftll_ui::git::scenes::diff_large);
        rt.frame(0.);
        finish_thread(&mut rt);
        rt.click("diff-mode-Split");
        rests(&mut rt, "split preview");
        assert!(rt.state.git.split());
        assert!(rt.state.git.diff.files().len() < 40);
        let (x, y) = rt.find("diff-content").unwrap();
        let mut frames = Vec::with_capacity(120);
        for _ in 0..120 {
            let start = Instant::now();
            rt.wheel(x, y, -240.);
            rt.frame(FRAME);
            frames.push(start.elapsed());
        }
        *run = emit_spread("changes.split.scroll", 20_000, &mut frames).1;
        assert!(rt.state.git.diff.visible_file() > 0, "the diff did not scroll");
        let start = Instant::now();
        rt.update(|s, _| s.open_diff_find());
        rt.frame(FRAME);
        emit("changes.expand", 40, start.elapsed());
        assert_eq!(rt.state.git.diff.files().len(), 40);
        let start = Instant::now();
        rt.update(|s, tx| {
            s.git.find.as_mut().unwrap().query = rune::TextEdit::new("context_line(499)");
            s.diff_find_step(false, tx);
        });
        rt.frame(FRAME);
        *search = start.elapsed();
        emit("changes.find", 40, *search);
        assert_eq!(rt.state.git.find.as_ref().unwrap().hits.len(), 40);
        assert_eq!(rt.state.git.find.as_ref().unwrap().hits.last().unwrap().0, 39);
        let (x, y) = rt
            .find("df0.c500")
            .expect("first match mounted in the Find frame");
        assert!(
            rt.contains("git-diff", x, y),
            "first match outside the diff at {x}, {y}"
        );
        rests(&mut rt, "expanded split");
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "split scroll p99 {runs:?}");
    searches.sort();
    assert!(
        searches[1] < Duration::from_micros(8_333),
        "split find {searches:?}"
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::settings_editors -- --nocapture --test-threads=1"
)]
fn settings_editors_rest_until_the_next_change() {
    let _alone = budget_alone();
    for (name, key) in [
        ("settings-usage", "usage-prices"),
        ("settings-prices", "price-editor"),
        ("settings-tools", "tool-add"),
        ("settings-tools-add", "tool-form-name"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}
