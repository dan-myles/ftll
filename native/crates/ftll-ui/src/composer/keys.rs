//! The composer in the one action registry (`crate::keys::actions`): its pickers, and sending a
//! follow-up as a queued message or a steer. ⌘K, the app menu and the
//! keybindings read them. Return and ⌘Return in the field stay the field's own.

use rune::Tx;

use super::prefs::FollowUp;
use crate::app::State;
use crate::keys::actions::{Action, Group};

/// Its actions' ids, stable for the keybindings file.
pub const MODEL: &str = "composer.pickModel";
pub const EFFORT: &str = "composer.pickEffort";
pub const QUEUE: &str = "composer.queue";
pub const STEER: &str = "composer.steer";
/// N2: the draft as an `ftll://new?prompt=…` link.
pub const PROMPT_LINK: &str = "composer.copyPromptLink";

/// Sends the draft as `follow_up` while the agent works, whichever one Return does.
fn send_as(s: &mut State, follow_up: FollowUp) {
    s.submit(s.composer.prefs.follow_up != follow_up);
}

/// The composer slice of [`crate::keys::actions::AREAS`].
pub const COMPOSER: &[Action] = &[
    Action {
        id: MODEL,
        title: "Choose a model",
        group: Group::Composer,
        keys: &["mod+shift+m"],
        when: Some("threadOpen"),
        palette: true,
        run: |s: &mut State, tx: &mut Tx| {
            s.open_model_picker();
            if s.composer.picker.is_some() {
                tx.focus("model-search", false);
            }
        },
    },
    Action {
        id: EFFORT,
        title: "Choose an effort",
        group: Group::Composer,
        keys: &["mod+shift+e"],
        when: Some("threadOpen"),
        palette: true,
        run: |s, _| s.open_effort_picker(),
    },
    Action {
        id: QUEUE,
        title: "Queue the message",
        group: Group::Composer,
        keys: &[],
        when: Some("threadRunning"),
        palette: true,
        run: |s, _| send_as(s, FollowUp::Queue),
    },
    Action {
        id: STEER,
        title: "Steer the agent with the message",
        group: Group::Composer,
        keys: &[],
        when: Some("threadRunning"),
        palette: true,
        run: |s, _| send_as(s, FollowUp::Steer),
    },
    Action {
        id: "composer.toggleSuggestions",
        title: "Toggle next prompt suggestions (uses model quota)",
        group: Group::Composer,
        keys: &[],
        when: None,
        palette: true,
        run: |s, _| s.toggle_suggestions(),
    },
    Action {
        id: "composer.sendBackground",
        title: "Send and start a new thread",
        group: Group::Composer,
        keys: &[],
        when: Some("threadOpen"),
        palette: true,
        run: |s, _| s.send_and_move(true),
    },
    Action {
        id: "composer.sendAndNextThread",
        title: "Send and go to the next thread",
        group: Group::Composer,
        keys: &[],
        when: Some("threadOpen"),
        palette: true,
        run: |s, _| s.send_and_move(false),
    },
    Action {
        id: "composer.compareModels",
        title: "Send to multiple models…",
        group: Group::Composer,
        keys: &[],
        when: Some("threadOpen"),
        palette: true,
        run: |s, tx| {
            s.open_comparison();
            if s.composer.compare.is_some() {
                tx.focus("model-search", false);
            }
        },
    },
    // N2: prompt links.
    Action {
        id: PROMPT_LINK,
        title: "Copy prompt link",
        group: Group::Composer,
        keys: &[],
        when: Some("threadOpen"),
        palette: true,
        run: |s: &mut State, tx: &mut Tx| s.copy_prompt_link(tx),
    },
];
