//! The pull opened from a search result. Keep the results alongside one page,
//! even when the repository has thousands of changed files.

use crate::theme::font;
use ftll_design::theme::brand;
use ftll_protocol::pulls::{CheckOutcome, File, View};
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, icon, parts::Tone, space, text};

const WIDTH: f32 = 836.;

pub(super) fn view(th: &Theme, page: &View) -> El {
    let theme = *th;
    col()
        .key(format!("search-pull-{}", page.row.number))
        .grow(1.)
        .shrink()
        .w(0.)
        .h_full()
        .px(space::X6)
        .pb(space::X12)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().growth(GrowthSpec::default()).virtual_rows(
            page.files.len() + 1,
            48.,
            |s: &State, i| {
                match i {
                    0 => "search-pull-overview".into(),
                    _ => s
                        .pulls
                        .page
                        .as_ref()
                        .and_then(|p| p.files.get(i - 1))
                        .map_or_else(
                            || "search-file-gone".into(),
                            |file| format!("search-file-{}", file.path).into(),
                        ),
                }
            },
            move |s: &State, i| {
                let Some(page) = &s.pulls.page else { return el() };
                let content = if i == 0 {
                    overview(s, &theme, page)
                } else if let Some(file) = page.files.get(i - 1) {
                    file_row(&theme, file)
                } else {
                    return el();
                };
                col().w_full().items_center().child(content.w_full().max_w(WIDTH))
            },
        ))
}

fn overview(s: &State, th: &Theme, page: &View) -> El {
    let caption = s.pulls.preview.as_deref().unwrap_or_default();
    let detail = match s.pulls_project() {
        Some(project) => format!("{} / {caption}", project.name),
        None => caption.to_owned(),
    };
    let url = page.url.clone();
    let title = col()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .gap(6.)
        .child(
            text::para(th, &page.row.title, brand::PAGE_TITLE)
                .wrap_anywhere()
                .color(th.ink),
        )
        .child(text::clipped(th, detail, brand::BODY).color(th.ink3));
    let header = row()
        .center_y()
        .gap(12.)
        .child(title)
        .children((!url.is_empty()).then(|| {
            theme::button(th, "pulls-open-github", th.tr("Open on GitHub"), Tone::Secondary).on_press_tx(
                move |s: &mut State, tx: &mut Tx| {
                    if tx.open_url(&url).is_err() {
                        s.notice = Some(s.tr("Couldn't open the browser.").into());
                    }
                },
            )
        }));
    col()
        .pt(50.)
        .gap(27.)
        .child(header)
        .child(stats(th, page))
        .children((!page.body.is_empty()).then(|| {
            text::para(th, &page.body, brand::BODY)
                .wrap_anywhere()
                .color(th.ink)
        }))
        .child(text::line(th, th.tr("Files"), brand::SECTION).color(th.ink))
        .pb(13.)
}

fn stats(th: &Theme, page: &View) -> El {
    let passed = page
        .checks
        .iter()
        .filter(|check| check.outcome == CheckOutcome::Passed)
        .count();
    let reviews = page
        .remarks
        .iter()
        .filter(|remark| remark.verdict.is_some())
        .count();
    let values = [
        (
            th.tr("Status"),
            th.tr(super::view::state_word(page.row.state)).to_owned(),
        ),
        (th.tr("Checks"), format!("{passed} / {}", page.checks.len())),
        (th.tr("Changed files"), page.files.len().to_string()),
        (th.tr("Reviews"), reviews.to_string()),
    ];
    let p = brand::palette(th);
    row()
        .w_full()
        .gap(12.)
        .py(20.)
        .border_sides([1., 0., 1., 0.], p.border)
        .children(values.into_iter().map(|(label, value)| {
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(text::para(th, label, text::UI).color(p.muted_foreground))
                .child(text::clipped(th, value, text::RESULT_VALUE).color(th.ink))
        }))
}

fn file_row(th: &Theme, file: &File) -> El {
    let p = brand::palette(th);
    row()
        .center_y()
        .min_h(48.)
        .gap(10.)
        .border_sides(glass::TOP, p.border)
        .child(rune::icon(&icon::FILE_TEXT, icon::SIZE).color(p.muted_foreground))
        .child(
            text::clipped(th, &file.path, font::BODY_STRONG)
                .color(th.ink)
                .grow(1.)
                .shrink()
                .min_w(0.),
        )
        .child(text::line(th, format!("+{}", file.additions), brand::CODE).color(p.live))
        .child(text::line(th, format!("−{}", file.deletions), brand::CODE).color(p.destructive))
}
