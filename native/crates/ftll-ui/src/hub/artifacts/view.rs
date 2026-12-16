//! The Artifacts tab drawn: the index in the overview's column, the reader, and the comment rail.

use crate::i18n::Translate;
use ftll_design::theme::brand::{self, palette};
use std::hash::{Hash, Hasher};

use ftll_protocol::hub::artifact::{Anchor, Artifact, Comment, Kind, Share};
use ftll_protocol::hub::memory::Actor;
use std::borrow::Cow;

use rune::{El, GrowthSpec, ScrollSpec, SurfaceFit, col, el, row, text_input};

use super::json::{self, Leaf};
use super::{Opened, PicKey, Picture};
use crate::app::State;
use crate::hub::overview::ago;
use crate::theme::parts::{self, Keys, Lamp, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, radius, size, space, text};

/// The reader's measure, as the transcript's.
const MEASURE: f32 = 763.0;
/// The index's width, beside the sidebar, while it shows.
pub const INDEX: f32 = 225.0;
/// Windows narrower than this keep the document wide: the index folds into a picker.
pub const WIDE: f32 = 1360.0;

/// Whether the index shows in the page's left column in a window `width` points wide; when it
/// doesn't, the reader's title is a picker.
pub fn index_shown(s: &State, width: f32) -> bool {
    !s.hub.artifacts.expanded && width >= WIDE && !empty(s)
}

fn empty(s: &State) -> bool {
    let a = &s.hub.artifacts;
    a.open.is_none() && a.error.is_none() && a.listing.as_ref().is_some_and(|l| l.artifacts.is_empty())
}

pub(crate) fn full_studio(s: &State) -> bool {
    let a = &s.hub.artifacts;
    a.expanded && s.artifacts_on_screen() && a.open.as_ref().is_some_and(|o| studio_live(s, o))
}

/// A kind as the user reads it.
pub fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Markdown => "Markdown",
        Kind::Html => "HTML",
        Kind::Json => "JSON",
        Kind::Image => "Image",
        Kind::CodeRef => "Code",
        Kind::FileRef => "File",
    }
}

/// Who wrote something, as the user reads it.
fn by(actor: Actor) -> &'static str {
    match actor {
        Actor::User => "you",
        Actor::Pm => "the orchestrator",
        Actor::Captain => "a captain",
        Actor::Worker => "an agent",
        Actor::Errand => "an errand",
        Actor::Dream => "a dream",
        Actor::System => "FTLL",
    }
}

fn row_for(s: &State, th: &Theme, artifact: &Artifact) -> El {
    let picked = s.hub.artifacts.pick.as_deref() == Some(artifact.slug.as_str());
    let p = palette(th);
    let live = picked && s.hub.artifacts.open.as_ref().is_some_and(|o| studio_live(s, o));
    let kind = if live {
        th.tr("Live")
    } else {
        th.tr(kind_word(artifact.kind))
    };
    let extra = match artifact.open_comments {
        0 => ago(s.sidebar.now(), artifact.updated),
        1 => localized!(th, "1 comment", "1 comentario"),
        n => localized!(th, "{n} comments", "{n} comentarios"),
    };
    let slug = artifact.slug.clone();
    let glyph = match artifact.kind {
        Kind::Html => &icon::GLOBE,
        Kind::Json | Kind::CodeRef => &icon::TERMINAL,
        Kind::Image | Kind::FileRef => &icon::FILE_SEARCH,
        Kind::Markdown => &icon::FILE_TEXT,
    };
    let r = row()
        .key(format!("artifact-row-{}", artifact.slug))
        .role("button")
        .label(artifact.title.clone())
        .focusable(true)
        .hit()
        .center_y()
        .w_full()
        .gap(12.)
        .px(12.)
        .py(10.)
        .radius(brand::RADIUS_CARD)
        .child(icon::small(glyph, p.muted_foreground))
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(1.)
                .child(
                    text::clipped(th, artifact.title.clone(), brand::geist(15., 480., 23.))
                        .color(p.foreground),
                )
                .child(
                    text::clipped(th, format!("{kind} · {extra}"), text::NEW_THREAD_META)
                        .color(p.muted_foreground),
                ),
        )
        .on_press(move |s: &mut State| s.artifact_pick(slug.clone()));
    motion::enter(if picked {
        r.fill(p.input)
    } else {
        motion::hover(r, p.accent)
    })
}

/// One row of the index.
#[derive(Debug, Clone, Copy)]
enum Entry {
    Heading(Group),
    /// "Nothing published yet."
    None,
    /// An artifact, by its place in the listing, or in the archived ones.
    Artifact {
        archived: bool,
        at: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Group {
    Pinned,
    All,
    Archived,
}

/// The index's rows in order: pinned, then the rest, then the archived when shown.
fn entries(s: &State) -> Vec<Entry> {
    let artifacts = &s.hub.artifacts;
    let all = artifacts
        .listing
        .as_ref()
        .map(|l| l.artifacts.as_slice())
        .unwrap_or_default();
    let mut out = Vec::with_capacity(all.len() + 4);
    let pinned = |pinned: bool| {
        all.iter()
            .enumerate()
            .filter(move |(_, a)| a.pinned == pinned)
            .map(|(at, _)| Entry::Artifact { archived: false, at })
    };
    if all.iter().any(|a| a.pinned) {
        out.push(Entry::Heading(Group::Pinned));
        out.extend(pinned(true));
    }
    out.push(Entry::Heading(Group::All));
    if artifacts.listing.is_some() && all.is_empty() {
        out.push(Entry::None);
    }
    out.extend(pinned(false));
    if artifacts.show_archived {
        out.push(Entry::Heading(Group::Archived));
        let archived = artifacts.archived.as_deref().unwrap_or_default();
        out.extend((0..archived.len()).map(|at| Entry::Artifact { archived: true, at }));
    }
    out
}

/// The artifact an entry names.
fn artifact_of(s: &State, entry: Entry) -> Option<&Artifact> {
    let Entry::Artifact { archived, at } = entry else {
        return None;
    };
    if archived {
        s.hub.artifacts.archived.as_ref()?.get(at)
    } else {
        s.hub.artifacts.listing.as_ref()?.artifacts.get(at)
    }
}

fn entry_key(s: &State, entry: Entry) -> String {
    match entry {
        Entry::Heading(Group::Pinned) => "row-artifacts-pinned".into(),
        Entry::Heading(Group::All) => "row-artifacts-all".into(),
        Entry::Heading(Group::Archived) => "row-artifacts-archived".into(),
        Entry::None => "row-artifacts-none".into(),
        Entry::Artifact { .. } => {
            format!(
                "row-artifact-{}",
                artifact_of(s, entry).map_or("", |a| a.slug.as_str())
            )
        }
    }
}

fn entry_view(s: &State, th: &Theme, entry: Entry) -> El {
    let artifacts = &s.hub.artifacts;
    let all = artifacts
        .listing
        .as_ref()
        .map(|l| l.artifacts.as_slice())
        .unwrap_or_default();
    let count = |pinned: bool| all.iter().filter(|a| a.pinned == pinned).count();
    match entry {
        Entry::Heading(Group::Pinned) => {
            parts::pane_heading(th, "artifacts-pinned", &icon::PIN, th.tr("Pinned"), Some(count(true)))
        }
        Entry::Heading(Group::All) => parts::pane_heading(
            th,
            "artifacts-all",
            &icon::FILE_TEXT,
            if count(true) == 0 { th.tr("Artifacts") } else { th.tr("Others") },
            Some(count(false)),
        ),
        Entry::Heading(Group::Archived) => parts::pane_heading(
            th,
            "artifacts-archived",
            &icon::ARCHIVE,
            th.tr("Archived"),
            Some(artifacts.archived.as_deref().map_or(0, <[Artifact]>::len)),
        ),
        Entry::None => text::para(
            th,
            th.tr("Nothing published yet. Agents publish plans, reports and screenshots here for you to review."),
            text::UI,
        )
        .key("artifacts-none")
        .color(th.ink3)
        .px(space::X2),
        Entry::Artifact { .. } => match artifact_of(s, entry) {
            Some(a) => row_for(s, th, a),
            None => col(),
        },
    }
}

/// The index, in the swarm page's left column while the Artifacts tab is open. A swarm keeps up
/// to 1,000 artifacts: the rows are virtual, so a rebuild of the page costs the rows in view, not
/// every one (Q2).
pub fn list(s: &State, th: &Theme) -> El {
    let artifacts = &s.hub.artifacts;
    let entries = std::rc::Rc::new(entries(s));
    // The rows' keys change when the listing, the archived ones or their order do.
    let version = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for &entry in entries.iter() {
            entry_key(s, entry).hash(&mut h);
        }
        h.finish()
    };
    let theme = *th;
    let (keys, rows) = (std::rc::Rc::clone(&entries), std::rc::Rc::clone(&entries));
    let index = col()
        .key("artifacts-index-list")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            entries.len(),
            67.,
            move |s: &State, i| Cow::Owned(keys.get(i).map_or_else(String::new, |&e| entry_key(s, e))),
            move |s: &State, i| match rows.get(i) {
                Some(&entry) => col().w_full().pb(3.).child(entry_view(s, &theme, entry)),
                None => col(),
            },
        )
        .virtual_rows_version(version);
    let toggle = theme::button(
        th,
        "artifacts-archived-toggle",
        if artifacts.show_archived {
            th.tr("Hide archived")
        } else {
            th.tr("Show archived")
        },
        Tone::Quiet,
    )
    .on_press({
        let on = !artifacts.show_archived;
        move |s: &mut State| s.artifact_show_archived(on)
    });
    col()
        .key("artifacts-index")
        .role("navigation")
        .label(th.tr("Artifacts"))
        .h_full()
        .child(
            col()
                .key("artifacts-index-rows")
                .grow(1.0)
                .w_full()
                .h(0.0)
                .pt(25.)
                .pr(16.)
                .pl(10.)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(index),
        )
        .child(row().w_full().px(space::X3).py(space::X2).child(toggle))
}

fn quiet(th: &Theme, key: &str, words: &str) -> El {
    text::para(th, words, text::READ)
        .key(key.to_owned())
        .color(th.ink3)
}

/// The reader's head: the title, where this version stands, and what to do with it.
fn head(s: &State, th: &Theme, open: &Opened, wide: bool, picker: bool) -> El {
    let artifact = &open.artifact;
    let shown = &open.version;
    let now = s.sidebar.now();
    let mut meta = format!(
        "{} · {} · {}",
        th.tr(kind_word(shown.kind)),
        th.tr(by(shown.actor)),
        ago(now, shown.at)
    );
    if !shown.note.is_empty() {
        meta.push_str(" · ");
        meta.push_str(&shown.note);
    }
    let live = studio_live(s, open);
    if live {
        meta = format!("{} · {}", th.tr("Live"), ago(now, shown.at));
    }
    let (n, newest) = (shown.version, artifact.version);
    let older = (n > 1).then(|| {
        parts::icon_button_at(th, &icon::CHEVRON_LEFT, th.tr("Older version"), size::ICON_BUTTON)
            .key("artifact-older")
            .on_press(move |s: &mut State| s.artifact_version(n - 1))
    });
    let newer = (n < newest).then(|| {
        parts::icon_button_at(
            th,
            &icon::CHEVRON_RIGHT,
            th.tr("Newer version"),
            size::ICON_BUTTON,
        )
        .key("artifact-newer")
        .on_press(move |s: &mut State| s.artifact_version(n + 1))
    });
    let versions = row()
        .key("artifact-versions")
        .gap(space::X1)
        .center_y()
        .children(older)
        .child(
            text::line(
                th,
                localized!(th, "Revision {n} of {newest}", "Revisión {n} de {newest}"),
                text::FIGURE,
            )
            .key("artifact-version")
            .color(if n == newest { th.ink3 } else { th.ink })
            .px(space::X1),
        )
        .children(newer);
    let dark = th.dark;
    let open_with = match shown.kind {
        Kind::Html if s.hub.artifacts.studio.host.is_some() => Some(
            parts::icon_button(th, &icon::EXTERNAL_LINK, th.tr("Open in browser"))
                .key("artifact-browser")
                .on_press(move |s: &mut State| s.artifact_open_browser(dark)),
        ),
        _ => None,
    };
    let (pinned, archived, expanded) = (artifact.pinned, artifact.archived, s.hub.artifacts.expanded);
    let tools = row()
        .key("artifact-tools")
        .gap(space::X1)
        .center_y()
        .children(open_with)
        .child(
            parts::icon_button(th, &icon::PIN, if pinned { th.tr("Unpin") } else { th.tr("Pin") })
                .key("artifact-pin")
                .on_press(move |s: &mut State| s.artifact_pin(!pinned)),
        )
        .child(
            parts::icon_button(
                th,
                &icon::ARCHIVE,
                if archived {
                    th.tr("Restore")
                } else {
                    th.tr("Archive")
                },
            )
            .key("artifact-archive")
            .on_press(move |s: &mut State| s.artifact_archive(!archived)),
        )
        // A tight window keeps the list folded already: nothing to expand.
        .children((wide || studio_live(s, open)).then(|| {
            parts::icon_button(
                th,
                if expanded {
                    &icon::PANEL_LEFT
                } else {
                    &icon::MAXIMIZE_2
                },
                if expanded {
                    th.tr("Show the list")
                } else {
                    th.tr("Expand")
                },
            )
            .key("artifact-expand")
            .on_press(move |s: &mut State| s.artifact_expand(!expanded))
        }));
    // With the list folded, the title picks another artifact.
    let title = text::clipped(th, shown.title.clone(), text::ARTIFACT_TITLE)
        .color(th.ink)
        .shrink();
    let title = if picker {
        let picking = s.hub.artifacts.picking;
        motion::hover(
            row()
                .key("artifact-picker")
                .role("button")
                .label(th.tr("Pick an artifact"))
                .focusable(true)
                .hit()
                .gap(space::X1)
                .center_y()
                .radius(radius::CONTROL)
                .min_w(0.0)
                .child(title)
                .child(icon::small(
                    if picking {
                        &icon::CHEVRON_DOWN
                    } else {
                        &icon::CHEVRON_RIGHT
                    },
                    th.ink3,
                ))
                .on_press(move |s: &mut State| s.artifact_picking(!picking)),
            th.hover,
        )
    } else {
        title
    };
    let state = match (pinned, archived) {
        (_, true) => Some(th.tr("Archived")),
        (true, false) => Some(th.tr("Pinned")),
        _ => None,
    };
    // S5: the Board tasks that link it; each opens on the Board.
    let tasks = (!open.tasks.is_empty()).then(|| {
        row()
            .key("artifact-tasks")
            .w_full()
            .gap(space::X1)
            .center_y()
            .wrap()
            .child(text::figure(th, th.tr("Tasks")).color(th.ink3).pr(space::X1))
            .children(open.tasks.iter().map(|task| {
                let seq = task.seq;
                let words = format!("#{seq} {}", task.title);
                motion::hover(
                    row()
                        .key(format!("artifact-task-{seq}"))
                        .role("button")
                        .label(localized!(
                            th,
                            "Open task {words} on the Board",
                            "Abrir la tarea {words} en el tablero"
                        ))
                        .focusable(true)
                        .hit()
                        .px(space::X1)
                        .radius(radius::CONTROL)
                        .min_w(0.0)
                        .child(text::clipped(th, words, text::FIGURE).color(th.ink2).shrink()),
                    th.hover,
                )
                .on_press(move |s: &mut State| s.artifact_open_task(seq))
            }))
    });
    col()
        .key("artifact-head")
        .w_full()
        .pt(25.)
        .pb(17.)
        .mb(17.)
        .gap(10.)
        .border_sides(glass::BOTTOM, palette(th).border)
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .items_start()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(space::X1)
                        .child(title)
                        .child(
                            row()
                                .w_full()
                                .center_y()
                                .gap(8.)
                                .children(live.then(|| parts::lamp(th, Lamp::Live, 7.)))
                                .child(
                                    text::clipped(th, meta, brand::geist(14., 400., 21.))
                                        .key("artifact-meta")
                                        .shrink()
                                        .color(palette(th).muted_foreground),
                                ),
                        ),
                )
                .child(tools),
        )
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(versions)
                .children(
                    matches!(shown.kind, Kind::Markdown | Kind::Html | Kind::Json).then(|| {
                        theme::button(th, "artifact-share", th.tr("Share"), Tone::Quiet).on_press(
                            |s: &mut State| {
                                if s.hub.artifacts.share.take().is_none() {
                                    s.artifact_share(Share::Check);
                                }
                            },
                        )
                    }),
                )
                .children(
                    matches!(shown.kind, Kind::CodeRef | Kind::FileRef | Kind::Image).then(|| {
                        let reason = if shown.kind == Kind::Image {
                            localized!(
                                th,
                                "Sharing unavailable. Images can’t be checked for secrets.",
                                "No se puede compartir. No se pueden detectar secretos en las imágenes."
                            )
                        } else {
                            localized!(
                                th,
                                "File references stay in this project.",
                                "Las referencias a archivos se quedan en este proyecto."
                            )
                        };
                        text::para(th, reason, text::NEW_THREAD_META)
                            .color(palette(th).muted_foreground)
                            .shrink()
                    }),
                )
                .children(state.map(|w| text::figure(th, w).key("artifact-state").color(th.ink3))),
        )
        .children(tasks)
        .children(studio_failure(s, th, open))
}

// H1: the Artifact Studio

/// Whether the open version runs live in the studio here.
fn studio_live(s: &State, open: &Opened) -> bool {
    let studio = &s.hub.artifacts.studio;
    open.version.kind == Kind::Html && open.text.is_some() && studio.host.is_some() && studio.failed.is_none()
}

fn studio_line(th: &Theme, glyph: El, title: String, detail: String, action: El) -> El {
    let p = palette(th);
    row()
        .w_full()
        .py(18.)
        .gap(14.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(glyph)
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(3.)
                .child(text::para(th, title, text::HOME_ROW).color(p.foreground))
                .child(text::para(th, detail, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
        )
        .child(action)
}

fn studio_failure(s: &State, th: &Theme, open: &Opened) -> Option<El> {
    let studio = &s.hub.artifacts.studio;
    if open.version.kind != Kind::Html || studio.host.is_none() || studio.failed.is_none() {
        return None;
    }
    Some(
        studio_line(
            th,
            parts::lamp(th, Lamp::Signal, 7.),
            localized!(th, "Live view couldn’t open", "No se pudo abrir la vista en vivo"),
            localized!(
                th,
                "Showing the last published preview.",
                "Se muestra la última vista previa publicada."
            ),
            theme::button(th, "artifact-studio-retry", th.tr("Try again"), Tone::Secondary)
                .on_press(|s: &mut State| s.studio_retry()),
        )
        .key("artifact-studio-failed"),
    )
}

/// Only display the topics this revision declared. Opening this list grants no access.
fn studio_lines(s: &State, th: &Theme, open: &Opened) -> Vec<El> {
    use super::studio::{self, Topic};
    let mut out = Vec::new();
    let Some(source) = open.text.as_deref().filter(|_| studio_live(s, open)) else {
        return out;
    };
    let blocked: Vec<_> = studio::cdns_named(source)
        .into_iter()
        .filter(|host| !s.keys.remembered.studio_cdns.contains(*host))
        .collect();
    if !blocked.is_empty() {
        let hosts = blocked.join(", ");
        out.push(
            studio_line(
                th,
                parts::lamp(th, Lamp::Signal, 7.),
                localized!(th, "Allow external libraries?", "¿Permitir bibliotecas externas?"),
                localized!(
                    th,
                    "All artifacts on this device will be able to load libraries from {hosts}.",
                    "Todos los artefactos del dispositivo podrán cargar bibliotecas de {hosts}."
                ),
                theme::button(th, "artifact-studio-allow", th.tr("Allow"), Tone::Secondary)
                    .on_press(move |s: &mut State| s.studio_allow(&blocked)),
            )
            .key("artifact-studio-cdns"),
        );
    }
    let mut labels = Vec::new();
    let mut descriptions = Vec::new();
    for topic in studio::declared(source) {
        let (label, info) = match topic {
            Topic::Theme => continue,
            Topic::Swarm => (
                localized!(th, "Swarm overview", "Resumen del enjambre"),
                localized!(
                    th,
                    "Project name, swarm status, work counts and artifacts",
                    "Nombre del proyecto, estado del enjambre, recuentos y artefactos"
                ),
            ),
            Topic::Threads => (
                localized!(th, "Thread activity", "Actividad de hilos"),
                localized!(
                    th,
                    "Thread IDs, titles, status and last activity",
                    "Identificadores, títulos, estado y última actividad de los hilos"
                ),
            ),
            Topic::Store => (
                localized!(th, "Page storage", "Almacenamiento de la página"),
                localized!(
                    th,
                    "Values saved by this artifact",
                    "Valores que guarda este artefacto"
                ),
            ),
        };
        labels.push(label);
        descriptions.push(info);
    }
    let shown = s.hub.artifacts.sources;
    let label = if shown {
        localized!(th, "Hide sources", "Ocultar fuentes")
    } else {
        localized!(th, "View sources", "Ver fuentes")
    };
    let summary = if labels.is_empty() {
        localized!(th, "Theme only", "Solo el tema")
    } else {
        labels.join(" · ")
    };
    out.push(
        studio_line(
            th,
            icon::small(&icon::LOCK, palette(th).muted_foreground),
            localized!(th, "Shared with this page", "Compartido con esta página"),
            summary,
            theme::button(th, "artifact-studio-sources", &label, Tone::Secondary)
                .on_press(move |s: &mut State| s.hub.artifacts.sources = !shown),
        )
        .key("artifact-studio-live"),
    );
    if shown {
        descriptions.insert(
            0,
            localized!(th, "Current light or dark theme", "Tema claro u oscuro actual"),
        );
        out.push(
            motion::unfold(col())
                .key("artifact-studio-topics")
                .w_full()
                .gap(6.)
                .pb(16.)
                .children(
                    descriptions.into_iter().map(|d| {
                        text::para(th, d, text::NEW_THREAD_META).color(palette(th).muted_foreground)
                    }),
                ),
        );
    }
    out
}

fn markdown(s: &State, th: &Theme, open: &Opened, text_of: &str) -> El {
    // Anchors belong to the document. Resolving a thread only clears its wash.
    // Keep each anchor addressable when the reviewer opens the resolved list.
    let passages: Vec<_> = open
        .comments
        .iter()
        .filter_map(|comment| {
            let (start, end) = comment.range?;
            let focused = s.hub.artifacts.focus == Some(comment.id)
                && (!comment.resolved || s.hub.artifacts.show_resolved);
            Some(crate::thread::markdown::Passage {
                id: comment.id,
                range: start as usize..end as usize,
                focused,
                resolved: comment.resolved,
            })
        })
        .collect();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        theme::key(th),
        &s.hub.artifacts.project,
        &open.artifact.slug,
        open.version.version,
        text_of.len(),
        &passages,
    )
        .hash(&mut hasher);
    let (theme, src) = (*th, text_of.to_owned());
    let kind = open.version.kind;
    col()
        .key("artifact-text")
        .w_full()
        .on_selection_change(move |s: &mut State, change, _tx| {
            if change.dragging() {
                return;
            }
            let text = change.selection().map(|sel| sel.text().to_owned());
            s.artifact_select(text.as_deref(), None);
            let _ = kind;
        })
        .child(rune::memo("artifact-md", hasher.finish(), move || {
            crate::thread::markdown::view_lit(&theme, &src, &passages)
        }))
}

fn json_tree(s: &State, th: &Theme) -> El {
    let Some(doc) = s.hub.artifacts.json.as_ref() else {
        return quiet(th, "artifact-loading", th.tr("Reading…"));
    };
    let root = match &doc.root {
        Ok(root) => root,
        Err(why) => {
            return quiet(
                th,
                "artifact-json-bad",
                &localized!(
                    th,
                    "This isn't JSON FTLL can read: {why}",
                    "FTLL no puede leer este JSON: {why}"
                ),
            );
        }
    };
    let (rows, left) = json::rows(th.language, root, doc.expanded, &s.hub.artifacts.toggled);
    let mut out = col()
        .key("artifact-json")
        .w_full()
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line);
    for (number, r) in rows.into_iter().enumerate() {
        let indent = f32::from(r.depth) * space::X4;
        let glyph = match r.open {
            Some(true) => Some(icon::small(&icon::CHEVRON_DOWN, th.ink3)),
            Some(false) => Some(icon::small(&icon::CHEVRON_RIGHT, th.ink3)),
            None => None,
        };
        let value_color = match r.kind {
            Leaf::Container | Leaf::Null => th.ink3,
            Leaf::String => th.ink,
            Leaf::Number | Leaf::Bool => th.live,
        };
        let mut line = row()
            .key(format!("artifact-json-{}", r.path))
            .w_full()
            .h(size::ROW)
            .pl(space::X3)
            .child(
                text::line(th, (number + 1).to_string(), text::NEW_THREAD_TIME)
                    .w(32.)
                    .color(palette(th).muted_foreground),
            )
            .child(el().w(indent))
            .pr(space::X3)
            .gap(space::X1)
            .center_y()
            .child(el().size(icon::SMALL, icon::SMALL).center().children(glyph))
            .children(
                (!r.name.is_empty())
                    .then(|| text::line(th, format!("{}:", r.name), text::CODE).color(th.ink2)),
            )
            .child(
                text::clipped(th, r.value.clone(), text::CODE)
                    .color(value_color)
                    .shrink(),
            );
        if r.open.is_some() {
            let path = r.path.clone();
            line = motion::hover(
                line.role("button")
                    .label(format!(
                        "{} {}",
                        if r.open == Some(true) {
                            th.tr("Close")
                        } else {
                            th.tr("Open")
                        },
                        r.path
                    ))
                    .focusable(true)
                    .hit()
                    .on_press(move |s: &mut State| s.artifact_toggle(path.clone())),
                th.hover,
            );
        }
        out = out.child(line);
    }
    if left > 0 {
        out = out.child(
            text::line(
                th,
                localized!(th, "{left} more not shown", "{left} más sin mostrar"),
                text::FIGURE,
            )
            .color(th.ink3)
            .px(space::X3)
            .py(space::X1),
        );
    }
    let expanded = doc.expanded && s.hub.artifacts.toggled.is_empty();
    let expand = if expanded {
        localized!(th, "Fold to two levels", "Plegar a dos niveles")
    } else {
        localized!(th, "Expand all", "Expandir todo")
    };
    col().w_full().gap(16.).child(out).child(
        row()
            .w_full()
            .gap(9.)
            .wrap()
            .justify_end()
            .child(
                theme::button(th, "artifact-json-expand", &expand, Tone::Secondary).on_press(
                    move |s: &mut State| {
                        let artifacts = &mut s.hub.artifacts;
                        if let Some(doc) = &mut artifacts.json {
                            doc.expanded = !expanded;
                            artifacts.toggled.clear();
                        }
                    },
                ),
            )
            .child(
                theme::button(
                    th,
                    "artifact-json-copy",
                    &localized!(th, "Copy JSON", "Copiar JSON"),
                    Tone::Secondary,
                )
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    if let Some(open) = &s.hub.artifacts.open
                        && open.version.kind == Kind::Json
                        && let Some(text) = &open.text
                    {
                        tx.copy(text.clone());
                    }
                }),
            ),
    )
}

/// A picture at the reader's measure: an image's pixels, or an HTML preview at its points.
fn picture(s: &State, th: &Theme, key: Option<PicKey>) -> El {
    let Some(key) = key else {
        return el();
    };
    s.hub.artifacts.want(&key);
    match s.hub.artifacts.picture(&key) {
        Some(Picture::Shown {
            image,
            original,
            width,
            height,
            scale,
        }) if image.is_ready() && image.error().is_none() => {
            let [w, h] = if *width > 0 {
                [*width, *height]
            } else {
                image.size().unwrap_or([1, 1])
            };
            // Its own size in points at most, the reader's width at least as narrow as that.
            let points = w as f32 / scale.max(1.0);
            let picture = el()
                .key("artifact-picture")
                .role("img")
                .label(
                    s.hub
                        .artifacts
                        .open
                        .as_ref()
                        .map_or(String::new(), |o| o.version.title.clone()),
                )
                .w_full()
                // An image at most its own size; an HTML preview the document's whole width.
                .max_w(if key.dark.is_none() {
                    points.min(MEASURE)
                } else {
                    MEASURE
                })
                .aspect_ratio(w as f32 / h.max(1) as f32)
                .radius(radius::CONTROL)
                .border(1.0, th.line)
                .pixels_fit(image.pixels(), SurfaceFit::Fit); // design: an artifact's own picture, not texture
            let Some(bytes) = original else {
                return picture;
            };
            let Some(format) =
                ftll_protocol::hub::artifact::image_mime(bytes).and_then(|mime| mime.strip_prefix("image/"))
            else {
                return picture;
            };
            let bytes = bytes.clone();
            let name = format!("{}.{format}", key.slug);
            let label = localized!(th, "Download", "Descargar");
            let save = theme::button(th, "artifact-download", &label, Tone::Secondary).on_press_tx(
                move |s: &mut State, tx: &mut rune::Tx| {
                    let options = rune::FileDialogOptions {
                        title: label.clone(),
                        file_name: Some(name.clone()),
                        filters: vec![(format.to_uppercase(), vec![format.into()])],
                        ..Default::default()
                    };
                    crate::visual::save_image(s, tx, options, bytes.clone());
                },
            );
            col()
                .w_full()
                .gap(16.)
                .child(picture)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(9.)
                        .child(
                            text::line(
                                th,
                                format!("{w} × {h} · {}", format.to_uppercase()),
                                text::NEW_THREAD_META,
                            )
                            .color(palette(th).muted_foreground),
                        )
                        .child(el().grow(1.))
                        .child(save),
                )
                .children(crate::visual::note(s, th))
        }
        Some(Picture::Failed(why)) => quiet(
            th,
            "artifact-picture-failed",
            &localized!(th, "It can't be shown: {why}", "No se puede mostrar: {why}"),
        ),
        Some(Picture::Shown { image, .. }) if image.error().is_some() => quiet(
            th,
            "artifact-picture-failed",
            th.tr("The picture couldn't be decoded."),
        ),
        _ => el()
            .key("artifact-picture-wait")
            .w_full()
            .h(240.0)
            .radius(radius::CONTROL)
            .fill(th.well)
            .border(1.0, th.line),
    }
}

fn reference(th: &Theme, open: &Opened) -> El {
    let Some(reference) = open.version.reference.as_ref() else {
        return quiet(th, "artifact-ref-missing", th.tr("This reference names nothing."));
    };
    let place = match (reference.line, reference.end_line) {
        (Some(a), Some(b)) if b > a => format!("{}:{a}-{b}", reference.path),
        (Some(a), _) => format!("{}:{a}", reference.path),
        _ => reference.path.clone(),
    };
    let mut card = col().key("artifact-ref").w_full().gap(space::X2).child(
        row()
            .gap(space::X2)
            .center_y()
            .child(icon::small(&icon::FILE_TEXT, th.ink3))
            .child(
                text::clipped(th, place.clone(), text::CODE)
                    .color(th.ink)
                    .shrink(),
            )
            .child(
                text::line(
                    th,
                    localized!(th, "on {}", "en {}", reference.machine),
                    text::FIGURE,
                )
                .color(th.ink3),
            ),
    );
    if !reference.snippet.is_empty() {
        // A published patch carries its own hunk numbers. Plain snippets use the
        // checkout's starting line, and stay literal even when they contain fences.
        // Keep a many-line reference cheap to open. The full span stays in Files.
        const PREVIEW_LINES: usize = 120;
        let code = reference.snippet.as_str();
        let patch = code.starts_with("@@ ") || code.starts_with("diff --git ") || code.starts_with("--- ");
        let lines = if patch {
            crate::thread::diff::lines(code)
        } else {
            Vec::new()
        };
        if !lines.is_empty() {
            card = card.child(
                col().key("artifact-ref-patch").w_full().children(
                    lines
                        .iter()
                        .take(PREVIEW_LINES)
                        .map(|line| crate::thread::diff::line_view(th, line)),
                ),
            );
        } else {
            let start = reference.line.unwrap_or(1);
            card = card.child(
                col().key("artifact-ref-source").w_full().children(
                    code.lines()
                        .take(PREVIEW_LINES)
                        .enumerate()
                        .map(|(offset, line)| {
                            let n = start.saturating_add(offset as u32);
                            row()
                                .w_full()
                                .px(10.)
                                .py(1.)
                                .gap(16.)
                                .child(
                                    text::line(th, n.to_string(), text::NEW_THREAD_TIME)
                                        .min_w(30.)
                                        .color(palette(th).muted_foreground),
                                )
                                .child(
                                    text::para(th, line, brand::CODE.lh(23.))
                                        .grow(1.)
                                        .shrink()
                                        .selectable(true)
                                        .color(palette(th).foreground),
                                )
                        }),
                ),
            );
        }
        if code.lines().nth(PREVIEW_LINES).is_some() {
            card = card.child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Open in Files to read the rest.",
                        "Abre Archivos para leer el resto."
                    ),
                    text::NEW_THREAD_META,
                )
                .color(palette(th).muted_foreground),
            );
        }
    }
    card.child(
        row()
            .w_full()
            .pt(18.)
            .gap(9.)
            .center_y()
            .wrap()
            .border_sides(glass::TOP, palette(th).border)
            .child(el().grow(1.))
            .child(
                theme::button(
                    th,
                    "artifact-copy-ref",
                    &localized!(th, "Copy reference", "Copiar referencia"),
                    Tone::Quiet,
                )
                .on_press_tx(move |_: &mut State, tx: &mut rune::Tx| tx.copy(place.clone())),
            )
            .child(
                theme::button_keys(
                    th,
                    "artifact-open-file",
                    &localized!(th, "Open in Files", "Abrir en Archivos"),
                    Tone::Primary,
                    Keys::Return,
                )
                .press_on_return()
                .on_press(|s: &mut State| s.artifact_open_file()),
            ),
    )
}

/// The reader: the head, then the version's body as its kind draws.
fn reader(s: &State, th: &Theme, open: &Opened, wide: bool, picker: bool) -> Vec<El> {
    let full = full_studio(s);
    let header = if full {
        let swarm = crate::hub::outbox::swarm_name(s, s.hub.open.as_ref());
        let status = format!("{swarm} · {}", th.tr("Live"));
        row()
            .w_full()
            .pt(50.)
            .pb(27.)
            .gap(12.)
            .center_y()
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .w(0.)
                    .gap(6.)
                    .child(
                        text::clipped(th, open.version.title.clone(), text::NEW_THREAD_HEAD)
                            .color(palette(th).foreground),
                    )
                    .child(text::clipped(th, status, brand::BODY).color(palette(th).muted_foreground)),
            )
            .child(
                theme::button_keys(
                    th,
                    "artifact-expand",
                    &localized!(th, "Exit full screen", "Salir de pantalla completa"),
                    Tone::Secondary,
                    Keys::Text("Esc"),
                )
                .on_press(|s: &mut State| s.artifact_expand(false)),
            )
    } else {
        head(s, th, open, wide, picker)
    };
    let mut out = vec![header];
    if !full && picker && s.hub.artifacts.picking {
        out.push(picker_list(s, th));
    }
    if let Some(error) = &s.hub.artifacts.error {
        out.push(
            text::para(th, error.clone(), text::UI)
                .key("artifact-error")
                .color(th.ink2)
                .pb(space::X3),
        );
    }
    out.push(match (open.version.kind, &open.text) {
        (Kind::Markdown, Some(body)) => markdown(s, th, open, body),
        (Kind::Json, _) => json_tree(s, th),
        (Kind::Image, _) => picture(s, th, s.hub.artifacts.picture_key(th.dark)),
        // H1: live in the studio, over its preview; the preview alone where there's none.
        (Kind::Html, Some(_)) if studio_live(s, open) => {
            super::studio::frame(s, th, picture(s, th, s.hub.artifacts.picture_key(th.dark)))
        }
        (Kind::Html, _) => {
            let dark = th.dark;
            col()
                .w_full()
                .gap(16.)
                .child(picture(s, th, s.hub.artifacts.picture_key(dark)))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(9.)
                        .wrap()
                        .child(
                            text::line(
                                th,
                                localized!(th, "Static preview", "Vista previa estática"),
                                text::NEW_THREAD_META,
                            )
                            .color(palette(th).muted_foreground),
                        )
                        .child(el().grow(1.))
                        .children(s.hub.artifacts.studio.host.is_none().then(|| {
                            theme::button(
                                th,
                                "artifact-open-preview",
                                th.tr("Open in browser"),
                                Tone::Secondary,
                            )
                            .on_press(move |s: &mut State| s.artifact_open_browser(dark))
                        })),
                )
        }
        (Kind::CodeRef | Kind::FileRef, _) => reference(th, open),
        (_, None) => quiet(th, "artifact-loading", th.tr("Reading…")),
    });
    out.extend(studio_lines(s, th, open));
    out
}

fn comment_card(s: &State, th: &Theme, root: &Comment, replies: &[&Comment]) -> El {
    let now = s.sidebar.now();
    let id = root.id;
    let focused = s.hub.artifacts.focus == Some(id);
    let asks = root.for_user && !root.resolved && !replies.iter().any(|r| r.actor == Actor::User);
    // Clear a resolved thread before the next passage moves into its place.
    let mut card = motion::screen(col())
        .frame_motion(motion::SNAP)
        .key(format!("artifact-comment-{id}"))
        .w_full()
        .py(13.)
        .gap(6.)
        .border_sides(
            glass::TOP,
            if focused {
                th.line_strong
            } else {
                palette(th).border
            },
        )
        .hit()
        .on_press(move |s: &mut State| s.artifact_focus(if focused { None } else { Some(id) }));
    if let Anchor::Text { quote, .. } = &root.anchor {
        // The passage wears the wash it has in the document while it is there; outdated, none.
        let passage = text::para(th, quote.clone(), text::UI)
            .color(if root.outdated { th.ink3 } else { th.ink2 })
            .grow(1.0)
            .shrink();
        let passage = if root.outdated {
            passage
        } else {
            passage.fill(th.select).radius(radius::CHIP).px(space::X1)
        };
        let mut q = row().w_full().gap(space::X2).items_start().child(passage);
        if root.outdated {
            q = q.child(
                text::figure(th, th.tr("Outdated"))
                    .key(format!("artifact-comment-{id}-outdated"))
                    .color(th.ink3),
            );
        }
        card = card.child(q);
    }
    let who = |c: &Comment| {
        let mut words = format!("{} · {}", th.tr(by(c.actor)), ago(now, c.at));
        if c.version != s.hub.artifacts.open.as_ref().map_or(0, |o| o.version.version) {
            words.push_str(&localized!(
                th,
                " · on version {}",
                " · en la versión {}",
                c.version
            ));
        }
        words
    };
    card = card
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .children(asks.then(|| parts::mark(th, Status::Waiting)))
                .child(
                    text::caption(
                        th,
                        if asks {
                            localized!(th, "Asks you · {}", "Te pregunta · {}", who(root))
                        } else {
                            who(root)
                        },
                    )
                    .color(if asks { th.signal } else { th.ink3 }),
                ),
        )
        .child(text::para(th, root.text.clone(), text::READ).color(th.ink));
    for reply in replies {
        card = card.child(
            motion::above_controls(th, col())
                .key(format!("artifact-comment-{}", reply.id))
                .w_full()
                .pl(space::X4)
                .pt(space::X1)
                .gap(space::X1)
                .child(text::caption(th, who(reply)).color(th.ink3))
                .child(text::para(th, reply.text.clone(), text::UI).color(th.ink)),
        );
    }
    let replying = s.hub.artifacts.replying == Some(id);
    if replying {
        card = card.child(
            motion::above_controls(th, text_input(&s.hub.artifacts.reply, th.text(text::UI)))
                .frame_motion(motion::SNAP)
                .key(format!("artifact-reply-{id}"))
                .label(th.tr("Reply"))
                .placeholder(th.tr("Reply"), th.ink3)
                .color(th.ink)
                .single_line()
                .h(size::CONTROL)
                .px(space::X2)
                .radius(radius::CONTROL)
                .fill(th.well)
                .border(1.0, th.line)
                .on_edit(|s: &mut State| &mut s.hub.artifacts.reply)
                .on_input_change(|s: &mut State, _| {
                    let a = &mut s.hub.artifacts;
                    super::SentComment::edited(&mut a.reply_sent, &a.reply);
                })
                .on_submit(|s: &mut State, _| s.artifact_reply()),
        );
    }
    let resolved = root.resolved;
    card.child(
        row()
            .key(format!("artifact-actions-{id}"))
            .frame_motion(motion::SNAP)
            .gap(space::X2)
            .child(motion::screen(if replying {
                theme::button(
                    th,
                    &format!("artifact-send-reply-{id}"),
                    th.tr("Send"),
                    Tone::Secondary,
                )
                .on_press(|s: &mut State| s.artifact_reply())
            } else {
                theme::button(
                    th,
                    &format!("artifact-reply-open-{id}"),
                    th.tr("Reply"),
                    Tone::Quiet,
                )
                .on_press_tx(move |s: &mut State, tx| {
                    s.artifact_replying(Some(id));
                    tx.focus(format!("artifact-reply-{id}"), false);
                })
            }))
            .child(
                theme::button(
                    th,
                    &format!("artifact-resolve-{id}"),
                    if resolved {
                        th.tr("Reopen")
                    } else {
                        th.tr("Resolve")
                    },
                    Tone::Quiet,
                )
                .on_press(move |s: &mut State| s.artifact_resolve(id, !resolved)),
            ),
    )
}

/// The comment rail: a new comment on the selection or the document, then each thread.
fn rail(s: &State, th: &Theme, open: &Opened) -> El {
    let artifacts = &s.hub.artifacts;
    let roots: Vec<&Comment> = open.comments.iter().filter(|c| c.parent.is_none()).collect();
    let open_count = roots.iter().filter(|c| !c.resolved).count();
    let out = col()
        .key("artifact-rail")
        .role("complementary")
        .label(th.tr("Comments"))
        .w_full()
        .pt(17.);
    let mut body: Vec<El> = vec![parts::pane_heading(
        th,
        "artifact-comments",
        &icon::MESSAGES_SQUARE,
        th.tr("Comments"),
        Some(open_count),
    )];
    let target = match &artifacts.quote {
        Some(quote) => row()
            .key("artifact-quote")
            .w_full()
            .gap(space::X2)
            .items_start()
            .child(
                text::para(th, quote.clone(), text::UI)
                    .color(th.ink2)
                    .grow(1.0)
                    .shrink()
                    .fill(th.select)
                    .radius(radius::CHIP)
                    .px(space::X1),
            )
            .child(
                parts::icon_button_at(th, &icon::X, th.tr("Comment on the whole document"), 22.0)
                    .key("artifact-quote-clear")
                    .on_press(|s: &mut State| s.artifact_clear_quote()),
            ),
        None => text::para(
            th,
            if open.version.kind == Kind::Markdown {
                th.tr("On the whole document. Select a passage to comment on it.")
            } else {
                th.tr("On the whole document.")
            },
            text::FIGURE,
        )
        .key("artifact-quote-none")
        .color(th.ink3),
    };
    body.push(
        col()
            .key("artifact-new-comment")
            .w_full()
            .px(space::X2)
            .gap(space::X2)
            .child(target)
            .child(
                text_input(&artifacts.draft, th.text(text::UI))
                    .key("artifact-draft")
                    .label(th.tr("New comment"))
                    .placeholder(th.tr("Add a comment"), th.ink3)
                    .color(th.ink)
                    .w_full()
                    .min_h(size::CONTROL)
                    .px(space::X2)
                    .py(space::X1)
                    .radius(radius::CONTROL)
                    .fill(th.well)
                    .border(1.0, th.line)
                    .on_edit(|s: &mut State| &mut s.hub.artifacts.draft)
                    .on_input_change(|s: &mut State, _| {
                        let a = &mut s.hub.artifacts;
                        super::SentComment::edited(&mut a.draft_sent, &a.draft);
                    })
                    .on_submit(|s: &mut State, _| s.artifact_comment()),
            )
            .child(
                row().child(
                    theme::button(th, "artifact-send-comment", th.tr("Comment"), Tone::Secondary)
                        .on_press(|s: &mut State| s.artifact_comment()),
                ),
            ),
    );
    let replies_of =
        |id: u64| -> Vec<&Comment> { open.comments.iter().filter(|c| c.parent == Some(id)).collect() };
    let mut threads = col().w_full().px(space::X2).pt(space::X4).gap(space::X3);
    for root in roots.iter().filter(|c| !c.resolved) {
        threads = threads.child(comment_card(s, th, root, &replies_of(root.id)));
    }
    let resolved: Vec<&&Comment> = roots.iter().filter(|c| c.resolved).collect();
    if !resolved.is_empty() {
        let showing = artifacts.show_resolved;
        threads = threads.child(
            theme::button(
                th,
                "artifact-resolved-toggle",
                &if showing {
                    th.tr("Hide resolved").to_owned()
                } else {
                    localized!(th, "{} resolved", "{} resueltos", resolved.len())
                },
                Tone::Quiet,
            )
            .frame_motion(motion::SNAP)
            .on_press(move |s: &mut State| s.hub.artifacts.show_resolved = !showing),
        );
        if showing {
            for root in resolved {
                threads = threads.child(comment_card(s, th, root, &replies_of(root.id)));
            }
        }
    }
    body.push(threads);
    out.children(body)
}

/// The folded list, under the title that opened it: every artifact, pinned first, then the
/// archived when shown.
fn picker_list(s: &State, th: &Theme) -> El {
    let artifacts = &s.hub.artifacts;
    let all = artifacts
        .listing
        .as_ref()
        .map(|l| l.artifacts.as_slice())
        .unwrap_or_default();
    let archived = if artifacts.show_archived {
        artifacts.archived.as_deref().unwrap_or_default()
    } else {
        &[]
    };
    col()
        .key("artifact-picker-list")
        .role("listbox")
        .label(th.tr("Artifacts"))
        .w_full()
        .max_w(412.)
        .max_h(480.)
        .scroll(ScrollSpec { stick_bottom: false })
        .mb(space::X4)
        .padding(6.)
        .radius(brand::RADIUS_CARD)
        .border(1.0, th.line)
        .fill(th.raised)
        .children(all.iter().chain(archived).map(|a| row_for(s, th, a)))
}

/// The Artifacts tab's body in a window `width` points wide: the reader of what the index (or
/// its picker) picked, and its comment rail.
pub fn view(s: &State, th: &Theme, width: f32) -> El {
    let artifacts = &s.hub.artifacts;
    let (wide, picker) = (width >= WIDE, !index_shown(s, width));
    if empty(s) {
        let p = palette(th);
        return motion::screen(col())
            .key("artifacts-empty")
            .w_full()
            .grow(1.)
            .h(0.)
            .center()
            .gap(16.)
            .px(24.)
            .pb(40.)
            .child(text::line(th, th.tr("No artifacts yet"), text::EMPTY_HEAD).color(p.foreground))
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Plans, reports and previews shared by this swarm will appear here.",
                        "Los planes, informes y vistas previas del enjambre aparecerán aquí."
                    ),
                    brand::BODY.lh(23.),
                )
                .max_w(505.)
                .align(rune::Align::Center)
                .color(p.muted_foreground),
            )
            .child(
                row()
                    .center_y()
                    .gap(12.)
                    .mt(10.)
                    .child(
                        theme::button(
                            th,
                            "artifacts-to-chat",
                            &localized!(th, "Message the swarm", "Escribir al enjambre"),
                            Tone::Secondary,
                        )
                        .on_press(|s: &mut State| {
                            s.close_artifacts();
                            s.open_chat();
                        }),
                    )
                    .children(
                        artifacts
                            .listing
                            .as_ref()
                            .filter(|l| l.summary.revision > 0)
                            .map(|_| {
                                let on = !artifacts.show_archived;
                                let label = if on {
                                    th.tr("Show archived")
                                } else {
                                    th.tr("Hide archived")
                                };
                                theme::button(th, "artifacts-archived-toggle", label, Tone::Quiet)
                                    .on_press(move |s: &mut State| s.artifact_show_archived(on))
                            }),
                    ),
            )
            .children(
                artifacts
                    .archived
                    .as_ref()
                    .filter(|_| artifacts.show_archived)
                    .map(|items| {
                        col()
                            .max_h(320.)
                            .w_full()
                            .max_w(505.)
                            .scroll(ScrollSpec { stick_bottom: false })
                            .children(items.iter().map(|item| row_for(s, th, item)))
                    }),
            );
    }
    // Keep a single native view mounted when the reader fills the workspace.
    if let Some(open) = artifacts.open.as_ref().filter(|_| full_studio(s)) {
        return row()
            .key("artifacts")
            .role("region")
            .label(th.tr("Artifacts"))
            .grow(1.0)
            .w_full()
            .h(0.0)
            .justify_center()
            .child(
                motion::page(th, col())
                    .instant_entrances()
                    .key("artifact-studio-full")
                    .max_w(1060. + 2. * space::X6)
                    .grow(1.0)
                    .shrink()
                    .w(0.0)
                    .h_full()
                    .px(space::X6)
                    .pb(space::X6)
                    .children(reader(s, th, open, wide, picker)),
            );
    }
    // Keep the scroll view and the current document mounted when only comments change.
    let body = col()
        .w_full()
        .max_w(MEASURE + 2.0 * space::X6)
        .px(space::X6)
        .pb(space::X6);
    let body = match (&artifacts.open, &artifacts.error, &artifacts.listing) {
        (Some(open), _, _) => motion::screen(body)
            .key(format!(
                "artifact-document-{}-{}",
                open.artifact.slug, open.version.version
            ))
            .children(reader(s, th, open, wide, picker)),
        (None, Some(error), _) => {
            motion::screen(body)
                .key("artifact-error")
                .pt(space::X5)
                .child(crate::widgets::retry(
                    th,
                    "artifacts-retry",
                    th.tr("Couldn’t load artifacts"),
                    error,
                    State::open_artifacts,
                ))
        }
        _ => {
            // A retry needs an immediate acknowledgement. Fading this short label up
            // from a blank frame flashes where the error heading just stood.
            motion::replace(body)
                .key("artifact-loading")
                .pt(space::X5)
                .child(quiet(th, "artifact-reading", th.tr("Reading…")))
        }
    };
    // Switch the whole reader at once. Fading its scroll container leaves a second
    // header over the expanded page and dims the preview on the way back.
    let reader = if artifacts.open.as_ref().is_some_and(|open| studio_live(s, open)) {
        motion::page(th, col()).instant_entrances()
    } else {
        col()
    };
    let body = body.children(artifacts.open.as_ref().map(|open| rail(s, th, open)));
    row()
        .key("artifacts")
        .role("region")
        .label(th.tr("Artifacts"))
        .grow(1.0)
        .w_full()
        .h(0.0)
        .child(
            reader
                .key("artifact-reader")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .scroll(ScrollSpec { stick_bottom: false })
                .child(body),
        )
}
