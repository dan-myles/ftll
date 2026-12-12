//! Quit-hold, after T3 Code's: ⌘Q quits only when pressed twice or held. The first press says
//! so at the foot of the window; a second within [`AGAIN`] seconds quits. Held, the key repeats,
//! which is a second press. Quit from the menu with the mouse or from the Dock quits at once, as
//! does logging out.

use crate::i18n::Translate;
use std::time::Duration;

use rune::{El, QuitReason, QuitResponse, Tx, row};

use crate::app::State;
use crate::theme::{Theme, glass, motion, space, text};

/// Seconds the second press has.
pub const AGAIN: f64 = 1.5;

#[derive(Debug, Default)]
pub struct QuitHold {
    /// When the first press came, while the second still can.
    armed: Option<f64>,
    /// ⌘ is down: a quit request now came from the keyboard.
    pub cmd_held: bool,
}

impl QuitHold {
    /// A press of the quit keys at `now`. True when this one quits.
    pub fn press(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.armed.is_some_and(|at| now - at <= AGAIN) {
            self.armed = None;
            return true;
        }
        self.armed = Some(now);
        tx.wake_after(Duration::from_secs_f64(AGAIN));
        false
    }

    /// Whether the hint shows.
    pub fn hinting(&self) -> bool {
        self.armed.is_some()
    }

    /// Drops the hint once the second press can no longer come. True when it changed.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        match self.armed {
            Some(at) if now - at > AGAIN => {
                self.armed = None;
                true
            }
            Some(at) => {
                tx.wake_after(Duration::from_secs_f64((AGAIN - (now - at)).max(0.0) + 0.01));
                false
            }
            None => false,
        }
    }
}

/// macOS asks before the app quits. ⌘Q held (⌘ is down) goes through quit-hold; the menu, the
/// Dock and the end of a session quit.
pub fn on_quit_request(s: &mut State, reason: QuitReason, tx: &mut Tx) -> QuitResponse {
    let keyboard = tx.mods().cmd || s.keys.quit.cmd_held;
    if reason != QuitReason::User || !keyboard {
        return QuitResponse::Quit;
    }
    let now = s.keys.now;
    if s.keys.quit.press(now, tx) {
        QuitResponse::Quit
    } else {
        QuitResponse::Defer
    }
}

/// Tracks ⌘, so a quit request knows it came from the keyboard.
pub fn on_modifiers(s: &mut State, mods: rune::Mods, tx: &mut Tx) {
    s.keys.quit.cmd_held = mods.cmd;
    tx.live_only();
}

/// The hint at the foot of the window while a second press can quit.
pub fn hint(s: &State, th: &Theme) -> Option<El> {
    if !s.keys.quit.hinting() {
        return None;
    }
    let keys = s.keys.label(super::actions::QUIT).unwrap_or_else(|| "⌘Q".into());
    let line = glass::toast(
        th,
        row()
            .key("quit-hint")
            .role("status")
            .label(th.tr("Quit"))
            .px(space::X4)
            .py(space::X3)
            .center_y()
            .child(
                text::line(
                    th,
                    localized!(
                        th,
                        "Press {keys} again to quit",
                        "Pulsa {keys} otra vez para salir"
                    ),
                    text::UI,
                )
                .color(th.ink),
            ),
    );
    Some(
        row()
            .key("quit-hint-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .items_end()
            .justify_center()
            .pb(space::X6)
            .child(motion::rise(line)),
    )
}
