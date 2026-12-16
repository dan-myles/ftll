//! Settings, Backups (unit P3): the commander's backups as it reports them (`backup.list`): the
//! last one, "Back up now", the schedule (the `backups.*` settings, drawn by the schema), where
//! they live on the commander's machine, and how to restore one or move the commander, which
//! happen in a terminal with the commander stopped.
//!
//! A backup is the commander's to take: the page shows "Backing up" only while the commander says
//! one runs or our own `backup.now` is unanswered, and the list is what the commander answered
//! last. An answer to an older request never replaces a newer one.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::backup::{self as wire, Backup, Reason, Status};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, col, row};

use super::view::card;
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status as Mark, Theme, motion, parts, space, text};

/// The backups the page lists at most; the CLI lists them all.
const LISTED: usize = 12;

/// What the Backups page holds.
#[derive(Default)]
pub struct Backups {
    /// The commander's answer, newest request first; `None` until it answered.
    pub status: Option<Status>,
    next_poll: Option<f64>,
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
        self.asked.contains_key(request)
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

impl State {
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
        Reason::Nightly => "Nightly",
        Reason::Manual => "Taken by hand",
        Reason::BeforeRestore => "Before a restore",
    }
}

/// The "Back up now" control, or what replaced it while a backup runs.
fn control(s: &State, th: &Theme) -> El {
    let running = s.settings.backups.running();
    let form = if running { "running" } else { "rest" };
    let child = if running {
        row()
            .h(32.0)
            .center_y()
            .child(parts::state(th, Mark::Running, th.tr("Backing up")))
    } else {
        theme::button(th, "backup-now", th.tr("Back up now"), Tone::Secondary)
            .on_press(|s: &mut State| s.back_up_now())
    };
    // Keep the button's own key and clear its label before the status takes its place.
    motion::words(th, row().key(format!("backup-control.{form}")).child(child))
}

/// The last backup's title and line: when, then how big and why.
fn last_line(s: &State, status: Option<&Status>) -> (String, String) {
    match status.and_then(Status::last) {
        Some(last) => (
            when(s.language(), s.sidebar.clock.or(s.settings.clock), last.at),
            format!("{}. {}.", size(last.bytes), s.tr(reason(last.reason))),
        ),
        None if status.is_some() => (
            s.tr("None yet").into(),
            s.tr("The first is taken tonight, or now.").into(),
        ),
        None => (s.tr("Asking the construct").into(), String::new()),
    }
}

fn backup_row(s: &State, th: &Theme, backup: &Backup) -> El {
    // Motion (A1): a new backup unfolds at the top of the list as the others make room, never over
    // them; the oldest kept folds away as it's pruned.
    motion::unfold(
        row()
            .key(format!("backup-{}", backup.name))
            .w_full()
            .px(space::X5)
            .py(space::X3)
            .gap(space::X3)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(
                        text::line(
                            th,
                            when(s.language(), s.sidebar.clock.or(s.settings.clock), backup.at),
                            text::UI_STRONG,
                        )
                        .color(th.ink),
                    )
                    .child(text::line(th, &backup.name, text::CODE).color(th.ink3)),
            )
            .child(text::line(th, th.tr(reason(backup.reason)), text::UI).color(th.ink2))
            .child(
                row()
                    .min_w(64.0)
                    .justify_end()
                    .child(text::line(th, size(backup.bytes), text::FIGURE).color(th.ink2)),
            ),
    )
}

/// The page's cards, before and after the schedule the schema draws.
pub fn page(s: &State, th: &Theme, schedule: Vec<El>) -> Vec<El> {
    let backups = &s.settings.backups;
    let status = backups.status.as_ref();
    let mut out = Vec::new();
    // Motion (A1): a failure unfolds into the page and folds away once it's gone.
    if let Some(error) = &backups.error {
        out.push(motion::unfold(super::view::failure(th, "backups-error", error)));
    }
    if let Some(error) = status.and_then(|status| status.error.as_ref())
        && backups.error.is_none()
    {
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
    out.push(card(
        th,
        th.tr("Last backup"),
        vec![{
            let (title, line) = last_line(s, status);
            // Motion (A1): "Just now, 4.2 MB. Taken by hand." replaces the last as words.
            super::view::action_row_words(th, "backup-last", &title, &line, control(s, th))
        }],
    ));
    out.extend(schedule);
    if let Some(status) = status {
        let mut rows = vec![
            col()
                .key("backup-folder")
                .w_full()
                .px(space::X5)
                .py(space::X4)
                .gap(space::X1)
                .child(text::line(th, th.tr("Where they live"), text::UI_STRONG).color(th.ink))
                .child(text::para(th, &status.folder, text::CODE).color(th.ink2))
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "On the machine running the construct. The newest {} stay.",
                            "En el equipo del constructo. Se guardan las {} más recientes.",
                            status.keep
                        ),
                        text::UI,
                    )
                    .color(th.ink3),
                ),
        ];
        rows.extend(
            status
                .backups
                .iter()
                .take(LISTED)
                .map(|backup| backup_row(s, th, backup)),
        );
        out.push(card(th, th.tr("Kept"), rows));
    }
    out.push(card(
        th,
        th.tr("Restore or move"),
        vec![
            command_row(
                th,
                "backup-restore",
                th.tr("Restore a backup"),
                th.tr("Quit FTLL first. The state before is kept as a backup, so a restore can be undone."),
                &["ftll backup restore NAME"],
            ),
            command_row(
                th,
                "backup-move",
                th.tr("Move the construct"),
                th.tr("The first writes everything to one file, its secrets sealed with a passphrase. Run the second on the new machine."),
                &["ftll export FILE --move", "ftll import FILE"],
            ),
        ],
    ));
    out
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
