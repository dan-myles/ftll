//! A modal question with Cancel and one destructive answer: `Float` glass over the scrim.

use crate::i18n::Translate;
use ftll_design::theme::brand::palette;
use rune::{El, ScrollSpec, Tx, col, el, row};

use crate::theme::parts::{self, Keys, Tone};
use crate::theme::{self, Theme, glass, icon, motion, size, space, text};

/// The question a [`confirm`] asks, while one is asked.
pub struct Question<'a, S> {
    pub title: &'a str,
    pub body: &'a str,
    /// The destructive answer's label and what it does.
    pub yes: (&'a str, fn(&mut S)),
    pub no: fn(&mut S),
}

/// The confirm layer `key`, always mounted so its glass leaves with its blur: `question` while
/// one is asked, `None` otherwise. `yes` is keyed `{key}-yes`; Cancel (`{key}-cancel`), Escape
/// or a press outside run `no`. `glass_key` keys the glass for the window's blur, and `mounted`
/// runs as it mounts: admit it there.
pub fn confirm<S: 'static>(
    th: &Theme,
    key: &str,
    glass_key: &str,
    question: Option<Question<'_, S>>,
    mounted: fn(&mut S),
) -> El {
    let panel = question.map(|q| {
        let no = q.no;
        glass::sheet(
            th,
            el().key(glass_key.to_owned())
                .on_mount(move |s: &mut S, _: &mut Tx| mounted(s)),
        )
        .child(
            col()
                .key(key)
                .role("dialog")
                .label(q.title.to_owned())
                .w(size::DIALOG)
                .padding(space::X6)
                .gap(space::X3)
                .modal(true, no)
                .child(text::para(th, q.title, text::TITLE).color(th.ink))
                .child(text::para(th, q.body, text::READ).color(th.ink2))
                .child(
                    parts::sheet_actions(th)
                        .child(
                            theme::button_keys(
                                th,
                                &format!("{key}-cancel"),
                                th.tr("Cancel"),
                                Tone::Quiet,
                                Keys::Text("esc"),
                            )
                            .on_press(no),
                        )
                        .child(
                            theme::button(th, &format!("{key}-yes"), q.yes.0, Tone::Secondary)
                                .on_press(q.yes.1),
                        ),
                ),
        )
    });
    glass::float_layer(th, key, panel, |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
    .raise()
}

/// A modal sheet `key` on the same `Float` glass and scrim as [`confirm`], holding `content`
/// while open (`None` otherwise, so the glass leaves with its blur). Escape or a press outside
/// runs `close`; `mounted` admits the glass as it mounts.
pub fn sheet<S: 'static>(
    th: &Theme,
    key: &str,
    glass_key: &str,
    content: Option<El>,
    close: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    sheet_with(th, key, glass_key, content, close, mounted, glass::sheet)
}

/// Keep focus, admission and dismissal identical for each sheet treatment.
pub fn sheet_with<S: 'static>(
    th: &Theme,
    key: &str,
    glass_key: &str,
    content: Option<El>,
    close: fn(&mut S),
    mounted: fn(&mut S),
    surface: fn(&Theme, El) -> El,
) -> El {
    let panel = content.map(|content| {
        surface(
            th,
            el().key(glass_key.to_owned())
                .on_mount(move |s: &mut S, _: &mut Tx| mounted(s)),
        )
        .child(
            col()
                .key(format!("{key}-panel"))
                .padding(space::X6)
                .modal(true, close)
                .child(content),
        )
    });
    glass::float_layer(th, key, panel, |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
    .raise()
}

/// Keep the backing opaque over transcript text. Wipe back to the edge it
/// came from, with less than one line of ink beneath the soft edge.
fn opaque(th: &Theme, panel: El, mut enter: rune::Transition, edge: rune::Edge) -> El {
    if th.reduced_motion {
        return panel.transition(rune::Transition::none()).instant_entrances();
    }
    enter.insertion.opacity = 1.0;
    let mut exit = rune::Transition::reveal(edge).fade_last(0.05);
    if let Some(edge) = &mut exit.removal.reveal {
        edge.feather = space::X1;
    }
    panel
        .transition(rune::Transition::asymmetric(enter, exit))
        .transition_motion(motion::FLOAT_IN, motion::EXIT)
        // An interrupted entrance otherwise resets the exit fade to linear,
        // bringing the transcript through the panel as the wipe reverses.
        .transition_opacity_motion(rune::Anim::INSTANT, motion::EXIT)
}

/// Keep result rows behind a picker covered while it opens and closes.
pub fn below_picker(th: &Theme, panel: El) -> El {
    opaque(th, panel, motion::float_in(th), rune::Edge::Top)
}

/// Rise through half the gap above the composer without ever covering it.
pub fn above_composer(th: &Theme, panel: El) -> El {
    opaque(
        th,
        panel,
        rune::Transition::offset(0., space::X1),
        rune::Edge::Bottom,
    )
}

/// A sheet of text over another list. Keep the backing solid from its first
/// frame and wipe it shut on dismissal. Keep this layer mounted when empty
/// so an entering parent never fades both sets of words together.
pub fn solid_sheet<S: 'static>(
    th: &Theme,
    key: &str,
    panel_key: &'static str,
    view: impl FnOnce(&Theme) -> Option<El>,
    close: fn(&mut S),
) -> El {
    text_sheet(&th.solid(true), key, panel_key, view, close, |_| {})
}

/// Keep text legible as the sheet rises. The scrim fades independently and
/// the glass keeps its own backdrop until the last frame of the wipe.
pub fn text_sheet<S: 'static>(
    th: &Theme,
    key: &str,
    panel_key: &'static str,
    view: impl FnOnce(&Theme) -> Option<El>,
    close: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    text_sheet_with(th, key, panel_key, view(th), close, mounted, glass::sheet)
}

pub(crate) fn text_sheet_with<S: 'static>(
    th: &Theme,
    key: &str,
    panel_key: &'static str,
    content: Option<El>,
    close: fn(&mut S),
    mounted: fn(&mut S),
    surface: fn(&Theme, El) -> El,
) -> El {
    let panel = content.map(|content| {
        let panel = surface(
            th,
            el().key(panel_key)
                .on_mount(move |s: &mut S, _: &mut Tx| mounted(s)),
        );
        let mut rise = motion::float_in(th);
        rise.insertion.offset.y = space::X2;
        let panel = opaque(th, panel, rise, rune::Edge::Top);
        panel.child(
            col()
                .key(format!("{key}-body"))
                .padding(space::X6)
                .modal(true, close)
                .child(content),
        )
    });
    modal_layer(th, key, panel)
}

/// Keep a dismissed modal's scrim alive for the exit, but let the wheel reach the page underneath.
pub(crate) fn modal_layer(th: &Theme, key: &str, panel: Option<El>) -> El {
    let scrim = panel.is_some().then(|| {
        el().key(format!("{key}-scrim"))
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .fill(th.scrim)
            .transition_motion(motion::FLOAT_IN, motion::EXIT)
    });
    // An empty raised layer intercepts the wheel over the entire window.
    let layer = el().key(format!("{key}-layer")).absolute(0., 0.);
    let layer = if panel.is_some() { layer.raise() } else { layer };
    layer.w_full().h_full().center().children(scrim).children(panel)
}

pub(crate) struct FormSheet {
    pub key: &'static str,
    pub title: String,
    pub body: El,
    pub confirm: El,
    pub cancel: &'static str,
}

impl FormSheet {
    /// Keep the button's input key stable when the form changes its action.
    pub fn primary(
        th: &Theme,
        key: &'static str,
        label: String,
        enabled: bool,
        press: fn(&mut crate::app::State, &mut Tx),
    ) -> El {
        motion::words(th, row().key(format!("{key}-{label}"))).child(
            ftll_design::theme::onboarding::primary(th, label, enabled, true)
                .key(key)
                .on_press_tx(press),
        )
    }

    pub fn build<S: 'static>(
        self,
        th: &Theme,
        window: (f32, f32),
        dismiss: &'static str,
        close: fn(&mut S),
    ) -> El {
        col()
            .key(self.key)
            .role("dialog")
            .label(self.title.clone())
            .w((window.0 - 80.).min(552. - 2. * space::X6))
            .padding(space::X1)
            .gap(21.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X3)
                    .child(motion::words(
                        th,
                        text::clipped(th, self.title.clone(), text::IMAGE_TITLE)
                            .key(format!("{}-title-{}", self.key, self.title))
                            .color(th.ink)
                            .grow(1.)
                            .shrink(),
                    ))
                    .child(
                        parts::icon_button(th, &icon::X, th.tr("Close"))
                            .key(dismiss)
                            .on_press(close),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .max_h((window.1 - 215.).max(100.))
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(self.body),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_end()
                    .gap(9.)
                    .pt(18.)
                    .border_sides(glass::TOP, palette(th).border)
                    .child(
                        theme::button(th, self.cancel, th.tr("Cancel"), parts::Tone::Quiet).on_press(close),
                    )
                    .child(self.confirm),
            )
    }
}
