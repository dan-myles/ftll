//! A review pins the version the user saw. Only a matching rollout supplies
//! progress, retry attempts and logs. Closing the sheet never stops a rollout.

use super::*;
use crate::{machines, theme::icon};
use wire::{Fleet, Participant, Progress, Target};

pub(crate) struct Review {
    version: String,
    selected: Option<Target>,
    pub(super) request: Option<RequestId>,
    pub(super) logs: Option<Vec<wire::Transition>>,
}

fn progressing(fleet: &Fleet) -> bool {
    // A failed Construct leaves queued followers blocked until the user retries.
    !fleet
        .participants
        .iter()
        .any(|p| p.target == Target::Construct && failed(p))
        && fleet.participants.iter().any(active)
}

pub(super) fn visible(s: &State) -> bool {
    s.sidebar.settings && s.settings.page == Page::Updates && !s.settings.searching()
}

fn active(p: &Participant) -> bool {
    matches!(
        p.progress,
        Progress::Queued | Progress::Waiting { .. } | Progress::Downloading { .. } | Progress::Restarting
    )
}

fn failed(p: &Participant) -> bool {
    matches!(p.progress, Progress::Failed { .. })
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) {
    const WAKE: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"updfleet"));
    let visible = visible(s);
    let u = &mut s.settings.updates;
    if !visible {
        u.review = None;
    }
    let moving = u.status.as_ref().is_some_and(|st| {
        matches!(
            st.phase,
            Phase::Checking | Phase::Downloading { .. } | Phase::Waiting { .. } | Phase::Applying { .. }
        ) || st.machines.iter().any(|m| m.updating)
            || st.fleet.as_ref().is_some_and(|f| {
                progressing(f)
                    || (u.review.is_some()
                        && f.participants
                            .iter()
                            .any(|p| p.progress == Progress::AwaitingConsent))
            })
    });
    if !visible
        || !moving
        || s.outbox.is_none()
        || !u.asked.is_empty()
        || !matches!(s.store.connection, ftll_client::Connection::Connected { .. })
    {
        if u.next_poll.take().is_some() {
            tx.cancel_wake(WAKE);
        }
        return;
    }
    let due = *u.next_poll.get_or_insert(now + 1.);
    if now >= due {
        u.next_poll = None;
        s.read_updates();
    } else {
        tx.wake_at_key(WAKE, due);
    }
}

fn ours(s: &State, target: &Target) -> bool {
    matches!(target, Target::Client { device } if machines::fleet(s).and_then(|f| f.you.as_ref()) == Some(device))
}

pub(super) fn this_app<'a>(s: &State, status: &'a Status) -> Option<&'a str> {
    status
        .clients
        .iter()
        .find(|p| ours(s, &p.target))?
        .current
        .as_deref()
}

fn version(st: &Status) -> &str {
    if let Some(fleet) = &st.fleet
        && fleet
            .participants
            .iter()
            .any(|p| failed(p) || active(p) || p.progress == Progress::AwaitingConsent)
    {
        return &fleet.version;
    }
    st.available
        .as_ref()
        .map_or(&st.current, |release| &release.version)
}

fn busy(s: &State, id: &ftll_protocol::MachineId) -> Option<Progress> {
    let m = machines::machine(s, id)?;
    let threads = m.machine.load.map_or(0, |l| l.running_threads);
    let builds = m.host.as_ref().map_or(0, |h| h.builds_running);
    (threads > 0 || builds > 0).then_some(Progress::Waiting { threads, builds })
}

/// Preview follows the Construct's target list. Once accepted, render the
/// durable roster, including machines between disconnect and registration.
fn roster(s: &State, st: &Status) -> Fleet {
    let version = version(st);
    if let Some(live) = st.fleet.as_ref().filter(|f| f.version == version) {
        return live.clone();
    }
    let home = machines::home(s);
    let current = |v: Option<&str>| {
        if v == Some(version) {
            Progress::Current
        } else {
            Progress::Queued
        }
    };
    let mut participants = vec![Participant {
        target: Target::Construct,
        current: Some(st.current.clone()),
        name: crate::connection::commander(s),
        progress: if st.current == version {
            Progress::Current
        } else {
            home.and_then(|id| busy(s, id)).unwrap_or(Progress::Queued)
        },
        attempt: 1,
    }];
    for m in st.machines.iter().filter(|m| Some(&m.machine) != home) {
        let progress = if !m.online {
            Progress::Offline
        } else if let Some(reason) = &m.error {
            Progress::Failed {
                reason: reason.clone(),
            }
        } else if m.updating {
            Progress::Downloading { percent: None }
        } else if m.version.as_deref() != Some(version) {
            busy(s, &m.machine).unwrap_or(Progress::Queued)
        } else {
            Progress::Current
        };
        participants.push(Participant {
            target: Target::Satellite {
                machine: m.machine.clone(),
            },
            name: m.name.clone(),
            current: m.version.clone(),
            progress,
            attempt: 1,
        });
    }
    participants.extend(st.clients.iter().cloned().map(|mut app| {
        app.progress = current(app.current.as_deref());
        app
    }));
    Fleet {
        version: version.to_owned(),
        participants,
    }
}

impl State {
    pub(crate) fn review_updates(&mut self) {
        let u = &mut self.settings.updates;
        let Some(status) = &u.status else { return };
        u.review = Some(Review {
            version: version(status).into(),
            selected: None,
            request: None,
            logs: None,
        });
    }

    fn run_fleet_command(&mut self, command: wire::Command) {
        let updates = &mut self.settings.updates;
        let Some(review) = &mut updates.review else { return };
        if updates
            .asked
            .values()
            .any(|asked| matches!(asked.ask, Ask::Fleet | Ask::Logs))
        {
            return;
        }
        if updates
            .status
            .as_ref()
            .is_none_or(|st| version(st) != review.version)
        {
            return;
        }
        let asking = match &command {
            wire::Command::Logs { version, target } if *version == review.version => {
                review.selected = Some(target.clone());
                Ask::Logs
            }
            wire::Command::Fleet { version } | wire::Command::Retry { version, .. }
                if *version == review.version =>
            {
                Ask::Fleet
            }
            _ => return,
        };
        review.logs = None;
        updates.error = None;
        let id = self.issue_update(asking, command);
        if let Some(review) = &mut self.settings.updates.review {
            review.request = id;
        }
    }
}

fn primary(th: &Theme, label: String) -> El {
    theme::button(th, "update-review", &label, Tone::Primary).on_press(State::review_updates)
}

fn notice(th: &Theme, title: String, detail: String, action: Option<El>) -> El {
    motion::unfold(
        row()
            .key("updates-notice")
            .w_full()
            .min_h(88.)
            .center_y()
            .px(18.)
            .py(12.)
            .gap(15.)
            .fill(th.raised)
            .border(1., th.line_strong)
            .radius(theme::radius::PATCH)
            .child(icon::icon(&icon::DOWNLOAD, th.ink2))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(4.)
                    .child(motion::words(
                        th,
                        text::para(th, &title, brand::geist(15., 530., 23.))
                            .key(format!("notice-{title}"))
                            .color(th.ink),
                    ))
                    .child(
                        text::para(th, detail, brand::geist(14., 430., 21.))
                            .color(th.ink2)
                            .wrap_anywhere(),
                    ),
            )
            .children(action),
    )
}

pub(super) fn banner(s: &State, th: &Theme, status: &Status) -> Option<El> {
    let construct = &status.current;
    let name = crate::connection::commander(s);
    if let Some(version) = &s.app_update.preparing {
        return Some(notice(
            th,
            localized!(th, "Downloading FTLL {version}", "Descargando FTLL {version}"),
            localized!(th, "Your threads keep running.", "Tus hilos siguen en ejecución."),
            None,
        ));
    }
    if let Some(version) = &s.store.app_upgrade {
        let (title, action) = if s.app_update.installing {
            (
                localized!(th, "Restarting this app…", "Reiniciando esta aplicación…"),
                None,
            )
        } else {
            (
                localized!(th, "FTLL {version} is ready", "FTLL {version} está listo"),
                Some(
                    theme::button(th, "updates-restart", th.tr("Restart"), Tone::Primary)
                        .on_press(State::update_app),
                ),
            )
        };
        return Some(notice(
            th,
            title,
            s.app_update.release_error.clone().unwrap_or_else(|| {
                localized!(
                    th,
                    "Only this app needs to restart.",
                    "Solo se reiniciará esta aplicación."
                )
            }),
            action,
        ));
    }
    if let Some(fleet) = &status.fleet
        && fleet.version == version(status)
        && let Some(first) = fleet.participants.iter().find(|p| failed(p))
    {
        let host = &first.name;
        let ready = fleet
            .participants
            .iter()
            .filter(|p| p.progress == Progress::Current)
            .count();
        let count = fleet.participants.len();
        let goal = &fleet.version;
        return Some(notice(
            th,
            localized!(th, "{host} couldn’t update", "{host} no pudo actualizarse"),
            localized!(
                th,
                "{ready} of {count} machines are on {goal}.",
                "{ready} de {count} equipos usan {goal}."
            ),
            Some(primary(
                th,
                localized!(th, "Review update", "Revisar actualización"),
            )),
        ));
    }
    if let Some(fleet) = &status.fleet
        && progressing(fleet)
    {
        return Some(notice(
            th,
            localized!(th, "Updating machines", "Actualizando equipos"),
            localized!(
                th,
                "You can close this window. Updates will continue in the background.",
                "Puedes cerrar esta ventana. Las actualizaciones continuarán en segundo plano."
            ),
            Some(primary(th, localized!(th, "View progress", "Ver progreso"))),
        ));
    }
    let app = this_app(s, status)?;
    if status.available.is_some() && status.unsupported.is_none() && app == construct {
        let target = version(status);
        return Some(notice(
            th,
            localized!(th, "FTLL {target} is available", "FTLL {target} está disponible"),
            localized!(
                th,
                "Review the machines that will update with {name}.",
                "Revisa los equipos que se actualizarán con {name}."
            ),
            Some(primary(
                th,
                localized!(th, "Review update", "Revisar actualización"),
            )),
        ));
    }
    match ftll_client::app_update::compare(app, construct)? {
        std::cmp::Ordering::Less => {
            let version = construct.clone();
            let bundled = s.app_update.bundled.is_some();
            let detail = if !bundled {
                localized!(
                    th,
                    "Install FTLL {version} from GitHub to match your construct.",
                    "Instala FTLL {version} desde GitHub para usar tu constructo."
                )
            } else {
                localized!(
                    th,
                    "Keep working while the update downloads. Only this app needs to restart.",
                    "Puedes seguir trabajando durante la descarga. Solo se reiniciará esta aplicación."
                )
            };
            Some(notice(
                th,
                localized!(
                    th,
                    "Your Construct is on {version}. Update this app.",
                    "Tu constructo usa {version}. Actualiza esta aplicación."
                ),
                s.app_update.release_error.clone().unwrap_or(detail),
                bundled.then(|| {
                    theme::button(th, "updates-download", th.tr("Update"), Tone::Primary)
                        .on_press(move |s: &mut State| s.prepare_app(version.clone()))
                }),
            ))
        }
        std::cmp::Ordering::Greater => {
            let target = version(status);
            let count = status
                .machines
                .iter()
                .filter(|m| Some(&m.machine) != machines::home(s))
                .count();
            let location = machines::home(s)
                .map(|id| {
                    let host = machines::name_of(s, id);
                    localized!(th, " on {host}", " en {host}")
                })
                .unwrap_or_default();
            let (detail, action) = if target != construct && status.unsupported.is_none() {
                (
                    localized!(
                        th,
                        "{name} runs {construct}{location}. Update {name} and its satellites ({count}) to {target}.",
                        "{name} usa {construct}{location}. Actualízalo y actualiza sus satélites ({count}) a {target}."
                    ),
                    Some(primary(
                        th,
                        localized!(th, "Update the Construct", "Actualizar el constructo"),
                    )),
                )
            } else {
                (
                    localized!(
                        th,
                        "{name} runs {construct}. Check its release channel for an update.",
                        "{name} usa {construct}. Busca una actualización en su canal."
                    ),
                    None,
                )
            };
            Some(notice(
                th,
                localized!(
                    th,
                    "This app is newer than your Construct.",
                    "Esta aplicación es más reciente que tu constructo."
                ),
                detail,
                action,
            ))
        }
        _ => None,
    }
}

fn names(s: &State, th: &Theme, p: &Participant) -> (String, String) {
    let role = match &p.target {
        Target::Construct => {
            let label = localized!(th, "{} · Construct", "{} · Constructo", p.name);
            let host = machines::home(s)
                .map(|id| machines::name_of(s, id))
                .unwrap_or_else(|| p.name.clone());
            return (host, label);
        }
        Target::Satellite { .. } => th.tr("Satellite"),
        Target::Client { .. } if ours(s, &p.target) => th.tr("This app"),
        Target::Client { .. } => th.tr("Client"),
    };
    (p.name.clone(), role.to_owned())
}

fn key(target: &Target) -> String {
    match target {
        Target::Construct => "construct".into(),
        Target::Satellite { machine } => format!("satellite-{machine}"),
        Target::Client { device } => format!("app-{device}"),
    }
}

fn state(th: &Theme, progress: &Progress) -> (Lamp, String) {
    match progress {
        Progress::Current => (Lamp::Live, localized!(th, "Current", "Al día")),
        Progress::Queued => (Lamp::Off, localized!(th, "Queued", "En cola")),
        Progress::Offline => (Lamp::Offline, th.tr("Offline").into()),
        Progress::Restarting => (Lamp::On, localized!(th, "Restarting", "Reiniciando")),
        Progress::Downloading { percent } => {
            let mut line = th.tr("Downloading").to_owned();
            if let Some(n) = percent {
                line.push_str(&format!(" {n}%"));
            }
            (Lamp::On, line)
        }
        Progress::AwaitingConsent => (
            Lamp::Signal,
            localized!(th, "Ready to restart", "Listo para reiniciar"),
        ),
        Progress::Waiting { threads, builds } => {
            let mut work = Vec::new();
            if *threads == 1 {
                work.push(localized!(th, "1 thread", "1 hilo"));
            }
            if *threads > 1 {
                work.push(localized!(th, "{threads} threads", "{threads} hilos"));
            }
            if *builds == 1 {
                work.push(localized!(th, "1 build", "1 compilación"));
            }
            if *builds > 1 {
                work.push(localized!(th, "{builds} builds", "{builds} compilaciones"));
            }
            (
                Lamp::Off,
                localized!(th, "Waiting for idle · {}", "En espera · {}", work.join(" · ")),
            )
        }
        Progress::Failed { .. } => (Lamp::Fault, th.tr("Failed").into()),
    }
}

fn status_cell(s: &State, th: &Theme, p: &Participant, live: bool, detail: bool) -> El {
    let (lamp, mut label) = state(th, &p.progress);
    if !live
        && !detail
        && let Progress::Waiting { threads, builds: 0 } = p.progress
    {
        label = if threads == 1 {
            localized!(th, "1 thread running", "1 hilo en ejecución")
        } else {
            localized!(th, "{threads} threads running", "{threads} hilos en ejecución")
        };
    }
    if !live && p.progress == Progress::Queued {
        label = if !detail {
            localized!(th, "Update available", "Actualización disponible")
        } else {
            match p.target {
                Target::Construct => th.tr("Ready").to_owned(),
                Target::Satellite { .. } => {
                    localized!(th, "After {}", "Después de {}", crate::connection::commander(s))
                }
                Target::Client { .. } => localized!(th, "After satellites", "Después de los satélites"),
            }
        };
    }
    if live
        && p.progress == Progress::Queued
        && matches!(p.target, Target::Client { .. })
        && s.settings
            .updates
            .status
            .as_ref()
            .and_then(|st| st.fleet.as_ref())
            .is_some_and(|f| {
                f.participants
                    .iter()
                    .any(|row| matches!(row.target, Target::Satellite { .. }) && active(row))
            })
    {
        label = localized!(th, "Waiting for satellites", "Esperando a los satélites");
    }
    motion::words(
        th,
        row()
            .key(format!("update-{}-{detail}-{label}", key(&p.target)))
            .center_y()
            .gap(9.)
            .shrink()
            .child(parts::lamp(th, lamp, 6.))
            .child(
                text::para(th, label, brand::geist(13., 430., 20.))
                    .color(th.ink2)
                    .shrink(),
            ),
    )
}

pub(super) fn list(s: &State, th: &Theme, status: &Status) -> El {
    let fleet = roster(s, status);
    let live = status.fleet.as_ref().is_some_and(|f| f.version == fleet.version);
    let name = crate::connection::commander(s);
    let detail = if live && fleet.participants.iter().any(failed) {
        localized!(
            th,
            "Review the failed update and retry just that machine.",
            "Revisa la actualización fallida y vuelve a intentarlo solo en ese equipo."
        )
    } else if fleet.version != status.current {
        localized!(
            th,
            "{name} updates first. Satellites follow when idle. This app reconnects automatically.",
            "{name} se actualiza primero y luego los satélites libres. Esta aplicación se volverá a conectar."
        )
    } else {
        localized!(
            th,
            "Review versions and update connected machines together.",
            "Revisa las versiones y actualiza los equipos conectados a la vez."
        )
    };
    let heading = row()
        .w_full()
        .center_y()
        .gap(12.)
        .min_h(52.)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Fleet versions", "Versiones de la flota"),
                        brand::geist(18., 490., 27.),
                    )
                    .color(th.ink),
                )
                .child(text::para(th, detail, brand::geist(14., 430., 21.)).color(th.ink2)),
        )
        .child(
            theme::button(
                th,
                "update-all-machines",
                &localized!(th, "View all machines", "Ver todos los equipos"),
                Tone::Secondary,
            )
            .on_press(State::review_updates),
        );
    let rows = fleet.participants.iter().enumerate().map(|(n, p)| {
        let (name, role) = names(s, th, p);
        let version = p.current.as_deref().unwrap_or("?");
        let id = key(&p.target);
        motion::screen(
            row()
                .key(format!("update-machine-{id}"))
                .w_full()
                .min_h(46.)
                .border_sides(theme::glass::TOP, th.line)
                .center_y()
                .gap(11.)
                .py(6.)
                .child(
                    text::para(th, name, brand::geist(14., 510., 21.))
                        .w(128.)
                        .shrink()
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .child(
                    text::para(th, role, brand::geist(13., 430., 20.))
                        .w(180.)
                        .shrink()
                        .color(th.ink2)
                        .wrap_anywhere(),
                )
                .child(
                    col().grow(1.).shrink().min_w(0.).child(motion::words(
                        th,
                        text::para(th, version, brand::mono(13., 420., 19.))
                            .key(format!("update-{id}-{version}"))
                            .color(th.ink2)
                            .wrap_anywhere(),
                    )),
                )
                .child(status_cell(s, th, p, live, false)),
        )
        .enter_delay(if th.reduced_motion {
            0.
        } else {
            (n as f32 * ROW_TURN).min(MOST_WAIT)
        })
    });
    col()
        .key("update-fleet")
        .w_full()
        .gap(20.)
        .child(heading)
        .child(col().w_full().children(rows))
}

fn table_row(
    s: &State,
    th: &Theme,
    st: &Status,
    fleet: &Fleet,
    p: &Participant,
    live: bool,
    width: f32,
) -> El {
    let (name, role) = names(s, th, p);
    let id = key(&p.target);
    let current = p.current.as_deref().unwrap_or("?");
    let version = &fleet.version;
    let arrow = current != version && !matches!(p.progress, Progress::Current);
    let mut status = row()
        .grow(1.)
        .shrink()
        .center_y()
        .gap(9.)
        .flex_wrap()
        .child(status_cell(s, th, p, live, true));
    let u = &s.settings.updates;
    if live && failed(p) && !u.pending(Ask::Fleet) && !u.pending(Ask::Logs) {
        let command = wire::Command::Retry {
            version: version.clone(),
            target: p.target.clone(),
            attempt: p.attempt,
        };
        status = status.child(
            theme::button(th, &format!("update-retry-{id}"), th.tr("Retry"), Tone::Secondary)
                .on_press(move |s: &mut State| s.run_fleet_command(command.clone())),
        );
    }
    let channel = &st.channel;
    row()
        .key(format!("review-{id}"))
        .min_h(64.)
        .w_full()
        .center_y()
        .py(8.)
        .border_sides(theme::glass::TOP, th.line)
        .child(
            col()
                .w(width * 256. / 786.)
                .gap(1.)
                .pr(9.)
                .child(
                    text::para(th, name, brand::geist(14., 520., 21.))
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .child(
                    text::para(th, role, brand::geist(13., 430., 20.))
                        .color(th.ink2)
                        .wrap_anywhere(),
                ),
        )
        .child(
            row()
                .w(width * 190. / 786.)
                .pr(9.)
                .gap(9.)
                .center_y()
                .flex_wrap()
                .child(
                    text::para(th, current, brand::mono(13., 420., 19.))
                        .color(th.ink2)
                        .wrap_anywhere()
                        .shrink(),
                )
                .children(arrow.then(|| {
                    text::para(th, format!("→ {version}"), brand::mono(13., 420., 19.))
                        .color(th.ink)
                        .wrap_anywhere()
                        .shrink()
                })),
        )
        .child(
            text::para(th, channel_name(th, channel), brand::geist(14., 430., 21.))
                .color(th.ink2)
                .w(width * 118. / 786.),
        )
        .child(status)
}

fn failure(s: &State, th: &Theme, fleet: &Fleet, p: &Participant, review: &Review) -> El {
    let Progress::Failed { reason } = &p.progress else {
        return col();
    };
    let name = &p.name;
    let id = key(&p.target);
    let selected = review.selected.as_ref() == Some(&p.target);
    let command = wire::Command::Logs {
        version: fleet.version.clone(),
        target: p.target.clone(),
    };
    let logs = review.logs.as_ref().filter(|_| selected);
    let detail = col()
        .grow(1.)
        .min_w(0.)
        .gap(3.)
        .child(
            text::para(
                th,
                localized!(th, "{name} couldn’t update", "No se pudo actualizar {name}"),
                brand::geist(14., 530., 21.),
            )
            .color(th.ink),
        )
        .child(
            text::para(th, reason, brand::geist(14., 430., 21.))
                .wrap_anywhere()
                .color(th.ink2),
        );
    let action = theme::button(
        th,
        &format!("update-logs-{id}"),
        &localized!(th, "View logs", "Ver registros"),
        Tone::Secondary,
    )
    .on_press(move |s: &mut State| s.run_fleet_command(command.clone()));
    col()
        .w_full()
        .gap(10.)
        .child(
            row()
                .w_full()
                .gap(12.)
                .center_y()
                .child(detail)
                .children((logs.is_none() && !s.settings.updates.pending(Ask::Logs)).then_some(action)),
        )
        .children(logs.map(|entries| {
            let lines = entries.iter().map(|e| {
                let when =
                    super::super::backups::when(s.language(), s.sidebar.clock.or(s.settings.clock), e.at);
                let line = if let Progress::Failed { reason } = &e.progress {
                    reason.clone()
                } else {
                    state(th, &e.progress).1
                };
                text::para(th, format!("{when} · #{} · {line}", e.attempt), brand::CODE)
                    .color(th.ink2)
                    .wrap_anywhere()
            });
            motion::unfold(col().key("update-log").gap(4.).w_full().children(lines))
        }))
}

pub(crate) fn sheet(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let u = &s.settings.updates;
    let review = u.review.as_ref()?;
    let st = u.status.as_ref()?;
    let fleet = roster(s, st);
    let version = &fleet.version;
    let live = st.fleet.as_ref().is_some_and(|f| f.version == *version);
    let changed = review.version != *version;
    let rows = &fleet.participants;
    let total = rows.len();
    let current = rows.iter().filter(|p| p.progress == Progress::Current).count();
    let count = total - current;
    let failures = rows.iter().filter(|p| failed(p)).count();
    let moving = live && progressing(&fleet);
    let title = if changed {
        localized!(
            th,
            "The available release changed",
            "La versión disponible ha cambiado"
        )
    } else if failures == 1 {
        localized!(th, "One machine needs attention", "Un equipo requiere atención")
    } else if failures > 1 {
        localized!(
            th,
            "{failures} machines need attention",
            "{failures} equipos requieren atención"
        )
    } else if moving {
        localized!(th, "Updating machines", "Actualizando equipos")
    } else if live || count == 0 {
        localized!(th, "Fleet versions", "Versiones de la flota")
    } else {
        localized!(th, "Update all machines", "Actualizar todos los equipos")
    };
    let subtitle = if changed {
        localized!(
            th,
            "Close this sheet and review the new version before updating.",
            "Cierra esta ventana y revisa la nueva versión antes de actualizar."
        )
    } else if failures == 1
        && let Some(p) = rows.iter().find(|p| failed(p))
    {
        let name = &p.name;
        localized!(
            th,
            "{current} of {total} machines are on {version}. Retry {name} separately.",
            "{current} de {total} equipos usan {version}. Vuelve a intentarlo en {name}."
        )
    } else if moving {
        localized!(
            th,
            "You can close this window. Updates will continue in the background.",
            "Puedes cerrar esta ventana. Las actualizaciones continuarán en segundo plano."
        )
    } else if live || count == 0 {
        localized!(
            th,
            "{current} of {total} machines are on {version}.",
            "{current} de {total} equipos usan {version}."
        )
    } else if this_app(s, st) == Some(version) {
        localized!(
            th,
            "{count} updates available. This Mac is already on {version}.",
            "{count} actualizaciones disponibles. Este Mac ya tiene {version}."
        )
    } else {
        localized!(
            th,
            "Update {count} machines to FTLL {version}.",
            "Actualizar {count} equipos a FTLL {version}."
        )
    };
    let width = (window.0 - 104.).clamp(180., 786.);
    let heading = row().w_full().center_y().min_h(39.).children(
        [
            (th.tr("Machine"), 256.),
            (th.tr("Version"), 190.),
            (th.tr("Channel"), 118.),
            (th.tr("Status"), 222.),
        ]
        .map(|(label, w)| {
            text::para(th, label, brand::geist(13., 490., 20.))
                .color(th.ink2)
                .w(w * width / 786.)
        }),
    );
    let mut body = col()
        .key("update-review-sheet")
        .w(width + 16.)
        .px(8.)
        .pt(4.)
        .gap(18.)
        .child(
            col()
                .w_full()
                .gap(6.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            text::para(th, title, brand::geist(24., 490., 33.))
                                .color(th.ink)
                                .grow(1.)
                                .shrink(),
                        )
                        .child(
                            parts::icon_button(th, &icon::X, th.tr("Close"))
                                .key("update-dismiss")
                                .on_press(|s: &mut State| s.settings.updates.review = None),
                        ),
                )
                .child(text::para(th, subtitle, brand::geist(14., 430., 21.)).color(th.ink2)),
        )
        .children(
            u.error
                .as_ref()
                .map(|error| super::super::view::failure(th, "update-review-error", error)),
        )
        .child(
            col().key("update-table").w_full().child(heading).children(
                rows.iter()
                    .map(|p| table_row(s, th, st, &fleet, p, live && !changed, width)),
            ),
        );
    if live && failures > 0 && !changed {
        body =
            body.children(rows.iter().filter(|p| failed(p)).map(|p| {
                failure(s, th, &fleet, p, review).key(format!("update-failure-{}", key(&p.target)))
            }));
    } else if !live && !changed && count > 0 {
        let name = crate::connection::commander(s);
        body = body.child(row().key("update-order").w_full().gap(12.).center_y().child(icon::info(th.ink2))
            .child(col().grow(1.).min_w(0.).gap(3.)
                .child(text::para(th, localized!(th,"Each machine waits for running threads and builds to finish","Cada equipo espera a que terminen los hilos y las compilaciones"),brand::geist(14.,530.,21.)).color(th.ink))
                .child(text::para(th,localized!(th,"{name} updates first, then idle satellites. Other Macs ask before restarting the app.","Primero se actualiza {name} y luego los satélites libres. Los demás Mac piden permiso antes de reiniciar la aplicación."),brand::geist(14.,430.,21.)).color(th.ink2))));
    }
    let can_start = !changed && !live && count > 0 && (version == &st.current || st.unsupported.is_none());
    let action = wire::Command::Fleet {
        version: version.clone(),
    };
    Some(
        body.child(
            row()
                .key("update-footer")
                .w_full()
                .pt(17.)
                .border_sides(theme::glass::TOP, th.line)
                .gap(10.)
                .center_y()
                .child(if can_start {
                    text::para(
                        th,
                        localized!(
                            th,
                            "This app reconnects automatically.",
                            "Esta aplicación se vuelve a conectar automáticamente."
                        ),
                        brand::geist(13., 430., 20.),
                    )
                    .color(th.ink2)
                    .grow(1.)
                    .shrink()
                } else {
                    row().grow(1.)
                })
                .child(
                    theme::button(
                        th,
                        "update-close",
                        if can_start { th.tr("Cancel") } else { th.tr("Done") },
                        Tone::Secondary,
                    )
                    .on_press(|s: &mut State| s.settings.updates.review = None),
                )
                .children((can_start && !u.pending(Ask::Fleet)).then(|| {
                    theme::button(
                        th,
                        "update-start",
                        &localized!(th, "Update all", "Actualizar todo"),
                        Tone::Primary,
                    )
                    .on_press(move |s: &mut State| s.run_fleet_command(action.clone()))
                })),
        ),
    )
}
