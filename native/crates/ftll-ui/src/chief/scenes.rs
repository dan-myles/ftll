//! Construct scenes for the desktop snapshots and Runtime tests.

use ftll_client::{Topic, Update};
use ftll_protocol::chief::{Activity, Chief, Presence, State as Phase, Today};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, StreamItem, ThreadSnapshot, ThreadStatus, TurnItem, TurnItemBody,
};

use super::Tab;
use crate::app::State;
use crate::scenes::{SCENE_EPOCH, scene_thread};

pub fn today(s: &mut State) {
    crate::scenes::projects(s);
    crate::queue::scenes::swarm_ask(s);
    s.sidebar.clock = Some(SCENE_EPOCH);
    let entry = &mut s.store.queue.as_mut().unwrap().entries[0];
    entry.title = "Allow pairing links to last 30 minutes instead of 15?".into();
    entry.options = vec!["Keep 15 minutes".into(), "Allow 30 minutes".into()];
    use ftll_protocol::queue::{Decision, Evidence, OptionChange};
    entry.decision_card = Some(Box::new(Decision {
        question: entry.title.clone(),
        context: "The setup guide takes about 20 minutes to follow.".into(),
        links: vec![Evidence::Source {
            label: "Pair a new machine".into(),
        }],
        why_human: "You decide how long another device can use an unclaimed pairing link.".into(),
        recommendation: None,
        options: vec![
            OptionChange {
                label: entry.options[0].clone(),
                consequence: "The link expires halfway through longer setups.".into(),
                diagram: None,
            },
            OptionChange {
                label: entry.options[1].clone(),
                consequence: "New links stay valid for another 15 minutes.".into(),
                diagram: None,
            },
        ],
    }));
    entry.detail.clear();
    entry.other = false;
    entry.recommended = None;
    entry.machine = Some("Iris".into());
    entry.thread = Some("t-proto".into());
    entry.swarm = false;
    entry.at = SCENE_EPOCH - 120_000;
    let mut thread = scene_thread("chief-chat", "chief-project", "Construct", ThreadStatus::Idle);
    thread.machine = Some("this-mac".into());
    let mut scratch = s.store.shell.projects[0].clone();
    scratch.id = thread.project.clone();
    scratch.sidebar.scratch = true;
    s.store.shell.projects.push(scratch);
    s.store.shell.threads.push(thread.clone());
    for (id, title, status, machine) in [
        ("t-stream", "Port the diff view", ThreadStatus::Running, "Iris"),
        (
            "t-sqlite",
            "Measure text on Metal",
            ThreadStatus::Running,
            "forge",
        ),
        ("t-proto", "Pair a new machine", ThreadStatus::NeedsInput, "Iris"),
    ] {
        let job = s
            .store
            .shell
            .threads
            .iter_mut()
            .find(|t| t.id.as_str() == id)
            .unwrap();
        job.status = status;
        job.title = title.into();
        job.machine = Some(machine.into());
    }
    let mut build = scene_thread("t-base", "p-ftll", "Build the base image", ThreadStatus::Running);
    build.machine = Some("forge".into());
    s.store.shell.threads.push(build);
    s.store.hubs.chief = Some(Presence {
        state: Phase::Idle,
        thread: Some(thread.id.clone()),
        project: Some(thread.project.clone()),
        machine: thread.machine.clone(),
        drive_revision: 2,
        audit_revision: 4,
    });
    s.chief.snapshot = Some(Chief {
        state: Phase::Idle,
        thread: Some(thread.id.clone()),
        project: Some(thread.project.clone()),
        machine: thread.machine.clone(),
        proposals: Vec::new(),
        at: SCENE_EPOCH,
        today: Today {
            ideas_today: 2,
            running: vec![("ftll".into(), 3)],
            waiting_on_you: 1,
            open_issues: 6,
            cleanup: ftll_protocol::feedback::CleanupCounts {
                activation: 1,
                queued: 2,
                fixing: 1,
                fixed: 8,
                needs_you: 1,
            },
            issues: vec![
                (42, 1, "Simulator image missing".into()),
                (39, 2, "Build cache keeps expiring".into()),
            ],
            online: 3,
            budget: 2_000_000,
            tokens: 736_000,
            reserved: 50_000,
            ..Today::default()
        },
    });
    s.select(thread.id.clone());
    let items = [
        TurnItemBody::UserMessage { text: "What needs my attention before I leave?".into(), attachments: Vec::new() },
        TurnItemBody::AssistantMessage { text: "One decision is holding up the pairing fix. The agent on Iris wants to change how long a pairing link stays valid.\n\nThe diff view and text layout tests are running. Forge is building the base image. I’ll flag any failures here.".into(), streaming: false },
    ].into_iter().enumerate().map(|(i, body)| TurnItem {
        id: ftll_protocol::TurnItemId(format!("item-{i}")), thread: thread.id.clone(), run: Some("r1".into()), ordinal: i as u64,
        status: ItemStatus::Completed, body, parent: None, started_at: Some(SCENE_EPOCH - 60_000), ended_at: None,
    }).collect();
    s.apply(Update::Stream {
        topic: Topic::Thread(thread.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(4),
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: thread.id.clone(),
                status: RunStatus::Completed,
                started_at: SCENE_EPOCH - 60_000,
                ended_at: Some(SCENE_EPOCH),
            }],
            thread,
            items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}

pub fn memory(s: &mut State) {
    today(s);
    s.chief.tab = Tab::Memory;
    s.chief.snapshot.as_mut().unwrap().proposals = vec![ftll_protocol::chief::Proposal {
        id: 12,
        thread: Some("t-proto".into()),
        run: 8,
        path: ftll_protocol::chief::PROFILE.into(),
        text: "Include the simulator version when reporting a failing build.".into(),
    }];
    s.chief.saved = [
        Some((2, SCENE_EPOCH - 86_400_000)),
        Some((1, SCENE_EPOCH - 259_200_000)),
    ];
    s.chief.files = [
        Some((2, "## Builds\nUse forge for Linux builds. The macOS simulator only runs on Iris.\n\n## Code review\nFor UI changes, include a short test summary and a screenshot.".into())),
        Some((1, "## Before merging\nWait for all checks to pass and ask me before merging.\n\n## Quiet hours\nHold routine updates between 9 PM and 7 AM Central.".into())),
    ];
}

pub fn activity(s: &mut State) {
    today(s);
    s.chief.tab = Tab::Activity;
    s.chief.activity = [
        (
            "idea.route",
            "website",
            "The website swarm owns the color settings.",
            "Sent to the lead",
        ),
        (
            "notify_user",
            "Merge the protocol split first?",
            "Your construct recommends merging the split first. Both changes touch rpc.rs.",
            "attention",
        ),
        (
            "thread.launch",
            "Build the base image",
            "The simulator needs a new image.",
            "started",
        ),
        (
            "thread.launch",
            "Measure text on Metal",
            "Check the layout on forge.",
            "started",
        ),
        (
            "thread.launch",
            "Port the diff view",
            "The review needs a side-by-side diff.",
            "started",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (action, target, reason, outcome))| Activity {
        action: action.into(),
        idea: (i == 0).then_some(17),
        summary: if i == 0 {
            "Sent “Add a dark mode toggle” to website".into()
        } else {
            action.into()
        },
        target: Some(target.into()),
        reason: reason.into(),
        outcome: outcome.into(),
        at: SCENE_EPOCH - (i as i64 * 12 + 1) * 60_000,
    })
    .collect();
}

pub fn pause(s: &mut State) {
    today(s);
    s.chief.pause = true;
}

pub fn catch_up(s: &mut State) {
    today(s);
    let mut brief = crate::queue::scenes::brief();
    brief.from = SCENE_EPOCH - 7_200_000;
    brief.to = SCENE_EPOCH;
    brief.dnd = false;
    brief.blocked[0].text = "Pair a new machine needs your decision".into();
    brief.completed[0].text = "Cache the file tree · 18 tests passed".into();
    brief.failed[0].text = "The simulator image is missing on Iris.".into();
    brief.unread[0]
        .text
        .clone_from(&s.store.queue.as_ref().unwrap().entries[0].title);
    s.store.queue.as_mut().unwrap().brief = Some(brief);
}

/// The architecture question from the morning brief, with the live answer controls.
pub fn morning(s: &mut State) {
    use ftll_protocol::queue::{Decision, Diagram, Evidence, OptionChange};
    catch_up(s);
    let queue = s.store.queue.as_mut().unwrap();
    let entry = &mut queue.entries[0];
    entry.swarm = true;
    entry.recommended = Some(0);
    entry.title = "Should offline drafts sync when users reconnect?".into();
    entry.detail.clear();
    entry.project = Some("chief-project".into());
    entry.thread = Some("t-proto".into());
    let options = [
        (
            "Keep drafts on this device",
            "Drafts stay private on the device. Lose it and the drafts are gone.",
            "flowchart LR\n  Mac --> Storage[Local disk]",
        ),
        (
            "Sync across devices",
            "Users can switch devices, but the server gets a copy of every draft.",
            "flowchart LR\n  Mac --> Server --> Laptop",
        ),
    ]
    .into_iter()
    .map(|(label, consequence, source)| OptionChange {
        label: label.into(),
        consequence: consequence.into(),
        diagram: Some(Diagram::Mermaid {
            source: source.into(),
        }),
    })
    .collect::<Vec<_>>();
    entry.options = options.iter().map(|o| o.label.clone()).collect();
    entry.decision_card = Some(Box::new(Decision {
        question: entry.title.clone(),
        context: "Drafts now survive a restart, even without a connection.".into(),
        links: vec![Evidence::Source { label: "Offline drafts · 12 tests passed".into() },
            Evidence::Web { label: "PR #41".into(), url: "https://github.com/example/editor/pull/41".into() }],
        options,
        recommendation: Some("Your construct recommends keeping drafts on the device.".into()),
        why_human: "Sync would send private drafts to our servers before users hit Send. You decide whether that should happen by default.".into(),
    }));
    let brief = queue.brief.as_mut().unwrap();
    brief.dnd = false;
    brief.blocked[0].text = "Offline drafts need your decision".into();
    brief.from = SCENE_EPOCH - 14 * 3_600_000;
    brief.to = SCENE_EPOCH;
    brief.unread[0].text.clone_from(&entry.title);
    brief.unread[0].thread.clone_from(&entry.thread);
    s.open_brief();
}

pub fn decision(s: &mut State) {
    morning(s);
    let key = s.store.queue.as_ref().unwrap().entries[0].key.clone();
    s.open_entry(key);
}

pub fn ideas(s: &mut State) {
    use ftll_protocol::queue::{Decision, Evidence, Kind, OptionChange};
    today(s);
    let entry = &mut s.store.queue.as_mut().unwrap().entries[0];
    entry.key = "idea:42".into();
    entry.title = "Which swarm should take this idea?".into();
    entry.kind = Kind::Question;
    entry.project = None;
    entry.thread = None;
    entry.machine = None;
    entry.swarm = false;
    entry.detail.clear();
    entry.recommended = None;
    entry.other = false;
    let options = [
        (
            "1. ledger",
            "Send the idea to ledger for planning under its own rules.",
        ),
        (
            "2. website",
            "Send the idea to website for planning under its own rules.",
        ),
        (
            "Plan a new swarm",
            "Ask Construct to draft a scope. No swarm or repository is created.",
        ),
        (
            "Leave unassigned",
            "Keep the idea in Activity without sending it to a swarm.",
        ),
    ]
    .into_iter()
    .map(|(label, consequence)| OptionChange {
        label: label.into(),
        consequence: consequence.into(),
        diagram: None,
    })
    .collect::<Vec<_>>();
    entry.options = options.iter().map(|o| o.label.clone()).collect();
    entry.decision_card = Some(Box::new(Decision {
        question: entry.title.clone(),
        context: "Translate customer notifications.".into(),
        links: vec![Evidence::Source {
            label: "Idea 42 in Activity".into(),
        }],
        options,
        recommendation: None,
        why_human: "The evidence doesn’t identify one clear owner. You decide which lead should plan it."
            .into(),
    }));
    s.open_entry("idea:42".into());
}

// The generative canvas (G1)

/// Draws `source` on the scene's canvas a line at a time, as the Construct commits them.
fn draw(s: &mut State, source: &str) {
    use ftll_canvas::lang::{Compiler, Outcome};
    use ftll_protocol::canvas::{Down, Origin, Patch};
    let mut compiler = Compiler::default();
    for (n, line) in source.lines().enumerate() {
        let doc = s.store.canvas.get_or_insert_with(Default::default);
        let ops = match compiler.line(doc, line) {
            Outcome::Ops(ops) => ops,
            Outcome::Nothing => continue,
            Outcome::Refused(why) => panic!("scene line {} refused: {why}", n + 1),
        };
        let patch = Patch {
            conversation: ftll_protocol::canvas::CHIEF.into(),
            base: doc.revision,
            revision: doc.revision + 1,
            ops,
            origin: Origin::Line {
                item: "itm-canvas".into(),
                line: n as u32 + 1,
            },
        };
        s.apply(Update::Stream {
            topic: Topic::Canvas,
            item: StreamItem::Canvas(Box::new(Down::Patch {
                patch: Box::new(patch),
                replay: false,
            })),
        });
    }
}

/// Construct mode on first open: the conversation, and the Today composition beside it.
pub fn canvas(s: &mut State) {
    today(s);
    fleet(s);
    draw(s, ftll_canvas::lang::TODAY);
}

/// Iris answers with a composition: the iOS swarm's threads moving from forge to atlas, one
/// decision, and the follow-up "and if only two move?" moving what is there (G3's gallery 02).
pub fn canvas_composed(s: &mut State) {
    today(s);
    fleet(s);
    let entry = &mut s.store.queue.as_mut().unwrap().entries[0];
    entry.key = "chief:spread-ios".into();
    entry.title = "Move iOS threads from forge to atlas?".into();
    entry.options = vec!["Move 2 threads to atlas".into(), "Keep them on forge".into()];
    entry.recommended = Some(0);
    entry.decision_card = None;
    draw(
        s,
        include_str!("../../../../../docs/canvas/gallery/02-rebalance-swarm.canvas"),
    );
}

/// Iris moved the conversation right to lay the fleet out beside it (G3's gallery 16).
pub fn canvas_moved(s: &mut State) {
    today(s);
    fleet(s);
    draw(
        s,
        include_str!("../../../../../docs/canvas/gallery/16-fleet.canvas"),
    );
    draw(s, "chat right w=380");
}

/// The fleet the gallery names: forge busy, atlas idling, mini-2 and studio between.
fn fleet(s: &mut State) {
    let mut fleet = crate::machines::scenes::fleet();
    let template = fleet.machines[0].clone();
    fleet.machines = [("forge", 7), ("atlas", 1), ("mini-2", 2), ("studio", 3)]
        .into_iter()
        .map(|(name, load)| {
            let mut m = template.clone();
            m.machine.id = name.into();
            m.machine.name = name.into();
            m.machine.status = ftll_protocol::machine::MachineStatus::Online;
            m.machine.load = Some(ftll_protocol::machine::Load {
                running_runs: load,
                running_threads: load,
            });
            m
        })
        .collect();
    s.store.fleet = Some(fleet);
}

/// The grain budget: 6,000 grains moving at once, the most a canvas draws.
pub fn canvas_grains(s: &mut State) {
    today(s);
    draw(s, GRAINS);
}

const GRAINS: &str = "\
ground field
orbit = grains n=4000 x={.5 + (.12 + .34*sqrt(hash(i)))*cos(i*2.39996 + t*.05)*(.8 + .4*noise(i*.01, t*.1))} y={.5 + (.12 + .34*sqrt(hash(i)))*sin(i*2.39996 + t*.05)*.62} size={.6 + 1.2*hash(i + 3)} fade={.15 + .7*hash(i + 7)} at=4%,6% w=88% h=88% for=30s
core = grains n=2000 x={.5 + .2*cos(u*6.2832 + t*.2)*(.9 + .2*noise(i*.3))} y={.5 + .2*sin(u*6.2832 + t*.2)*.62*(.9 + .2*noise(i*.3, 2))} size={.9 + .8*hash(i)} fade={.5 + .5*hash(i + 1)} tone=copper at=4%,6% w=88% h=88% for=30s
name = label \"Release horizon · 4 swarms\" \"Web and Mobile wait on the API's signing\" at=60,48
";

/// A decision in focus (Addendum 2): lend Search a shelf of the cache. Drag the shelves to see
/// each outcome Iris projected; only the confirm answers the queue.
pub fn canvas_decision(s: &mut State) {
    today(s);
    let entry = &mut s.store.queue.as_mut().unwrap().entries[0];
    entry.key = "notice:cache".into();
    entry.title = "Lend Search part of the shared cache?".into();
    entry.options = vec![
        "Keep 24 / 48".into(),
        "Give Search 8 GB until 2:00".into(),
        "Give Search 16 GB until 2:00".into(),
    ];
    entry.recommended = Some(1);
    entry.decision_card = None;
    draw(s, DECISION);
}

const DECISION: &str = "\
clear
ground drift
ask = text \"Can Search finish before the briefing?\" style=caption at=48,36 w=520
answer = text \"Yes, if Maps lends it a shelf of the shared cache. I'll take it back at 2:00.\" style=title at=48,58 w=560
cache = slabs n=9 lift=4 labels=\"Search\",\"Search\",\"Search\",\"Maps\",\"Maps\",\"Maps\",\"Maps\",\"Maps\",\"Maps\" at=62%,10% w=32% h=62%
shelves = whatif \"Shelves Search borrows from Maps\" entry=notice:cache stops=\"0:Search 2:13 · Maps 2:12\",\"4:Search 1:56 · Maps 2:21\",\"5:Search 1:41 · Maps 2:40\" value=1 on=cache prop=lift at=48,170 w=440
late = deadline \"If you do nothing\" \"Search finishes at 2:13, after the briefing.\" by=\"2:00\" at=48,420 w=460
held = waiting \"Maps\" \"the cache, 9 more minutes\" at=48,486
trail = decided items=\"14:52 kept Europe in Frankfurt, as promised\",\"Last night: paused Docs, quiet hours\" at=48,530 w=460
";

/// Two options side by side, the recommendation in focus; a second decision waits as a tag.
pub fn canvas_compare(s: &mut State) {
    today(s);
    let entry = &mut s.store.queue.as_mut().unwrap().entries[0];
    entry.key = "notice:ship".into();
    entry.title = "Ship the checkout fix tonight?".into();
    entry.options = vec!["Ship it tonight".into(), "Wait for review".into()];
    entry.recommended = Some(1);
    entry.decision_card = None;
    draw(s, COMPARE);
}

const COMPARE: &str = "\
clear
ground graphite
ask = text \"Ship the checkout fix tonight, or wait for review?\" style=title at=48,44 w=640
both = compare focus at=48,110 w=700
both.now = option \"Ship tonight\" \"A rollback takes 12 minutes.\" entry=notice:ship pick=0 time=\"live at 21:10\" risk=\"medium, 2 flaky tests\" waits=\"nobody\" undo=costly
both.wait = option \"Wait for review\" \"The two flaky tests touch the same path.\" entry=notice:ship pick=1 time=\"live tomorrow 10:00\" risk=low waits=\"Payments, overnight\" undo=undoable recommended
late = deadline \"If you do nothing\" \"The fix ships with tomorrow's release.\" by=\"10:00\" at=48,470 w=600
key = option \"Rotate the API key\" time=\"5 min\" waits=\"CI, 5 min\" undo=costly
";

/// Nothing to decide: one calm line, and what would change that.
pub fn canvas_calm(s: &mut State) {
    today(s);
    fleet(s);
    draw(s, CALM);
}

const CALM: &str = "\
clear
ground drift
quiet = calm \"Nothing needs you.\" \"I'll bring it here if forge's queue passes 10 or a review comes back.\" at=48,56 w=600
fleet = strand from=0,80% to=100%,52% bend=55%,72% lanes=4 n=1200 spread=12 flow=@fleet:all.running
";
