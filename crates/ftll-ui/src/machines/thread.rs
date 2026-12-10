//! The open thread's machine. Its name rides the composer's toolbar when it isn't the home
//! machine. While that machine is offline the thread stays readable (the commander serves it
//! from its mirror), a strip above the composer says so, and a message goes to the commander to
//! wait (`delivery: when_online`) instead of failing first. "Move" waits for thread transfer.

use ftll_client::new_request_id;
use ftll_protocol::{Command, Delivery, MachineId};
use rune::{El, row};

use super::{is_offline, machine, name_of};
use crate::app::State;
use crate::theme::parts::{Look, Tone};
use crate::theme::{Status, Theme, glass, icon, parts, size, space, text};

/// The machine the open thread runs on, when the commander said.
pub fn of_selected(s: &State) -> Option<MachineId> {
    let id = s.selected.as_ref()?;
    s.store
        .shell
        .thread(id)
        .and_then(|t| t.machine.clone())
        .or_else(|| s.thread().and_then(|v| v.thread.machine.clone()))
}

/// Whether the open thread's machine is offline now.
pub fn selected_offline(s: &State) -> bool {
    of_selected(s).is_some_and(|m| is_offline(s, &m))
}

impl State {
    /// Sends the composer's message to wait for the open thread's offline machine. Answered
    /// `Queued` by the commander, which the offline banner already reports.
    pub fn send_when_back_now(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let text = self.composer.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(outbox) = self.outbox.clone() else {
            self.notice = Some("Not connected to this machine yet.".into());
            return;
        };
        let id = new_request_id();
        outbox.resend(
            id.clone(),
            Command::MessageSend { thread, text },
            Delivery::WhenOnline {
                ttl: crate::offline::WAIT,
            },
        );
        self.offline.queued = Some(id);
        self.composer = rune::TextEdit::default();
    }
}

/// The thread's machine as a composer chip, when it isn't home: the server icon and its name,
/// with the offline mark while it is away.
pub fn chip(s: &State, th: &Theme) -> Option<El> {
    let id = of_selected(s)?;
    if super::home(s) == Some(&id) || machine(s, &id).is_none() {
        return None;
    }
    let offline = is_offline(s, &id);
    let name = name_of(s, &id);
    Some(
        row()
            .key("composer-machine")
            .role("note")
            .label(if offline {
                format!("Runs on {name}, offline")
            } else {
                format!("Runs on {name}")
            })
            .h(size::CHIP)
            .px(space::X2)
            .gap(space::X1)
            .center_y()
            .shrink()
            .child(if offline {
                parts::mark(th, Status::Offline)
            } else {
                icon::small(&icon::SERVER, th.ink3)
            })
            .child(text::clipped(th, name, text::UI).color(th.ink3).shrink()),
    )
}

/// Above the composer while the open thread's machine is offline.
pub fn strip(s: &State, th: &Theme) -> Option<El> {
    let id = of_selected(s)?;
    let m = machine(s, &id)?;
    if !is_offline(s, &id) {
        return None;
    }
    let name = m.machine.display_name().to_owned();
    let since = super::ago(s.sidebar.now(), m.machine.last_seen);
    let has_text = !s.composer.text.trim().is_empty();
    let send = parts::Button::new("Send when it's back")
        .tone(Tone::Primary)
        .look(if has_text { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("send-when-online")
        .on_press(State::send_when_back_now);
    // Thread transfer is its own unit: until it lands the action is shown, and says why not.
    let r#move = parts::Button::new("Move")
        .tone(Tone::Secondary)
        .look(Look::Disabled)
        .build(th)
        .key("move-thread")
        .label("Move to another machine: comes with thread transfer");
    Some(
        glass::card(
            th,
            row()
                .key("machine-offline")
                .role("status")
                .label(format!("{name} is offline"))
                .w_full()
                .padding(space::X3)
                .gap(space::X3)
                .center_y()
                .child(parts::mark(th, Status::Offline))
                .child(
                    text::para(
                        th,
                        format!("{name} has been offline for {since}. Messages wait in the commander and go when it's back."),
                        text::UI,
                    )
                    .color(th.ink2)
                    .grow(1.0)
                    .shrink(),
                )
                .child(r#move)
                .child(send),
        )
        .w_full()
        .max_w(size::MEASURE),
    )
}
