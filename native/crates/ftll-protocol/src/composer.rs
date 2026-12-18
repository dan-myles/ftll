//! What the composer sends and asks about: attachments, how a message is delivered while a run is
//! going, queued messages, the thread's model and mode, models, slash commands, workspace files
//! and context usage.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::ids::{QueuedId, TurnItemId};

/// The most text one message may carry, in characters. Longer pastes become file attachments.
pub const MAX_PROMPT_CHARS: usize = 120_000;

/// The most bytes one inline attachment may carry. OpenCode takes up to 20 MB per file.
pub const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

/// The most attachments one message may carry.
pub const MAX_ATTACHMENTS: usize = 20;

/// The most attachment bytes one message may carry in all.
pub const MAX_MESSAGE_BYTES: usize = 50 * 1024 * 1024;

/// The largest link frame a satellite accepts: a message at [`MAX_MESSAGE_BYTES`] in base64, its text and
/// the JSON around them, with room to spare.
pub const MAX_FRAME_BYTES: usize = 80 * 1024 * 1024;

/// The MIME type for a file, by its name's extension; text when the bytes are UTF-8.
pub fn mime_for(name: &str, data: &[u8]) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        _ if std::str::from_utf8(data).is_ok() => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Something sent along with a message's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Attachment {
    /// Bytes from the client's machine: a pasted image, a picked or dropped file, a long paste.
    Inline {
        name: String,
        mime: String,
        /// Shared, so passing an attachment along never copies its bytes.
        #[serde(with = "base64_bytes")]
        data: Bytes,
    },
    /// A file or folder on the daemon's machine, relative to the project or absolute: an
    /// `@`-mention, or a folder dropped on a client running beside its daemon.
    Path { path: String },
    // `$` skills (U6)
    /// A skill of the backend's ([`SlashCommand::skill`]) the agent loads with the message: a
    /// `$name` the user picked in the composer.
    Skill { id: String, name: String },
}

impl Attachment {
    pub fn meta(&self) -> AttachmentMeta {
        match self {
            Attachment::Inline { name, mime, data } => AttachmentMeta {
                name: name.clone(),
                kind: if mime.starts_with("image/") {
                    AttachmentKind::Image
                } else {
                    AttachmentKind::File
                },
                size: Some(data.len() as u64),
                mime: Some(mime.clone()),
            },
            Attachment::Path { path } => AttachmentMeta {
                name: path.clone(),
                kind: AttachmentKind::Path,
                size: None,
                mime: None,
            },
            Attachment::Skill { name, .. } => AttachmentMeta {
                name: name.clone(),
                kind: AttachmentKind::Skill,
                size: None,
                mime: None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Image,
    File,
    /// A path on the daemon's machine, sent by reference.
    Path,
    /// A skill the agent loads with the message (U6).
    Skill,
}

/// What the transcript and the queue show of an attachment; the bytes stay with the daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub name: String,
    pub kind: AttachmentKind,
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
}

/// When to admit a message and what to do if the thread is busy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Held by the daemon and sent when the run completes.
    #[default]
    Queue,
    /// Handed to the agent now, before its next model call.
    Steer,
    // Commander errands (C1)
    /// Start only the thread's first run, before this deadline. After a lost reply
    /// a retry can recover the receipt without starting a late run.
    FirstBefore { deadline: crate::Millis },
}

/// A queued command must reach its own backend entry point, even after a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueuedCommand {
    Compact,
    Slash { name: String, arguments: String },
}

/// A message waiting for the thread or for a free slot on its machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    /// Vault login captured at admission, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<crate::credential::Pin>,
    pub id: QueuedId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_slot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<QueuedCommand>,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
    /// Why it couldn't be sent, which holds the queue until it's edited, sent or removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// It was due to go, but the agent was busy with work of its own, so it came back to the head
    /// of the queue. It keeps the id it was to be sent with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returned: bool,
    /// The sent message it came back from. It keeps its place in the transcript (where clients
    /// don't show it while it waits here), so it stays beside anything it caused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<TurnItemId>,
    /// It may already have reached the agent (sent before a restart or a failed attempt). It goes
    /// with the same id, so it can't arrive twice, and so it can't be edited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maybe_received: bool,
}

/// A model the thread's backend can run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    /// `provider/model`.
    pub id: String,
    pub name: String,
    pub provider: String,
    pub provider_name: String,
    /// Reasoning efforts or other variants, such as `low`, `high`, `max`. Empty when it has none.
    pub variants: Vec<String>,
    /// Context window in tokens, when known.
    pub context: Option<u64>,
    /// Whether it reads images.
    pub images: bool,
}

/// A backend's own slash command, such as OpenCode's `/review`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: Option<String>,
    // `$` skills (U6)
    /// Set for one of the backend's skills, which the composer's `$` menu offers instead of `/`:
    /// its id, which [`Attachment::Skill`] carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
}

// Usage limits (U6)
/// A provider account's allowance, as the agent harness reports it: OpenCode 2.4.6 reports its own
/// Console's (OpenCode Go's rolling, weekly and monthly meters, and spending budgets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageLimits {
    /// Whose allowance it is, such as the Console workspace's name.
    pub account: String,
    pub meters: Vec<UsageMeter>,
    /// Where the account's usage is shown in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageMeter {
    /// "Rolling", "Weekly", "Monthly", or a budget's name.
    pub label: String,
    /// How much is used, 0 to 100.
    pub percent: f32,
    /// Used up: runs on it fail until `resets_at`.
    pub limited: bool,
    pub resets_at: Option<crate::Millis>,
}

impl UsageLimits {
    /// The meter closest to its limit; a used-up one first.
    pub fn fullest(&self) -> Option<&UsageMeter> {
        self.meters.iter().max_by(|a, b| {
            (a.limited, a.percent)
                .partial_cmp(&(b.limited, b.percent))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }
}

/// A workspace path matching a file search: the one type `file.search` and `files.find` share.
pub use crate::files::FileMatch;

/// A message the backend may not have: its delivery failed, or was cut short. Retrying sends it
/// with the same id, which the backend takes only once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undelivered {
    pub item: TurnItemId,
    pub error: String,
    pub state: DeliveryState,
}

/// Where a message the backend may not have stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum DeliveryState {
    /// The backend answered and said no: it doesn't have the message.
    Refused,
    /// The send broke off (a dropped connection, a timeout), so it's unknown whether the backend
    /// has it.
    Unconfirmed,
    /// The user gave up on it. It stays in the transcript and won't be sent again; if it was
    /// unconfirmed, the backend may still have it.
    Discarded { maybe_received: bool },
}

/// The bytes of one attachment of a sent message, read back for a preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentBytes {
    pub name: String,
    pub mime: String,
    #[serde(with = "base64_bytes")]
    pub data: Bytes,
}

/// How full the session's context window is after the last model call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub context_tokens: u64,
    pub context_window: Option<u64>,
}

mod base64_bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use bytes::Bytes;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Encoded as it's written, so a large attachment is never also held as a base64 string.
    pub fn serialize<S: Serializer>(bytes: &Bytes, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&base64::display::Base64Display::new(bytes, &STANDARD))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Bytes, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        STANDARD
            .decode(text.as_bytes())
            .map(Bytes::from)
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_bytes_travel_as_base64() {
        let attachment = Attachment::Inline {
            name: "a.png".into(),
            mime: "image/png".into(),
            data: vec![0, 1, 2, 255].into(),
        };
        let line = serde_json::to_string(&attachment).unwrap();
        assert_eq!(
            line,
            r#"{"source":"inline","name":"a.png","mime":"image/png","data":"AAEC/w=="}"#
        );
        assert_eq!(serde_json::from_str::<Attachment>(&line).unwrap(), attachment);
        assert_eq!(attachment.meta().kind, AttachmentKind::Image);
        assert_eq!(attachment.meta().size, Some(4));
    }

    #[test]
    fn a_message_without_a_delivery_queues() {
        assert_eq!(Delivery::default(), Delivery::Queue);
        assert_eq!(serde_json::to_string(&Delivery::Steer).unwrap(), r#""steer""#);
    }
}

/// A thread's composer state, as its events leave it: the queue, context usage, where the current
/// backend session starts, and messages the backend may not have. One fold, so every role (the
/// satellite, the commander's mirror and the app) shows the same.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComposerState {
    #[serde(default)]
    pub queue: Vec<QueuedMessage>,
    #[serde(default)]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub session_from: Option<u64>,
    #[serde(default)]
    pub undelivered: Vec<Undelivered>,
}

impl ComposerState {
    /// Folds `event` in. `ordinal` gives a transcript item's ordinal, for a rewind; it is asked
    /// before the rewind removes the items.
    pub fn apply(&mut self, event: &crate::Event, ordinal: impl Fn(&TurnItemId) -> Option<u64>) {
        use crate::Event;
        match event {
            Event::ThreadUsage { usage, .. } => self.usage = Some(*usage),
            Event::ItemsRemoved { ordinal: from, .. } => {
                let rewound = |item: &TurnItemId| ordinal(item).is_some_and(|at| at >= *from);
                // A queued message whose item goes is an ordinary queued message from now on.
                for queued in &mut self.queue {
                    if queued.item.as_ref().is_some_and(rewound) {
                        queued.item = None;
                        queued.maybe_received = false;
                    }
                }
                self.undelivered.retain(|u| !rewound(&u.item));
            }
            Event::QueueAdded { message, .. } => self.queue.push(message.clone()),
            // Its item stays in the transcript; the queue entry names it.
            Event::QueueReturned { message, .. } => {
                self.undelivered
                    .retain(|u| Some(&u.item) != message.item.as_ref());
                self.queue.insert(0, message.clone());
            }
            Event::ItemWithdrawn { item, .. } => self.undelivered.retain(|u| &u.item != item),
            Event::QueueUpdated { id, text, .. } => {
                if let Some(queued) = self.queue.iter_mut().find(|m| &m.id == id) {
                    queued.text.clone_from(text);
                    queued.error = None;
                }
            }
            Event::QueueRemoved { id, .. } => self.queue.retain(|m| &m.id != id),
            Event::QueueWaiting { id, .. } => {
                if let Some(queued) = self.queue.iter_mut().find(|m| &m.id == id) {
                    queued.waiting_for_slot = true;
                    queued.error = None;
                }
            }
            Event::QueueFailed { id, message, .. } => {
                if let Some(queued) = self.queue.iter_mut().find(|m| &m.id == id) {
                    queued.waiting_for_slot = false;
                    queued.error = Some(message.clone());
                }
            }
            Event::ThreadSessionStarted { ordinal, .. } => {
                self.session_from = Some(*ordinal);
                // What may not have reached the old session won't be sent to the new one.
                for undelivered in &mut self.undelivered {
                    undelivered.state = undelivered.state.discarded();
                }
            }
            Event::DeliveryFailed {
                item, error, refused, ..
            } => {
                self.undelivered.retain(|u| &u.item != item);
                self.undelivered.push(Undelivered {
                    item: item.clone(),
                    error: error.clone(),
                    state: if *refused {
                        DeliveryState::Refused
                    } else {
                        DeliveryState::Unconfirmed
                    },
                });
            }
            Event::DeliveryDiscarded { item, .. } => {
                if let Some(undelivered) = self.undelivered.iter_mut().find(|u| &u.item == item) {
                    undelivered.state = undelivered.state.discarded();
                } else if let Some(queued) = self.queue.iter().find(|m| m.item.as_ref() == Some(item)) {
                    // Removed from the queue it came back to.
                    let state = DeliveryState::Discarded {
                        maybe_received: queued.maybe_received,
                    };
                    self.undelivered.push(Undelivered {
                        item: item.clone(),
                        error: String::new(),
                        state,
                    });
                }
            }
            Event::DeliveryRetrying { item, .. } | Event::DeliveryCleared { item, .. } => {
                self.undelivered.retain(|u| &u.item != item);
            }
            Event::QueueMoved { id, to, .. } => {
                if let Some(from) = self.queue.iter().position(|m| &m.id == id) {
                    let moved = self.queue.remove(from);
                    let to = (*to as usize).min(self.queue.len());
                    self.queue.insert(to, moved);
                }
            }
            _ => {}
        }
    }

    /// Whether `event` changes a thread's composer state.
    pub fn changes(event: &crate::Event) -> bool {
        use crate::Event;
        matches!(
            event,
            Event::ThreadUsage { .. }
                | Event::ItemsRemoved { .. }
                | Event::QueueAdded { .. }
                | Event::QueueReturned { .. }
                | Event::ItemWithdrawn { .. }
                | Event::QueueUpdated { .. }
                | Event::QueueRemoved { .. }
                | Event::QueueWaiting { .. }
                | Event::QueueFailed { .. }
                | Event::ThreadSessionStarted { .. }
                | Event::DeliveryFailed { .. }
                | Event::DeliveryDiscarded { .. }
                | Event::DeliveryRetrying { .. }
                | Event::DeliveryCleared { .. }
                | Event::QueueMoved { .. }
        )
    }
}

impl DeliveryState {
    /// This state once given up on: the backend may have the message unless it refused it.
    pub fn discarded(self) -> DeliveryState {
        match self {
            DeliveryState::Refused => DeliveryState::Discarded {
                maybe_received: false,
            },
            DeliveryState::Unconfirmed => DeliveryState::Discarded { maybe_received: true },
            discarded @ DeliveryState::Discarded { .. } => discarded,
        }
    }
}
