//! The composer: the message field and everything around it.
//!
//! - [`input`]: the field, its keys (Return or Cmd/Ctrl+Return, history, stash), sending.
//! - [`popovers`]: `/` commands and `@` file mentions as you type.
//! - [`pickers`]: model, effort (variant) and mode, and the context window.
//! - [`queue`]: messages waiting for the run, with send now, edit, reorder and remove.
//! - [`attachments`]: pasted, dropped and picked files and images.
//! - [`previews`]: a sent message's images, read back from the satellite when opened.
//! - [`prefs`]: the settings kept on this machine.

mod attachments;
mod input;
pub mod keys;
mod pickers;
mod popovers;
pub mod prefs;
mod previews;
mod queue;
pub mod scenes;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_client::{Budget, DeviceEvent, ThreadView};
use ftll_protocol::{
    AttachmentKind, Command, DeliveryState, InteractionMode, ModelInfo, ProjectId, QueuedId, Reply,
    RequestId, SlashCommand, Thread, ThreadId, TurnItem, TurnItemBody, TurnItemId,
};
use rune::{El, TextEdit, col, row};

pub use attachments::Pending;
pub use pickers::Picker;
pub use popovers::Popover;
pub use prefs::Prefs;
pub use previews::{Preview, Previews};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, glass, motion, radius, size, space, text};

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
    /// A `thread.create` whose new thread gets the default variant and mode.
    NewThread,
    /// A message sent from the field, kept so a refusal can put it back.
    Send(Box<Sent>),
    /// The bytes of a sent message's attachment, for its preview.
    Attachment(TurnItemId, u32),
}

/// What the field held when it was sent.
#[derive(Debug, Clone, PartialEq)]
struct Sent {
    thread: ThreadId,
    text: String,
    attachments: Vec<Pending>,
    mentions: Vec<String>,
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
    /// Paths picked from the `@` popover. Each still written in the draft when it's sent goes with
    /// it as a file.
    pub mentions: Vec<String>,
    pub popover: Popover,
    pub picker: Option<Picker>,
    pub recall: Option<Recall>,
    /// A queued message being edited in the field; sending saves it back to the queue.
    pub editing: Option<QueuedId>,
    /// The card's width at the last layout (0 before the first): a narrow one (a swarm's chat
    /// beside a docked panel) lays its toolbar out on two rows.
    pub width: f32,
    pub prefs: Prefs,
    pub models: HashMap<ProjectId, Models>,
    pub commands: HashMap<ProjectId, Vec<SlashCommand>>,
    asked: HashMap<RequestId, Asked>,
    /// Files being read from this machine, by read id.
    reading: HashMap<u64, ReadFor>,
    /// The room the reads on their way share; see [`Budget`]. Fresh whenever none are.
    budget: Option<Budget>,
    pub previews: Previews,
    /// Counts drafts: a new thread or a sent message starts the next one.
    generation: u64,
    next_id: u64,
}

impl Composer {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Replaces the draft, caret at its end, keeping the field's focus.
    pub fn set_draft(&mut self, text: impl Into<String>) {
        let focused = self.draft.focused;
        self.draft = TextEdit::new(text);
        self.draft.focused = focused;
    }

    /// Whether files are still being read for this draft.
    pub fn reading(&self) -> bool {
        !self.reading.is_empty()
    }

    /// Ends the current draft: reads still on their way for it are dropped when they arrive.
    fn next_draft(&mut self) {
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
        self.popover = Popover::Closed;
        self.picker = None;
        self.recall = None;
        self.editing = None;
    }
}

impl State {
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

    fn composer_ask(&mut self, command: Command, asked: Asked) {
        let outbox = self.outbox.clone();
        if let Some(outbox) = outbox {
            let id = outbox.send(command);
            self.composer.asked.insert(id, asked);
        }
    }

    /// Fetches the project's models and slash commands once, so the toolbar can show them.
    pub(crate) fn load_catalog(&mut self) {
        let Some(project) = self.current_project() else {
            return;
        };
        let asking = |asked: &HashMap<RequestId, Asked>, what: &Asked| asked.values().any(|a| a == what);
        // An empty list is asked again: OpenCode may still have been loading.
        if !self
            .composer
            .models
            .get(&project)
            .is_some_and(|m| !m.models.is_empty())
            && !asking(&self.composer.asked, &Asked::Models(project.clone()))
        {
            self.composer_ask(
                Command::ModelList {
                    project: project.clone(),
                },
                Asked::Models(project.clone()),
            );
        }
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

    /// A thread asked for with request `id` takes the default effort and mode once it exists.
    pub(crate) fn new_thread_asked(&mut self, id: RequestId) {
        let prefs = &self.composer.prefs;
        if prefs.default_variant.is_some() || prefs.default_mode != InteractionMode::Default {
            self.composer.asked.insert(id, Asked::NewThread);
        }
    }

    /// Takes the replies the composer asked for.
    pub(crate) fn composer_reply(&mut self, request: &RequestId, reply: Option<&Reply>) {
        let Some(asked) = self.composer.asked.remove(request) else {
            return;
        };
        match (asked, reply) {
            (Asked::Models(project), Some(Reply::Models { models, default })) => {
                self.composer.models.insert(
                    project,
                    Models {
                        models: models.clone(),
                        default: default.clone(),
                    },
                );
            }
            (Asked::Commands(project), Some(Reply::SlashCommands { commands })) => {
                self.composer.commands.insert(project, commands.clone());
            }
            (Asked::Files, Some(Reply::Files { files })) => {
                self.composer.popover.found(request, files.clone())
            }
            (Asked::Send(sent), None) => {
                // The daemon refused it: put it back unless the user has moved on.
                let here = self.selected.as_ref() == Some(&sent.thread);
                if here && self.composer.draft.text.is_empty() && self.composer.attachments.is_empty() {
                    let Sent {
                        text,
                        attachments,
                        mentions,
                        ..
                    } = *sent;
                    self.composer.set_draft(text);
                    self.composer.attachments = attachments;
                    self.composer.mentions = mentions;
                }
            }
            (Asked::Attachment(item, position), reply) => {
                let bytes = match reply {
                    Some(Reply::Attachment { attachment }) => Some(attachment),
                    _ => None,
                };
                self.preview_arrived(&item, position, bytes);
            }
            (Asked::NewThread, Some(Reply::Thread { thread })) => {
                let prefs = &self.composer.prefs;
                let command = Command::ThreadConfigure {
                    thread: thread.id.clone(),
                    model: thread.model.clone(),
                    variant: prefs.default_variant.clone(),
                    mode: prefs.default_mode,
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
        match event {
            DeviceEvent::PrefsLoaded(json) => self.composer.prefs = Prefs::parse(json.as_deref()),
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
                        self.composer.attachments.push(Pending::from_local(id, file));
                    }
                    Err(error) => self.notice = Some(format!("Couldn't attach {}: {error}", path.display())),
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
        let Some(thread) = self.selected.clone() else {
            return false;
        };
        let sent = Sent {
            thread,
            text: self.composer.draft.text.clone(),
            attachments: self.composer.attachments.clone(),
            mentions: self.composer.mentions.clone(),
        };
        let id = if when_back {
            // Fleet UI
            let Some(outbox) = self.outbox.clone() else {
                self.notice = Some("Not connected to this machine yet.".into());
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
pub fn view(s: &State, th: &Theme) -> El {
    let card = glass::card_at(
        th,
        col().key("composer").w_full().max_w(size::MEASURE).on_layout(
            |s: &mut State, [_, _, width, _]: [f32; 4]| {
                if (s.composer.width - width).abs() >= 1.0 {
                    s.composer.width = width;
                }
            },
        ),
        radius::FLOAT,
    )
    .children(queue::view(s, th))
    .children(attachments::strip(s, th))
    .child(input::field(s, th))
    .child(pickers::toolbar(s, th));
    let card = attachments::drop_target(card);
    col()
        .key("composer-area")
        .w_full()
        .max_w(size::MEASURE)
        .child(card)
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

/// A chip that acts at once (the mode toggles, a queued message's controls): its word in the
/// toolbar's voice, `UI` in `ink`, no chevron.
pub(crate) fn quiet_chip(th: &Theme, key: &str, words: &str, ink: rune::Color) -> El {
    motion::hover(
        row()
            .key(key.to_owned())
            .role("button")
            .label(words.to_owned())
            .hit()
            .focusable(true)
            .min_h(size::PILL)
            .px(space::X2)
            .center_y()
            .radius(radius::CHIP),
        th.hover,
    )
    .child(text::line(th, words, text::UI).color(ink))
}

/// Under a sent message: what was attached, images opening a preview; if it may not have reached
/// the agent, why, with Retry (same message id, so it can't arrive twice) and Discard; if it was
/// given up on, that; otherwise "Edit from here", which rewinds the conversation to before it and
/// puts its text back in the field. A message from before the current session (a `/clear`), or
/// one the agent may never have had, offers no edit.
/// What [`sent_footer`] shows for `item`, as a number that changes when it does: a transcript
/// row is rebuilt only then.
pub fn footer_revision(item: &TurnItem, s: &State, view: &ThreadView) -> u64 {
    use std::hash::{Hash, Hasher};
    let TurnItemBody::UserMessage { attachments, .. } = &item.body else {
        return 0;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for position in 0..attachments.len() {
        let position = u32::try_from(position).unwrap_or(u32::MAX);
        match s.composer.previews.get(&item.id, position) {
            None => 0u8.hash(&mut hasher),
            Some(Preview::Loading) => 1u8.hash(&mut hasher),
            Some(Preview::Failed(why)) => why.hash(&mut hasher),
            // Once shown, a preview stays as it is.
            Some(Preview::Shown(_)) => 2u8.hash(&mut hasher),
        }
    }
    if let Some(undelivered) = view.undelivered.iter().find(|u| u.item == item.id) {
        format!("{:?}", undelivered.state).hash(&mut hasher);
        undelivered.error.hash(&mut hasher);
    }
    view.session_from
        .is_some_and(|from| item.ordinal < from)
        .hash(&mut hasher);
    hasher.finish()
}

pub fn sent_footer(item: &TurnItem, s: &State, view: &ThreadView, th: &Theme) -> El {
    let TurnItemBody::UserMessage { attachments, .. } = &item.body else {
        return row();
    };
    let id = item.id.clone();
    let mut footer = row().gap(space::X1).pt(space::X1).center_y();
    let mut shown = Vec::new();
    for (position, attachment) in attachments.iter().enumerate() {
        let position = u32::try_from(position).unwrap_or(u32::MAX);
        let name = text::clipped(th, attachment.name.clone(), text::UI)
            .color(th.ink3)
            .max_w(220.0);
        if attachment.kind != AttachmentKind::Image || attachment.size.is_none() {
            footer = footer.child(name.px(space::X2));
            continue;
        }
        let open = s.composer.previews.get(&id, position);
        if let Some(preview) = open {
            shown.push(preview.clone());
        }
        let item = id.clone();
        footer = footer.child(
            motion::hover(
                row()
                    .key(format!("preview-{id}-{position}"))
                    .role("button")
                    .label(if open.is_some() {
                        format!("Hide {}", attachment.name)
                    } else {
                        format!("Show {}", attachment.name)
                    })
                    .focusable(true)
                    .h(size::PILL)
                    .px(space::X2)
                    .center_y()
                    .radius(radius::CHIP),
                th.hover,
            )
            .child(name)
            .on_press(move |s: &mut State| s.toggle_preview(item.clone(), position)),
        );
    }
    let footer = match view.undelivered.iter().find(|u| u.item == item.id) {
        Some(undelivered) => {
            let (line, actions) = delivery_line(undelivered.state, &undelivered.error);
            let color = if actions { th.fail } else { th.ink3 };
            let mut footer = footer.child(
                text::clipped(th, line, text::UI)
                    .key(format!("undelivered-{id}"))
                    .color(color)
                    .max_w(320.0)
                    .px(space::X2),
            );
            if actions {
                let (retry, discard) = (id.clone(), id.clone());
                footer = footer
                    .child(
                        chip(th, &format!("retry-{id}"), "Retry")
                            .on_press(move |s: &mut State| s.retry_delivery(retry.clone())),
                    )
                    .child(
                        chip(th, &format!("discard-{id}"), "Discard")
                            .on_press(move |s: &mut State| s.discard_delivery(discard.clone())),
                    );
            }
            footer
        }
        None if view.session_from.is_some_and(|from| item.ordinal < from) => footer,
        None => footer.child(
            // Quiet until the message is under the pointer: the transcript reads as the
            // conversation, its actions there when reached for.
            chip(th, &format!("edit-from-{}", item.id), "Edit from here")
                .group_opacity(0.0, 1.0)
                .on_press(move |s: &mut State| s.edit_from(id.clone())),
        ),
    };
    if shown.is_empty() {
        return footer;
    }
    col()
        .items_end()
        .gap(space::X2)
        .child(footer)
        .children(shown.into_iter().map(|preview| preview_view(&preview, th)))
}

/// What a sent message the agent may not have says under it, and whether Retry and Discard go
/// with it: "not delivered" only when the backend said no, "unconfirmed" when the send broke off.
pub(crate) fn delivery_line(state: DeliveryState, error: &str) -> (String, bool) {
    match state {
        DeliveryState::Refused => (format!("Not delivered: {error}"), true),
        DeliveryState::Unconfirmed => (format!("Delivery unconfirmed: {error}"), true),
        DeliveryState::Discarded {
            maybe_received: false,
        } => ("Not sent".to_owned(), false),
        DeliveryState::Discarded { maybe_received: true } => (
            "Discarded. It may still have reached the agent.".to_owned(),
            false,
        ),
    }
}

fn preview_view(preview: &Preview, th: &Theme) -> El {
    match preview {
        Preview::Loading => text::line(th, "Loading preview…", text::UI).color(th.ink3),
        Preview::Failed(why) => text::para(th, why.clone(), text::UI).color(th.ink3),
        // An image the user attached: content, not styling.
        Preview::Shown(image) => rune::el().w(240.0).radius(radius::CONTROL).pixels(image.pixels()), // design: an attached image
    }
}
