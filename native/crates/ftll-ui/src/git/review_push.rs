//! The same outgoing refs and commit details in a push sheet and an Inbox decision.
use super::actions::Sheet;
use super::workspace::footer;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass,
    parts::{Keys, Tone},
    text,
};
use ftll_design::theme::brand;
use ftll_protocol::git::PushPreview;
use rune::{El, col, el, row};

pub(crate) fn push_label(th: &Theme, count: u32) -> String {
    match count {
        0 => localized!(th, "Push branch", "Subir rama"),
        1 => localized!(th, "Push 1 commit", "Subir 1 commit"),
        n => localized!(th, "Push {n} commits", "Subir {n} commits"),
    }
}

pub(crate) fn outgoing(th: &Theme, preview: &PushPreview, show_commits: bool) -> El {
    let p = brand::palette(th);
    let mut list = col().w_full().key("push-facts");
    for (name, value) in [
        (localized!(th, "From", "Desde"), preview.source.clone()),
        (localized!(th, "To", "Hasta"), preview.destination.clone()),
        (localized!(th, "Commits", "Commits"), preview.count.to_string()),
        (
            localized!(th, "Changed files", "Archivos modificados"),
            preview.files.to_string(),
        ),
    ] {
        list = list.child(
            row()
                .w_full()
                .gap(12.)
                .h(46.)
                .center_y()
                .border_sides(glass::TOP, p.border)
                .child(text::line(th, name, text::ACTIVITY).color(p.muted_foreground))
                .child(el().grow(1.))
                .child(text::clipped(th, value, brand::CODE).color(p.foreground).shrink()),
        );
    }
    if !show_commits {
        return list;
    }
    let mut commits = col().w_full();
    for (i, commit) in preview.commits.iter().enumerate() {
        commits = commits.child(
            row()
                .key(format!("push-commit-{i}"))
                .w_full()
                .h(70.)
                .gap(13.)
                .center_y()
                .border_sides(glass::TOP, p.border)
                .child(
                    col()
                        .gap(3.)
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .child(text::clipped(th, &commit.subject, text::TURN_TITLE).color(p.foreground))
                        .child(
                            text::clipped(
                                th,
                                format!("{} · {}", commit.short, commit.author),
                                text::TURN_DETAIL,
                            )
                            .color(p.muted_foreground),
                        ),
                )
                .child(text::line(th, format!("+{}", commit.additions), brand::CODE).color(p.live))
                .child(text::line(th, format!("−{}", commit.deletions), brand::CODE).color(p.destructive)),
        );
    }
    let more = (preview.count as usize).saturating_sub(preview.commits.len());
    if more > 0 {
        commits = commits.child(
            text::para(
                th,
                localized!(th, "{more} earlier commits", "{more} commits anteriores"),
                text::ACTIVITY,
            )
            .color(th.ink2),
        );
    }
    list.child(
        col()
            .key("push-commits")
            .w_full()
            .max_h(210.)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(commits),
    )
}

pub(super) fn preview(th: &Theme, sheet: &Sheet) -> El {
    let mut actions = footer(th).child(
        theme::button(th, "git-sheet-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::close_sheet),
    );
    let mut body = col().gap(21.).w_full();
    if let Some(error) = &sheet.error {
        body = body.child(text::para(th, error, text::ACTIVITY).color(th.fail));
        actions = actions.child(
            theme::button(th, "push-reload", th.tr("Try again"), Tone::Primary)
                .on_press(|s: &mut State| s.git_act(ftll_protocol::git::GitAction::Push)),
        );
    } else if let Some(preview) = &sheet.preview {
        let label = push_label(th, preview.count);
        body = body.child(outgoing(th, preview, true));
        actions = actions.child(
            theme::button_keys(th, "git-sheet-run", &label, Tone::Primary, Keys::Return)
                .disabled(sheet.running)
                .on_press(State::run_sheet),
        );
    } else {
        body = body.child(
            text::line(
                th,
                localized!(th, "Reading commits…", "Leyendo commits…"),
                text::ACTIVITY,
            )
            .color(th.ink2),
        );
    }
    body.child(actions)
}
