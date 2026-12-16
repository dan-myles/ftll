//! A swarm's Artifacts (unit H5): the tab beside its Chat and Memory. The commander keeps every
//! artifact, version and comment (`ftll_protocol::hub::artifact`); this asks for them with
//! `artifact.*` and draws them natively.
//!
//! - The index ([`view::list`]) takes the overview's column while the tab is open: pinned, then
//!   the rest, then the archived on request. Expand hides it for a wider review.
//! - The reader draws each kind: Markdown with the transcript's renderer, JSON as a folded tree
//!   ([`json`]), an image from its blob, HTML as the commander's preview image with "Open in
//!   browser" (a signed, expiring link), and code and file references that open in the files
//!   panel on the machine that published them.
//! - The comment rail: threads on passages or the whole document, with replies and resolve. A
//!   passage you select in a Markdown artifact becomes the quote of a new comment; each thread's
//!   passage is highlighted where it is, or marked outdated when a later version dropped it.
//! - A reply is used only while it still answers what shows: the same project, artifact and
//!   version. The hub's artifact summary moving (an agent published or commented) reads the list
//!   and the open artifact again.
//!
//! Nothing here touches a disk: pictures come as blobs from the commander and decode off the UI
//! thread.

use crate::i18n::Translate;
pub mod json;
pub mod scenes;
pub(crate) mod sharing;
// H1: the Artifact Studio
pub mod studio;
#[cfg(test)]
mod tests;
pub mod view;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use ftll_client::Update;
use ftll_protocol::hub::artifact::{
    self as wire, Anchor, Artifact, Comment, Kind, MAX_QUOTE, Summary, Version,
};
use ftll_protocol::lane::BlobId;
use ftll_protocol::visual::Reply as VisualReply;
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{Image, ImageCache, TextEdit, Tx};

use crate::app::State;

/// The width an HTML preview renders at: the reader's measure.
pub const PREVIEW_WIDTH: u32 = 680;

/// The list as the last listing gave it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub summary: Summary,
    pub artifacts: Vec<Artifact>,
}

/// The artifact open in the reader, at one version.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub artifact: Artifact,
    pub version: Version,
    pub text: Option<String>,
    pub comments: Vec<Comment>,
    /// The Board tasks that link it (S5).
    pub tasks: Vec<ftll_protocol::hub::board::TaskRef>,
}

/// What a picture shows: an image's blob, or an HTML version's preview in a theme.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PicKey {
    pub project: ProjectId,
    pub slug: String,
    pub version: u64,
    /// For a preview: the theme it renders in. An image has one look.
    pub dark: Option<bool>,
}

pub enum Picture {
    Asked,
    Fetching {
        width: u32,
        height: u32,
        scale: f32,
    },
    Shown {
        image: Image,
        original: Option<Arc<[u8]>>,
        width: u32,
        height: u32,
        scale: f32,
    },
    Failed(String),
}

/// What a request in flight asked, to know whether its answer still fits.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    List(ProjectId),
    Archived(ProjectId),
    Read(ProjectId, String, Option<u64>),
    /// A change: its answer reads the list and the open artifact again.
    Change(ProjectId),
    /// A new comment: its draft clears once it lands.
    Comment(ProjectId, Option<u64>),
    Share(ProjectId, String, u64),
    Preview(PicKey),
    Open,
    // H1: the studio's store, read or written; a write names the page's call.
    Kv(ProjectId, String, Option<u64>),
}

type Fetched = (PicKey, Result<Vec<u8>, String>);

/// The untrimmed field at submission. A receipt can remove this prefix, never a later edit.
struct SentComment {
    request: RequestId,
    prefix: String,
}

impl SentComment {
    fn edited(sent: &mut Option<Self>, field: &TextEdit) {
        // Even typing the same words again after a replacement is a new draft.
        if sent
            .as_ref()
            .is_some_and(|old| !field.text.starts_with(&old.prefix))
        {
            *sent = None;
        }
    }

    fn acknowledge(self, field: &mut TextEdit) -> bool {
        let Some(rest) = field.text.strip_prefix(&self.prefix) else {
            return false;
        };
        if field.is_composing() {
            return false;
        }
        let shift = |pos: usize| pos.saturating_sub(self.prefix.len());
        let selection = (shift(field.anchor), shift(field.focus));
        field.replace_text(rest.to_owned());
        field.set_selection(selection.0, selection.1);
        field.text.is_empty()
    }
}

/// What the Artifacts tab holds between frames.
#[derive(Default)]
pub struct ArtifactsUi {
    /// The tab shows instead of the chat.
    pub shown: bool,
    /// The project whose artifacts this holds.
    pub project: Option<ProjectId>,
    pub listing: Option<Listing>,
    /// The archived ones, once asked for.
    pub archived: Option<Vec<Artifact>>,
    pub show_archived: bool,
    /// The artifacts summary revision the listing was asked at.
    pub seen: Option<u64>,
    /// The artifact picked, and its version (the newest when `None`).
    pub pick: Option<String>,
    pub version: Option<u64>,
    pub open: Option<Opened>,
    /// The review view: the index hides and the reader and rail take the page.
    pub expanded: bool,
    /// Details of the live page's declared sources.
    pub sources: bool,
    /// The folded list is open under the reader's title.
    pub picking: bool,
    /// A passage selected in the reader, to comment on.
    pub quote: Option<String>,
    /// Where that passage is in the text shown, when known.
    pub quote_at: Option<usize>,
    pub draft: TextEdit,
    draft_sent: Option<SentComment>,
    reply_sent: Option<SentComment>,
    /// The thread a reply is being written to, and its text.
    pub replying: Option<u64>,
    pub reply: TextEdit,
    /// The thread picked in the rail: its passage is lit.
    pub focus: Option<u64>,
    pub show_resolved: bool,
    /// JSON nodes the user opened or closed against their default, by path.
    pub toggled: HashSet<String>,
    /// The open JSON version, parsed once.
    pub json: Option<json::Doc>,
    pub error: Option<String>,
    asked: HashMap<RequestId, Asked>,
    pictures: HashMap<PicKey, Picture>,
    wanted: RefCell<Vec<PicKey>>,
    cache: Option<ImageCache>,
    waker: Option<rune::Waker>,
    fetched: Arc<Mutex<Vec<Fetched>>>,
    opening: Option<String>,
    share: Option<SharePanel>,
    // H1: the Artifact Studio
    pub studio: studio::Studio,
}

#[derive(Default)]
struct SharePanel {
    through: Option<u64>,
    comments: u32,
    generation: String,
    link: Option<String>,
    expires: Option<i64>,
    pending: Option<RequestId>,
    error: Option<String>,
}

impl std::fmt::Debug for ArtifactsUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtifactsUi")
            .field("shown", &self.shown)
            .field("project", &self.project)
            .field("pick", &self.pick)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl ArtifactsUi {
    pub fn set_cache(&mut self, cache: ImageCache, waker: rune::Waker) {
        self.cache = Some(cache);
        // H1: the studio's page wakes the app with its messages.
        self.studio.set_waker(waker.clone());
        self.waker = Some(waker);
    }

    /// Notes that the view wants `key` drawn: [`poll`] asks for it unless it is known.
    pub(crate) fn want(&self, key: &PicKey) {
        if self.pictures.contains_key(key) {
            return;
        }
        let mut wanted = self.wanted.borrow_mut();
        if !wanted.contains(key) {
            wanted.push(key.clone());
        }
    }

    pub(crate) fn picture(&self, key: &PicKey) -> Option<&Picture> {
        self.pictures.get(key)
    }

    /// Scenes: `bytes` shown for `key`, decoded before this returns.
    pub fn preload(&mut self, cache: &ImageCache, key: PicKey, bytes: Vec<u8>, scale: f32) {
        let bytes: Arc<[u8]> = bytes.into();
        let image = cache.load(bytes.clone());
        let [width, height] = image.wait().unwrap_or([1, 1]);
        let original = key.dark.is_none().then_some(bytes);
        self.pictures.insert(
            key,
            Picture::Shown {
                original,
                image,
                width,
                height,
                scale,
            },
        );
    }

    /// The key of the picture the open artifact shows, if it shows one.
    pub fn picture_key(&self, dark: bool) -> Option<PicKey> {
        let open = self.open.as_ref()?;
        let dark = match open.version.kind {
            Kind::Image => None,
            Kind::Html => Some(dark),
            _ => return None,
        };
        Some(PicKey {
            project: self.project.clone()?,
            slug: open.artifact.slug.clone(),
            version: open.version.version,
            dark,
        })
    }
}

/// `text` as a selected passage: trimmed, one space for each run of whitespace, cut to fit.
fn quote_of(text: &str) -> Option<String> {
    let mut quote = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if quote.is_empty() {
        return None;
    }
    if quote.len() > MAX_QUOTE {
        let mut at = MAX_QUOTE;
        while !quote.is_char_boundary(at) {
            at -= 1;
        }
        quote.truncate(at);
    }
    Some(quote)
}

/// Leave a picker or full Studio before handling shortcuts in the workspace.
pub(crate) fn on_key(s: &mut State, event: &rune::KeyEvent, tx: &Tx) -> bool {
    if !s.artifacts_on_screen()
        || s.palette.open
        || s.hub.artifacts.share.is_some()
        || event.mods != Default::default()
    {
        return false;
    }
    match event.key {
        rune::Key::Escape if s.hub.artifacts.picking => s.artifact_picking(false),
        rune::Key::Escape if view::full_studio(s) => s.artifact_expand(false),
        rune::Key::Enter
            if tx.focused().is_none()
                && s.hub
                    .artifacts
                    .open
                    .as_ref()
                    .is_some_and(|o| o.version.reference.is_some()) =>
        {
            s.artifact_open_file()
        }
        _ => return false,
    }
    true
}

impl State {
    fn artifacts_ask(&mut self, command: wire::Command, asked: Asked) {
        if let Some(id) = self.send(Command::Artifact(command)) {
            self.hub.artifacts.asked.insert(id, asked);
        }
    }

    /// Shows the open swarm's Artifacts tab, reading its artifacts.
    pub fn open_artifacts(&mut self) {
        let Some(project) = self.hub.open.clone() else {
            return;
        };
        self.hub.memory.open = false;
        let artifacts = &mut self.hub.artifacts;
        artifacts.shown = true;
        artifacts.error = None;
        if artifacts.project.as_ref() != Some(&project) {
            let (cache, waker) = (artifacts.cache.take(), artifacts.waker.take());
            let studio = std::mem::take(&mut artifacts.studio);
            *artifacts = ArtifactsUi {
                shown: true,
                project: Some(project),
                cache,
                waker,
                studio,
                ..ArtifactsUi::default()
            };
        }
        self.artifacts_refresh();
    }

    /// Leaves the Artifacts tab for the chat or Memory.
    pub fn close_artifacts(&mut self) {
        self.hub.artifacts.share = None;
        self.hub.artifacts.shown = false;
        self.hub.artifacts.expanded = false;
        self.hub.artifacts.sources = false;
    }

    // S5: tasks link artifacts
    /// Opens Board task `seq`, one that links the open artifact, in place of the Artifacts tab.
    pub fn artifact_open_task(&mut self, seq: u64) {
        self.close_artifacts();
        self.board_tab(ftll_protocol::hub::board::Tab::Tasks);
        self.show_board(true);
        self.board_open(Some(seq));
    }

    /// Whether the open swarm page shows its Artifacts tab, so its chat is hidden.
    pub(crate) fn artifacts_hide_chat(&self) -> bool {
        let artifacts = &self.hub.artifacts;
        artifacts.shown && self.hub.open.is_some() && artifacts.project == self.hub.open
    }

    /// Reads the list, the archived list (when shown) and the open artifact again.
    fn artifacts_refresh(&mut self) {
        let Some(project) = self.hub.artifacts.project.clone() else {
            return;
        };
        self.hub.artifacts.seen = self.hub_of(&project).map(|hub| hub.artifacts.revision);
        self.artifacts_ask(
            wire::Command::List {
                project: project.clone(),
                archived: false,
            },
            Asked::List(project.clone()),
        );
        if self.hub.artifacts.show_archived {
            self.artifacts_ask(
                wire::Command::List {
                    project: project.clone(),
                    archived: true,
                },
                Asked::Archived(project.clone()),
            );
        }
        if let Some(slug) = self.hub.artifacts.pick.clone() {
            let version = self.hub.artifacts.version;
            self.artifacts_ask(
                wire::Command::Read {
                    project: project.clone(),
                    slug: slug.clone(),
                    version,
                },
                Asked::Read(project, slug, version),
            );
        }
    }

    /// On each hub snapshot: an open tab whose project's artifacts moved reads them again, and a
    /// page that moved to another swarm drops what it held.
    pub(crate) fn artifacts_sync(&mut self) {
        let open = self.hub.open.clone();
        let artifacts = &mut self.hub.artifacts;
        if artifacts.project.is_some() && artifacts.project != open {
            let (cache, waker) = (artifacts.cache.take(), artifacts.waker.take());
            let studio = std::mem::take(&mut artifacts.studio);
            *artifacts = ArtifactsUi {
                cache,
                waker,
                studio,
                ..ArtifactsUi::default()
            };
            return;
        }
        if !artifacts.shown {
            return;
        }
        let Some(project) = artifacts.project.clone() else {
            return;
        };
        let now = self.hub_of(&project).map(|hub| hub.artifacts.revision);
        if now.is_some() && now != self.hub.artifacts.seen {
            self.artifacts_refresh();
        }
    }

    /// Opens `slug` in the reader at its newest version.
    pub fn artifact_pick(&mut self, slug: String) {
        let artifacts = &mut self.hub.artifacts;
        if artifacts.pick.as_deref() == Some(&slug) && artifacts.version.is_none() {
            return;
        }
        artifacts.pick = Some(slug);
        artifacts.version = None;
        artifacts.picking = false;
        self.artifact_reset_reader();
        self.artifacts_refresh();
    }

    fn artifact_reset_reader(&mut self) {
        let artifacts = &mut self.hub.artifacts;
        artifacts.open = None;
        artifacts.draft_sent = None;
        artifacts.reply_sent = None;
        artifacts.share = None;
        artifacts.json = None;
        artifacts.toggled.clear();
        artifacts.quote = None;
        artifacts.quote_at = None;
        artifacts.replying = None;
        artifacts.focus = None;
        artifacts.error = None;
        // H1: another artifact or version gets its own try at the studio.
        artifacts.studio.failed = None;
        artifacts.sources = false;
    }

    /// Shows version `version` of the open artifact (the newest when it is the newest).
    pub fn artifact_version(&mut self, version: u64) {
        let Some(open) = self.hub.artifacts.open.as_ref() else {
            return;
        };
        let newest = open.artifact.version;
        let version = version.clamp(1, newest);
        if version == open.version.version {
            return;
        }
        self.hub.artifacts.version = (version != newest).then_some(version);
        let draft = std::mem::take(&mut self.hub.artifacts.draft);
        self.artifact_reset_reader();
        self.hub.artifacts.draft = draft;
        self.artifacts_refresh();
    }

    /// Opens or closes the folded list under the reader's title.
    pub fn artifact_picking(&mut self, on: bool) {
        self.hub.artifacts.picking = on;
    }

    /// The review view on or off.
    pub fn artifact_expand(&mut self, on: bool) {
        self.hub.artifacts.picking = false;
        self.hub.artifacts.expanded = on;
    }

    pub fn artifact_show_archived(&mut self, on: bool) {
        self.hub.artifacts.show_archived = on;
        if on {
            self.artifacts_refresh();
        }
    }

    fn artifact_change(&mut self, command: wire::Command) {
        let project = command.project().clone();
        self.hub.artifacts.error = None;
        self.artifacts_ask(command, Asked::Change(project));
    }

    /// Pins or unpins the open artifact.
    pub fn artifact_pin(&mut self, pinned: bool) {
        let (Some(project), Some(slug)) = (
            self.hub.artifacts.project.clone(),
            self.hub.artifacts.pick.clone(),
        ) else {
            return;
        };
        self.artifact_change(wire::Command::Pin {
            project,
            slug,
            pinned,
        });
    }

    /// Archives the open artifact, or restores it.
    pub fn artifact_archive(&mut self, archived: bool) {
        let (Some(project), Some(slug)) = (
            self.hub.artifacts.project.clone(),
            self.hub.artifacts.pick.clone(),
        ) else {
            return;
        };
        self.artifact_change(wire::Command::Archive {
            project,
            slug,
            archived,
        });
    }

    /// A selection in the reader changed: a finished, non-empty one is the next comment's quote.
    /// `at` is about where it starts in the text, when the reader knows.
    pub fn artifact_select(&mut self, text: Option<&str>, at: Option<usize>) {
        if let Some(quote) = text.and_then(quote_of)
            && (self.hub.artifacts.quote.as_ref() != Some(&quote) || self.hub.artifacts.quote_at != at)
        {
            self.hub.artifacts.draft_sent = None;
            self.hub.artifacts.quote = Some(quote);
            self.hub.artifacts.quote_at = at;
        }
    }

    /// Drops the selected passage: the next comment is on the whole document.
    pub fn artifact_clear_quote(&mut self) {
        self.hub.artifacts.draft_sent = None;
        self.hub.artifacts.quote = None;
        self.hub.artifacts.quote_at = None;
    }

    /// Sends the draft as a comment on the version shown: on the quote, or the whole document.
    pub fn artifact_comment(&mut self) {
        let artifacts = &self.hub.artifacts;
        let (Some(project), Some(open)) = (artifacts.project.clone(), artifacts.open.as_ref()) else {
            return;
        };
        let text = artifacts.draft.text.trim().to_owned();
        if text.is_empty() || artifacts.draft_sent.is_some() {
            return;
        }
        let anchor = match &artifacts.quote {
            Some(quote) => Anchor::Text {
                quote: quote.clone(),
                occurrence: match (&open.text, artifacts.quote_at) {
                    (Some(body), Some(at)) => wire::occurrence_at(open.version.kind, body, quote, at),
                    _ => 0,
                },
            },
            None => Anchor::Document,
        };
        let command = wire::Command::Comment {
            project: project.clone(),
            slug: open.artifact.slug.clone(),
            version: open.version.version,
            anchor,
            text,
            parent: None,
        };
        self.hub.artifacts.error = None;
        self.send_comment(command, project, None);
    }

    fn send_comment(&mut self, command: wire::Command, project: ProjectId, parent: Option<u64>) {
        if let Some(id) = self.send(Command::Artifact(command)) {
            let a = &mut self.hub.artifacts;
            a.asked.insert(id.clone(), Asked::Comment(project, parent));
            if parent.is_some() {
                a.reply_sent = Some(SentComment {
                    request: id,
                    prefix: a.reply.text.clone(),
                });
            } else {
                a.draft_sent = Some(SentComment {
                    request: id,
                    prefix: a.draft.text.clone(),
                });
            }
        }
    }

    /// Opens or closes the reply field under thread `comment`.
    pub fn artifact_replying(&mut self, comment: Option<u64>) {
        if self.hub.artifacts.replying != comment {
            self.hub.artifacts.reply_sent = None;
            self.hub.artifacts.reply = TextEdit::default();
        }
        self.hub.artifacts.replying = comment;
    }

    /// Sends the reply being written.
    pub fn artifact_reply(&mut self) {
        let artifacts = &self.hub.artifacts;
        let (Some(project), Some(open), Some(parent)) = (
            artifacts.project.clone(),
            artifacts.open.as_ref(),
            artifacts.replying,
        ) else {
            return;
        };
        let text = artifacts.reply.text.trim().to_owned();
        if text.is_empty() || artifacts.reply_sent.is_some() {
            return;
        }
        let command = wire::Command::Comment {
            project: project.clone(),
            slug: open.artifact.slug.clone(),
            version: open.version.version,
            anchor: Anchor::Document,
            text,
            parent: Some(parent),
        };
        self.hub.artifacts.error = None;
        self.send_comment(command, project, Some(parent));
    }

    /// Resolves thread `comment`, or reopens it.
    pub fn artifact_resolve(&mut self, comment: u64, resolved: bool) {
        let (Some(project), Some(slug)) = (
            self.hub.artifacts.project.clone(),
            self.hub.artifacts.pick.clone(),
        ) else {
            return;
        };
        self.artifact_change(wire::Command::Resolve {
            project,
            slug,
            comment,
            resolved,
        });
    }

    /// Lights thread `comment`'s passage, or none.
    pub fn artifact_focus(&mut self, comment: Option<u64>) {
        self.hub.artifacts.focus = comment;
    }

    /// Opens or closes JSON node `path`.
    pub fn artifact_toggle(&mut self, path: String) {
        let toggled = &mut self.hub.artifacts.toggled;
        if !toggled.remove(&path) {
            toggled.insert(path);
        }
    }

    pub fn artifact_share(&mut self, share: wire::Share) {
        let data = &self.hub.artifacts;
        let (Some(project), Some(open)) = (data.project.clone(), data.open.as_ref()) else {
            return;
        };
        if data.share.as_ref().is_some_and(|p| p.pending.is_some()) {
            return;
        }
        let slug = open.artifact.slug.clone();
        let version = open.version.version;
        let command = wire::Command::Share {
            project: project.clone(),
            slug: slug.clone(),
            version,
            share,
        };
        if let Some(id) = self.send(Command::Artifact(command)) {
            let data = &mut self.hub.artifacts;
            data.asked
                .insert(id.clone(), Asked::Share(project, slug, version));
            let panel = data.share.get_or_insert_with(SharePanel::default);
            panel.pending = Some(id);
            panel.error = None;
        }
    }

    /// Opens the HTML version shown in the system browser, from a signed commander link.
    pub fn artifact_open_browser(&mut self, dark: bool) {
        let artifacts = &self.hub.artifacts;
        let (Some(project), Some(open)) = (artifacts.project.clone(), artifacts.open.as_ref()) else {
            return;
        };
        let command = wire::Command::Open {
            project,
            slug: open.artifact.slug.clone(),
            version: open.version.version,
            dark,
        };
        self.artifacts_ask(command, Asked::Open);
    }

    /// Opens a code or file reference in the files panel, in the checkout of the thread that
    /// published it, on its machine.
    pub fn artifact_open_file(&mut self) {
        let Some(reference) = self
            .hub
            .artifacts
            .open
            .as_ref()
            .and_then(|o| o.version.reference.clone())
        else {
            return;
        };
        if self.store.shell.thread(&reference.thread).is_none() {
            self.hub.artifacts.error = Some(
                self.tr("The thread that published this is gone, so its checkout can't be opened.")
                    .into(),
            );
            return;
        }
        self.select(reference.thread.clone());
        self.files_open(&reference.path, reference.line);
    }

    pub(crate) fn shows_artifact_read(&self, request: &RequestId) -> bool {
        let a = &self.hub.artifacts;
        a.shown
            && matches!(a.asked.get(request),
            Some(Asked::List(p) | Asked::Read(p, ..)) if a.project.as_ref() == Some(p))
    }

    /// Only the visible selection can change the reader. A previous version may still
    /// have a read in flight, and the archive may have been folded shut.
    /// Whether the Artifacts tab's reader is what the window shows (H1: the studio lives only
    /// then).
    pub(crate) fn artifacts_on_screen(&self) -> bool {
        let Some(project) = &self.hub.open else {
            return false;
        };
        super::artifacts_open(self, project)
            && !self.onboarding.open
            && !self.sidebar.settings
            && !self.machines.open
            && !self.hub.automations.open
            && self.open_captain_page().is_none()
            && !self.batch_hides_chat()
            && !self.hub.board.shown
    }

    pub(crate) fn artifact_beat(&self, request: &RequestId, success: bool) -> bool {
        let a = &self.hub.artifacts;
        let Some(project) = &self.hub.open else {
            return false;
        };
        self.artifacts_on_screen()
            && match a.asked.get(request) {
                Some(Asked::Comment(p, parent)) => {
                    let sent = if parent.is_some() {
                        &a.reply_sent
                    } else {
                        &a.draft_sent
                    };
                    p == project && sent.as_ref().is_some_and(|sent| &sent.request == request)
                }
                Some(Asked::List(p)) => p == project,
                Some(Asked::Archived(p)) => success && a.show_archived && p == project,
                Some(Asked::Read(p, slug, version)) => {
                    p == project && a.pick.as_ref() == Some(slug) && a.version == *version
                }
                _ => false,
            }
    }

    /// Replies to `artifact.*`.
    pub(crate) fn artifacts_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.hub.artifacts.asked.remove(request) else {
            return;
        };
        let project = self.hub.artifacts.project.clone();
        let current = |p: &ProjectId| project.as_ref() == Some(p);
        match (asked, outcome) {
            (
                Asked::List(p),
                Ok(Reply::Artifact(wire::Reply::Listing {
                    summary, artifacts, ..
                })),
            ) if current(&p) => {
                self.hub.artifacts.listing = Some(Listing {
                    summary: *summary,
                    artifacts: artifacts.clone(),
                });
                // Nothing picked yet: the first one opens.
                if self.hub.artifacts.pick.is_none()
                    && let Some(first) = artifacts.first()
                {
                    self.artifact_pick(first.slug.clone());
                }
            }
            (Asked::List(p), Err(error)) if current(&p) => {
                self.hub.artifacts.error = Some(error.message.clone());
            }
            (Asked::Archived(p), Ok(Reply::Artifact(wire::Reply::Listing { artifacts, .. })))
                if current(&p) =>
            {
                self.hub.artifacts.archived = Some(artifacts.clone());
            }
            (
                Asked::Read(p, slug, version),
                Ok(Reply::Artifact(wire::Reply::Artifact {
                    artifact,
                    version: shown,
                    text,
                    comments,
                    tasks,
                    ..
                })),
            ) if current(&p)
                && self.hub.artifacts.pick.as_deref() == Some(&slug)
                && self.hub.artifacts.version == version =>
            {
                let artifacts = &mut self.hub.artifacts;
                if shown.kind == Kind::Json {
                    let fresh = artifacts
                        .json
                        .as_ref()
                        .is_none_or(|doc| doc.version != shown.version || doc.slug != slug);
                    if fresh {
                        artifacts.json = text
                            .as_deref()
                            .map(|text| json::Doc::parse(&slug, shown.version, text));
                    }
                } else {
                    artifacts.json = None;
                }
                if artifacts
                    .open
                    .as_ref()
                    .is_none_or(|o| o.version.version != shown.version)
                {
                    artifacts.share = None;
                    artifacts.sources = false;
                    artifacts.draft_sent = None;
                    artifacts.reply_sent = None;
                }
                artifacts.open = Some(Opened {
                    artifact: artifact.clone(),
                    version: shown.clone(),
                    text: text.clone(),
                    comments: comments.clone(),
                    tasks: tasks.clone(),
                });
            }
            (Asked::Read(p, slug, version), Err(error))
                if current(&p)
                    && self.hub.artifacts.pick.as_deref() == Some(&slug)
                    && self.hub.artifacts.version == version =>
            {
                self.hub.artifacts.error = Some(error.message.clone());
            }
            (Asked::Change(p), Ok(_)) if current(&p) => self.artifacts_refresh(),
            (Asked::Comment(p, parent), result) if current(&p) => {
                let a = &mut self.hub.artifacts;
                let sent = if parent.is_some() {
                    &mut a.reply_sent
                } else {
                    &mut a.draft_sent
                };
                if let Some(sent) = sent.take_if(|sent| &sent.request == request) {
                    if let Err(error) = result {
                        a.error = Some(error.message.clone());
                    } else if parent.is_some() {
                        // Leave the field ready for a follow-up. Closing here would first
                        // shrink the card, then grow it again when the new reply arrives.
                        sent.acknowledge(&mut a.reply);
                    } else if sent.acknowledge(&mut a.draft) {
                        self.artifact_clear_quote();
                    }
                }
                if result.is_ok() {
                    self.artifacts_refresh();
                }
            }
            (Asked::Change(p), Err(error)) if current(&p) => {
                self.hub.artifacts.error = Some(error.message.clone());
            }
            (
                Asked::Preview(key),
                Ok(Reply::Visual(VisualReply::Rendered {
                    blob,
                    width,
                    height,
                    scale,
                    ..
                })),
            ) => {
                self.artifact_fetch(key, blob.clone(), *width, *height, *scale);
            }
            (Asked::Preview(key), Err(error)) => {
                self.hub
                    .artifacts
                    .pictures
                    .insert(key, Picture::Failed(error.message.clone()));
            }
            (Asked::Share(p, slug, version), outcome)
                if current(&p)
                    && self
                        .hub
                        .artifacts
                        .open
                        .as_ref()
                        .is_some_and(|o| o.artifact.slug == slug && o.version.version == version) =>
            {
                if let Some(panel) = self.hub.artifacts.share.as_mut()
                    && panel.pending.as_ref() == Some(request)
                {
                    panel.pending = None;
                    match outcome {
                        Ok(Reply::Artifact(wire::Reply::Share {
                            generation,
                            link,
                            expires,
                            comments,
                        })) => {
                            panel.generation.clone_from(generation);
                            panel.link.clone_from(link);
                            panel.expires = *expires;
                            panel.comments = *comments;
                            panel.through = None;
                        }
                        Err(e) => panel.error = Some(e.message.clone()),
                        _ => panel.error = Some(language.tr("Could not check the link.").into()),
                    }
                }
            }
            (Asked::Open, Ok(Reply::Visual(VisualReply::Link { url, .. }))) => {
                self.hub.artifacts.opening = Some(url.clone());
            }
            // H1: the studio's store.
            (Asked::Kv(p, slug, call), outcome) if current(&p) => {
                let outcome = match outcome {
                    Ok(Reply::Artifact(wire::Reply::Kv {
                        revision, entries, ..
                    })) => Ok((*revision, serde_json::to_value(entries).unwrap_or_default())),
                    Ok(_) => Err(language.tr("FTLL answered something else.").to_owned()),
                    Err(error) => Err(error.message.clone()),
                };
                self.studio_store(p, slug, call, outcome);
            }
            (Asked::Open, Err(error)) => {
                self.hub.artifacts.error = Some(localized!(
                    language,
                    "Couldn't open it in the browser: {}",
                    "No se pudo abrir en el navegador: {}",
                    error.message
                ));
            }
            _ => {}
        }
    }

    /// Fetches `blob` for `key` off the UI thread; [`poll`] decodes it.
    fn artifact_fetch(&mut self, key: PicKey, blob: BlobId, width: u32, height: u32, scale: f32) {
        let receiver = self.outbox.as_ref().and_then(|o| o.get_blob(blob));
        let Some(receiver) = receiver else {
            self.hub.artifacts.pictures.insert(
                key,
                Picture::Failed(self.tr("this connection can't fetch pictures").into()),
            );
            return;
        };
        self.hub
            .artifacts
            .pictures
            .insert(key.clone(), Picture::Fetching { width, height, scale });
        let slot = self.hub.artifacts.fetched.clone();
        let waker = self.hub.artifacts.waker.clone();
        let _ = std::thread::Builder::new()
            .name("ftll-artifact-blob".into())
            .spawn(move || {
                let bytes = match receiver.blocking_recv() {
                    Ok(Ok(bytes)) => Ok(bytes),
                    Ok(Err(error)) => Err(error.message),
                    Err(_) => Err("the connection closed".into()),
                };
                slot.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((key, bytes));
                if let Some(waker) = waker {
                    waker();
                }
            });
    }
}

/// Pictures kept decoded at once; others are dropped when the reader moves on.
const KEPT: usize = 8;

/// The app's poll: asks for wanted pictures, decodes fetched ones, opens a browser link.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let wanted: Vec<PicKey> = s.hub.artifacts.wanted.borrow_mut().drain(..).collect();
    for key in wanted {
        if s.hub.artifacts.pictures.contains_key(&key) {
            continue;
        }
        match key.dark {
            // An image is its blob, named by the version shown.
            None => {
                let blob = s
                    .hub
                    .artifacts
                    .open
                    .as_ref()
                    .filter(|o| o.artifact.slug == key.slug && o.version.version == key.version)
                    .map(|o| o.version.blob.clone());
                if let Some(blob) = blob {
                    s.artifact_fetch(key, blob, 0, 0, 1.0);
                    changed = true;
                }
            }
            Some(dark) => {
                let command = Command::Artifact(wire::Command::Preview {
                    project: key.project.clone(),
                    slug: key.slug.clone(),
                    version: key.version,
                    dark,
                    width: PREVIEW_WIDTH,
                });
                if let Some(id) = s.send(command) {
                    s.hub.artifacts.asked.insert(id, Asked::Preview(key.clone()));
                    s.hub.artifacts.pictures.insert(key, Picture::Asked);
                    changed = true;
                }
            }
        }
    }
    let fetched: Vec<Fetched> = std::mem::take(
        &mut *s
            .hub
            .artifacts
            .fetched
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    );
    for (key, bytes) in fetched {
        let Some(Picture::Fetching { width, height, scale }) = s.hub.artifacts.pictures.get(&key) else {
            continue;
        };
        let (width, height, scale) = (*width, *height, *scale);
        let picture = match (bytes, s.hub.artifacts.cache.as_ref()) {
            (Ok(bytes), Some(cache)) => {
                let bytes: Arc<[u8]> = bytes.into();
                Picture::Shown {
                    image: cache.load(bytes.clone()),
                    original: key.dark.is_none().then_some(bytes),
                    width,
                    height,
                    scale,
                }
            }
            (Ok(_), None) => Picture::Failed(s.tr("pictures can't be shown here").into()),
            (Err(why), _) => Picture::Failed(why),
        };
        s.hub.artifacts.pictures.insert(key, picture);
        changed = true;
    }
    // Keep the pictures of what shows, and a few others.
    if s.hub.artifacts.pictures.len() > KEPT {
        let keep = s.hub.artifacts.picture_key(true);
        let keep_light = s.hub.artifacts.picture_key(false);
        s.hub.artifacts.pictures.retain(|k, p| {
            Some(k) == keep.as_ref()
                || Some(k) == keep_light.as_ref()
                || matches!(p, Picture::Asked | Picture::Fetching { .. })
        });
    }
    // H1: the studio opens, closes and talks with its page.
    changed |= studio::poll(s);
    if let Some(url) = s.hub.artifacts.opening.take()
        && tx.open_url(&url).is_err()
    {
        s.hub.artifacts.error = Some(s.tr("Couldn't open the browser.").into());
        changed = true;
    }
    changed
}
