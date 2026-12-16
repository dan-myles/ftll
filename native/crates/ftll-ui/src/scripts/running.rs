//! The newest running script shares the existing terminal's screen. A press
//! opens that same pane with its full history, without starting another shell.

use crate::terminal::emulator::Ink;
use crate::terminal::session::Screen;
use ftll_design::theme::brand;
use rune::{El, Tx, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::machines;
use crate::theme::{self, Theme, glass, parts, size, space, text};

fn output(screen: &Screen) -> Vec<(String, bool)> {
    let mut lines = Vec::new();
    for row in screen.rows.iter().rev().filter(|r| !r.runs.is_empty()).take(3) {
        let mut line = String::new();
        let mut col = 0;
        for span in &row.runs {
            line.extend(std::iter::repeat_n(
                ' ',
                usize::from(span.col.saturating_sub(col)),
            ));
            line.push_str(&span.text);
            col = span.col + span.cols;
        }
        let green = row.runs.iter().all(|span| matches!(span.fg, Ink::Index(2 | 10)));
        lines.push((line, green));
    }
    lines.reverse();
    lines
}

pub(crate) fn view(s: &State, th: &Theme) -> Option<El> {
    let thread = s.selected.as_ref()?;
    let run = s.scripts.running(thread).max_by_key(|r| r.started_at)?;
    let p = brand::palette(th);
    let elapsed = s.sidebar.now().saturating_sub(run.started_at).max(0) / 1000;
    let time = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
    let machine = machines::thread::of_selected(s).map(|id| machines::name_of(s, &id));
    let detail = machine.map_or_else(|| time.clone(), |name| format!("{name} · {time}"));
    let owner = thread.clone();
    let selected = thread.clone();
    let id = run.script.clone();
    let terminal = run.terminal.clone();
    let header = row()
        .key("script-running")
        .w_full()
        .center_y()
        .gap(14.)
        .py(18.)
        .border_sides(glass::HORIZONTAL, p.border)
        .child(parts::lamp(th, parts::Lamp::Live, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, run.name.clone(), text::SCRIPT_TITLE).color(p.foreground))
                .child(text::clipped(th, detail, text::ACTIVITY).color(p.muted_foreground)),
        )
        .child(
            theme::button(th, "script-running-stop", th.tr("Stop"), parts::Tone::Secondary).on_press(
                move |s: &mut State| {
                    if s.selected.as_ref() == Some(&owner) {
                        s.stop_script(&id);
                    }
                },
            ),
        );
    let mut well = col()
        .key("script-output")
        .role("button")
        .hit()
        .focusable(true)
        .label(th.tr("Show its terminal"))
        .w_full()
        .py(14.)
        .px(space::X4)
        .gap(3.)
        .radius(brand::RADIUS_FIELD)
        .fill(p.well)
        .border(1., p.border)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            if s.selected.as_ref() == Some(&selected) {
                s.show_script(&terminal, tx);
            }
        });
    let screen = s
        .terminal
        .threads
        .get(thread)
        .and_then(|g| g.panes.values().find(|p| p.terminal == run.terminal))
        .map(|pane| &pane.session.screen);
    let label = screen
        .map(|screen| screen.label.as_str())
        .filter(|label| !label.is_empty());
    let command = label.map_or_else(
        || th.tr("Show its terminal").to_owned(),
        |label| format!("$ {label}"),
    );
    well = well.child(text::clipped(th, command, brand::CODE).color(p.muted_foreground));
    if let Some(screen) = screen {
        for (n, (line, green)) in output(screen).into_iter().enumerate() {
            well = well.child(
                text::clipped(th, line, brand::CODE)
                    .key(format!("script-line-{n}"))
                    .color(if green { p.live } else { p.foreground }),
            );
        }
    }
    Some(
        col()
            .key("script-progress")
            .w_full()
            .max_w(size::MEASURE)
            .gap(space::X4)
            .child(header)
            .child(well),
    )
}
