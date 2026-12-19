//! Accessibility and input (N2): what a screen reader hears as threads change, the window's title
//! saying where things stand, and F6 moving the keyboard between the window's regions.
//!
//! Announcements come from the same fold the notifications do ([`crate::notify`]): a thread that
//! comes to wait on you, finishes or fails, never on first sight. The thread you're looking at is
//! said plainly ("The agent finished"); another one by name, politely, and only when it would
//! notify. They queue here and go out through [`rune::Tx::announce`] on the next frame.
//!
//! The title is worked out only when the shell changed or another thread opened, never per frame.

use crate::i18n::Translate;
use std::collections::VecDeque;

use ftll_protocol::{ThreadId, ThreadStatus};
use rune::{LiveRegion, Tx};

use crate::app::State;
use crate::notify::Kind;

/// Announcements held for the next frame; past this the oldest go, as a reader would skip them.
const MAX_QUEUED: usize = 8;

/// The window's name with no thread open.
pub const APP_TITLE: &str = "FTLL";

#[derive(Default)]
pub struct A11y {
    spoken: VecDeque<(String, LiveRegion)>,
    /// The title last set, and the thread it was for.
    title: Option<String>,
    title_for: Option<ThreadId>,
    /// The shell changed since the title was worked out.
    stale: bool,
    /// Scenes only: a region to focus, as F6 would, once the window is drawn.
    pub focus_once: Option<&'static str>,
}

impl A11y {
    fn say(&mut self, text: String, how: LiveRegion) {
        if self.spoken.len() == MAX_QUEUED {
            self.spoken.pop_front();
        }
        self.spoken.push_back((text, how));
    }

    /// A thread changed as `kind` says. `open` is whether it is the one on screen; `title` names
    /// it otherwise. `loud` is whether a notification would go for it (not snoozed, settled or
    /// archived), which other threads need to be heard at all.
    pub(crate) fn changed(
        &mut self,
        language: crate::theme::Language,
        kind: Kind,
        open: bool,
        title: &str,
        loud: bool,
    ) {
        let assertive = matches!(kind, Kind::Approval | Kind::Question | Kind::Failed);
        let how = if open && assertive {
            LiveRegion::Assertive
        } else {
            LiveRegion::Polite
        };
        let text = match (open, kind) {
            (true, Kind::Approval) => language.tr("The agent waits for your approval").to_owned(),
            (true, Kind::Question) => language.tr("The agent asks you a question").to_owned(),
            (true, Kind::Finished) => language.tr("The agent finished").to_owned(),
            (true, Kind::Failed) => language.tr("The run failed").to_owned(),
            (true, Kind::Swarm) => language.tr("The swarm waits on you").to_owned(),
            (false, _) if !loud => return,
            (false, kind) => format!("{title}: {}", language.tr(kind.words()).to_lowercase()),
        };
        self.say(text, how);
    }

    /// The shell moved: the title is worked out again on the next frame.
    pub(crate) fn touch(&mut self) {
        self.stale = true;
    }
}

/// The window's title for the open thread and what waits on you: the thread's name, what it is
/// doing when that's worth knowing, and how many threads wait on you first.
pub fn title(s: &State) -> String {
    let waiting = crate::notify::inbox_count(s);
    let thread = s.selected.as_ref().and_then(|id| s.store.shell.thread(id));
    let mut out = match thread {
        Some(t) => {
            let name = if t.title.trim().is_empty() {
                s.tr("New thread")
            } else {
                t.title.trim()
            };
            match t.status {
                ThreadStatus::Running => localized!(s, "{name}, working", "{name}, en curso"),
                ThreadStatus::NeedsApproval => {
                    localized!(s, "{name}, waits for approval", "{name}, espera aprobación")
                }
                ThreadStatus::NeedsInput => {
                    localized!(s, "{name}, waits for an answer", "{name}, espera respuesta")
                }
                ThreadStatus::Failed => localized!(s, "{name}, failed", "{name}, error"),
                ThreadStatus::Idle | ThreadStatus::Interrupted => name.to_owned(),
            }
        }
        None => APP_TITLE.to_owned(),
    };
    if waiting > 0 {
        out = format!("({waiting}) {out}");
    }
    out
}

/// Says what queued, and sets the title when it changed. Changes nothing the view draws.
pub fn poll(s: &mut State, tx: &mut Tx) {
    if let Some(key) = s.a11y.focus_once.take() {
        tx.focus(key, true);
    }
    while let Some((text, how)) = s.a11y.spoken.pop_front() {
        tx.announce(text, how);
    }
    if !s.a11y.stale && s.a11y.title_for == s.selected && s.a11y.title.is_some() {
        return;
    }
    s.a11y.stale = false;
    s.a11y.title_for = s.selected.clone();
    let now = title(s);
    if s.a11y.title.as_deref() != Some(now.as_str()) {
        tx.set_title(now.clone());
        s.a11y.title = Some(now);
    }
}

/// A region F6 visits: the key of its root and what a reader is told on arriving.
struct Region {
    key: &'static str,
    name: &'static str,
}

/// The regions showing now, in reading order: the sidebar, the transcript, the composer, the panel.
fn regions(s: &State) -> Vec<Region> {
    let mut out = Vec::with_capacity(4);
    if !s.sidebar.hidden() {
        let key = match s.appearance.look.frame {
            ftll_design::window::Frame::L => "sidebar-panel",
            _ => "sidebar",
        };
        out.push(Region {
            key,
            name: s.tr("Sidebar"),
        });
    }
    let thread_shown = s.selected.is_some()
        && !s.sidebar.settings
        && !s.machines.open
        && !s.hub.automations.open
        && s.hub.open.is_none()
        && s.queue.open.is_none();
    if thread_shown {
        out.push(Region {
            key: crate::thread::FOCUS_ANCHOR,
            name: s.tr("Transcript"),
        });
        out.push(Region {
            key: "composer-input",
            name: s.tr("Composer"),
        });
        if s.git.open {
            out.push(if s.git.tab == crate::git::Tab::Terminal {
                Region {
                    key: "terminal",
                    name: s.tr("Terminal"),
                }
            } else {
                Region {
                    key: crate::git::panel::PANEL,
                    name: "Panel",
                }
            });
        }
    }
    out
}

/// F6 (or ⇧F6 with `step` -1): focus moves to the next region that shows, wrapping, from the
/// one that holds focus now (or from before the first).
pub fn step_region(s: &mut State, tx: &mut Tx, step: isize) {
    let regions = regions(s);
    if regions.is_empty() {
        return;
    }
    let at = tx.focused_path().and_then(|path| {
        regions
            .iter()
            .position(|r| path.split('/').any(|part| part == r.key))
    });
    let n = regions.len() as isize;
    let next = match at {
        Some(i) => (i as isize + step).rem_euclid(n),
        None if step > 0 => 0,
        None => n - 1,
    } as usize;
    let region = &regions[next];
    tx.focus(region.key, true);
    tx.announce(region.name, LiveRegion::Polite);
}

/// F6 has brought the keyboard to the transcript, which shows its focus ring.
pub fn scene_transcript_focused(s: &mut State) {
    crate::thread::scenes::diagrams(s);
    s.sidebar.closed = true;
    s.sidebar.tabs = s.selected.iter().cloned().collect();
    s.a11y.focus_once = Some(crate::thread::FOCUS_ANCHOR);
}
