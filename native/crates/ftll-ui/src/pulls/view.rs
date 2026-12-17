//! How the Pull requests screen draws: the list column (filters, search, two-line rows) and the
//! open pull request's page (its header and actions, the merge and close cards, and the
//! Conversation, Checks and Files tabs). Every value comes from the design tokens.

use crate::i18n::Translate;
use ftll_protocol::git::{PrChecks, PrReview, PrState};
use ftll_protocol::pulls::{Act, CheckOutcome, Filter, Mergeable, Method, Verdict};
use rune::{Align, El, ScrollSpec, Side, Tx, col, el, row, text_input};

use super::{Pulls, Tab};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, icon, kit, motion, radius, size, space, text};

/// The list column's width.
pub const LIST: f32 = 360.0;
/// The page's measure.
const PAGE: f32 = 760.0;
const DIFF: &str = "pulls-diff";

/// The screen's title row in the L frame's top bar.
pub fn bar_title(s: &State, th: &Theme) -> El {
    if s.pulls.preview.is_some() {
        return row()
            .h_full()
            .center_y()
            .px(space::X5)
            .child(text::line(th, th.tr("Search"), text::BAR_TITLE).color(th.ink))
            .child(el().grow(1.))
            .child(
                parts::icon_button(th, &icon::X, th.tr("Close pull requests"))
                    .key("pulls-close")
                    .on_press(State::close_pulls),
            );
    }
    row()
        .key("pulls-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .children(s.pulls.detail.then(|| {
            parts::icon_button(th, &icon::CHEVRON_LEFT, th.tr("Pull requests"))
                .key("pulls-back")
                .on_press(State::pulls_back)
        }))
        .children(s.pulls_project().map(|project| {
            let label = if super::list_state::github_repo(project).is_some() {
                format!("{} / GitHub", project.name)
            } else {
                project.name.clone()
            };
            text::clipped(th, label, ftll_design::theme::brand::geist(14., 530., 21.))
                .key("pulls-project")
                .color(th.ink)
                .shrink()
        }))
        .child(el().grow(1.0))
        .children(
            (!s.pulls.detail && s.pulls.kind == super::Kind::Pulls && s.github_pulls()).then(|| {
                let (glyph, label) = if s.pulls.split {
                    (&icon::ROWS_2, localized!(th, "List view", "Vista de lista"))
                } else {
                    (&icon::COLUMNS_2, localized!(th, "Split view", "Vista dividida"))
                };
                parts::icon_button(th, glyph, &label)
                    .key("pulls-layout")
                    .on_press(State::toggle_pulls_layout)
            }),
        )
        // Issues (N3): the project's pull requests or its issues.
        .child(parts::segmented_on(
            th,
            "pulls-kind",
            &[th.tr("Pull requests"), th.tr("Issues")],
            usize::from(s.pulls.kind == super::Kind::Issues),
            |s: &mut State, i| {
                s.pulls_kind(if i == 1 {
                    super::Kind::Issues
                } else {
                    super::Kind::Pulls
                })
            },
        ))
        .child(
            parts::icon_button(th, &icon::X, th.tr("Close pull requests"))
                .key("pulls-close")
                .on_press(State::close_pulls),
        )
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    if let Some(view) = super::list_state::view(s, th) {
        return view;
    }
    // Issues (N3)
    if s.pulls.kind == super::Kind::Issues {
        return super::issues_view::view(s, th);
    }
    if !s.pulls.detail
        && !s.pulls.split
        && s.pulls.preview.is_none()
        && let Some(repo) = s.pulls_project().and_then(super::list_state::github_repo)
    {
        return super::browser::view(s, th, repo);
    }
    row()
        .key("pulls")
        .role("main")
        .label(th.tr("Pull requests"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .children((s.pulls.preview.is_none() && !s.pulls.detail).then(|| list(s, th)))
        .child(page(s, th))
}

fn query_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.query
}

fn reply_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.reply
}

fn label_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.label
}

fn reviewer_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.reviewer
}

/// A one-line field in a well; Return runs `submit`.
pub(super) fn line_field(
    th: &Theme,
    key: &str,
    label: &str,
    edit: &rune::TextEdit,
    placeholder: &str,
    seat: fn(&mut State) -> &mut rune::TextEdit,
    submit: fn(&mut State),
) -> El {
    glass::well(
        th,
        row()
            .key(format!("{key}-well"))
            .w_full()
            .h(size::FIELD)
            .center_y(),
        radius::CONTROL,
    )
    .child(
        text_input(edit, th.text(text::UI))
            .key(key.to_owned())
            .label(label.to_owned())
            .placeholder(placeholder, th.ink3)
            .color(th.ink)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .px(space::X3)
            .single_line()
            .on_edit(seat)
            .on_submit(move |s: &mut State, _: &mut Tx| submit(s)),
    )
}

/// A sentence in the middle of an empty column.
pub(super) fn note(th: &Theme, key: &str, fact: &str, sentence: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .padding(space::X5)
        .gap(space::X1)
        .child(text::line(th, fact, text::UI_STRONG).color(th.ink))
        .child(text::para(th, sentence.to_owned(), text::UI).color(th.ink2))
}

fn row_mark(p: &Pulls, checks: PrChecks) -> Option<Status> {
    // Amber is for what waits on the user: a review they were asked for.
    if p.filter == Filter::ReviewRequested {
        return Some(Status::Waiting);
    }
    match checks {
        PrChecks::Failing => Some(Status::Failed),
        PrChecks::Pending => Some(Status::Running),
        PrChecks::Passing | PrChecks::None => None,
    }
}

pub(super) fn filter_swarms(s: &State) -> Option<impl Iterator<Item = &ftll_protocol::captain::Captain>> {
    let p = &s.pulls;
    let project = p.open.as_ref()?;
    let swarms = s
        .store
        .hubs
        .captains
        .iter()
        .filter(move |c| &c.project == project && !c.archived);
    if p.captain.is_none() && swarms.clone().next().is_none() {
        return None;
    }
    Some(swarms)
}

fn swarm_filter(s: &State, th: &Theme) -> Option<El> {
    let p = &s.pulls;
    let _ = filter_swarms(s)?;
    let label = match &p.captain {
        None => th.tr("All pull requests"),
        Some(id) => s.captain(id).map_or(th.tr("Unavailable swarm"), |c| &c.name),
    };
    let mut filter = col().w_full().gap(space::X1).child(
        row()
            .w_full()
            .center_y()
            .gap(space::X2)
            .child(text::line(th, th.tr("Swarm"), text::UI).color(th.ink3))
            .child(
                parts::picker(th, label)
                    .key("pulls-swarm")
                    .on_press(|s: &mut State| s.pulls.choose_swarm = !s.pulls.choose_swarm),
            ),
    );
    if p.captain.is_some() {
        filter = filter.child(
            text::line(th, th.tr("Linked threads in the first 100 matches"), text::FIGURE).color(th.ink3),
        );
    }
    Some(filter)
}

// Draw above the frame's rounded clip. Inside it Rune samples an empty
// layer for the blur and the result titles show through the menu.
pub(crate) fn swarm_menu(s: &State, th: &Theme) -> Option<El> {
    let p = &s.pulls;
    if !p.choose_swarm || p.kind == super::Kind::Issues || s.sidebar.settings || s.machines.open {
        return None;
    }
    let swarms = filter_swarms(s)?;
    const MENU: &str = "pulls-swarm-menu";
    let th = &glass::admitted(th, p.swarm_glass);
    let choices = col()
        .w_full()
        .max_h(size::ROW * 5.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            parts::menu_row(th, th.tr("All pull requests"), p.captain.is_none(), false, None)
                .key("pulls-swarm-all")
                .on_press(|s: &mut State| s.pulls_swarm(None)),
        )
        .children(swarms.map(|c| {
            let id = c.id.clone();
            parts::menu_row(th, &c.name, p.captain.as_ref() == Some(&id), false, None)
                .key(format!("pulls-swarm-{id}"))
                .on_press(move |s: &mut State| s.pulls_swarm(Some(id.clone())))
        }));
    Some(
        crate::widgets::below_picker(th, parts::menu(th, MENU, vec![choices]).w(size::MENU))
            .on_mount(|s: &mut State, _| {
                glass::BlurSlot::admit(s, MENU, |s| (&mut s.appearance.blur, &mut s.pulls.swarm_glass));
            })
            .anchored_fit("pulls-swarm", Side::Bottom, Align::Start, space::X1)
            .raise()
            .modal(true, |s: &mut State| s.pulls.choose_swarm = false),
    )
}

fn list(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let on = Filter::ALL.iter().position(|f| *f == p.filter).unwrap_or(0);
    let names: Vec<&str> = Filter::ALL.iter().map(|f| th.tr(f.name())).collect();
    let head = col()
        .key("pulls-list-head")
        .w_full()
        .mb(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .px(space::X4)
        .pt(space::X4)
        .pb(space::X3)
        .gap(space::X3)
        .child(parts::segmented_on(
            th,
            "pulls-filter",
            &names,
            on,
            |s: &mut State, i| s.pulls_filter(Filter::ALL[i]),
        ))
        .child(
            line_field(
                th,
                "pulls-search",
                th.tr("Search pull requests"),
                &p.query,
                th.tr("Search"),
                query_seat,
                State::pulls_list,
            )
            .children(crate::search::clear_button(th, "pulls-search", &p.query, |s| {
                s.pulls.query = Default::default();
                s.pulls.rows.clear();
                s.pulls.listed = false;
                s.pulls_list();
            })),
        )
        .child(super::saved::controls(s, th))
        .children(swarm_filter(s, th));
    let body = list_body(s, th, false);
    col()
        .key("pulls-list")
        .w(LIST)
        .h_full()
        .border_sides(glass::RIGHT, th.line)
        .child(head)
        .child(
            col()
                .key("pulls-list-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(motion::screen(body)),
        )
}

pub(super) fn list_body(s: &State, th: &Theme, browser: bool) -> El {
    let p = &s.pulls;
    let now = s.sidebar.now();
    if p.views.open || p.views.sorting {
        super::saved::views(s, th)
    } else if let Some(error) = &p.list_error {
        crate::widgets::retry(
            th,
            "pulls-list-retry",
            th.tr("Couldn't read pull requests"),
            error,
            |s| {
                if s.pulls.list_error.is_some() && s.pulls.listing.is_none() {
                    s.pulls.listed = false;
                    s.pulls_list();
                }
            },
        )
        .key("pulls-list-error")
        .padding(space::X5)
    } else if !p.listed {
        text::para(th, th.tr("Loading pull requests…"), text::UI)
            .key("pulls-list-loading")
            .color(th.ink2)
            .padding(space::X5)
    } else if p.rows.is_empty() {
        let sentence = match p.filter {
            Filter::Open => th.tr("No open pull requests."),
            Filter::ReviewRequested => th.tr("Nobody is waiting on your review."),
            Filter::Mine => th.tr("You have no open pull requests here."),
            Filter::Closed => th.tr("No closed pull requests."),
        };
        let sentence = if p.captain.is_some() {
            th.tr("No pull requests linked to this swarm in the first 100 matches. Try a narrower search.")
        } else if !p.searched.is_empty() {
            th.tr("No pull requests match this search.")
        } else {
            sentence
        };
        text::para(th, sentence, text::UI)
            .key("pulls-list-empty")
            .color(th.ink2)
            .padding(space::X5)
    } else if browser {
        super::browser::rows(th, p)
    } else {
        col()
            .key("pulls-rows")
            .w_full()
            .px(space::X2)
            .pb(space::X4)
            .children(p.rows.iter().map(|r| {
                let number = r.number;
                let selected = p.number == Some(number);
                let mut meta = format!("#{number}");
                if let Some(author) = &r.author {
                    meta.push_str(&format!(" · {author}"));
                }
                if r.state == PrState::Draft {
                    meta.push_str(th.tr(" · draft"));
                }
                meta.push_str(&format!(" · {}", r.head));
                let line = parts::two_line_row(
                    th,
                    &format!("pull-{number}"),
                    &r.title,
                    row_mark(p, r.checks),
                    text::clipped(th, meta, text::FIGURE).color(th.ink3),
                    Some(crate::sidebar::threads::ago(th.language, now, r.updated)),
                )
                .role("button")
                .focusable(true)
                .hit();
                let line = if selected {
                    line.fill(th.select).border(1.0, th.line_strong)
                } else {
                    motion::hover(line, th.hover)
                };
                // A merged row must clear before the next title slides into its place.
                motion::screen(line).on_press(move |s: &mut State| s.open_pull(number))
            }))
    }
}

pub(super) fn state_word(state: PrState) -> &'static str {
    match state {
        PrState::Open => "Open",
        PrState::Draft => "Draft",
        PrState::Merged => "Merged",
        PrState::Closed => "Closed",
    }
}

fn state_ink(th: &Theme, state: PrState) -> rune::Color {
    match state {
        PrState::Open => th.ok,
        PrState::Merged => th.merged,
        PrState::Draft | PrState::Closed => th.ink3,
    }
}

fn page(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let inner = match (&p.page, &p.page_error) {
        (_, Some(error)) => note(
            th,
            "pulls-page-error",
            th.tr("Couldn't read this pull request"),
            error,
        ),
        (None, _) if p.number.is_some() => note(
            th,
            "pulls-page-loading",
            th.tr("Loading"),
            th.tr("Loading details."),
        ),
        // The list says why there's nothing; the page stays empty beside it.
        (None, _) if p.list_error.is_some() || p.rows.is_empty() => el(),
        (None, _) => note(
            th,
            "pulls-page-none",
            th.tr("No pull request open"),
            th.tr("Pick one from the list."),
        ),
        (Some(page), _) if p.preview.is_some() => return super::preview::view(th, page),
        (Some(_), _) if p.tab == Tab::Files => return files_page(s, th),
        (Some(page), _) if p.detail => super::detail::page(s, th, page),
        (Some(_), _) => col()
            .key("pulls-page-body")
            .w_full()
            .max_w(PAGE)
            .gap(space::X5)
            .child(header(s, th))
            .child(tabs(s, th))
            .child(match p.tab {
                Tab::Conversation => conversation(s, th),
                Tab::Checks => checks(s, th),
                Tab::Guide => super::guide::view(s, th),
                Tab::Files | Tab::Stack => el(),
            }),
    };
    // Motion (A1): the page and the Files page share the path to the header and the tabs, so
    // the tab rule slides between them and the header stays put.
    col()
        .key("pulls-page")
        .grow(1.0)
        .shrink()
        .w(0.0)
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key("pulls-page-pad")
                .w_full()
                .px(space::X6)
                .pt(if p.detail { 38. } else { space::X6 })
                .pb(space::X12)
                .items_center()
                .child(inner),
        )
}

/// The Files tab fills the column: its header and tabs, then the diff's own scrolling list.
fn files_page(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let body = if let Some(error) = &p.diff_error {
        note(th, "pulls-diff-error", th.tr("Couldn't read the diff"), error)
    } else if p.diff_of.is_none() {
        note(
            th,
            "pulls-diff-loading",
            th.tr("Loading"),
            th.tr("Loading the diff."),
        )
    } else {
        let colors = *th;
        let view = kit::diff_view(
            th,
            DIFF,
            |s: &State| &s.pulls.diff,
            |s: &mut State| &mut s.pulls.diff,
        );
        let view = if p.detail {
            view.header_height(52.)
                .code_font(th.text(text::PATCH))
                .file_header(move |s: &State, i, collapsed| {
                    super::files::header(&colors, &s.pulls, i, collapsed)
                })
                .on_visible_file(|s: &mut State, i| s.pulls.files.current = i)
        } else {
            view
        };
        let view = view
            .on_comment(|s: &mut State, range, tx: &mut Tx| {
                if s.pulls.start_line(s.language(), range) {
                    tx.focus("pulls-inline-body", false);
                }
            })
            .annotation(move |s: &State, note| super::lines::annotation(s, &colors, note))
            .focusable(true)
            .scroll_bar(true)
            .build(s, &kit::kit(th));
        let missing = (p.diff_missing > 0 || p.diff_cut).then(|| {
            let n = p.diff_missing.max(1);
            text::para(
                th,
                localized!(
                    th,
                    "{n} {} too large to show here.",
                    "{n} {} demasiado grandes para mostrarlos aquí.",
                    if n == 1 {
                        th.tr("file is")
                    } else {
                        th.tr("files are")
                    }
                ),
                text::UI,
            )
            .key("pulls-diff-missing")
            .color(th.ink2)
            .py(space::X2)
        });
        col()
            .key("pulls-diff-wrap")
            .w_full()
            .grow(1.0)
            .h(0.0)
            .children(missing)
            .child(view.w_full().grow(1.0).h(0.0))
    };
    let body = if p.detail {
        motion::screen(
            col()
                .key("pulls-detail-files")
                .w_full()
                .max_w(900.)
                .grow(1.)
                .h(0.)
                .gap(16.)
                .children(super::files::tools(th, p))
                .child(
                    col()
                        .w_full()
                        .grow(1.)
                        .h(0.)
                        .radius(radius::PATCH)
                        .border(1., th.line)
                        .clip_rounded(radius::PATCH)
                        .child(body),
                )
                .child(super::files::footer(s, th)),
        )
    } else {
        body
    };
    col()
        .key("pulls-page")
        .grow(1.0)
        .shrink()
        .w(0.0)
        .h_full()
        .child(
            col()
                .key("pulls-page-pad")
                .w_full()
                .px(space::X6)
                .pt(if p.detail { 38. } else { space::X6 })
                .pb(space::X3)
                .items_center()
                .child(if let Some(page) = p.page.as_deref().filter(|_| p.detail) {
                    super::detail::page(s, th, page)
                } else {
                    col()
                        .key("pulls-page-body")
                        .w_full()
                        .max_w(PAGE)
                        .gap(space::X5)
                        .child(header(s, th))
                        .child(tabs(s, th))
                }),
        )
        .child(
            col()
                .key("pulls-files")
                .items_center()
                .w_full()
                .grow(1.0)
                .h(0.0)
                .px(space::X4)
                .pb(space::X4)
                .child(body),
        )
}

fn header(s: &State, th: &Theme) -> El {
    let language = th.language;
    let p = &s.pulls;
    let Some(view) = &p.page else { return el() };
    let r = &view.row;
    let who = r.author.clone().unwrap_or_else(|| language.tr("Someone").into());
    let verb = match r.state {
        PrState::Merged => "merged",
        PrState::Closed => language.tr("proposed merging"),
        _ => language.tr("wants to merge"),
    };
    let state = row()
        .key("pulls-state")
        .h(size::CHIP)
        .px(space::X2)
        .gap(space::X1 + 2.0)
        .center_y()
        .radius(radius::CHIP)
        .border(1.0, th.line)
        .child(icon::small(&icon::GIT_PULL_REQUEST, state_ink(th, r.state)))
        .child(text::line(th, th.tr(state_word(r.state)), text::UI).color(th.ink));
    let summary = row()
        .key("pulls-summary")
        .w_full()
        .gap(space::X2)
        .center_y()
        .flex_wrap()
        .child(state)
        .child(
            text::clipped(
                th,
                localized!(
                    language,
                    "{who} {verb} {} into {}",
                    "{who} {verb} {} en {}",
                    r.head,
                    r.base
                ),
                text::UI,
            )
            .color(th.ink2)
            .shrink(),
        )
        .child(text::line(th, format!("+{}", r.additions), text::FIGURE).color(th.ok))
        .child(text::line(th, format!("−{}", r.deletions), text::FIGURE).color(th.fail))
        .child(parts::change_ratio(th, r.additions, r.deletions))
        // Give the actions a full row so Close stays put as the merge form opens.
        .child(actions(s, th).w_full());
    let url = view.url.clone();
    let title = row()
        .key("pulls-heading")
        .w_full()
        .gap(space::X3)
        .items_start()
        .child(
            text::para(th, r.title.clone(), text::TITLE)
                .key("pulls-page-title")
                .color(th.ink)
                .grow(1.0)
                .shrink(),
        )
        .child(
            text::line(th, format!("#{}", r.number), text::CODE)
                .color(th.ink2)
                .mt(0.0),
        )
        .child(
            parts::icon_button(th, &icon::EXTERNAL_LINK, language.tr("Open in browser"))
                .key("pulls-open-github")
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    if tx.open_url(&url).is_err() {
                        s.pulls.act_error = Some(language.tr("Couldn't open the browser.").into());
                    }
                }),
        );
    let mut out = col()
        .key("pulls-header")
        .w_full()
        .gap(space::X3)
        .child(title)
        .child(summary)
        .children(super::stack::layers(p, th))
        .children(
            view.notes
                .iter()
                .map(|note| text::para(th, note.clone(), text::UI).color(th.ink2)),
        )
        .child(labels(s, th))
        // Keep the last result above the disclosure so it never crosses the controls.
        .children(said(s, th));
    // Motion (A1): the merge and close cards open in place, pushing the page down.
    if let Some(ask) = p.merge {
        out = out.child(motion::unfold(merge_card(s, th, ask)));
    }
    if p.confirm_close {
        out = out.child(motion::unfold(close_card(s, th)));
    }
    out
}

/// What the last act did, what's on its way, or why it failed.
pub(super) fn said(s: &State, th: &Theme) -> Option<El> {
    let p = &s.pulls;
    let (status, words) = if let Some((_, _, acting)) = p.acting {
        (Status::Running, th.tr(acting.doing()).to_owned())
    } else if let Some(error) = &p.act_error {
        (Status::Failed, error.clone())
    } else {
        (Status::Done, th.tr(p.done?).to_owned())
    };
    Some(
        row()
            .key("pulls-said")
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(parts::mark(th, status))
            .child(text::para(th, words, text::UI).color(th.ink2).grow(1.0).shrink()),
    )
}

fn labels(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let Some(view) = &p.page else { return el() };
    let open = view.row.state.is_open();
    let mut out = row()
        .key("pulls-labels")
        .w_full()
        .gap(space::X2)
        .center_y()
        .flex_wrap();
    for label in &view.row.labels {
        let name = label.name.clone();
        let mut chip = row()
            .key(format!("pulls-label-{}", label.name))
            .min_h(size::CHIP)
            .pl(space::X2)
            .pr(if open { space::X1 } else { space::X2 })
            .gap(space::X1)
            .center_y()
            .radius(radius::CHIP)
            .border(1.0, th.line)
            .child(text::line(th, label.name.clone(), text::UI).color(th.ink2));
        if open {
            chip = chip.child(
                motion::hover(
                    el().key(format!("pulls-unlabel-{}", label.name))
                        .role("button")
                        .label(localized!(
                            th,
                            "Remove label {}",
                            "Quitar etiqueta {}",
                            label.name
                        ))
                        .hit()
                        .size(16.0, 16.0)
                        .center()
                        .radius(radius::CHIP),
                    th.hover,
                )
                .child(icon::small(&icon::X, th.ink3))
                .on_press(move |s: &mut State| s.pulls_remove_label(name.clone())),
            );
        }
        out = out.child(chip);
    }
    if open {
        out = out.child(el().w(180.0).child(line_field(
            th,
            "pulls-add-label",
            th.tr("Add a label"),
            &p.label,
            th.tr("Add a label"),
            label_seat,
            State::pulls_add_label,
        )));
    }
    out
}

/// One of the page's actions. Held while an act is on its way or the page is read again after
/// one: it stays where it is, dimmed and not pressable, so a second click can't send it twice and
/// the header keeps its shape (Motion, A1).
pub(super) fn action(
    th: &Theme,
    key: &str,
    label: &str,
    tone: Tone,
    held: bool,
    press: impl Fn(&mut State) + 'static,
) -> El {
    if held {
        parts::Button::new(label)
            .tone(tone)
            .look(parts::Look::Disabled)
            .build(th)
            .key(key)
    } else {
        theme::button(th, key, label, tone).on_press(press)
    }
}

// Confirmation cards own the primary action until dismissed. The author
// cannot approve, and an approval already on GitHub gives way to Merge.
fn review_first(p: &Pulls) -> bool {
    p.tab == Tab::Conversation
        && p.page.as_ref().is_some_and(|page| {
            page.row.review != PrReview::Approved
                && !matches!((&p.me, &page.row.author), (Some(me),Some(who)) if me==who)
        })
}

fn actions(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let Some(view) = &p.page else { return el() };
    let state = view.row.state;
    let held = p.busy();
    let mut out = row().key("pulls-actions").gap(space::X2).center_y().justify_end();
    if state == PrState::Draft {
        out = out.child(action(
            th,
            "pulls-ready",
            th.tr("Ready for review"),
            Tone::Secondary,
            held,
            |s: &mut State| s.pulls_act(ftll_protocol::pulls::Act::Ready),
        ));
    }
    if state.is_open() {
        out = out
            .child(action(
                th,
                "pulls-close-pr",
                th.tr("Close"),
                Tone::Quiet,
                held,
                |s: &mut State| {
                    s.pulls.confirm_close = true;
                    s.pulls.merge = None;
                },
            ))
            .child({
                // The card owns the merge action while open. Keep the translated
                // button's width so Close never slides under the pointer.
                let merge = action(
                    th,
                    "pulls-merge",
                    th.tr("Merge…"),
                    if p.confirm_close || review_first(p) {
                        Tone::Secondary
                    } else {
                        Tone::Primary
                    },
                    held || p.merge.is_some() || (s.github_pulls() && !super::ready(view)),
                    |s: &mut State| s.pulls_ask_merge(true),
                );
                if p.merge.is_some() {
                    merge.opacity(0.0).inert().a11y_hidden()
                } else {
                    merge
                }
            });
    } else if state == PrState::Closed {
        out = out.child(action(
            th,
            "pulls-reopen",
            th.tr("Reopen"),
            Tone::Secondary,
            held,
            |s: &mut State| s.pulls_act(ftll_protocol::pulls::Act::Reopen),
        ));
    }
    out
}

pub(super) fn merge_card(s: &State, th: &Theme, ask: super::MergeAsk) -> El {
    let p = &s.pulls;
    let Some(view) = &p.page else { return el() };
    const METHODS: [Method; 3] = [Method::Squash, Method::Merge, Method::Rebase];
    let names: Vec<&str> = METHODS.iter().map(|m| th.tr(m.name())).collect();
    let on = METHODS.iter().position(|m| *m == ask.method).unwrap_or(0);
    // A conflict blocks the merge and says so with its mark; the rest are plain cautions.
    let warning = match view.mergeable {
        Mergeable::Conflicting => Some((
            true,
            localized!(
                th,
                "This branch conflicts with {}. Resolve the conflicts first.",
                "Hay conflictos con {}. Resuélvelos primero.",
                view.row.base
            ),
        )),
        Mergeable::Blocked => Some((
            false,
            th.tr("Required checks or reviews are missing. The merge may fail.")
                .to_owned(),
        )),
        Mergeable::Behind => Some((
            false,
            localized!(
                th,
                "This branch is behind {}, which may need it up to date.",
                "Esta rama está por detrás de {} y puede requerir una actualización.",
                view.row.base
            ),
        )),
        Mergeable::Clean | Mergeable::Unknown => None,
    };
    let conflicting = view.mergeable == Mergeable::Conflicting;
    let held = p.busy();
    let delete = ask.delete_branch;
    glass::card(
        th,
        col()
            .key("pulls-merge-card")
            .w_full()
            .px(space::X3)
            .py(space::X4)
            .gap(space::X3),
    )
    .child(
        text::line(
            th,
            localized!(
                th,
                "Merge #{} into {}",
                "Integrar #{} en {}",
                view.row.number,
                view.row.base
            ),
            text::UI_STRONG,
        )
        .color(th.ink),
    )
    .child(parts::segmented_on(
        th,
        "pulls-method",
        &names,
        on,
        |s: &mut State, i| {
            if !s.pulls.busy()
                && let Some(ask) = &mut s.pulls.merge
            {
                ask.method = METHODS[i];
            }
        },
    ))
    .child(
        row()
            .key("pulls-delete-branch")
            .role("switch")
            .label(th.tr("Delete the remote branch"))
            .hit()
            .gap(space::X2)
            .center_y()
            .child(parts::switch(th, "pulls-delete-switch", delete).label(th.tr("Delete the remote branch")))
            .child(
                text::line(
                    th,
                    localized!(
                        th,
                        "Delete remote branch {}",
                        "Eliminar la rama remota {}",
                        view.row.head
                    ),
                    text::UI,
                )
                .color(th.ink2),
            )
            .on_press(|s: &mut State| {
                if !s.pulls.busy()
                    && let Some(ask) = &mut s.pulls.merge
                {
                    ask.delete_branch = !ask.delete_branch;
                }
            }),
    )
    .children(warning.map(|(blocks, words)| {
        row()
            .key("pulls-merge-warning")
            .w_full()
            .gap(space::X2)
            .center_y()
            .children(blocks.then(|| parts::mark(th, Status::Failed)))
            .child(
                text::para(th, words, text::UI)
                    .color(if blocks { th.ink } else { th.ink2 })
                    .grow(1.0)
                    .shrink(),
            )
    }))
    .child(
        text::para(
            th,
            th.tr("The merge will fail if the branch has changed since you reviewed it."),
            text::UI,
        )
        .color(th.ink3),
    )
    .child(
        row()
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(el().grow(1.0))
            .child(action(
                th,
                "pulls-merge-cancel",
                th.tr("Cancel"),
                Tone::Quiet,
                held,
                |s: &mut State| s.pulls_ask_merge(false),
            ))
            .children((!conflicting).then(|| {
                action(
                    th,
                    "pulls-merge-go",
                    th.tr(ask.method.name()),
                    Tone::Primary,
                    held,
                    State::pulls_merge,
                )
            })),
    )
}

fn close_card(s: &State, th: &Theme) -> El {
    let number = s.pulls.number.unwrap_or_default();
    let held = s.pulls.busy();
    glass::card(
        th,
        row()
            .key("pulls-close-card")
            .w_full()
            .padding(space::X4)
            .gap(space::X2)
            .center_y(),
    )
    .child(
        text::para(
            th,
            localized!(
                th,
                "Close #{number} without merging?",
                "¿Cerrar #{number} sin integrar?"
            ),
            text::UI,
        )
        .color(th.ink)
        .grow(1.0)
        .shrink(),
    )
    .child(action(
        th,
        "pulls-close-keep",
        th.tr("Keep open"),
        Tone::Quiet,
        held,
        |s: &mut State| s.pulls.confirm_close = false,
    ))
    .child(action(
        th,
        "pulls-close-go",
        th.tr("Close it"),
        Tone::Primary,
        held,
        |s: &mut State| s.pulls_act(ftll_protocol::pulls::Act::Close),
    ))
}

fn tabs(s: &State, th: &Theme) -> El {
    let names: Vec<&str> = Tab::ALL.iter().map(|t| th.tr(t.name())).collect();
    let on = Tab::ALL.iter().position(|t| *t == s.pulls.tab).unwrap_or(0);
    el().key("pulls-tabs-wrap")
        .w_full()
        .h(size::BAR)
        .border_sides(glass::BOTTOM, th.line)
        .child(parts::tabs_within(
            th,
            "pulls-tab",
            &names,
            on,
            PAGE,
            |i, tab| tab.on_press(move |s: &mut State| s.pulls_tab(Tab::ALL[i])),
            |more, _| more,
        ))
}

pub(super) fn verdict_word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Approve => "approved",
        Verdict::RequestChanges => "requested changes",
        Verdict::Comment => "reviewed",
    }
}

fn conversation(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let Some(view) = &p.page else { return el() };
    let now = s.sidebar.now();
    let r = &view.row;
    let body = if view.body.trim().is_empty() {
        text::para(th, th.tr("No description.").to_owned(), text::READ).color(th.ink3)
    } else {
        crate::thread::markdown::view(th, &view.body, false, None)
    };
    let review = match r.review {
        PrReview::Approved => th.tr("Approved"),
        PrReview::ChangesRequested => th.tr("Changes requested"),
        PrReview::None => th.tr("No decision yet"),
    };
    let requested = if view.requested.is_empty() {
        text::line(th, th.tr("Nobody asked"), text::UI).color(th.ink2)
    } else {
        row()
            .flex_wrap()
            .shrink()
            .center_y()
            .gap(space::X2)
            .children(view.requested.iter().map(|login| {
                let mut entry = row()
                    .center_y()
                    .gap(space::X1)
                    .child(text::clipped(th, login.clone(), text::UI).color(th.ink).shrink());
                if r.state.is_open() && !p.busy() {
                    let name = login.clone();
                    entry = entry.child(
                        parts::icon_button(
                            th,
                            &icon::X,
                            &localized!(
                                th,
                                "Cancel review request for {login}",
                                "Cancelar la solicitud de revisión a {login}"
                            ),
                        )
                        .key(format!("pulls-unrequest-{login}"))
                        .on_press(move |s: &mut State| {
                            s.pulls_act(Act::Reviewers {
                                add: vec![],
                                remove: vec![name.clone()],
                            })
                        }),
                    );
                }
                entry
            }))
    };
    let facts = glass::card(th, col().key("pulls-facts").w_full())
        .child(fact(
            th,
            "pulls-fact-review",
            th.tr("Review"),
            text::line(th, review, text::UI).color(th.ink),
        ))
        .child(
            fact(th, "pulls-fact-requested", th.tr("Waiting on"), requested)
                .border_sides(glass::TOP, th.line),
        );
    // Asking for a review sits under the facts, not inside their card.
    let ask = r.state.is_open().then(|| {
        line_field(
            th,
            "pulls-add-reviewer",
            th.tr("Ask someone for a review"),
            &p.reviewer,
            th.tr("Ask for a review: a login or org/team"),
            reviewer_seat,
            State::pulls_add_reviewer,
        )
    });
    let remarks = col()
        .key("pulls-remarks")
        .w_full()
        .gap(space::X4)
        .children(view.remarks.iter().map(|remark| {
            let who = remark.author.clone().unwrap_or_else(|| th.tr("Someone").into());
            let what = th.tr(remark.verdict.map_or("commented", verdict_word));
            let mark = match remark.verdict {
                Some(Verdict::Approve) => Some(Status::Done),
                Some(Verdict::RequestChanges) => Some(Status::Failed),
                _ => None,
            };
            col()
                .key(format!("pulls-remark-{}", remark.id))
                .w_full()
                .gap(space::X2)
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .children(mark.map(|m| parts::mark(th, m)))
                        .child(text::line(th, who, text::UI_STRONG).color(th.ink))
                        .child(text::line(th, what, text::UI).color(th.ink2))
                        .child(el().grow(1.0))
                        .child(
                            text::line(
                                th,
                                crate::sidebar::threads::ago(th.language, now, remark.at),
                                text::FIGURE,
                            )
                            .color(th.ink3),
                        ),
                )
                .children(
                    (!remark.body.trim().is_empty())
                        .then(|| crate::thread::markdown::view(th, &remark.body, false, None)),
                )
        }));
    col()
        .key("pulls-conversation")
        .w_full()
        .gap(space::X6)
        .child(col().w_full().gap(space::X2).child(facts).children(ask))
        .child(body)
        .child(remarks)
        .children(view.inline.iter().map(|c| {
            let where_ = c.line.map_or_else(
                || th.tr("outdated").to_owned(),
                |n| localized!(th, "line {n}", "línea {n}"),
            );
            col()
                .w_full()
                .gap(space::X1)
                .child(
                    text::clipped(
                        th,
                        format!(
                            "{} · {} · {where_}",
                            c.author.as_deref().unwrap_or(th.tr("Someone")),
                            c.path
                        ),
                        text::UI_STRONG,
                    )
                    .color(th.ink2),
                )
                .child(text::para(th, c.body.clone(), text::UI).color(th.ink))
        }))
        .children(r.state.is_open().then(|| composer(s, th)))
}

pub(super) fn fact(th: &Theme, key: &str, name: &str, value: El) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(size::ROW + space::X1)
        .px(space::X3)
        .gap(space::X2)
        .center_y()
        .child(text::line(th, name, text::UI).color(th.ink2))
        .child(el().grow(1.0))
        .child(value)
}

/// A comment or review: the text, then Comment, Request changes and Approve.
pub(super) fn composer(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let mine = matches!((&p.me, p.page.as_ref().and_then(|v| v.row.author.as_ref())), (Some(me), Some(author)) if me == author);
    let input = text_input(&p.reply, th.text(text::READ))
        .key("pulls-reply")
        .label(th.tr("Comment or review"))
        .placeholder(th.tr("Leave a comment, or say what to change"), th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .min_h(88.0)
        .max_h(280.0)
        .on_edit(reply_seat)
        .on_submit(|s: &mut State, tx: &mut Tx| {
            if tx.mods().cmd {
                s.pulls_say(None);
            }
        });
    let mut buttons = row()
        .key("pulls-say")
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(el().grow(1.0));
    let held = p.busy();
    buttons = buttons.child(action(
        th,
        "pulls-comment",
        th.tr("Comment"),
        Tone::Secondary,
        held,
        |s: &mut State| s.pulls_say(None),
    ));
    let github = s.github_pulls();
    if github && !p.detail && p.page.as_ref().is_some_and(|page| page.row.state.is_open()) {
        buttons = buttons.child(
            super::list_state::button(
                th,
                "pulls-review".into(),
                localized!(th, "Review changes", "Revisar cambios"),
            )
            .disabled(held)
            .on_press_tx(super::review::toggle),
        );
    } else if !github {
        buttons = buttons.child(action(
            th,
            "pulls-request-changes",
            th.tr("Request changes"),
            Tone::Secondary,
            held,
            |s: &mut State| s.pulls_say(Some(Verdict::RequestChanges)),
        ));
    }
    // GitHub won't let anyone approve their own pull request.
    if !mine && !github {
        buttons = buttons.child(action(
            th,
            "pulls-approve",
            th.tr("Approve"),
            if p.merge.is_none() && !p.confirm_close && review_first(p) {
                Tone::Primary
            } else {
                Tone::Secondary
            },
            held,
            |s: &mut State| s.pulls_say(Some(Verdict::Approve)),
        ));
    }
    col()
        .key("pulls-composer")
        .w_full()
        .gap(space::X2)
        .child(glass::well(th, row().key("pulls-reply-well").w_full(), radius::CONTROL).child(input))
        .child(buttons)
}

pub(super) fn checks(s: &State, th: &Theme) -> El {
    let language = th.language;
    let Some(view) = &s.pulls.page else { return el() };
    if view.checks.is_empty() {
        return note(
            th,
            "pulls-checks-none",
            language.tr("No checks"),
            language.tr("Nothing reported on this head."),
        );
    }
    let mut card = glass::card(th, col().key("pulls-checks").w_full());
    for (at, check) in view.checks.iter().enumerate() {
        let (status, word) = match check.outcome {
            CheckOutcome::Pending => (Status::Running, language.tr("Running")),
            CheckOutcome::Passed => (Status::Done, language.tr("Passed")),
            CheckOutcome::Failed => (Status::Failed, language.tr("Failed")),
            CheckOutcome::Quiet => (Status::Idle, language.tr("Skipped")),
        };
        let mut line = row()
            .key(format!("pulls-check-{at}"))
            .w_full()
            .min_h(size::ROW + space::X1)
            .px(space::X3)
            .gap(space::X2)
            .center_y()
            .child(parts::mark(th, status))
            .child(
                text::clipped(th, check.name.clone(), text::UI)
                    .color(th.ink)
                    .shrink(),
            )
            .child(el().grow(1.0))
            .child(text::line(th, word, text::UI).color(th.ink3));
        if let Some(url) = check.url.clone() {
            line = motion::hover(line.role("link").label(check.name.clone()).hit(), th.hover).on_press_tx(
                move |s: &mut State, tx: &mut Tx| {
                    if tx.open_url(&url).is_err() {
                        s.pulls.act_error = Some(language.tr("Couldn't open the browser.").into());
                    }
                },
            );
        }
        card = card.child(if at == 0 {
            line
        } else {
            line.border_sides(glass::TOP, th.line)
        });
    }
    card
}
