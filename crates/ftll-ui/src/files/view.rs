//! The Files tab: a search field over the tree (or, once something is typed, the streamed
//! results), and the open file in place of both with a bar to go back, edit, and open it in an
//! editor. Long lists are virtual rows, so a folder of 5,000 entries or 2,000 matches costs a
//! frame what is on screen.

use crate::i18n::Translate;
use std::borrow::Cow;

use ftll_protocol::files::{EntryKind, GrepStop};
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, memo, row, text_input};

use super::viewer::{self, Shown};
use super::{Dir, Hit, Row, RowNote};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, motion, radius, size, space, text};
use crate::widgets::{Entry, MenuAt, menu};

/// The search field's key, for focus.
pub const SEARCH_FIELD: &str = "files-search-input";
/// The Open in button's key, which its menu opens below.
pub const OPEN_IN: &str = "files-open-in";
pub const OPEN_IN_GLASS: &str = "files-open-in-glass";
/// A tree row's indent per level.
const INDENT: f32 = 14.0;
/// Bytes of a matched line shown before its match at most; past that it starts nearer.
const LEAD: usize = 36;

/// The tab's body, `width` wide.
pub fn tab(s: &State, th: &Theme, width: f32) -> El {
    if s.files.viewer.is_some() {
        return col()
            .key(viewer::VIEWER)
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(viewer_bar(s, th))
            .children(notice(s, th))
            .child(viewer::body(s, th, width));
    }
    if matches!(s.files.dirs.get(""), Some(Dir::MissingRoot)) {
        return motion::screen(tree(s, th));
    }
    let searching = !s.files.search.query.text.trim().is_empty();
    col()
        .key("files-tab")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(search_bar(s, th))
        .child(if searching {
            results(s, th)
        } else {
            motion::screen(tree(s, th))
        })
}

fn notice(s: &State, th: &Theme) -> Option<El> {
    let message = s.files.notice.as_ref()?;
    Some(
        row()
            .key("files-notice")
            .w_full()
            .px(space::X4)
            .py(space::X2)
            .gap(space::X2)
            .border_sides(glass::BOTTOM, th.line)
            .child(parts::mark(th, theme::Status::Failed))
            .child(
                text::para(th, message.clone(), text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            ),
    )
}

/// A toggle in the search bar: lit while on.
fn toggle(th: &Theme, key: &str, label: &str, name: &str, on: bool, press: fn(&mut State)) -> El {
    let t = row()
        .key(key.to_owned())
        .role("switch")
        .label(name.to_owned())
        .a11y_selected(on)
        .focusable(true)
        .hit()
        .h(size::ICON_BUTTON)
        .min_w(size::ICON_BUTTON)
        .px(space::X1)
        .center()
        .radius(radius::CONTROL);
    let t = if on {
        glass::lit(th, t)
    } else {
        motion::hover(t, th.hover)
    };
    t.child(text::line(th, label, text::CODE).color(if on { th.ink } else { th.ink3 }))
        .on_press(press)
}

fn search_bar(s: &State, th: &Theme) -> El {
    let search = &s.files.search;
    let field = text_input(&search.query, th.text(text::UI))
        .key(SEARCH_FIELD)
        .label(th.tr("Search in files"))
        .placeholder(th.tr("Search in files"), th.ink3)
        .color(th.ink)
        .shrink()
        .min_w(0.0)
        .h(size::CONTROL)
        .px(space::X2)
        .on_edit(|s: &mut State| &mut s.files.search.query)
        .single_line()
        .grow(1.0);
    row()
        .key("files-search")
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .gap(space::X1)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(
            glass::well(th, row(), radius::CONTROL)
                .grow(1.0)
                .shrink()
                .center_y()
                .pl(space::X2)
                .child(icon::small(&icon::SEARCH, th.ink3))
                .child(field)
                .children(crate::search::clear_button(
                    th,
                    SEARCH_FIELD,
                    &search.query,
                    |s| {
                        s.files.search.query = Default::default();
                        s.files_search();
                    },
                )),
        )
        .child(toggle(
            th,
            "files-search-case",
            "Aa",
            th.tr("Match case"),
            search.case_sensitive,
            State::files_toggle_case,
        ))
        .child(toggle(
            th,
            "files-search-regex",
            ".*",
            th.tr("Regular expression"),
            search.regex,
            State::files_toggle_regex,
        ))
}

fn tree(s: &State, th: &Theme) -> El {
    let note = |key: &'static str, words: &str| {
        text::para(th, words.to_owned(), text::UI)
            .key(key)
            .color(th.ink2)
            .padding(space::X5)
    };
    match s.files.dirs.get("") {
        None | Some(Dir::Loading) => return note("files-loading", th.tr("Loading files…")),
        Some(Dir::MissingRoot) => {
            let Some(thread) = s.thread().map(|view| &view.thread) else {
                return note("files-missing", th.tr("This folder is no longer available."));
            };
            // A worktree can disappear while its project and sibling threads remain healthy.
            let project = thread.project.clone();
            let private = thread.workspace.is_some()
                || s.store
                    .shell
                    .projects
                    .iter()
                    .find(|p| p.id == project)
                    .is_none_or(|p| p.checkouts.len() > 1 || p.sidebar.archived);
            let (reason, action) = if private {
                (
                    th.tr("Move this thread to a project with a working checkout."),
                    crate::theme::button(
                        th,
                        "files-move-thread",
                        th.tr("Move to project"),
                        crate::theme::parts::Tone::Primary,
                    )
                    .on_press(|s: &mut State| {
                        if let Some(thread) = s.selected.clone() {
                            s.choose_project(thread);
                        }
                    }),
                )
            } else {
                (
                    th.tr("Archive the project to hide it from the sidebar. Its threads are kept."),
                    crate::theme::button(
                        th,
                        "files-archive-project",
                        th.tr("Archive project"),
                        crate::theme::parts::Tone::Primary,
                    )
                    .on_press(move |s: &mut State| s.archive_project(project.clone(), true)),
                )
            };
            return crate::widgets::recovery(
                th,
                th.tr("This folder is no longer available."),
                reason,
                action,
            )
            .key("files-missing")
            .padding(space::X5);
        }
        Some(Dir::Failed(message)) => {
            return crate::widgets::retry(
                th,
                "files-retry",
                th.tr("Couldn't list this folder"),
                message,
                |s| {
                    if matches!(s.files.dirs.get(""), Some(Dir::Failed(_))) && s.outbox.is_some() {
                        s.files.dirs.remove("");
                        s.files_load("");
                    }
                },
            )
            .key("files-failed")
            .padding(space::X5);
        }
        Some(Dir::Loaded { entries, .. }) if entries.is_empty() => {
            return note("files-empty", th.tr("This thread's folder is empty."));
        }
        _ => {}
    }
    let theme = *th;
    let version = s.files.rows_version;
    col()
        .key("files-tree-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key("files-tree")
                .role("tree")
                .w_full()
                .py(space::X1)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    s.files.rows.len(),
                    size::ROW,
                    |s: &State, i| {
                        s.files.rows.get(i).map_or(Cow::Borrowed("tree-gone"), |r| {
                            Cow::Owned(format!("tree-{}", r.path))
                        })
                    },
                    move |s: &State, i| {
                        let Some(r) = s.files.rows.get(i) else { return el() };
                        memo(format!("tree-{}", r.path), (r, theme::key(&theme)), || {
                            tree_row(&theme, r)
                        })
                    },
                )
                .virtual_rows_version(version),
        )
}

fn tree_row(th: &Theme, r: &Row) -> El {
    let indent = space::X3 + f32::from(r.depth) * INDENT;
    if r.cut {
        return row()
            .key(format!("tree-{}", r.path))
            .w_full()
            .h(size::ROW)
            .pl(indent + space::X4 + space::X2)
            .center_y()
            .child(
                text::clipped(
                    th,
                    localized!(
                        th,
                        "Only the first {} entries are listed",
                        "Solo se muestran las primeras {} entradas",
                        ftll_protocol::files::MAX_ENTRIES
                    ),
                    text::FIGURE,
                )
                .color(th.ink3),
            );
    }
    // A folder's chevron says it opens; a file gets the same room and no icon, which would say
    // only "file" on every row.
    let glyph = match (r.kind, r.open) {
        (EntryKind::Dir, true) => Some(&icon::CHEVRON_DOWN),
        (EntryKind::Dir, false) => Some(&icon::CHEVRON_RIGHT),
        _ => None,
    };
    let ink = if r.ignored || r.kind == EntryKind::Link {
        th.ink3
    } else {
        th.ink
    };
    let path = r.path.clone();
    let kind = r.kind;
    let line = motion::hover(
        row()
            .key(format!("tree-{}", r.path))
            .role("treeitem")
            .label(r.path.clone())
            .a11y_selected(false)
            .focusable(kind != EntryKind::Link)
            .hit()
            .w_full()
            .h(size::ROW)
            .pl(indent)
            .pr(space::X3)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .child(match glyph {
        Some(glyph) => icon::small(glyph, th.ink3),
        None => el().size(icon::SMALL, icon::SMALL),
    })
    .child(text::clipped(th, r.name.clone(), text::UI).color(ink).shrink())
    .children(r.note.clone().map(|note| {
        text::clipped(
            th,
            match note {
                RowNote::Loading => th.tr("Loading").to_owned(),
                RowNote::Failed(error) => error,
            },
            text::FIGURE,
        )
        .color(th.ink3)
        .shrink()
    }));
    match kind {
        EntryKind::Dir => line.on_press(move |s: &mut State| s.files_toggle_dir(&path)),
        EntryKind::File => line.on_press(move |s: &mut State| s.files_open(&path, None)),
        EntryKind::Link => line,
    }
}

fn results(s: &State, th: &Theme) -> El {
    let search = &s.files.search;
    let found: usize = search.files.iter().map(|f| f.matches.len()).sum();
    let summary = match (&search.error, &search.done, search.active.is_some()) {
        (Some(error), ..) => error.clone(),
        (None, Some(done), _) => {
            let mut line = match found {
                0 => th.tr("No matches").to_owned(),
                1 => "1 match".to_owned(),
                n => localized!(
                    th,
                    "{n} matches in {} files",
                    "{n} coincidencias en {} archivos",
                    search.files.len()
                ),
            };
            match done.stopped {
                Some(GrepStop::Matches) => line.push_str(th.tr(", the first ones only")),
                Some(GrepStop::Budget) => line.push_str(th.tr(", searched for 10 s and stopped")),
                Some(GrepStop::Lost) => line.push_str(th.tr(", cut off: the machine's link dropped")),
                None => {}
            }
            if done.partial {
                line.push_str(". The folder has more files than are indexed.");
            }
            line
        }
        (None, None, true) => localized!(th, "Searching, {found} so far", "Buscando, {found} hasta ahora"),
        (None, None, false) => String::new(),
    };
    let head = row()
        .key("files-search-summary")
        .w_full()
        .px(space::X4)
        .py(space::X2)
        .child(
            text::para(th, summary, text::FIGURE)
                .color(th.ink3)
                .grow(1.0)
                .shrink(),
        );
    let theme = *th;
    let version = search.version;
    let list = col()
        .key("files-results")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            search.hits.len(),
            size::ROW,
            |s: &State, i| Cow::Owned(s.files.search.key(i)),
            move |s: &State, i| {
                let Some(hit) = s.files.search.hits.get(i).copied() else {
                    return el();
                };
                hit_row(s, &theme, hit)
            },
        )
        .virtual_rows_version(version);
    col()
        .key("files-results-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(head)
        .child(list)
}

fn hit_row(s: &State, th: &Theme, hit: Hit) -> El {
    let search = &s.files.search;
    match hit {
        Hit::File(f) => {
            let file = &search.files[f];
            let path = file.path.clone();
            motion::hover(
                row()
                    .key(format!("hit-file-{}", file.path))
                    .role("button")
                    .label(file.path.clone())
                    .hit()
                    .w_full()
                    .h(size::ROW)
                    .px(space::X3)
                    .gap(space::X2)
                    .center_y()
                    .radius(radius::CONTROL),
                th.hover,
            )
            .child(
                text::clipped(th, file.path.clone(), text::UI_STRONG)
                    .color(th.ink)
                    .shrink(),
            )
            .child(text::line(th, file.matches.len().to_string(), text::FIGURE).color(th.ink3))
            .on_press(move |s: &mut State| s.files_open(&path, None))
        }
        Hit::Line(f, m) => {
            let file = &search.files[f];
            let found = &file.matches[m];
            // Indentation, or a long run before the match, would push it out of a narrow panel:
            // start the line a little before it, behind an ellipsis, the ranges moved too.
            let trimmed = found.text.trim_start();
            let mut cut = found.text.len() - trimmed.len();
            let first = found.ranges.first().map_or(0, |r| r.0 as usize);
            let lead = if first > cut + LEAD {
                cut = first - LEAD / 3;
                while !found.text.is_char_boundary(cut) {
                    cut -= 1;
                }
                "…"
            } else {
                ""
            };
            let shown = format!("{lead}{}", &found.text[cut..]);
            // Byte `a` of the line is byte `a - shift` of what is shown.
            let (cut, shift) = (cut as u32, (cut - lead.len()) as u32);
            let spans: Vec<rune::Span> = found
                .ranges
                .iter()
                .filter(|(a, b)| a < b && *a >= cut && (*b as usize) <= found.text.len())
                .map(|&(a, b)| {
                    rune::Span::new((a - shift) as usize, (b - shift) as usize)
                        .color(th.ink)
                        .weight(text::UI_STRONG.weight)
                })
                .collect();
            let (path, line) = (file.path.clone(), found.line);
            motion::hover(
                row()
                    .key(format!("hit-{}-{}", file.path, found.line))
                    .role("button")
                    .label(format!("{}:{}", file.path, found.line))
                    .hit()
                    .w_full()
                    .h(size::ROW)
                    .pl(space::X3 + space::X2)
                    .pr(space::X3)
                    .gap(space::X2)
                    .center_y()
                    .radius(radius::CONTROL),
                th.hover,
            )
            .child(
                text::line(th, found.line.to_string(), text::CODE)
                    .color(th.ink3)
                    .min_w(space::X6),
            )
            .child(
                text::clipped(th, shown.trim_end().to_owned(), text::CODE)
                    .color(th.ink2)
                    .spans(spans)
                    .shrink(),
            )
            .on_press(move |s: &mut State| s.files_open(&path, Some(line)))
        }
    }
}

/// The viewer's bar: back to the files, the path, then Edit (or Save and Cancel) and Open in.
fn viewer_bar(s: &State, th: &Theme) -> El {
    let Some(v) = &s.files.viewer else { return el() };
    let back = parts::icon_button(th, &icon::CHEVRON_LEFT, th.tr("Back to the files"))
        .key("files-back")
        .on_press(|s: &mut State| s.files_close_viewer());
    let mut bar = row()
        .key("files-viewer-bar")
        .w_full()
        .h(size::BAR)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(back)
        .child({
            // The name first, so narrow it still says which file; its folder quiet after it.
            let (dir, name) = v.path.rsplit_once('/').unwrap_or(("", v.path.as_str()));
            row()
                .key("files-path")
                .role("heading")
                .label(v.path.clone())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X2)
                .center_y()
                .child(text::line(th, name, text::UI_STRONG).color(th.ink))
                .child(text::clipped(th, dir, text::FIGURE).color(th.ink3).shrink())
        });
    if v.shown == Shown::Markdown && v.edit.is_none() {
        bar = bar.child(
            theme::button(
                th,
                "files-markdown-source",
                if v.source {
                    th.tr("Preview")
                } else {
                    th.tr("Source")
                },
                Tone::Quiet,
            )
            .on_press(|s: &mut State| {
                if let Some(v) = &mut s.files.viewer {
                    v.source = !v.source;
                }
            }),
        );
    }
    if v.edit.is_some() {
        let saving = v.saving.is_some();
        bar = bar
            .child(
                theme::button(th, "files-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(|s: &mut State| s.files_cancel_edit()),
            )
            .child(
                theme::button_keys(
                    th,
                    "files-save",
                    if saving { th.tr("Saving") } else { th.tr("Save") },
                    Tone::Primary,
                    parts::Keys::Text("⌘S"),
                )
                .on_press(|s: &mut State| s.files_save()),
            );
    } else {
        if v.editable() {
            bar = bar.child(
                parts::icon_button(th, &icon::PENCIL, th.tr("Edit this file"))
                    .key("files-edit")
                    .on_press_tx(|s: &mut State, tx: &mut Tx| s.files_edit(tx)),
            );
        }
        bar = bar.children(open_in(s, th));
    }
    bar
}

/// Open in: the favourite editor's name, and a chevron for the others. On another machine it
/// says which, since that is where the editor opens.
fn open_in(s: &State, th: &Theme) -> Option<El> {
    let favorite = s.files_favorite()?;
    let label = match remote_machine(s) {
        Some(machine) => localized!(
            th,
            "Open in {} on {machine}",
            "Abrir en {} en {machine}",
            favorite.name
        ),
        None => localized!(th, "Open in {}", "Abrir en {}", favorite.name),
    };
    let id = favorite.id.clone();
    let main = motion::hover(
        row()
            .key("files-open-in-main")
            .role("button")
            .label(label.clone())
            .focusable(true)
            .hit()
            .h_full()
            .pl(space::X3)
            .pr(space::X2)
            .center_y(),
        th.hover,
    )
    .child(text::clipped(th, label, text::UI).color(th.ink).shrink())
    .on_press(move |s: &mut State| s.files_open_in(id.clone()));
    let chevron = motion::hover(
        row()
            .key("files-open-in-more")
            .role("button")
            .label(th.tr("More editors"))
            .focusable(true)
            .hit()
            .h_full()
            .px(space::X1 + 2.0)
            .center()
            .border_sides(glass::LEFT, th.line),
        th.hover,
    )
    .child(icon::small(&icon::CHEVRON_DOWN, th.ink2))
    .on_press(|s: &mut State| s.files.open_in = !s.files.open_in);
    Some(
        row()
            .key(OPEN_IN)
            .h(size::CHIP + 4.0)
            .shrink()
            .radius(radius::pill(size::CHIP + 4.0))
            .clip_rounded(radius::pill(size::CHIP + 4.0))
            .border(1.0, th.line_strong)
            .child(main)
            .child(chevron),
    )
}

/// The name of the open thread's machine, when it isn't the home machine.
pub fn remote_machine(s: &State) -> Option<String> {
    let id = crate::machines::thread::of_selected(s)?;
    if crate::machines::home(s) == Some(&id) || crate::machines::machine(s, &id).is_none() {
        return None;
    }
    Some(crate::machines::name_of(s, &id))
}

fn close_open_in(s: &mut State) {
    s.files.open_in = false;
}

fn admit_open_in(s: &mut State) {
    crate::theme::glass::BlurSlot::admit(s, OPEN_IN_GLASS, |s: &mut State| {
        (&mut s.appearance.blur, &mut s.files.goto.admission)
    });
}

/// The Open in menu and Go to file, over the window.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    let mut out = Vec::new();
    if s.files.open_in
        && s.files.viewer.is_some()
        && let Some(editors) = &s.files.editors
    {
        let th = glass::admitted(th, s.files.goto.admission);
        let mut entries = vec![Entry::Heading(match remote_machine(s) {
            Some(machine) => localized!(th, "Open on {machine} in", "Abrir en {machine} con"),
            None => th.tr("Open in").to_owned(),
        })];
        for editor in editors {
            let id = editor.id.clone();
            entries.push(Entry::item(
                format!("open-in-{}", editor.id),
                editor.name.clone(),
                move |s: &mut State, _| s.files_open_in(id.clone()),
            ));
        }
        out.push(menu(
            &th,
            OPEN_IN_GLASS,
            &MenuAt::Below(OPEN_IN.into()),
            entries,
            close_open_in,
            admit_open_in,
        ));
    }
    out.push(super::goto::view(s, th, window));
    out
}
