//! SSH bootstrap (P2): the "Add a machine over SSH" sheet, from the Machines screen and from
//! onboarding's "Add another machine".
//!
//! The form separates copying the binary from installing a service. The Construct does the
//! work (`machine.ssh_add`); its steps arrive in the fleet stream ([`Fleet::ssh`]) and show here as
//! lines, the running one with the live strip, each new one arriving on the motion springs (a
//! fleet update is a beat, `crate::motion`). A failure says what went wrong, what to do, and what
//! `ssh` said, and offers to edit the target before trying again.
//!
//! The sheet follows the job of the target it asked for that started after it asked: a finished
//! job of the same target from before is never shown as this one's outcome.

use ftll_design::theme::brand;
use ftll_protocol::machine::{self, Fleet, SshAdd, SshJob, SshStep, StepState, Transfer};
use ftll_protocol::{Command, Millis};
use rune::{El, ScrollSpec, TextEdit, col, row, text_input};

use super::{Asked, dialogs};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Lamp, Look, Tone};
use crate::theme::{self, Status, Theme, dither, glass, motion, parts, size, space, text};

/// How many of the last lines `ssh` said a failure shows.
const SAID_LINES: usize = 6;

/// The sheet's state.
#[derive(Debug, Default)]
pub struct SshSheet {
    pub target: TextEdit,
    pub install: bool,
    pub no_copy: bool,
    details: bool,
    /// The target asked for, once Add was pressed; the form shows until then.
    pub asked: Option<String>,
    /// A finished job of the same target from before the ask, by its start: not this one's.
    stale: Option<Millis>,
    /// What the commander or the form refused, said under the field.
    pub error: Option<String>,
}

/// Where the sheet stands.
pub enum Stage<'a> {
    Form,
    /// Asked; the commander's job hasn't shown in the fleet yet.
    Starting,
    Running(&'a SshJob),
    Failed(&'a SshJob, &'a machine::SshFailure),
    Joined(&'a SshJob),
}

impl SshSheet {
    /// This sheet's job in `fleet`, once it shows.
    pub fn job<'a>(&self, fleet: Option<&'a Fleet>) -> Option<&'a SshJob> {
        let asked = self.asked.as_deref()?;
        fleet?.ssh.iter().rev().find(|job| {
            job.target == asked
                && job.install == self.install
                && job.no_copy == self.no_copy
                && !(job.done && Some(job.started) == self.stale)
        })
    }

    pub fn stage<'a>(&self, fleet: Option<&'a Fleet>) -> Stage<'a> {
        if self.asked.is_none() {
            return Stage::Form;
        }
        match self.job(fleet) {
            None => Stage::Starting,
            Some(job) if !job.done => Stage::Running(job),
            Some(job) => match &job.failure {
                Some(failure) => Stage::Failed(job, failure),
                None => Stage::Joined(job),
            },
        }
    }
}

/// Whether the sheet shows work under way, which steps the live strip.
pub fn live(s: &State) -> bool {
    s.machines.ssh.as_ref().is_some_and(|sheet| {
        matches!(
            sheet.stage(s.store.fleet.as_ref()),
            Stage::Starting | Stage::Running(_)
        )
    })
}

impl State {
    /// Opens the sheet with an empty form.
    pub fn open_ssh(&mut self) {
        self.machines.ssh = Some(SshSheet::default());
    }

    pub fn close_ssh(&mut self) {
        self.machines.ssh = None;
    }

    pub fn toggle_ssh_install(&mut self) {
        if let Some(sheet) = self.machines.ssh.as_mut().filter(|sheet| sheet.asked.is_none()) {
            sheet.install = !sheet.install;
        }
    }

    /// Asks the commander to add the machine the field names. A target `ssh` can't take says so
    /// under the field, at once.
    pub fn add_over_ssh(&mut self) {
        let stale = |target: &str, fleet: Option<&Fleet>| {
            fleet?
                .ssh
                .iter()
                .rev()
                .find(|job| job.target == target)
                .filter(|job| job.done)
                .map(|job| job.started)
        };
        let Some(sheet) = self.machines.ssh.as_mut() else {
            return;
        };
        if matches!(
            sheet.stage(self.store.fleet.as_ref()),
            Stage::Starting | Stage::Running(_)
        ) {
            return;
        }
        let target = sheet.target.text.trim().to_owned();
        if let Err(error) = machine::ssh_target(&target) {
            sheet.error = Some(error);
            sheet.asked = None;
            return;
        }
        sheet.error = None;
        sheet.stale = stale(&target, self.store.fleet.as_ref());
        sheet.asked = Some(target.clone());
        let add = SshAdd {
            target: target.clone(),
            install: sheet.install,
            no_copy: sheet.no_copy,
            name: None,
            dir: None,
        };
        if self
            .ask(
                Command::Machine(machine::Command::SshAdd(add)),
                Asked::Ssh(target),
            )
            .is_none()
            && let Some(sheet) = self.machines.ssh.as_mut()
        {
            sheet.asked = None;
            sheet.error = self.notice.take();
        }
    }

    /// Back to the form after a failure, with what was typed.
    pub fn edit_ssh(&mut self) {
        if let Some(sheet) = self.machines.ssh.as_mut() {
            sheet.asked = None;
            sheet.details = false;
        }
    }

    /// The commander refused the add before it started.
    pub(super) fn ssh_refused(&mut self, target: &str, message: String) {
        if let Some(sheet) = self
            .machines
            .ssh
            .as_mut()
            .filter(|sheet| sheet.asked.as_deref() == Some(target))
        {
            sheet.asked = None;
            sheet.error = Some(message);
        }
    }

    /// Return on the sheet: add from the form, edit after a failure, close once joined.
    pub fn ssh_return(&mut self) {
        let Some(sheet) = self.machines.ssh.as_ref() else {
            return;
        };
        match sheet.stage(self.store.fleet.as_ref()) {
            Stage::Form => self.add_over_ssh(),
            Stage::Failed(..) => self.edit_ssh(),
            Stage::Joined(_) => self.close_ssh(),
            Stage::Starting | Stage::Running(_) => {}
        }
    }
}

fn actions(th: &Theme, key: &'static str, label: String, enabled: bool) -> El {
    parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .child(
            parts::Button::new(th.tr("Cancel"))
                .large()
                .tone(Tone::Quiet)
                .build(th)
                .key("ssh-cancel")
                .on_press(State::close_ssh),
        )
        .child(
            parts::Button::new(label)
                .large()
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .look(if enabled { Look::Rest } else { Look::Disabled })
                .build(th)
                .key(key)
                .disabled(!enabled)
                .on_press(State::ssh_return),
        )
}

fn form(s: &State, th: &Theme, sheet: &SshSheet) -> El {
    let p = brand::palette(th);
    let label = localized!(th, "SSH destination", "Destino SSH");
    let field = text_input(&sheet.target, th.text(brand::mono(14., 400., 22.)))
        .key("ssh-target")
        .single_line()
        .label(label.clone())
        .placeholder("user@host", p.muted_foreground)
        .color(p.foreground)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_FIELD)
        .fill(p.well)
        .border(1., p.input)
        .on_edit(|s: &mut State| &mut s.machines.ssh.as_mut().expect("the SSH sheet is open").target)
        .on_submit(|s: &mut State, _| s.add_over_ssh());
    let config = if super::remote_commander(s).is_some() {
        let host = crate::connection::commander(s);
        localized!(
            th,
            "Use the SSH configuration on {host}.",
            "Usa la configuración SSH de {host}."
        )
    } else {
        localized!(
            th,
            "Use this Mac’s existing SSH configuration.",
            "Usa la configuración SSH de este Mac."
        )
    };
    dialogs::panel(th, "ssh-form", th.tr("Add over SSH").to_owned())
        .child(
            col()
                .gap(8.)
                .w_full()
                .child(text::line(th, label, brand::geist(14., 500., 21.)).color(p.foreground))
                .child(field)
                .children(
                    sheet
                        .error
                        .as_ref()
                        .map(|error| parts::failure(th, error.clone()).key("ssh-error")),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(13.)
                .child(
                    dialogs::checkbox(
                        th,
                        "ssh-copy",
                        localized!(th, "Install FTLL if needed", "Instalar FTLL si hace falta"),
                        !sheet.no_copy,
                    )
                    .on_press(|s: &mut State| {
                        if let Some(sheet) = s.machines.ssh.as_mut().filter(|sheet| sheet.asked.is_none()) {
                            sheet.no_copy = !sheet.no_copy;
                        }
                    }),
                )
                .child(
                    dialogs::checkbox(
                        th,
                        "ssh-install",
                        th.tr("Install it as a service").to_owned(),
                        sheet.install,
                    )
                    .on_press(State::toggle_ssh_install),
                )
                .children(sheet.install.then(|| {
                    text::para(
                        th,
                        th.tr("It dials back on its own and keeps running after the SSH session ends."),
                        brand::geist(14., 400., 21.),
                    )
                    .key("ssh-install-detail")
                    .color(p.muted_foreground)
                })),
        )
        .child(text::para(th, config, brand::geist(14., 400., 21.)).color(p.muted_foreground))
        .child(actions(
            th,
            "ssh-add",
            th.tr("Connect").to_owned(),
            !sheet.target.text.trim().is_empty(),
        ))
}

/// Keep the same line when a copy finishes. Clearing the figures first leaves
/// room for the next step to arrive under it in the same fleet update.
fn step_line(
    s: &State,
    th: &Theme,
    at: usize,
    state: StepState,
    words: &str,
    transfer: Option<Transfer>,
) -> El {
    let (status, ink) = match state {
        StepState::Running => (Status::Running, th.ink2),
        StepState::Done => (Status::Done, th.ink2),
        StepState::Failed => (Status::Failed, th.ink),
    };
    let copy = transfer.filter(|t| state == StepState::Running && t.total > 0);
    let line = row()
        .w_full()
        .gap(space::X3)
        .center_y()
        // The whole sheet moves as its height changes. Keep the words and
        // the individual pixels of the new mark anchored to that line.
        .child(motion::replace(
            parts::mark(th, status).key(format!("ssh-step-{at}-mark.{}", status.name())),
        ))
        .child(motion::replace(
            text::para(th, words, text::UI)
                .key(format!("ssh-step-{at}-words.{}", status.name()))
                .color(ink)
                .grow(1.0)
                .shrink(),
        ))
        .children((state == StepState::Running && copy.is_none()).then(|| {
            motion::appear(parts::thinking(
                th,
                dither::id::HOST,
                s.appearance.pacer.tick(),
                th.ink3,
            ))
        }));
    let progress = copy.map(|Transfer { sent, total }| {
        let mb = |bytes: u64| bytes.div_ceil(1024 * 1024);
        motion::screen(
            row()
                .key("ssh-transfer")
                .w_full()
                .pl(size::MARK + space::X3)
                .child(parts::progress_block(
                    th,
                    dither::id::HOST,
                    sent as f32 / total as f32,
                    !th.reduced_motion,
                    s.appearance.pacer.tick(),
                    &localized!(th, "{} of {} MB", "{} de {} MB", mb(sent), mb(total)),
                    &format!("{} MB left", mb(total.saturating_sub(sent))),
                )),
        )
    });
    motion::enter(
        col()
            .key(format!("ssh-step-{at}"))
            .w_full()
            .gap(space::X2)
            .child(line)
            .children(progress),
    )
}

fn steps(s: &State, th: &Theme, job: Option<&SshJob>) -> El {
    let lines: Vec<El> = match job {
        None => vec![step_line(
            s,
            th,
            0,
            StepState::Running,
            th.tr("Asking the construct"),
            None,
        )],
        Some(job) => job
            .steps
            .iter()
            .enumerate()
            .map(|(at, line)| step_line(s, th, at, line.state, &line.text, line.transfer))
            .collect(),
    };
    col().key("ssh-steps").w_full().gap(space::X3).children(lines)
}

fn running(s: &State, th: &Theme, sheet: &SshSheet, job: Option<&SshJob>) -> El {
    let target = sheet.asked.as_deref().unwrap_or_default();
    col()
        .role("dialog")
        .label(th.tr("Add over SSH"))
        .w_full()
        .gap(space::X4)
        .child(
            text::para(
                th,
                localized!(th, "Adding {target}", "Añadiendo {target}"),
                text::TITLE,
            )
            .key("ssh-head")
            .color(th.ink),
        )
        .child(
            text::para(
                th,
                th.tr("This keeps going on the construct if you close the sheet."),
                text::READ,
            )
            .key("ssh-lead")
            .color(th.ink2),
        )
        .child(steps(s, th, job))
        .child(
            parts::sheet_actions(th).child(
                theme::button_keys(th, "ssh-close", th.tr("Close"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::close_ssh),
            ),
        )
}

fn failed(th: &Theme, sheet: &SshSheet, job: &SshJob, failure: &machine::SshFailure) -> El {
    let p = brand::palette(th);
    let target = &job.target;
    let (destination, _) = machine::ssh_target(target).unwrap_or_default();
    let host = destination.rsplit('@').next().unwrap_or(target);
    let name = host.strip_suffix(".local").unwrap_or(host);
    let auth = failure.problem == machine::SshProblem::AuthRefused;
    let (message, hint) = if auth {
        (
            localized!(th, "SSH login refused", "SSH rechazó el inicio de sesión"),
            localized!(
                th,
                "Check the account and host name.",
                "Comprueba la cuenta y el nombre del host."
            ),
        )
    } else {
        (failure.message.clone(), failure.fix.clone())
    };
    let mut status = row()
        .w_full()
        .gap(14.)
        .center_y()
        .py(18.)
        .border_sides(glass::HORIZONTAL, p.border)
        .child(parts::lamp(th, Lamp::Signal, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(
                    text::para(th, message, brand::geist(15., 510., 23.))
                        .key("ssh-problem")
                        .color(p.foreground),
                )
                .child(text::para(th, hint, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
        );
    let code = brand::mono(13., 400., 20.);
    let said = failure.said.as_deref().map(|said| {
        let lines: Vec<_> = said.lines().filter(|s| !s.trim().is_empty()).collect();
        let tail = lines[lines.len().saturating_sub(SAID_LINES)..].join("\n");
        tail.strip_prefix(&format!("{target}: "))
            .map(str::to_owned)
            .unwrap_or(tail)
    });
    let log = col()
        .w_full()
        .gap(3.)
        .px(16.)
        .py(14.)
        .fill(p.well)
        .radius(brand::RADIUS_FIELD)
        .border(1., p.border)
        .child(
            text::para(th, target.clone(), code)
                .key("ssh-destination")
                .color(p.foreground),
        )
        .children(said.map(|words| text::para(th, words, code).key("ssh-said").color(p.foreground)));
    if !failure.run.is_empty() {
        let label = if sheet.details {
            localized!(th, "Hide commands", "Ocultar comandos")
        } else {
            localized!(th, "Show commands", "Mostrar comandos")
        };
        status = status.child(theme::button(th, "ssh-details", &label, Tone::Quiet).on_press(
            |s: &mut State| {
                if let Some(sheet) = &mut s.machines.ssh {
                    sheet.details = !sheet.details;
                }
            },
        ));
    }
    let body = col()
        .w_full()
        .gap(21.)
        .max_h(368.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(status)
        .child(log)
        .children((sheet.details && !failure.run.is_empty()).then(|| {
            col()
                .w_full()
                .gap(8.)
                .key("ssh-run")
                .children(auth.then(|| {
                    text::para(th, failure.fix.clone(), brand::geist(14., 400., 21.))
                        .key("ssh-fix")
                        .color(p.muted_foreground)
                }))
                .children(
                    failure
                        .run
                        .iter()
                        .map(|cmd| text::para(th, cmd.clone(), code).color(p.foreground)),
                )
        }));
    dialogs::panel(
        th,
        "ssh-failure",
        localized!(th, "Couldn’t connect to {name}", "No se pudo conectar a {name}"),
    )
    .child(body)
    .child(actions(
        th,
        "ssh-edit",
        localized!(th, "Edit connection", "Editar conexión"),
        true,
    ))
}

fn joined(s: &State, th: &Theme, job: &SshJob) -> El {
    let p = brand::palette(th);
    let machine = job
        .machine
        .as_ref()
        .and_then(|id| super::machine(s, id))
        .map(|m| &m.machine);
    let name = job
        .machine
        .as_ref()
        .map_or_else(|| job.target.clone(), |id| super::name_of(s, id));
    let platform = machine.map(|m| {
        let os = dialogs::system_name(&m.os);
        let arch = if m.arch == "aarch64" { "arm64" } else { &m.arch };
        format!("{os} · {arch}")
    });
    let verified = job.steps.iter().any(|l| l.step == SshStep::Verified);
    let mut content = dialogs::panel(
        th,
        "ssh-joined",
        localized!(th, "{name} joined the fleet", "{name} se unió a la flota"),
    )
    .child(dialogs::step(
        th,
        "ssh-reached",
        Lamp::Live,
        localized!(th, "Connect to {name}", "Conectar con {name}"),
        th.tr("Done").to_owned(),
    ))
    .child(dialogs::step(
        th,
        "ssh-platform",
        Lamp::Live,
        localized!(th, "Check platform", "Comprobar plataforma"),
        platform.unwrap_or_else(|| th.tr("Done").to_owned()),
    ))
    .child(dialogs::step(
        th,
        "ssh-binary",
        Lamp::Live,
        if verified {
            localized!(th, "Verify FTLL", "Verificar FTLL")
        } else {
            localized!(th, "Copy FTLL", "Copiar FTLL")
        },
        th.tr("Done").to_owned(),
    ))
    .child(dialogs::step(
        th,
        "ssh-link",
        Lamp::Live,
        localized!(th, "Join fleet", "Unirse a la flota"),
        if job.install {
            localized!(th, "Paired", "Emparejado")
        } else {
            localized!(th, "Linked over SSH", "Conectado por SSH")
        },
    ));
    if let Some(m) = machine {
        let online = m.status == machine::MachineStatus::Online;
        let mut status = if online {
            localized!(th, "Satellite online", "Satélite en línea")
        } else {
            localized!(th, "Satellite offline", "Satélite sin conexión")
        };
        if online
            && let Some(ms) = s
                .store
                .flows
                .as_ref()
                .and_then(|f| f.link(&ftll_protocol::flows::Peer::Machine(m.id.clone())))
                .and_then(|l| l.rtt_ms)
        {
            status.push_str(&format!(" · {ms} ms"));
        }
        content = content.child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(parts::lamp(
                    th,
                    if online { Lamp::Live } else { Lamp::Offline },
                    7.,
                ))
                .child(
                    text::line(th, status, brand::geist(13., 400., 20.))
                        .key("ssh-status")
                        .color(p.muted_foreground),
                ),
        );
    }
    content.child(actions(th, "ssh-done", th.tr("Done").to_owned(), true))
}

/// The sheet's dialog, when it is open.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let sheet = s.machines.ssh.as_ref()?;
    let stage = sheet.stage(super::fleet(s));
    // Motion (A1): the sheet's forms are screens: the form, the steps while it adds, and how it
    // ended. Each fades in and the one before goes at once, as onboarding's steps do, so a title
    // and its lead never cross-fade into each other. While it adds, each step rises into the
    // list and settles where it is.
    let page = match stage {
        Stage::Form => "form",
        Stage::Joined(_) => "joined",
        Stage::Failed(..) => "failed",
        _ => "adding",
    };
    let content = motion::screen(col().key(format!("ssh-page-{page}")).w(526.).child(match stage {
        Stage::Form => form(s, th, sheet),
        Stage::Failed(job, failure) => failed(th, sheet, job, failure),
        Stage::Joined(job) => joined(s, th, job),
        Stage::Starting => running(s, th, sheet, None),
        Stage::Running(job) => running(s, th, sheet, Some(job)),
    }));
    Some(col().key("ssh-dialog").w(526.).child(content))
}
