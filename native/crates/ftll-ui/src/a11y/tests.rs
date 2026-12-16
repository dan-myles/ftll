//! Announcements, the title and F6, driven by the same events a commander sends and the keys a
//! person presses.

use ftll_client::{Topic, Update};
use ftll_protocol::{Event, EventRecord, Seq, StreamItem, ThreadStatus};
use rune::{Env, Key, KeyEvent, LiveRegion, Mods, Runtime};

use crate::app::State;
use crate::scenes;

fn status(s: &mut State, seq: u64, thread: &str, status: ThreadStatus) {
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(EventRecord {
            seq: Seq(seq),
            at: seq as i64,
            event: Event::ThreadStatusChanged {
                activity: None,
                thread: thread.into(),
                status,
            },
        }),
    });
}

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, crate::view, (1180.0, 760.0), Env::new(true, 2.0));
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    rt
}

#[test]
fn threads_that_change_are_heard_and_the_title_says_where_things_stand() {
    let mut s = State::default();
    scenes::sidebar_statuses(&mut s);
    s.open_thread("t-idle".into());
    let mut rt = runtime(s);
    assert!(
        rt.state.a11y.queued().is_empty(),
        "a snapshot is what is, not news"
    );
    let opened = rt.state.a11y.title().unwrap_or_default().to_owned();
    assert!(!opened.contains("working"), "{opened}");

    rt.update(|s: &mut State, _| {
        // The open thread asks: said plainly, at once.
        status(s, 100, "t-idle", ThreadStatus::NeedsApproval);
        // A snoozed thread asks: not heard.
        status(s, 101, "t-zzz", ThreadStatus::NeedsApproval);
        // Another thread asks: heard by name, politely.
        status(s, 102, "t-unread", ThreadStatus::NeedsApproval);
    });
    assert_eq!(
        rt.state.a11y.queued(),
        [
            (
                "The agent waits for your approval".to_owned(),
                LiveRegion::Assertive
            ),
            (
                "Explain the event log: waits for approval".to_owned(),
                LiveRegion::Polite
            ),
        ]
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.a11y.queued().is_empty(), "said on the next frame");
    let title = rt.state.a11y.title().unwrap_or_default();
    assert!(title.ends_with(", waits for approval"), "{title}");
    assert!(
        title.starts_with('('),
        "the count of what waits on you leads: {title}"
    );
}

#[test]
fn f6_moves_focus_through_the_regions_and_shift_f6_goes_back() {
    let mut s = State::default();
    scenes::sidebar_statuses(&mut s);
    s.open_thread("t-idle".into());
    let mut rt = runtime(s);
    let region = |rt: &Runtime<State>| {
        let path = rt.elements().into_iter().find(|e| e.focused).map(|e| e.path)?;
        ["sidebar-panel", "sidebar", "transcript", "composer-input"]
            .into_iter()
            .find(|k| path.split('/').any(|part| part == *k))
    };
    let f6 = |rt: &mut Runtime<State>, shift: bool| {
        rt.key(KeyEvent {
            key: Key::Function(6),
            mods: Mods {
                shift,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    };
    f6(&mut rt, false);
    let first = region(&rt).expect("F6 focuses the first region");
    assert!(first.starts_with("sidebar"), "{first}");
    f6(&mut rt, false);
    f6(&mut rt, false);
    assert_eq!(region(&rt), Some("composer-input"));
    f6(&mut rt, true);
    assert_eq!(region(&rt), Some("transcript"));
}
