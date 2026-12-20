//! GitHub's list can be read without fetching any individual PR. Split view keeps
//! the management controls beside the selected conversation.
use super::{Pulls, detail, list_state, saved, stack, view};
use crate::theme::font;
use crate::{
    app::State,
    i18n::Translate,
    theme::{Theme, glass, motion, parts::Lamp, text},
};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{
    git::{PrChecks, PrReview, PrState},
    pulls::Filter,
};
use rune::{El, ScrollSpec, col, row};

fn header(s: &State, th: &Theme, repo: &str) -> El {
    let p = palette(th);
    let title = col()
        .gap(6.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(text::para(th, th.tr("Pull requests"), brand::PAGE_TITLE).color(p.foreground))
        .child(text::clipped(th, repo, font::BODY).color(p.muted_foreground));
    row()
        .w_full()
        .gap(10.)
        .center_y()
        .child(title)
        .children((!s.pulls.views.open).then(|| {
            list_state::button(th, "pulls-views".into(), th.tr("Saved views").into())
                .on_press(|s: &mut State| s.pulls.views.open = true)
        }))
        .children(view::filter_swarms(s).map(|_| {
            let label = match &s.pulls.captain {
                None => localized!(th, "All swarms", "Todos los enjambres"),
                Some(id) => s
                    .captain(id)
                    .map_or_else(|| th.tr("Unavailable swarm").into(), |c| c.name.clone()),
            };
            list_state::button(th, "pulls-swarm".into(), format!("{label}  ⌄"))
                .on_press(|s: &mut State| s.pulls.choose_swarm = true)
        }))
}

fn tabs(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let saved = p.views.open;
    row()
        .w_full()
        .key("pulls-browser-tabs")
        .gap(24.)
        .border_sides(glass::BOTTOM, palette(th).border)
        .children(
            [
                Filter::Open,
                Filter::Closed,
                Filter::ReviewRequested,
                Filter::Mine,
            ]
            .into_iter()
            .filter(|f| *f != Filter::Mine || p.filter == Filter::Mine)
            .map(|filter| {
                let label = if filter == Filter::ReviewRequested {
                    localized!(th, "Review requested", "Revisión solicitada")
                } else {
                    th.tr(filter.name()).to_owned()
                };
                detail::tab_control(
                    th,
                    format!("pulls-filter-{}", filter.name()),
                    label,
                    !saved && p.filter == filter,
                    "pulls-filter-rule",
                )
                .on_press(move |s: &mut State| {
                    s.pulls.views.open = false;
                    s.pulls.views.sorting = false;
                    s.pulls_filter(filter);
                })
            }),
        )
        .child(
            detail::tab_control(
                th,
                "pulls-filter-Saved".into(),
                th.tr("Saved").into(),
                saved,
                "pulls-filter-rule",
            )
            .on_press(|s: &mut State| {
                s.pulls.views.open = true;
                s.pulls.views.sorting = false;
            }),
        )
}

pub(super) fn rows(th: &Theme, p: &Pulls) -> El {
    let colors = palette(th);
    let muted = colors.muted_foreground;
    col().w_full().key("pulls-rows").children(p.rows.iter().map(|r| {
        let number = r.number;
        let title = format!("#{number} {}", r.title);
        let author = r.author.as_deref().unwrap_or_else(|| th.tr("Someone"));
        let branch = format!("{author} · {} → {}", r.head, r.base);
        let (lamp, status, ink) = match r.state {
            PrState::Closed | PrState::Merged | PrState::Draft => {
                (Lamp::Offline, th.tr(view::state_word(r.state)), muted)
            }
            PrState::Open if r.review == PrReview::ChangesRequested => {
                (Lamp::Signal, th.tr("Changes requested"), colors.signal)
            }
            PrState::Open if r.checks == PrChecks::Failing => {
                (Lamp::Fault, th.tr("Checks failed"), colors.destructive)
            }
            PrState::Open if r.checks == PrChecks::Pending => (Lamp::Live, th.tr("Checks running"), muted),
            PrState::Open if r.review == PrReview::Approved => (Lamp::Live, th.tr("Approved"), colors.live),
            PrState::Open => (Lamp::On, th.tr("Open"), muted),
        };
        let item = stack::summary(th, &title, branch, lamp, status, ink)
            .key(format!("pull-{number}"))
            .min_h(80.)
            .role("button")
            .label(title)
            .focusable(true)
            .hit()
            .on_press(move |s: &mut State| s.open_pull(number));
        motion::hover(item, colors.accent)
    }))
}

pub(super) fn view(s: &State, th: &Theme, repo: &str) -> El {
    let p = &s.pulls;
    let search =
        list_state::search(s, th).children(crate::search::clear_button(th, "pulls-search", &p.query, |s| {
            s.pulls.query = Default::default();
            s.pulls.rows.clear();
            s.pulls.listed = false;
            s.pulls_list();
        }));
    let content = col()
        .key("pulls-browser")
        .w_full()
        .max_w(836.)
        .pt(50.)
        .gap(27.)
        .child(header(s, th, repo))
        .child(tabs(s, th))
        .child(search)
        .children(p.views.open.then(|| saved::controls(s, th)))
        .children(p.captain.as_ref().map(|_| {
            text::line(
                th,
                th.tr("Linked threads in the first 100 matches"),
                text::TURN_DETAIL,
            )
            .color(th.ink2)
        }))
        .child(motion::screen(view::list_body(s, th, true)));
    col()
        .key("pulls")
        .role("main")
        .label(th.tr("Pull requests"))
        .grow(1.)
        .shrink()
        .w_full()
        .h(0.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .px(24.)
                .items_center()
                .child(motion::screen(content)),
        )
}
