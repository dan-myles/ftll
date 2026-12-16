//! Shortcuts, as design v3 draws them on the card.
//!
//! - mod+shift+A opens or closes the runtime mode picker; while it is open, 1 to 4 pick a mode.
//! - On the oldest waiting approval in the open thread: ↵ confirms the displayed scope,
//!   ⇧↵ always allows in this thread, esc denies.
//! - On the oldest waiting question: ↑ and ↓ move through its options, ↵ picks the highlighted
//!   one, and ↵ with nothing highlighted submits.
//!
//! Card keys apply only while the composer is empty and has focus, or nothing has focus. With
//! text in the composer, ↵ sends as usual; in a question's own field, ↵ submits its answers.
//! mod+digits are never the card's: they jump threads, as in the sidebar.

use ftll_protocol::{ApprovalDecision, RuntimeMode, TurnItemBody};
use rune::{Key, KeyEvent, Tx};

use crate::app::State;
use crate::theme::parts::Keys;

/// The card keys the buttons show, which take no modifier but shift.
pub const ONCE: Keys = Keys::Return;
pub const ALWAYS: Keys = Keys::ShiftReturn;
pub const DENY: Keys = Keys::Text("esc");

/// The composer field's key; card keys work from it while it is empty.
const COMPOSER: &str = "composer-input";

fn digit(key: &Key) -> Option<usize> {
    let Key::Text(text) = key else {
        return None;
    };
    let mut chars = text.chars();
    let c = chars.next().filter(|_| chars.next().is_none())?;
    c.to_digit(10).map(|d| d as usize).filter(|d| *d > 0)
}

/// Handles a key for approvals and modes; true when it was one of theirs.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // Sheets own keys before the card beneath them. Return must never
    // answer a waiting request behind the prompt or the trust choice.
    if s.approvals.trust.is_some() {
        if ev.key == Key::Escape {
            s.cancel_trust();
            return true;
        }
        return false;
    }
    if matches!(s.prompt_link, Some(crate::prompt_links::Pending::Review { .. })) {
        if ev.key == Key::Escape {
            s.cancel_prompt();
            return true;
        }
        if ev.key == Key::Enter && ev.mods == Default::default() && tx.focused() != Some("prompt-cancel") {
            s.open_prompt_draft();
            return true;
        }
        return false;
    }
    if ev.mods.cmd && ev.mods.shift && ev.key == Key::Command('a') {
        s.toggle_mode_picker();
        return true;
    }
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.logo;
    if s.approvals.picker_open {
        if !plain {
            return false;
        }
        if ev.key == Key::Escape {
            s.approvals.picker_open = false;
            return true;
        }
        if let Some(mode) = digit(&ev.key).and_then(|d| RuntimeMode::ALL.get(d - 1)) {
            s.set_runtime_mode(*mode);
            return true;
        }
        return false;
    }
    if !plain || !card_keys_apply(s, tx) {
        return false;
    }
    let Some(item) = s.pending().next() else {
        return false;
    };
    match item.body.clone() {
        TurnItemBody::ApprovalRequest { approval, always, .. } => {
            if let Some(entry) = s.queue_request(&approval) {
                if ev.key != Key::Enter || ev.mods.shift {
                    return false;
                }
                s.confirm_permission(&entry, &approval);
                return true;
            }
            let decision = match (&ev.key, ev.mods.shift) {
                (Key::Enter, false) if s.approvals.remember.as_deref() == Some(item) => {
                    ApprovalDecision::Always
                }
                (Key::Enter, false) => ApprovalDecision::Once,
                (Key::Enter, true) if !always.is_empty() => ApprovalDecision::Always,
                (Key::Escape, false) => ApprovalDecision::Reject,
                _ => return false,
            };
            s.respond_approval(approval, decision);
            true
        }
        TurnItemBody::UserInputRequest {
            request, questions, ..
        } => match (&ev.key, ev.mods.shift) {
            (Key::Up, false) => s.move_highlight(&request, &questions, false),
            (Key::Down, false) => s.move_highlight(&request, &questions, true),
            (Key::Enter, false) => {
                if !s.pick_highlighted(&request, &questions) {
                    s.submit_answers(request);
                }
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// Whether bare keys can go to the waiting card: the composer is empty and focused, or nothing
/// is, and no find bar, zoomed image or git picker, menu or dialog wants the key.
fn card_keys_apply(s: &State, tx: &Tx) -> bool {
    let composer = match tx.focused() {
        None => true,
        Some(key) => key == COMPOSER,
    };
    composer
        && s.composer.draft.text.trim().is_empty()
        && s.transcript.find.is_none()
        && s.transcript.zoomed.is_none()
        // git: its picker, menus and remove dialog take esc and the arrows.
        && s.git.picker.is_none()
        && s.git.menu.is_none()
        && s.git.remove.is_none()
}
