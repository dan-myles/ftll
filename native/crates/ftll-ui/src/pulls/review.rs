//! A verdict is a draft until Submit. Cancelling leaves the original comment intact.
use super::{
    Pulls,
    detail::{self, Button},
};
use crate::{
    app::State,
    i18n::Translate,
    theme::{Theme, glass, icon, motion, parts, radius, text},
};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::pulls::{Act, Verdict, View};
use rune::{El, TextEdit, Tx, col, el, row, text_input};

pub(super) struct Draft {
    pub verdict: Verdict,
    pub body: TextEdit,
    pub checking: Option<(ftll_protocol::RequestId, Act)>,
}

fn mine(p: &Pulls, page: &View) -> bool {
    page.me
        .as_ref()
        .or(p.me.as_ref())
        .zip(page.row.author.as_ref())
        .is_some_and(|(me, author)| me.eq_ignore_ascii_case(author))
}

pub(crate) fn toggle(s: &mut State, tx: &mut Tx) {
    if s.pulls.review.is_some() {
        close(s);
        return;
    }
    let p = &mut s.pulls;
    if p.busy() || !p.page.as_ref().is_some_and(|page| page.row.state.is_open()) {
        return;
    }
    p.act_error = None;
    p.review = Some(Draft {
        verdict: Verdict::Comment,
        body: TextEdit::new(&p.reply.text),
        checking: None,
    });
    tx.focus("pulls-review-body", false);
}

fn close(s: &mut State) {
    if s.pulls.acting.is_none() {
        s.pulls.review = None;
        s.pulls.act_error = None;
    }
}

fn submit(s: &mut State) {
    let p = &s.pulls;
    let (Some(draft), Some(page)) = (&p.review, &p.page) else {
        return;
    };
    if p.busy() || !page.row.state.is_open() || (draft.verdict != Verdict::Comment && mine(p, page)) {
        return;
    }
    let body = draft.body.text.to_string();
    if draft.verdict != Verdict::Approve && body.trim().is_empty() {
        s.pulls.act_error = Some(localized!(
            s,
            "Write a review before submitting.",
            "Escribe una revisión antes de enviarla."
        ));
        return;
    }
    let act = Act::Review {
        verdict: draft.verdict,
        body,
    };
    if let Some(why) = act.invalid() {
        s.pulls.act_error = Some(why);
        return;
    }
    // Keep the submitted text with the read. The Construct checks the live tip
    // again when it posts, but the review command has no expected-head field.
    s.pulls.act_error = None;
    s.pulls_read();
    if let Some(draft) = &mut s.pulls.review {
        draft.checking = s.pulls.viewing.clone().map(|id| (id, act));
    }
}

pub(super) fn checked(s: &mut State, act: Act) {
    let p = &s.pulls;
    let Some(page) = &p.page else { return };
    if mine(p, page)
        && !matches!(
            act,
            Act::Review {
                verdict: Verdict::Comment,
                ..
            }
        )
    {
        s.pulls.act_error = Some(localized!(
            s,
            "You can only comment on your own pull request.",
            "Solo puedes comentar en tu propia solicitud."
        ));
        return;
    }
    s.pulls_act(act);
}

pub(crate) fn heading(th: &Theme, key: &str, title: String, close: fn(&mut State)) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            text::para(th, title, text::IMAGE_TITLE)
                .color(th.ink)
                .grow(1.)
                .shrink(),
        )
        .child(
            parts::icon_button(th, &icon::X, th.tr("Close"))
                .key(key.to_owned())
                .on_press(close),
        )
}

pub(crate) fn field(
    th: &Theme,
    label: String,
    key: &str,
    draft: &TextEdit,
    seat: fn(&mut State) -> &mut TextEdit,
) -> El {
    let colors = palette(th);
    col()
        .w_full()
        .gap(8.)
        .child(text::line(th, label.clone(), brand::geist(14., 500., 21.)).color(colors.foreground))
        .child(
            text_input(draft, th.text(brand::geist(15., 400., 23.)))
                .key(key.to_owned())
                .label(label)
                .w_full()
                .min_h(100.)
                .max_h(164.)
                .px(14.)
                .py(11.)
                .radius(brand::RADIUS_FIELD)
                .fill(colors.well)
                .border(1., colors.input)
                .color(colors.foreground)
                .on_edit(seat),
        )
}

fn option(th: &Theme, draft: &Draft, verdict: Verdict, held: bool) -> El {
    let (key, label) = match verdict {
        Verdict::Comment => ("pulls-review-comment", th.tr("Comment")),
        Verdict::Approve => ("pulls-approve", th.tr("Approve")),
        Verdict::RequestChanges => ("pulls-request-changes", th.tr("Request changes")),
    };
    let selected = draft.verdict == verdict;
    let p = palette(th);
    let item = row()
        .key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .focusable(true)
        .hit()
        .w_full()
        .gap(12.)
        .center_y()
        .px(15.)
        .py(14.)
        .radius(brand::RADIUS_FIELD)
        .border(1., if selected { p.muted_foreground } else { p.border })
        .child(
            el().size(16., 16.)
                .radius(radius::pill(16.))
                .border(1., p.muted_foreground)
                .center()
                .children(selected.then(|| el().size(8., 8.).radius(radius::pill(8.)).fill(p.foreground))),
        )
        .child(text::line(th, label, text::HOME_ROW).color(p.foreground))
        .disabled(held)
        .on_press(move |s: &mut State| {
            if !s.pulls.busy()
                && let Some(d) = s.pulls.review.as_mut()
            {
                d.verdict = verdict;
                s.pulls.act_error = None;
            }
        });
    motion::hover(if selected { item.fill(p.card) } else { item }, p.accent)
}

pub(crate) fn sheet(s: &State, th: &Theme) -> Option<El> {
    const GLASS: &str = "pulls-review-glass";
    let p = &s.pulls;
    if p.review.is_none() && s.appearance.blur.holder() != Some(GLASS) {
        return None;
    }
    let th = &glass::admitted(th, p.review_glass);
    let panel = p.review.as_ref().zip(p.page.as_ref()).map(|(draft, page)| {
        let title = localized!(th, "Review changes", "Revisar cambios");
        let held = p.busy();
        let body = col()
            .key("pulls-review-sheet")
            .role("dialog")
            .label(title.clone())
            .modal(true, close)
            .w(576.)
            .padding(28.)
            .gap(21.)
            .child(heading(th, "pulls-review-close", title, close))
            .child(
                col()
                    .role("radiogroup")
                    .label(th.tr("Review"))
                    .gap(5.)
                    .w_full()
                    .children(
                        [Verdict::Comment, Verdict::Approve, Verdict::RequestChanges]
                            .into_iter()
                            .filter(|v| *v == Verdict::Comment || !mine(p, page))
                            .map(|v| option(th, draft, v, held)),
                    ),
            )
            .child(
                field(
                    th,
                    th.tr("Review").into(),
                    "pulls-review-body",
                    &draft.body,
                    |s| match &mut s.pulls.review {
                        Some(draft) => &mut draft.body,
                        None => &mut s.git.scratch,
                    },
                )
                .disabled(held),
            )
            .children(p.act_error.as_ref().map(|why| {
                text::para(th, why, text::TURN_DETAIL)
                    .key("pulls-review-error")
                    .color(palette(th).destructive)
            }))
            .child(
                detail::footer(th)
                    .child(el().grow(1.))
                    .child(
                        detail::control(th, "pulls-review-cancel", th.tr("Cancel").into(), Button::Quiet)
                            .disabled(held)
                            .on_press(close),
                    )
                    .child(
                        detail::control(
                            th,
                            "pulls-submit-review",
                            localized!(th, "Submit review", "Enviar revisión"),
                            Button::Default,
                        )
                        .disabled(held)
                        .on_press(submit),
                    ),
            );
        glass::dialog(
            th,
            el().key(GLASS).on_mount(|s: &mut State, _| {
                glass::BlurSlot::admit(s, GLASS, |s| (&mut s.appearance.blur, &mut s.pulls.review_glass));
            }),
        )
        .child(body)
    });
    Some(
        glass::float_layer(th, "pulls-review", panel, |place| {
            place.absolute(0., 0.).w_full().h_full().center()
        })
        .raise(),
    )
}
