//! Settings, Diagnostics (N3/S5): what `ftll doctor` finds on each machine, asked of the
//! commander (`machine.diagnose`), which has the machine run its own doctor; and what FTLL sends
//! anywhere, which is nothing, unless the user points the commander's OpenTelemetry export at a
//! receiver on its own machine (`diagnostics.otlp_endpoint`, drawn by the schema).
//!
//! Opening the page checks every machine that is online. A machine's findings are its latest
//! answer; "Check again" asks once more, and a second press while one is out does nothing.
//! Failures come first, then what is worth knowing, under its own label, then what is fine. A
//! finding FTLL can fix itself has the fix beside it (OpenCode, through U6's install), and the
//! machine is checked again once the fix is done.

use crate::i18n::Translate;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use ftll_client::Update;
use ftll_protocol::machine::{self, Diagnosis, Finding, MachineStatus, Remedy};
use ftll_protocol::setup::Verdict;
use ftll_protocol::{Command, MachineId, Reply, RequestId};
use rune::{El, col, el, row};

use super::view::{action_row, card};
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, motion, parts, size, space, text};

/// What the Diagnostics page holds.
#[derive(Default)]
pub struct Diagnostics {
    /// Each machine's latest findings.
    pub found: BTreeMap<MachineId, Diagnosis>,
    /// Checks out now, and the machine each asked about.
    asked: HashMap<RequestId, MachineId>,
    /// Why a machine's last check didn't happen.
    pub errors: BTreeMap<MachineId, String>,
    /// Machines with a fix running from this page, to check again when it is done.
    fixing: BTreeSet<MachineId>,
}

impl Diagnostics {
    /// A check of `machine` is out.
    pub fn checking(&self, machine: &MachineId) -> bool {
        self.request_for(machine).is_some()
    }

    pub(crate) fn request_for(&self, machine: &MachineId) -> Option<&RequestId> {
        self.asked.iter().find_map(|(id, m)| (m == machine).then_some(id))
    }
}

impl State {
    /// The page shows this check's answer in the machine's own card. A late answer
    /// after leaving the page or searching shouldn't animate an unrelated screen.
    pub(crate) fn shows_check(&self, request: &RequestId) -> bool {
        self.sidebar.settings
            && self.settings.page == ftll_protocol::settings::Page::Diagnostics
            && self.settings.query.text.trim().is_empty()
            && self.settings.diagnostics.asked.get(request).is_some_and(|id| {
                crate::machines::fleet(self).map_or_else(
                    || self.settings.diagnostics.found.contains_key(id),
                    |fleet| fleet.machine(id).is_some(),
                )
            })
    }

    /// Has `machine` run `ftll doctor` again, unless a check of it is out.
    pub fn diagnose(&mut self, machine: MachineId) {
        if self.settings.diagnostics.checking(&machine) || self.machines.installing.contains(&machine) {
            return;
        }
        let command = Command::Machine(machine::Command::Diagnose {
            machine: Some(machine.clone()),
        });
        if let Some(id) = self.send(command) {
            self.settings.diagnostics.errors.remove(&machine);
            self.settings.diagnostics.asked.insert(id, machine);
        }
    }

    /// Checks every machine that is online: what opening the page does.
    pub fn diagnose_fleet(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        let online: Vec<MachineId> = machines(self)
            .into_iter()
            .filter(|(_, online)| *online)
            .map(|(id, _)| id)
            .collect();
        for machine in online {
            self.diagnose(machine);
        }
    }

    /// Runs `fix` for a finding on `machine`, then checks it again.
    pub fn fix_finding(&mut self, machine: MachineId, fix: Remedy) {
        if self.settings.diagnostics.checking(&machine) {
            return;
        }
        match fix {
            Remedy::InstallOpencode { version } => self.install_opencode(machine.clone(), version),
        }
        if self.machines.installing.contains(&machine) {
            self.settings.diagnostics.fixing.insert(machine);
        }
    }

    pub(crate) fn diagnostics_update(&mut self, update: &Update) {
        // A fix that finished, or failed, either way: what doctor says now. The machines screen's
        // answers come first, so `installing` is already up to date.
        let done: Vec<MachineId> = self
            .settings
            .diagnostics
            .fixing
            .iter()
            .filter(|machine| !self.machines.installing.contains(*machine))
            .cloned()
            .collect();
        for machine in done {
            self.settings.diagnostics.fixing.remove(&machine);
            self.diagnose(machine);
        }
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let diagnostics = &mut self.settings.diagnostics;
        let Some(machine) = diagnostics.asked.remove(request) else {
            return;
        };
        match outcome {
            Ok(Reply::Diagnosis { diagnosis }) => {
                diagnostics.found.insert(machine, diagnosis.clone());
            }
            Ok(_) => {}
            Err(error) => {
                diagnostics.errors.insert(machine, error.message.clone());
            }
        }
    }
}

/// The fleet's machines, home first, and whether each is online. Without a fleet yet, the ones
/// with findings.
fn machines(s: &State) -> Vec<(MachineId, bool)> {
    let Some(fleet) = crate::machines::fleet(s) else {
        return s
            .settings
            .diagnostics
            .found
            .keys()
            .map(|id| (id.clone(), true))
            .collect();
    };
    let mut all: Vec<(MachineId, bool)> = fleet
        .machines
        .iter()
        .map(|m| (m.machine.id.clone(), m.machine.status == MachineStatus::Online))
        .collect();
    all.sort_by_key(|(id, _)| Some(id) != fleet.home.as_ref());
    all
}

fn mark(verdict: Verdict) -> Status {
    match verdict {
        Verdict::Ok => Status::Done,
        Verdict::Note => Status::Idle,
        Verdict::Fail => Status::Failed,
    }
}

/// How the findings came out, in a few words: "8 fine, 1 to know about".
fn tally(th: &Theme, findings: &[Finding]) -> String {
    let count = |verdict| findings.iter().filter(|f| f.verdict == verdict).count();
    let parts = [
        (count(Verdict::Fail), "failed"),
        (count(Verdict::Note), "to know about"),
        (count(Verdict::Ok), "fine"),
    ];
    let said: Vec<String> = parts
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {}", th.tr(what)))
        .collect();
    if said.is_empty() {
        th.tr("Nothing to report.").into()
    } else {
        format!("{}.", said.join(", "))
    }
}

/// The fix beside a finding: "Install OpenCode 2.4.6", or what stands in for it while it runs.
fn fix_button(s: &State, th: &Theme, machine: &MachineId, i: usize, fix: &Remedy, online: bool) -> El {
    let key = format!("fix-{machine}-{i}");
    match fix {
        Remedy::InstallOpencode { version } => {
            if s.machines.installing.contains(machine) {
                return theme::button(
                    th,
                    &key,
                    &localized!(
                        th,
                        "Installing OpenCode {version}",
                        "Instalando OpenCode {version}"
                    ),
                    Tone::Quiet,
                )
                .disabled(true);
            }
            let (id, fix) = (machine.clone(), fix.clone());
            let button = theme::button(
                th,
                &key,
                &localized!(th, "Install OpenCode {version}", "Instalar OpenCode {version}"),
                Tone::Secondary,
            );
            if online && !s.settings.diagnostics.checking(machine) {
                button.on_press(move |s: &mut State| s.fix_finding(id.clone(), fix.clone()))
            } else {
                button.opacity(0.4).disabled(true)
            }
        }
    }
}

/// A finding: its mark (none for what is worth knowing), its sentence with commands set in mono,
/// and the fix FTLL can run for it.
fn finding_row(s: &State, th: &Theme, machine: &MachineId, online: bool, i: usize, finding: &Finding) -> El {
    let mark = match finding.verdict {
        Verdict::Note => el().w(size::MARK),
        verdict => {
            // Each silhouette has different pixels. Never move one mark's pixels
            // into the next when the verdict changes.
            let status = mark(verdict);
            el().w(size::MARK)
                .pt(space::X1)
                .child(motion::screen(parts::mark(th, status).key(status.name())))
        }
    };
    row()
        .key(format!("finding-{machine}-{i}"))
        .w_full()
        .px(space::X5)
        .py(space::X3)
        .gap(space::X3)
        .child(mark)
        .child(
            col().grow(1.0).shrink().min_w(0.0).child(motion::screen(
                crate::onboarding::view::prose(th, &finding.sentence, text::UI, th.ink2)
                    .key(format!("sentence-{}", rune::memo::digest(&finding.sentence).0)),
            )),
        )
        .children(
            finding
                .fix
                .as_ref()
                // At its own height, beside the sentence's first line, however many lines it takes.
                .map(|fix| fix_button(s, th, machine, i, fix, online).self_start()),
        )
}

/// "Check again", or what stands in for it while doctor runs.
fn control(s: &State, th: &Theme, machine: &MachineId, online: bool) -> El {
    let checking = s.settings.diagnostics.checking(machine);
    let form = if checking { "running" } else { "rest" };
    let child = if checking {
        row()
            .h(space::X8)
            .center_y()
            .child(parts::state(th, Status::Running, th.tr("Checking")))
    } else {
        let label = if s.settings.diagnostics.found.contains_key(machine) {
            th.tr("Check again")
        } else {
            th.tr("Check")
        };
        let id = machine.clone();
        let button = theme::button(th, &format!("diagnose-{machine}"), label, Tone::Secondary);
        if online && !s.machines.installing.contains(machine) {
            button.on_press(move |s: &mut State| s.diagnose(id.clone()))
        } else {
            button.opacity(0.4).disabled(true)
        }
    };
    // Checking and Check again share a line. Replace both at once so
    // their letters never cross and the control never blinks empty.
    motion::replace(
        row()
            .key(format!("diagnose-control-{machine}.{form}"))
            .child(child),
    )
}

fn machine_card(s: &State, th: &Theme, machine: &MachineId, online: bool) -> El {
    let diagnostics = &s.settings.diagnostics;
    let found = diagnostics.found.get(machine);
    let (title, about) = match (found, diagnostics.errors.get(machine)) {
        (_, Some(error)) => (
            th.tr("The check didn't run").to_owned(),
            format!("{}.", error.trim_end_matches('.')),
        ),
        (Some(found), None) => (
            match s.sidebar.clock {
                Some(now) => localized!(
                    th,
                    "Checked {}",
                    "Se comprobó {}",
                    super::backups::when(th.language, Some(now), found.at).to_lowercase()
                ),
                None => th.tr("Checked").to_owned(),
            },
            tally(th, &found.findings),
        ),
        (None, None) if !online => (
            th.tr("Offline").to_owned(),
            th.tr("Its checks run on it, so they wait until it's back.")
                .to_owned(),
        ),
        (None, None) => (th.tr("Not checked yet").to_owned(), String::new()),
    };
    let mut rows = vec![
        action_row(th, &title, &about, control(s, th, machine, online))
            .key(format!("diagnose-head-{machine}")),
    ];
    if let Some(found) = found {
        // What needs doing first, then what to know under its label, then what is fine; doctor's
        // order within each.
        let of = |verdict: Verdict| {
            found
                .findings
                .iter()
                .enumerate()
                .filter(move |(_, finding)| finding.verdict == verdict)
        };
        rows.extend(of(Verdict::Fail).map(|(i, f)| finding_row(s, th, machine, online, i, f)));
        let notes: Vec<El> = of(Verdict::Note)
            .map(|(i, f)| finding_row(s, th, machine, online, i, f).py(space::X1))
            .collect();
        if !notes.is_empty() {
            rows.push(
                col()
                    .key(format!("findings-notes-{machine}"))
                    .w_full()
                    .py(space::X2)
                    .child(
                        row()
                            .px(space::X5)
                            .pt(space::X1)
                            .gap(space::X3)
                            .child(el().w(size::MARK))
                            .child(text::line(th, th.tr("To know about"), text::UI_STRONG).color(th.ink3)),
                    )
                    .children(notes),
            );
        }
        rows.extend(of(Verdict::Ok).map(|(i, f)| finding_row(s, th, machine, online, i, f)));
    }
    // Clip the findings to the room the card has made, so they never paint over
    // the following machine while its heading moves down.
    card(th, &crate::machines::name_of(s, machine), rows).clip_rounded(0.0)
}

/// The page's cards: a card of findings per machine, what FTLL sends, then `export`, the
/// OpenTelemetry setting the schema draws.
pub fn page(s: &State, th: &Theme, export: Vec<El>) -> Vec<El> {
    let mut out: Vec<El> = machines(s)
        .into_iter()
        .map(|(machine, online)| machine_card(s, th, &machine, online))
        .collect();
    out.push(card(
        th,
        th.tr("Usage data"),
        vec![
            col()
                .key("diagnostics-telemetry")
                .w_full()
                .px(space::X5)
                .py(space::X4)
                .gap(space::X1)
                .child(text::line(th, th.tr("Local export is off by default"), text::UI_STRONG).color(th.ink))
                .child(
                    text::para(
                        th,
                        th.tr("FTLL has no hosted telemetry. DO_NOT_TRACK=1 or OTEL_SDK_DISABLED=true on the commander disables local export too."),
                        text::UI,
                    )
                    .color(th.ink3),
                ),
        ],
    ));
    out.extend(export);
    out
}
