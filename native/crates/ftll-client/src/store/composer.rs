//! How the composer's events change what a client knows: the thread's model, its queue,
//! its context usage, and messages rewound away.

use std::collections::HashMap;

use ftll_protocol::{ComposerState, Event, TurnItemId};

use super::{Shell, ThreadView};

pub(super) fn apply_shell(shell: &mut Shell, event: &Event) {
    if let Event::ThreadSlotWait { thread, waiting } = event
        && let Some(stored) = shell.threads.iter_mut().find(|t| &t.id == thread)
    {
        stored.sidebar.waiting_for_slot = *waiting;
    }
    if let Event::ThreadConfigured {
        thread,
        model,
        variant,
    } = event
        && let Some(stored) = shell.threads.iter_mut().find(|t| &t.id == thread)
    {
        stored.model.clone_from(model);
        stored.variant.clone_from(variant);
    }
}

pub(super) fn apply_thread(view: &mut ThreadView, event: &Event) {
    if let Event::ThreadSlotWait { waiting, .. } = event {
        view.thread.sidebar.waiting_for_slot = *waiting;
        return;
    }
    if let Event::ThreadConfigured { model, variant, .. } = event {
        view.thread.model.clone_from(model);
        view.thread.variant.clone_from(variant);
        return;
    }
    if ComposerState::changes(event) {
        // The queue, usage and undelivered messages fold as every role folds them.
        let mut state = ComposerState {
            queue: std::mem::take(&mut view.queue),
            usage: view.usage,
            session_from: view.session_from,
            undelivered: std::mem::take(&mut view.undelivered),
        };
        let ordinals: HashMap<&TurnItemId, u64> = view.items.iter().map(|i| (&i.id, i.ordinal)).collect();
        state.apply(event, |item| ordinals.get(item).copied());
        view.queue = state.queue;
        view.usage = state.usage;
        view.session_from = state.session_from;
        view.undelivered = state.undelivered;
    }
    // The transcript's part.
    match event {
        Event::ItemsRemoved { ordinal, .. } => {
            view.items.retain(|item| item.ordinal < *ordinal);
            view.reindex();
        }
        Event::ItemWithdrawn { item, .. } => {
            view.items.retain(|i| &i.id != item);
            view.reindex();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{
        DeliveryState, EventRecord, ItemStatus, QueuedMessage, Seq, Thread, ThreadSnapshot, ThreadStatus,
        TurnItem, TurnItemBody, Usage,
    };

    use super::*;

    fn view() -> ThreadView {
        let thread = Thread {
            group: None,
            id: "t1".into(),
            project: "p1".into(),
            title: "T".into(),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at: 0,
            sidebar: Default::default(),
            workspace: Default::default(),
            machine: Default::default(),
            grants: Default::default(),
            project_config: Default::default(),
            runtime_mode: Default::default(),
            pr: Default::default(),
            issue: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        };
        let item = |id: &str, ordinal| TurnItem {
            id: id.into(),
            thread: "t1".into(),
            run: None,
            ordinal,
            status: ItemStatus::Completed,
            body: TurnItemBody::SystemNotice { message: id.into() },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        ThreadView::from_snapshot(ThreadSnapshot {
            seq: Seq(1),
            thread,
            runs: Vec::new(),
            items: vec![item("a", 0), item("b", 1), item("c", 2)],
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
            log: None,
        })
    }

    fn record(seq: u64, event: Event) -> EventRecord {
        EventRecord {
            seq: Seq(seq),
            at: 0,
            event,
        }
    }

    fn queued(id: &str) -> QueuedMessage {
        QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            id: id.into(),
            text: id.into(),
            attachments: Vec::new(),
            error: None,
            returned: false,
            maybe_received: false,
            item: None,
        }
    }

    #[test]
    fn the_queue_follows_its_events_in_order() {
        let mut view = view();
        let mut seq = 1;
        let mut apply = |view: &mut ThreadView, event| {
            seq += 1;
            view.apply(&record(seq, event));
        };
        for id in ["x", "y", "z"] {
            apply(
                &mut view,
                Event::QueueAdded {
                    thread: "t1".into(),
                    message: queued(id),
                },
            );
        }
        apply(
            &mut view,
            Event::QueueMoved {
                thread: "t1".into(),
                id: "z".into(),
                to: 0,
            },
        );
        apply(
            &mut view,
            Event::QueueUpdated {
                thread: "t1".into(),
                id: "x".into(),
                text: "x2".into(),
            },
        );
        apply(
            &mut view,
            Event::QueueRemoved {
                thread: "t1".into(),
                id: "y".into(),
            },
        );
        let texts: Vec<&str> = view.queue.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["z", "x2"]);
    }

    #[test]
    fn a_rewind_drops_the_tail_and_usage_and_model_land() {
        let mut view = view();
        view.apply(&record(
            2,
            Event::ItemsRemoved {
                thread: "t1".into(),
                ordinal: 1,
            },
        ));
        assert_eq!(view.items.len(), 1);
        view.apply(&record(
            3,
            Event::ThreadUsage {
                thread: "t1".into(),
                usage: Usage {
                    context_tokens: 42,
                    context_window: None,
                },
            },
        ));
        view.apply(&record(
            4,
            Event::ThreadConfigured {
                thread: "t1".into(),
                model: Some("opencode/flash".into()),
                variant: Some("high".into()),
            },
        ));
        assert_eq!(view.usage.map(|u| u.context_tokens), Some(42));
        assert_eq!(view.thread.variant.as_deref(), Some("high"));
        view.apply(&record(
            5,
            Event::ThreadSessionStarted {
                thread: "t1".into(),
                ordinal: 9,
            },
        ));
        assert_eq!(view.session_from, Some(9));
    }

    #[test]
    fn a_failed_queued_message_shows_why_until_it_is_edited() {
        let mut view = view();
        view.apply(&record(
            2,
            Event::QueueAdded {
                thread: "t1".into(),
                message: queued("x"),
            },
        ));
        view.apply(&record(
            3,
            Event::QueueFailed {
                thread: "t1".into(),
                id: "x".into(),
                message: "notes.txt doesn't exist in the project".into(),
            },
        ));
        assert!(view.queue[0].error.is_some());
        view.apply(&record(
            4,
            Event::QueueUpdated {
                thread: "t1".into(),
                id: "x".into(),
                text: "fixed".into(),
            },
        ));
        assert_eq!(view.queue[0].error, None);
    }

    /// Regression: every failure read "Not delivered", and Discard made the
    /// message look delivered, offering "Edit from here" for one the agent never had.
    #[test]
    fn an_undelivered_message_says_whether_the_agent_may_have_it() {
        let mut view = view();
        let failed = |item: &str, refused| Event::DeliveryFailed {
            thread: "t1".into(),
            item: item.into(),
            error: "connection reset".into(),
            refused,
        };
        let state = |view: &ThreadView, item: &str| {
            view.undelivered
                .iter()
                .find(|u| u.item.as_str() == item)
                .map(|u| u.state)
        };
        view.apply(&record(2, failed("a", true)));
        view.apply(&record(3, failed("b", false)));
        assert_eq!(state(&view, "a"), Some(DeliveryState::Refused));
        assert_eq!(state(&view, "b"), Some(DeliveryState::Unconfirmed));
        let discard = |item: &str| Event::DeliveryDiscarded {
            thread: "t1".into(),
            item: item.into(),
        };
        view.apply(&record(4, discard("a")));
        view.apply(&record(5, discard("b")));
        assert_eq!(
            state(&view, "a"),
            Some(DeliveryState::Discarded {
                maybe_received: false
            })
        );
        assert_eq!(
            state(&view, "b"),
            Some(DeliveryState::Discarded { maybe_received: true })
        );
        view.apply(&record(6, failed("c", false)));
        view.apply(&record(
            7,
            Event::DeliveryRetrying {
                thread: "t1".into(),
                item: "c".into(),
            },
        ));
        assert_eq!(state(&view, "c"), None, "a retry is on its way again");
        view.apply(&record(8, failed("c", true)));
        view.apply(&record(
            9,
            Event::ThreadSessionStarted {
                thread: "t1".into(),
                ordinal: 3,
            },
        ));
        assert_eq!(
            state(&view, "c"),
            Some(DeliveryState::Discarded {
                maybe_received: false
            }),
            "a new session won't be sent what the old one never had"
        );
        view.apply(&record(
            10,
            Event::DeliveryCleared {
                thread: "t1".into(),
                item: "c".into(),
            },
        ));
        assert_eq!(state(&view, "c"), None);
    }

    /// A message back in the queue keeps its transcript item. Removed, it
    /// stays there discarded if it may have arrived, and goes if it never did.
    #[test]
    fn a_returned_message_keeps_its_item_and_removing_it_says_what_is_known() {
        let mut view = view();
        view.apply(&record(
            2,
            Event::QueueAdded {
                thread: "t1".into(),
                message: queued("later"),
            },
        ));
        let mut maybe = queued("maybe");
        maybe.returned = true;
        maybe.maybe_received = true;
        maybe.item = Some("b".into());
        let mut never = queued("never");
        never.returned = true;
        never.item = Some("c".into());
        for (seq, message) in [(3, never), (4, maybe)] {
            view.apply(&record(
                seq,
                Event::QueueReturned {
                    thread: "t1".into(),
                    message,
                },
            ));
        }
        let queue: Vec<&str> = view.queue.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(queue, ["maybe", "never", "later"]);
        assert_eq!(view.items.len(), 3, "the items stay");

        view.apply(&record(
            5,
            Event::DeliveryDiscarded {
                thread: "t1".into(),
                item: "b".into(),
            },
        ));
        view.apply(&record(
            6,
            Event::QueueRemoved {
                thread: "t1".into(),
                id: "maybe".into(),
            },
        ));
        assert_eq!(
            view.undelivered
                .iter()
                .map(|u| (u.item.as_str(), u.state))
                .collect::<Vec<_>>(),
            [("b", DeliveryState::Discarded { maybe_received: true })]
        );
        view.apply(&record(
            7,
            Event::QueueRemoved {
                thread: "t1".into(),
                id: "never".into(),
            },
        ));
        view.apply(&record(
            8,
            Event::ItemWithdrawn {
                thread: "t1".into(),
                item: "c".into(),
            },
        ));
        let items: Vec<&str> = view.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(items, ["a", "b"]);
    }

    /// A rewind past a returned message's item leaves an ordinary queued
    /// message, as the satellite's store does.
    #[test]
    fn a_rewind_past_a_returned_message_unlinks_its_queue_entry() {
        let mut view = view();
        let mut back = queued("back");
        back.returned = true;
        back.maybe_received = true;
        back.item = Some("c".into());
        view.apply(&record(
            2,
            Event::QueueReturned {
                thread: "t1".into(),
                message: back,
            },
        ));
        view.apply(&record(
            3,
            Event::ItemsRemoved {
                thread: "t1".into(),
                ordinal: 1,
            },
        ));
        assert_eq!(view.items.len(), 1);
        assert_eq!(view.queue.len(), 1);
        assert!(view.queue[0].item.is_none() && !view.queue[0].maybe_received);
    }
}
