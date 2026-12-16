//! Stand-in scenes for the Swarms screen (B1).

use crate::scenes::SCENE_EPOCH;
use ftll_client::{Topic, Update};
use ftll_protocol::StreamItem;
use ftll_protocol::hub::{Alert, AlertKind, HubState, Hubs};
use ftll_protocol::swarm::Owner;

use crate::app::State;

/// Running, waiting for a decision, paused, and finished.
pub fn list(s: &mut State) {
    crate::captains::scenes::sidebar(s);
    for project in &mut s.store.shell.projects {
        let machine = match project.name.as_str() {
            "ftll" => "this-mac",
            "website" => "studio",
            _ => continue,
        };
        project.checkouts.push(ftll_protocol::Checkout {
            machine: machine.into(),
            path: format!("/Users/you/{}", project.name),
        });
    }
    let mut hubs: Hubs = s.store.hubs.clone();
    let repo = &mut hubs.hubs[0];
    repo.board.waiting = 0;
    repo.settings.goal = Some("Move 14 repos to the latest stable Rust release".into());
    for worker in &mut repo.workers {
        worker.status = ftll_protocol::ThreadStatus::Running;
    }
    let checks = &mut hubs.captains[0];
    checks.name = "Release checks".into();
    checks.settings.goal = Some("Verify desktop builds on every supported platform".into());
    let mut triage = crate::captains::scenes::captain();
    triage.id = "triage".into();
    triage.name = "Triage tool failures".into();
    triage.settings.goal = Some("Group repeated reports and suggest fixes".into());
    triage.state = HubState::Waiting;
    triage.thread = None;
    triage.crew.clear();
    triage.wakes.clear();
    triage.sessions.clear();
    triage.session_started_at = triage.created_at;
    triage.alert = Some(Alert {
        kind: AlertKind::Failures,
        message: "Three wakes failed in a row.".into(),
        at: triage.created_at,
        until: None,
    });
    let mut snaps = triage.clone();
    snaps.id = "snaps".into();
    snaps.name = "Rune snapshots".into();
    snaps.settings.goal = Some("Refresh the desktop snapshots after the font change".into());
    snaps.alert = None;
    snaps.state = HubState::Idle;
    snaps.created_at = SCENE_EPOCH - 2 * 86_400_000;
    snaps.session_started_at = snaps.created_at;
    let mut done = crate::captains::swarm::scenes::batch_at(
        Owner::Named {
            captain: snaps.id.clone(),
        },
        4.5,
    );
    done.id = "refresh-snaps".into();
    done.title = "Refresh the desktop snapshots".into();
    done.created_at = snaps.created_at;
    done.ended_at = Some(SCENE_EPOCH - 86_400_000);
    hubs.captains.extend([triage, snaps]);
    hubs.batches = vec![
        crate::captains::swarm::scenes::batch_at(Owner::Project, 1.7),
        done,
    ];
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    });
    s.composer.models.insert(
        "p-ftll".into(),
        crate::composer::Models {
            models: vec![ftll_protocol::composer::ModelInfo {
                id: "openai/codex".into(),
                name: "Codex".into(),
                provider: "openai".into(),
                provider_name: "OpenAI".into(),
                variants: vec![],
                context: None,
                images: true,
            }],
            default: None,
        },
    );
    s.open_swarms();
}

/// A named swarm joins the list, a batch starts and finishes, then the user opens New swarm.
pub fn progress(s: &mut State) {
    use crate::motion::{Feed, Step};
    crate::captains::scenes::sidebar(s);
    let update = |hubs| Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    };
    let mut hubs = s.store.hubs.clone();
    let mut initial = hubs.clone();
    initial.captains.clear();
    s.apply(update(initial));
    s.open_swarms();
    let mut steps = vec![(0.3, Step::update(update(hubs.clone())))];
    for (at, progress) in [(0.95, 0.5), (1.6, 1.7), (2.15, 2.9), (2.7, 4.5)] {
        hubs.batches = vec![crate::captains::swarm::scenes::batch_at(Owner::Project, progress)];
        steps.push((at, Step::update(update(hubs.clone()))));
    }
    steps.push((3.3, Step::Act(State::new_swarm_anywhere)));
    steps.push((4.0, Step::Act(State::close_create)));
    s.motion.play(Feed::new(steps));
}

/// Repos but no swarm yet: what a swarm and a batch are, and New swarm.
pub fn empty(s: &mut State) {
    crate::scenes::projects(s);
    s.open_swarms();
}

/// No repo at all (a new client Mac): adding one is the next step.
pub fn no_repo(s: &mut State) {
    crate::scenes::projects(s);
    s.store.shell.projects.clear();
    s.store.shell.threads.clear();
    s.open_swarms();
}

/// New swarm from the screen: the sheet asks which repo.
pub fn new_swarm(s: &mut State) {
    list(s);
    s.new_swarm_anywhere();
    s.create_project("p-ftll".into());
    if let Some(sheet) = &mut s.hub.captains.create {
        sheet.name = rune::TextEdit::new("Rust upgrades");
        sheet.goal = rune::TextEdit::new(
            "Update to the latest stable Rust release. Open one pull request per repo and report any failed checks.",
        );
        sheet.model = rune::TextEdit::new("openai/codex");
    }
}

/// Filter the same directory, then expand and fold machine placement in New swarm.
pub fn filters(s: &mut State) {
    use super::Filter;
    use crate::motion::{Feed, Step};
    list(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.swarms.filter = Filter::Active)),
        (1.1, Step::Act(|s| s.swarms.filter = Filter::Paused)),
        (1.8, Step::Act(|s| s.swarms.filter = Filter::Finished)),
        (2.5, Step::Act(|s| s.swarms.filter = Filter::All)),
        (3.2, Step::Act(State::new_swarm_anywhere)),
        (3.9, Step::Act(State::toggle_swarm_placement)),
        (4.6, Step::Act(State::toggle_swarm_placement)),
        (5.3, Step::Act(State::close_create)),
    ]));
}
