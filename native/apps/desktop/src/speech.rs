//! N2: read aloud and dictation with macOS's own speech, for `ftll_ui::speech`. The synthesizer
//! lives on the main thread, where AppKit wants it and where the app's handlers run; a call from
//! anywhere else does nothing. Dictation is the Edit menu's Start Dictation, the same item a
//! person would pick, so it goes to the field that has focus.
//!
//! `NSSpeechSynthesizer` is deprecated in favour of AVFoundation's `AVSpeechSynthesizer`, but
//! every binding of the latter is `unsafe` and the workspace forbids unsafe code; the old
//! synthesizer still speaks with the system's voice, through safe bindings.
#![allow(
    deprecated,
    reason = "`AVSpeechSynthesizer`'s bindings are all `unsafe`, and the workspace forbids unsafe code"
)]

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSSpeechBoundary, NSSpeechSynthesizer};
use objc2_foundation::NSString;

thread_local! {
    static SYNTH: OnceCell<Retained<NSSpeechSynthesizer>> = const { OnceCell::new() };
}

pub struct MacSpeech;

fn with_synth<R>(f: impl FnOnce(&NSSpeechSynthesizer) -> R) -> Option<R> {
    MainThreadMarker::new()?;
    Some(SYNTH.with(|cell| f(cell.get_or_init(NSSpeechSynthesizer::new))))
}

/// The menu item whose action is Start Dictation, as its menu and index, searched through the
/// main menu's submenus.
fn dictation_item(menu: &NSMenu) -> Option<(Retained<NSMenu>, isize)> {
    for i in 0..menu.numberOfItems() {
        let Some(item) = menu.itemAtIndex(i) else { continue };
        if item.action() == Some(sel!(startDictation:)) {
            return Some((menu.retain(), i));
        }
        if let Some(found) = item.submenu().and_then(|sub| dictation_item(&sub)) {
            return Some(found);
        }
    }
    None
}

impl ftll_ui::speech::Speech for MacSpeech {
    fn speak(&self, text: &str) {
        with_synth(|synth| {
            synth.stopSpeaking();
            synth.startSpeakingString(&NSString::from_str(text));
        });
    }

    fn rate(&self) -> f32 {
        with_synth(|synth| synth.rate()).unwrap_or(0.)
    }

    fn set_rate(&self, words_per_minute: f32) {
        with_synth(|synth| synth.setRate(words_per_minute));
    }

    fn pause(&self, paused: bool) {
        with_synth(|synth| {
            if paused {
                synth.pauseSpeakingAtBoundary(NSSpeechBoundary::ImmediateBoundary);
            } else {
                synth.continueSpeaking();
            }
        });
    }

    fn stop(&self) {
        with_synth(|synth| synth.stopSpeaking());
    }

    fn speaking(&self) -> bool {
        with_synth(|synth| synth.isSpeaking()).unwrap_or(false)
    }

    fn dictate(&self) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let menu = NSApplication::sharedApplication(mtm).mainMenu();
        if let Some((menu, index)) = menu.as_deref().and_then(dictation_item) {
            menu.performActionForItemAtIndex(index);
        }
    }
}
