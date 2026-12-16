//! Persistent, opt-in supervision of one linked pull request. The core lock serializes
//! claims and answers. GitHub reads run outside it and cannot change a superseded job.

mod candidate;
mod decisions;
pub(crate) mod delivery;
mod ledger;
mod observe;
mod watch;
mod work;

use std::collections::BTreeMap;
use std::sync::Arc;

use ftll_protocol::autopilot::{Command, Limits, Reply as Answer, State, Status};
use ftll_protocol::repos::RepoKey;
use ftll_protocol::{ErrorCode, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, ThreadId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Commander, core::Core};
pub(crate) use decisions::{answer, entries};
use observe::{Cause, Observation};
pub(crate) use watch::{drive, linked_changed, reschedule, wake};
pub(crate) use work::run_work;

pub const SUBJECT: Subject = Subject {
    name: "autopilot",
    steps: &["
    CREATE TABLE autopilot (
        repo TEXT NOT NULL, number INTEGER NOT NULL, thread TEXT NOT NULL,
        active INTEGER NOT NULL, due INTEGER, job TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0,
        status TEXT NOT NULL,
        PRIMARY KEY(repo, number)
    );
    CREATE UNIQUE INDEX autopilot_owner ON autopilot(thread) WHERE active = 1;
    CREATE INDEX autopilot_due ON autopilot(due) WHERE active = 1;
    CREATE INDEX autopilot_by_thread ON autopilot(thread);
    CREATE TABLE autopilot_questions (key TEXT PRIMARY KEY, repo TEXT, number INTEGER, at INTEGER, entry TEXT NOT NULL);
    CREATE INDEX autopilot_questions_by_pr ON autopilot_questions(repo,number);
    CREATE TABLE autopilot_policy (repo TEXT PRIMARY KEY, enabled INTEGER NOT NULL);
    CREATE TABLE autopilot_receipts (request TEXT PRIMARY KEY, intent TEXT NOT NULL, result TEXT NOT NULL);
    ",delivery::STEP,ledger::STEP],
    legacy: &[],
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Binding {
    thread: ThreadId,
    machine: MachineId,
    project: ProjectId,
    repo: RepoKey,
    number: u64,
    branch: String,
    base: String,
}

impl Binding {
    fn resolve(core: &Core, thread: &ThreadId) -> Result<Self, RpcError> {
        let owner = crate::hub::mirrored(core, thread).ok_or_else(|| conflict("No such thread"))?;
        let pr = owner
            .pr
            .filter(|p| p.state.is_open())
            .ok_or_else(|| conflict("Link an open pull request first"))?;
        if pr.watch || !owner.sidebar.shelf.is_open() {
            return Err(conflict("Open the thread and turn off Watch first"));
        }
        let machine = core.thread_machine(thread)?;
        let project = core
            .checkouts(&owner.project)
            .map_err(internal)?
            .into_iter()
            .find(|held| held.machine == machine)
            .ok_or_else(|| conflict("The machine no longer has this checkout"))?
            .project;
        let key = project
            .repo
            .ok_or_else(|| conflict("Choose a GitHub repository"))?;
        if key.parts().0 != "github.com"
            || project.remote.as_deref().and_then(RepoKey::remote).as_ref() != Some(&key)
            || pr.number == 0
            || pr.number > i32::MAX as u64
            || pr.head == pr.base
            || !ftll_protocol::repos::branch_ok(&pr.head)
            || !ftll_protocol::repos::branch_ok(&pr.base)
            || !pr
                .url
                .eq_ignore_ascii_case(&format!("https://{key}/pull/{}", pr.number))
        {
            return Err(conflict(
                "Autopilot needs a linked GitHub pull request in this repository",
            ));
        }
        Ok(Self {
            thread: thread.clone(),
            machine,
            project: owner.project,
            repo: key,
            number: pr.number,
            branch: pr.head,
            base: pr.base,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Job {
    binding: Binding,
    generation: String,
    active: bool,
    paused: bool,
    state: State,
    summary: String,
    limits: Limits,
    observed: Option<Millis>,
    due: Millis,
    interval: Millis,
    #[serde(default)]
    sweep: Option<Millis>,
    errors: u8,
    view: Option<Observation>,
    scope: Option<Vec<String>>,
    issue: Option<u64>,
    started: Millis,
    spent: u64,
    turns: u8,
    attempts: BTreeMap<String, u8>,
    decisions: Vec<decisions::Decision>,
    #[serde(default)]
    awaiting: Option<String>,
    #[serde(default)]
    handed: Option<String>,
    #[serde(default)]
    personal: bool,
    #[serde(default)]
    history: Vec<ftll_protocol::autopilot::Activity>,
    pending: Option<Cause>,
    #[serde(default)]
    reviews: BTreeMap<String, candidate::Review>,
    #[serde(default)]
    failed: BTreeMap<String, String>,
}

impl Job {
    fn new(binding: Binding, now: Millis) -> Self {
        Self {
            binding,
            generation: crate::build::random_suffix(),
            active: false,
            paused: false,
            state: State::Off,
            summary: "Autopilot is off".into(),
            limits: Limits::default(),
            observed: None,
            due: now,
            interval: 60_000,
            sweep: None,
            errors: 0,
            view: None,
            scope: None,
            issue: None,
            started: now,
            spent: 0,
            turns: 0,
            attempts: BTreeMap::new(),
            decisions: Vec::new(),
            awaiting: None,
            handed: None,
            personal: false,
            history: Vec::new(),
            pending: None,
            reviews: BTreeMap::new(),
            failed: BTreeMap::new(),
        }
    }

    fn projection(&self) -> Status {
        let view = self.view.as_ref();
        Status {
            thread: self.binding.thread.clone(),
            number: self.binding.number,
            state: self.state,
            summary: self.summary.clone(),
            limits: self.limits,
            spent: self.spent,
            turns: self.turns,
            personal: self.personal,
            history: self.history.clone(),
            merge_when_ready: false,
            globally_paused: false,
            chief_paused: false,
            paused: self.paused,
            observed: self.observed,
            ahead: view.map(|v| v.ahead),
            behind: view.map(|v| v.behind),
            conflicts: view.is_some_and(|v| v.conflicts),
            risky: !self.decisions.is_empty(),
            passed: view.map_or(0, |v| v.passed),
            checks: view.map_or(0, |v| v.checks),
        }
    }

    fn status(&self, conn: &Connection) -> crate::Result<Status> {
        Ok(with_policy(
            self.projection(),
            policy(conn, self.binding.repo.as_str())?,
            policy(conn, "")?,
            crate::chief::guard::paused(conn)?.is_some(),
        ))
    }

    fn save(&self, tx: &Connection) -> crate::Result<()> {
        tx.execute(
            "INSERT INTO autopilot(repo,number,thread,active,due,job,status) VALUES (?1,?2,?3,?4,?5,?6,?7)
            ON CONFLICT(repo,number) DO UPDATE SET thread=excluded.thread, active=excluded.active,
            due=excluded.due, job=excluded.job, status=excluded.status, revision=revision+1",
            params![
                self.binding.repo.as_str(),
                self.binding.number,
                self.binding.thread.as_str(),
                self.active,
                (self.active && !self.paused).then_some(self.due),
                serde_json::to_string(self)?,
                serde_json::to_string(&self.projection())?
            ],
        )?;
        delivery::schedule(tx, self)?;
        self.announce(tx)
    }

    fn start(&mut self, now: Millis) {
        self.generation = crate::build::random_suffix();
        self.decisions.retain(|d| d.cause != "start");
        if !self.active {
            self.started = now;
            self.handed = None;
            self.view = None;
            self.observed = None;
        }
        self.active = true;
        self.paused = false;
        self.due = now;
        self.state = State::Waiting;
        self.summary = "Checking the pull request".into();
    }

    fn stop(&mut self, why: &str) {
        self.active = false;
        self.personal = false;
        self.awaiting = None;
        self.paused = false;
        self.state = State::Off;
        self.generation = crate::build::random_suffix();
        self.pending = None;
        self.reviews.clear();
        self.failed.clear();
        self.decisions.clear();
        self.summary = why.into();
    }
}

fn with_policy(mut status: Status, merge: bool, global: bool, chief: bool) -> Status {
    status.merge_when_ready = merge;
    status.globally_paused = global;
    status.chief_paused = chief;
    if status.state != State::Off && (global || chief || status.paused) {
        status.state = State::Paused;
        status.summary = if chief {
            "The Construct is paused"
        } else if global {
            "Autopilot is paused everywhere"
        } else {
            "Autopilot is paused"
        }
        .into();
    }
    status
}

/// The hub stream carries only the small status row, never a diff or review text.
pub(crate) fn snapshot(core: &Core) -> crate::Result<Vec<Status>> {
    let conn = core.conn();
    let global = policy(conn, "")?;
    let chief = crate::chief::guard::paused(conn)?.is_some();
    let mut stmt = conn.prepare(
        "SELECT a.status,COALESCE(p.enabled,0) FROM autopilot a
        LEFT JOIN autopilot_policy p USING(repo) WHERE a.active=1 ORDER BY a.thread LIMIT 500",
    )?;
    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?
        .map(|row| {
            let (json, merge) = row?;
            Ok(with_policy(serde_json::from_str(&json)?, merge, global, chief))
        })
        .collect()
}

fn policy(conn: &Connection, repo: &str) -> crate::Result<bool> {
    Ok(conn
        .query_row(
            "SELECT enabled FROM autopilot_policy WHERE repo=?1",
            [repo],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

fn set_policy(tx: &Connection, repo: &str, enabled: bool) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO autopilot_policy VALUES(?1,?2) ON CONFLICT(repo) DO UPDATE SET enabled=excluded.enabled",
        params![repo, enabled],
    )?;
    Ok(())
}

fn blocked(conn: &Connection) -> crate::Result<bool> {
    Ok(policy(conn, "")? || crate::chief::guard::paused(conn)?.is_some())
}

fn job(conn: &Connection, thread: &ThreadId) -> crate::Result<Option<Job>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT job FROM autopilot WHERE thread=?1 AND active=1",
            [thread.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.map(|s| serde_json::from_str(&s)).transpose()?)
}

fn load(conn: &Connection, binding: &Binding) -> crate::Result<Option<Job>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT job FROM autopilot WHERE repo=?1 AND number=?2",
            params![binding.repo.as_str(), binding.number],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.map(|s| serde_json::from_str(&s)).transpose()?)
}

fn audit(
    tx: &Connection,
    id: &str,
    thread: Option<&ThreadId>,
    action: &str,
    reason: &str,
    outcome: &str,
    now: Millis,
) -> crate::Result<()> {
    let action = format!("autopilot.{action}");
    tx.execute(
        "INSERT INTO chief_audit(action,target,summary,reason,outcome,request,at)
        VALUES(?1,?2,?3,?4,?3,?5,?6)",
        params![action, thread.map(ThreadId::as_str), outcome, reason, id, now],
    )?;
    tx.execute("DELETE FROM chief_audit WHERE at < ?1", [now - 90 * 86_400_000])?;
    Ok(())
}

fn changed(core: &Core) {
    core.hub_signal().bump();
    core.queue_signal().bump();
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, e.to_string())
}
fn conflict(why: &str) -> RpcError {
    RpcError::new(ErrorCode::Conflict, why)
}

pub(crate) async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    cmd: Command,
) -> Result<Reply, RpcError> {
    if let Command::Candidate { thread, entry } = cmd {
        return decisions::preview(commander, thread, entry).await;
    }
    apply(commander, id, cmd, false).await
}

pub(crate) async fn apply(
    commander: &Arc<Commander>,
    id: RequestId,
    cmd: Command,
    proposed: bool,
) -> Result<Reply, RpcError> {
    commander
        .with(move |inner| control(&mut inner.core, &id, cmd, proposed))
        .await
}

fn control(core: &mut Core, id: &RequestId, cmd: Command, proposed: bool) -> Result<Reply, RpcError> {
    let conn = core.conn();
    let now = core.now();
    let receipt: Option<(String, String)> = conn
        .query_row(
            "SELECT intent,result FROM autopilot_receipts WHERE request=?1",
            [id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(internal)?;
    let intent = serde_json::to_string(&(&cmd, proposed)).map_err(internal)?;
    if let Some((before, json)) = receipt {
        if before != intent {
            return Err(conflict(
                "The request id already belongs to another Autopilot action",
            ));
        }
        return serde_json::from_str(&json).map_err(internal);
    }
    if let Command::PauseAll { paused } = cmd {
        core.write(vec![], |tx| {
            set_policy(tx, "", paused)?;
            reschedule(tx, now)?;
            audit(
                tx,
                id.as_str(),
                None,
                "pause_all",
                "Fleet control",
                if paused { "Paused" } else { "Resumed" },
                now,
            )?;
            remember(tx, id, &intent, &Reply::Accepted)
        })
        .map_err(internal)?;
        changed(core);
        return Ok(Reply::Accepted);
    }
    let thread = cmd.thread().expect("thread control");
    let current = job(conn, thread).map_err(internal)?;
    let mut running = if let Some(j) = current {
        j
    } else {
        let binding = Binding::resolve(core, thread)?;
        let mut j = load(conn, &binding)
            .map_err(internal)?
            .unwrap_or_else(|| Job::new(binding.clone(), now));
        if (j.active || j.has_question()) && j.binding != binding {
            return Err(conflict("Another thread owns this pull request"));
        }
        if j.binding != binding {
            j.stop("Autopilot is off");
            j.personal = false;
            j.binding = binding;
        }
        j
    };
    running.issue = crate::hub::mirrored(core, thread)
        .and_then(|owner| owner.issue)
        .filter(|issue| {
            issue.url.eq_ignore_ascii_case(&format!(
                "https://{}/issues/{}",
                running.binding.repo, issue.number
            ))
        })
        .map(|issue| issue.number);
    let mut merge = None;
    let action = match &cmd {
        Command::Status { .. } => {
            return Ok(Reply::Autopilot(Answer::Status(Box::new(
                running.status(conn).map_err(internal)?,
            ))));
        }
        Command::On { .. } => {
            if Binding::resolve(core, thread)? != running.binding {
                return Err(conflict("The linked pull request changed"));
            }
            if !running.active || running.paused {
                if proposed {
                    let why = "An agent asked to start Autopilot. Only you can authorize automated work on this branch.";
                    running.ask("start", "opt-in", why, now);
                } else {
                    running.start(now);
                }
            }
            if proposed { "request" } else { "on" }
        }
        Command::Pause { .. } => {
            running.decisions.retain(|d| d.cause != "start");
            if running.active && !running.paused {
                running.generation = crate::build::random_suffix();
                running.paused = true;
                running.pending = None;
            }
            "pause"
        }
        Command::Off { .. } => {
            running.stop("Autopilot is off");
            "off"
        }
        Command::Configure {
            personal,
            limits,
            merge_when_ready,
            ..
        } => {
            if Binding::resolve(core, thread)? != running.binding {
                return Err(conflict("The linked pull request changed"));
            }
            running.decisions.retain(|d| d.cause != "start");
            if !(1..=5).contains(&limits.attempts) || !(50_000..=2_000_000).contains(&limits.tokens) {
                return Err(conflict("Choose 1 to 5 attempts and 50,000 to 2,000,000 tokens"));
            }
            running.limits = *limits;
            running.personal = *personal;
            running.generation = crate::build::random_suffix();
            merge = Some(*merge_when_ready);
            running.due = now;
            "configure"
        }
        Command::Candidate { .. } | Command::PauseAll { .. } => unreachable!(),
    };
    let mut out = Reply::Accepted;
    core.write(vec![], |tx| {
        if let Some(enabled) = merge {
            set_policy(tx, running.binding.repo.as_str(), enabled)?;
        }
        running.save(tx)?;
        let status = running.status(tx)?;
        let who = if proposed { "Agent request" } else { "User control" };
        let reason = format!(
            "{who} for {} #{}",
            running.binding.repo.short(),
            running.binding.number
        );
        let outcome = match &cmd {
            Command::Configure {
                limits,
                merge_when_ready,
                ..
            } => format!(
                "{} attempts per cause, {} tokens, merge when ready {}",
                limits.attempts,
                limits.tokens,
                if *merge_when_ready { "on" } else { "off" }
            ),
            _ => status.summary.clone(),
        };
        audit(tx, id.as_str(), Some(thread), action, &reason, &outcome, now)?;
        out = Reply::Autopilot(Answer::Status(Box::new(status)));
        remember(tx, id, &intent, &out)
    })
    .map_err(internal)?;
    changed(core);
    Ok(out)
}

fn remember(tx: &Connection, id: &RequestId, intent: &str, result: &Reply) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO autopilot_receipts VALUES(?1,?2,?3)",
        params![id.as_str(), intent, serde_json::to_string(result)?],
    )?;
    Ok(())
}
