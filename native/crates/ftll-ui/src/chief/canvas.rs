//! Construct mode as a conversation beside the canvas Iris draws (`docs/GENERATIVE-CANVAS.md`).
//! The rail stays; the conversation is the chief's thread view, placed where the canvas says;
//! the rest is `ftll-canvas`. This file only connects the two: live data from the client store,
//! presses into the commands the app already sends.

mod live;

use ftll_canvas::act::{Effect, EffectKind};
use ftll_canvas::view::{Frame, Hold, Live};
use ftll_protocol::canvas::{self as wire, Binding, Source};
use ftll_protocol::{Command, StreamItem, ThreadStatus};
use rune::El;

use crate::app::State;
use crate::theme::Theme;

/// What a binding reads, from what this device's link already holds and nothing else: a binding
/// never starts a request, so it can show nothing this device couldn't already read.
pub(crate) struct LiveData<'a> {
    store: &'a ftll_client::Store,
    today: Option<&'a ftll_protocol::chief::Today>,
    sidebar: &'a crate::sidebar::Sidebar,
    /// Shared by the spend figure and its spark for this frame.
    costs: std::cell::RefCell<std::collections::HashMap<String, Option<Vec<f32>>>>,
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
                let m = self.machine(&b.id)?;
                Some(match b.field.as_str() {
                    "online" => f32::from(m.machine.status == ftll_protocol::machine::MachineStatus::Online),
                    "queue" => return self.queued(m),
                    "load" => m.machine.load?.running_runs as f32,
                    "threads" => m.machine.load?.running_threads as f32,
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
            _ => self.reading(b),
        }
    }

    fn series(&self, b: &Binding) -> Option<Vec<f32>> {
        if b.source == Source::Swarm && b.field == "history" {
            return self.costs(&b.id, |values| values.to_vec());
        }
        if b.source != Source::Machine || b.field != "load" {
            return None;
        }
        let m = self.machine(&b.id)?;
        if m.history.is_empty() {
            return None;
        }
        let mut values: Vec<_> = m.history.iter().map(|v| *v as f32).collect();
        if let Some(load) = m.machine.load {
            values.push(load.running_runs as f32);
        }
        Some(values)
    }

    fn text(&self, b: &Binding) -> Option<String> {
        let store = self.store;
        match (b.source, b.field.as_str()) {
            (Source::Usage, "tokens") if b.id == "today" => Some(self.today?.tokens.to_string()),
            (Source::Usage, "budget") if b.id == "today" => Some(self.today?.budget.to_string()),
            (Source::Thread, "title") => Some(store.shell.thread(&b.id.as_str().into())?.title.clone()),
            (Source::Machine, "name") => Some(self.machine(&b.id)?.machine.name.clone()),
            (Source::Queue, "title") => store
                .queue
                .as_ref()?
                .entries
                .iter()
                .find(|e| e.key == b.id)
                .map(|e| e.title.clone()),
            _ => self.description(b),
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
    let was = working(s).is_some();
    track_run(s);
    let shows = working(s).is_some();
    if !s.chief_visible() {
        return false;
    }
    let Some(doc) = s.store.canvas.as_ref() else {
        return false;
    };
    let reduced = s.motion.reduced();
    let live = LiveData {
        store: &s.store,
        today: s.chief.snapshot.as_ref().map(|s| &s.today),
        sidebar: &s.sidebar,
        costs: Default::default(),
        artifacts: &s.hub.artifacts,
    };
    let working = working(s).is_some();
    let canvas = &mut s.chief.canvas;
    let rebuild = canvas.poll(doc, now, &live, reduced, working, tx) || was != shows;
    meter(s, now);
    rebuild
}

/// With `FTLL_CANVAS_METER` set, once a second: how many polls asked the canvas for a frame of
/// its own. A canvas with nothing moving asks for none (docs/GENERATIVE-CANVAS.md §7.2).
fn meter(s: &mut State, now: f64) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("FTLL_CANVAS_METER").is_some()) {
        return;
    }
    let meter = s.chief.canvas.meter();
    let (at, last) = *s.chief.canvas_meter.get_or_insert((now, meter));
    if now - at >= 1.0 {
        eprintln!(
            "canvas meter: {:.1} s, {} polls, {} asked for a frame",
            now,
            meter.polls - last.polls,
            meter.wakes - last.wakes
        );
        s.chief.canvas_meter = Some((now, meter));
    }
}

/// What Iris is doing while its thread runs and nothing of this reply is on the canvas yet.
fn working(s: &State) -> Option<String> {
    let thread = s.chief_thread()?;
    let thread = s.store.shell.thread(thread)?;
    if thread.status != ThreadStatus::Running {
        return None;
    }
    let doc = s.store.canvas.as_ref()?;
    (s.chief.canvas_run == Some(doc.revision))
        .then(|| thread.activity.clone().unwrap_or_else(|| "Thinking".into()))
}

/// Notes the canvas revision when Iris's thread starts a run, so the working layer shows only
/// until that run draws.
pub(crate) fn track_run(s: &mut State) {
    let running = s
        .chief_thread()
        .and_then(|t| s.store.shell.thread(t))
        .is_some_and(|t| t.status == ThreadStatus::Running);
    let revision = s.store.canvas.as_ref().map(|d| d.revision);
    match (running, s.chief.canvas_run) {
        (true, None) => s.chief.canvas_run = revision,
        (false, Some(_)) => s.chief.canvas_run = None,
        _ => {}
    }
}

/// The screen: the canvas filling Construct mode, with the chief's conversation as its chat.
pub(crate) fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    // Construct mode is full screen (`super::shell`): the canvas is the window.
    let size = [window.0.max(320.0), window.1.max(320.0)];
    let empty = wire::Document::default();
    let doc = s.store.canvas.as_ref().unwrap_or(&empty);
    let (chat, _) = ftll_canvas::view::chat_place(doc.chat, s.chief.canvas.hold(), size);
    // The thread view sizes itself from the window: give it one as wide as the chat.
    let chat_window = (chat[2], chat[3]);
    let entries = s
        .store
        .queue
        .as_ref()
        .map(|q| q.entries.as_slice())
        .unwrap_or(&[]);
    // The focused decision's confirms go under the composer, by the words (Paper's study 01).
    let confirms = s.chief.canvas.confirms(doc, th, entries, State::canvas_effect);
    s.chief.canvas.view(
        doc,
        Frame {
            theme: th,
            size,
            live: &LiveData {
                store: &s.store,
                today: s.chief.snapshot.as_ref().map(|s| &s.today),
                sidebar: &s.sidebar,
                costs: Default::default(),
                artifacts: &s.hub.artifacts,
            },
            queue: entries,
            chat: crate::thread::view_with(s, th, chat_window, confirms),
            on_effect: State::canvas_effect,
            on_hold: State::canvas_hold,
            on_local: State::canvas_local,
            working: working(s),
            confirms_by_chat: true,
            top_clear: super::shell::TOP_CLEAR,
        },
    )
}
