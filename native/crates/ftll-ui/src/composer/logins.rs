//! A thread follows the machine until the user picks a particular Vault copy.
//! The picker never changes the machine's active account.

use ftll_client::{Topic, Update};
use ftll_protocol::credential::{self, LoginChoice, Pin, Selection};
use ftll_protocol::{Command, Event, Reply, RequestId, RunStatus, StreamItem};
use rune::El;

use super::{Picker, ReadFor, pickers};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, icon, size, space, text};
use ftll_design::theme::brand;

#[derive(Default)]
pub(super) struct Logins {
    pub choices: Vec<LoginChoice>,
    read: Option<(RequestId, ReadFor)>,
    pub changing: Option<RequestId>,
}

impl State {
    pub(crate) fn load_thread_logins(&mut self) {
        let Some(thread) = self.current_thread() else {
            return;
        };
        if thread.model.is_none() && thread.login.pin.is_none() {
            self.composer.logins = Logins::default();
            return;
        }
        let Some(outbox) = &self.outbox else { return };
        let request = outbox.send(Command::ThreadLogins {
            thread: thread.id.clone(),
        });
        self.composer.logins.read = Some((
            request,
            ReadFor {
                thread: self.selected.clone(),
                generation: self.composer.generation,
            },
        ));
    }

    /// Called before the fold. Refresh against the new model or revision after it.
    pub(crate) fn logins_update(&mut self, update: &Update) -> bool {
        match update {
            Update::Stream {
                topic: Topic::Thread(id),
                item,
            } if Some(id) == self.selected.as_ref() => {
                match item {
                    // The initial snapshot supplies both the revision and any live run.
                    // Asking when the sidebar opens the thread would fetch them twice.
                    StreamItem::Thread(_) => (),
                    StreamItem::Event(record) => match &record.event {
                        Event::ThreadConfigured { .. } => (),
                        Event::ThreadLoginChanged { .. } => {
                            self.close_logins();
                            self.composer.logins.changing = None;
                            return true;
                        }
                        Event::QueueAdded { .. } | Event::QueueReturned { .. } => {
                            self.close_logins();
                            return false;
                        }
                        Event::RunStarted { run } => {
                            self.close_logins();
                            return run.login.is_some();
                        }
                        Event::RunFinished { .. } => {
                            self.close_logins();
                            return self.running_login().is_some()
                                || self.current_thread().is_some_and(|t| t.login.pin.is_some());
                        }
                        _ => return false,
                    },
                    _ => return false,
                }
                self.close_logins();
                self.composer.logins = Logins::default();
                true
            }
            Update::Replied {
                reply: Reply::Account(credential::Reply::Accounts { .. }),
                ..
            } => true,
            Update::Replied { request, .. } | Update::Failed { request, .. } => {
                if self.composer.logins.changing.as_ref() == Some(request) {
                    // Only the event confirms a new selection. A failed write leaves the
                    // existing choice in place and asks for the remaining options.
                    if matches!(update, Update::Failed { .. }) {
                        self.composer.logins.changing = None;
                        return true;
                    }
                    return false;
                }
                let Some((latest, owner)) = &self.composer.logins.read else {
                    return false;
                };
                if latest != request {
                    return false;
                }
                let stale = owner.thread != self.selected || owner.generation != self.composer.generation;
                self.composer.logins.read = None;
                if stale {
                    return true;
                }
                let choices = match update {
                    Update::Replied {
                        reply: Reply::ThreadLogins { current, choices },
                        ..
                    } if self.current_thread().is_some_and(|t| &t.login == current) => choices.clone(),
                    _ => Vec::new(),
                };
                if choices != self.composer.logins.choices {
                    self.close_logins();
                    self.composer.logins.choices = choices;
                }
                false
            }
            _ => false,
        }
    }

    pub(crate) fn refresh_thread_logins(&mut self) {
        self.load_thread_logins();
        if let Some(pin) = self.running_login()
            && self.settings.accounts.list.is_none()
            && self.settings.accounts.loading.is_none()
            && !self.composer.logins.choices.iter().any(|c| c.pin == *pin)
        {
            self.list_accounts();
        }
    }

    fn running_login(&self) -> Option<&Pin> {
        let run = self.thread()?.runs.last()?;
        (run.status == RunStatus::Running)
            .then_some(run.login.as_ref())
            .flatten()
    }

    fn close_logins(&mut self) {
        if matches!(self.composer.picker, Some(Picker::Login { .. })) {
            self.composer.picker = None;
        }
    }

    fn can_change_login(&self) -> bool {
        self.composer.logins.changing.is_none()
            && !self.running()
            && self
                .thread()
                .is_some_and(|t| t.queue.is_empty() && t.undelivered.is_empty())
    }

    pub(super) fn open_logins(&mut self) {
        if !self.can_change_login() {
            return;
        }
        let Some(thread) = self.current_thread() else {
            return;
        };
        let selected = self
            .composer
            .logins
            .choices
            .iter()
            .position(|c| Some(&c.pin) == thread.login.pin.as_ref())
            .map_or(0, |i| i + 1);
        self.composer.compare = None;
        self.composer.picker = Some(Picker::Login { selected });
        self.load_thread_logins();
    }

    pub(super) fn choose_thread_login(&mut self, at: usize) {
        if !self.can_change_login() || !matches!(self.composer.picker, Some(Picker::Login { .. })) {
            return;
        }
        let pin = if at == 0 {
            None
        } else {
            let Some(choice) = self.composer.logins.choices.get(at - 1) else {
                return;
            };
            Some(choice.pin.clone())
        };
        self.close_logins();
        let Some(thread) = self.current_thread() else {
            return;
        };
        if pin == thread.login.pin {
            return;
        }
        let command = Command::ThreadLoginSet {
            thread: thread.id.clone(),
            revision: thread.login.revision,
            selection: pin.map_or(Selection::Default, Selection::Pin),
        };
        self.composer.logins.changing = self.send(command);
    }

    fn login_name(&self, pin: &Pin) -> Option<String> {
        let choices = &self.composer.logins.choices;
        if let Some(choice) = choices.iter().find(|c| c.pin == *pin) {
            return Some(label(choices, choice));
        }
        self.settings
            .accounts
            .account(&pin.account)
            .filter(|a| a.version == pin.version)
            .map(|a| {
                if a.label.is_empty() {
                    a.integration.clone()
                } else {
                    a.label.clone()
                }
            })
    }

    pub(super) fn model_login(&self, provider: &str, th: &Theme) -> Option<String> {
        if let Some(thread) = self.current_thread()
            && thread
                .model
                .as_deref()
                .and_then(|m| m.split_once('/'))
                .is_some_and(|(p, _)| p == provider)
            && let Some(pin) = self.running_login().or(thread.login.pin.as_ref())
        {
            return Some(
                self.login_name(pin)
                    .unwrap_or_else(|| localized!(th, "Unavailable", "No disponible")),
            );
        }
        crate::settings::accounts::active_label(self, provider)
    }
}

fn label(choices: &[LoginChoice], choice: &LoginChoice) -> String {
    if choice.label.is_empty() {
        return choice.pin.account.to_string();
    }
    if choices
        .iter()
        .any(|c| c.label == choice.label && c.pin != choice.pin)
    {
        return format!("{} ({})", choice.label, choice.pin.account);
    }
    choice.label.clone()
}

pub(super) fn chip(s: &State, th: &Theme) -> Option<El> {
    let thread = s.current_thread()?;
    let choices = &s.composer.logins.choices;
    let running = s.running_login();
    let pin = running.or(thread.login.pin.as_ref());
    if pin.is_none() && choices.is_empty() {
        return None;
    }
    let name = match pin {
        Some(pin) if running.is_some() => s.login_name(pin).unwrap_or_else(|| pin.account.to_string()),
        Some(_) if choices.is_empty() && s.composer.logins.read.is_some() => {
            localized!(th, "Checking account…", "Comprobando la cuenta…")
        }
        Some(pin) => choices
            .iter()
            .find(|c| c.pin == *pin)
            .map(|c| label(choices, c))
            .unwrap_or_else(|| localized!(th, "Login unavailable", "Cuenta no disponible")),
        None => localized!(th, "Machine default", "Cuenta del equipo"),
    };
    let help = if s.composer.logins.changing.is_some() {
        localized!(th, "Changing account…", "Cambiando de cuenta…")
    } else if s.running() {
        localized!(th, "Running with {name}", "En curso con {name}")
    } else if !s.can_change_login() {
        localized!(
            th,
            "Send or discard pending messages before switching accounts.",
            "Envía o descarta los mensajes pendientes antes de cambiar de cuenta."
        )
    } else {
        localized!(
            th,
            "Choose an account for this thread",
            "Elige una cuenta para este hilo"
        )
    };
    if !s.can_change_login() {
        return Some(
            rune::row()
                .key("login-current")
                .center_y()
                .gap(space::X1)
                .child(icon::small(&icon::rail::ACCOUNT, th.ink2))
                .child(text::clipped(th, name, text::UI).color(th.ink2).shrink())
                .px(space::X2)
                .shrink()
                .min_w(0.)
                .label(help.clone())
                .help(help),
        );
    }
    let open = matches!(s.composer.picker, Some(Picker::Login { .. }));
    Some(
        pickers::picker_chip(th, "login-chip", name.clone(), th.ink2, open)
            .label(localized!(
                th,
                "Thread account: {name}",
                "Cuenta del hilo: {name}"
            ))
            .help(help)
            .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                if open {
                    s.close_logins();
                    tx.focus("composer-input", false);
                } else {
                    s.open_logins();
                    tx.focus("picker", false);
                }
            }),
    )
}

pub(super) fn options(s: &State, th: &Theme, selected: usize, mut list: El) -> Option<(El, El)> {
    let thread = s.current_thread()?;
    let choices = &s.composer.logins.choices;
    let active = choices.iter().find(|c| c.active);
    let missing = thread
        .login
        .pin
        .as_ref()
        .is_some_and(|p| !choices.iter().any(|c| &c.pin == p));
    let title = if missing {
        localized!(th, "Choose another account", "Elige otra cuenta")
    } else {
        localized!(th, "Account for this thread", "Cuenta para este hilo")
    };
    let header = text::line(th, title, brand::SECTION).color(th.ink).px(space::X3);
    let default = localized!(th, "Machine default", "Cuenta del equipo");
    let default = active.map_or_else(
        || default.clone(),
        |a| format!("{default} ({})", label(choices, a)),
    );
    list = list
        .growth(rune::GrowthSpec::default())
        .virtualize(size::ROW)
        .reveal_selected(true);
    let options =
        std::iter::once((default, None)).chain(choices.iter().map(|c| (label(choices, c), Some(&c.pin))));
    for (at, (name, pin)) in options.enumerate() {
        let key = pin.map_or_else(|| "login-default".into(), |p| format!("login-{}", p.account));
        let current = pin == thread.login.pin.as_ref();
        let detail = current.then(|| icon::small(&icon::CHECK, th.ink));
        list = list.child(
            pickers::option_row(th, key, at == selected, name, detail, move |s| {
                s.choose_thread_login(at)
            })
            .focus_selected(at == selected)
            .checked(current),
        );
    }
    Some((list, header))
}
