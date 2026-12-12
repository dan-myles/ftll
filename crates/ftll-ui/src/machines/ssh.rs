//! SSH bootstrap (P2): the "Add a machine over SSH" sheet, from the Machines screen and from
//! onboarding's "Add another machine".
//!
//! The form takes `user@host` and whether to install a service there. The commander does the
//! work (`machine.ssh_add`); its steps arrive in the fleet stream ([`Fleet::ssh`]) and show here as
//! lines, the running one with the live strip, each new one arriving on the motion springs (a
//! fleet update is a beat, `crate::motion`). A failure says what went wrong, what to do, and what
//! `ssh` said, and offers to edit the target or try again.
//!
//! The sheet follows the job of the target it asked for that started after it asked: a finished
//! job of the same target from before is never shown as this one's outcome.

use crate::i18n::Translate;
use ftll_protocol::machine::{self, Fleet, SshAdd, SshJob, StepState, Transfer};
use ftll_protocol::{Command, Millis};
use rune::{El, TextEdit, col, el, row, text_input};

use super::Asked;
use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Status, Theme, dither, glass, motion, parts, size, space, text};

/// How many of the last lines `ssh` said a failure shows.
const SAID_LINES: usize = 6;

/// The sheet's state.
#[derive(Debug, Default)]
pub struct SshSheet {
    pub target: TextEdit,
    pub install: bool,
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
    Failed(&'a SshJob),
    Joined(&'a SshJob),
}

impl SshSheet {
    /// This sheet's job in `fleet`, once it shows.
    pub fn job<'a>(&self, fleet: Option<&'a Fleet>) -> Option<&'a SshJob> {
        let asked = self.asked.as_deref()?;
        fleet?
            .ssh
            .iter()
            .rev()
            .find(|job| job.target == asked && !(job.done && Some(job.started) == self.stale))
    }

    pub fn stage<'a>(&self, fleet: Option<&'a Fleet>) -> Stage<'a> {
        if self.asked.is_none() {
            return Stage::Form;
        }
        match self.job(fleet) {
            None => Stage::Starting,
            Some(job) if !job.done => Stage::Running(job),
            Some(job) if job.failure.is_some() => Stage::Failed(job),
            Some(job) => Stage::Joined(job),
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

    /// Return on the sheet: add from the form, try again after a failure, close once joined.
    pub fn ssh_return(&mut self) {
        let Some(sheet) = self.machines.ssh.as_ref() else {
            return;
        };
        match sheet.stage(self.store.fleet.as_ref()) {
            Stage::Form | Stage::Failed(_) => self.add_over_ssh(),
            Stage::Joined(_) => self.close_ssh(),
            Stage::Starting | Stage::Running(_) => {}
        }
    }
}

fn title(th: &Theme, words: impl Into<String>) -> El {
    text::para(th, words, text::TITLE).color(th.ink)
}

fn form(s: &State, th: &Theme, sheet: &SshSheet) -> El {
    let commander =
        super::fleet(s).map_or_else(|| th.tr("this commander").to_owned(), |f| f.commander.clone());
    let field = text_input(&sheet.target, th.text(text::CODE))
        .key("ssh-target")
        .label(th.tr("Machine"))
        .placeholder("user@host", th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(theme::radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(|s: &mut State| &mut s.machines.ssh.as_mut().expect("the SSH sheet is open").target)
        .on_submit(|s: &mut State, _| s.add_over_ssh());
    let add = parts::Button::new(th.tr("Add machine"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if sheet.target.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("ssh-add")
        .on_press(State::add_over_ssh);
    col()
        .w_full()
        .gap(space::X4)
        .child(title(th, th.tr("Add a machine over SSH")))
        .child(
            text::para(
                th,
                localized!(th, "FTLL signs in with your SSH keys, copies itself there and links the machine to {commander}. It never asks for a password or keeps one.", "FTLL inicia sesión con tus claves SSH, se copia al otro equipo y lo vincula a {commander}. No pide ni guarda contraseñas."
                ),
                text::READ,
            )
            .color(th.ink2),
        )
        .child(field)
        .children(sheet.error.as_ref().map(|error| {
            row()
                .key("ssh-error")
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(text::para(th, error.clone(), text::UI).color(th.ink).grow(1.0).shrink())
        }))
        .child(
            row()
                .key("ssh-install-row")
                .w_full()
                .gap(space::X3)
                .child(
                    parts::switch(th, "ssh-install", sheet.install)
                        .label(th.tr("Install it as a service"))
                        .on_press(State::toggle_ssh_install),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(space::X1)
                        .child(text::line(th, th.tr("Install it as a service"), text::UI).color(th.ink))
                        .child(
                            text::para(
                                th,
                                if sheet.install {
                                    th.tr("It dials back on its own and keeps running after the SSH session ends.")
                                } else {
                                    th.tr("Off: this commander keeps the SSH session open and opens it again when it drops.")
                                },
                                text::UI,
                            )
                            .key("ssh-install-detail")
                            .color(th.ink3),
                        ),
                ),
        )
        .child(parts::sheet_actions(th).children(vec![
            theme::button_keys(th, "ssh-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                .on_press(State::close_ssh),
            add,
        ]))
}

/// One step: its mark and words, every line's words on one edge; the running one has the live
/// strip at its end.
// Motion (A1): a step the commander reports rises into the list; its words cross-fade as it
// lands ("Copying" to "Copied"), its mark swaps, and the thinking strip fades as it goes.
fn step_line(
    s: &State,
    th: &Theme,
    at: usize,
    state: StepState,
    words: &str,
    transfer: Option<Transfer>,
) -> El {
    motion::enter(step_body(s, th, at, state, words, transfer))
}

fn step_words(th: &Theme, at: usize, words: &str, ink: rune::Color) -> El {
    motion::swap(
        &format!("ssh-step-{at}-words"),
        words,
        text::para(th, words.to_owned(), text::UI)
            .color(ink)
            .grow(1.0)
            .shrink(),
    )
}

fn step_body(
    s: &State,
    th: &Theme,
    at: usize,
    state: StepState,
    words: &str,
    transfer: Option<Transfer>,
) -> El {
    let line = row()
        .key(format!("ssh-step-{at}"))
        .w_full()
        .gap(space::X3)
        .center_y();
    match state {
        // A copy: the dithered track at how far it has got, with its figures, so it reads as
        // progress in a still frame too.
        StepState::Running if let Some(Transfer { sent, total }) = transfer.filter(|t| t.total > 0) => {
            let mb = |bytes: u64| bytes.div_ceil(1024 * 1024);
            col()
                .key(format!("ssh-step-{at}"))
                .w_full()
                .gap(space::X2)
                .child(
                    row()
                        .w_full()
                        .gap(space::X3)
                        .center_y()
                        .child(el().w(size::MARK).child(motion::swap(
                            "step-mark",
                            Status::Running.name(),
                            parts::mark(th, Status::Running),
                        )))
                        .child(step_words(th, at, words, th.ink2)),
                )
                .child(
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
        }
        StepState::Running => line
            .child(el().w(size::MARK).child(motion::swap(
                "step-mark",
                Status::Running.name(),
                parts::mark(th, Status::Running),
            )))
            .child(step_words(th, at, words, th.ink2))
            .child(motion::appear(parts::thinking(
                th,
                dither::id::HOST,
                s.appearance.pacer.tick(),
                th.ink3,
            ))),
        StepState::Done => line
            .child(el().w(size::MARK).child(motion::swap(
                "step-mark",
                Status::Done.name(),
                parts::mark(th, Status::Done),
            )))
            .child(step_words(th, at, words, th.ink2)),
        StepState::Failed => line
            .child(el().w(size::MARK).child(motion::swap(
                "step-mark",
                Status::Failed.name(),
                parts::mark(th, Status::Failed),
            )))
            .child(step_words(th, at, words, th.ink)),
    }
}

fn steps(s: &State, th: &Theme, job: Option<&SshJob>) -> El {
    let lines: Vec<El> = match job {
        None => vec![step_line(
            s,
            th,
            0,
            StepState::Running,
            th.tr("Asking the commander"),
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

fn progress(s: &State, th: &Theme, sheet: &SshSheet, stage: &Stage) -> El {
    let target = sheet.asked.clone().unwrap_or_default();
    let job = match stage {
        Stage::Running(job) | Stage::Failed(job) | Stage::Joined(job) => Some(*job),
        _ => None,
    };
    let name = job
        .and_then(|job| job.machine.as_ref())
        .map_or(target.clone(), |machine| machine.to_string());
    let (head, lead) = match stage {
        Stage::Joined(job) => (
            localized!(th, "{name} joined", "{name} se ha unido"),
            if job.install {
                localized!(
                    th,
                    "Its service dials back on its own. Pick {name} when you start a thread.",
                    "El servicio se reconecta solo. Elige {name} al iniciar un hilo."
                )
            } else {
                localized!(
                    th,
                    "{name} stays linked while this commander runs, and links again when it starts. Add it again with Install turned on to keep it running on its own.",
                    "{name} seguirá conectado mientras el coordinador esté activo y volverá a conectarse al reiniciarlo. Para que funcione por su cuenta, añádelo otra vez con la instalación activada."
                )
            },
        ),
        Stage::Failed(_) => (
            localized!(th, "Couldn't add {target}", "No se pudo añadir {target}"),
            String::new(),
        ),
        _ => (
            localized!(th, "Adding {target}", "Añadiendo {target}"),
            th.tr("This keeps going on the commander if you close the sheet.")
                .to_owned(),
        ),
    };
    let failure = match stage {
        Stage::Failed(job) => job.failure.as_ref(),
        _ => None,
    };
    let mut body = col()
        .w_full()
        .gap(space::X4)
        .child(title(th, head).key("ssh-head"))
        .children((!lead.is_empty()).then(|| text::para(th, lead, text::READ).key("ssh-lead").color(th.ink2)))
        .child(steps(s, th, job));
    if let Some(failure) = failure {
        let said: Option<String> = failure.said.as_ref().map(|said| {
            let lines: Vec<&str> = said.lines().filter(|line| !line.trim().is_empty()).collect();
            lines[lines.len().saturating_sub(SAID_LINES)..].join("\n")
        });
        body =
            // Motion (A1): what went wrong and how to fix it rises in under the steps.
            body.child(
                motion::enter(col())
                    .key("ssh-failure")
                    .w_full()
                    .gap(space::X2)
                    .child(text::para(th, failure.message.clone(), text::READ).color(th.ink))
                    .child(
                        text::para(th, failure.fix.clone(), text::READ)
                            .key("ssh-fix")
                            .color(th.ink2),
                    )
                    // What to run, one command a line, set as code.
                    .children((!failure.run.is_empty()).then(|| {
                        glass::well(
                            th,
                            col()
                                .key("ssh-run")
                                .w_full()
                                .px(space::X4)
                                .py(space::X3)
                                .gap(space::X1)
                                .children(failure.run.iter().map(|command| {
                                    text::para(th, command.clone(), text::CODE).color(th.ink)
                                })),
                            theme::radius::CONTROL,
                        )
                    }))
                    .children(said.filter(|said| !said.is_empty()).map(|said| {
                        glass::well(
                            th,
                            col()
                                .key("ssh-said")
                                .w_full()
                                .px(space::X4)
                                .py(space::X3)
                                .child(text::para(th, said, text::CODE).color(th.ink2)),
                            theme::radius::CONTROL,
                        )
                    })),
            );
    }
    let actions = match stage {
        Stage::Failed(_) => vec![
            theme::button_keys(th, "ssh-close", th.tr("Close"), Tone::Quiet, Keys::Text("esc"))
                .on_press(State::close_ssh),
            theme::button(th, "ssh-edit", th.tr("Edit"), Tone::Secondary).on_press(State::edit_ssh),
            theme::button_keys(th, "ssh-again", th.tr("Try again"), Tone::Primary, Keys::Return)
                .on_press(State::add_over_ssh),
        ],
        Stage::Joined(_) => vec![
            theme::button_keys(th, "ssh-done", th.tr("Done"), Tone::Primary, Keys::Return)
                .on_press(State::close_ssh),
        ],
        _ => vec![
            theme::button_keys(th, "ssh-close", th.tr("Close"), Tone::Quiet, Keys::Text("esc"))
                .on_press(State::close_ssh),
        ],
    };
    body.child(parts::sheet_actions(th).children(actions))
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
        Stage::Failed(_) => "failed",
        _ => "adding",
    };
    let content = motion::screen(col().key(format!("ssh-page-{page}")).w_full().child(match stage {
        Stage::Form => form(s, th, sheet),
        _ => progress(s, th, sheet, &stage),
    }));
    Some(
        col()
            .key("ssh-dialog")
            .role("dialog")
            .label(th.tr("Add a machine over SSH"))
            .w(size::DIALOG + space::X12)
            .child(content),
    )
}
