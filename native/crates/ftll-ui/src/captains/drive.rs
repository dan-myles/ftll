//! A named swarm's Drive tab: its files on the left of the reader (the three root files always,
//! then what agents added under skills/, reports/ and handoffs/), the picked one rendered as the
//! transcript renders Markdown, with Edit. Saves name the revision they build on; a save the
//! Drive moved past is refused, and the editor keeps the text and says so.

use crate::i18n::Translate;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use ftll_client::Update;
use ftll_protocol::captain::{self as wire, CaptainId, DriveFile, ROOT_FILES};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::{Command, ErrorCode, Reply, RequestId};
use rune::{El, ScrollSpec, TextEdit, col, row, text_input};

use crate::app::State;
use crate::hub::overview::ago;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, parts, radius, size, space, text};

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
}

#[derive(Debug, Clone)]
enum Asked {
    List(CaptainId),
    Read(CaptainId, String),
    Save(CaptainId, String),
}

impl DriveUi {
    /// Motion (A1): whether `request` is a file saved, not a list or a read.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        matches!(self.asked.get(request), Some(Asked::Save(..)))
    }
}

impl State {
    fn drive_ask(&mut self, command: wire::Command, asked: Asked) {
        if let Some(id) = self.send(Command::Captain(command)) {
            self.hub.captains.drive.asked.insert(id, asked);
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
            Asked::Read(captain, path),
        );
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

    pub fn drive_pick(&mut self, path: String) {
        let drive = &mut self.hub.captains.drive;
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
        if path != drive.path {
            return;
        }
        drive.draft = TextEdit::new(text);
        drive.editing = Some((revision, false));
        drive.error = None;
    }

    pub fn drive_cancel(&mut self) {
        self.hub.captains.drive.editing = None;
        self.hub.captains.drive.error = None;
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
        // A late answer for another swarm or file is dropped.
        let fits = match &asked {
            Asked::List(c) => drive.captain.as_ref() == Some(c),
            Asked::Read(c, path) | Asked::Save(c, path) => {
                drive.captain.as_ref() == Some(c) && &drive.path == path
            }
        };
        if !fits {
            return;
        }
        match (asked, outcome) {
            (Asked::List(_), Ok(Reply::Captain(wire::Reply::Drive { files, .. }))) => {
                drive.files = files.clone();
            }
            (Asked::Read(_, path), Ok(Reply::Captain(wire::Reply::File { revision, text, .. }))) => {
                drive.shown = Some((path, *revision, text.clone()));
            }
            (Asked::Save(..), Ok(Reply::Captain(wire::Reply::Written { .. }))) => {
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

/// The Drive tab: the file list, then the picked file.
pub fn view(s: &State, th: &Theme) -> El {
    let drive = &s.hub.captains.drive;
    let list = paths(&drive.files).into_iter().map(|path| {
        let file = drive.files.iter().find(|f| f.path == path);
        let tail = file.map(|f| text::line(th, format!("r{}", f.revision), text::FIGURE).color(th.ink3));
        parts::nav_row(th, &path, path == drive.path, tail)
            .key(format!("drive-file-{path}"))
            .on_press(move |s: &mut State| s.drive_pick(path.clone()))
    });
    let files = col()
        .key("drive-files")
        .w(240.0)
        .h_full()
        .px(space::X2)
        .pt(space::X3)
        .border_sides(glass::RIGHT, th.line)
        .scroll(ScrollSpec { stick_bottom: false })
        .children(list);
    row()
        .key("drive")
        .role("region")
        .label(th.tr("Drive"))
        .grow(1.0)
        .w_full()
        .h(0.0)
        .child(files)
        .child(
            col()
                .key("drive-reader")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .px(space::X6)
                .pb(space::X5)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(reader(s, th)),
        )
}

fn head(th: &Theme, name: &str, meta: String, actions: Vec<El>) -> El {
    row()
        .key("drive-head")
        .w_full()
        .pt(space::X5)
        .pb(space::X3)
        .gap(space::X3)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(text::clipped(th, name.to_owned(), text::TITLE).color(th.ink))
                .child(
                    text::clipped(th, meta, text::FIGURE)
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
        .on_press(|s: &mut State| s.drive_save());
        let cancel = theme::button(th, "drive-cancel", th.tr("Cancel"), Tone::Quiet)
            .on_press(|s: &mut State| s.drive_cancel());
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
    let now = s.sidebar.now();
    let meta = match (shown, drive.files.iter().find(|f| f.path == path)) {
        (Some((_, revision, _)), Some(f)) if *revision > 0 => {
            localized!(
                th,
                "revision {revision} · {} · {}",
                "revisión {revision} · {} · {}",
                th.tr(by(f.actor)),
                ago(now, f.at)
            )
        }
        (Some((_, revision, _)), None) if *revision > 0 => {
            localized!(th, "revision {revision}", "revisión {revision}")
        }
        _ => th.tr(purpose(&path)).to_owned(),
    };
    let edit = shown.map(|_| {
        theme::button(th, "drive-edit", th.tr("Edit"), Tone::Secondary)
            .on_press(|s: &mut State| s.drive_edit())
    });
    out.push(head(th, &path, meta, edit.into_iter().collect()));
    out.extend(error(s, th));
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
            (theme::key(th), &drive.captain, path, revision, src.len()).hash(&mut hasher);
            let (theme, src) = (*th, src.clone());
            out.push(rune::memo("drive-text", hasher.finish(), move || {
                col()
                    .key("drive-text")
                    .w_full()
                    .child(crate::thread::markdown::view(&theme, &src, false, None))
            }));
        }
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
