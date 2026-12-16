//! Settings, Backups. The Construct owns the schedule, retention and saved copies.
//! An admin can export one and save its verified contents on the viewing Mac.
//! Only the native save panel supplies the local path.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::backup::{self as wire, Backup, Reason, Status};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, space, text};
use ftll_design::theme::brand;

/// Show the newest three until the user expands the list.
const RECENT: usize = 3;

/// What the Backups page holds.
#[derive(Default)]
pub struct Backups {
    /// The commander's answer, newest request first; `None` until it answered.
    pub status: Option<Status>,
    next_poll: Option<f64>,
    exporting: Option<(RequestId, String)>,
    pub(super) archive: Option<wire::Archive>,
    saving: Option<ftll_client::BlobResult<()>>,
    saved: bool,
    more: bool,
    details: bool,
    retention: bool,
    /// Requests in flight, and the order they were sent in.
    asked: HashMap<RequestId, Asked>,
    /// The order of the newest answer applied, so an older one never replaces it.
    shown: u64,
    sent: u64,
    /// The last thing that went wrong.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    order: u64,
    now: bool,
}

impl Backups {
    /// Motion (A1): whether `request` is one of the page's own, still unanswered: its answer (a
    /// backup taken, the list read) is a beat the page moves to.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request) || self.exporting.as_ref().is_some_and(|(id, _)| id == request)
    }

    pub(super) fn dismiss_retention(&mut self) -> bool {
        std::mem::take(&mut self.retention)
    }

    /// A "Back up now" of ours waits on the commander.
    pub fn taking(&self) -> bool {
        self.asked.values().any(|asked| asked.now)
    }

    /// A backup is being taken, as far as the page knows.
    pub fn running(&self) -> bool {
        self.taking() || self.status.as_ref().is_some_and(|status| status.running)
    }
}

/// A step is one completed database. Wait for each answer before polling again.
pub(super) fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) {
    const PROGRESS: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"backupdb"));
    let backups = &mut s.settings.backups;
    if !s.sidebar.settings
        || s.settings.page != ftll_protocol::settings::Page::Backups
        || !s.settings.query.text.trim().is_empty()
        || s.outbox.is_none()
        || !backups.running()
        || backups.asked.values().any(|asked| !asked.now)
    {
        if backups.next_poll.take().is_some() {
            tx.cancel_wake(PROGRESS);
        }
        return;
    }
    let due = *backups.next_poll.get_or_insert(now + 0.5);
    if now >= due {
        backups.next_poll = None;
        s.read_backups();
    } else {
        tx.wake_at_key(PROGRESS, due);
    }
}

pub(super) fn poll_save(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    const SAVE: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"backsave"));
    let backups = &mut s.settings.backups;
    let Some(saving) = &mut backups.saving else {
        return false;
    };
    if !s.sidebar.settings
        || s.settings.page != ftll_protocol::settings::Page::Backups
        || !s.settings.query.text.trim().is_empty()
    {
        tx.cancel_wake(SAVE);
        return false;
    }
    match saving.try_recv() {
        Ok(Ok(())) => backups.saved = true,
        Ok(Err(error)) => backups.error = Some(error.message),
        Err(ftll_client::TryRecvError::Empty) => {
            tx.wake_at_key(SAVE, now + 0.2);
            return false;
        }
        Err(ftll_client::TryRecvError::Closed) => {
            backups.error = Some(
                s.keys
                    .remembered
                    .language
                    .tr("The download stopped. Try again.")
                    .into(),
            );
        }
    }
    tx.cancel_wake(SAVE);
    backups.saving = None;
    true
}

fn admin(s: &State) -> bool {
    crate::machines::fleet(s).is_some_and(|fleet| fleet.admin)
}

impl State {
    fn export_backup(&mut self, name: String) {
        let backups = &self.settings.backups;
        if !admin(self) || backups.exporting.is_some() || backups.saving.is_some() {
            return;
        }
        self.settings.backups.error = None;
        let id = self.send(Command::Backup(wire::Command::Export { name: name.clone() }));
        let backups = &mut self.settings.backups;
        if let Some(id) = id {
            backups.exporting = Some((id, name));
            backups.archive = None;
            backups.saved = false;
        } else {
            backups.error = self.notice.take();
        }
    }

    fn save_backup_here(&mut self, tx: &mut rune::Tx) {
        let Some(archive) = self.settings.backups.archive.clone() else {
            return;
        };
        if !admin(self) || self.settings.backups.saving.is_some() {
            return;
        }
        let options = rune::FileDialogOptions {
            title: self.tr("Save to this Mac").into(),
            file_name: Some(format!("{}.ftll-backup", archive.name)),
            filters: vec![("FTLL backup".into(), vec!["ftll-backup".into()])],
            ..Default::default()
        };
        tx.pick_save_file(options, move |s: &mut State, picked, _| {
            if !admin(s)
                || s.settings.backups.saving.is_some()
                || s.settings.backups.archive.as_ref() != Some(&archive)
            {
                return;
            }
            let handle = match picked {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    s.settings.backups.error = Some(error.to_string());
                    return;
                }
            };
            let Some(path) = handle.path() else {
                s.settings.backups.error = Some(s.tr("Choose a local file for this backup.").into());
                return;
            };
            let saving = s
                .outbox
                .as_ref()
                .and_then(|outbox| outbox.save_backup(archive.clone(), path.to_owned()));
            if let Some(saving) = saving {
                s.settings.backups.saving = Some(saving);
                s.settings.backups.saved = false;
                s.settings.backups.error = None;
            } else {
                s.settings.backups.error = Some(s.tr("Reconnect to save this backup.").into());
            }
        });
    }

    fn ask_backups(&mut self, command: wire::Command) {
        let now = command == wire::Command::Now;
        if let Some(id) = self.send(Command::Backup(command)) {
            let backups = &mut self.settings.backups;
            backups.sent += 1;
            let order = backups.sent;
            backups.asked.insert(id, Asked { order, now });
        } else if now {
            // Only an action the user took says it couldn't; a read waits for the connection.
            self.settings.backups.error = self.notice.take();
        }
    }

    /// Asks the commander for its backups again.
    pub fn read_backups(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        self.ask_backups(wire::Command::List);
    }

    /// "Back up now". While one of ours is unanswered, another press does nothing: the commander
    /// would only wait for the same backup.
    pub fn back_up_now(&mut self) {
        if self.settings.backups.taking() {
            return;
        }
        self.settings.backups.error = None;
        self.ask_backups(wire::Command::Now);
    }

    pub(crate) fn backups_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let backups = &mut self.settings.backups;
        if backups.exporting.as_ref().is_some_and(|(id, _)| id == request) {
            let Some((_, name)) = backups.exporting.take() else {
                return;
            };
            match outcome {
                Ok(Reply::Backup(wire::Reply::Exported { archive })) if archive.name == name => {
                    backups.archive = Some(archive.clone());
                }
                Err(error) => backups.error = Some(error.message.clone()),
                _ => {
                    backups.error = Some(
                        language
                            .tr("The Construct returned a different backup. Try again.")
                            .into(),
                    )
                }
            }
            return;
        }
        let Some(asked) = backups.asked.remove(request) else {
            return;
        };
        match outcome {
            Ok(Reply::Backup(wire::Reply::Status { status })) => {
                // A poll sent after Now may have observed a partial copy. Its late reply
                // must not replace the final list, even though its request was newer.
                if asked.now || asked.order >= backups.shown {
                    backups.shown = if asked.now { backups.sent + 1 } else { asked.order };
                    backups.status = Some(status.clone());
                }
                if asked.now {
                    backups.error = None;
                }
            }
            Ok(_) => {}
            Err(_) if !asked.now && asked.order < backups.shown => {}
            Err(error) => {
                backups.error = Some(if asked.now {
                    localized!(
                        language,
                        "The backup didn't finish: {}.",
                        "La copia no se completó: {}.",
                        error.message
                    )
                } else {
                    localized!(
                        language,
                        "Could not read the construct's backups: {}",
                        "No se pudieron leer las copias del constructo: {}",
                        error.message
                    )
                });
                // A failed backup changes what the commander says (its error): read it again.
                if asked.now
                    && self.sidebar.settings
                    && self.settings.page == ftll_protocol::settings::Page::Backups
                    && self.settings.query.text.trim().is_empty()
                {
                    self.read_backups();
                }
            }
        }
    }
}

/// Relative to the supplied clock, or a local date and time when it isn't available.
pub fn when(language: crate::theme::Language, now: Option<i64>, at: i64) -> String {
    match now {
        Some(now) if now.saturating_sub(at) < 60_000 => language.tr("Just now").into(),
        Some(now) => localized!(
            language,
            "{} ago",
            "hace {}",
            crate::machines::ago(language, now, at)
        ),
        None => jiff::Timestamp::from_millisecond(at)
            .map(|time| {
                let local = time.to_zoned(jiff::tz::TimeZone::system());
                let date = local.strftime("%Y-%m-%d");
                let time = local.strftime("%H:%M");
                localized!(language, "at {time} on {date}", "a las {time} del {date}")
            })
            .unwrap_or_else(|_| localized!(language, "at an unknown time", "a una hora desconocida")),
    }
}

/// A backup's size, short.
pub fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b if b >= 1 << 10 => format!("{} KB", b / 1024),
        b => format!("{b} bytes"),
    }
}

fn reason(reason: Reason) -> &'static str {
    match reason {
        Reason::Nightly => "Automatic",
        Reason::Manual => "Manual",
        Reason::BeforeRestore => "Before a restore",
    }
}

fn title(s: &State, at: i64) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(at) else {
        return s.tr("Unknown date").into();
    };
    let zone = jiff::tz::TimeZone::system();
    let local = at.to_zoned(zone.clone());
    let now = s
        .sidebar
        .clock
        .or(s.settings.clock)
        .and_then(|now| jiff::Timestamp::from_millisecond(now).ok())
        .map(|now| now.to_zoned(zone));
    let day = match now {
        Some(now) if now.date() == local.date() => s.tr("Today").to_owned(),
        Some(now) if now.date().yesterday().ok() == Some(local.date()) => s.tr("Yesterday").to_owned(),
        Some(now) if now.year() == local.year() => local.strftime("%b %-d").to_string(),
        _ => local.strftime("%b %-d, %Y").to_string(),
    };
    let time = local.strftime(if local.minute() == 0 {
        "%-I %p"
    } else {
        "%-I:%M %p"
    });
    localized!(s, "{day} at {time}", "{day} a las {time}")
}

fn labels(th: &Theme, name: &str, about: &str) -> El {
    col()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .gap(3.)
        .child(text::line(th, name, brand::geist(15., 500., 23.)).color(th.ink))
        .child(text::para(th, about, brand::geist(13., 400., 20.)).color(th.ink2))
}

fn activity(th: &Theme, name: &str, about: &str) -> El {
    col()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .gap(3.)
        .child(text::line(th, name, brand::geist(15., 510., 23.)).color(th.ink))
        .child(text::para(th, about, brand::geist(14., 400., 21.)).color(th.ink2))
}

fn line(th: &Theme) -> El {
    row()
        .w_full()
        .center_y()
        .gap(13.)
        .border_sides(glass::TOP, th.line)
}

fn control(th: &Theme, running: bool, first: bool) -> El {
    let form = if running { "running" } else { "rest" };
    let button = if running {
        parts::Button::new(th.tr("Back up now"))
            .tone(Tone::Secondary)
            .look(parts::Look::Disabled)
            .build(th)
    } else {
        theme::button(
            th,
            "backup-now",
            th.tr("Back up now"),
            if first { Tone::Primary } else { Tone::Secondary },
        )
        .on_press(State::back_up_now)
    };
    motion::words(th, row().key(format!("backup-control.{form}")).child(button))
}

fn recent(s: &State, th: &Theme, copies: &[Backup], index: usize) -> El {
    let backup = &copies[index];
    let name = backup.name.clone();
    let backups = &s.settings.backups;
    let mut detail = format!("{} · {}", size(backup.bytes), th.tr(reason(backup.reason)));
    // The date label has minute precision. Adjacent copies can even share a second.
    let same_minute = |other: &Backup| other.at.div_euclid(60_000) == backup.at.div_euclid(60_000);
    if copies[..index].last().is_some_and(same_minute) || copies.get(index + 1).is_some_and(same_minute) {
        detail.push_str(" · ");
        detail.push_str(&name);
    }
    let mut item = line(th)
        .key(format!("backup-{name}"))
        .min_h(63.)
        .child(parts::lamp(th, Lamp::Live, 7.))
        .child(labels(th, &title(s, backup.at), &detail));
    if admin(s) {
        let exporting = backups.exporting.as_ref().is_some_and(|(_, id)| id == &name);
        let button = if backups.exporting.is_some() || backups.saving.is_some() {
            parts::Button::new(if exporting {
                th.tr("Exporting…")
            } else {
                th.tr("Export")
            })
            .tone(Tone::Secondary)
            .look(parts::Look::Disabled)
            .build(th)
        } else {
            theme::button(
                th,
                &format!("backup-export-{name}"),
                th.tr("Export"),
                Tone::Secondary,
            )
            .label(format!("{} {name}", th.tr("Export")))
            .on_press(move |s: &mut State| s.export_backup(name.clone()))
        };
        item = item.child(button);
    }
    motion::unfold(item)
}

fn progress(th: &Theme, host: &str, step: Option<wire::Progress>) -> El {
    let step = step.filter(|step| step.total > 0);
    let percent = step.map(|step| (step.completed.saturating_mul(100) / step.total).min(100));
    let detail = match step {
        Some(step) if step.completed >= step.total => th.tr("Finishing the backup…").to_owned(),
        Some(step) => localized!(
            th,
            "{} of {} databases copied",
            "Se copiaron {} de {} bases de datos",
            step.completed,
            step.total
        ),
        None => th.tr("Writing project data…").to_owned(),
    };
    let p = brand::palette(th);
    let bar = row()
        .key("backup-progress")
        .w_full()
        .gap(3.)
        .children((0..40).map(|index| {
            rune::el()
                .grow(1.)
                .h(12.)
                .fill(if index < (percent.unwrap_or(0) * 40 + 50) / 100 {
                    p.live
                } else {
                    p.input
                })
        }));
    motion::unfold(
        col()
            .key("backup-running")
            .w_full()
            .gap(23.)
            .child(
                line(th)
                    .py(18.)
                    .child(parts::lamp(th, Lamp::Live, 7.))
                    .child(activity(
                        th,
                        &localized!(th, "Backing up to {host}", "Guardando en {host}"),
                        &detail,
                    ))
                    .children(percent.map(|value| {
                        text::line(th, format!("{value}%"), brand::mono(12., 400., 18.)).color(th.ink2)
                    })),
            )
            .child(bar),
    )
}

fn schedule(s: &State, th: &Theme, first: bool) -> El {
    let backups = &s.settings.backups;
    let keep = super::resolved(s, "backups.keep")
        .and_then(|r| r.value.as_u64())
        .unwrap_or_else(|| {
            backups
                .status
                .as_ref()
                .map_or(wire::KEEP, |status| status.keep)
                .into()
        });
    let value = if keep == 1 {
        th.tr("1 backup").to_owned()
    } else {
        localized!(th, "{keep} backups", "{keep} copias")
    };
    let control = |key: &str| {
        super::view::control(
            s,
            th,
            ftll_protocol::settings::def(key).expect("a backup setting"),
        )
        .0
    };
    let picker = motion::hover(
        row()
            .key("backup-retention")
            .hit()
            .focusable(true)
            .role("button")
            .label(value.clone())
            .w(200.)
            .h(37.)
            .px(12.)
            .gap(12.)
            .center_y()
            .radius(brand::RADIUS_CARD)
            .border(1., brand::palette(th).input),
        th.hover,
    )
    .child(
        text::line(th, value, brand::geist(14., 400., 21.))
            .grow(1.)
            .color(th.ink),
    )
    .child(parts::glyph_sized(parts::Glyph::Down, th.ink2, 14.))
    .on_press(|s: &mut State| s.settings.backups.retention = !s.settings.backups.retention);
    col()
        .w_full()
        .child(
            line(th)
                .key("setting-backups.nightly")
                .min_h(70.)
                .child(labels(
                    th,
                    th.tr("Back up every night"),
                    if first {
                        th.tr("Includes projects, threads and settings.")
                    } else {
                        th.tr("Includes threads, memory, Board and settings.")
                    },
                ))
                .child(control("backups.nightly")),
        )
        .child(
            line(th)
                .key("setting-backups.keep")
                .min_h(70.)
                .child(labels(
                    th,
                    th.tr("Keep"),
                    if first {
                        th.tr("Maximum number of local copies.")
                    } else {
                        th.tr("Remove older copies after this many backups.")
                    },
                ))
                .child(picker),
        )
        .children(backups.retention.then(|| {
            motion::unfold(
                row()
                    .key("backup-keep-options")
                    .w_full()
                    .justify_end()
                    .gap(12.)
                    .center_y()
                    .children([7, 14, 30].map(|count| {
                        theme::button(
                            th,
                            &format!("backup-keep-{count}"),
                            &count.to_string(),
                            Tone::Secondary,
                        )
                        .on_press(move |s: &mut State| {
                            s.settings.backups.retention = false;
                            s.set_setting("backups.keep", Some(count.into()));
                        })
                    }))
                    .child(control("backups.keep")),
            )
        }))
}

fn exported(th: &Theme, backups: &Backups, archive: &wire::Archive) -> El {
    let button = if backups.saving.is_some() {
        text::line(th, th.tr("Saving…"), text::UI).color(th.ink2)
    } else {
        theme::button(th, "backup-save-mac", th.tr("Save to this Mac"), Tone::Secondary)
            .on_press_tx(State::save_backup_here)
    };
    motion::unfold(
        col()
            .key("backup-exported")
            .w_full()
            .gap(6.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        labels(
                            th,
                            if backups.saved {
                                th.tr("Saved to this Mac")
                            } else {
                                th.tr("Exported on the Construct")
                            },
                            &archive.name,
                        )
                        .key(if backups.saved {
                            "backup-saved"
                        } else {
                            "backup-on-construct"
                        }),
                    )
                    .child(button),
            )
            .child(
                text::para(th, &archive.path, brand::CODE)
                    .wrap_anywhere()
                    .color(th.ink2),
            )
            .child(
                text::para(
                    th,
                    th.tr("Keep this file private. Only this Construct can restore it."),
                    text::UI,
                )
                .color(th.ink2),
            ),
    )
}

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let backups = &s.settings.backups;
    let status = backups.status.as_ref();
    let host = crate::machines::fleet(s)
        .map(|f| f.commander.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(th.tr("your Construct"));
    let first = status.is_some_and(|st| st.backups.is_empty()) && !backups.running();
    let about = if first {
        th.tr("Copies stay on the machine running your construct.")
            .to_owned()
    } else {
        localized!(
            th,
            "Stored on {host} with your projects and settings.",
            "Se guardan en {host} junto con tus proyectos y ajustes."
        )
    };
    let header = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(6.)
                .child(text::line(th, th.tr("Backups"), brand::PAGE_TITLE).color(th.ink))
                .child(text::para(th, about, brand::geist(15., 400., 23.)).color(th.ink2)),
        )
        .children((!first).then(|| control(th, backups.running(), false)));
    let mut out = vec![header, schedule(s, th, first)];
    if let Some(error) = &backups.error {
        out.push(motion::unfold(super::view::failure(th, "backups-error", error)));
    } else if let Some(error) = status.and_then(|st| st.error.as_ref()) {
        out.push(motion::unfold(super::view::failure(
            th,
            "backups-failed",
            &localized!(
                th,
                "The last backup failed: {error}.",
                "La última copia falló: {error}."
            ),
        )));
    }
    if backups.running() {
        out.push(progress(th, host, status.and_then(|st| st.progress)));
    }
    if admin(s)
        && let Some(archive) = &backups.archive
    {
        out.push(exported(th, backups, archive));
    }
    if first {
        out.push(
            line(th)
                .key("backup-first")
                .border_sides(glass::HORIZONTAL, th.line)
                .py(18.)
                .child(parts::lamp(th, Lamp::Offline, 7.))
                .child(activity(
                    th,
                    th.tr("No backups yet"),
                    &localized!(
                        th,
                        "Create the first copy on {host} now.",
                        "Crea la primera copia en {host}."
                    ),
                ))
                .child(control(th, false, true)),
        );
    }
    if let Some(status) = status
        && !status.backups.is_empty()
    {
        let limit = if backups.more {
            status.backups.len()
        } else {
            RECENT
        };
        out.push(
            col()
                .key("backup-recent")
                .w_full()
                .gap(13.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            text::line(th, th.tr("Recent backups"), brand::SECTION)
                                .color(th.ink)
                                .grow(1.),
                        )
                        .children((status.backups.len() > RECENT).then(|| {
                            theme::button(
                                th,
                                "backup-more",
                                if backups.more {
                                    th.tr("Show less")
                                } else {
                                    th.tr("Show all")
                                },
                                Tone::Quiet,
                            )
                            .on_press(|s: &mut State| s.settings.backups.more = !s.settings.backups.more)
                        })),
                )
                .child(col().w_full().children(
                    (0..limit.min(status.backups.len())).map(|i| recent(s, th, &status.backups, i)),
                )),
        );
    }
    if let Some(status) = status {
        out.push(
            row().key("backup-storage").child(
                theme::button(th, "backup-details", th.tr("Storage and restore"), Tone::Quiet)
                    .on_press(|s: &mut State| s.settings.backups.details = !s.settings.backups.details),
            ),
        );
        if backups.details {
            out.push(storage(th, status));
        }
    }
    out
}

fn storage(th: &Theme, status: &Status) -> El {
    let restore = command_row(
        th,
        "backup-restore",
        th.tr("Restore a backup"),
        th.tr("Stop the original Construct first. A backup of the current state lets you undo the restore."),
        &["ftll backup restore NAME", "ftll backup restore FILE"],
    );
    let transfer = command_row(
        th,
        "backup-move",
        th.tr("Move the Construct"),
        th.tr("The full export includes your identity and keys, sealed with a passphrase. Import it on the new machine."),
        &["ftll export FILE --move", "ftll import FILE"],
    );
    motion::unfold(
        col()
            .key("backup-folder")
            .w_full()
            .gap(12.)
            .child(
                text::para(th, &status.folder, brand::CODE)
                    .color(th.ink2)
                    .wrap_anywhere(),
            )
            .children(
                status
                    .backups
                    .iter()
                    .map(|backup| text::line(th, &backup.name, brand::CODE).color(th.ink2)),
            )
            .child(restore)
            .child(transfer),
    )
}

/// A row that says what terminal commands do, each command on its own line under it.
fn command_row(th: &Theme, key: &str, name: &str, about: &str, commands: &[&str]) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .px(space::X5)
        .py(space::X3)
        .gap(2.0)
        .child(text::line(th, name, text::UI_STRONG).color(th.ink))
        .child(text::para(th, about, text::UI).color(th.ink3))
        .children(
            commands
                .iter()
                .map(|command| text::line(th, *command, text::CODE).color(th.ink2)),
        )
}
