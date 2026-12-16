//! What the transcript remembers beyond the store: what's expanded, the tool visibility mode, the
//! find bar, the image being viewed, and the intents it raised for other panes.

use crate::i18n::Translate;
use std::collections::HashSet;

use ftll_client::ThreadView;
use ftll_protocol::{StreamItem, TurnItemBody, TurnItemId};
use rune::{ImageCache, Tx};

use super::find::Find;
use super::images::Images;
use super::links::FileRef;
use super::timeline::{Timeline, ToolVisibility};

/// Something the transcript asks another pane to do. Panes that handle one take it from
/// [`TranscriptState::intents`]; until they exist the transcript does the fallback in
/// [`TranscriptState::emit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Open a file in the thread's project, at a line if one was named. The path is relative to
    /// the project and checked only lexically ([`super::links::in_project`]).
    OpenFile(FileRef),
    /// Show a changed file in the diff pane; `path` is relative to the project.
    OpenDiff { item: TurnItemId, path: String },
}

pub struct TranscriptState {
    pub timeline: Timeline,
    /// Keys of expanded parts: reasoning, tool calls, diffs, subagent cards, tool groups.
    pub expanded: HashSet<String>,
    pub find: Option<Find>,
    pub at_bottom: bool,
    /// A picture can have any luminance. Use a solid backing for the
    /// controls when a picture is in the last part of the viewport.
    pub(super) media_at_foot: bool,
    /// The last bottom edge reported between polls, before we have a Tx.
    pub(super) pending_bottom: Option<bool>,
    /// The activity strip at the very end has scrolled entirely out of view.
    pub(crate) tail_hidden: bool,
    /// The `data:` URI of the image shown full size.
    pub zoomed: Option<String>,
    /// A short confirmation, such as a copied path.
    pub toast: Option<String>,
    /// Raised and not yet taken by the pane that handles them.
    pub intents: Vec<Intent>,
    pub images: Images,
    /// How each expanded output is split into chunks.
    pub outputs: super::output::Outputs,
    /// Bumped when anything rows draw beyond their items changes, so every row redraws.
    pub epoch: u64,
    /// How many rows have been built rather than reused, to prove what a change costs.
    pub row_builds: std::cell::Cell<u64>,
    /// N2: this window's part in math rendering, which wakes it when a formula is drawn.
    pub(crate) math: rune::Provided<super::markdown::Math>,
    /// N2: a selection has settled in the transcript, so the Quote toolbar shows over it.
    pub quoting: bool,
    /// N2, scenes only: a selection to make once the transcript is drawn (a key path and a
    /// byte range), since a scene builds state and can't reach the runtime.
    pub select_once: Option<(String, std::ops::Range<usize>)>,
}

impl Default for TranscriptState {
    fn default() -> Self {
        Self {
            timeline: Timeline::default(),
            expanded: HashSet::new(),
            find: None,
            at_bottom: true,
            media_at_foot: false,
            pending_bottom: None,
            tail_hidden: false,
            zoomed: None,
            toast: None,
            intents: Vec::new(),
            images: Images::default(),
            outputs: super::output::Outputs::default(),
            epoch: 0,
            row_builds: std::cell::Cell::new(0),
            math: rune::Provided::new(super::markdown::Math::default()),
            quoting: false,
            select_once: None,
        }
    }
}

impl TranscriptState {
    /// Notes a stream item before the store applies it.
    pub fn observe(&mut self, item: &StreamItem) {
        self.timeline.observe(item);
        // A delta grows an output; an upsert may replace it, so its split starts over. A snapshot
        // may replace every item: every split starts over under a new version, and every row
        // redraws.
        match item {
            StreamItem::Event(record) => {
                if let ftll_protocol::Event::ItemUpserted { item } = &record.event {
                    self.outputs.replaced(&item.id);
                }
            }
            StreamItem::Thread(_) => {
                self.outputs.replaced_all();
                self.epoch += 1;
            }
            _ => {}
        }
    }

    /// Brings the rows up to date with the thread on screen.
    pub fn sync(&mut self, view: Option<&ThreadView>) {
        self.timeline.sync(view, &self.expanded);
    }

    /// Forgets what belonged to the thread left behind.
    pub fn reset(&mut self) {
        let images = self.images.take_cache();
        let mode = self.timeline.mode();
        let math = self.math.clone();
        *self = TranscriptState::default();
        self.timeline.set_mode(mode);
        self.images.set_cache(images);
        self.math = math;
    }

    pub fn set_image_cache(&mut self, cache: ImageCache) {
        self.images.set_cache(Some(cache));
    }

    /// Opens or closes what `key` names. Folds and cards change which rows exist, so the
    /// timeline rebuilds at its next sync ([`State::toggle`] syncs at once).
    pub fn toggle(&mut self, key: &str) {
        if !self.expanded.remove(key) {
            self.expanded.insert(key.to_owned());
        }
        if key.starts_with("group-") || key.starts_with("subagent-") || key.starts_with("turn-") {
            self.timeline.invalidate();
        }
        self.epoch += 1;
    }

    pub fn is_expanded(&self, key: &str) -> bool {
        self.expanded.contains(key)
    }

    pub fn set_visibility(&mut self, mode: ToolVisibility) {
        self.timeline.set_mode(mode);
        self.epoch += 1;
    }

    pub fn zoom(&mut self, uri: Option<String>) {
        self.images.open(uri.as_deref());
        self.zoomed = uri;
        self.epoch += 1;
    }

    // Thread extras (U4)
    /// Opens `part` full size, laid out at its known size while it decodes.
    pub fn zoom_part(&mut self, part: &ftll_protocol::ImagePart) {
        self.images.open_part(part);
        self.zoomed = Some(part.uri.clone());
        self.epoch += 1;
    }

    /// Raises `intent` for the pane that handles it, and meanwhile does what the transcript can:
    /// opens the diff a file reference points at in this thread, or copies the path.
    pub fn emit(
        &mut self,
        intent: Intent,
        view: Option<&ThreadView>,
        tx: &mut Tx,
        language: crate::theme::Language,
    ) {
        match &intent {
            Intent::OpenFile(file) => match view.and_then(|v| changed_file(v, &file.path)) {
                Some((item, index)) => {
                    self.expanded.insert(format!("diff-{item}-{index}"));
                    // In a finished turn the file sits in its changes card: open its row, and
                    // the card if it was folded.
                    self.expanded.insert(format!("file-{item}-{index}"));
                    if let Some(run) = view
                        .and_then(|v| v.items.iter().find(|i| i.id == item))
                        .and_then(|i| i.run.as_ref())
                    {
                        self.expanded.remove(&format!("changes-fold-{run}"));
                    }
                    tx.scroll_into_view(format!("diff-card-{item}-{index}"));
                    self.toast = Some(localized!(
                        language,
                        "Changed in this thread: {}",
                        "Cambio en este hilo: {}",
                        file.label()
                    ));
                }
                None => {
                    tx.copy(file.label());
                    self.toast = Some(localized!(
                        language,
                        "Copied {}",
                        "Se ha copiado {}",
                        file.label()
                    ));
                }
            },
            Intent::OpenDiff { path, .. } => {
                tx.copy(path.clone());
                self.toast = Some(localized!(
                    language,
                    "Copied {path}; the diff pane will open it",
                    "Se ha copiado {path}. Se abrirá en el panel de cambios."
                ));
            }
        }
        self.epoch += 1;
        self.intents.push(intent);
    }
}

/// The file-change item and patch in `view` that changed `path`, newest first. Paths match when
/// one ends with the other, since agents mix absolute and project-relative paths.
fn changed_file(view: &ThreadView, path: &str) -> Option<(TurnItemId, usize)> {
    let same = |a: &str, b: &str| a == b || a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"));
    view.items.iter().rev().find_map(|item| match &item.body {
        TurnItemBody::FileChange { diffs, .. } => diffs
            .iter()
            .position(|d| same(&d.path, path))
            .map(|index| (item.id.clone(), index)),
        _ => None,
    })
}
