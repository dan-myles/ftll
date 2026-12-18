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
