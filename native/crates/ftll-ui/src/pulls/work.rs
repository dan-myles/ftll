//! Start a linked thread from a review, without pasting the PR number into a second dialog.
use super::{
    detail::{self, Button},
    review,
};
use crate::theme::font;
use crate::{
    app::State,
    git::actions::{Work, WorkSetup},
    i18n::Translate,
    theme::{Theme, motion, parts, text},
};
use ftll_design::theme::brand::{self, palette};
use rune::{El, ScrollSpec, col, el, row};

fn pick(s: &mut State, path: Option<String>) {
    if let Some(setup) = s
        .git
        .actions
        .work
        .as_mut()
        .filter(|w| !w.making)
        .and_then(|w| w.setup.as_mut())
    {
        setup.path = path;
        setup.choosing = false;
    }
}

pub(crate) fn body(th: &Theme, work: &Work, setup: &WorkSetup) -> El {
    let p = palette(th);
    let title = localized!(th, "Work on pull request", "Trabajar en la solicitud");
    let head = &setup.head;
    let new = localized!(
        th,
        "New worktree from {head}",
        "Nuevo árbol de trabajo desde {head}"
    );
    let current = setup.path.as_deref().unwrap_or(&new);
    let held = work.making;
    let choices = setup.choosing.then(|| {
        let items = col()
            .key("work-trees")
            .w_full()
            .max_h(140.)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(
                parts::menu_row(th, &new, setup.path.is_none(), false, None)
                    .key("work-new-tree")
                    .on_press(|s: &mut State| pick(s, None)),
            );
        let paths = match &setup.paths {
            Some(Ok(paths)) if !paths.is_empty() => paths,
            result => {
                let hint = match result {
                    None => th.tr("Loading").to_owned(),
                    Some(Err(message)) => message.clone(),
                    Some(Ok(_)) => localized!(
                        th,
                        "No other worktree is at this revision.",
                        "Ningún otro árbol está en esta revisión."
                    ),
                };
                return motion::unfold(
                    items.child(
                        text::para(th, hint, text::TURN_DETAIL)
                            .color(p.muted_foreground)
                            .padding(8.),
                    ),
                );
            }
        };
        motion::unfold(items.children(paths.iter().enumerate().map(|(i, path)| {
            let name = path.clone();
            parts::menu_row(th, path, setup.path.as_ref() == Some(path), false, None)
                .key(format!("work-tree-{i}"))
                .on_press(move |s: &mut State| pick(s, Some(name.clone())))
        })))
    });
    let mut body = col()
        .key("work-on-pr")
        .role("dialog")
        .label(title.clone())
        .modal(true, State::close_work_on_pr)
        .w(576.)
        .padding(28.)
        .gap(21.)
        .child(review::heading(th, "work-close", title, State::close_work_on_pr));
    if let Some(pr) = &work.found {
        body = body.child(
            text::clipped(th, format!("#{} {}", pr.number, pr.title), text::REPLY)
                .key("work-linked-pr")
                .color(p.muted_foreground),
        );
    } else if work.finding {
        body = body.child(text::line(th, th.tr("Loading"), text::REPLY).color(p.muted_foreground));
    }
    body.child(
        col()
            .w_full()
            .gap(8.)
            .child(text::line(th, th.tr("Workspace"), font::LABEL).color(p.foreground))
            .child(motion::hover(
                row()
                    .key("work-choose-tree")
                    .role("button")
                    .label(current.to_owned())
                    .focusable(true)
                    .hit()
                    .expanded(setup.choosing)
                    .disabled(held)
                    .w_full()
                    .min_h(46.)
                    .px(14.)
                    .gap(12.)
                    .center_y()
                    .radius(brand::RADIUS_FIELD)
                    .border(1., p.input)
                    .fill(p.well)
                    .child(
                        text::clipped(th, current.to_owned(), text::REPLY)
                            .grow(1.)
                            .shrink()
                            .color(p.foreground),
                    )
                    .child(crate::theme::icon::small(
                        &crate::theme::icon::CHEVRON_DOWN,
                        p.muted_foreground,
                    ))
                    .on_press(|s: &mut State| {
                        if let Some(setup) = s.git.actions.work.as_mut().and_then(|w| w.setup.as_mut()) {
                            setup.choosing = !setup.choosing;
                        }
                    }),
                p.accent,
            ))
            .children(choices),
    )
    .child(
        review::field(
            th,
            localized!(th, "First message", "Primer mensaje"),
            "work-on-pr-field",
            &setup.message,
            |s| match s.git.actions.work.as_mut().and_then(|w| w.setup.as_mut()) {
                Some(setup) => &mut setup.message,
                None => &mut s.git.scratch,
            },
        )
        .disabled(held),
    )
    .children(work.error.as_ref().map(|why| {
        text::para(th, why, text::TURN_DETAIL)
            .key("work-error")
            .color(p.destructive)
    }))
    .child(
        detail::footer(th)
            .child(el().grow(1.))
            .child(
                detail::control(th, "work-on-pr-cancel", th.tr("Cancel").into(), Button::Quiet)
                    .disabled(held)
                    .on_press(State::close_work_on_pr),
            )
            .child(if work.found.is_none() && !work.finding {
                detail::control(th, "work-retry", th.tr("Try again").into(), Button::Default)
                    .on_press(State::find_pr)
            } else {
                detail::control(
                    th,
                    "work-on-pr-make",
                    th.tr("Start thread").into(),
                    Button::Default,
                )
                .disabled(held || work.finding)
                .on_press(State::work_on_pr)
            }),
    )
}
