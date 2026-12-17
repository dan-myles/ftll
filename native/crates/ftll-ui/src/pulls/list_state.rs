use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{issues, pulls};
use rune::{El, TextEdit, Tx, col, row, text_input};

use super::{Kind, Pulls};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, icon, motion, parts, space, text};

const BODY: rune::TextStyle = brand::geist(15., 400., 23.);

enum ResultState {
    Checking,
    NoOpen,
    NoMatches,
}

fn result(p: &Pulls) -> Option<ResultState> {
    let i = &p.issues;
    let (pending, listed, selected, open, searched, draft) = match p.kind {
        Kind::Pulls => {
            if p.detail
                || p.preview.is_some()
                || p.views.applied
                || p.views.open
                || p.views.sorting
                || p.choose_swarm
                || p.captain.is_some()
                || p.list_error.is_some()
                || !p.rows.is_empty()
            {
                return None;
            }
            (
                p.listing.is_some(),
                p.listed,
                p.number,
                p.filter == pulls::Filter::Open,
                &p.searched,
                &p.query,
            )
        }
        Kind::Issues => {
            if i.list_error.is_some() || !i.rows.is_empty() {
                return None;
            }
            (
                i.listing.is_some(),
                i.listed,
                i.number,
                i.filter == issues::Filter::Open,
                &i.searched,
                &i.query,
            )
        }
    };
    if pending {
        return selected.is_none().then_some(ResultState::Checking);
    }
    if !listed {
        return None;
    }
    if !searched.is_empty() {
        return Some(ResultState::NoMatches);
    }
    (open && selected.is_none() && draft.text.is_empty()).then_some(ResultState::NoOpen)
}

pub(super) fn github_repo(project: &ftll_protocol::Project) -> Option<&str> {
    let repo = project.repo.as_ref()?;
    (repo.parts().0 == "github.com").then(|| repo.short())
}

impl Kind {
    fn search_key(self) -> &'static str {
        match self {
            Self::Pulls => "pulls-search",
            Self::Issues => "issues-search",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Pulls => "pulls",
            Self::Issues => "issues",
        }
    }
}

pub(crate) fn find_target(s: &State) -> Option<&'static str> {
    let p = &s.pulls;
    if (p.detail && p.kind == Kind::Pulls)
        || p.open.is_none()
        || p.preview.is_some()
        || s.machines.open
        || s.feedback.open
        || s.swarms.open
        || (s.pulls_project().and_then(github_repo).is_some()
            && matches!(result(p), Some(ResultState::NoOpen)))
    {
        return None;
    }
    Some(p.kind.search_key())
}

fn clear_filters(s: &mut State) {
    match s.pulls.kind {
        Kind::Pulls => {
            s.pulls.captain = None;
            s.pulls.filter = pulls::Filter::Open;
            s.pulls.query = TextEdit::default();
            s.search_pulls();
        }
        Kind::Issues => {
            s.pulls.issues.filter = issues::Filter::Open;
            s.pulls.issues.query = TextEdit::default();
            s.issues_list();
        }
    }
}

pub(super) fn button(th: &Theme, key: String, label: String) -> El {
    let p = palette(th);
    let control = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .hit()
        .min_h(30.)
        .px(12.)
        .center()
        .border(1., p.input)
        .radius(brand::RADIUS_CARD)
        .child(text::line(th, label, brand::geist(13., 500., 20.)).color(p.foreground));
    motion::press(motion::hover(control, p.accent))
}

fn no_open(th: &Theme, kind: Kind, repo: &str) -> El {
    let p = palette(th);
    let (title, detail) = match kind {
        Kind::Pulls => (
            localized!(
                th,
                "No open pull requests",
                "No hay solicitudes de cambio abiertas"
            ),
            localized!(
                th,
                "{repo} has no open pull requests.",
                "No hay solicitudes de cambio abiertas en {repo}."
            ),
        ),
        Kind::Issues => (
            localized!(
                th,
                "No open GitHub issues",
                "No hay incidencias de GitHub abiertas"
            ),
            localized!(
                th,
                "{repo} has no open GitHub issues.",
                "No hay incidencias de GitHub abiertas en {repo}."
            ),
        ),
    };
    let prefix = kind.prefix();
    col()
        .key(format!("{prefix}-list-empty"))
        .grow(1.)
        .w_full()
        .center()
        .gap(16.)
        .pb(40.)
        .child(rune::icon(&icon::GIT_BRANCH, icon::EMPTY_BRANCH).color(p.muted_foreground))
        .child(
            text::para(th, title, text::CONTACT)
                .key(format!("{prefix}-empty-title"))
                .color(p.foreground),
        )
        .child(
            text::para(th, detail, BODY)
                .wrap_anywhere()
                .key(format!("{prefix}-empty-repo"))
                .max_w(505.)
                .color(p.muted_foreground),
        )
        .child(
            row().pt(10.).child(
                button(
                    th,
                    format!("{prefix}-view-closed"),
                    localized!(th, "View closed", "Ver cerradas"),
                )
                .on_press(move |s: &mut State| match kind {
                    Kind::Pulls => s.pulls_filter(pulls::Filter::Closed),
                    Kind::Issues => s.issues_filter(issues::Filter::Closed),
                }),
            ),
        )
}

fn query(s: &mut State) -> &mut TextEdit {
    match s.pulls.kind {
        Kind::Pulls => &mut s.pulls.query,
        Kind::Issues => &mut s.pulls.issues.query,
    }
}

pub(super) fn search(s: &State, th: &Theme) -> El {
    let p = palette(th);
    let kind = s.pulls.kind;
    let (edit, label) = match kind {
        Kind::Pulls => (&s.pulls.query, th.tr("Search pull requests")),
        Kind::Issues => (&s.pulls.issues.query, th.tr("Search issues")),
    };
    row()
        .key(format!("{}-well", kind.search_key()))
        .w_full()
        .min_h(46.)
        .center_y()
        .fill(p.well)
        .border(1., p.input)
        .radius(brand::RADIUS_FIELD)
        .px(14.)
        .gap(12.)
        .child(rune::icon(&icon::SEARCH, icon::QUERY).color(p.muted_foreground))
        .child(
            text_input(edit, th.text(BODY))
                .key(kind.search_key())
                .label(label)
                .placeholder(
                    localized!(
                        th,
                        "Filter by number, author or label",
                        "Filtrar por número, autor o etiqueta"
                    ),
                    p.foreground,
                )
                .color(p.foreground)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .single_line()
                .on_edit(query)
                .on_submit(move |s: &mut State, _: &mut Tx| match kind {
                    Kind::Pulls => s.search_pulls(),
                    Kind::Issues => s.issues_list(),
                }),
        )
        .children(
            s.keys
                .label("thread.find")
                .map(|hint| text::line(th, hint, brand::mono(12., 400., 18.)).color(p.muted_foreground)),
        )
}

fn no_matches(th: &Theme, kind: Kind) -> El {
    let p = palette(th);
    let prefix = kind.prefix();
    row()
        .key(format!("{prefix}-list-empty"))
        .w_full()
        .center_y()
        .gap(14.)
        .py(18.)
        .border_sides(glass::HORIZONTAL, p.border)
        .child(parts::lamp(th, parts::Lamp::Offline, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(3.)
                .child(
                    text::para(
                        th,
                        localized!(th, "No matches", "Sin resultados"),
                        brand::geist(15., 510., 23.),
                    )
                    .key(format!("{prefix}-no-matches"))
                    .color(p.foreground),
                )
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Try another author or remove a label.",
                            "Prueba con otro autor o quita una etiqueta."
                        ),
                        brand::geist(14., 400., 21.),
                    )
                    .color(p.muted_foreground),
                ),
        )
        .child(
            button(
                th,
                format!("{prefix}-clear-filters"),
                localized!(th, "Clear filters", "Borrar filtros"),
            )
            .on_press(clear_filters),
        )
}

pub(super) fn view(s: &State, th: &Theme) -> Option<El> {
    let state = result(&s.pulls)?;
    let repo = github_repo(s.pulls_project()?)?;
    let p = palette(th);
    let kind = s.pulls.kind;
    let title = match kind {
        Kind::Pulls => th.tr("Pull requests").to_owned(),
        Kind::Issues => localized!(th, "GitHub issues", "Incidencias de GitHub"),
    };
    let body = match state {
        ResultState::NoOpen => no_open(th, kind, repo),
        ResultState::Checking | ResultState::NoMatches => {
            let status = if matches!(state, ResultState::Checking) {
                row()
                    .key(format!("{}-list-loading", kind.prefix()))
                    .gap(8.)
                    .center_y()
                    .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                    .child(
                        text::line(
                            th,
                            localized!(th, "Checking GitHub…", "Consultando GitHub…"),
                            brand::geist(13., 400., 20.),
                        )
                        .color(p.muted_foreground),
                    )
            } else {
                no_matches(th, kind)
            };
            col()
                .key(format!("{}-search-page", kind.prefix()))
                .w_full()
                .max_w(836.)
                .pt(50.)
                .gap(27.)
                .child(
                    col()
                        .w_full()
                        .gap(6.)
                        .child(text::para(th, &title, brand::PAGE_TITLE).color(p.foreground))
                        .child(
                            text::para(th, repo, BODY)
                                .wrap_anywhere()
                                .color(p.muted_foreground),
                        ),
                )
                .child(search(s, th))
                .child(motion::screen(status))
        }
    };
    Some(
        col()
            .key(kind.prefix())
            .role("main")
            .label(title)
            .grow(1.)
            .shrink()
            .h(0.)
            .w_full()
            .fill(p.background)
            .items_center()
            .px(space::X6)
            .scroll(Default::default())
            .child(motion::screen(body)),
    )
}
