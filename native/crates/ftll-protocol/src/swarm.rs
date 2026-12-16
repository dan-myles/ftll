//! Batches (`docs/COMMANDER.md` §3.5, unit H10): one ask fanned out to many agents. COMMANDER
//! calls it a swarm launch; the app calls it a **batch**, and the swarm it belongs to (a named
//! swarm, or a project's own) is the swarm. Wire names keep COMMANDER's: `swarm.launch`.
//!
//! - **Items.** One thread per item (and per model, when several are named), each with its own
//!   brief: the item's, or the batch's template with `{key}` and `{input}` filled in.
//! - **Placement** by capacity and checkout, at most `max_parallel` starting or running at once.
//! - **Retries.** An item whose agent fails, or whose machine goes away mid-run, is tried again
//!   on a fresh thread while it has tries left.
//! - **Rollup** and **collect**: the batch is one card in its swarm's overview, and when every
//!   item has settled it settles once, with one `batch_settled` event in its swarm's inbox and,
//!   with `collect: report`, one report of every item's final answer and artifacts.
//!
//! Its [`Command`], [`Event`] and [`Reply`] ride the top-level ones under `swarm.` names.
//! Clients follow batches on `subscribe_hub`, in [`crate::hub::Hubs::batches`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::captain::CaptainId;
use crate::ids::{MachineId, ProjectId, ThreadId, id};

id!(
    /// One batch. Chosen by whoever launches it, so a launch sent again makes nothing twice.
    BatchId
);

/// The most items one batch holds, models included.
pub const MAX_ITEMS: usize = 100;
/// The most agents of one batch at work at once.
pub const MAX_PARALLEL: u32 = 32;
/// The most models one batch fans each item across.
pub const MAX_MODELS: usize = 8;
/// The most tries an item gets, its first included.
pub const MAX_ATTEMPTS: u32 = 5;
/// The most characters of a batch's title.
pub const MAX_TITLE: usize = 120;
/// The most characters of an item's key.
pub const MAX_KEY: usize = 80;
/// The most bytes of a brief, the template's or an item's, filled in.
pub const MAX_BRIEF: usize = 16 * 1024;
/// The most bytes of an item's input.
pub const MAX_INPUT: usize = 4 * 1024;
/// The most characters of a batch's id.
pub const MAX_ID: usize = 64;
/// The most characters of an item's answer a client sees in the stream; the report has it all.
pub const ANSWER_PREVIEW: usize = 280;
/// The most machines a batch may be held to.
pub const MAX_MACHINES: usize = 32;

/// The swarm a batch belongs to: its settled event goes to that swarm's inbox, and its card shows
/// in that swarm's overview.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "swarm", rename_all = "snake_case")]
pub enum Owner {
    /// A named swarm. Its threads join that swarm's.
    Named { captain: CaptainId },
    /// The project's own swarm (its hub), which must be on.
    Project,
}

/// One item as launched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSpec {
    /// A repository attached to the owning swarm. Omitted means its home project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Names it in the rollup and the report: a repo, a file, a ticket. Unique in its batch.
    pub key: String,
    /// What fills `{input}` in the batch's brief.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Its own brief, instead of the batch's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
}

/// Where a batch's threads run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Placement {
    /// Any online machine holding a checkout, the least busy first (for a named swarm whose
    /// agents run on a set of machines, one of those).
    #[default]
    Any,
    /// One of these machines, the least busy online one holding a checkout.
    Machines { machines: Vec<MachineId> },
}

/// How an item is tried again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retry {
    /// Tries per item, its first included: 1 never tries again.
    pub attempts: u32,
    /// Also try again when the agent's turn failed, not only when its machine went away.
    #[serde(default = "yes")]
    pub failed: bool,
    /// How long a working item's machine may be gone before the item is tried elsewhere. Its
    /// link can drop and come back in less; a machine that is really gone takes this long to
    /// give up on.
    #[serde(default = "lost_after")]
    pub lost_after_s: u32,
}

fn yes() -> bool {
    true
}

fn lost_after() -> u32 {
    30
}

/// The most seconds [`Retry::lost_after_s`] may be.
pub const MAX_LOST_AFTER_S: u32 = 3_600;

impl Default for Retry {
    fn default() -> Self {
        Retry {
            attempts: 2,
            failed: true,
            lost_after_s: lost_after(),
        }
    }
}

/// What happens to the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Collect {
    /// Nothing more than the rollup.
    None,
    /// One report of every item's final answer and artifacts, read with `swarm.report`.
    #[default]
    Report,
    /// Start one independent reviewer per successful result and include both in the report.
    Review,
}

/// What a `swarm.launch` asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub batch: BatchId,
    pub project: ProjectId,
    pub owner: Owner,
    pub title: String,
    /// The template every item without a brief of its own gets, `{key}` and `{input}` filled in.
    #[serde(default)]
    pub brief: String,
    pub items: Vec<ItemSpec>,
    /// Each item runs once per model here; none: the machine's default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default)]
    pub placement: Placement,
    #[serde(default = "four")]
    pub max_parallel: u32,
    #[serde(default)]
    pub retry: Retry,
    #[serde(default)]
    pub collect: Collect,
    /// Up to seven subsequent steps, one new agent per successful result at each step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<String>,
    /// Each thread in a new worktree of its own, so agents that edit don't collide.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
}

fn four() -> u32 {
    4
}

/// One item to run, after the brief is filled in and models are fanned out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub project: ProjectId,
    pub key: String,
    pub model: Option<String>,
    pub brief: String,
}

fn plain_key(key: &str) -> bool {
    !key.is_empty() && key.chars().count() <= MAX_KEY && key.chars().all(|c| !c.is_control())
}

/// Whether `id` can name a batch: plain characters, not too long.
pub fn check_id(id: &BatchId) -> Result<(), String> {
    let text = id.as_str();
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if text.is_empty() || text.len() > MAX_ID || !text.chars().all(plain) {
        return Err(format!(
            "{text:?} can't name a batch: letters, digits, '.', - and _ only, at most {MAX_ID}"
        ));
    }
    Ok(())
}

/// `template` with `{key}` and `{input}` filled in.
pub fn fill(template: &str, key: &str, input: Option<&str>) -> String {
    template
        .replace("{key}", key)
        .replace("{input}", input.unwrap_or(""))
}

impl Launch {
    /// Checks every bound and fills in each item's brief: the items to run, in order.
    pub fn planned(&self) -> Result<Vec<Planned>, String> {
        check_id(&self.batch)?;
        let title = self.title.trim();
        if title.is_empty() {
            return Err("give the batch a title".into());
        }
        if title.chars().count() > MAX_TITLE {
            return Err(format!("a title is at most {MAX_TITLE} characters"));
        }
        if self.items.is_empty() {
            return Err("a batch needs at least one item".into());
        }
        if !(1..=MAX_PARALLEL).contains(&self.max_parallel) {
            return Err(format!("max_parallel is 1 to {MAX_PARALLEL}"));
        }
        if !(1..=MAX_ATTEMPTS).contains(&self.retry.attempts) {
            return Err(format!("retry attempts are 1 to {MAX_ATTEMPTS}"));
        }
        if !(1..=MAX_LOST_AFTER_S).contains(&self.retry.lost_after_s) {
            return Err(format!("retry lost_after_s is 1 to {MAX_LOST_AFTER_S}"));
        }
        if self.models.len() > MAX_MODELS {
            return Err(format!("at most {MAX_MODELS} models"));
        }
        if let Placement::Machines { machines } = &self.placement {
            if machines.is_empty() {
                return Err("name at least one machine".into());
            }
            if machines.len() > MAX_MACHINES {
                return Err(format!("at most {MAX_MACHINES} machines"));
            }
        }
        let fan = self.models.len().max(1);
        if self.stages.len() > 7
            || self
                .stages
                .iter()
                .any(|stage| stage.trim().is_empty() || stage.len() > 4096)
        {
            return Err("give up to seven follow-up stages, each 1 to 4096 bytes".into());
        }
        if !self.stages.is_empty() {
            let steps = 1 + self.stages.len() + usize::from(self.collect == Collect::Review);
            if self.items.len().saturating_mul(fan).saturating_mul(steps) > MAX_ITEMS {
                return Err(format!(
                    "all stages and reviewers together may use at most {MAX_ITEMS} agents"
                ));
            }
        }
        if self.collect == Collect::Review && self.items.len().saturating_mul(fan) > MAX_ITEMS / 2 {
            return Err(format!(
                "review allows up to {} results plus their reviewers",
                MAX_ITEMS / 2
            ));
        }
        if self.items.len().saturating_mul(fan) > MAX_ITEMS {
            return Err(format!(
                "a batch runs at most {MAX_ITEMS} agents ({} items × {fan} models is more)",
                self.items.len()
            ));
        }
        let mut keys = std::collections::HashSet::new();
        let mut planned = Vec::with_capacity(self.items.len() * fan);
        for item in &self.items {
            let project = item.project.as_ref().unwrap_or(&self.project);
            let key = item.key.trim();
            if !plain_key(key) {
                return Err(format!(
                    "{key:?} can't key an item: 1 to {MAX_KEY} characters, no control characters"
                ));
            }
            if !keys.insert(key.to_owned()) {
                return Err(format!("two items are keyed {key:?}"));
            }
            if item.input.as_ref().is_some_and(|i| i.len() > MAX_INPUT) {
                return Err(format!("item {key:?}'s input is over {MAX_INPUT} bytes"));
            }
            let template = item.brief.as_deref().unwrap_or(&self.brief);
            let brief = fill(template, key, item.input.as_deref());
            if brief.trim().is_empty() {
                return Err(format!(
                    "item {key:?} has no brief: give the batch a brief, or the item one of its own"
                ));
            }
            if brief.len() > MAX_BRIEF {
                return Err(format!("item {key:?}'s brief is over {MAX_BRIEF} bytes"));
            }
            if self.models.is_empty() {
                planned.push(Planned {
                    project: project.clone(),
                    key: key.to_owned(),
                    model: None,
                    brief,
                });
            } else {
                for model in &self.models {
                    let model = model.trim();
                    if model.is_empty() {
                        return Err("a model is named with no name".into());
                    }
                    planned.push(Planned {
                        project: project.clone(),
                        key: key.to_owned(),
                        model: Some(model.to_owned()),
                        brief: brief.clone(),
                    });
                }
            }
        }
        Ok(planned)
    }
}

/// Where an item stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    /// Not started: waiting for room under `max_parallel`, or for a machine.
    Queued,
    /// A machine was chosen: its thread is being made and briefed.
    Starting,
    /// Its agent is working.
    Running,
    /// Its agent is waiting on the user: an approval or an answer.
    Waiting,
    Done,
    Failed,
    Canceled,
}

impl ItemState {
    pub fn name(self) -> &'static str {
        match self {
            ItemState::Queued => "queued",
            ItemState::Starting => "starting",
            ItemState::Running => "running",
            ItemState::Waiting => "waiting",
            ItemState::Done => "done",
            ItemState::Failed => "failed",
            ItemState::Canceled => "canceled",
        }
    }

    pub fn parse(name: &str) -> Option<ItemState> {
        Some(match name {
            "queued" => ItemState::Queued,
            "starting" => ItemState::Starting,
            "running" => ItemState::Running,
            "waiting" => ItemState::Waiting,
            "done" => ItemState::Done,
            "failed" => ItemState::Failed,
            "canceled" => ItemState::Canceled,
            _ => return None,
        })
    }

    /// Whether it is over: done, failed or canceled.
    pub fn settled(self) -> bool {
        matches!(self, ItemState::Done | ItemState::Failed | ItemState::Canceled)
    }

    /// Whether it counts against `max_parallel`.
    pub fn at_work(self) -> bool {
        matches!(
            self,
            ItemState::Starting | ItemState::Running | ItemState::Waiting
        )
    }
}

/// Where a batch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchState {
    Running,
    /// Every item settled (some may have failed).
    Done,
    /// Canceled: what had not settled was stopped.
    Canceled,
}

impl BatchState {
    pub fn name(self) -> &'static str {
        match self {
            BatchState::Running => "running",
            BatchState::Done => "done",
            BatchState::Canceled => "canceled",
        }
    }

    pub fn parse(name: &str) -> Option<BatchState> {
        Some(match name {
            "running" => BatchState::Running,
            "done" => BatchState::Done,
            "canceled" => BatchState::Canceled,
            _ => return None,
        })
    }
}

/// One item as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub project: ProjectId,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub state: ItemState,
    /// Its try now, from 1.
    pub attempt: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// Its thread now (its latest try's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
    /// Why it failed, or why it was tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The start of its final answer ([`ANSWER_PREVIEW`] characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

/// A batch's items counted by state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rollup {
    pub queued: u32,
    /// Starting or running.
    pub running: u32,
    /// Waiting on the user.
    pub waiting: u32,
    pub done: u32,
    pub failed: u32,
    pub canceled: u32,
}

impl Rollup {
    pub fn of<'a>(states: impl IntoIterator<Item = &'a ItemState>) -> Rollup {
        let mut rollup = Rollup::default();
        for state in states {
            match state {
                ItemState::Queued => rollup.queued += 1,
                ItemState::Starting | ItemState::Running => rollup.running += 1,
                ItemState::Waiting => rollup.waiting += 1,
                ItemState::Done => rollup.done += 1,
                ItemState::Failed => rollup.failed += 1,
                ItemState::Canceled => rollup.canceled += 1,
            }
        }
        rollup
    }

    pub fn total(&self) -> u32 {
        self.queued + self.running + self.waiting + self.done + self.failed + self.canceled
    }

    /// Settled items: done, failed or canceled.
    pub fn landed(&self) -> u32 {
        self.done + self.failed + self.canceled
    }

    /// "12 agents · 11 done · 1 failed": what a settled batch came to.
    pub fn words(&self) -> String {
        let n = self.total();
        let mut words = vec![format!("{n} {}", if n == 1 { "agent" } else { "agents" })];
        if self.failed == 0 && self.canceled == 0 && self.done == n {
            words.push("all done".into());
        } else {
            words.push(format!("{} done", self.done));
            if self.failed > 0 {
                words.push(format!("{} failed", self.failed));
            }
            if self.canceled > 0 {
                words.push(format!("{} canceled", self.canceled));
            }
        }
        words.join(" · ")
    }
}

/// One batch as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: BatchId,
    pub project: ProjectId,
    pub owner: Owner,
    pub title: String,
    /// Who launched it: `user`, a thread's id, or `agent:<name>`.
    pub by: String,
    pub state: BatchState,
    pub max_parallel: u32,
    pub retry: Retry,
    pub collect: Collect,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    pub items: Vec<Item>,
    pub created_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
    /// A report waits to be read with `swarm.report`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
}

impl Batch {
    pub fn rollup(&self) -> Rollup {
        Rollup::of(self.items.iter().map(|item| &item.state))
    }

    pub fn settled(&self) -> bool {
        self.state != BatchState::Running
    }

    /// Whether it belongs to `owner` of `project`.
    pub fn of(&self, project: &ProjectId, owner: &Owner) -> bool {
        &self.project == project && &self.owner == owner
    }
}

/// Batch commands a client sends its commander. Changes answer [`crate::Reply::Accepted`]; what
/// changed arrives on `subscribe_hub`. `swarm.report` answers [`Reply::Report`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Starts a batch. Sent again with the same id and fields it changes nothing; another launch
    /// under the same id is refused.
    #[serde(rename = "swarm.launch")]
    Launch(Box<Launch>),
    /// Cancels it: queued items never start and working ones are stopped. It settles once.
    #[serde(rename = "swarm.cancel")]
    Cancel { batch: BatchId },
    /// Its collected report, once it settled with `collect: report` or `collect: review`.
    #[serde(rename = "swarm.report")]
    Report { batch: BatchId },
}

impl Command {
    pub fn batch(&self) -> &BatchId {
        match self {
            Command::Launch(launch) => &launch.batch,
            Command::Cancel { batch } | Command::Report { batch } => batch,
        }
    }

    /// Whether it changes anything (a report needs only the `read` scope).
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Report { .. })
    }
}

/// What a batch read answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "swarm.report")]
    Report { batch: BatchId, text: String },
}

/// What happened, in the commander's log. Live state is the commander's tables, served whole on
/// `subscribe_hub`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "swarm.launched")]
    Launched {
        batch: BatchId,
        project: ProjectId,
        owner: Owner,
        title: String,
        items: u32,
    },
    #[serde(rename = "swarm.canceled")]
    Canceled { batch: BatchId },
    /// Every item settled: once per batch.
    #[serde(rename = "swarm.settled")]
    Settled {
        batch: BatchId,
        state: BatchState,
        rollup: Rollup,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(items: &[&str]) -> Launch {
        Launch {
            batch: "b1".into(),
            project: "p".into(),
            owner: Owner::Project,
            title: "Bump".into(),
            brief: "Reply with {key}: {input}".into(),
            items: items
                .iter()
                .map(|key| ItemSpec {
                    project: None,
                    key: (*key).into(),
                    input: Some("x".into()),
                    brief: None,
                })
                .collect(),
            models: Vec::new(),
            placement: Placement::Any,
            max_parallel: 4,
            retry: Retry::default(),
            collect: Collect::Report,
            stages: Vec::new(),
            worktree: false,
        }
    }

    #[test]
    fn a_launch_fills_briefs_fans_models_and_holds_its_bounds() {
        let planned = launch(&["a", "b"]).planned().unwrap();
        assert_eq!(planned[1].brief, "Reply with b: x");
        let mut fanned = launch(&["a", "b"]);
        fanned.models = vec!["m1".into(), "m2".into()];
        let planned = fanned.planned().unwrap();
        assert_eq!(planned.len(), 4);
        assert_eq!(planned[3].model.as_deref(), Some("m2"));
        assert!(launch(&["a", "a"]).planned().unwrap_err().contains("two items"));
        fanned.stages = vec!["check".into(); 8];
        assert!(fanned.planned().is_err());
        fanned.stages = vec!["check".into(); 2];
        assert_eq!(fanned.planned().unwrap().len(), 4);
        let too_many: Vec<String> = (0..=MAX_ITEMS).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = too_many.iter().map(String::as_str).collect();
        assert!(launch(&refs).planned().is_err());
        let mut no_brief = launch(&["a"]);
        no_brief.brief = String::new();
        assert!(no_brief.planned().unwrap_err().contains("no brief"));
        // The wire: tagged as the other subjects are, defaults filled in.
        let json = r#"{"command":"swarm.launch","batch":"b","project":"p","owner":{"swarm":"project"},
            "title":"t","brief":"{key}","items":[{"key":"k"}]}"#;
        let Command::Launch(parsed) = serde_json::from_str::<Command>(json).unwrap() else {
            panic!("not a launch");
        };
        assert_eq!((parsed.max_parallel, parsed.retry.attempts), (4, 2));
        assert_eq!(parsed.collect, Collect::Report);
    }
}
