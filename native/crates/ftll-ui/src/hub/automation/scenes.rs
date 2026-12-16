//! Automation scenes: the screen with every project's automations, the editor making a weekday
//! schedule with the commander's words for it, and the list with one automation paused.

use ftll_client::{Topic, Update};
use ftll_protocol::StreamItem;
use ftll_protocol::automation::{
    Action, Automation, Automations, Ending, Fire, FireState, Preview, Schedule, Template, Trigger, Weekday,
};

use super::{Editor, Repeat, Then, When};
use crate::app::State;

const HOUR: i64 = 3_600_000;
/// The scenes' now: Thursday 10 December 2026, 08:00 in London.
const NOW: i64 = 1_796_889_600_000;

fn fire(key: &str, ago: i64, reason: &str, state: FireState, message: &str) -> Fire {
    Fire {
        key: key.into(),
        at: NOW - ago,
        reason: reason.into(),
        state,
        thread: None,
        message: message.into(),
    }
}

fn weekdays() -> Vec<Weekday> {
    vec![
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ]
}

pub(crate) fn all() -> Vec<Automation> {
    vec![
        Automation {
            id: "a-standup".into(),
            project: "p-ftll".into(),
            name: "Morning standup".into(),
            trigger: Trigger::Schedule {
                schedule: Schedule::FixedTime {
                    time: "09:00".into(),
                    weekdays: weekdays(),
                    timezone: "Europe/London".into(),
                },
            },
            action: Action::WakeSwarm {
                hint: "Plan the day from the open pull requests.".into(),
                captain: None,
            },
            paused: false,
            owner: None,
            cancel_on: None,
            words: "Every weekday at 09:00, Europe/London".into(),
            next_at: Some(NOW + HOUR),
            next: Some("Thu 10 Dec, 09:00 GMT".into()),
            fires: vec![fire(
                "a-standup/at/1",
                23 * HOUR,
                "on schedule",
                FireState::Done,
                "",
            )],
            created_at: NOW - 30 * 24 * HOUR,
        },
        Automation {
            id: "a-deps".into(),
            project: "p-ftll".into(),
            name: "Nightly dependency check".into(),
            trigger: Trigger::Schedule {
                schedule: Schedule::Interval {
                    every_ms: 24 * HOUR as u64,
                },
            },
            action: Action::StartThread {
                template: Template {
                    brief: "Update the lockfile and run the tests.".into(),
                    machine: Some("studio".into()),
                    ..Template::default()
                },
            },
            paused: false,
            owner: None,
            cancel_on: None,
            words: "Every day".into(),
            next_at: Some(NOW + 15 * HOUR),
            next: Some("Thu 10 Dec, 23:00 GMT".into()),
            fires: vec![fire(
                "a-deps/at/1",
                9 * HOUR,
                "on schedule",
                FireState::Failed,
                "studio was offline all day",
            )],
            created_at: NOW - 20 * 24 * HOUR,
        },
        Automation {
            id: "a-review".into(),
            project: "p-ftll".into(),
            name: "Review what finished".into(),
            trigger: Trigger::ThreadFinished {
                ending: Ending::Completed,
                thread: None,
            },
            action: Action::StartThread {
                template: Template {
                    brief: "Review the work that just finished.".into(),
                    machine: Some("this-mac".into()),
                    ..Template::default()
                },
            },
            paused: false,
            owner: None,
            cancel_on: None,
            words: "When a thread finishes".into(),
            next_at: None,
            next: None,
            fires: vec![fire(
                "a-review/on/1",
                HOUR / 3,
                "Event log in SQLite finished",
                FireState::Pending,
                "",
            )],
            created_at: NOW - 3 * 24 * HOUR,
        },
        Automation {
            id: "a-follow".into(),
            project: "p-ftll".into(),
            name: "Follow-up: check CI on the protocol split".into(),
            trigger: Trigger::Schedule {
                schedule: Schedule::Once {
                    date: "2026-12-10".into(),
                    time: "09:15".into(),
                    timezone: "UTC".into(),
                },
            },
            action: Action::ContinueThread {
                thread: "t-proto".into(),
                message: "Check CI on the protocol split.".into(),
            },
            paused: false,
            owner: Some("t-proto".into()),
            cancel_on: Some("thread_finished:t-proto".into()),
            words: "Once, Thu 10 Dec 2026 at 09:15, UTC".into(),
            next_at: Some(NOW + HOUR + 15 * 60_000),
            next: Some("Thu 10 Dec, 09:15 UTC".into()),
            fires: vec![],
            created_at: NOW - HOUR,
        },
        Automation {
            id: "a-deploy".into(),
            project: "p-site".into(),
            name: "Deploy finished".into(),
            trigger: Trigger::Webhook,
            action: Action::WakeSwarm {
                hint: String::new(),
                captain: None,
            },
            paused: false,
            owner: None,
            cancel_on: None,
            words: "When its webhook is called".into(),
            next_at: None,
            next: None,
            fires: vec![fire(
                "a-deploy/hook/1",
                2 * 24 * HOUR,
                "its webhook was called",
                FireState::Done,
                "",
            )],
            created_at: NOW - 2 * 24 * HOUR,
        },
    ]
}

fn with(s: &mut State, automations: Vec<Automation>) {
    crate::scenes::projects(s);
    if let Some(project) = s
        .store
        .shell
        .projects
        .iter_mut()
        .find(|p| p.id.as_str() == "p-ftll")
    {
        project.checkouts = ["this-mac", "studio"]
            .into_iter()
            .map(|machine| ftll_protocol::placement::Checkout {
                machine: machine.into(),
                path: "/Users/you/ftll".into(),
            })
            .collect();
    }
    // The shared scenes' threads were last touched at their own epoch: on this clock, minutes ago.
    for (i, thread) in s.store.shell.threads.iter_mut().enumerate() {
        thread.updated_at = NOW - (i as i64 + 1) * 4 * 60_000;
        thread.created_at = thread.updated_at;
    }
    s.sidebar.clock = Some(NOW);
    s.apply(Update::Stream {
        topic: Topic::Automations,
        item: StreamItem::Automations(Box::new(Automations {
            automations,
            timezone: "Europe/London".into(),
            hook_base: Some("http://192.168.1.20:7420".into()),
        })),
    });
}

/// Every project's automations.
pub fn list(s: &mut State) {
    with(s, all());
    s.open_automations(None);
}

/// The editor making a weekday schedule, with the commander's words and next fire times.
pub fn editor(s: &mut State) {
    with(s, all());
    s.open_automations(Some("p-ftll".into()));
    let mut editor = Editor::new("p-ftll".into(), "Europe/London");
    editor.name = rune::TextEdit::new(String::from("Weekly release notes"));
    editor.when = When::Schedule;
    editor.repeat = Repeat::Daily;
    editor.time = rune::TextEdit::new(String::from("16:30"));
    editor.days = [false, false, false, false, true, false, false];
    editor.then = Then::StartThread;
    editor.brief = rune::TextEdit::new(String::from(
        "Write this week's release notes from the merged pull requests.",
    ));
    editor.machine = Some("this-mac".into());
    editor.preview = Some(Ok(Preview {
        words: "Every Friday at 16:30, Europe/London".into(),
        next: vec![
            "Fri 12 Dec, 16:30 GMT".into(),
            "Fri 19 Dec, 16:30 GMT".into(),
            "Fri 26 Dec, 16:30 GMT".into(),
        ],
    }));
    s.hub.automations.editor = Some(editor);
}

/// The list with the standup paused: it keeps its place and says so.
pub fn paused(s: &mut State) {
    let mut automations = all();
    automations[0].paused = true;
    with(s, automations);
    s.open_automations(Some("p-ftll".into()));
}
