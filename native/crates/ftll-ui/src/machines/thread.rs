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
use crate::theme::{Status, Theme, icon, parts, size, space, text};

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
    let send = parts::Button::new(th.tr("Queue message"))
        .tone(Tone::Primary)
        .build(th)
        .key("send-when-online")
        .on_press(State::send_when_back_now);
    let title = localized!(th, "{name} is offline", "{name} está sin conexión");
    let detail = if has_text {
        th.tr("Queue your message for up to 24 hours.").to_owned()
    } else {
        localized!(
            th,
            "Last seen {since} ago. Messages wait up to 24 hours.",
            "Última conexión hace {since}. Los mensajes esperan hasta 24 horas."
        )
    };
    // Inspect destinations now. A transfer still needs the source to export its session.
    let thread = s.selected.clone()?;
    let available = !super::transfer::destinations(s, &thread).is_empty();
    let action = parts::Button::new(th.tr("Move thread"))
        .look(if available { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("move-thread")
        .help(localized!(
            th,
            "You can move this thread when {name} is back online.",
            "Podrás mover este hilo cuando {name} vuelva a conectarse."
        ))
        .on_press(move |s: &mut State| s.ask_move(thread.clone()));
    Some(
        super::transfer::notice(th, "machine-offline", parts::Lamp::Signal, title, detail)
            .child(action)
            .children(has_text.then_some(send)),
    )
}
