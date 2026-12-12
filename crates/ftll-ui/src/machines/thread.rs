//! The open thread's machine. Its name rides the composer's toolbar when it isn't the home
//! machine. While that machine is offline the thread stays readable (the commander serves it
//! from its mirror), a strip above the composer says so, and a message goes to the commander to
//! wait (`delivery: when_online`) instead of failing first. "Move" needs the machine back: a
//! thread moves from where it is (thread transfer, H9).

use crate::i18n::Translate;
use ftll_protocol::MachineId;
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
    /// Sends the composer's draft to wait for the open thread's offline machine. Answered
    /// `Queued` by the commander, which the offline banner already reports.
    pub fn send_when_back_now(&mut self) {
        self.submit_to(false, true);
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
                localized!(
                    th,
                    "Runs on {name}, offline",
                    "Se ejecuta en {name}, sin conexión"
                )
            } else {
                localized!(th, "Runs on {name}", "Se ejecuta en {name}")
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
    let since = super::ago(th.language, s.sidebar.now(), m.machine.last_seen);
    let has_text = !s.composer.draft.text.trim().is_empty() || !s.composer.attachments.is_empty();
    let send = parts::Button::new(th.tr("Send when it's back"))
        .tone(Tone::Primary)
        .look(if has_text { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("send-when-online")
        .on_press(State::send_when_back_now);
    // Thread transfer (H9): a thread moves from its machine, so not while that one is away.
    let r#move = parts::Button::new(th.tr("Move"))
        .tone(Tone::Secondary)
        .look(Look::Disabled)
        .build(th)
        .key("move-thread")
        .label(localized!(
            th,
            "Move to another machine: it can once {name} is back",
            "Mover a otro equipo cuando {name} vuelva a conectarse"
        ));
    Some(
        glass::card(
            th,
            row()
                .key("machine-offline")
                .role("status")
                .label(localized!(th, "{name} is offline", "{name} está sin conexión"))
                .w_full()
                .padding(space::X3)
                .gap(space::X3)
                .center_y()
                .child(parts::mark(th, Status::Offline))
                .child(
                    text::para(
                        th,
                        localized!(th, "{name} has been offline for {since}. Messages wait in the commander and go when it's back.", "{name} lleva {since} sin conexión. El coordinador retendrá los mensajes y los enviará al reconectarse."),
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
