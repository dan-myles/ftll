//! A named swarm’s Drive tab has a file picker (the three root files always,
//! then what agents added under skills/, reports/ and handoffs/), the picked one rendered as the
//! transcript renders Markdown, with Edit. Saves name the revision they build on; a save the
//! Drive moved past is refused, and the editor keeps the text and says so.

use crate::i18n::Translate;
use crate::theme::font;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use ftll_client::Update;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::captain::{self as wire, CaptainId, DriveFile, ROOT_FILES};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::{Command, ErrorCode, Reply, RequestId};
use rune::{El, ScrollSpec, TextEdit, col, row, text_input};

use crate::app::State;
use crate::hub::overview::ago;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, motion, parts, radius, size, space, text};

/// What the Drive tab holds between frames.
#[derive(Debug, Default)]
pub struct DriveUi {
    /// The named swarm these files are of.
    pub captain: Option<CaptainId>,
    pub files: Vec<DriveFile>,
    /// The Drive revision the listing was asked at.
    pub seen: Option<u64>,
    pub path: String,
    /// The picked file's text and revision, once read.
    pub shown: Option<(String, u64, String)>,
    /// The editor, while open: the revision it builds on, and whether a save is on its way.
    pub editing: Option<(u64, bool)>,
    pub draft: TextEdit,
    pub error: Option<String>,
    asked: HashMap<RequestId, Asked>,
    files_open: bool,
    history: bool,
    revisions: Option<Vec<wire::DriveRevision>>,
    preview: Option<(u64, Option<String>)>,
}

#[derive(Debug, Clone)]
enum Asked {
    List(CaptainId),
    Read(CaptainId, String),
    Save(CaptainId, String),
    History(CaptainId, String),
    Preview(CaptainId, String, u64),
}

impl DriveUi {
    /// Drop a late answer for another swarm, file or revision.
    fn accepts(&self, asked: &Asked) -> bool {
        match asked {
            Asked::List(c) => self.captain.as_ref() == Some(c),
            Asked::History(c, path) => self.history && self.captain.as_ref() == Some(c) && &self.path == path,
            Asked::Preview(c, path, rev) => {
                self.history
                    && self.captain.as_ref() == Some(c)
                    && &self.path == path
                    && self.preview.as_ref().is_some_and(|(r, _)| r == rev)
            }
            Asked::Read(c, path) | Asked::Save(c, path) => {
                self.captain.as_ref() == Some(c) && &self.path == path
            }
        }
    }
}

impl State {
    /// A late response may populate a hidden tab, but should never animate it.
    pub(crate) fn shows_drive_answer(&self, request: &RequestId) -> bool {
        let drive = &self.hub.captains.drive;
        let Some(asked) = drive.asked.get(request) else {
            return false;
        };
        drive.accepts(asked)
            && match asked {
                Asked::Save(..) | Asked::Preview(..) => true,
                Asked::History(..) => drive.preview.is_none(),
                Asked::List(..) | Asked::Read(..) => false,
            }
            && !drive.files_open
            && self.hub.captains.tab == super::Tab::Drive
            && self
                .open_captain_page()
                .is_some_and(|c| Some(&c.id) == drive.captain.as_ref())
            && !self.batch_hides_chat()
    }

    fn drive_ask(&mut self, command: wire::Command, asked: Asked) {
        if let Some(id) = self.send(Command::Captain(command)) {
            // A second read supersedes the first, including a return to the same file.
            let requests = &mut self.hub.captains.drive.asked;
            requests.retain(|_, prior| std::mem::discriminant(prior) != std::mem::discriminant(&asked));
            requests.insert(id, asked);
        } else if matches!(asked, Asked::Save(..)) {
            if let Some((_, saving)) = self.hub.captains.drive.editing.as_mut() {
                *saving = false;
            }
            self.hub.captains.drive.error = self.notice.take();
        }
    }

    /// Shows `captain`'s Drive: lists it, and reads the picked file (its rules for its threads
    /// first).
    pub(crate) fn drive_open(&mut self, captain: CaptainId) {
        let drive = &mut self.hub.captains.drive;
        if drive.captain.as_ref() != Some(&captain) {
            *drive = DriveUi {
                captain: Some(captain.clone()),
                path: wire::CREW.into(),
                ..DriveUi::default()
            };
        }
        self.drive_refresh();
    }

    fn drive_refresh(&mut self) {
        let Some(captain) = self.hub.captains.drive.captain.clone() else {
            return;
        };
        self.hub.captains.drive.seen = self.captain(&captain).map(|c| c.drive.revision);
        self.drive_ask(
            wire::Command::DriveList {
                captain: captain.clone(),
            },
            Asked::List(captain.clone()),
        );
        let path = self.hub.captains.drive.path.clone();
        self.drive_ask(
            wire::Command::DriveRead {
                captain: captain.clone(),
                path: path.clone(),
                revision: None,
            },
            Asked::Read(captain.clone(), path.clone()),
        );
        if self.hub.captains.drive.history {
            self.drive_ask(
                wire::Command::DriveHistory {
                    captain: captain.clone(),
                    path: path.clone(),
                },
                Asked::History(captain, path),
            );
        }
    }

    /// Whether a named swarm's Drive hides its chat, which then draws nothing live.
    pub(crate) fn drive_hides_chat(&self) -> bool {
        self.hub.captains.tab == super::Tab::Drive && self.open_captain_page().is_some()
    }

    /// Reads the Drive again when an agent changed it while its tab shows.
    pub(crate) fn drive_sync(&mut self) {
        let shows = self.hub.captains.tab == super::Tab::Drive && self.open_captain_page().is_some();
        let drive = &self.hub.captains.drive;
        let Some(captain) = drive.captain.clone() else {
            return;
        };
        let now = self.captain(&captain).map(|c| c.drive.revision);
        if shows && now != drive.seen && drive.editing.is_none() {
            self.drive_refresh();
        }
    }

    fn drive_history(&mut self) {
        let drive = &mut self.hub.captains.drive;
        let Some(captain) = drive.captain.clone() else {
            return;
        };
        if drive.editing.is_some() {
            return;
        }
        let path = drive.path.clone();
        drive.files_open = false;
        drive.history = true;
        drive.revisions = None;
        drive.preview = None;
        drive.error = None;
        self.drive_ask(
            wire::Command::DriveHistory {
                captain: captain.clone(),
                path: path.clone(),
            },
            Asked::History(captain, path),
        );
    }

    fn drive_preview(&mut self, revision: u64) {
        let drive = &mut self.hub.captains.drive;
        let Some(captain) = drive.captain.clone() else {
            return;
        };
        if !drive.history {
            return;
        }
        let path = drive.path.clone();
        drive.preview = Some((revision, None));
        drive.error = None;
        self.drive_ask(
            wire::Command::DriveRead {
                captain: captain.clone(),
                path: path.clone(),
                revision: Some(revision),
            },
            Asked::Preview(captain, path, revision),
        );
    }

    pub fn drive_pick(&mut self, path: String) {
        let drive = &mut self.hub.captains.drive;
        if drive.editing.is_some() {
            return;
        }
        drive.files_open = false;
        drive.history = false;
        drive.preview = None;
        drive.error = None;
        if drive.path == path {
            return;
        }
        drive.path = path;
        drive.shown = None;
        drive.editing = None;
        drive.error = None;
        self.drive_refresh();
    }

    pub fn drive_edit(&mut self) {
        let drive = &mut self.hub.captains.drive;
        let Some((path, revision, text)) = drive.shown.clone() else {
            return;
        };
        if path != drive.path || drive.history {
            return;
        }
        drive.files_open = false;
        drive.draft = TextEdit::new(text);
        drive.editing = Some((revision, false));
        drive.error = None;
    }

    pub fn drive_cancel(&mut self) {
        if matches!(self.hub.captains.drive.editing, Some((_, true))) {
            return;
        }
        self.hub.captains.drive.editing = None;
        self.hub.captains.drive.error = None;
        self.drive_refresh();
    }

    pub fn drive_save(&mut self) {
        let drive = &mut self.hub.captains.drive;
        let (Some(captain), Some((base, false))) = (drive.captain.clone(), drive.editing) else {
            return;
        };
        drive.editing = Some((base, true));
        let path = drive.path.clone();
        let text = drive.draft.text.clone();
        self.drive_ask(
            wire::Command::DriveWrite {
                captain: captain.clone(),
                path: path.clone(),
                text,
                expected_revision: base,
            },
            Asked::Save(captain, path),
        );
    }

    pub(crate) fn drive_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.hub.captains.drive.asked.remove(request) else {
            return;
        };
        let drive = &mut self.hub.captains.drive;
        if !drive.accepts(&asked) {
            return;
        }
        match (asked, outcome) {
            (Asked::List(c), Ok(Reply::Captain(wire::Reply::Drive { captain, files, .. })))
                if c == *captain =>
            {
                drive.files = files.clone();
            }
            (
                Asked::Read(c, path),
                Ok(Reply::Captain(wire::Reply::File {
                    captain,
                    path: file,
                    revision,
                    text,
                })),
            ) if *captain == c && *file == path => {
                drive.shown = Some((path, *revision, text.clone()));
            }
            (
                Asked::History(c, path),
                Ok(Reply::Captain(wire::Reply::History {
                    captain,
                    path: file,
                    revisions,
                })),
            ) if *captain == c && *file == path => {
                drive.revisions = Some(revisions.clone());
            }
            (
                Asked::Preview(c, path, rev),
                Ok(Reply::Captain(wire::Reply::File {
                    captain,
                    path: file,
                    revision,
                    text,
                })),
            ) if *captain == c && *file == path && *revision == rev => {
                drive.preview = Some((rev, Some(text.clone())));
            }
            (
                Asked::Save(c, path),
                Ok(Reply::Captain(wire::Reply::Written {
                    captain, path: file, ..
                })),
            ) if c == *captain && path == *file => {
                drive.editing = None;
                drive.error = None;
                self.drive_refresh();
            }
            (Asked::Save(..), Err(error)) => {
                if let Some(editing) = drive.editing.as_mut() {
                    editing.1 = false;
                }
                drive.error = Some(if error.code == ErrorCode::Conflict {
                    language.tr(
                        "This file changed since you opened it. Copy your edit, cancel, and edit it again.",
                    )
                    .to_owned()
                } else {
                    error.message.clone()
                });
            }
            (_, Err(error)) => drive.error = Some(error.message.clone()),
            _ => {}
        }
    }
}

/// Who wrote a revision, in a word.
fn by(actor: Actor) -> &'static str {
    match actor {
        Actor::User => "you",
        Actor::Captain | Actor::Pm => "the orchestrator",
        Actor::Worker => "an agent",
        Actor::Errand => "an errand",
        Actor::Dream | Actor::System => "FTLL",
    }
}

/// What a root file is for, under its name.
fn purpose(path: &str) -> &'static str {
    match path {
        wire::AGENTS => "The orchestrator's own rules",
        wire::CREW => "Rules every one of its threads gets, each turn",
        wire::NOTES => "Its plan and working notes",
        _ => "",
    }
}

/// The paths the list shows: the root files always, then the rest by path.
fn paths(files: &[DriveFile]) -> Vec<String> {
    let mut out: Vec<String> = ROOT_FILES.iter().map(|p| (*p).to_owned()).collect();
    out.extend(
        files
            .iter()
            .map(|f| f.path.clone())
            .filter(|p| !ROOT_FILES.contains(&p.as_str())),
    );
    out
}

pub fn view(s: &State, th: &Theme) -> El {
    let p = palette(th);
    col()
        .key("drive")
        .role("region")
        .label(th.tr("Drive"))
        .grow(1.)
        .w_full()
        .h(0.)
        .shrink()
        .fill(p.background)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            row().w_full().justify_center().child(
                col()
                    .key("drive-reader")
                    .w_full()
                    .max_w(1016.)
                    .px(38.)
                    .py(30.)
                    .gap(21.)
                    .children(reader(s, th)),
            ),
        )
}

fn tabs(s: &State, th: &Theme) -> El {
    let d = &s.hub.captains.drive;
    let p = palette(th);
    let mut tabs = row()
        .key("drive-tabs")
        .role("tablist")
        .w_full()
        .center_y()
        .gap(24.)
        .flex_wrap()
        .border_sides(glass::BOTTOM, p.border);
    let active = if d.files_open {
        "files"
    } else if d.history {
        "history"
    } else {
        match d.path.as_str() {
            wire::CREW => "rules",
            wire::NOTES => "notes",
            _ => "files",
        }
    };
    for (key, title) in [
        ("rules", "Rules"),
        ("notes", "Notes"),
        ("history", "History"),
        ("habits", "Habits"),
        ("dreams", "Dreams"),
        ("files", "Files"),
    ] {
        let selected = active == key;
        let project_tab = matches!(key, "habits" | "dreams");
        let Some(captain) = s.open_captain_page() else {
            break;
        };
        if project_tab && !s.hub_of(&captain.project).is_some_and(|h| h.enabled) {
            continue;
        }
        let project = captain.project.clone();
        let title = th.tr(title);
        let mut tab = crate::hub::memory::tab(th, format!("drive-tab-{key}"), title, selected);
        if project_tab {
            tab = tab.help(localized!(
                th,
                "Open project memory",
                "Abrir memoria del proyecto"
            ));
        }
        tabs = tabs.child(tab.on_press(move |s: &mut State| match key {
            "rules" => s.drive_pick(wire::CREW.to_owned()),
            "notes" => s.drive_pick(wire::NOTES.to_owned()),
            "history" => s.drive_history(),
            "files" => {
                let d = &mut s.hub.captains.drive;
                d.files_open = !d.files_open;
            }
            _ => {
                use crate::hub::memory::Pick;
                s.open_hub(project.clone());
                s.close_batch();
                s.close_artifacts();
                s.show_threads(false);
                s.show_board(false);
                s.open_memory();
                s.memory_pick(if key == "habits" {
                    Pick::Habits
                } else {
                    Pick::Dreams
                });
            }
        }));
    }
    tabs
}

fn history(s: &State, th: &Theme) -> El {
    let d = &s.hub.captains.drive;
    let p = palette(th);
    let mut list = col().key("drive-history").w_full().gap(8.);
    let reading = || {
        motion::cut(
            text::line(th, th.tr("Reading…"), brand::BODY)
                .key("drive-reading")
                .color(p.muted_foreground),
        )
    };
    if let Some((rev, src)) = &d.preview {
        list = list.child(
            motion::page(th, row().key(format!("drive-revision-head-{rev}")))
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Revision {rev}", "Revisión {rev}"),
                        brand::SECTION,
                    )
                    .color(p.foreground),
                )
                .child(
                    theme::button(th, "drive-revisions", th.tr("History"), Tone::Quiet)
                        .on_press(|s: &mut State| s.hub.captains.drive.preview = None),
                ),
        );
        return list.child(match src {
            Some(src) => {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                (theme::key(th), &d.captain, &d.path, rev, src).hash(&mut hash);
                let (theme, src) = (*th, src.clone());
                rune::memo("drive-revision-text", hash.finish(), move || {
                    motion::page(&theme, col().key("drive-revision-text"))
                        .w_full()
                        .child(crate::thread::markdown::view(&theme, &src, false, None))
                })
            }
            None => reading(),
        });
    }
    let Some(revisions) = &d.revisions else {
        return list.child(reading());
    };
    if revisions.is_empty() {
        return list.child(
            text::line(
                th,
                localized!(th, "No revisions yet.", "Aún no hay revisiones."),
                brand::BODY,
            )
            .color(p.muted_foreground),
        );
    }
    list.children(revisions.iter().map(|entry| {
        let rev = entry.revision;
        let author = th.tr(by(entry.actor));
        let age = ago(s.sidebar.now(), entry.at);
        let words = localized!(
            th,
            "Revision {rev} · {author} · {age}",
            "Revisión {rev} · {author} · {age}"
        );
        motion::page(
            th,
            parts::nav_row(th, &words, false, None).key(format!("drive-revision-{rev}")),
        )
        .press_fill(th.select)
        .on_press(move |s: &mut State| s.drive_preview(rev))
    }))
}

fn head(th: &Theme, name: &str, meta: String, actions: Vec<El>) -> El {
    row()
        .key("drive-head")
        .w_full()
        .flex_wrap()
        .gap(space::X3)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(text::clipped(th, name.to_owned(), brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(th, meta, brand::geist(15., 400., 23.))
                        .key("drive-meta")
                        .color(th.ink3),
                ),
        )
        .children(actions)
}

fn reader(s: &State, th: &Theme) -> Vec<El> {
    let drive = &s.hub.captains.drive;
    let path = drive.path.clone();
    let shown = drive.shown.as_ref().filter(|(p, ..)| *p == path);
    let mut out = Vec::new();
    if let Some((base, saving)) = drive.editing {
        let save = theme::button(
            th,
            "drive-save",
            if saving { th.tr("Saving…") } else { th.tr("Save") },
            Tone::Primary,
        )
        .disabled(saving)
        .on_press(State::drive_save);
        let cancel = theme::button(th, "drive-cancel", th.tr("Cancel"), Tone::Quiet)
            .disabled(saving)
            .on_press(State::drive_cancel);
        out.push(head(
            th,
            &localized!(th, "Editing {path}", "Editando {path}"),
            localized!(th, "from revision {base}", "desde la revisión {base}"),
            vec![save, cancel],
        ));
        out.extend(error(s, th));
        out.push(
            text_input(&drive.draft, th.text(text::CODE))
                .key("drive-editor")
                .disabled(saving)
                .read_only(saving)
                .label(localized!(th, "Text of {path}", "Texto de {path}"))
                .return_inserts_newline(true)
                .color(th.ink)
                .w_full()
                .min_h(360.0)
                .padding(space::X3)
                .radius(radius::CONTROL)
                .fill(th.well)
                .border(1.0, th.line_strong)
                .on_edit(|s: &mut State| &mut s.hub.captains.drive.draft),
        );
        return out;
    }
    let (title, subtitle) = if drive.files_open {
        (th.tr("Files"), path.clone())
    } else if drive.history {
        (th.tr("History"), path.clone())
    } else {
        match path.as_str() {
            wire::CREW => (
                th.tr("Rules"),
                localized!(
                    th,
                    "Shared with agents in this swarm.",
                    "Se comparten con los agentes de este enjambre."
                ),
            ),
            wire::NOTES => (th.tr("Notes"), th.tr(purpose(&path)).to_owned()),
            _ => (path.as_str(), th.tr(purpose(&path)).to_owned()),
        }
    };
    let edit = shown
        .filter(|_| !drive.history && !drive.files_open)
        .map(|_| theme::button(th, "drive-edit", th.tr("Edit"), Tone::Secondary).on_press(State::drive_edit));
    out.push(head(th, title, subtitle, edit.into_iter().collect()));
    out.push(tabs(s, th));
    out.extend(error(s, th));
    if drive.files_open {
        out.push(motion::page(th, col().key("drive-files")).w_full().children(
            paths(&drive.files).into_iter().map(|path| {
                parts::nav_row(th, &path, path == drive.path, None)
                    .key(format!("drive-file-{path}"))
                    .on_press(move |s: &mut State| s.drive_pick(path.clone()))
            }),
        ));
        return out;
    }
    if drive.history {
        out.push(motion::page(th, history(s, th)));
        return out;
    }
    match shown {
        None => out.push(text::para(th, th.tr("Reading…"), text::READ).key("drive-loading").color(th.ink3)),
        Some((_, _, text)) if text.trim().is_empty() => out.push(
            text::para(
                th,
                match path.as_str() {
                    wire::CREW => {
                        th.tr("Nothing yet. What you write here reaches every one of this swarm's threads before each turn.")
                    }
                    wire::AGENTS => th.tr("Nothing yet. These are the orchestrator's own rules."),
                    _ => th.tr("Empty."),
                },
                text::READ,
            )
            .key("drive-empty")
            .color(th.ink3),
        ),
        Some((path, revision, src)) => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (theme::key(th), &drive.captain, path, revision, src).hash(&mut hasher);
            let (theme, src) = (*th, src.clone());
            out.push(rune::memo("drive-text", hasher.finish(), move || {
                motion::page(&theme, col().key("drive-text"))
                    .w_full()
                    .child(crate::thread::markdown::view(&theme, &src, false, None))
            }));
        }
    }
    if let Some((_, rev, _)) = shown.filter(|(_, rev, _)| *rev > 0) {
        let mut summary = col().grow(1.).min_w(0.).shrink().gap(3.).child(
            text::line(
                th,
                localized!(th, "Revision {rev}", "Revisión {rev}"),
                brand::geist(15., 500., 23.),
            )
            .color(th.ink),
        );
        if let Some(file) = drive.files.iter().find(|f| f.path == path && f.revision == *rev) {
            let who = th.tr(by(file.actor));
            let when = crate::machines::ago(s.language(), s.sidebar.now(), file.at);
            summary = summary.child(
                text::para(
                    th,
                    localized!(th, "Updated by {who} · {when}", "Actualizó {who} · {when}"),
                    font::UI,
                )
                .color(th.ink3),
            );
        }
        out.push(
            motion::screen(row().key("drive-version"))
                .w_full()
                .center_y()
                .min_h(70.)
                .gap(13.)
                .border_sides(glass::TOP, palette(th).border)
                .child(summary)
                .child(
                    theme::button(th, "drive-history-open", th.tr("History"), Tone::Secondary)
                        .on_press(State::drive_history),
                ),
        );
    }
    out
}

fn error(s: &State, th: &Theme) -> Option<El> {
    s.hub.captains.drive.error.as_ref().map(|message| {
        row()
            .key("drive-error")
            .w_full()
            .mb(space::X3)
            .gap(space::X2)
            .min_h(size::ROW)
            .center_y()
            .child(parts::mark(th, Status::Failed))
            .child(
                text::para(th, message.clone(), text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
    })
}

/// Browse two versions of the same rules without editing the current file.
pub fn history_scene(s: &mut State) {
    use crate::motion::{Feed, Step};
    super::scenes::drive(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    let history = Step::Answer(|s| {
        let d = &s.hub.captains.drive;
        let (id, _) = d.asked.iter().find(|(_, a)| matches!(a, Asked::History(..)))?;
        Some(Update::Replied {
            request: id.clone(),
            reply: Reply::Captain(wire::Reply::History {
                captain: d.captain.clone()?,
                path: d.path.clone(),
                revisions: (1..=3)
                    .rev()
                    .map(|revision| wire::DriveRevision {
                        actor: Actor::User,
                        thread: None,
                        revision,
                        at: crate::scenes::SCENE_EPOCH - (4 - revision) as i64 * 60_000,
                        bytes: 120,
                    })
                    .collect(),
            }),
        })
    });
    let preview = Step::Answer(|s| {
        let d = &s.hub.captains.drive;
        let (id, _) = d.asked.iter().find(|(_, a)| matches!(a, Asked::Preview(..)))?;
        Some(Update::Replied {
            request: id.clone(),
            reply: Reply::Captain(wire::Reply::File {
                captain: d.captain.clone()?,
                path: d.path.clone(),
                revision: 2,
                text: "## Before changing a shortcut\n\nCheck the keybindings table for conflicts on macOS and Linux.".into(),
            }),
        })
    });
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(State::drive_history)),
        (0.9, history),
        (1.6, Step::Act(|s| s.drive_preview(2))),
        (2.1, preview),
        (2.8, Step::Act(|s| s.hub.captains.drive.preview = None)),
        (3.5, Step::Act(|s| s.drive_pick(wire::CREW.into()))),
        (4.2, Step::Act(|s| s.hub.captains.drive.files_open = true)),
        (4.9, Step::Act(|s| s.drive_pick(wire::CREW.into()))),
    ]));
}
