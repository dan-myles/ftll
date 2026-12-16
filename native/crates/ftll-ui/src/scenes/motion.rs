//! Motion scenes (A1): a screen, then a scripted feed of what a commander would send, so a
//! strip or a test sees each beat move (`cargo desktop -- --scene motion-sidebar --strip ...`).
//! Every feed ends, and the window rests after its last beat. The dream (H8) and the batch (H10)
//! play real runs, in `hub::dreams::scenes` and `captains::swarm::scenes`.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    Event, ItemStatus, Placement, RunOutcome, Shelf, StreamItem, ThreadStatus, TurnItemBody,
};

pub mod machines;

use crate::app::State;
use crate::motion::{Feed, Step, event};

fn status(seq: u64, thread: &str, status: ThreadStatus) -> Step {
    Step::update(event(
        Topic::Shell,
        seq,
        Event::ThreadStatusChanged {
            activity: None,
            thread: thread.into(),
            status,
        },
    ))
}

/// The sidebar's beats: a thread starts waiting on you, a new one arrives, an answered one runs
/// again, one is settled away, and the list is reordered. Each at its own time, then rest.
pub fn sidebar(s: &mut State) {
    super::sidebar::statuses(s);
    let arriving = s
        .store
        .shell
        .threads
        .iter()
        .find(|t| t.id.as_str() == "t-idle")
        .map(|t| ftll_protocol::Thread {
            id: "t-new".into(),
            title: "Profile the first frame".into(),
            status: ThreadStatus::Running,
            updated_at: t.updated_at + 60 * 60_000,
            ..t.clone()
        });
    let mut steps = vec![
        (0.3, status(41, "t-idle", ThreadStatus::NeedsApproval)),
        (1.6, status(43, "t-approve", ThreadStatus::Running)),
        (
            2.2,
            Step::update(event(
                Topic::Shell,
                44,
                Event::ThreadPlaced {
                    thread: "t-stop".into(),
                    place: Placement {
                        shelf: Shelf::Settled,
                        ..Placement::default()
                    },
                },
            )),
        ),
        (2.8, status(45, "t-run", ThreadStatus::Idle)),
        // The same two-line row can change its question without changing height.
        (4.0, status(47, "t-idle", ThreadStatus::NeedsInput)),
        (4.65, status(48, "t-idle", ThreadStatus::Failed)),
    ];
    if let Some(thread) = arriving {
        // The new thread named by its agent, as it works: its new title rises in place.
        steps.push((
            3.4,
            Step::update(Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(ftll_protocol::EventRecord {
                    seq: ftll_protocol::Seq(46),
                    at: thread.updated_at,
                    event: Event::ThreadTitled {
                        thread: "t-new".into(),
                        title: "Profile the window's first frame".into(),
                    },
                }),
            }),
        ));
        steps.push((
            1.0,
            Step::update(event(Topic::Shell, 42, Event::ThreadCreated { thread })),
        ));
    }
    s.motion.play(Feed::new(steps));
}

/// The pinned Construct changes state on a machine with no swarms. Fold
/// the sidebar, close two background tabs in quick succession and reopen it.
pub fn frame(s: &mut State) {
    use ftll_protocol::chief::{Presence, State as Phase};
    super::hill::hill(s);
    // Hill draws sample swarms outside the store. Start with the same
    // empty list the first real Hub update will derive from the store.
    s.orchestrators.clear();
    let presence = |state| Presence {
        state,
        thread: None,
        project: None,
        machine: Some("this-mac".into()),
        drive_revision: 0,
        audit_revision: 0,
    };
    s.store.hubs.chief = Some(presence(Phase::Idle));
    let phase = |state| {
        let mut hubs = s.store.hubs.clone();
        hubs.chief = Some(presence(state));
        Step::update(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(hubs)),
        })
    };
    s.motion.play(Feed::new(vec![
        (0.35, phase(Phase::Working)),
        (1.05, phase(Phase::Idle)),
        (1.75, Step::Act(State::toggle_sidebar)),
        (2.55, Step::Act(|s| s.close_tab(&"t-stage".into()))),
        (2.65, Step::Act(|s| s.close_tab(&"t-marks".into()))),
        (3.45, Step::Act(State::toggle_sidebar)),
    ]));
}

/// A turn's beats: the reply finishes, a command runs and lands, the answer arrives, and the run
/// ends, folding its work behind "Worked for".
pub fn thread(s: &mut State) {
    super::streaming(s);
    // The run started 1m 34s before it ends, so the fold says how long it worked.
    let started = super::SCENE_EPOCH - 94_000;
    if let Some(view) = s.store.threads.get_mut(&"t-stream".into()) {
        for run in &mut view.runs {
            run.started_at = started;
        }
    }
    let topic = || Topic::Thread("t-stream".into());
    let upsert = |seq, item| Step::update(event(topic(), seq, Event::ItemUpserted { item }));
    let reply = |id: &str, n, status, text: &str, streaming| {
        super::item(
            id,
            n,
            status,
            TurnItemBody::AssistantMessage {
                text: text.into(),
                streaming,
            },
        )
    };
    let command = |status, output: Option<&str>| {
        super::item(
            "i5",
            4,
            status,
            TurnItemBody::CommandExecution {
                command: "cargo test -p ftll-opencode coalesce".into(),
                output: output.map(Into::into),
                exit_code: output.map(|_| 0),
            },
        )
    };
    s.motion.play(Feed::new(vec![
        (
            0.3,
            upsert(
                10,
                reply(
                    "i4",
                    3,
                    ItemStatus::Completed,
                    "Deltas are joined in **`ftll-opencode`** before they reach the daemon:\n\n\
                     1. `Coalescer::push` appends a delta to the one it holds when both are for the same item.\n\
                     2. Anything else releases the held delta first, so order is kept.\n\
                     3. The pump flushes every `33 ms`, about two frames at 60 Hz, so a burst lands as one.",
                    false,
                ),
            ),
        ),
        (0.7, upsert(11, command(ItemStatus::Running, None))),
        (
            1.4,
            upsert(12, command(ItemStatus::Completed, Some("test coalesce::joins ... ok"))),
        ),
        (
            1.8,
            upsert(
                13,
                reply(
                    "i6",
                    5,
                    ItemStatus::Completed,
                    "The coalescer's test passes: a burst of 40 deltas reaches the daemon as 3.",
                    false,
                ),
            ),
        ),
        (
            2.4,
            Step::update(event(
                topic(),
                14,
                Event::RunFinished {
                    thread: "t-stream".into(),
                    run: "r1".into(),
                    outcome: RunOutcome::Completed,
                },
            )),
        ),
        (2.7, status(15, "t-stream", ThreadStatus::Idle)),
        // A title supplied after the turn replaces the open thread's heading.
        (
            3.2,
            Step::update(event(
                topic(),
                16,
                Event::ThreadRenamed {
                    thread: "t-stream".into(),
                    title: "Coalesce streamed replies".into(),
                },
            )),
        ),
    ]));
}

/// An approval answered: the card in the dock leaves, the request settles into its one line in
/// the transcript, and the thread runs again.
pub fn approval(s: &mut State) {
    use crate::approvals::scenes as a;
    a::approval_command(s);
    let thread = || Topic::Thread(a::THREAD.into());
    let answered = ftll_protocol::TurnItem {
        id: "a1".into(),
        thread: a::THREAD.into(),
        run: Some("r1".into()),
        ordinal: 2,
        status: ItemStatus::Completed,
        body: a::command_body(Some(ftll_protocol::ApprovalDecision::Once)),
        parent: None,
        started_at: None,
        ended_at: None,
    };
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::update(event(thread(), 20, Event::ItemUpserted { item: answered })),
        ),
        (0.4, status(21, a::THREAD, ThreadStatus::Running)),
        (
            0.4,
            Step::update(event(
                thread(),
                21,
                Event::ThreadStatusChanged {
                    activity: None,
                    thread: a::THREAD.into(),
                    status: ThreadStatus::Running,
                },
            )),
        ),
    ]));
}

fn queue_update(q: ftll_protocol::queue::Queue) -> Step {
    Step::update(Update::Stream {
        topic: Topic::Queue,
        item: StreamItem::Queue(Box::new(q)),
    })
}

// Home receives the shell event. The cached view for the thread we
// subsequently open also needs the end of its run.
fn finished() -> Step {
    Step::update(event(
        Topic::Thread("t-hill".into()),
        43,
        Event::ThreadStatusChanged {
            thread: "t-hill".into(),
            status: ThreadStatus::Idle,
            activity: None,
        },
    ))
}

/// Requests leave independently. The activity changes before its thread
/// moves to Recent, and a new request makes room at the top.
pub fn home(s: &mut State) {
    super::hill::home_review(s);
    // Hill adds example swarms outside the store. Start with the set
    // the first shell event will derive from the fixture.
    s.orchestrators.clear();
    let mut one = s.store.queue.clone().unwrap();
    one.entries.truncate(1);
    one.total = 1;
    let empty = ftll_protocol::queue::Queue::default();
    let back = ftll_protocol::queue::Queue {
        entries: vec![crate::queue::scenes::dream_question()],
        total: 1,
        ..Default::default()
    };
    s.motion.play(Feed::new(vec![
        (0.4, queue_update(one)),
        (1.1, queue_update(empty)),
        (
            1.8,
            Step::update(event(
                Topic::Shell,
                42,
                Event::ThreadStatusChanged {
                    thread: "t-hill".into(),
                    status: ThreadStatus::Running,
                    activity: Some("Writing layout.rs".into()),
                },
            )),
        ),
        (2.5, status(43, "t-hill", ThreadStatus::Idle)),
        (2.5, finished()),
        (3.2, queue_update(back)),
        (3.9, Step::Act(|s| s.open_thread("t-hill".into()))),
    ]));
}

/// The draft hides project shortcuts from the first keystroke.
pub fn recent(s: &mut State) {
    super::hill::new_thread(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.composer.set_draft("Check the layout"))),
        (1.1, Step::Act(|s| s.composer.set_draft(""))),
        (1.7, finished()),
        (1.8, Step::Act(|s| s.open_thread("t-hill".into()))),
    ]));
}

/// The Inbox's beats: a decision arrives, then the open one is answered and leaves, and the
/// rail's count rolls with each.
pub fn inbox(s: &mut State) {
    crate::queue::scenes::inbox(s);
    let Some(queue) = s.store.queue.clone() else {
        return;
    };
    let mut arrived = queue.clone();
    // Reusing an approval here also reuses its item. The sidebar then asks
    // a question while the card and its brackets never change.
    arrived.entries.insert(0, crate::queue::scenes::dream_question());
    arrived.total += 1;
    let mut answered = arrived.clone();
    if let Some(open) = s.queue.open.clone() {
        answered.entries.retain(|e| e.key != open);
        answered.total = answered.total.saturating_sub(1);
    }
    s.motion.play(Feed::new(vec![
        (0.3, queue_update(arrived)),
        (1.4, queue_update(answered)),
    ]));
}

/// The agent check finishes, then Continue moves to the next step.
pub fn onboarding(s: &mut State) {
    crate::onboarding::scenes::agent_checking(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::update(crate::onboarding::scenes::agent_checked())),
        (1.1, Step::Act(|s| s.onboarding_continue())),
    ]));
}

/// A named swarm made (H7): Create closes the sheet, and the commander's next swarms bring its row
/// into the sidebar.
pub fn named_swarm(s: &mut State) {
    crate::captains::scenes::create(s);
    let mut hubs = s.store.hubs.clone();
    let mut triage = crate::captains::scenes::captain();
    triage.id = "c-triage".into();
    triage.name = "Triage".into();
    triage.state = ftll_protocol::hub::HubState::Starting;
    triage.wakes = Vec::new();
    hubs.captains.push(triage);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(|s| s.close_create())),
        (
            0.35,
            Step::update(Update::Stream {
                topic: Topic::Hub,
                item: StreamItem::Hub(Box::new(hubs)),
            }),
        ),
    ]));
}

/// Switch between Chat, Board and Drive. The stand-in connection accepts each tab's reads.
pub fn swarm(s: &mut State) {
    crate::captains::scenes::page(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(|s| s.captain_tab(crate::captains::Tab::Board))),
        (1.0, Step::Act(|s| s.captain_tab(crate::captains::Tab::Drive))),
        (1.7, Step::Act(|s| s.captain_tab(crate::captains::Tab::Chat))),
        (2.4, Step::Act(|s| s.captain_tab(crate::captains::Tab::Drive))),
        (3.1, Step::Act(|s| s.captain_tab(crate::captains::Tab::Chat))),
    ]));
}

/// Adding a machine over SSH (P2): the copy lands, the link starts and lands, the machine comes
/// online, and the sheet says it joined. Each step the commander reports through the fleet.
pub fn ssh(s: &mut State) {
    use ftll_protocol::machine::{SshLine, SshStep, StepState};
    crate::machines::scenes::ssh_progress(s);
    let Some(base) = s.store.fleet.clone() else {
        return;
    };
    let line = |step, state, text: &str| SshLine {
        step,
        state,
        text: text.into(),
        transfer: None,
    };
    let reached = line(
        SshStep::Reach,
        StepState::Done,
        "Reached forge.lan, which runs Linux x86_64",
    );
    let copied = line(
        SshStep::Copy,
        StepState::Done,
        "Copied ftll 0.1.0 for Linux x86_64 to forge (41 MB)",
    );
    let at = |steps: Vec<SshLine>, done: bool| {
        let mut fleet = base.clone();
        if let Some(job) = fleet.ssh.first_mut() {
            job.steps = steps;
            job.done = done;
        }
        Step::update(Update::Stream {
            topic: Topic::Fleet,
            item: StreamItem::Fleet(Box::new(fleet)),
        })
    };
    s.motion.play(Feed::new(vec![
        (
            0.3,
            at(
                vec![
                    reached.clone(),
                    copied.clone(),
                    line(
                        SshStep::Link,
                        StepState::Running,
                        "Starting ftll satellite on forge over SSH",
                    ),
                ],
                false,
            ),
        ),
        (
            0.8,
            at(
                vec![
                    reached.clone(),
                    copied.clone(),
                    line(
                        SshStep::Link,
                        StepState::Done,
                        "Started ftll satellite on forge over SSH",
                    ),
                    line(SshStep::Online, StepState::Running, "Waiting for forge to join"),
                ],
                false,
            ),
        ),
        (
            1.3,
            at(
                vec![
                    reached,
                    copied,
                    line(
                        SshStep::Link,
                        StepState::Done,
                        "Started ftll satellite on forge over SSH",
                    ),
                    line(SshStep::Online, StepState::Done, "forge joined the fleet"),
                ],
                true,
            ),
        ),
    ]));
}

/// A batch's view open while its agents land and it settles (H10): the landed count rolls, items'
/// words cross-fade, the summary takes the standing line's place, the Batch crumb lit.
pub fn batch_view(s: &mut State) {
    crate::captains::swarm::scenes::motion(s);
    if let Some(id) = s.store.hubs.batches.first().map(|b| b.id.clone()) {
        s.open_batch(id);
    }
}

/// A thread moving to another machine (H9): the move starts, steps through, and lands; each as the
/// fleet reports it.
pub fn moving(s: &mut State) {
    use ftll_protocol::transfer::{Carried, Move, Step as Stage};
    crate::machines::transfer::scenes::base(s);
    let Some(base) = s.store.fleet.clone() else {
        return;
    };
    let at = |stage: Stage| {
        let mut fleet = base.clone();
        fleet.moves = vec![Move {
            id: "mv_1".into(),
            thread: "t-sqlite".into(),
            from: "this-mac".into(),
            to: "studio".into(),
            step: stage,
            started_at: 0,
            updated_at: 0,
            error: None,
            carried: (stage == Stage::Done).then_some(Carried::Session),
            note: None,
        }];
        Step::update(Update::Stream {
            topic: Topic::Fleet,
            item: StreamItem::Fleet(Box::new(fleet)),
        })
    };
    s.motion.play(Feed::new(vec![
        (0.2, at(Stage::Freezing)),
        (0.5, at(Stage::Exporting)),
        (0.8, at(Stage::Carrying)),
        (1.1, at(Stage::Importing)),
        (1.4, at(Stage::Switching)),
        (1.7, at(Stage::Done)),
    ]));
}

/// Export, import, backup (P3): "Back up now" gives way to "Backing up" in place, then the
/// commander's next listing brings the new backup's row in at the top of the kept list.
pub fn backup(s: &mut State) {
    crate::settings::scenes::backups(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(backup_running)),
        (1.2, Step::Act(backup_taken)),
    ]));
}

pub(crate) fn backup_running(s: &mut State) {
    s.settings.backups.status = Some(crate::settings::scenes::backups_status(true, None));
}

pub(crate) fn backup_taken(s: &mut State) {
    let mut status = crate::settings::scenes::backups_status(false, None);
    let mut new = status.backups[0].clone();
    new.name = "20251206-094640-manual".into();
    new.at = crate::scenes::SCENE_EPOCH + 4 * 3_600_000;
    new.bytes = 49_020_928;
    status.backups.insert(0, new);
    status.backups.truncate(status.keep as usize);
    s.settings.backups.status = Some(status);
}

/// A stand-in for the connection in a scene: it numbers what the app asks, so a scripted
/// [`Step::Answer`] replies to the request the app is waiting on. It sends nothing anywhere.
#[derive(Default)]
pub(crate) struct Asked(std::sync::atomic::AtomicU64);

impl ftll_client::Outbox for Asked {
    fn send(&self, _: ftll_protocol::Command) -> ftll_protocol::RequestId {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        ftll_protocol::RequestId(format!("scene-{n}"))
    }

    fn watch(&self, _: ftll_protocol::ThreadId) {}

    fn unwatch(&self, _: ftll_protocol::ThreadId) {}
}

/// A prompt link asks where to run. The row arrives before the create answers, as it can
/// on a live connection. Only the answer opens the draft.
pub fn prompt_link(s: &mut State) {
    crate::machines::scenes::fleet_projects(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    let thread = super::thread("t-linked", "p-site", "New thread", ThreadStatus::Idle);
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Step::Act(|s| {
                s.follow_link("ftll://new?project=p-site&prompt=Check+the+home+page+on+a+narrow+screen.")
            }),
        ),
        (0.65, Step::Act(State::open_prompt_draft)),
        (0.95, Step::Act(State::place_picked)),
        (
            1.25,
            Step::update(event(
                Topic::Shell,
                10,
                Event::ThreadCreated {
                    thread: thread.clone(),
                },
            )),
        ),
        (
            1.45,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.opening()?,
                    reply: ftll_protocol::Reply::Thread {
                        thread: s.store.shell.thread(&"t-linked".into())?.clone(),
                    },
                })
            }),
        ),
        (
            1.55,
            Step::update(Update::Stream {
                topic: Topic::Thread(thread.id.clone()),
                item: StreamItem::Thread(ftll_protocol::ThreadSnapshot {
                    seq: ftll_protocol::Seq(10),
                    thread,
                    runs: vec![],
                    items: vec![],
                    log: None,
                    queue: vec![],
                    usage: None,
                    session_from: None,
                    undelivered: vec![],
                }),
            }),
        ),
    ]));
}

/// Diagnostics: the first check, a failed recheck over the old findings, then a retry.
pub fn diagnostics(s: &mut State) {
    crate::settings::scenes::diagnostics_report(s);
    s.settings.diagnostics.found.remove(&"this-mac".into());
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    let check = || Step::Act(|s| s.diagnose("this-mac".into()));
    s.motion.play(Feed::new(vec![
        (0.3, check()),
        (0.9, Step::Answer(|s| diagnosis(s, false))),
        (1.6, check()),
        (
            2.2,
            Step::Answer(|s| {
                Some(Update::Failed {
                    request: s.settings.diagnostics.request_for(&"this-mac".into())?.clone(),
                    command: None,
                    error: ftll_protocol::RpcError::new(
                        ftll_protocol::ErrorCode::Unreachable,
                        "This Mac went offline",
                    ),
                })
            }),
        ),
        (2.9, check()),
        (3.5, Step::Answer(|s| diagnosis(s, true))),
    ]));
}

fn diagnosis(s: &State, fixed: bool) -> Option<Update> {
    use ftll_protocol::machine::{Diagnosis, Finding};
    use ftll_protocol::setup::Verdict;
    let machine = "this-mac".into();
    let request = s.settings.diagnostics.request_for(&machine)?.clone();
    let findings = vec![
        Finding {
            area: None,
            verdict: if fixed { Verdict::Ok } else { Verdict::Fail },
            sentence: if fixed {
                "OpenCode 2.4.6 is on PATH."
            } else {
                "OpenCode isn't on PATH."
            }
            .into(),
            fix: None,
        },
        Finding {
            area: None,
            verdict: Verdict::Ok,
            sentence: "The data folder /Users/you/.ftll is writable.".into(),
            fix: None,
        },
    ];
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Diagnosis {
            diagnosis: Diagnosis {
                machine,
                at: s.sidebar.clock.unwrap_or_default(),
                findings,
            },
        },
    })
}

/// Pull requests (N3): a review approved, then the pull request merged, each through GitHub's
/// answer and the page and list read again after it. "Approving" gives way to "Approved", the
/// review lands in the conversation, the merge card opens and closes, and the merged pull
/// request leaves the open list.
pub fn pulls(s: &mut State) {
    crate::pulls::scenes::list(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    s.pulls.reply = rune::TextEdit::new("The totals row reads well. Ship it.");
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Step::Act(|s| s.pulls_say(Some(ftll_protocol::pulls::Verdict::Approve))),
        ),
        (1.2, Step::Answer(pulls_accepted)),
        (1.7, Step::Answer(|s| pulls_page(s, pulls_approved))),
        (1.8, Step::Answer(|s| pulls_list(s, pulls_approved))),
        (2.6, Step::Act(|s| s.pulls_ask_merge(true))),
        (3.4, Step::Act(crate::app::State::pulls_merge)),
        (4.3, Step::Answer(pulls_accepted)),
        (4.8, Step::Answer(|s| pulls_page(s, pulls_merged))),
        (4.9, Step::Answer(|s| pulls_list(s, pulls_merged))),
    ]));
}

/// GitHub's answer to the act on its way.
fn pulls_accepted(s: &State) -> Option<Update> {
    let (request, ..) = s.pulls.acting.clone()?;
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Accepted,
    })
}

/// The page read again, as `change` leaves it.
fn pulls_page(s: &State, change: fn(&mut ftll_protocol::pulls::View)) -> Option<Update> {
    let request = s.pulls.viewing.clone()?;
    let mut view = s.pulls.page.clone()?;
    change(&mut view);
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Pulls(ftll_protocol::pulls::Reply::View { view }),
    })
}

/// The list read again: the open pull request's row as `change` leaves it, and gone from the
/// open list once it isn't open.
fn pulls_list(s: &State, change: fn(&mut ftll_protocol::pulls::View)) -> Option<Update> {
    let request = s.pulls.listing.clone()?;
    let number = s.pulls.number?;
    let mut rows = s.pulls.rows.clone();
    if let Some(at) = rows.iter().position(|r| r.number == number)
        && let Some(page) = s.pulls.page.as_ref()
    {
        let mut view = page.clone();
        change(&mut view);
        if view.row.state.is_open() {
            rows[at] = view.row;
        } else {
            rows.remove(at);
        }
    }
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Pulls(ftll_protocol::pulls::Reply::List {
            rows,
            me: s.pulls.me.clone(),
        }),
    })
}

fn pulls_approved(view: &mut ftll_protocol::pulls::View) {
    use ftll_protocol::pulls::{Remark, Verdict};
    if view.remarks.iter().any(|r| r.id == "R-you") {
        return;
    }
    view.row.review = ftll_protocol::git::PrReview::Approved;
    view.mergeable = ftll_protocol::pulls::Mergeable::Clean;
    view.remarks.push(Remark {
        id: "R-you".into(),
        author: Some("you".into()),
        body: "The totals row reads well. Ship it.".into(),
        verdict: Some(Verdict::Approve),
        at: crate::pulls::scenes::NOW,
    });
}

fn pulls_merged(view: &mut ftll_protocol::pulls::View) {
    view.row.state = ftll_protocol::git::PrState::Merged;
}

/// Publish (N1): the sheet asks whose account the repository lands under, and the answer fills
/// it in; Publish is pressed, and GitHub's answer turns the form into the published result.
pub fn publish(s: &mut State) {
    crate::scenes::streaming(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    let project = s.store.shell.projects[0].id.clone();
    s.open_publish(project);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Answer(publish_owners)),
        (1.2, Step::Act(crate::app::State::submit_publish)),
        (
            1.5,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.create.publish.as_ref()?.sending.clone()?,
                    reply: ftll_protocol::Reply::PushHooks {
                        hooks: crate::create::scenes::hooks(),
                    },
                })
            }),
        ),
        (
            2.1,
            Step::Act(|s| s.publish_with_hooks(Some(ftll_protocol::git::HookChoice::Once))),
        ),
        (2.7, Step::Answer(published)),
    ]));
}

fn publish_owners(s: &State) -> Option<Update> {
    let crate::create::Owners::Asking(Some(request)) = s.create.publish.as_ref()?.owners.clone() else {
        return None;
    };
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Repo(ftll_protocol::repo::Reply::PublishOwners {
            login: Some("you".into()),
            orgs: vec!["acme".into(), "weather-labs".into()],
            why: None,
        }),
    })
}

fn published(s: &State) -> Option<Update> {
    let request = s.create.publish.as_ref()?.sending.clone()?;
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Repo(ftll_protocol::repo::Reply::Published {
            url: "https://github.com/you/ftll".into(),
        }),
    })
}

/// Working section (N1): a thread starts working and moves up out of its project into Working,
/// then one finishes and goes back down to its project, each one row flying to its place.
pub fn working(s: &mut State) {
    crate::organize::scenes::working(s);
    s.motion.play(Feed::new(vec![
        (0.4, status(901, "t-sqlite", ThreadStatus::Running)),
        (1.4, status(902, "t-copy", ThreadStatus::Idle)),
        (2.4, status(903, "t-sqlite", ThreadStatus::NeedsApproval)),
    ]));
}

/// Thread groups (N1): a thread joins a group and flies up out of its project into it, then
/// one leaves its group and goes back down to its project, each lifted as it crosses.
pub fn groups(s: &mut State) {
    crate::organize::scenes::groups(s);
    let group = |seq, thread: &str, group: Option<&str>| {
        Step::update(event(
            Topic::Shell,
            seq,
            Event::ThreadGroupSet {
                thread: thread.into(),
                group: group.map(str::to_owned),
            },
        ))
    };
    s.motion.play(Feed::new(vec![
        (0.4, group(901, "t-proto", Some("Launch week"))),
        (1.4, group(902, "t-sqlite", None)),
    ]));
}

/// An empty search, then an indexed message that a title search cannot find.
pub fn search(s: &mut State) {
    super::states::searching(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.sidebar.search.pending.clone()?,
                    reply: ftll_protocol::Reply::SearchResults {
                        query: s.sidebar.search.sent.clone(),
                        hits: Vec::new(),
                    },
                })
            }),
        ),
        (
            1.0,
            Step::Act(|s| s.sidebar.search.query = rune::TextEdit::new("event")),
        ),
        (
            1.45,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.sidebar.search.pending.clone()?,
                    reply: ftll_protocol::Reply::SearchResults {
                        query: s.sidebar.search.sent.clone(),
                        hits: crate::search::scenes::hits(),
                    },
                })
            }),
        ),
    ]));
}

/// Builds (F2): a thread's build log growing in its panel as pages arrive, then the build
/// cancelled and the fleet saying so.
pub fn builds(s: &mut State) {
    crate::fleet::scenes::thread_builds(s);
    s.outbox = Some(std::sync::Arc::new(Asked::default()));
    s.fleet.open_log = None;
    s.fleet.logs.clear();
    s.fleet.read.clear();
    s.motion.play(Feed::new(vec![
        (
            0.2,
            Step::Act(|s| {
                if let Some(id) = running_build(s) {
                    s.toggle_build_log(id);
                }
            }),
        ),
        (0.7, Step::Answer(log_page)),
        (1.1, Step::Answer(log_page)),
        (1.5, Step::Answer(log_page)),
        (
            1.9,
            Step::Act(|s| {
                if let Some(id) = running_build(s) {
                    s.cancel_build(id);
                }
            }),
        ),
        (2.4, Step::Answer(build_cancelled)),
    ]));
}

/// The open thread's running build.
fn running_build(s: &State) -> Option<String> {
    let thread = s.selected.clone()?;
    crate::fleet::builds(s)
        .iter()
        .find(|b| b.thread == thread && b.state == ftll_protocol::fleet::BuildState::Running)
        .map(|b| b.id.clone())
}

/// The next page of the open log, answering the read on its way: six lines each.
fn log_page(s: &State) -> Option<Update> {
    let (request, build) = s.fleet.reading.clone()?;
    let from = s.fleet.read.get(&build).copied().unwrap_or(0);
    let text: String = (0..6)
        .map(|i| format!("   Compiling ftll-step-{} v0.0.1\n", from / 64 + i))
        .collect();
    let next = from + text.len() as u64;
    Some(Update::Replied {
        request,
        reply: ftll_protocol::Reply::Build(ftll_protocol::build::Reply::Log {
            build,
            text,
            from,
            next,
            len: next,
        }),
    })
}

/// The fleet again, the running build now cancelled.
fn build_cancelled(s: &State) -> Option<Update> {
    let id = running_build(s)?;
    let mut fleet = s.store.fleet.clone()?;
    for b in &mut fleet.activity.builds {
        if b.id == id {
            b.state = ftll_protocol::fleet::BuildState::Cancelled;
        }
    }
    Some(Update::Stream {
        topic: Topic::Fleet,
        item: StreamItem::Fleet(Box::new(fleet)),
    })
}
