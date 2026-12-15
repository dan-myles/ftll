//! Automations, as the app shows them (`docs/COMMANDER.md` §3.6): a screen in the main column
//! listing every automation of a project (or of every project) with when it fires next, how it
//! last went, and pause or resume; and an editor that says the schedule in plain words with its
//! next three fire times, which the commander works out (`automation.preview`), since it owns the
//! clock and the tz database.
//!
//! Reached from a swarm's page (its Automations section), and from ⌘K ([`ACTIONS`]). Every change
//! is an `automation.*` command; what changed comes back on `subscribe_automations`.
//!
//! - [`view`]: the screen, its rows and the editor.
//! - [`scenes`]: the list, the editor, and a paused automation.

use crate::i18n::Translate;
pub mod scenes;
pub mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::automation::{
    self as auto, Action, Automation, AutomationId, Draft, Ending, Preview, Schedule, Template, Trigger,
    Weekday,
};
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId};
use rune::TextEdit;

use crate::app::State;
use crate::keys::actions::{Action as KeyAction, Group};

/// What a trigger is, as the editor picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum When {
    #[default]
    Schedule,
    ThreadFinished,
    PrChanged,
    Webhook,
}

impl When {
    pub const ALL: [When; 4] = [
        When::Schedule,
        When::ThreadFinished,
        When::PrChanged,
        When::Webhook,
    ];

    pub fn name(self) -> &'static str {
        match self {
            When::Schedule => "On a schedule",
            When::ThreadFinished => "A thread ends",
            When::PrChanged => "A pull request changes",
            When::Webhook => "A webhook",
        }
    }
}

/// How a schedule repeats, as the editor picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Every,
    Daily,
    Once,
}

impl Repeat {
    pub const ALL: [Repeat; 3] = [Repeat::Every, Repeat::Daily, Repeat::Once];

    pub fn name(self) -> &'static str {
        match self {
            Repeat::Every => "Every",
            Repeat::Daily => "At a time",
            Repeat::Once => "Once",
        }
    }
}

/// An interval's unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Unit {
    Minutes,
    #[default]
    Hours,
    Days,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Minutes, Unit::Hours, Unit::Days];

    pub fn name(self) -> &'static str {
        match self {
            Unit::Minutes => "minutes",
            Unit::Hours => "hours",
            Unit::Days => "days",
        }
    }

    fn ms(self) -> u64 {
        match self {
            Unit::Minutes => 60_000,
            Unit::Hours => 3_600_000,
            Unit::Days => 86_400_000,
        }
    }
}

/// What an automation does, as the editor picks it. Continuing a thread is what agents' own
/// follow-ups do; they set those through their tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Then {
    #[default]
    StartThread,
    WakeSwarm,
}

impl Then {
    pub const ALL: [Then; 2] = [Then::StartThread, Then::WakeSwarm];

    pub fn name(self) -> &'static str {
        match self {
            Then::StartThread => "Start a thread",
            Then::WakeSwarm => "Wake the swarm",
        }
    }
}

/// The editor: one automation being made or changed.
#[derive(Debug, Clone)]
pub struct Editor {
    /// The automation it changes; a new one when `None`.
    pub editing: Option<AutomationId>,
    pub project: ProjectId,
    pub name: TextEdit,
    pub when: When,
    pub repeat: Repeat,
    pub every: TextEdit,
    pub unit: Unit,
    pub time: TextEdit,
    pub date: TextEdit,
    pub days: [bool; 7],
    pub timezone: TextEdit,
    pub ending: Ending,
    pub then: Then,
    pub brief: TextEdit,
    pub model: TextEdit,
    pub machine: Option<MachineId>,
    pub hint: TextEdit,
    /// The commander's words and next fire times for [`Editor::schedule`], or why it can't fire.
    pub preview: Option<Result<Preview, String>>,
    /// The preview asked for last, and the schedule it is for: a reply to any other is stale.
    pub previewing: Option<(RequestId, Schedule)>,
    /// A save on its way.
    pub saving: Option<RequestId>,
    pub error: Option<String>,
}

fn edit(text: impl Into<String>) -> TextEdit {
    TextEdit::new(text.into())
}

impl Editor {
    /// A new automation for `project`: every hour, starting a thread.
    pub fn new(project: ProjectId, timezone: &str) -> Self {
        Self {
            editing: None,
            project,
            name: TextEdit::default(),
            when: When::default(),
            repeat: Repeat::default(),
            every: edit("1"),
            unit: Unit::default(),
            time: edit("09:00"),
            date: TextEdit::default(),
            days: [true, true, true, true, true, false, false],
            timezone: edit(timezone),
            ending: Ending::default(),
            then: Then::default(),
            brief: TextEdit::default(),
            model: TextEdit::default(),
            machine: None,
            hint: TextEdit::default(),
            preview: None,
            previewing: None,
            saving: None,
            error: None,
        }
    }

    /// The editor for `a`, filled from it.
    pub fn of(a: &Automation, timezone: &str) -> Self {
        let mut e = Self::new(a.project.clone(), timezone);
        e.editing = Some(a.id.clone());
        e.name = edit(a.name.clone());
        match &a.trigger {
            Trigger::Schedule { schedule } => {
                e.when = When::Schedule;
                match schedule {
                    Schedule::Interval { every_ms } => {
                        e.repeat = Repeat::Every;
                        let unit = Unit::ALL
                            .into_iter()
                            .rev()
                            .find(|u| every_ms.is_multiple_of(u.ms()))
                            .unwrap_or(Unit::Minutes);
                        e.unit = unit;
                        e.every = edit((every_ms / unit.ms()).to_string());
                    }
                    Schedule::FixedTime {
                        time,
                        weekdays,
                        timezone,
                    } => {
                        e.repeat = Repeat::Daily;
                        e.time = edit(time.clone());
                        e.days = if weekdays.is_empty() {
                            [true; 7]
                        } else {
                            std::array::from_fn(|i| weekdays.contains(&Weekday::ALL[i]))
                        };
                        e.timezone = edit(timezone.clone());
                    }
                    Schedule::Once { date, time, timezone } => {
                        e.repeat = Repeat::Once;
                        e.date = edit(date.clone());
                        e.time = edit(time.clone());
                        e.timezone = edit(timezone.clone());
                    }
                }
            }
            Trigger::ThreadFinished { ending, .. } => {
                e.when = When::ThreadFinished;
                e.ending = *ending;
            }
            Trigger::PrChanged { .. } => e.when = When::PrChanged,
            // Issues agents file (I1): made by agents; the editor keeps it as it is.
            Trigger::Webhook | Trigger::TaskChanged { .. } | Trigger::IssueFiled => e.when = When::Webhook,
        }
        match &a.action {
            Action::StartThread { template } => {
                e.then = Then::StartThread;
                e.brief = edit(template.brief.clone());
                e.model = edit(template.model.clone().unwrap_or_default());
                e.machine = template.machine.clone();
            }
            Action::WakeSwarm { hint, .. } => {
                e.then = Then::WakeSwarm;
                e.hint = edit(hint.clone());
            }
            // Kinds the editor doesn't make keep their action unless it is changed here.
            Action::ContinueThread { message, .. } => e.brief = edit(message.clone()),
            // Batches (H10): its brief is edited here; the rest of the batch is kept.
            Action::LaunchSwarm(batch) => e.brief = edit(batch.brief.clone()),
        }
        e
    }

    /// The schedule the fields say, when they say one.
    pub fn schedule(&self) -> Option<Schedule> {
        if self.when != When::Schedule {
            return None;
        }
        let zone = self.timezone.text.trim().to_owned();
        Some(match self.repeat {
            Repeat::Every => {
                let n: u64 = self.every.text.trim().parse().ok().filter(|n| *n > 0)?;
                Schedule::Interval {
                    every_ms: n.checked_mul(self.unit.ms())?,
                }
            }
            Repeat::Daily => Schedule::FixedTime {
                time: self.time.text.trim().to_owned(),
                weekdays: if self.days.iter().all(|d| *d) {
                    Vec::new()
                } else {
                    Weekday::ALL
                        .into_iter()
                        .zip(self.days)
                        .filter_map(|(day, on)| on.then_some(day))
                        .collect()
                },
                timezone: zone,
            },
            Repeat::Once => Schedule::Once {
                date: self.date.text.trim().to_owned(),
                time: self.time.text.trim().to_owned(),
                timezone: zone,
            },
        })
    }

    /// The draft the fields make, or what is missing.
    pub fn draft(
        &self,
        language: crate::theme::Language,
        keep: Option<&Automation>,
    ) -> Result<Draft, String> {
        let trigger = match self.when {
            When::Schedule => Trigger::Schedule {
                schedule: self
                    .schedule()
                    .ok_or(language.tr("Say how often, as a whole number."))?,
            },
            When::ThreadFinished => Trigger::ThreadFinished {
                ending: self.ending,
                thread: None,
            },
            When::PrChanged => Trigger::PrChanged { thread: None },
            When::Webhook => Trigger::Webhook,
        };
        let action = match (self.then, keep.map(|a| &a.action)) {
            // An agent's follow-up keeps continuing its thread, with the message as edited.
            (_, Some(Action::ContinueThread { thread, .. })) => Action::ContinueThread {
                thread: thread.clone(),
                message: self.brief.text.trim().to_owned(),
            },
            // Batches (H10): a batch keeps everything but its brief, as edited.
            (_, Some(Action::LaunchSwarm(batch))) => {
                Action::LaunchSwarm(Box::new(ftll_protocol::automation::BatchAction {
                    brief: self.brief.text.trim().to_owned(),
                    ..(**batch).clone()
                }))
            }
            (Then::StartThread, kept) => Action::StartThread {
                template: Template {
                    title: None,
                    brief: self.brief.text.trim().to_owned(),
                    model: Some(self.model.text.trim().to_owned()).filter(|m| !m.is_empty()),
                    machine: self.machine.clone(),
                    // The named swarm it joins stays as it was.
                    captain: match kept {
                        Some(Action::StartThread { template }) => template.captain.clone(),
                        _ => None,
                    },
                },
            },
            (Then::WakeSwarm, kept) => Action::WakeSwarm {
                hint: self.hint.text.trim().to_owned(),
                captain: match kept {
                    Some(Action::WakeSwarm { captain, .. }) => captain.clone(),
                    _ => None,
                },
            },
        };
        let draft = Draft {
            name: self.name.text.trim().to_owned(),
            trigger,
            action,
        };
        draft.check().map(|()| draft).map_err(|e| sentence(&e))
    }
}

/// `text` as a sentence: a capital first, a full stop last.
fn sentence(text: &str) -> String {
    let mut chars = text.trim().chars();
    let mut out: String = chars
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// A request the screen waits on, and what it was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Save,
    Preview,
    Other,
}

/// What the Automations screen holds between frames.
#[derive(Debug, Default)]
pub struct AutomationsUi {
    pub open: bool,
    /// The project it shows; every project when `None`.
    pub project: Option<ProjectId>,
    pub editor: Option<Editor>,
    /// A webhook automation's secret, shown once after it is made: its id and the secret.
    pub secret: Option<(AutomationId, String)>,
    pub asked: HashMap<RequestId, Asked>,
    pub error: Option<String>,
    /// The row under the pointer, which shows pause or resume.
    pub hovered: Option<AutomationId>,
}

impl State {
    /// Every automation the commander sent, of the shown project or of every project.
    pub fn automations_shown(&self) -> Vec<&Automation> {
        let project = self.hub.automations.project.as_ref();
        self.store
            .automations
            .automations
            .iter()
            .filter(|a| project.is_none_or(|p| &a.project == p))
            .collect()
    }

    /// Opens the Automations screen for `project` (every project when `None`).
    pub fn open_automations(&mut self, project: Option<ProjectId>) {
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        self.machines.open = false;
        // Pull requests (N3)
        self.close_pulls();
        self.sidebar.settings = false;
        let ui = &mut self.hub.automations;
        ui.open = true;
        ui.project = project;
        ui.error = None;
    }

    pub fn close_automations(&mut self) {
        let ui = &mut self.hub.automations;
        ui.open = false;
        ui.editor = None;
        ui.secret = None;
    }

    /// The project a new automation is for: the shown one, else the open swarm's or thread's,
    /// else the first.
    fn automation_project(&self) -> Option<ProjectId> {
        self.hub
            .automations
            .project
            .clone()
            .or_else(|| self.swarm_project())
            .or_else(|| self.store.shell.projects.first().map(|p| p.id.clone()))
    }

    fn zone(&self) -> String {
        let zone = &self.store.automations.timezone;
        if zone.is_empty() {
            "UTC".into()
        } else {
            zone.clone()
        }
    }

    /// Opens the editor for a new automation.
    pub fn new_automation(&mut self) {
        let Some(project) = self.automation_project() else {
            self.hub.automations.error = Some(
                self.tr("Add a project first: an automation belongs to one.")
                    .into(),
            );
            return;
        };
        if !self.hub.automations.open {
            let shown = self.hub.automations.project.clone();
            self.open_automations(shown);
        }
        let zone = self.zone();
        self.hub.automations.secret = None;
        self.hub.automations.editor = Some(Editor::new(project, &zone));
    }

    /// Opens the editor on `id`.
    pub fn edit_automation(&mut self, id: &AutomationId) {
        let zone = self.zone();
        if let Some(a) = self.store.automations.get(id) {
            self.hub.automations.secret = None;
            self.hub.automations.editor = Some(Editor::of(a, &zone));
        }
    }

    pub fn cancel_automation_edit(&mut self) {
        self.hub.automations.editor = None;
    }

    fn ask_automation(&mut self, command: auto::Command, what: Asked) -> Option<RequestId> {
        let request = self.send(Command::Automation(command))?;
        self.hub.automations.asked.insert(request.clone(), what);
        Some(request)
    }

    /// Saves the editor: a create or an update. It closes when the commander accepts.
    pub fn save_automation(&mut self) {
        let Some(editor) = &self.hub.automations.editor else {
            return;
        };
        if editor.saving.is_some() {
            return;
        }
        let keep = editor
            .editing
            .as_ref()
            .and_then(|id| self.store.automations.get(id));
        let draft = match editor.draft(self.language(), keep) {
            Ok(draft) => draft,
            Err(error) => {
                if let Some(editor) = &mut self.hub.automations.editor {
                    editor.error = Some(error);
                }
                return;
            }
        };
        let command = match &editor.editing {
            Some(automation) => auto::Command::Update {
                automation: automation.clone(),
                draft,
            },
            None => auto::Command::Create {
                project: editor.project.clone(),
                draft,
            },
        };
        let request = self.ask_automation(command, Asked::Save);
        if let Some(editor) = &mut self.hub.automations.editor {
            editor.error = None;
            editor.saving = request;
        }
    }

    pub fn pause_automation(&mut self, automation: AutomationId) {
        self.ask_automation(auto::Command::Pause { automation }, Asked::Other);
    }

    pub fn resume_automation(&mut self, automation: AutomationId) {
        self.ask_automation(auto::Command::Resume { automation }, Asked::Other);
    }

    pub fn run_automation(&mut self, automation: AutomationId) {
        self.ask_automation(auto::Command::Run { automation }, Asked::Other);
    }

    pub fn delete_automation(&mut self, automation: AutomationId) {
        if self
            .hub
            .automations
            .editor
            .as_ref()
            .is_some_and(|e| e.editing.as_ref() == Some(&automation))
        {
            self.hub.automations.editor = None;
        }
        self.ask_automation(auto::Command::Delete { automation }, Asked::Other);
    }

    /// A webhook's new secret, shown once.
    pub fn rotate_automation_secret(&mut self, automation: AutomationId) {
        self.ask_automation(auto::Command::RotateSecret { automation }, Asked::Other);
    }

    pub fn dismiss_automation_secret(&mut self) {
        self.hub.automations.secret = None;
    }

    /// Answers to the screen's requests. Each is bound to the request that asked: a preview for
    /// a schedule since edited, or for an editor since closed, is dropped.
    pub(crate) fn automations_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(what) = self.hub.automations.asked.remove(request) else {
            return;
        };
        let ui = &mut self.hub.automations;
        match (what, outcome) {
            (Asked::Preview, outcome) => {
                let Some(editor) = &mut ui.editor else { return };
                if editor.previewing.as_ref().map(|(r, _)| r) != Some(request) {
                    return;
                }
                editor.preview = Some(match outcome {
                    Ok(Reply::Automation(auto::Reply::Preview { preview })) => Ok(preview.clone()),
                    Ok(other) => Err(localized!(
                        language,
                        "The commander answered {other:?}.",
                        "El coordinador respondió {other:?}."
                    )),
                    Err(error) => Err(sentence(&error.message)),
                });
            }
            (Asked::Save, outcome) => {
                let current = ui.editor.as_ref().and_then(|e| e.saving.as_ref()) == Some(request);
                match outcome {
                    Ok(reply) => {
                        if let Reply::Automation(auto::Reply::Created {
                            automation,
                            secret: Some(secret),
                        }) = reply
                        {
                            ui.secret = Some((automation.clone(), secret.clone()));
                        }
                        if current {
                            ui.editor = None;
                        }
                    }
                    Err(error) => {
                        if let Some(editor) = ui.editor.as_mut().filter(|_| current) {
                            editor.saving = None;
                            editor.error = Some(sentence(&error.message));
                        }
                    }
                }
            }
            (Asked::Other, outcome) => match outcome {
                Ok(Reply::Automation(auto::Reply::Created {
                    automation,
                    secret: Some(secret),
                })) => ui.secret = Some((automation.clone(), secret.clone())),
                Ok(_) => ui.error = None,
                Err(error) => ui.error = Some(sentence(&error.message)),
            },
        }
    }
}

/// Asks the commander for the editor's schedule in words, whenever the fields name a schedule
/// other than the one last asked about. Once per change, never per frame.
pub fn poll(s: &mut State) -> bool {
    // Not connected (or a headless scene): nothing to ask, and no notice for it.
    if s.outbox.is_none() {
        return false;
    }
    let Some(editor) = &s.hub.automations.editor else {
        return false;
    };
    let Some(schedule) = editor.schedule() else {
        let had = editor.preview.is_some() || editor.previewing.is_some();
        if let Some(editor) = &mut s.hub.automations.editor {
            editor.preview = None;
            editor.previewing = None;
        }
        return had;
    };
    if editor
        .previewing
        .as_ref()
        .is_some_and(|(_, asked)| asked == &schedule)
    {
        return false;
    }
    let request = s.ask_automation(
        auto::Command::Preview {
            schedule: schedule.clone(),
        },
        Asked::Preview,
    );
    if let Some(editor) = &mut s.hub.automations.editor {
        editor.previewing = request.map(|r| (r, schedule));
    }
    false
}

/// What an automation does, in words: "Starts a thread on studio", "Wakes the swarm".
pub fn action_words(s: &State, action: &Action) -> String {
    match action {
        Action::StartThread { template } => match &template.machine {
            Some(machine) => localized!(s, "starts a thread on {machine}", "inicia un hilo en {machine}"),
            None => s.tr("starts a thread").into(),
        },
        Action::WakeSwarm { captain: None, .. } => s.tr("wakes the swarm").into(),
        Action::WakeSwarm {
            captain: Some(captain),
            ..
        } => match s.captain(captain) {
            Some(found) => localized!(s, "wakes {}", "activa {}", found.name),
            None => s.tr("wakes a named swarm").into(),
        },
        Action::ContinueThread { thread, .. } => {
            let title = s
                .store
                .shell
                .thread(thread)
                .map(|t| t.title.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| s.tr("its thread").into());
            localized!(s, "continues {title}", "continúa {title}")
        }
        // Batches (H10)
        Action::LaunchSwarm(batch) => match (&batch.items_from, batch.items.len()) {
            (Some(_), _) => s.tr("starts a batch from the webhook's items").into(),
            (None, 1) => s.tr("starts a batch of 1").into(),
            (None, n) => localized!(s, "starts a batch of {n}", "inicia un lote de {n}"),
        },
    }
}

/// The Automations slice of the action registry (`crate::keys::actions::AREAS`).
pub const ACTIONS: &[KeyAction] = &[
    KeyAction {
        id: "automations.show",
        title: "Show automations",
        group: Group::Swarms,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s, _| {
            let project = s.hub.open.clone();
            s.open_automations(project);
        },
    },
    KeyAction {
        id: "automations.new",
        title: "New automation",
        group: Group::Swarms,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s, _| s.new_automation(),
    },
];
