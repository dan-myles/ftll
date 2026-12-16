//! The Files tab: a search field over the tree (or, once something is typed, the streamed
//! results), and the open file in place of both with a bar to go back, edit, and open it in an
//! editor. Long lists are virtual rows, so a folder of 5,000 entries or 2,000 matches costs a
//! frame what is on screen.

use crate::i18n::Translate;
use std::borrow::Cow;

use ftll_design::theme::brand;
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
pub const OPEN_IN: &str = "files-open-in-more";
pub const OPEN_IN_GLASS: &str = "files-open-in-glass";
/// A tree row's indent per level.
const INDENT: f32 = 22.;
const TREE_ROW: f32 = 34.;
const GAP: f32 = 18.;
const META: rune::TextStyle = brand::mono(12., 400., 18.);
/// Bytes of a matched line shown before its match at most; past that it starts nearer.
const LEAD: usize = 36;

/// The tab's body, `width` wide.
pub fn tab(s: &State, th: &Theme, width: f32) -> El {
    let inset = if width < size::PANEL { space::X3 } else { space::X6 };
    let body = col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .fill(brand::palette(th).background)
        .padding(inset)
        .gap(GAP);
    if s.files.viewer.is_some() {
        return body
            .key(viewer::VIEWER)
            .child(viewer_bar(s, th, width))
            .children(notice(s, th))
            .child(viewer::body(s, th, width - inset * 2.));
    }
    if matches!(s.files.dirs.get(""), Some(Dir::MissingRoot)) {
        return body.child(motion::screen(tree(s, th)));
    }
    let searching = !s.files.search.query.text.trim().is_empty();
    let mut body = body.key("files-tab").child(search_bar(s, th));
    if searching || s.files.search.contents {
        body = body.child(search_mode(s, th));
    }
    if searching {
        return body.child(results(s, th));
    }
    if matches!(s.files.dirs.get(""), Some(Dir::Loaded { entries, .. }) if !entries.is_empty()) {
        body = body.child(root(s, th));
        if s.files.collapsed {
            return body;
        }
    }
    body.child(motion::screen(tree(s, th)))
}

fn root(s: &State, th: &Theme) -> El {
    let p = brand::palette(th);
    let Some(path) = s.selected.as_ref().and_then(|id| s.thread_folder(id)) else {
        return el();
    };
    let glyph = if s.files.collapsed {
        &icon::CHEVRON_RIGHT
    } else {
        &icon::CHEVRON_DOWN
    };
    let label = motion::hover(
        row()
            .key("files-root")
            .role("button")
            .label(path.clone())
            .focusable(true)
            .hit()
            .center_y()
            .shrink()
            .min_w(0.)
            .gap(space::X2)
            .radius(brand::RADIUS_KEY),
        p.accent,
    )
    .child(
        text::clipped(th, path.clone(), META)
            .shrink()
            .color(p.muted_foreground),
    )
    .child(icon::small(glyph, p.muted_foreground))
    .on_press(|s: &mut State| s.files.collapsed = !s.files.collapsed);
    row()
        .w_full()
        .center_y()
        .gap(space::X2)
        .child(label)
        .child(el().grow(1.))
        .child(
            parts::icon_button(th, &icon::COPY, th.tr("Copy path"))
                .key("files-copy-root")
                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(path.clone())),
        )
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
    let p = brand::palette(th);
    let label = if search.contents {
        th.tr("Search in files")
    } else {
        th.tr("Search files and folders")
    };
    let field = text_input(&search.query, th.text(brand::BODY))
        .key(SEARCH_FIELD)
        .label(label)
        .placeholder(label, p.muted_foreground)
        .color(p.foreground)
        .caret(p.foreground, th.select)
        .shrink()
        .min_w(0.)
        .h(size::CONTROL)
        .on_edit(|s: &mut State| &mut s.files.search.query)
        .single_line()
        .grow(1.);
    let mut bar = row()
        .key("files-search")
        .w_full()
        .h(46.)
        .px(14.)
        .gap(space::X3)
        .center_y()
        .fill(p.well)
        .border(1., p.input)
        .radius(brand::RADIUS_CARD)
        .child(icon::icon(&icon::SEARCH, p.muted_foreground))
        .child(field);
    if search.query.text.is_empty() {
        let hint = s
            .keys
            .label(super::keys::GOTO)
            .unwrap_or_else(|| th.tr("Go to file").into());
        bar = bar.child(
            motion::hover(
                row()
                    .key("files-goto")
                    .role("button")
                    .label(th.tr("Go to file"))
                    .focusable(true)
                    .hit()
                    .h(size::CONTROL)
                    .center_y()
                    .px(space::X1)
                    .radius(brand::RADIUS_KEY),
                p.accent,
            )
            .child(text::line(th, hint, META).color(p.muted_foreground))
            .on_press_tx(State::open_goto),
        );
    } else if search.error.is_none() && search.active.is_none() {
        let count = if search.contents {
            search.hits.len() - search.files.len()
        } else {
            search.names.len()
        };
        let summary = match count {
            0 => th.tr("No matches").to_owned(),
            1 => localized!(th, "1 match", "1 coincidencia"),
            n => localized!(th, "{n} matches", "{n} coincidencias"),
        };
        bar = bar.child(
            text::line(th, summary, META)
                .key("files-search-summary")
                .color(p.muted_foreground),
        );
    }
    bar.children(crate::search::clear_button(
        th,
        SEARCH_FIELD,
        &search.query,
        |s| {
            s.files.search.query = Default::default();
            s.files_search();
        },
    ))
}

fn search_mode(s: &State, th: &Theme) -> El {
    let search = &s.files.search;
    let mode = parts::segmented_on(
        th,
        "files-mode",
        &[th.tr("Files"), th.tr("Contents")],
        usize::from(search.contents),
        |s: &mut State, n| s.files_search_mode(n == 1),
    );
    let bar = row().w_full().gap(space::X1).center_y().child(mode);
    if !search.contents {
        return bar;
    }
    bar.child(el().grow(1.))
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
    let version = (s.files.rows_version, s.files.last_path.as_deref(), theme::key(th));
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
                    TREE_ROW,
                    |s: &State, i| {
                        s.files.rows.get(i).map_or(Cow::Borrowed("tree-gone"), |r| {
                            Cow::Owned(format!("tree-{}", r.path))
                        })
                    },
                    move |s: &State, i| {
                        let Some(r) = s.files.rows.get(i) else { return el() };
                        let selected = s.files.last_path.as_ref() == Some(&r.path);
                        memo(
                            format!("tree-{}", r.path),
                            (r, selected, theme::key(&theme)),
                            || tree_row(&theme, r, selected),
                        )
                    },
                )
                .virtual_rows_version(version),
        )
}

fn tree_row(th: &Theme, r: &Row, selected: bool) -> El {
    let p = brand::palette(th);
    let indent = space::X3 + f32::from(r.depth.min(9)) * INDENT;
    if r.cut {
        return row()
            .key(format!("tree-{}", r.path))
            .w_full()
            .h(TREE_ROW)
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
    let glyph = match (r.kind, r.open) {
        (EntryKind::Dir, true) => &icon::CHEVRON_DOWN,
        (EntryKind::Dir, false) => &icon::FOLDER,
        _ => &icon::FILE_TEXT,
    };
    let ink = if r.ignored || r.kind == EntryKind::Link {
        p.muted_foreground
    } else {
        p.foreground
    };
    let path = r.path.clone();
    let kind = r.kind;
    let line = motion::hover(
        row()
            .key(format!("tree-{}", r.path))
            .role("treeitem")
            .label(r.path.clone())
            .a11y_selected(selected)
            .focusable(kind != EntryKind::Link)
            .hit()
            .w_full()
            .h(TREE_ROW)
            .pl(indent)
            .pr(space::X3)
            .gap(space::X3)
            .center_y()
            .radius(brand::RADIUS_CARD),
        p.accent,
    );
    let line = if selected { line.fill(p.input) } else { line };
    let line = line
        .child(icon::icon(glyph, p.muted_foreground))
        .child(
            text::clipped(th, r.name.clone(), brand::geist(14., 400., 22.))
                .color(ink)
                .shrink(),
        )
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
    let p = brand::palette(th);
    let mut body = col()
        .key("files-results-scroll")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec { stick_bottom: false });
    let mut summary = search.error.clone().unwrap_or_default();
    if let Some(done) = &search.done {
        let stopped = match done.stopped {
            Some(GrepStop::Matches) => th.tr("Showing the first matches only."),
            Some(GrepStop::Budget) => th.tr("Search stopped after 10 seconds."),
            Some(GrepStop::Lost) => th.tr("The machine disconnected during the search."),
            None => "",
        };
        summary.push_str(stopped);
        if done.partial {
            if !summary.is_empty() {
                summary.push(' ');
            }
            summary.push_str(th.tr("The folder has more files than are indexed."));
        }
    } else if search.active.is_some() {
        summary = th.tr("Searching…").into();
    }
    if !summary.is_empty() {
        body = body.child(
            text::para(th, summary, text::UI)
                .key("files-search-status")
                .color(p.muted_foreground)
                .pb(space::X3),
        );
    }
    if !search.contents {
        return body.children(search.names.iter().map(|found| {
            let path = found.path.clone();
            let directory = found.directory;
            super::goto::match_row(th, found, false)
                .key(format!("files-name-{path}"))
                .on_press(move |s: &mut State| s.files_pick(&path, directory))
        }));
    }
    let theme = *th;
    let version = (search.version, theme::key(th));
    let list = col()
        .key("files-results")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            search.hits.len(),
            TREE_ROW,
            |s: &State, i| Cow::Owned(s.files.search.key(i)),
            move |s: &State, i| {
                let Some(hit) = s.files.search.hits.get(i).copied() else {
                    return el();
                };
                hit_row(s, &theme, hit)
            },
        )
        .virtual_rows_version(version);
    body.child(list)
}

fn hit_row(s: &State, th: &Theme, hit: Hit) -> El {
    let p = brand::palette(th);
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
                    .h(TREE_ROW)
                    .px(space::X3)
                    .gap(space::X2)
                    .center_y()
                    .radius(radius::CONTROL),
                th.hover,
            )
            .child(icon::icon(&icon::FILE_TEXT, p.muted_foreground))
            .child(
                text::clipped(th, file.path.clone(), brand::geist(15., 550., 24.))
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
                        .color(p.chart_3)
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
                    .h(TREE_ROW)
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
                text::clipped(th, shown.trim_end().to_owned(), brand::CODE)
                    .color(p.foreground)
                    .spans(spans)
                    .shrink(),
            )
            .on_press(move |s: &mut State| s.files_open(&path, Some(line)))
        }
    }
}

/// Keep the file name when the parent path has to truncate.
fn viewer_bar(s: &State, th: &Theme, width: f32) -> El {
    let Some(v) = &s.files.viewer else { return el() };
    let p = brand::palette(th);
    let (dir, name) = v.path.rsplit_once('/').unwrap_or(("", v.path.as_str()));
    let compact = width < size::PANEL;
    let mut bar = row()
        .key("files-viewer-bar")
        .w_full()
        .min_h(size::CONTROL)
        .gap(if compact { space::X1 } else { 10. })
        .center_y();
    if v.edit.is_none() {
        bar = bar.child(
            parts::icon_button(th, &icon::CHEVRON_LEFT, th.tr("Back to the files"))
                .key("files-back")
                .on_press(State::files_close_viewer),
        );
    }
    bar = bar.child(
        row()
            .key("files-path")
            .role("heading")
            .label(v.path.clone())
            .grow(1.)
            .shrink()
            .min_w(0.)
            .center_y()
            .children((!compact && !dir.is_empty()).then(|| {
                let path = format!("{} / ", dir.replace('/', " / "));
                text::clipped(th, path, brand::CODE)
                    .color(p.muted_foreground)
                    .shrink()
            }))
            .child(text::clipped(th, name, brand::CODE).color(p.foreground).shrink()),
    );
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
    if v.editable() && v.edit.is_none() {
        let edit = if compact {
            parts::icon_button(th, &icon::PENCIL, th.tr("Edit this file"))
        } else {
            theme::button(th, "files-edit", th.tr("Edit"), Tone::Secondary)
        };
        bar = bar.child(edit.key("files-edit").on_press_tx(State::files_edit));
    }
    if v.edit.is_none() && s.files_favorite().is_some() {
        bar = bar.child(
            theme::button_keys(
                th,
                OPEN_IN,
                th.tr("Open in"),
                Tone::Secondary,
                parts::Keys::Text("⌄"),
            )
            .on_press(|s: &mut State| s.files.open_in = !s.files.open_in),
        );
    }
    bar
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
        let mut entries = Vec::new();
        if let Some(machine) = remote_machine(s) {
            entries.push(Entry::Heading(localized!(
                th,
                "Open on {machine} in",
                "Abrir en {machine} con"
            )));
        }
        let favorite = s.files_favorite();
        for editor in editors {
            let id = editor.id.clone();
            let label = if id == "files" {
                if editors.len() > 1 {
                    entries.push(Entry::Separator);
                }
                localized!(th, "Show in {}", "Mostrar en {}", editor.name)
            } else {
                editor.name.clone()
            };
            let mut entry = Entry::item(format!("open-in-{id}"), label, move |s: &mut State, _| {
                s.files_open_in(id.clone())
            });
            if favorite == Some(editor)
                && let Some(keys) = s.keys.label(super::keys::OPEN_FAVORITE)
            {
                entry = entry.hint(&keys);
            }
            entries.push(entry);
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
