//! Construct mode as a conversation beside the canvas Iris draws (`docs/GENERATIVE-CANVAS.md`).
//! The rail stays; the conversation is the chief's thread view, placed where the canvas says;
//! the rest is `ftll-canvas`. This file only connects the two: live data from the client store,
//! presses into the commands the app already sends.

use ftll_canvas::act::{Effect, EffectKind};
use ftll_canvas::view::{Frame, Hold, Live};
use ftll_protocol::canvas::{self as wire, Binding, Source};
use ftll_protocol::{Command, StreamItem, ThreadStatus};
use rune::El;

use crate::app::State;
use crate::theme::{Theme, size};

/// What a binding reads, from what this device's link already holds and nothing else: a binding
/// never starts a request, so it can show nothing this device couldn't already read.
pub(crate) struct LiveData<'a> {
    store: &'a ftll_client::Store,
    artifacts: &'a crate::hub::artifacts::ArtifactsUi,
}

impl Live for LiveData<'_> {
    fn image(&self, id: &ftll_protocol::lane::BlobId) -> Option<rune::Image> {
        use crate::hub::artifacts::Picture;
        let key = self.artifacts.picture_key(false)?;
        let open = self.artifacts.open.as_ref()?;
        if key.dark.is_some()
            || &open.version.blob != id
            || !self.store.shell.projects.iter().any(|p| p.id == key.project)
        {
            return None;
        }
        match self.artifacts.picture(&key)? {
            Picture::Shown { image, .. } if image.is_ready() && image.error().is_none() => {
                Some(image.clone())
            }
            _ => None,
        }
    }

    fn number(&self, b: &Binding) -> Option<f32> {
        let store = self.store;
        match b.source {
            Source::Thread => {
                let thread = store.shell.thread(&b.id.as_str().into())?;
                Some(match b.field.as_str() {
                    "running" => f32::from(thread.status == ThreadStatus::Running),
                    "waiting" => f32::from(matches!(
                        thread.status,
                        ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
                    )),
                    _ => return None,
                })
            }
            Source::Machine => {
                let fleet = store.fleet.as_ref()?;
                let m = fleet
                    .machines
                    .iter()
                    .find(|m| m.machine.id.as_str() == b.id || m.machine.name == b.id)?;
                let load = m.machine.load.unwrap_or_default();
                Some(match b.field.as_str() {
                    "online" => f32::from(m.machine.status == ftll_protocol::machine::MachineStatus::Online),
                    "load" => load.running_runs as f32,
                    "threads" => load.running_threads as f32,
                    _ => return None,
                })
            }
            Source::Fleet => {
                let fleet = store.fleet.as_ref()?;
                let online = fleet
                    .machines
                    .iter()
                    .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
                    .count();
                Some(match b.field.as_str() {
                    "online" => online as f32,
                    "offline" => (fleet.machines.len() - online) as f32,
                    "running" => fleet
                        .machines
                        .iter()
                        .map(|m| m.machine.load.unwrap_or_default().running_runs)
                        .sum::<u32>() as f32,
                    _ => return None,
                })
            }
            Source::Queue => {
                let queue = store.queue.as_ref()?;
                match b.field.as_str() {
                    "waiting" if b.id == "all" => Some(queue.entries.len() as f32),
                    "waiting" => Some(f32::from(queue.entries.iter().any(|e| e.key == b.id))),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn text(&self, b: &Binding) -> Option<String> {
        let store = self.store;
        match (b.source, b.field.as_str()) {
            (Source::Thread, "title") => Some(store.shell.thread(&b.id.as_str().into())?.title.clone()),
            (Source::Machine, "name") => store
                .fleet
                .as_ref()?
                .machines
                .iter()
                .find(|m| m.machine.id.as_str() == b.id)
                .map(|m| m.machine.name.clone()),
            (Source::Queue, "title") => store
                .queue
                .as_ref()?
                .entries
                .iter()
                .find(|e| e.key == b.id)
                .map(|e| e.title.clone()),
            _ => None,
        }
    }
}

impl State {
    /// After the store folded a canvas item: tell the canvas what changed. Whether it animates
    /// is `motion::beat`'s call.
    pub(crate) fn canvas_took(&mut self, patch: Option<&wire::Patch>) {
        let Some(doc) = self.store.canvas.as_ref() else {
            return;
        };
        let now = self.chief.canvas_now;
        self.chief.canvas.take(doc, patch, now);
    }

    fn canvas_effect(&mut self, effect: Effect) {
        match effect.kind().clone() {
            EffectKind::Say { node, revision } => {
                self.send(Command::Canvas(wire::Command::Act {
                    conversation: wire::CHIEF.into(),
                    node,
                    revision,
                }));
            }
            EffectKind::Answer { entry, option } => {
                self.send(Command::Queue(ftll_protocol::queue::Command::Answer {
                    entry,
                    answer: ftll_protocol::queue::Answer::Text { text: option },
                }));
            }
            EffectKind::Review { entry } => self.open_entry(entry),
            EffectKind::Open { source, id } => match source {
                Source::Thread => self.select(id.as_str().into()),
                Source::Swarm => self.open_captain(id.as_str().into()),
                _ => self.notice = Some(format!("Open {id} from the sidebar.")),
            },
        }
    }

    fn canvas_local(&mut self, change: ftll_canvas::view::Local) {
        self.chief.canvas.local(change);
    }

    fn canvas_hold(&mut self, hold: Option<Hold>) {
        self.chief.canvas.set_hold(hold);
    }
}

/// The canvas item in `item`, cloned, before the store takes it.
pub(crate) fn patch_of(update: &ftll_client::Update) -> Option<Option<wire::Patch>> {
    match update {
        ftll_client::Update::Stream {
            item: StreamItem::Canvas(down),
            ..
        } => Some(match &**down {
            wire::Down::Patch { patch, replay: false } => Some((**patch).clone()),
            _ => None,
        }),
        _ => None,
    }
}

/// Moving blocks move while Construct mode shows; a still canvas asks for nothing.
pub(crate) fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    s.chief.canvas_now = now;
    if !s.chief_visible() {
        return false;
    }
    let Some(doc) = s.store.canvas.as_ref() else {
        return false;
    };
    let reduced = s.motion.reduced();
    let live = LiveData {
        store: &s.store,
        artifacts: &s.hub.artifacts,
    };
    let canvas = &mut s.chief.canvas;
    canvas.poll(doc, now, &live, reduced, tx)
}

/// The screen: the canvas filling Construct mode, with the chief's conversation as its chat.
pub(crate) fn view(s: &State, th: &Theme, window: (f32, f32), top: f32) -> El {
    let size = [
        (window.0 - s.side_width()).max(320.0),
        (window.1 - top).max(320.0),
    ];
    let empty = wire::Document::default();
    let doc = s.store.canvas.as_ref().unwrap_or(&empty);
    let (chat, _) = ftll_canvas::view::chat_place(doc.chat, s.chief.canvas.hold(), size);
    // The thread view sizes itself from the window: give it one as wide as the chat.
    let chat_window = (chat[2] + s.side_width(), chat[3] + top);
    let entries = s
        .store
        .queue
        .as_ref()
        .map(|q| q.entries.as_slice())
        .unwrap_or(&[]);
    s.chief.canvas.view(
        doc,
        Frame {
            theme: th,
            size,
            live: &LiveData {
                store: &s.store,
                artifacts: &s.hub.artifacts,
            },
            queue: entries,
            chat: crate::thread::view(s, th, chat_window),
            on_effect: State::canvas_effect,
            on_hold: State::canvas_hold,
            on_local: State::canvas_local,
        },
    )
}

/// The height of the bar above the canvas.
pub(crate) const TOP: f32 = size::BAR;
