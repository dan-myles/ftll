//! The file picker and the guide share viewed marks for the current head.
use super::{Pulls, Tab, detail, review};
use crate::{
    app::State,
    i18n::Translate,
    theme::{Theme, glass, icon, motion, parts, size, space, text},
};
use ftll_design::theme::brand::{self, palette};
use rune::{Align, El, GrowthSpec, ScrollSpec, Side, Tx, col, el, row};
use rune_kit::diff::DiffMode;

#[derive(Default)]
pub(super) struct Files {
    pub current: usize,
    pub picking: bool,
    glass: glass::Admission,
}

fn counts(th: &Theme, added: u32, removed: u32) -> El {
    let colors = palette(th);
    let style = brand::mono(13., 400., 20.);
    row()
        .gap(10.)
        .child(text::line(th, format!("+{added}"), style).color(colors.live))
        .child(text::line(th, format!("−{removed}"), style).color(colors.destructive))
}

pub(super) fn header(th: &Theme, p: &Pulls, i: usize, collapsed: bool) -> El {
    let colors = palette(th);
    let file = &p.diff.files()[i];
    let path = file.path();
    let viewed = p.guide.seen.contains(&i);
    let item = row()
        .key(format!("pulls-file-header-{i}"))
        .role("button")
        .label(path.to_owned())
        .focusable(true)
        .hit()
        .expanded(!collapsed)
        .w_full()
        .h_full()
        .center_y()
        .px(16.)
        .gap(13.)
        .border_sides(glass::BOTTOM, colors.border)
        .child(icon::icon(
            if viewed { &icon::CHECK } else { &icon::FILE_TEXT },
            colors.muted_foreground,
        ))
        .child(
            text::clipped(th, path.to_owned(), text::HOME_ROW)
                .color(colors.foreground)
                .grow(1.)
                .shrink(),
        )
        .child(counts(th, file.additions() as u32, file.deletions() as u32))
        .on_press(move |s: &mut State| {
            s.pulls.files.current = i;
            s.pulls.diff.set_collapsed(i, !collapsed);
        });
    motion::hover(item, colors.accent)
}

pub(super) fn tools(th: &Theme, p: &Pulls) -> Option<El> {
    let page = p.page.as_ref()?;
    let n = p.diff.files().len();
    if !p.detail || n == 0 {
        return None;
    }
    let label = if n == 1 {
        localized!(th, "1 file", "1 archivo")
    } else {
        localized!(th, "{n} files", "{n} archivos")
    };
    Some(
        row()
            .key("pulls-files-tools")
            .w_full()
            .gap(14.)
            .center_y()
            .child(
                parts::picker(th, &label)
                    .key("pulls-files-pick")
                    .on_press(|s: &mut State| s.pulls.files.picking = true),
            )
            .child(counts(th, page.row.additions, page.row.deletions))
            .child(el().grow(1.))
            .child(parts::segmented_on(
                th,
                "pulls-mode",
                &[th.tr("Unified"), th.tr("Split")],
                usize::from(p.diff.mode() == DiffMode::Split),
                |s: &mut State, mode| {
                    s.pulls.diff.set_mode(if mode == 0 {
                        DiffMode::Unified
                    } else {
                        DiffMode::Split
                    });
                },
            )),
    )
}

pub(crate) fn picker(s: &State, th: &Theme) -> Option<El> {
    let p = &s.pulls;
    if !p.files.picking || !p.detail || p.tab != Tab::Files {
        return None;
    }
    const MENU: &str = "pulls-files-menu";
    let th = &glass::admitted(th, p.files.glass);
    let theme = *th;
    let count = p.diff.files().len();
    let list = col()
        .w_full()
        .h(size::ROW * count.min(8) as f32)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().growth(GrowthSpec::default()).virtual_rows(
            count,
            size::ROW,
            |_: &State, i| format!("pulls-file-{i}").into(),
            move |s: &State, i| {
                let Some(file) = s.pulls.diff.files().get(i) else {
                    return el();
                };
                parts::menu_row(&theme, file.path(), s.pulls.files.current == i, false, None)
                    .key(format!("pulls-file-{i}"))
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                        s.pulls.files.picking = false;
                        s.pulls.files.current = i;
                        s.pulls.diff.set_collapsed(i, false);
                        s.pulls.diff.scroll_to_file(i, tx);
                    })
            },
        ));
    Some(
        crate::widgets::below_picker(th, parts::menu(th, MENU, vec![list]).w(440.))
            .on_mount(|s: &mut State, _| {
                glass::BlurSlot::admit(s, MENU, |s| (&mut s.appearance.blur, &mut s.pulls.files.glass))
            })
            .anchored_fit("pulls-files-pick", Side::Bottom, Align::Start, space::X1)
            .raise()
            .modal(true, |s: &mut State| s.pulls.files.picking = false),
    )
}

pub(super) fn footer(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let i = p.files.current;
    let count = p.guide.seen.len();
    let total = p.diff.files().len();
    let mut bar = detail::footer(th);
    if let Some(file) = p.diff.files().get(i) {
        let path = file.path();
        let viewed = p.guide.seen.contains(&i);
        let label = if viewed {
            localized!(th, "Mark unviewed", "Marcar como no visto")
        } else {
            localized!(th, "Mark viewed", "Marcar como visto")
        };
        bar = bar
            .child(
                text::clipped(
                    th,
                    localized!(
                        th,
                        "{count} of {total} viewed · {path}",
                        "{count} de {total} vistos · {path}"
                    ),
                    text::TURN_DETAIL,
                )
                .color(th.ink2)
                .grow(1.)
                .min_w(0.)
                .shrink(),
            )
            .child(
                detail::control(
                    th,
                    if viewed {
                        "pulls-mark-unviewed"
                    } else {
                        "pulls-mark-viewed"
                    },
                    label,
                    detail::Button::Quiet,
                )
                .on_press(move |s: &mut State| s.pulls.guide.toggle(i)),
            );
    } else {
        bar = bar.child(el().grow(1.));
    }
    bar.children(
        p.page
            .as_ref()
            .filter(|page| page.row.state.is_open() && !p.busy())
            .map(|_| {
                detail::control(
                    th,
                    "pulls-review",
                    localized!(th, "Review changes", "Revisar cambios"),
                    detail::Button::Default,
                )
                .on_press_tx(review::toggle)
            }),
    )
}
