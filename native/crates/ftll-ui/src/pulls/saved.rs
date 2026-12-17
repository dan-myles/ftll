//! Named, project-scoped searches on this device. Applying a view replaces the
//! list request, never the independently selected pull request or its draft.

use crate::i18n::Translate;
use ftll_protocol::{
    ProjectId,
    pulls::{Filter, MAX_QUERY, Row},
};
use rune::{El, TextEdit, col, el, row};
use serde::{Deserialize, Serialize};

use super::view::{action, line_field};
use crate::app::State;
use crate::theme::{
    Theme, icon, motion,
    parts::{self, Tone},
    radius, space, text,
};

const MAX_VIEWS: usize = 64;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Newest,
    Updated,
    Oldest,
    Largest,
    Smallest,
    Ready,
    Blocked,
}

impl Sort {
    const ALL: [Self; 7] = [
        Self::Newest,
        Self::Updated,
        Self::Oldest,
        Self::Largest,
        Self::Smallest,
        Self::Ready,
        Self::Blocked,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Newest => "Newest",
            Self::Updated => "Updated",
            Self::Oldest => "Oldest",
            Self::Largest => "Largest",
            Self::Smallest => "Smallest",
            Self::Ready => "Ready first",
            Self::Blocked => "Blocked first",
        }
    }

    pub(super) fn order(self, rows: &mut [Row]) {
        use std::cmp::Reverse;
        let size = |r: &Row| r.additions.saturating_add(r.deletions);
        match self {
            Self::Newest => rows.sort_by_key(|r| Reverse(r.number)),
            Self::Updated => rows.sort_by_key(|r| Reverse(r.updated)),
            Self::Oldest => rows.sort_by_key(|r| r.number),
            Self::Largest => rows.sort_by_key(|r| Reverse(size(r))),
            Self::Smallest => rows.sort_by_key(size),
            Self::Ready | Self::Blocked => rows.sort_by_key(|r| {
                use ftll_protocol::git::{PrChecks, PrReview, PrState};
                let blocked = r.state == PrState::Draft
                    || matches!(r.checks, PrChecks::Pending | PrChecks::Failing)
                    || r.review == PrReview::ChangesRequested;
                Reverse((blocked == (self == Self::Blocked), r.updated))
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub project: ProjectId,
    pub name: String,
    pub filter: Filter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain: Option<ftll_protocol::captain::CaptainId>,
    pub query: String,
    pub sort: Sort,
}

fn valid(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.chars().any(char::is_control)
}

pub(crate) fn parse(value: &serde_json::Value) -> Vec<Saved> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| serde_json::from_value::<Saved>(entry.clone()).ok())
        .filter(|v| {
            valid(&v.name, 320)
                && v.name.chars().count() <= 80
                && !v.name.trim().is_empty()
                && valid(&v.query, MAX_QUERY)
        })
        .take(MAX_VIEWS)
        .collect()
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    pub applied: bool,
    pub sorting: bool,
    pub sort: Sort,
    name: TextEdit,
    editing: Option<usize>,
    error: Option<&'static str>,
}

impl State {
    pub(super) fn saved_pulls(&mut self) {
        let mut matches = self
            .keys
            .remembered
            .pull_views
            .iter()
            .enumerate()
            .filter(|(_, v)| Some(&v.project) == self.pulls.open.as_ref());
        if let (Some((at, _)), None) = (matches.next(), matches.next()) {
            self.apply_view(at);
        } else {
            self.pulls.views.open = true;
            self.pulls.views.sorting = false;
        }
    }

    fn apply_view(&mut self, at: usize) {
        let Some(v) = self.keys.remembered.pull_views.get(at) else {
            return;
        };
        if self.pulls.open.as_ref() != Some(&v.project) {
            return;
        }
        self.pulls.filter = v.filter;
        self.pulls.captain = v.captain.clone();
        self.pulls.choose_swarm = false;
        self.pulls.query = self.pull_query_text(v.captain.as_ref(), &v.query);
        self.pulls.views = Menu {
            applied: true,
            sort: v.sort,
            ..Menu::default()
        };
        self.pulls.rows.clear();
        self.pulls.listed = false;
        self.pulls_list();
    }

    fn search_to_save(&mut self) -> Option<super::search::Search> {
        let error = match self.pull_search() {
            Ok(search) if valid(&search.query, MAX_QUERY) => return Some(search),
            Ok(_) => self.tr("Shorten the search before saving."),
            Err(why) => why,
        };
        self.pulls.views.error = Some(error);
        None
    }

    fn save_view(&mut self) {
        let language = self.keys.remembered.language;
        let Some(project) = self.pulls.open.clone() else {
            return;
        };
        let name = self.pulls.views.name.text.trim();
        let views = &mut self.keys.remembered.pull_views;
        let editing = self.pulls.views.editing;
        let error = if name.is_empty() || !valid(name, 320) || name.chars().count() > 80 {
            Some(language.tr("Use a name of 1 to 80 characters."))
        } else if views
            .iter()
            .enumerate()
            .any(|(i, v)| Some(i) != editing && v.project == project && v.name.eq_ignore_ascii_case(name))
        {
            Some(language.tr("This project already has a view with that name."))
        } else if editing.is_none() && views.len() >= MAX_VIEWS {
            Some(language.tr("Remove a saved view to make room."))
        } else {
            None
        };
        if error.is_some() {
            self.pulls.views.error = error;
            return;
        }
        if let Some(i) = editing {
            views[i].name = name.into();
        } else {
            let name = name.to_owned();
            let Some(search) = self.search_to_save() else {
                return;
            };
            self.keys.remembered.pull_views.push(Saved {
                project,
                name,
                filter: self.pulls.filter,
                captain: search.captain,
                query: search.query,
                sort: self.pulls.views.sort,
            });
        }
        self.finish_view_edit();
    }

    fn finish_view_edit(&mut self) {
        self.pulls.views = Menu {
            open: true,
            sort: self.pulls.views.sort,
            ..Menu::default()
        };
        self.save_remembered();
    }
}

pub(super) fn controls(s: &State, th: &Theme) -> El {
    let menu = &s.pulls.views;
    let title = if menu.open {
        th.tr("Done")
    } else {
        th.tr("Saved views")
    };
    let mut out = col().w_full().gap(space::X2).child(
        row()
            .w_full()
            .center_y()
            .child(action(th, "pulls-views", title, Tone::Quiet, false, |s| {
                s.pulls.views.sorting = false;
                s.pulls.views.open = !s.pulls.views.open
            }))
            .child(el().grow(1.0))
            .child(text::line(th, th.tr("Sort"), text::FIGURE).color(th.ink3))
            .child(
                action(
                    th,
                    "pulls-sort",
                    th.tr(menu.sort.label()),
                    Tone::Quiet,
                    false,
                    |s| {
                        s.pulls.views.sorting = !s.pulls.views.sorting;
                    },
                )
                .help(th.tr("Change the order of the loaded results")),
            ),
    );
    if !menu.open || menu.sorting {
        return out;
    }
    let editing = menu.editing;
    out = out.child(
        row()
            .w_full()
            .center_y()
            .gap(space::X1)
            .child(el().grow(1.0).w(0.0).child(line_field(
                th,
                "pulls-view-name",
                th.tr("View name"),
                &menu.name,
                th.tr("Name this view"),
                |s| &mut s.pulls.views.name,
                State::save_view,
            )))
            .child(action(
                th,
                "pulls-view-save",
                if editing.is_some() {
                    th.tr("Rename")
                } else {
                    th.tr("Save")
                },
                Tone::Secondary,
                false,
                State::save_view,
            )),
    );
    if let Some(error) = menu.error {
        out = out.child(text::para(th, error, text::UI).color(th.fail));
    }
    out
}

pub(super) fn views(s: &State, th: &Theme) -> El {
    let language = th.language;
    let p = &s.pulls;
    let mut list = col().w_full().px(space::X3).gap(space::X1);
    if p.views.sorting {
        return list.children(Sort::ALL.map(|sort| {
            let item = action(
                th,
                &format!("pulls-sort-{}", sort.label()),
                th.tr(sort.label()),
                Tone::Quiet,
                false,
                move |s| {
                    s.pulls.views.applied = false;
                    s.pulls.views.sort = sort;
                    sort.order(&mut s.pulls.rows);
                    s.pulls.views.sorting = false;
                },
            )
            .w_full();
            if p.views.sort == sort {
                item.fill(th.select)
            } else {
                item
            }
        }));
    }
    let search = s.pull_search().ok();
    let mut found = false;
    for (i, v) in s
        .keys
        .remembered
        .pull_views
        .iter()
        .enumerate()
        .filter(|(_, v)| Some(&v.project) == p.open.as_ref())
    {
        found = true;
        let active = search
            .as_ref()
            .is_some_and(|search| search.captain == v.captain && search.query == v.query)
            && v.filter == p.filter
            && v.sort == p.views.sort;
        let label = if v.query.is_empty() {
            th.tr(v.filter.name()).to_owned()
        } else {
            format!("{} · {}", th.tr(v.filter.name()), v.query)
        };
        let label = match &v.captain {
            Some(id) => format!(
                "{} · {label}",
                s.captain(id).map_or(th.tr("Unavailable swarm"), |c| &c.name)
            ),
            None => label,
        };
        let button = col()
            .key(format!("pulls-view-{i}"))
            .role("button")
            .focusable(true)
            .hit()
            .label(v.name.clone())
            .grow(1.0)
            .w(0.0)
            .padding(space::X2)
            .radius(radius::CONTROL)
            .child(text::clipped(th, &v.name, text::UI_STRONG).color(th.ink))
            .child(
                text::clipped(th, format!("{} · {label}", th.tr(v.sort.label())), text::FIGURE)
                    .color(th.ink2),
            )
            .on_press(move |s: &mut State| s.apply_view(i));
        list = list.child(
            row()
                .w_full()
                .center_y()
                .gap(space::X1)
                .child(if active {
                    button.fill(th.select)
                } else {
                    motion::hover(button, th.hover)
                })
                .child(
                    parts::icon_button(th, &icon::PENCIL, language.tr("Edit saved view"))
                        .key(format!("pulls-edit-{i}"))
                        .on_press(move |s: &mut State| {
                            let m = &mut s.pulls.views;
                            m.editing = Some(i);
                            m.error = None;
                            m.name = TextEdit::new(&s.keys.remembered.pull_views[i].name);
                        }),
                ),
        );
        if p.views.editing == Some(i) {
            list = list.child(
                row()
                    .w_full()
                    .center_y()
                    .child(action(
                        th,
                        "pulls-view-update",
                        language.tr("Use current filters"),
                        Tone::Secondary,
                        active,
                        move |s| {
                            let Some(search) = s.search_to_save() else { return };
                            let v = &mut s.keys.remembered.pull_views[i];
                            v.filter = s.pulls.filter;
                            v.captain = search.captain;
                            v.sort = s.pulls.views.sort;
                            v.query = search.query;
                            s.finish_view_edit();
                        },
                    ))
                    .child(action(
                        th,
                        "pulls-view-delete",
                        language.tr("Delete"),
                        Tone::Quiet,
                        false,
                        move |s| {
                            s.keys.remembered.pull_views.remove(i);
                            s.finish_view_edit();
                        },
                    ))
                    .child(action(
                        th,
                        "pulls-view-cancel",
                        language.tr("Cancel"),
                        Tone::Quiet,
                        false,
                        |s| s.finish_view_edit(),
                    )),
            );
        }
    }
    if !found {
        list = list.child(
            text::para(
                th,
                language.tr("Save the current filter, search and sort order on this device."),
                text::UI,
            )
            .color(th.ink2)
            .px(space::X2),
        );
    }
    list
}
