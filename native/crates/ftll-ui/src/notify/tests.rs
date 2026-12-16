//! Notifications and the badge from the same events a commander sends.

use std::sync::Arc;

use ftll_client::{Topic, Update};
use ftll_protocol::{Event, EventRecord, RunOutcome, Seq, Shelf, StreamItem, ThreadStatus};

use super::{Kind, Recorder};
use crate::app::State;
use crate::scenes;

fn event(s: &mut State, seq: u64, event: Event) {
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(EventRecord {
            seq: Seq(seq),
            at: seq as i64,
            event,
        }),
    });
}

fn status(s: &mut State, seq: u64, thread: &str, status: ThreadStatus) {
    event(
        s,
        seq,
        Event::ThreadStatusChanged {
            activity: None,
            thread: thread.into(),
            status,
        },
    );
}

fn state() -> (State, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut s = State::default();
    s.notify.sink = Some(recorder.clone());
    scenes::sidebar_statuses(&mut s);
    (s, recorder)
}

#[test]
fn an_approval_elsewhere_notifies_but_not_the_open_one_a_snoozed_one_or_on_first_sight() {
    let (mut s, recorder) = state();
    assert!(
        recorder.posted.lock().unwrap().is_empty(),
        "a snapshot is what is, not news"
    );
    s.open_thread("t-idle".into());

    // The thread on screen asks: you see it, no notification.
    status(&mut s, 100, "t-idle", ThreadStatus::NeedsApproval);
    // A snoozed thread asks: it stays quiet.
    status(&mut s, 101, "t-zzz", ThreadStatus::NeedsApproval);
    assert!(recorder.posted.lock().unwrap().is_empty());

    // Another thread asks: it notifies, with its title and project, once.
    status(&mut s, 102, "t-unread", ThreadStatus::NeedsApproval);
    status(&mut s, 103, "t-unread", ThreadStatus::NeedsApproval);
    {
        let posted = recorder.posted.lock().unwrap();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].kind, Kind::Approval);
        assert_eq!(posted[0].title, "Explain the event log");
        assert_eq!(posted[0].body, "Waits for approval in ftll");
    }

    // With the window behind, even the open thread notifies when its run ends.
    s.notify.background = true;
    event(
        &mut s,
        104,
        Event::RunFinished {
            thread: "t-idle".into(),
            run: "r-1".into(),
            outcome: RunOutcome::Completed,
        },
    );
    assert_eq!(recorder.posted.lock().unwrap()[1].kind, Kind::Finished);

    // Clicking it opens its thread, and opening withdraws it.
    s.open_notified(&super::note_id(&"t-unread".into()));
    assert_eq!(s.selected, Some("t-unread".into()));
    assert!(
        recorder
            .withdrawn
            .lock()
            .unwrap()
            .contains(&"thread-t-unread".to_owned())
    );
}

#[test]
fn the_badge_follows_the_inbox() {
    let (s, recorder) = state();
    // What waits on you: the rail's and the home's number too (a failed run isn't waiting).
    let first = crate::sidebar::list::waiting_on_you(&s) as u32;
    assert_eq!(recorder.badges.lock().unwrap().last(), Some(&first));
    let mut rt = rune::Runtime::new(s, crate::view, (1180.0, 760.0), rune::Env::default());
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    rt.update(|s, _| {
        status(s, 200, "t-idle", ThreadStatus::NeedsInput);
        status(s, 201, "t-approve", ThreadStatus::Running);
        status(s, 202, "t-approve", ThreadStatus::NeedsApproval);
    });
    assert_eq!(recorder.badges.lock().unwrap().as_slice(), &[first]);
    rt.frame(0.0);
    assert_eq!(recorder.badges.lock().unwrap().last(), Some(&(first + 1)));
    rt.update(|s, _| status(s, 203, "t-approve", ThreadStatus::Running));
    rt.frame(0.0);
    assert_eq!(recorder.badges.lock().unwrap().last(), Some(&first));
    // Archived, a thread leaves the Inbox and the badge with it.
    rt.update(|s, _| {
        event(
            s,
            204,
            Event::ThreadPlaced {
                thread: "t-idle".into(),
                place: ftll_protocol::Placement {
                    shelf: Shelf::Archived,
                    rank: None,
                },
            },
        )
    });
    rt.frame(0.0);
    assert_eq!(recorder.badges.lock().unwrap().last(), Some(&(first - 1)));
    assert_eq!(
        *recorder.badges.lock().unwrap().last().unwrap(),
        crate::sidebar::list::waiting_on_you(&rt.state) as u32
    );
}
