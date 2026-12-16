//! Dreaming (unit H8): a swarm consolidating its memory while you're away, in its Memory tab.
//! The commander runs the dreams (`ftll_protocol::hub::dream`) and sends each swarm's on its hub;
//! this draws them and asks for `dream.*`.
//!
//! - **The card** ([`card`]), at the top of the Memory tab, is A1's `parts::dream` fed by the real
//!   run: the band drifts while the dream runs (the live pacer steps it, [`live`]), each file
//!   arrives as the worker reaches it and settles when its revision lands, and the card settles
//!   in place when the dream ends. An ended dream's card stays for the visit to the tab that
//!   first shows it ended, then leaves (docs/DESIGN.md §20.4).
//! - **The list** ([`view`], "Dreams" in the index): what starts a dream and when, "Dream now",
//!   and every run with the files it revised, what it proposed and "Revert this run".
//! - Answers are used only while they still fit: the same swarm.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::hub::dream::{self as wire, Config, Dreams, Run, RunState, StepState, Trigger};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, col, row};

use super::overview::ago;
use crate::app::State;
use crate::theme::parts::{self, Dream, DreamStep, Tone};
use crate::theme::{self, Status, Theme, glass, space, text};

mod progress;
pub mod scenes;
#[cfg(test)]
mod tests;

/// What a request in flight asked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Start(ProjectId),
    Revert(ProjectId, u64),
    Stop(ProjectId),
    Configure(ProjectId),
}

/// What the dreams hold between frames.
#[derive(Debug, Default)]
pub struct DreamsUi {
    /// The reader reports scroll offsets at paint time, without rebuilding the view.
    band_hidden: std::rc::Rc<std::cell::Cell<bool>>,
    /// Per swarm, the ended dream whose card shows on this visit to the Memory tab.
    pub card: HashMap<ProjectId, u64>,
    /// Per swarm, the newest ended dream a visit has shown.
    pub seen: HashMap<ProjectId, u64>,
    asked: HashMap<RequestId, Asked>,
    /// A start or revert in flight: its button waits for the answer.
    pub busy: Option<String>,
    /// Why the last start, revert or change didn't go.
    pub error: Option<String>,
}

/// The dream the card shows for `dreams`: the live one, else the newest ended one this visit
/// shows.
fn shown<'a>(s: &State, project: &ProjectId, dreams: &'a Dreams) -> Option<&'a Run> {
    if let Some(live) = dreams.live() {
        return Some(live);
    }
    let newest = dreams.runs.first()?;
    (s.hub.dreams.card.get(project) == Some(&newest.id) && newest.state != RunState::Reverted)
        .then_some(newest)
}

/// Whether a dream's band drifts on screen: the open swarm's Memory tab shows a live dream.
pub fn live(s: &State) -> bool {
    !s.hub.dreams.band_hidden.get() && drifting(s)
}

fn drifting(s: &State) -> bool {
    s.memory_hides_chat()
        && s.appearance.texture != theme::Texture::Off
        && s.hub
            .memory
            .project
            .as_ref()
            .and_then(|p| s.hub_of(p))
            .is_some_and(|hub| hub.dream.live().is_some())
}

/// Only the band drifts. Its position in the reader is independent of how
/// many revisions follow it. Wake on re-entry without rebuilding on scroll.
pub(super) fn watch_band(s: &State, reader: El, top: f32) -> El {
    if s.motion.reduced() || !drifting(s) {
        return reader;
    }
    let hidden = s.hub.dreams.band_hidden.clone();
    let wake = s.motion.waker.clone();
    reader.on_scroll_offset(move |at| {
        let outside = at.offset[1] >= top + parts::BAND || at.offset[1] + at.drawn[1] <= top;
        if hidden.replace(outside)
            && !outside
            && let Some(wake) = &wake
        {
            wake();
        }
    })
}

impl DreamsUi {
    /// Motion (A1): whether `request` is a dream started, reverted or configured: every ask is.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request)
    }
}

impl State {
    fn dream_ask(&mut self, command: wire::Command, asked: Asked) {
        if let Some(id) = self.send(Command::Dream(command)) {
            self.hub.dreams.asked.insert(id, asked);
        }
    }

    /// A visit to the Memory tab begins: an ended dream not shown yet gets this visit's card.
    pub(crate) fn dreams_visit(&mut self, project: &ProjectId) {
        let newest = self
            .hub_of(project)
            .and_then(|hub| hub.dream.runs.first())
            .map(|run| (run.id, run.state));
        let dreams = &mut self.hub.dreams;
        dreams.error = None;
        match newest {
            // A dream running, or one ended that no visit showed yet.
            Some((id, state)) if state.live() || dreams.seen.get(project) != Some(&id) => {
                dreams.seen.insert(project.clone(), id);
                dreams.card.insert(project.clone(), id);
            }
            _ => {
                dreams.card.remove(project);
            }
        }
    }

    /// On each hub snapshot: a dream live while its tab shows keeps its card when it ends.
    pub(crate) fn dreams_sync(&mut self) {
        if !self.memory_hides_chat() {
            return;
        }
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        let live = self.hub_of(&project).and_then(|h| h.dream.live()).map(|r| r.id);
        if let Some(id) = live {
            self.hub.dreams.seen.insert(project.clone(), id);
            self.hub.dreams.card.insert(project, id);
        }
    }

    /// Dream now, on the open Memory tab's swarm, or the project a swarm action names.
    pub fn dream_now(&mut self, project: ProjectId) {
        if self.hub.dreams.busy.is_some() {
            return;
        }
        self.hub.dreams.busy = Some("start".into());
        self.hub.dreams.error = None;
        self.dream_ask(
            wire::Command::Start {
                project: project.clone(),
            },
            Asked::Start(project),
        );
    }

    fn dream_stop(&mut self, project: ProjectId, run: u64) {
        if self.hub.dreams.busy.is_some()
            || self.hub.memory.project.as_ref() != Some(&project)
            || self.hub_of(&project).and_then(|h| h.dream.live()).map(|r| r.id) != Some(run)
        {
            return;
        }
        self.hub.dreams.busy = Some(format!("stop-{run}"));
        self.hub.dreams.error = None;
        self.dream_ask(
            wire::Command::Stop {
                project: project.clone(),
                run,
            },
            Asked::Stop(project),
        );
    }

    /// Reverts dream `run` of the Memory tab's swarm.
    pub fn dream_revert(&mut self, run: u64) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        if self.hub.dreams.busy.is_some() {
            return;
        }
        self.hub.dreams.busy = Some(format!("revert-{run}"));
        self.hub.dreams.error = None;
        self.dream_ask(
            wire::Command::Revert {
                project: project.clone(),
                run,
            },
            Asked::Revert(project, run),
        );
    }

    /// Turns the Memory tab's swarm's nightly or idle dreams on or off.
    pub fn dream_toggle(&mut self, nightly: bool) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        let Some(mut config) = self.hub_of(&project).map(|h| h.dream.config.clone()) else {
            return;
        };
        if nightly {
            config.nightly = !config.nightly;
        } else {
            config.idle = !config.idle;
        }
        self.dream_ask(
            wire::Command::Configure {
                project: project.clone(),
                config,
            },
            Asked::Configure(project),
        );
    }

    /// Answers to `dream.*`, used while they fit the swarm the tab shows.
    pub(crate) fn dreams_update(&mut self, update: &Update) {
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.hub.dreams.asked.remove(request) else {
            return;
        };
        let dreams = &mut self.hub.dreams;
        if matches!(asked, Asked::Start(_) | Asked::Stop(_) | Asked::Revert(..)) {
            dreams.busy = None;
        }
        let project = match &asked {
            Asked::Start(p) | Asked::Stop(p) | Asked::Revert(p, _) | Asked::Configure(p) => p,
        };
        if self.hub.memory.project.as_ref() != Some(project) {
            return;
        }
        match outcome {
            Ok(Reply::Dream(_) | Reply::Accepted) => self.hub.dreams.error = None,
            Ok(_) => {}
            Err(error) => self.hub.dreams.error = Some(error.message.clone()),
        }
    }
}

/// How a step reads on the card: its path and what is happening to it, or what it did.
fn step_words(th: &Theme, run: &Run, step: &wire::Step) -> (String, String) {
    let path = if step.path == wire::INPUTS {
        th.tr("journal and activity").to_owned()
    } else {
        step.path.clone()
    };
    let meta = match (step.path == wire::INPUTS, step.state) {
        (true, StepState::Reading) => th.tr("reading").to_owned(),
        (true, StepState::Done) => entries(th, run.inputs as usize),
        (false, StepState::Reading) => th.tr("rewriting").to_owned(),
        (false, StepState::Done) if step.before == 0 => {
            localized!(th, "revision {} · new", "revisión {} · nueva", step.after)
        }
        (false, StepState::Done) => localized!(
            th,
            "revision {} · {}",
            "revisión {} · {}",
            step.after,
            if step.writes == 1 {
                th.tr("1 edit").to_owned()
            } else {
                localized!(th, "{} edits", "{} cambios", step.writes)
            }
        ),
    };
    (path, meta)
}

fn entries(th: &Theme, n: usize) -> String {
    match n {
        0 => th.tr("nothing new").into(),
        1 => th.tr("1 entry read").into(),
        n => localized!(th, "{n} entries read", "{n} entradas leídas"),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What an ended dream changed, in one sentence.
fn outcome(th: &Theme, run: &Run) -> String {
    let files = run.revised().count();
    let mut parts = vec![localized!(
        th,
        "{} revised",
        "Se revisaron {}",
        plural(files, th.tr("file"), th.tr("files"))
    )];
    if !run.tasks.is_empty() {
        parts.push(localized!(
            th,
            "{} proposed",
            "Propuestas: {}",
            plural(run.tasks.len(), th.tr("task"), th.tr("tasks"))
        ));
    }
    if !run.habits.is_empty() {
        parts.push(localized!(
            th,
            "{} proposed",
            "Propuestas: {}",
            plural(run.habits.len(), th.tr("habit"), th.tr("habits"))
        ));
    }
    parts.join(", ")
}

/// The head of a dream, as the card and the list read it.
fn head(th: &Theme, run: &Run, now: i64) -> String {
    let when = |at: Option<i64>| match ago(now, at.unwrap_or(run.started)).as_str() {
        "now" => th.tr("just now").to_owned(),
        short => localized!(th, "{short} ago", "hace {short}"),
    };
    match run.state {
        RunState::Starting | RunState::Running => th.tr("Dreaming").into(),
        RunState::Finished => localized!(th, "Dreamt {}", "Consolidación completada {}", when(run.ended)),
        RunState::Partial => localized!(
            th,
            "Dreamt in part, {}",
            "Consolidación parcial, {}",
            when(run.ended)
        ),
        RunState::Failed => localized!(
            th,
            "Couldn't dream, {}",
            "Error al consolidar, {}",
            when(run.ended)
        ),
        RunState::Reverted => localized!(th, "Reverted {}", "Reversión completada {}", when(run.reverted)),
    }
}

/// The dream's card for the Memory tab's swarm, while it runs or on the visit after it ended.
pub fn card(s: &State, th: &Theme) -> Option<El> {
    let project = s.hub.memory.project.as_ref()?;
    let dreams = &s.hub_of(project)?.dream;
    let run = shown(s, project, dreams)?;
    if s.hub.memory.pick == super::memory::Pick::Dreams {
        return Some(progress::view(s, th, run));
    }
    let live = run.state.live();
    let words: Vec<(String, String)> = run.steps.iter().map(|step| step_words(th, run, step)).collect();
    let steps: Vec<DreamStep> = run
        .steps
        .iter()
        .zip(&words)
        .map(|(step, (name, meta))| DreamStep {
            status: match step.state {
                StepState::Reading => Status::Running,
                StepState::Done => Status::Done,
            },
            name,
            is_path: step.path != wire::INPUTS,
            meta,
        })
        .collect();
    // One pixel per step reached: how many files a dream will touch isn't known until it ends,
    // so the bar and its count never claim a total.
    let plan: Vec<Status> = steps.iter().map(|step| step.status).collect();
    let sentence = if live {
        match (run.state, run.inputs) {
            (RunState::Starting, _) => th
                .tr("Waking a worker to fold what came in into memory.")
                .to_owned(),
            (_, 0) => th
                .tr("Reading the journal and what the swarm did since the last dream.")
                .to_owned(),
            (_, n) => localized!(
                th,
                "Folding {} into facts, and tightening what no longer holds.",
                "Incorporando {} a los hechos y corrigiendo lo obsoleto.",
                plural(n as usize, th.tr("new entry"), th.tr("new entries"))
            ),
        }
    } else {
        match (run.state, &run.message) {
            (RunState::Failed, Some(message)) => message.clone(),
            (RunState::Partial, Some(message)) => format!("{}. {message}", outcome(th, run)),
            _ => format!("{}.", outcome(th, run)),
        }
    };
    let head = head(th, run, s.sidebar.now());
    Some(
        parts::dream(
            th,
            Dream {
                live,
                tick: s.appearance.pacer.tick(),
                head: &head,
                sentence: &sentence,
                plan: &plan,
                steps: &steps,
            },
        )
        .key(format!("dream-card-{}", run.id)),
    )
}

/// What starts this swarm's dreams, in words.
fn when_words(th: &Theme, config: &Config) -> String {
    let mut parts = Vec::new();
    if config.nightly {
        parts.push(localized!(
            th,
            "Nightly at {}",
            "Cada noche a las {}",
            config.nightly_at
        ));
    }
    if config.idle {
        parts.push(localized!(
            th,
            "after {} minutes quiet with {}",
            "tras {} minutos de inactividad con {}",
            config.idle_minutes,
            plural(
                config.min_events as usize,
                th.tr("new entry"),
                th.tr("new entries")
            )
        ));
    }
    if parts.is_empty() {
        return th.tr("Only when you ask").into();
    }
    let mut words = parts.join(th.tr(", and "));
    if let Some(first) = words.get(..1) {
        words = first.to_uppercase() + &words[1..];
    }
    words
}

fn trigger_word(trigger: Trigger) -> &'static str {
    match trigger {
        Trigger::Manual => "you asked",
        Trigger::Idle => "after a quiet spell",
        Trigger::Nightly => "nightly",
    }
}

/// One dream in the list: what it did, its files, and Revert.
fn run_row(s: &State, th: &Theme, run: &Run) -> El {
    let now = s.sidebar.now();
    let id = run.id;
    let mark = match run.state {
        RunState::Starting | RunState::Running => Status::Running,
        RunState::Failed => Status::Failed,
        RunState::Reverted => Status::Offline,
        RunState::Finished | RunState::Partial => Status::Done,
    };
    let mut meta = vec![th.tr(trigger_word(run.trigger)).to_owned()];
    if !run.state.live() && run.state != RunState::Failed {
        meta.push(outcome(th, run));
    }
    let revertable = matches!(run.state, RunState::Finished | RunState::Partial) && run.revised().count() > 0;
    let waiting = s.hub.dreams.busy.as_deref() == Some(&format!("revert-{id}"));
    let action = revertable.then(|| {
        theme::button(
            th,
            &format!("dream-{id}-revert"),
            if waiting {
                th.tr("Reverting")
            } else {
                th.tr("Revert this run")
            },
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| s.dream_revert(id))
    });
    let said = match (run.state, &run.summary, &run.message) {
        (RunState::Finished | RunState::Reverted, Some(summary), _) => Some(summary.clone()),
        (_, _, Some(message)) => Some(message.clone()),
        (_, Some(summary), None) => Some(summary.clone()),
        _ => None,
    };
    let files = run.revised().map(|step| {
        let change = if step.before == 0 {
            localized!(th, "new, revision {}", "nuevo, revisión {}", step.after)
        } else {
            localized!(
                th,
                "revision {} to {}",
                "de la revisión {} a la {}",
                step.before,
                step.after
            )
        };
        row()
            .key(format!("dream-{id}-file-{}", step.path))
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(
                text::clipped(th, step.path.clone(), text::CODE)
                    .color(th.ink2)
                    .shrink(),
            )
            .child(rune::el().grow(1.0))
            .child(text::line(th, change, text::FIGURE).color(th.ink3))
    });
    let proposals = run
        .tasks
        .iter()
        .map(|t| localized!(th, "Task #{}: {}", "Tarea #{}: {}", t.seq, t.title))
        .chain(
            run.habits
                .iter()
                .map(|h| localized!(th, "Habit: {}", "Hábito: {}", h.text)),
        )
        .map(|words| text::para(th, words, text::UI).color(th.ink2));
    col()
        .key(format!("dream-{id}"))
        .w_full()
        .py(space::X4)
        .gap(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(parts::mark(th, mark))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(space::X1)
                        .child(text::line(th, head(th, run, now), text::UI_STRONG).color(th.ink))
                        .child(text::line(th, meta.join(" · "), text::FIGURE).color(th.ink3)),
                )
                .children(action),
        )
        .children(said.map(|said| text::para(th, said, text::READ).color(th.ink2)))
        .children(files)
        .children(proposals)
}

/// The Dreams reader: what starts them, "Dream now", and every run.
pub fn view(s: &State, th: &Theme) -> Vec<El> {
    let Some(project) = s.hub.memory.project.clone() else {
        return Vec::new();
    };
    let Some(dreams) = s.hub_of(&project).map(|h| &h.dream) else {
        return Vec::new();
    };
    let live = dreams.live().is_some();
    let starting = s.hub.dreams.busy.as_deref() == Some("start");
    let now_button = (!live).then(|| {
        let project = project.clone();
        theme::button(
            th,
            "dream-now",
            if starting {
                th.tr("Starting")
            } else {
                th.tr("Run now")
            },
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| s.dream_now(project.clone()))
    });
    let mut meta = when_words(th, &dreams.config);
    if dreams.waiting > 0 {
        meta.push_str(&localized!(
            th,
            " · {} waiting",
            " · {} pendientes",
            plural(dreams.waiting as usize, th.tr("new entry"), th.tr("new entries"))
        ));
    }
    let mut out = vec![super::memory::reader_head(
        th,
        th.tr("Dreams"),
        localized!(
            th,
            "Shared with agents in this swarm.",
            "Compartido con los agentes de este enjambre."
        ),
        now_button,
    )];
    if let Some(error) = &s.hub.dreams.error {
        out.push(
            text::para(th, error.clone(), text::UI)
                .key("dream-error")
                .color(th.ink2)
                .pb(space::X3),
        );
    }
    let featured = shown(s, &project, dreams).map(|r| r.id);
    out.extend(
        dreams
            .runs
            .iter()
            .filter(|run| Some(run.id) != featured)
            .map(|run| run_row(s, th, run)),
    );
    out.push(text::para(th, meta, text::UI).color(th.ink3).py(space::X3));
    let config = &dreams.config;
    out.push(
        row()
            .key("dream-config")
            .w_full()
            .gap(space::X2)
            .pb(space::X3)
            .child(
                theme::button(
                    th,
                    "dream-nightly",
                    if config.nightly {
                        th.tr("Stop nightly dreams")
                    } else {
                        th.tr("Dream nightly")
                    },
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| s.dream_toggle(true)),
            )
            .child(
                theme::button(
                    th,
                    "dream-idle",
                    if config.idle {
                        th.tr("Stop dreams when quiet")
                    } else {
                        th.tr("Dream when quiet")
                    },
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| s.dream_toggle(false)),
            ),
    );
    if dreams.runs.is_empty() {
        out.push(super::memory::quiet(
            th,
            "dreams-empty",
            th.tr(
                "No dreams yet. A dream reads the journal and what the swarm did, folds it into facts and \
             topics, and proposes tasks and habits for you to accept.",
            ),
        ));
    }
    out
}
