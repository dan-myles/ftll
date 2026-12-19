//! The composer: the message field and everything around it.
//!
//! - [`input`]: the field, its keys (Return or Cmd/Ctrl+Return, history, stash), sending.
//! - [`popovers`]: `/` commands and `@` mentions as you type.
//! - [`pickers`]: model and effort (variant), and the context window.
//! - [`queue`]: messages waiting for the run, with send now, edit, reorder and remove.
//! - [`attachments`]: pasted, dropped and picked files and images.
//! - [`prefs`]: the settings kept on this machine.

use crate::i18n::Translate;
mod attachments;
// Context chips (U6)
pub mod context;
// Usage limits (U6)
mod input;
pub mod keys;
pub mod limits;
mod logins;
mod mentions;
mod pickers;
mod popovers;
pub mod prefs;
mod queue;
mod references;
pub mod scenes;
mod send_options;
mod suggestion;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_client::{Budget, DeviceEvent, ThreadView};
use ftll_protocol::{
    Command, DeliveryState, ModelInfo, ProjectId, QueuedId, Reply, RequestId, SlashCommand, Thread, ThreadId,
    TurnItem, TurnItemBody, TurnItemId,
};
use rune::{El, TextEdit, col, row};

pub use attachments::Pending;
pub use pickers::Picker;
pub(crate) use pickers::usage_label;
pub use popovers::Popover;
pub use prefs::Prefs;

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, glass, space, text};

/// A model list from the daemon, for one project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    pub models: Vec<ModelInfo>,
    pub default: Option<String>,
}

/// A request whose reply the composer is waiting on.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Models(ProjectId),
    Commands(ProjectId),
    Files,
    ClearQueue(ThreadId, Vec<QueuedId>),
    Pulls(ProjectId, ftll_protocol::pulls::Filter),
    /// A `thread.create` whose new thread gets the default variant.
    NewThread,
    /// A message sent from the field, kept so a refusal can put it back.
    Send(Box<Sent>),
    // N2: a multi-model launch, whose reply can open its results.
    Compare(ftll_protocol::swarm::BatchId, ThreadId, u64, String),
    /// The bytes of a sent message's image, for its thumbnail (U6).
    Attachment(TurnItemId, u32),
    /// The project's allowance (U6).
    Limits(ProjectId),
}

/// What the field held when it was sent.
#[derive(Debug, Clone, PartialEq)]
struct Sent {
    after: Option<(u64, send_options::After)>,
    thread: ThreadId,
    text: String,
    attachments: Vec<Pending>,
    mentions: Vec<String>,
    // Context chips (U6)
    contexts: Vec<context::Context>,
}

/// Which draft a file read belongs to. A read that comes back after the user switched threads or
/// sent the draft is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadFor {
    thread: Option<ThreadId>,
    generation: u64,
}

/// A prompt recalled with ArrowUp: which one, counting back from the newest, and its text, so an
/// edit ends the recall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recall {
    pub back: usize,
    pub text: String,
}

#[derive(Default)]
pub struct Composer {
    pub draft: TextEdit,
    pub attachments: Vec<Pending>,
    // Context chips (U6)
    /// Text brought along for the next message, as chips.
    pub contexts: Vec<context::Context>,
    // Usage limits (U6)
    /// Each project's allowance, as last asked.
    pub limits: HashMap<ProjectId, limits::Known>,
    /// Paths picked from the `@` popover. Each still written in the draft when it's sent goes with
    /// it as a file.
    pub mentions: Vec<String>,
    thread_miss: Option<mentions::ThreadMiss>,
    pub popover: Popover,
    suggestion: suggestion::Suggestion,
    pub picker: Option<Picker>,
    logins: logins::Logins,
    compare: Option<Vec<String>>,
    /// A background send can have two replies, one for the send and one for the new thread.
    opening_after_send: Option<(RequestId, u64)>,
    pub recall: Option<Recall>,
    /// A queued message being edited in the field; sending saves it back to the queue.
    pub editing: Option<QueuedId>,
    /// Only these messages can be removed by the pending Clear confirmation.
    clear_queue: Vec<QueuedId>,
    /// The card's width as last laid out. A Cell so the build where the side panel docks can
    /// hand it the width it is about to get (Motion, A1): the toolbar then folds or unfolds in
    /// the same frame as the conversation reflows, not a frame after.
    pub width: std::cell::Cell<f32>,
    /// Last measured draft height, including padding, up to the scrolling limit.
    draft_height: Option<rune::Live<f32>>,
    pub prefs: Prefs,
    pub models: HashMap<ProjectId, Models>,
    pub commands: HashMap<ProjectId, Vec<SlashCommand>>,
    asked: HashMap<RequestId, Asked>,
    /// Files being read from this machine, by read id.
    reading: HashMap<u64, ReadFor>,
    /// The room the reads on their way share; see [`Budget`]. Fresh whenever none are.
    budget: Option<Budget>,
    /// Counts drafts: a new thread or a sent message starts the next one.
    pub(crate) generation: u64,
    next_id: u64,
}

impl Composer {
    pub(crate) fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Replaces the draft, caret at its end, keeping the field's focus.
    pub fn set_draft(&mut self, text: impl Into<String>) {
        let focused = self.draft.focused;
        self.suggestion = Default::default();
        self.draft = TextEdit::new(text);
        self.draft.focused = focused;
    }

    /// Whether files are still being read for this draft.
    pub fn reading(&self) -> bool {
        !self.reading.is_empty()
    }

    /// Ends the current draft: reads still on their way for it are dropped when they arrive.
    fn next_draft(&mut self) {
        self.thread_miss = None;
        self.suggestion = Default::default();
        self.generation += 1;
        self.reading.clear();
        self.budget = None;
    }

    /// A new, empty draft, as when switching threads.
    pub fn reset(&mut self) {
        self.next_draft();
        self.draft = TextEdit::default();
        self.attachments.clear();
        self.mentions.clear();
        self.contexts.clear();
        self.popover = Popover::Closed;
        self.picker = None;
        self.logins = Default::default();
        self.compare = None;
        self.recall = None;
        self.editing = None;
        self.clear_queue.clear();
    }
}

impl State {
    /// Opening another thread or replacing the composer would discard this work.
    pub(crate) fn has_unsent_draft(&self) -> bool {
        !self.composer.draft.text.is_empty()
            || !self.composer.attachments.is_empty()
            || self.composer.reading()
            || !self.composer.contexts.is_empty()
            || !self.composer.mentions.is_empty()
            || self.composer.editing.is_some()
            || self
                .selected
                .as_ref()
                .is_some_and(|id| !self.scripts.review.of(id).is_empty())
    }

    pub(crate) fn current_thread(&self) -> Option<&Thread> {
        let id = self.selected.as_ref()?;
        match self.store.threads.get(id) {
            Some(view) => Some(&view.thread),
            None => self.store.shell.thread(id),
        }
    }

    pub(crate) fn current_project(&self) -> Option<ProjectId> {
        self.current_thread().map(|t| t.project.clone())
    }

    /// The thread's model, or the project's default when it names none.
    pub(crate) fn current_model(&self) -> Option<&ModelInfo> {
        let thread = self.current_thread()?;
        let models = self.composer.models.get(&thread.project)?;
        let id = thread.model.as_ref().or(models.default.as_ref())?;
        models.models.iter().find(|m| &m.id == id)
    }

    // Images in messages (U6)
    /// Asks the machine for the sent images rows drew without their bytes. Results for another
    /// thread still land by their message's id, which is unique.
    pub(crate) fn ask_sent_images(&mut self) -> bool {
        let wanted = self.transcript.images.take_wanted();
        let Some(thread) = self.selected.clone() else {
            return false;
        };
        for (item, position) in wanted.iter().cloned() {
            self.composer_ask(
                Command::AttachmentRead {
                    thread: thread.clone(),
                    item: item.clone(),
                    position,
                },
                Asked::Attachment(item, position),
            );
        }
        !wanted.is_empty()
    }

    fn composer_ask(&mut self, command: Command, asked: Asked) {
        let outbox = self.outbox.clone();
        if let Some(outbox) = outbox {
            let id = outbox.send(command);
            self.composer.asked.insert(id, asked);
        }
    }

    pub(crate) fn load_project_models(&mut self, project: &ProjectId) {
        // An empty list is asked again: OpenCode may still have been loading.
        if !self
            .composer
            .models
            .get(project)
            .is_some_and(|m| !m.models.is_empty())
            && !self
                .composer
                .asked
                .values()
                .any(|a| matches!(a, Asked::Models(id) if id == project))
        {
            self.composer_ask(
                Command::ModelList {
                    project: project.clone(),
                },
                Asked::Models(project.clone()),
            );
        }
    }

    /// Fetches the project's models and slash commands once, so the toolbar can show them.
    pub(crate) fn load_catalog(&mut self) {
        let Some(project) = self.current_project() else {
            return;
        };
        // Usage limits (U6)
        self.load_limits(project.clone());
        let asking = |asked: &HashMap<RequestId, Asked>, what: &Asked| asked.values().any(|a| a == what);
        self.load_project_models(&project);
        if !self.composer.commands.contains_key(&project)
            && !asking(&self.composer.asked, &Asked::Commands(project.clone()))
        {
            self.composer_ask(
                Command::SlashCommandList {
                    project: project.clone(),
                },
                Asked::Commands(project),
            );
        }
    }

    /// A thread asked for with request `id` takes the default effort once it exists.
    pub(crate) fn new_thread_asked(&mut self, id: RequestId) {
        let prefs = &self.composer.prefs;
        if prefs.default_variant.is_some() {
            self.composer.asked.insert(id, Asked::NewThread);
        }
    }

    /// A failed attachment read belongs in its tile, without a second page-wide banner.
    pub(crate) fn image_read_failed(&mut self, request: &RequestId, code: ftll_protocol::ErrorCode) -> bool {
        let Some(Asked::Attachment(item, position)) = self.composer.asked.get(request) else {
            return false;
        };
        self.transcript.images.sent_arrived(item, *position, Err(code));
        self.composer.asked.remove(request);
        true
    }

    /// Takes the replies the composer asked for.
    pub(crate) fn composer_reply(&mut self, request: &RequestId, reply: Option<&Reply>) {
        let Some(asked) = self.composer.asked.remove(request) else {
            // An offline offer keeps its request until it is answered or cancelled.
            self.review_reply(request, reply);
            return;
        };
        match (asked, reply) {
            (Asked::Models(project), Some(Reply::Models { models, default })) => {
                let current = self.current_project().as_ref() == Some(&project);
                self.composer.models.insert(
                    project,
                    Models {
                        models: models.clone(),
                        default: default.clone(),
                    },
                );
                // The first catalog can arrive after the user types @. Keep any
                // displayed choice in place when adding the newly available models.
                if current {
                    self.refresh_model_mentions();
                }
            }
            (Asked::Commands(project), Some(Reply::SlashCommands { commands })) => {
                self.composer.commands.insert(project, commands.clone());
            }
            (Asked::Pulls(project, filter), reply) => {
                self.pull_references_arrived(request, project, filter, reply)
            }
            (Asked::ClearQueue(thread, rest), Some(Reply::Accepted)) => self.clear_queued(thread, rest),
            (Asked::Files, Some(Reply::Files { files })) => {
                self.composer.popover.found(request, files.clone())
            }
            (
                Asked::Send(sent),
                Some(Reply::MessageSent { .. } | Reply::MessageQueued { .. } | Reply::Queued { .. }),
            ) => {
                if let Some((generation, after)) = sent.after
                    && self.selected.as_ref() == Some(&sent.thread)
                    && self.composer.generation == generation
                    && self.untouched_after_send()
                {
                    match after {
                        send_options::After::New(project) => {
                            let previous = self.opening();
                            self.new_thread(project);
                            if let Some(id) = self.opening().filter(|id| Some(id) != previous.as_ref()) {
                                self.composer.opening_after_send = Some((id, generation));
                            }
                        }
                        send_options::After::Next(thread) => self.open_thread(thread),
                    }
                }
            }
            (Asked::Compare(batch, thread, generation, text), Some(Reply::Accepted)) => {
                if self.selected.as_ref() == Some(&thread)
                    && self.composer.generation == generation
                    && self.composer.draft.text == text
                    && self.plain_draft()
                {
                    self.composer.reset();
                    self.hub.batches.pending = Some(batch);
                    self.batches_sync();
                }
            }
            // The banner shows the failure. Don't leave a pending search or
            // an older set of selectable results over this draft.
            (Asked::Files, None) if self.composer.popover.expects_results(request) => {
                if let Popover::Files { local, asked, .. } = &mut self.composer.popover {
                    *asked = None;
                    if local.is_empty() {
                        self.composer.popover = Popover::Closed;
                    }
                }
            }
            (Asked::Send(sent), None) => {
                // The daemon refused it: put it back unless the user has moved on.
                let here = self.selected.as_ref() == Some(&sent.thread);
                if here
                    && self.composer.draft.text.is_empty()
                    && self.composer.attachments.is_empty()
                    && self.composer.contexts.is_empty()
                {
                    let Sent {
                        text,
                        attachments,
                        mentions,
                        contexts,
                        ..
                    } = *sent;
                    self.composer.set_draft(text);
                    self.composer.attachments = attachments;
                    self.composer.mentions = mentions;
                    self.composer.contexts = contexts;
                }
            }
            (Asked::Attachment(item, position), reply) => {
                // Images in messages (U6): only an image's bytes make a thumbnail.
                let bytes = match reply {
                    Some(Reply::Attachment { attachment }) if attachment.mime.starts_with("image/") => {
                        Ok(std::sync::Arc::<[u8]>::from(attachment.data.as_ref()))
                    }
                    _ => Err(ftll_protocol::ErrorCode::Unsupported),
                };
                self.transcript.images.sent_arrived(&item, position, bytes);
            }
            // Usage limits (U6): no answer counts as none, so it isn't asked again at once.
            (Asked::Limits(project), reply) => {
                let limits = match reply {
                    Some(Reply::UsageLimits { limits }) => limits.clone(),
                    _ => None,
                };
                self.limits_arrived(project, limits);
            }
            (Asked::NewThread, Some(Reply::Thread { thread })) => {
                let prefs = &self.composer.prefs;
                let command = Command::ThreadConfigure {
                    thread: thread.id.clone(),
                    model: thread.model.clone(),
                    variant: prefs.default_variant.clone(),
                };
                if let Some(outbox) = &self.outbox {
                    outbox.send(command);
                }
            }
            _ => {}
        }
    }

    /// What this machine's device worker reports: preferences, and files read for attaching.
    pub fn on_device(&mut self, event: DeviceEvent) {
        // Self-update (U6): the app's own bundle.
        let Some(event) = self.app_update_device(event) else {
            return;
        };
        // Agent questions (U6): a file read for a question's answer.
        let Some(event) = self.answer_file_read(event) else {
            return;
        };
        match event {
            DeviceEvent::SessionFile { request, result } => self.session_file_read(&request, result),
            DeviceEvent::PrefsLoaded(json) => self.composer.prefs = Prefs::parse(json.as_deref()),
            // Organize (N1): what installing the ftll command did.
            DeviceEvent::Cli(outcome) => self.cli_installed(outcome),
            // Self-update (U6): taken above.
            DeviceEvent::BundledBuild(_) | DeviceEvent::AppInstalled(_) | DeviceEvent::AppPrepared { .. } => {
            }
            DeviceEvent::Read {
                request,
                path,
                result,
            } => {
                let Some(owner) = self.composer.reading.remove(&request) else {
                    return;
                };
                let current = ReadFor {
                    thread: self.selected.clone(),
                    generation: self.composer.generation,
                };
                if owner != current {
                    return;
                }
                match result {
                    // Its bytes were claimed from the draft's budget as they were read, and it was
                    // counted when asked for.
                    Ok(file) => {
                        let id = self.composer.next_id();
                        match file {
                            ftll_client::LocalFile::File { name, mime, data }
                                if mime.starts_with("image/") =>
                            {
                                self.attach_image(id, name, mime, &data);
                            }
                            other => self.composer.attachments.push(Pending::from_local(id, other)),
                        }
                    }
                    Err(error) => {
                        self.notice = Some(localized!(
                            self,
                            "Couldn't attach {}: {error}",
                            "No se pudo adjuntar {}: {error}",
                            path.display()
                        ))
                    }
                }
            }
        }
    }

    pub(crate) fn save_prefs(&self) {
        if let Some(device) = &self.device {
            device.save_prefs(self.composer.prefs.to_json());
        }
    }

    /// Sends an undelivered message again, with the id it was first sent with.
    pub fn retry_delivery(&mut self, item: ftll_protocol::TurnItemId) {
        if let Some(thread) = self.selected.clone() {
            self.send(Command::DeliveryRetry { thread, item });
        }
    }

    /// Gives up on an undelivered message; it stays in the transcript.
    pub fn discard_delivery(&mut self, item: ftll_protocol::TurnItemId) {
        if let Some(thread) = self.selected.clone() {
            self.send(Command::DeliveryDiscard { thread, item });
        }
    }

    /// Sends `command` for the field's draft, remembering the draft so a refusal can restore it.
    /// When `when_back`, to the commander to wait for the thread's offline machine (answered
    /// `Queued`, which the offline banner reports).
    pub(crate) fn send_draft_to(&mut self, command: Command, when_back: bool) -> bool {
        self.send_draft_then(command, when_back, None)
    }

    fn send_draft_then(
        &mut self,
        command: Command,
        when_back: bool,
        after: Option<send_options::After>,
    ) -> bool {
        let Some(thread) = self.selected.clone() else {
            return false;
        };
        let sent = Sent {
            after: after.map(|action| (self.composer.generation + 1, action)),
            thread,
            text: self.composer.draft.text.clone(),
            attachments: self.composer.attachments.clone(),
            mentions: self.composer.mentions.clone(),
            contexts: self.composer.contexts.clone(),
        };
        let id = if when_back {
            // Fleet UI
            let Some(outbox) = self.outbox.clone() else {
                self.notice = Some(self.tr("Not connected to this machine yet.").into());
                return false;
            };
            let id = ftll_client::new_request_id();
            outbox.resend(
                id.clone(),
                command,
                ftll_protocol::Delivery::WhenOnline {
                    ttl: crate::offline::WAIT,
                },
            );
            self.offline.queued = Some(id.clone());
            id
        } else {
            let Some(id) = self.send(command) else {
                return false;
            };
            id
        };
        if self.chief_selected() {
            self.show_chief_chat();
        }
        self.composer.asked.insert(id, Asked::Send(Box::new(sent)));
        self.composer.next_draft();
        true
    }

    pub(crate) fn search_files(&mut self, query: String) {
        let Some(project) = self.current_project() else {
            return;
        };
        let Some(outbox) = self.outbox.clone() else { return };
        let id = outbox.send(Command::FileSearch {
            project,
            query,
            limit: popovers::FILE_RESULTS,
        });
        self.composer.asked.insert(id.clone(), Asked::Files);
        self.composer.popover.asked(id);
    }
}

/// The composer card: the queue, attachments, the field and its toolbar, with popovers above it.
pub fn view(s: &State, th: &Theme, frost: bool, measure: f32) -> El {
    // The generative canvas (G1): on the canvas, the composer is a slim pill.
    if s.chief_visible() {
        return construct(s, th);
    }
    let base = col().key("composer").w_full().max_w(measure).on_layout(
        |s: &mut State, [_, _, width, _]: [f32; 4]| {
            if (s.composer.width.get() - width).abs() >= 1.0 {
                s.composer.width.set(width);
            }
        },
    );
    let queue = queue::view(s, th);
    let limits = limits::meter(s, th);
    let attachments = attachments::strip(s, th);
    // Only the message field uses the scroll tint. Labels above it need
    // their original solid surface and may wrap onto more than one row.
    let frost = frost && queue.is_none() && limits.is_none() && attachments.is_none();
    let card = if frost {
        glass::floating_composer(th, base)
    } else {
        theme::parts::console(th, base)
    }
    .child(input::field(s, th, frost))
    .children(
        (s.disconnected_commander().is_some()
            && !s.composer.draft.text.is_empty()
            && s.composer.editing.is_none())
        .then(|| {
            text::para(th, input::send_help(s), text::UI)
                .key("offline-send-hint")
                .color(th.ink2)
                .px(space::X4)
                .pb(space::X2)
        }),
    )
    .child(pickers::toolbar(s, th));
    let card = attachments::drop_target(card);
    col()
        .key("composer-area")
        .w_full()
        .max_w(measure)
        .children(queue.map(|panel| theme::motion::above_controls(th, panel)))
        .children(limits.map(|line| theme::motion::above_controls(th, line)))
        .children(input::suggestion(s, th))
        .children(attachments)
        .child(card)
        .children(popovers::view(s, th))
        .children(pickers::view(s, th))
}

// The generative canvas (G1)
/// Construct's composer on the canvas, after Paper's Construct studies: a slim pill under the
/// conversation with dictation, the field and "Aa", which shows the model and mode pickers below.
fn construct(s: &State, th: &Theme) -> El {
    const HEIGHT: f32 = 46.;
    let p = ftll_design::theme::brand::palette(th);
    let mic = theme::parts::icon_button_at(th, &theme::icon::MIC, th.tr("Dictate"), 26.)
        .key("construct-dictate")
        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| s.dictate(tx));
    let tools = s.chief_composer_tools();
    let aa = theme::motion::press(theme::motion::hover(
        rune::el()
            .key("construct-tools")
            .role("button")
            .label(th.tr("Composer options"))
            .help(th.tr("Model and mode"))
            .focusable(true)
            .hit()
            .expanded(tools)
            .h(26.)
            .px(space::X1)
            .radius(theme::radius::CONTROL)
            .center()
            .child(
                text::line(th, "Aa", ftll_design::theme::brand::geist(15., 510., 22.)).color(if tools {
                    th.ink
                } else {
                    th.ink3
                }),
            ),
        th.hover,
    ))
    .on_press(State::toggle_chief_composer_tools);
    let pill = ftll_design::theme::elevation::lift(
        th,
        row()
            .key("composer")
            .w_full()
            .min_h(HEIGHT)
            .pl(11.)
            .pr(space::X3)
            .py(space::X3 - 1.)
            .gap(space::X2)
            .center_y()
            .radius(HEIGHT / 2.)
            .fill(p.card.alpha(if th.dark { 0.87 } else { 0.92 }))
            .border(1., th.line_strong)
            .child(mic)
            .child(input::field_at(s, th, false, true).grow(1.).shrink().w(0.))
            .child(aa),
        ftll_design::theme::elevation::Lift::Three,
    );
    let pill = attachments::drop_target(pill);
    col()
        .key("composer-area")
        .w_full()
        .max_w(380.)
        .gap(space::X2)
        .children(queue::view(s, th).map(|panel| theme::motion::above_controls(th, panel)))
        .children(limits::meter(s, th).map(|line| theme::motion::above_controls(th, line)))
        .children(input::suggestion(s, th))
        .children(attachments::strip(s, th))
        .child(pill)
        .children(tools.then(|| pickers::toolbar(s, th)))
        .children(popovers::view(s, th))
        .children(pickers::view(s, th))
}

/// Opens or refreshes what the composer needs for the selected thread.
pub fn opened(s: &mut State) {
    s.load_catalog();
}

/// A quiet text button, keyed `key`: the composer's small actions and chips.
pub(crate) fn chip(th: &Theme, key: &str, label: &str) -> El {
    theme::button(th, key, label, Tone::Quiet)
}

/// The attachment preview, delivery state and edit actions share the message row's memo.
pub fn footer_revision(item: &TurnItem, s: &State, view: &ThreadView) -> u64 {
    use std::hash::{Hash, Hasher};
    let TurnItemBody::UserMessage { attachments, .. } = &item.body else {
        return 0;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // Images in messages (U6)
    crate::thread::images::sent_revision(s, &item.id, attachments).hash(&mut hasher);
    if let Some(undelivered) = view.undelivered.iter().find(|u| u.item == item.id) {
        format!("{:?}", undelivered.state).hash(&mut hasher);
        undelivered.error.hash(&mut hasher);
    }
    view.session_from
        .is_some_and(|from| item.ordinal < from)
        .hash(&mut hasher);
    hasher.finish()
}

/// A retry or allowance belongs to the message that caused it. Both use
/// the same two-line status and keep their actions reachable at narrow widths.
pub(crate) fn status_strip(
    th: &Theme,
    key: String,
    title: &str,
    detail: &str,
    armed: bool,
    actions: El,
) -> El {
    row()
        .w_full()
        .border_sides([1., 0., 1., 0.], th.line)
        .py(18.)
        .gap(14.)
        .center_y()
        .flex_wrap()
        .child(theme::parts::lamp(
            th,
            if armed {
                theme::parts::Lamp::Live
            } else {
                theme::parts::Lamp::Signal
            },
            7.,
        ))
        .child(
            col()
                .grow(1.)
                .min_w(160.)
                .shrink()
                .gap(3.)
                .child(theme::motion::words(
                    th,
                    col()
                        .key(format!("status-title-{}", rune::memo::digest(&title).0))
                        .child(text::clipped(th, title, text::TURN_TITLE).key(key).color(th.ink)),
                ))
                .child(theme::motion::words(
                    th,
                    text::para(th, detail, text::ACTIVITY)
                        .key(format!("status-detail-{}", rune::memo::digest(&detail).0))
                        .wrap_anywhere()
                        .color(th.ink3),
                )),
        )
        .child(actions)
}

pub fn sent_footer(item: &TurnItem, view: &ThreadView, th: &Theme) -> El {
    let id = item.id.clone();
    let footer = row().gap(space::X1).pt(space::X1).center_y();
    match view.undelivered.iter().find(|u| u.item == item.id) {
        Some(undelivered) => {
            let (line, actions) = delivery_line(th.language, undelivered.state, &undelivered.error);
            let key = format!("undelivered-{id}");
            if !actions {
                return theme::motion::words(
                    th,
                    footer
                        .key(format!("delivery-note-{id}"))
                        .child(text::para(th, line, text::TURN_DETAIL).key(key).color(th.ink3)),
                );
            }
            let title = if undelivered.state == DeliveryState::Unconfirmed {
                localized!(th, "Delivery unconfirmed", "Entrega sin confirmar")
            } else {
                localized!(th, "Not delivered", "No se entregó")
            };
            let (retry, discard) = (id.clone(), id.clone());
            let controls = row()
                .gap(10.)
                .child(
                    theme::button(th, &format!("discard-{id}"), th.tr("Discard"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.discard_delivery(discard.clone())),
                )
                .child(
                    theme::button(th, &format!("retry-{id}"), th.tr("Retry"), Tone::Primary)
                        .on_press(move |s: &mut State| s.retry_delivery(retry.clone())),
                );
            let detail = if undelivered.state == DeliveryState::Unconfirmed
                && undelivered.error.contains("connection reset")
            {
                localized!(
                    th,
                    "The connection dropped before the agent replied.",
                    "Se perdió la conexión antes de que el agente respondiera."
                )
            } else {
                undelivered.error.clone()
            };
            theme::motion::screen(
                status_strip(th, key, &title, &detail, false, controls)
                    .key(format!("delivery-actions-{id}"))
                    .help(undelivered.error.clone())
                    .label(line),
            )
        }
        None if view.session_from.is_some_and(|from| item.ordinal < from) => footer,
        None => {
            // Rewind with files (U6): files back to before its turn too, when it started one.
            let with_files = item.run.is_some().then(|| {
                let id = id.clone();
                chip(
                    th,
                    &format!("edit-with-files-{}", item.id),
                    th.tr("Edit with files"),
                )
                .help(
                    th.tr("Put the files back as they were before this message, then edit it")
                        .to_owned(),
                )
                .group_opacity(0.0, 1.0)
                .on_press(move |s: &mut State| s.edit_from_with_files(id.clone()))
            });
            footer
                .child(
                    // Quiet until the message is under the pointer: the transcript reads as the
                    // conversation, its actions there when reached for.
                    chip(th, &format!("edit-from-{}", item.id), th.tr("Edit from here"))
                        .group_opacity(0.0, 1.0)
                        .on_press(move |s: &mut State| s.edit_from(id.clone())),
                )
                .children(with_files)
        }
    }
}

/// What a sent message the agent may not have says under it, and whether Retry and Discard go
/// with it: "not delivered" only when the backend said no, "unconfirmed" when the send broke off.
pub(crate) fn delivery_line(
    language: crate::theme::Language,
    state: DeliveryState,
    error: &str,
) -> (String, bool) {
    match state {
        DeliveryState::Refused => (
            localized!(language, "Not delivered: {error}", "No se entregó: {error}"),
            true,
        ),
        DeliveryState::Unconfirmed => (
            localized!(
                language,
                "Delivery unconfirmed: {error}",
                "Entrega sin confirmar: {error}"
            ),
            true,
        ),
        DeliveryState::Discarded {
            maybe_received: false,
        } => (language.tr("Not sent").to_owned(), false),
        DeliveryState::Discarded { maybe_received: true } => (
            language
                .tr("Discarded. It may still have reached the agent.")
                .to_owned(),
            false,
        ),
    }
}
