//! Construct mode's own window, after Paper's Construct studies (`construct-mode/overnight`, 01):
//! the canvas edge to edge under the traffic lights, and over it only floating pieces: the
//! window controls and the mode rail Code mode shares (`ftll_design::window::traffic_lights`,
//! `sidebar::rail`), and a small control for pause and the overview. No title bar and no header
//! strip.

use ftll_design::theme::code;
use ftll_protocol::chief as wire;
use rune::{El, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, icon, space};

/// The control's inset from the window's top right corner, level with the traffic lights' pill.
const EDGE: f32 = 20.0;
const TOP: f32 = 7.0;
/// The control's height, the traffic lights' pill's.
const PILL: f32 = 36.0;
/// What the canvas keeps clear along its top for the control: its band and a gap.
pub(crate) const TOP_CLEAR: f32 = TOP + PILL + space::X4;

/// The window in Construct mode: `main` (the canvas and its chat) fills it, the floating pieces
/// and `overlays` above.
pub(crate) fn view(s: &State, th: &Theme, main: El, overlays: Vec<El>) -> El {
    el().key("window")
        .w_full()
        .h_full()
        .fill(th.base)
        .child(main.w_full().h_full())
        .child(crate::sidebar::rail_chrome(s, th))
        .children(controls(s, th))
        .children(overlays)
        .child(ftll_design::window::traffic_lights(th))
}

/// Pause (or Resume) and the overview's toggle, in a pill at the top right.
fn controls(s: &State, th: &Theme) -> Option<El> {
    if s.chief.opening {
        return None;
    }
    let paused = s.chief_paused();
    let panel = s.chief.compact_panel;
    let pause = if paused {
        theme::button(th, "chief-resume", th.tr("Resume"), Tone::Primary)
            .on_press(|s: &mut State| s.control_chief(wire::Command::Resume))
    } else {
        theme::button(th, "chief-pause", th.tr("Pause"), Tone::Quiet).on_press(State::pause_chief)
    };
    let toggle = parts::icon_button_at(
        th,
        &icon::PANEL_RIGHT,
        if panel {
            th.tr("Hide overview")
        } else {
            th.tr("Show overview")
        },
        PILL - 2.0 * 4.0,
    )
    .key("chief-panel")
    .expanded(panel)
    .on_press(|s: &mut State| s.chief.compact_panel = !s.chief.compact_panel);
    let pill = row()
        .key("construct-controls")
        .h(PILL)
        .pl(space::X2)
        .pr(4.0)
        .gap(space::X1)
        .center_y()
        .child(pause)
        .child(toggle);
    // Over the overview, the control sits on its left edge.
    let right = EDGE + if panel { super::view::INSPECTOR } else { 0.0 };
    Some(code::frost(
        th,
        pill.pin(None, Some(TOP), Some(right), None),
        true,
    ))
}
