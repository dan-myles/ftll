//! The Swarms screen, driven as a person would: the rail opens it, New swarm asks which repo and
//! creates the swarm there, Start a batch opens the batch sheet, a swarm's row opens its page, and
//! with no repo yet the next step is adding one.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::captain::Command as CaptainCommand;
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Runtime};

use super::scenes;
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 1000.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_rail_opens_every_swarm_and_new_swarm_asks_which_repo() {
    let (mut rt, sent) = runtime(scenes::list);
    // Away and back by the rail.
    press(&mut rt, "rail-swarms");
    assert!(!rt.state.swarms.open, "the rail closes the screen it opened");
    press(&mut rt, "rail-swarms");
    assert!(rt.state.swarms.open);
    assert!(rt.find("swarms-list").is_some(), "every swarm is listed");
    assert!(rt.find("swarms-row-p-ftll").is_some(), "the repo's own swarm");
    assert!(
        rt.find("swarms-row-named-parity-19b").is_some(),
        "and the named one"
    );
    let batch = rt.state.store.hubs.batches[0].id.clone();
    assert!(
        rt.find(&format!("batch-card-{batch}")).is_some(),
        "its running batch shows under it"
    );

    press(&mut rt, "swarms-filter-Paused");
    assert!(rt.find("swarms-row-named-triage").is_some());
    assert!(rt.find("swarms-row-p-ftll").is_none());
    press(&mut rt, "swarms-filter-Finished");
    assert!(rt.find("swarms-row-named-snaps").is_some());
    assert!(rt.find("swarms-row-named-triage").is_none());
    press(&mut rt, "swarms-filter-Active");
    assert!(rt.find("swarms-row-p-ftll").is_some());
    assert!(rt.find("swarms-row-named-parity-19b").is_some());
    assert!(rt.find("swarms-row-named-snaps").is_none());

    // New swarm: the sheet asks for the repo, and creates the swarm in the one picked.
    press(&mut rt, "swarms-new");
    assert!(rt.find("named-swarm-repo").is_some(), "the sheet asks which repo");
    let website = rt
        .state
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.name == "website")
        .map(|p| p.id.clone())
        .expect("a website repo");
    press(&mut rt, "named-swarm-repo");
    press(&mut rt, "named-swarm-repo-p-ftll");
    press(&mut rt, "named-swarm-lead");
    press(&mut rt, "named-swarm-model-openai/codex");
    press(&mut rt, "named-swarm-placement");
    assert!(rt.find("named-swarm-hosts").is_some());
    let create = rt.state.hub.captains.create.as_ref().unwrap();
    assert_eq!(create.model.text, "openai/codex");
    press(&mut rt, "named-swarm-placement");
    press(&mut rt, "named-swarm-repo");
    press(&mut rt, &format!("named-swarm-repo-{website}"));
    assert!(
        rt.state
            .hub
            .captains
            .create
            .as_ref()
            .unwrap()
            .model
            .text
            .is_empty()
    );
    rt.update(|s: &mut State, _| {
        let create = s.hub.captains.create.as_mut().expect("the sheet");
        create.name = rune::TextEdit::new("Docs");
        create.goal = rune::TextEdit::new("Keep the docs current");
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "named-swarm-create");
    let made = sent
        .0
        .lock()
        .unwrap()
        .iter()
        .find_map(|c| match c {
            Command::Captain(CaptainCommand::Create { project, name, .. }) => {
                Some((project.clone(), name.clone()))
            }
            _ => None,
        })
        .expect("a swarm is created");
    assert_eq!(made.1, "Docs");
    assert_eq!(made.0, website, "in the repo picked");

    // Start a batch: the batch sheet, which picks its swarm.
    rt.update(|s: &mut State, _| s.hub.captains.create = None);
    rt.frame(1.0 / 60.0);
    press(&mut rt, "swarms-new");
    press(&mut rt, "named-swarm-close");
    assert!(rt.state.hub.captains.create.is_none());
    press(&mut rt, "swarms-start-batch");
    assert!(rt.state.hub.batches.start.is_some(), "the batch sheet opens");
    rt.update(|s: &mut State, _| s.close_start_batch());
    rt.frame(1.0 / 60.0);

    // A swarm's row opens its page, which takes the column.
    press(&mut rt, "swarms-row-p-ftll");
    assert!(!rt.state.swarms.open);
    assert_eq!(rt.state.hub.open.as_ref().map(|p| p.as_str()), Some("p-ftll"));
}

#[test]
fn with_no_repo_the_next_step_is_adding_one() {
    let (mut rt, sent) = runtime(scenes::no_repo);
    assert!(
        rt.find("swarms-empty").is_some(),
        "says what a swarm and a batch are"
    );
    assert!(
        rt.find("swarms-new").is_none(),
        "no swarm can be made without a repo"
    );
    press(&mut rt, "swarms-add-repo");
    assert!(rt.find("clone-url").is_some(), "the repo address field opens");
    assert!(sent.0.lock().unwrap().contains(&Command::Placement(
        ftll_protocol::placement::Command::GitHubRepos
    )));
}
