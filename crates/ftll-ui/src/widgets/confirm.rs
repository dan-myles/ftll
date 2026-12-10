//! A modal question with Cancel and one destructive answer: `Float` glass over the scrim.

use rune::{El, Tx, col, el, row};

use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Theme, glass, size, space, text};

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
        glass::float(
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
                    row()
                        .w_full()
                        .pt(space::X3)
                        .gap(space::X2)
                        .justify_end()
                        .child(
                            theme::button_keys(
                                th,
                                &format!("{key}-cancel"),
                                "Cancel",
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
    let panel = content.map(|content| {
        glass::float(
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
