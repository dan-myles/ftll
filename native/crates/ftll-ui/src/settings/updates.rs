//! Settings, Updates (unit U7): the fleet's FTLL releases as the commander reports them
//! (`update.status`): the commander's version and where its update is, "Check now" and "Update
//! now", the release notes of a newer release, the channel, auto-update and window (the
//! `updates.*` settings, drawn by the schema), and each machine's version.
//!
//! The update is the commander's: the page shows what it answered last, and an answer to an older
//! request never replaces a newer one.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_design::theme::brand::{self, MachineIcon};
use ftll_protocol::settings::{self, Level, Page};
use ftll_protocol::update::{self as wire, MachineVersion, Phase, Status};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, col, row};

use super::view::card;
use crate::app::State;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, motion, parts, space, text};

/// What the Updates page holds.
#[derive(Default)]
pub struct Updates {
    /// The commander's answer; `None` until it answered.
    pub status: Option<Status>,
    asked: HashMap<RequestId, Asked>,
    shown: u64,
    sent: u64,
    /// The last thing that went wrong with a request of ours.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Read,
    Check,
    Now,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    order: u64,
    ask: Ask,
}

/// Motion (A1): how far behind the row above a machine's row follows the commander, and the most
/// any row waits, so a long fleet still settles in a beat.
const ROW_TURN: f32 = 0.04;
const MOST_WAIT: f32 = 0.24;

impl Updates {
    /// Motion (A1): whether `request` is one of the page's own, still unanswered: its answer (a
    /// check's result, an update's progress) is a beat the page moves to.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request)
    }

    /// A request of ours that does something waits on the commander.
    fn pending(&self, ask: Ask) -> bool {
        self.asked.values().any(|asked| asked.ask == ask)
    }
}

impl State {
    fn ask_updates(&mut self, ask: Ask) {
        let command = match ask {
            Ask::Read => wire::Command::Status,
            Ask::Check => wire::Command::Check,
            Ask::Now => wire::Command::Now,
        };
        if let Some(id) = self.send(Command::Update(command)) {
            let updates = &mut self.settings.updates;
            updates.sent += 1;
            let order = updates.sent;
            updates.asked.insert(id, Asked { order, ask });
        } else if ask != Ask::Read {
            self.settings.updates.error = self.notice.take();
        }
    }

    /// Asks the commander where its updates are.
    pub fn read_updates(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        self.ask_updates(Ask::Read);
    }

    /// "Check now". Another press while one runs does nothing.
    pub fn check_updates(&mut self) {
        if self.settings.updates.pending(Ask::Check) {
            return;
        }
        self.settings.updates.error = None;
        self.ask_updates(Ask::Check);
    }

    /// "Update now": the commander applies the release once no turn runs, then the machines
    /// follow.
    pub fn update_now(&mut self) {
        if self.settings.updates.pending(Ask::Now) {
            return;
        }
        self.settings.updates.error = None;
        self.ask_updates(Ask::Now);
    }

    pub(crate) fn updates_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let updates = &mut self.settings.updates;
        let Some(asked) = updates.asked.remove(request) else {
            return;
        };
        match outcome {
            Ok(Reply::Release(wire::Reply::Status { status })) => {
                if asked.order >= updates.shown {
                    updates.shown = asked.order;
                    updates.status = Some(status.as_ref().clone());
                }
                if asked.ask != Ask::Read {
                    updates.error = None;
                }
            }
            Ok(_) => {}
            Err(error) => {
                updates.error = Some(match asked.ask {
                    Ask::Read => localized!(
                        language,
                        "Could not read the construct's updates: {}",
                        "No se pudieron leer las actualizaciones del constructo: {}",
                        error.message
                    ),
                    Ask::Check => localized!(
                        language,
                        "The check didn't finish: {}.",
                        "La comprobación no terminó: {}.",
                        error.message
                    ),
                    Ask::Now => localized!(
                        language,
                        "The update didn't start: {}.",
                        "La actualización no empezó: {}.",
                        error.message
                    ),
                });
            }
        }
    }
}

fn channel_name(th: &Theme, channel: &str) -> &'static str {
    match channel {
        "nightly" => th.tr("Nightly"),
        _ => th.tr("Stable"),
    }
}

/// The commander's line: its version as the title, where its update is under it, and the mark.
fn headline(s: &State, th: &Theme, status: Option<&Status>) -> (String, String, Option<(Lamp, String)>) {
    let Some(status) = status else {
        return (th.tr("Asking the construct").into(), String::new(), None);
    };
    let title = format!("FTLL {}", status.current);
    let channel = channel_name(th, &status.channel);
    let checked = status.checked.as_ref().map(|checked| {
        super::backups::when(s.language(), s.sidebar.clock.or(s.settings.clock), checked.at).to_lowercase()
    });
    let ready_line = |version: &str| {
        if !status.auto {
            localized!(
                th,
                "{version} is downloaded and checked. Update now puts it in place.",
                "{version} está descargada y verificada. Actualizar ahora la instala."
            )
        } else if status.window == "night" {
            localized!(
                th,
                "{version} is downloaded and checked. It goes in at 3:00, once no turn runs.",
                "{version} está descargada y verificada. Se instala a las 3:00, cuando no haya turnos."
            )
        } else {
            localized!(
                th,
                "{version} is downloaded and checked. It goes in once no turn runs.",
                "{version} está descargada y verificada. Se instala cuando no haya turnos."
            )
        }
    };
    let (line, mark) = match &status.phase {
        Phase::Checking => (String::new(), Some((Lamp::On, th.tr("Checking").to_owned()))),
        Phase::Downloading { version } => (
            localized!(
                th,
                "Downloading {version} from GitHub.",
                "Descargando {version} de GitHub."
            ),
            Some((Lamp::On, th.tr("Downloading").to_owned())),
        ),
        Phase::Ready { version } => (ready_line(version), None),
        Phase::Waiting {
            version,
            running,
            builds,
        } if *builds > 0 => (
            localized!(
                th,
                "FTLL {version} will install when work finishes. Turns {running} · Builds {builds}",
                "FTLL {version} se instalará cuando termine el trabajo. Turnos {running} · Compilaciones {builds}"
            ),
            Some((
                Lamp::On,
                localized!(
                    th,
                    "Waiting for work to finish",
                    "Esperando a que termine el trabajo"
                ),
            )),
        ),
        Phase::Waiting { version, running, .. } => (
            localized!(
                th,
                "{version} goes in when {running} running turns end.",
                "{version} se instala cuando terminen {running} turnos en curso."
            ),
            Some((Lamp::On, th.tr("Waiting for turns").to_owned())),
        ),
        Phase::Applying { version } => (
            localized!(
                th,
                "Putting {version} in place. The construct restarts, then the machines follow.",
                "Instalando {version}. El constructo se reinicia y luego los equipos."
            ),
            Some((Lamp::On, th.tr("Updating").to_owned())),
        ),
        Phase::Idle | Phase::Failed { .. } => match (&status.available, checked) {
            (Some(available), _) => (
                localized!(
                    th,
                    "{} is out on {channel}.",
                    "{} está disponible en {channel}.",
                    available.version
                ),
                None,
            ),
            (None, Some(checked)) if status.checked.as_ref().is_some_and(|check| check.error.is_some()) => (
                localized!(
                    th,
                    "Couldn’t check {channel} {checked}.",
                    "No se pudo comprobar {channel} {checked}."
                ),
                None,
            ),
            (None, Some(checked)) => (
                localized!(
                    th,
                    "Up to date on {channel}. Checked {checked}.",
                    "Al día en {channel}. Comprobado {checked}."
                ),
                None,
            ),
            (None, None) => (
                localized!(
                    th,
                    "Follows {channel}. Not checked yet.",
                    "Sigue {channel}. Aún sin comprobar."
                ),
                None,
            ),
        },
    };
    (title, line, mark)
}

/// "Update now" when a release is out and this commander can put it in place, else "Check now";
/// what replaced it while either runs.
fn control(th: &Theme, updates: &Updates) -> El {
    let status = updates.status.as_ref();
    let busy = |label: &str| {
        row()
            .h(32.0)
            .center_y()
            .gap(10.)
            .child(parts::lamp(th, Lamp::On, 7.))
            .child(
                text::para(th, label, brand::geist(13., 400., 20.))
                    .color(th.ink2)
                    .shrink(),
            )
    };
    let applying = status.is_some_and(|status| matches!(status.phase, Phase::Applying { .. }));
    let (form, child) = if updates.pending(Ask::Now) || applying {
        ("updating", busy(th.tr("Updating")))
    } else if updates.pending(Ask::Check) {
        ("checking", busy(th.tr("Checking")))
    } else if status.is_some_and(|status| status.available.is_some() && status.unsupported.is_none()) {
        (
            "now",
            theme::button(th, "update-now", th.tr("Update now"), Tone::Primary)
                .on_press(|s: &mut State| s.update_now()),
        )
    } else {
        (
            "check",
            theme::button(th, "update-check", th.tr("Check now"), Tone::Secondary)
                .on_press(|s: &mut State| s.check_updates()),
        )
    };
    motion::words(th, row().key(format!("update-control.{form}")).child(child))
}

/// One machine's version and whether it follows the commander's.
///
/// Motion (A1): as the machines follow the commander, each takes its turn down the list (`turn`
/// seconds): its state and version change as words then, not all at once.
fn machine_row(s: &State, th: &Theme, current: &str, machine: &MachineVersion, turn: f32) -> El {
    let in_turn = |key: String, words: El| {
        let words = motion::words(th, words);
        if turn > 0.0 {
            motion::screen(row().key(key).child(words)).enter_delay(turn)
        } else {
            words
        }
    };
    let id = &machine.machine;
    let host = crate::machines::machine(s, id);
    let art = if crate::machines::home(s) == Some(id) {
        brand::construct(th, 34.)
    } else {
        host.map_or(MachineIcon::Terminal, |m| {
            crate::machines::view::machine_icon(s, m)
        })
        .icon(34.)
    };
    let display = host.map_or(machine.name.as_str(), |m| m.machine.display_name());
    let (mark, label) = if !machine.online {
        (Lamp::Offline, th.tr("Offline").to_owned())
    } else if machine.error.is_some() {
        (Lamp::Fault, th.tr("Didn't update").to_owned())
    } else if machine.updating {
        (
            Lamp::On,
            localized!(th, "Updating to {current}", "Actualizando a {current}"),
        )
    } else if machine.version.as_deref() == Some(current) {
        (Lamp::Live, th.tr("Up to date").to_owned())
    } else if host
        .and_then(|m| m.host.as_ref())
        .is_some_and(|h| h.builds_running > 0)
    {
        (
            Lamp::Off,
            localized!(th, "Finishing a build", "Terminando una compilación"),
        )
    } else {
        (Lamp::Off, th.tr("Follows the construct").to_owned())
    };
    let mut name = col().w(190.).shrink().gap(2.0).child(
        text::para(th, display, brand::geist(14., 500., 21.))
            .color(th.ink)
            .wrap_anywhere(),
    );
    if let Some(error) = &machine.error {
        name = name.child(text::para(th, error, text::UI).color(th.ink3));
    }
    motion::enter(
        row()
            .key(format!("update-machine-{}", machine.machine))
            .w_full()
            .border_sides(theme::glass::TOP, th.line)
            .min_h(55.)
            .py(8.)
            .gap(10.)
            .center_y()
            .child(art.key(format!("update-machine-art-{id}")))
            .child(name)
            .child(
                row()
                    .key(format!("update-machine-{id}-version"))
                    .grow(1.)
                    .min_w(0.)
                    .child({
                        let version = machine.version.as_deref().unwrap_or("?");
                        in_turn(
                            format!("update-machine-{id}-version.{version}"),
                            text::para(th, version, brand::CODE)
                                .wrap_anywhere()
                                .shrink()
                                .key(format!("update-machine-{id}-version.{version}.words"))
                                .color(th.ink2),
                        )
                    }),
            )
            .child(
                row()
                    .key(format!("update-machine-{id}-state"))
                    .shrink()
                    .justify_end()
                    .child(in_turn(
                        format!("update-machine-{id}-state.{label}"),
                        row()
                            .key(format!("update-machine-{id}-state.{label}.words"))
                            .gap(10.)
                            .center_y()
                            .child(parts::lamp(th, mark, 7.))
                            .child(
                                text::para(th, &label, brand::geist(13., 400., 20.))
                                    .color(th.ink2)
                                    .shrink(),
                            ),
                    )),
            ),
    )
}

/// The same controls as search. A changed value keeps its reset and saving state.
fn preferences(s: &State, th: &Theme) -> El {
    let rows = settings::on_page(Page::Updates).map(|def| {
        let (title, about) = match def.key {
            "updates.channel" => (
                localized!(th, "Release channel", "Canal de versiones"),
                localized!(
                    th,
                    "Nightly includes the latest changes and can be less stable.",
                    "Nightly incluye los últimos cambios y puede ser menos estable."
                ),
            ),
            "updates.auto" => {
                let name = crate::connection::commander(s);
                (
                    localized!(th, "Automatic updates", "Actualizaciones automáticas"),
                    localized!(
                        th,
                        "Let {name} install new releases when no agents are running.",
                        "Permitir que {name} instale nuevas versiones cuando no haya agentes en ejecución."
                    ),
                )
            }
            "updates.window" => (
                localized!(th, "Install updates", "Instalar actualizaciones"),
                localized!(
                    th,
                    "At 3 AM, FTLL waits for any running work to finish.",
                    "A las 3:00, FTLL espera a que termine el trabajo en curso."
                ),
            ),
            _ => (th.tr(def.title).to_owned(), th.tr(def.about).to_owned()),
        };
        let source = super::saving(s, def.key, &Level::Global)
            || super::resolved(s, def.key).is_none_or(|r| r.from.is_some());
        row()
            .key(format!("setting-{}", def.key))
            .w_full()
            .gap(12.)
            .py(18.)
            .center_y()
            .flex_wrap()
            .border_sides(theme::glass::TOP, th.line)
            .child(
                col()
                    .grow(1.)
                    .min_w(180.)
                    .gap(4.)
                    .child(text::para(th, title, brand::geist(15., 500., 23.)).color(th.ink))
                    .child(text::para(th, about, brand::geist(14., 400., 21.)).color(th.ink2))
                    .children(source.then(|| super::view::source(s, th, def))),
            )
            .child(super::view::control(s, th, def).0)
    });
    col().key("update-preferences").w_full().children(rows)
}

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let updates = &s.settings.updates;
    let status = updates.status.as_ref();
    let mut out = Vec::new();
    // Motion (A1): a failure unfolds into the page and folds away once it's gone.
    if let Some(error) = &updates.error {
        out.push(motion::unfold(super::view::failure(th, "updates-error", error)));
    }
    if let Some(Phase::Failed { error }) = status.map(|status| &status.phase)
        && updates.error.is_none()
    {
        out.push(motion::unfold(super::view::failure(
            th,
            "updates-failed",
            &localized!(
                th,
                "The last update failed: {error}.",
                "La última actualización falló: {error}."
            ),
        )));
    }
    let (title, line, mark) = headline(s, th, status);
    let control = match mark {
        // Motion (A1): a phase's state (Checking, Downloading, Waiting for turns) changes as words.
        Some((mark, label)) if !updates.pending(Ask::Now) && !updates.pending(Ask::Check) => motion::words(
            th,
            row()
                .key(format!("update-control.state.{label}"))
                .h(32.0)
                .center_y()
                .gap(10.)
                .child(parts::lamp(th, mark, 7.))
                .child(
                    text::para(th, &label, brand::geist(13., 400., 20.))
                        .color(th.ink2)
                        .shrink(),
                ),
        ),
        _ => control(th, updates),
    };
    // Motion (A1): its version and where its update is change as words: checking, up to date or a
    // new version, downloading, ready, waiting for turns, applying, the new version.
    let detail = if line.is_empty() {
        title
    } else {
        format!("{title} · {line}")
    };
    out.insert(
        0,
        row()
            .key("update-commander")
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(6.)
                    .child(text::line(th, th.tr("Updates"), brand::PAGE_TITLE).color(th.ink))
                    .child(motion::words(
                        th,
                        text::para(th, &detail, brand::geist(15., 400., 23.))
                            .key(format!("update-commander-line.{detail}"))
                            .color(th.ink2)
                            .wrap_anywhere(),
                    )),
            )
            .child(control),
    );
    if let Some(reason) = status.and_then(|status| status.unsupported.as_ref()) {
        out.push(motion::unfold(
            col()
                .key("update-unsupported")
                .w_full()
                .px(space::X5)
                .pb(space::X4)
                .child(text::para(th, reason, text::UI).color(th.ink3)),
        ));
    }

    if let Some(available) = status.and_then(|status| status.available.as_ref()) {
        let heading = localized!(th, "What's new in {}", "Novedades de {}", available.version);
        let notes = if available.notes.trim().is_empty() {
            text::para(th, th.tr("This release has no notes."), text::UI).color(th.ink3)
        } else {
            crate::thread::markdown::view(th, &available.notes, false, None)
        };
        // Motion (A1): a newer release's notes unfold in as it's found, and fold away once in place.
        out.push(motion::unfold(card(
            th,
            &heading,
            vec![
                col()
                    .key(format!("update-notes-{}", available.tag))
                    .w_full()
                    .px(space::X5)
                    .py(space::X4)
                    .gap(space::X2)
                    .child(text::line(th, &available.tag, text::CODE).color(th.ink3))
                    .child(notes),
            ],
        )));
    }
    out.push(preferences(s, th));
    if let Some(status) = status {
        let rows = status.machines.iter().enumerate().map(|(n, machine)| {
            machine_row(
                s,
                th,
                &status.current,
                machine,
                (n as f32 * ROW_TURN).min(MOST_WAIT),
            )
        });
        let heading = col()
            .w_full()
            .gap(4.)
            .child(
                text::line(
                    th,
                    localized!(th, "Fleet versions", "Versiones de la flota"),
                    brand::geist(18., 520., 27.),
                )
                .color(th.ink),
            )
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Workers use the same FTLL version as your construct.",
                        "Los equipos de trabajo usan la misma versión de FTLL que tu constructo."
                    ),
                    brand::geist(14., 400., 21.),
                )
                .color(th.ink2),
            );
        let mut list = col().w_full();
        if !status
            .machines
            .iter()
            .any(|m| Some(&m.machine) == crate::machines::home(s))
        {
            list = list.child(
                row()
                    .key("updates-home")
                    .w_full()
                    .min_h(55.)
                    .center_y()
                    .gap(10.)
                    .border_sides(theme::glass::TOP, th.line)
                    .child(brand::construct(th, 34.))
                    .child(
                        text::para(th, crate::connection::commander(s), brand::geist(14., 500., 21.))
                            .color(th.ink)
                            .w(190.)
                            .shrink(),
                    )
                    .child(
                        text::para(th, &status.current, brand::CODE)
                            .color(th.ink2)
                            .wrap_anywhere()
                            .shrink(),
                    ),
            );
        }
        out.push(
            col()
                .key("update-fleet")
                .w_full()
                .gap(20.)
                .child(heading)
                .child(list.children(rows)),
        );
    }
    out
}
