//! Batches driven as a person would: a swarm's overview (or ⌘K) opens the start sheet, typing
//! makes the launch, the batch's view opens once the stream has it; the card opens the view,
//! whose Cancel cancels, whose report is read once it settles, and whose items open their threads.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::swarm::{self as wire, BatchId, Owner};
use ftll_protocol::{Command, Delivery, Reply, RequestId, StreamItem, ThreadId};
use rune::{Env, Runtime};

use super::scenes::{self, BATCH};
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
        (1180.0, 760.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn sent(recorder: &Recorder) -> Vec<Command> {
    recorder.0.lock().unwrap().clone()
}

fn reply(rt: &mut Runtime<State>, request: usize, reply: Reply) {
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: RequestId(format!("r{request}")),
            reply,
        })
    });
    rt.frame(1.0 / 60.0);
}

fn type_into(rt: &mut Runtime<State>, key: &str, text: &str) {
    rt.click(key);
    rt.paste(text);
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_batch_starts_from_its_swarms_overview_and_its_view_opens_once_the_stream_has_it() {
    let (mut rt, recorder) = runtime(crate::captains::scenes::page);
    press(&mut rt, "swarm-batch-start");
    assert!(rt.state.hub.batches.start.is_some(), "the sheet opens");
    // Nothing typed: the sheet says why, and nothing is sent.
    press(&mut rt, "batch-start-go");
    assert!(rt.find("batch-start-error").is_some());
    assert!(sent(&recorder).is_empty());
    press(&mut rt, "batch-advanced-toggle");
    type_into(&mut rt, "batch-start-title", "Bump deps");
    type_into(&mut rt, "batch-start-items", "api: minor only, web, cli");
    press(&mut rt, "batch-advanced-toggle");
    type_into(&mut rt, "batch-start-brief", "Bump {key}'s dependencies: {input}");
    press(&mut rt, "batch-collect");
    press(&mut rt, "batch-collect-Review");
    press(&mut rt, "batch-start-go");
    let Some(Command::Swarm(wire::Command::Launch(launch))) = sent(&recorder).last().cloned() else {
        panic!("a launch");
    };
    assert_eq!(
        launch.owner,
        Owner::Named {
            captain: crate::captains::scenes::ID.into()
        },
        "it belongs to the swarm whose page it came from"
    );
    assert_eq!(launch.items.len(), 3);
    assert!(
        launch.worktree
            && launch
                .items
                .iter()
                .all(|item| item.project.as_ref() == Some(&launch.project))
    );
    assert_eq!(launch.collect, wire::Collect::Review);
    assert_eq!(launch.items[0].input.as_deref(), Some("minor only"));
    assert_eq!((launch.max_parallel, launch.retry.attempts), (4, 2));
    assert_eq!(
        launch.planned().unwrap()[0].brief,
        "Bump api's dependencies: minor only"
    );
    let request = sent(&recorder).len();
    reply(&mut rt, request, Reply::Accepted);
    assert!(rt.state.hub.batches.start.is_none(), "the sheet closes");
    // The stream brings it, and its view opens on the swarm's page.
    let mut batch = scenes::batch_at(launch.owner.clone(), 0.5);
    batch.id = launch.batch.clone();
    let mut hubs = rt.state.store.hubs.clone();
    hubs.batches = vec![batch];
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(hubs)),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hub.batches.open, Some(launch.batch.clone()));
    assert!(rt.find("batch-view").is_some());
    // A tab leaves it for the chat.
    press(&mut rt, "panel-tab-named-chat");
    assert!(rt.find("batch-view").is_none());

    // ⌘K's action opens the same sheet, on the open swarm.
    let index = crate::keys::find(crate::hub::keys::BATCH).expect("in the registry");
    rt.update(move |s: &mut State, tx| {
        s.run_action(index, tx);
    });
    rt.frame(1.0 / 60.0);
    let start = rt.state.hub.batches.start.as_ref().expect("the sheet opens");
    assert_eq!(start.owner.as_ref().map(|(_, o)| o.clone()), Some(launch.owner));
}

#[test]
fn a_batch_uses_only_confirmed_repositories_and_one_worktree_per_item() {
    let (mut rt, recorder) = runtime(crate::captains::scenes::page);
    let other = rt
        .state
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.name == "website")
        .unwrap()
        .id
        .clone();
    let key = format!("batch-repo-{other}");
    press(&mut rt, "swarm-repositories");
    press(&mut rt, &format!("swarm-attach-{other}"));
    press(&mut rt, "swarm-attach-save");
    let sent_commands = sent(&recorder);
    assert!(
        matches!(sent_commands.last(), Some(Command::Captain(ftll_protocol::captain::Command::Repositories {
        projects, expected_revision: 0, ..
    })) if projects == std::slice::from_ref(&other))
    );
    reply(&mut rt, sent_commands.len(), Reply::Accepted);
    press(&mut rt, "swarm-batch-start");
    press(&mut rt, "batch-repos");
    assert!(rt.find(&key).is_none(), "the hub has not confirmed access");
    let mut hubs = rt.state.store.hubs.clone();
    hubs.captains[0].repositories.push(other.clone());
    hubs.captains[0].repository_revision = 1;
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(hubs)),
        })
    });
    rt.frame(1. / 60.);
    press(&mut rt, &key);
    press(&mut rt, "batch-repos");
    assert!(rt.find("batch-start-title").is_none());
    type_into(
        &mut rt,
        "batch-start-brief",
        "Update the toolchain and run the tests.",
    );
    press(&mut rt, "batch-start-parallel");
    press(&mut rt, "batch-start-parallel-2");
    press(&mut rt, "batch-routing");
    press(&mut rt, "batch-route-auto");
    press(&mut rt, "batch-start-go");
    let Some(Command::Swarm(wire::Command::Launch(launch))) = sent(&recorder).last().cloned() else {
        panic!("no batch");
    };
    assert_eq!(launch.title, "Update the toolchain and run the tests.");
    let tasks = launch.planned().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].project, launch.project);
    assert_eq!(tasks[1].project, other);
    assert!(launch.worktree);
    assert_eq!(launch.max_parallel, 2);
}

#[test]
fn a_batchs_card_opens_its_view_which_cancels_reads_its_report_and_opens_an_items_thread() {
    // Running: the card opens the view; Cancel asks once, then cancels.
    let (mut rt, recorder) = runtime(scenes::motion);
    press(&mut rt, &format!("batch-card-{BATCH}"));
    assert!(rt.find("batch-view").is_some());
    press(&mut rt, "batch-cancel");
    assert!(sent(&recorder).is_empty(), "the first press asks");
    press(&mut rt, "batch-cancel");
    assert_eq!(
        sent(&recorder).last(),
        Some(&Command::Swarm(wire::Command::Cancel {
            batch: BatchId(BATCH.into())
        }))
    );

    let (mut rt, _) = runtime(scenes::view);
    assert!(rt.find("batch-host-studio").is_some());
    assert!(rt.find("batch-host-this-mac").is_some());
    press(&mut rt, "batch-show-all");
    assert!(rt.find("batch-item-ftll-protocol").is_some());
    press(&mut rt, "batch-show-all");
    press(&mut rt, "swarm-batch-start");
    assert!(rt.state.hub.batches.start.is_some());
    press(&mut rt, "batch-start-close");
    let waiting = rt.state.store.hubs.batches[0]
        .items
        .iter()
        .find(|item| item.state == wire::ItemState::Waiting)
        .unwrap()
        .thread
        .clone();
    press(&mut rt, "batch-review");
    assert_eq!(rt.state.selected, waiting);

    // Settled: its report is read once, and shows.
    let (mut rt, recorder) = runtime(scenes::settled);
    press(&mut rt, &format!("batch-card-{BATCH}"));
    let asked: Vec<_> = sent(&recorder)
        .into_iter()
        .filter(|c| matches!(c, Command::Swarm(wire::Command::Report { .. })))
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(rt.find("batch-report-text").is_none());
    let request = sent(&recorder).len();
    reply(
        &mut rt,
        request,
        Reply::Swarm(wire::Reply::Report {
            batch: BATCH.into(),
            text: "# Move crates\n\n## ftll-ui · done\n\nMoved.".into(),
        }),
    );
    assert!(rt.find("batch-report-text").is_some());
    // An item opens its thread.
    press(&mut rt, "batch-show-all");
    press(&mut rt, "batch-item-ftll-protocol");
    assert_eq!(rt.state.selected, Some("t-ftll-protocol".into()));
}
