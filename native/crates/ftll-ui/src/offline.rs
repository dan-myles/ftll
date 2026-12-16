//! A message for a machine that is offline. The commander answers such a send `Unreachable`, so
//! the banner says the machine is offline and offers one thing: send it when the machine is back
//! (`delivery: when_online`). It goes again under the first attempt's request id, so a send that
//! ran after all (its machine went mid-send) runs once. The thread itself stays readable: the
//! commander serves it from its mirror.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::{Command, Delivery, ErrorCode, Reply, RequestId};
use rune::{El, row};

use crate::app::State;
use crate::theme::{self, Status, Theme, glass, parts, space, text};

/// How long a message waits for its machine before it is dropped unsent: a day.
pub const WAIT: u64 = 24 * 60 * 60 * 1000;

/// What the app holds about sends that could not reach their machine.
#[derive(Debug, Default)]
pub struct Offline {
    // Keep the name and reason through the link's short redial attempts.
    pub(crate) commander: Option<String>,
    pub(crate) reason: Option<String>,
    pub(crate) details: bool,
    /// The last message refused as unreachable, offered to send when its machine is back.
    pub unsent: Option<Unsent>,
    /// A message sent to wait, until the commander says it is queued.
    pub queued: Option<RequestId>,
    // Connection lamp (O2), on the sidebar's wall clock (ms).
    /// When the link last came up.
    pub connected_at: Option<i64>,
    /// When a live link dropped, until it is back.
    pub lost_at: Option<i64>,
    /// Tries since it dropped.
    pub attempts: u32,
    /// When it came back after a drop, for "Back".
    pub back_at: Option<i64>,
    /// The lamp's card is open.
    pub card: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unsent {
    pub request: RequestId,
    pub command: Command,
}

impl State {
    pub(crate) fn offline_update(&mut self, update: &Update) {
        match update {
            Update::Connected { machine, .. } => {
                let now = self.sidebar.now();
                // Connection lamp (O2): a different commander is a switch, not a return.
                let switched = self.offline.commander.as_deref() != Some(machine.as_str());
                self.offline.back_at = self.offline.lost_at.filter(|_| !switched).map(|_| now);
                self.offline.lost_at = None;
                self.offline.attempts = 0;
                self.offline.connected_at = Some(now);
                self.offline.commander = Some(machine.to_string());
                self.offline.reason = None;
                self.offline.details = false;
            }
            Update::Disconnected { reason } => {
                self.offline.reason = Some(reason.clone());
                // Connection lamp (O2): a drop of a live link starts the count; each failed try
                // after it adds one. A first connection that fails isn't "reconnecting".
                if self.offline.lost_at.is_none() && self.offline.connected_at.is_some() {
                    self.offline.lost_at = Some(self.sidebar.now());
                    self.offline.connected_at = None;
                }
                if self.offline.lost_at.is_some() {
                    self.offline.attempts += 1;
                }
            }
            _ => {}
        }
        let answered = match update {
            Update::Replied { request, .. } | Update::Failed { request, .. } => Some(request),
            _ => None,
        };
        if answered.is_some() && answered == self.offline.queued.as_ref() {
            self.offline.queued = None;
            // Otherwise it was answered at once: the machine was back already.
            if let Update::Replied {
                reply: Reply::Queued { machine, .. },
                ..
            } = update
            {
                let name = crate::machines::name_of(self, machine);
                let receipt = localized!(
                    self,
                    "1 message queued for {name}.",
                    "1 mensaje en cola para {name}."
                );
                self.withdraw_toast();
                self.sidebar.toast = Some(crate::sidebar::Toast::new(&receipt, None));
            }
        }
        if let Update::Failed {
            request,
            command: Some(command @ Command::MessageSend { .. }),
            error,
        } = update
            && error.code == ErrorCode::Unreachable
        {
            self.cancel_offline_offer();
            self.offline.unsent = Some(Unsent {
                request: request.clone(),
                command: command.clone(),
            });
        }
    }

    pub(crate) fn disconnected_commander(&self) -> Option<&str> {
        self.offline.reason.as_ref()?;
        Some(
            self.store
                .fleet
                .as_ref()
                .map(|f| f.commander.as_str())
                .or(self.offline.commander.as_deref())
                .unwrap_or_else(|| self.tr("the construct")),
        )
    }

    /// A refusal stays with its original request until the user chooses.
    /// Cancelling restores the draft if the composer is still free.
    fn cancel_offline_offer(&mut self) {
        if let Some(unsent) = self.offline.unsent.take() {
            self.composer_reply(&unsent.request, None);
        }
    }

    /// Sends the unreachable message again, to wait in the commander until its machine is back.
    pub fn send_when_back(&mut self) {
        let Some(unsent) = self.offline.unsent.take() else {
            return;
        };
        let Some(outbox) = &self.outbox else {
            self.notice = Some(self.tr("Not connected to this machine yet.").into());
            self.offline.unsent = Some(unsent);
            return;
        };
        outbox.resend(
            unsent.request.clone(),
            unsent.command,
            Delivery::WhenOnline { ttl: WAIT },
        );
        self.offline.queued = Some(unsent.request);
        self.notice = None;
        self.store.last_error = None;
    }
}

/// A thread on a machine that went offline: still readable, and a message to it just refused.
pub fn scene(s: &mut State) {
    use ftll_client::Topic;
    use ftll_protocol::{ItemStatus, RpcError, Seq, StreamItem, ThreadSnapshot, TurnItem, TurnItemBody};

    crate::scenes::projects(s);
    let mut thread = s
        .store
        .shell
        .thread(&"t-sqlite".into())
        .cloned()
        .expect("the projects scene has t-sqlite");
    thread.machine = Some("studio".into());
    let item = |id: &str, ordinal, body| TurnItem {
        id: id.into(),
        thread: thread.id.clone(),
        run: Some("r1".into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: None,
        ended_at: None,
    };
    s.select(thread.id.clone());
    s.apply(Update::Stream {
        topic: Topic::Thread(thread.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(4),
            runs: vec![],
            items: vec![
                item(
                    "o1",
                    0,
                    TurnItemBody::UserMessage {
                        text: "Keep the event log in SQLite, one row per event.".into(),
                        attachments: Vec::new(),
                    },
                ),
                item(
                    "o2",
                    1,
                    TurnItemBody::AssistantMessage {
                        text: "Done. Events append in one transaction with their projections.".into(),
                        streaming: false,
                    },
                ),
            ],
            thread,
            log: Some("log_studio".into()),
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
    s.apply(Update::Failed {
        request: "r-offline".into(),
        command: Some(Command::MessageSend {
            thread: "t-sqlite".into(),
            text: "Ship it".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        }),
        error: RpcError::new(ErrorCode::Unreachable, "studio is offline."),
    });
}

/// The banner for an unreachable message, with its one action.
pub fn banner(s: &State, th: &Theme) -> Option<El> {
    let unsent = s.offline.unsent.as_ref()?;
    let Command::MessageSend {
        thread, text: body, ..
    } = &unsent.command
    else {
        return None;
    };
    let machine = s
        .store
        .threads
        .get(thread)
        .and_then(|v| v.thread.machine.as_ref())
        .or_else(|| s.store.shell.thread(thread).and_then(|t| t.machine.as_ref()));
    let name = machine.map_or_else(
        || th.tr("this machine").to_owned(),
        |id| crate::machines::name_of(s, id),
    );
    let preview = body
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .unwrap_or_default();
    let mut chars = preview.chars();
    let mut short: String = chars.by_ref().take(48).collect();
    if chars.next().is_some() || preview != body.trim() {
        short.push('…');
    }
    let message = if short.is_empty() {
        localized!(
            th,
            "Can’t reach {name}. One message wasn’t sent.",
            "No se puede conectar con {name}. Hay un mensaje sin enviar."
        )
    } else {
        localized!(
            th,
            "Can’t reach {name}. “{short}” wasn’t sent.",
            "No se puede conectar con {name}. No se envió «{short}»."
        )
    };
    let send = theme::button(th, "send-when-back", th.tr("Queue message"), parts::Tone::Primary)
        .on_press(State::send_when_back);
    Some(
        row()
            .key("banner")
            .w_full()
            .min_h(theme::size::BAR)
            .px(space::X5)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .border_sides(glass::BOTTOM, th.line)
            .child(parts::mark(th, Status::Offline))
            .child(
                text::para(th, message, text::UI)
                    .wrap_anywhere()
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
            .child(
                theme::button(th, "cancel-offline", th.tr("Cancel"), parts::Tone::Quiet)
                    .on_press(State::cancel_offline_offer),
            )
            .child(send),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use ftll_client::{Outbox, Update};
    use ftll_protocol::{Command, Delivery, ErrorCode, Reply, RequestId, RpcError, ThreadId};
    use rune::{Env, Runtime};

    use crate::app::State;
    use crate::{scenes, view};

    #[derive(Default)]
    struct Recorder {
        resent: Mutex<Vec<(RequestId, Command, Delivery)>>,
    }

    impl Outbox for Recorder {
        fn send(&self, _: Command) -> RequestId {
            "fresh".into()
        }

        fn resend(&self, id: RequestId, command: Command, delivery: Delivery) {
            self.resent.lock().unwrap().push((id, command, delivery));
        }

        fn watch(&self, _: ThreadId) {}

        fn unwatch(&self, _: ThreadId) {}
    }

    fn unreachable(s: &mut State) {
        super::scene(s);
    }

    #[test]
    fn an_unreachable_send_offers_to_wait_for_its_machine_under_the_same_id() {
        let recorder = Arc::new(Recorder::default());
        let mut state = State::default();
        unreachable(&mut state);
        state.outbox = Some(recorder.clone());
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
        rt.frame(0.0);
        assert!(rt.find("send-when-back").is_some(), "the one action is offered");
        assert!(rt.find("thread-title").is_some(), "the thread stays readable");

        rt.click("send-when-back");
        rt.frame(1.0 / 60.0);
        let resent = recorder.resent.lock().unwrap().clone();
        assert_eq!(resent.len(), 1);
        let (id, command, delivery) = &resent[0];
        assert_eq!(id.as_str(), "r-offline", "the first attempt's id");
        assert!(matches!(command, Command::MessageSend { text, .. } if text == "Ship it"));
        assert_eq!(*delivery, Delivery::WhenOnline { ttl: super::WAIT });
        assert!(rt.find("send-when-back").is_none(), "offered once");

        rt.state.apply(Update::Replied {
            request: "r-offline".into(),
            reply: Reply::Queued {
                machine: "studio".into(),
                expires_at: 1,
            },
        });
        rt.frame(2.0 / 60.0);
        assert_eq!(
            rt.state
                .sidebar
                .toast
                .as_ref()
                .map(|toast| toast.message.as_str()),
            Some("1 message queued for studio.")
        );
    }

    #[test]
    fn other_failures_offer_nothing() {
        let mut state = State::default();
        scenes::streaming(&mut state);
        state.apply(Update::Failed {
            request: "r9".into(),
            command: Some(Command::MessageSend {
                thread: "t-stream".into(),
                text: "x".into(),
                attachments: Default::default(),
                delivery: Default::default(),
            }),
            error: RpcError::new(ErrorCode::Conflict, "a run is going"),
        });
        assert!(state.offline.unsent.is_none());
        state.apply(Update::Failed {
            request: "r10".into(),
            command: Some(Command::ThreadMarkUnread {
                thread: "t-stream".into(),
            }),
            error: RpcError::new(ErrorCode::Unreachable, "studio is offline."),
        });
        assert!(
            state.offline.unsent.is_none(),
            "only messages are offered to wait"
        );
    }
}
