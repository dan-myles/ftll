//! Issues agents file (I1, `docs/ISSUES.md`): friction a worker hit, reported once with
//! `ftll_issue` ([`tool`]), deduplicated, and triaged by people with `feedback.*` ([`command`]).
//!
//! - **One writer.** Every change runs through [`apply`] under the core's lock and commits in one
//!   transaction, so a report's duplicate check and its write have nothing between them: two
//!   agents reporting the same problem at once end on one issue with two reports.
//! - **Once per request id.** [`apply`] keeps each outcome (refusals too) under its request id in
//!   the same transaction, so a resend replays it.
//! - **Rate.** A thread files at most [`RATE`] reports and comments per [`WINDOW`]: a looping agent
//!   can't flood the list.
//! - **Secrets out, traces in** ([`scrub`]): before anything is stored, the values of every secret
//!   the commander holds are replaced, and so are token shapes (keys, bearer tokens, passwords in
//!   URLs). Internal names, hosts and paths stay: they make a report traceable.
//! - **Context from FTLL.** The machine and its health, the checkout (read by the satellite), the
//!   thread, project, swarm, backend and model come from the link and the commander's state,
//!   never from the agent. The conversation is never attached.

pub(crate) mod cleanup;
pub mod command;
pub mod scrub;
pub mod tool;

use std::collections::{BTreeMap, BTreeSet};

use ftll_protocol::feedback::{
    Checkout, Comment, Issue, LOWEST, MAX_LIST, MAX_SHOWN, Page, Priority, Query, Report, Scope, Sort, Stats,
    Status, Summary, TaskLink, Triage,
};
use ftll_protocol::{ErrorCode, MachineId, Millis, ProjectId, RequestId, RpcError, ThreadId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::Commander;
use crate::core::Core;

/// The issues' tables. A step on main never changes.
pub const ISSUES: Subject = Subject {
    name: "issues",
    steps: &[
        // 1: issues numbered per commander; one row per report (who, where, when); comments; and
        // the outcomes of changes by request id.
        "
    CREATE TABLE issues (
        seq INTEGER PRIMARY KEY,
        title TEXT NOT NULL,
        intent TEXT NOT NULL,
        details TEXT NOT NULL,
        workaround TEXT,
        status TEXT NOT NULL,
        priority INTEGER NOT NULL,
        tags TEXT NOT NULL DEFAULT '[]',
        words TEXT NOT NULL,
        task_project TEXT,
        task_seq INTEGER,
        merged_into INTEGER,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL
    );
    CREATE INDEX issues_by_status ON issues (status, updated);
    CREATE TABLE issue_reports (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        issue INTEGER NOT NULL,
        thread TEXT NOT NULL,
        project TEXT NOT NULL,
        machine TEXT NOT NULL,
        backend TEXT NOT NULL,
        model TEXT,
        captain TEXT,
        health TEXT NOT NULL,
        checkout TEXT,
        workaround INTEGER NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX issue_reports_by_issue ON issue_reports (issue, at);
    CREATE INDEX issue_reports_by_thread ON issue_reports (thread, at);
    CREATE TABLE issue_comments (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        issue INTEGER NOT NULL,
        author TEXT NOT NULL,
        thread TEXT,
        body TEXT NOT NULL,
        workaround INTEGER NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX issue_comments_by_issue ON issue_comments (issue, id);
    CREATE INDEX issue_comments_by_thread ON issue_comments (thread, at);
    CREATE TABLE issue_receipts (request TEXT PRIMARY KEY, outcome TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX issue_receipts_by_age ON issue_receipts (at);
    ",
        cleanup::STEP_2,
    ],
    legacy: &[],
};

/// Reports and comments one thread may file per [`WINDOW`].
pub const RATE: u32 = 6;
pub const WINDOW: Millis = 10 * 60 * 1000;
/// How alike two titles must be (word overlap) for a report to join an open issue.
pub const SAME: f64 = 0.6;
/// How long a change's outcome is kept for resends.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// A report as the agent wrote it, after [`scrub`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filed {
    pub title: String,
    pub intent: String,
    pub details: String,
    pub cause: Option<String>,
    pub decision: Option<String>,
    pub regression: bool,
    pub workaround: Option<String>,
    pub priority: Option<Priority>,
    pub tags: Vec<String>,
}

/// Who changes something: a person at the app, or an agent's thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Who {
    Person,
    /// An agent, as "model on machine", and its thread.
    Agent {
        who: String,
        thread: ThreadId,
    },
}

impl Who {
    fn author(&self) -> (&str, Option<&ThreadId>) {
        match self {
            Who::Person => ("you", None),
            Who::Agent { who, thread } => (who, Some(thread)),
        }
    }
}

/// One change.
#[derive(Debug, Clone)]
pub enum Op {
    Report {
        filed: Box<Filed>,
        report: Box<Report>,
    },
    Comment {
        seq: u64,
        who: Who,
        body: String,
        workaround: bool,
    },
    Triage {
        seq: u64,
        triage: Triage,
    },
    Merge {
        seq: u64,
        into: u64,
    },
}

/// What a change came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Configured,
    /// A new issue.
    Filed {
        seq: u64,
    },
    /// Added as another report on an open issue like it.
    Joined {
        seq: u64,
        title: String,
        reports: u32,
    },
    Fixed {
        seq: u64,
        pr: String,
    },
    Changed {
        seq: u64,
    },
    Refused {
        message: String,
    },
}

impl Outcome {
    pub fn seq(&self) -> Option<u64> {
        match self {
            Outcome::Filed { seq }
            | Outcome::Fixed { seq, .. }
            | Outcome::Joined { seq, .. }
            | Outcome::Changed { seq } => Some(*seq),
            Outcome::Configured | Outcome::Refused { .. } => None,
        }
    }
}

fn db(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, format!("the issues: {error}"))
}

/// Runs `op` once for `request`, under the core's lock, in one transaction.
pub async fn apply(commander: &Commander, request: RequestId, op: Op) -> Result<Outcome, RpcError> {
    commander
        .with(move |inner| apply_in(&mut inner.core, request, op))
        .await
}

/// The same locked operation with a deterministic clock for the swarm simulation.
pub fn apply_in(core: &mut Core, request: RequestId, op: Op) -> Result<Outcome, RpcError> {
    let now = core.now();
    let repo = match &op {
        Op::Report { report, .. } => cleanup::repo(core, &report.project).map_err(db)?,
        Op::Triage { seq, .. } | Op::Merge { into: seq, .. } => {
            // Old issue rows have an owner but no repository until a fresh report or triage.
            let legacy = core
                .conn()
                .query_row(
                    "SELECT owner FROM issues WHERE seq = ?1 AND repo IS NULL",
                    [seq],
                    |r| Ok(ProjectId(r.get(0)?)),
                )
                .optional()
                .map_err(db)?;
            legacy
                .map(|owner| cleanup::repo(core, &owner))
                .transpose()
                .map_err(db)?
                .unwrap_or_default()
        }
        Op::Comment { .. } => String::new(),
    };
    let mut answer: Option<(Outcome, bool)> = None;
    let mut fired = crate::scheduler::fire::BoardFires::default();
    core.write(Vec::new(), |tx| {
        if let Some(kept) = receipt(tx, &request)? {
            answer = Some((kept, false));
            return Ok(());
        }
        tx.execute_batch("SAVEPOINT filing")?;
        let outcome = match decide(tx, &op, &repo, now) {
            Ok(outcome) => outcome,
            Err(message) => {
                tx.execute_batch("ROLLBACK TO filing")?;
                Outcome::Refused { message }
            }
        };
        tx.execute_batch("RELEASE filing")?;
        if let Some(seq) = outcome.seq()
            && !matches!(outcome, Outcome::Fixed { .. })
        {
            if !repo.is_empty() && !matches!(op, Op::Report { .. }) {
                tx.execute(
                    "UPDATE issues SET repo = ?2 WHERE seq = ?1 AND repo IS NULL",
                    params![seq, repo],
                )?;
            }
            cleanup::consider(tx, seq, &op, now)?;
        }
        // A new issue tells its project's swarm (when its hub is on) and fires the
        // project's `issue_filed` automations, in this transaction.
        if let (Op::Report { filed, report }, Outcome::Filed { seq }) = (&op, &outcome) {
            let on = crate::hub::load(tx, &report.project)?.is_some_and(|hub| hub.enabled);
            if on {
                crate::hub::inbox::insert(
                    tx,
                    &report.project,
                    ftll_protocol::hub::InboxKind::IssueFiled,
                    Some(&report.thread),
                    Some(&report.machine),
                    &format!("Issue #{seq} filed"),
                    "For awareness only. Construct handles cleanup. Do not start a second worker.",
                    &format!("issue:{seq}"),
                    now,
                )?;
            }
            fired = crate::scheduler::fire::issue(
                tx,
                &report.project,
                &report.thread,
                *seq,
                &filed.title,
                &request,
                now,
            )?;
            let inserts = std::mem::take(&mut fired.inserts);
            let claimed = !inserts.is_empty();
            crate::scheduler::fire::insert_board(tx, inserts, now)?;
            answer = Some((outcome.clone(), on || claimed));
        } else {
            answer = Some((outcome.clone(), false));
        }
        tx.execute(
            "INSERT INTO issue_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
            params![request.as_str(), serde_json::to_string(&outcome)?, now],
        )?;
        tx.execute("DELETE FROM issue_receipts WHERE at < ?1", [now - KEEP])?;
        Ok(())
    })
    .map_err(db)?;
    let (outcome, woke) = answer.ok_or_else(|| db("nothing was decided"))?;
    if outcome.seq().is_some() {
        core.hub_signal().bump();
        core.queue_signal().bump();
    }
    if woke {
        // The fires' own events (the automation feed) ride after the rows they describe.
        if !fired.events.is_empty() {
            core.write(fired.events, |_| Ok(())).map_err(db)?;
        }
        core.scheduler_signal().bump();
    }
    Ok(outcome)
}

fn receipt(tx: &Transaction, request: &RequestId) -> rusqlite::Result<Option<Outcome>> {
    let kept: Option<String> = tx
        .query_row(
            "SELECT outcome FROM issue_receipts WHERE request = ?1",
            [request.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(kept.and_then(|text| serde_json::from_str(&text).ok()))
}

fn decide(tx: &Transaction, op: &Op, repo: &str, now: Millis) -> Result<Outcome, String> {
    let sql = |error: rusqlite::Error| error.to_string();
    match op {
        Op::Report { filed, report } => {
            rate(tx, &report.thread, now)?;
            let terms = words(&filed.title);
            let cause = filed.cause.as_deref().map(fingerprint).filter(|s| !s.is_empty());
            if let Some((seq, title, fixed)) =
                similar(tx, repo, report, filed, &terms, cause.as_deref()).map_err(sql)?
            {
                if let Some(pr) = fixed {
                    return Ok(Outcome::Fixed { seq, pr });
                }
                let independent: bool = tx
                    .query_row(
                        "SELECT NOT EXISTS(SELECT 1 FROM issue_reports WHERE issue = ?1 AND thread = ?2)",
                        params![seq, report.thread.as_str()],
                        |r| r.get(0),
                    )
                    .map_err(sql)?;
                tx.execute(
                    "UPDATE issues SET priority = min(max(0, priority - ?2), ?3), cause = coalesce(cause, ?4),
                        repo = ?5 WHERE seq = ?1",
                    params![seq, independent, filed.priority.unwrap_or(LOWEST), cause, repo],
                ).map_err(sql)?;
                add_report(tx, seq, report, now).map_err(sql)?;
                if let Some(workaround) = &filed.workaround {
                    add_comment(
                        tx,
                        seq,
                        &Who::Agent {
                            who: report.who(),
                            thread: report.thread.clone(),
                        },
                        workaround,
                        true,
                        now,
                    )
                    .map_err(sql)?;
                }
                let reports = count(tx, "issue_reports", seq).map_err(sql)?;
                return Ok(Outcome::Joined { seq, title, reports });
            }
            tx.execute(
                "INSERT INTO issues (title, intent, details, workaround, status, priority, tags, words, created, updated, owner, repo, cause)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11, ?12)",
                params![
                    filed.title,
                    filed.intent,
                    filed.details,
                    filed.workaround,
                    Status::Triage.name(),
                    filed.priority.unwrap_or(2).min(LOWEST),
                    serde_json::to_string(&filed.tags).unwrap_or_else(|_| "[]".into()),
                    fingerprint(&filed.title),
                    now, report.project.as_str(), repo, cause
                ],
            )
            .map_err(sql)?;
            let seq = u64::try_from(tx.last_insert_rowid()).unwrap_or_default();
            add_report(tx, seq, report, now).map_err(sql)?;
            Ok(Outcome::Filed { seq })
        }
        Op::Comment {
            seq,
            who,
            body,
            workaround,
        } => {
            open_issue(tx, *seq)?;
            if let Who::Agent { thread, .. } = who {
                rate(tx, thread, now)?;
            }
            add_comment(tx, *seq, who, body, *workaround, now).map_err(sql)?;
            touch(tx, *seq, now).map_err(sql)?;
            Ok(Outcome::Changed { seq: *seq })
        }
        Op::Triage { seq, triage } => {
            open_issue(tx, *seq)?;
            if let Some(status) = triage.status {
                if status.is_open()
                    && tx
                        .query_row(
                            "SELECT fixed_pr IS NOT NULL FROM issues WHERE seq = ?1",
                            [seq],
                            |r| r.get::<_, bool>(0),
                        )
                        .map_err(sql)?
                {
                    return Err("Report a regression to track a problem after a merged fix.".into());
                }
                tx.execute(
                    "UPDATE issues SET status = ?2 WHERE seq = ?1",
                    params![seq, status.name()],
                )
                .map_err(sql)?;
            }
            if let Some(priority) = triage.priority {
                tx.execute(
                    "UPDATE issues SET priority = ?2 WHERE seq = ?1",
                    params![seq, priority.min(LOWEST)],
                )
                .map_err(sql)?;
            }
            if let Some(tags) = &triage.tags {
                let tags = ftll_protocol::feedback::tags(tags)?;
                tx.execute(
                    "UPDATE issues SET tags = ?2 WHERE seq = ?1",
                    params![seq, serde_json::to_string(&tags).unwrap_or_default()],
                )
                .map_err(sql)?;
            }
            touch(tx, *seq, now).map_err(sql)?;
            Ok(Outcome::Changed { seq: *seq })
        }
        Op::Merge { seq, into } => {
            open_issue(tx, *seq)?;
            open_issue(tx, *into)?;
            let can_merge: bool = tx.query_row(
                "SELECT a.seq != b.seq AND (coalesce(a.repo = b.repo,0) OR (a.owner = b.owner AND (a.repo IS NULL OR b.repo IS NULL)))
                   AND a.task_seq IS NULL AND a.fixed_pr IS NULL AND b.status != 'closed'
                   FROM issues a JOIN issues b ON b.seq = ?2 WHERE a.seq = ?1",
                params![seq, into], |row| row.get(0),
            ).map_err(sql)?;
            if !can_merge {
                return Err(
                    "Keep the issue with a task and merge only open issues in the same repository.".into(),
                );
            }
            tx.execute("UPDATE issues SET risk = coalesce(risk, (SELECT risk FROM issues WHERE seq = ?1)),
                risk_context = coalesce(risk_context, (SELECT risk_context FROM issues WHERE seq = ?1)),
                risk_thread = coalesce(risk_thread, (SELECT risk_thread FROM issues WHERE seq = ?1)) WHERE seq = ?2",
                params![seq, into]).map_err(sql)?;
            for table in ["issue_reports", "issue_comments"] {
                tx.execute(
                    &format!("UPDATE {table} SET issue = ?2 WHERE issue = ?1"),
                    params![seq, into],
                )
                .map_err(sql)?;
            }
            tx.execute(
                "UPDATE issues SET status = 'closed', route = NULL, merged_into = ?2, updated = ?3 WHERE seq = ?1",
                params![seq, into, now],
            )
            .map_err(sql)?;
            touch(tx, *into, now).map_err(sql)?;
            Ok(Outcome::Changed { seq: *into })
        }
    }
}

fn rate(tx: &Transaction, thread: &ThreadId, now: Millis) -> Result<(), String> {
    let since = now - WINDOW;
    let filed: u32 = tx
        .query_row(
            "SELECT (SELECT COUNT(*) FROM issue_reports WHERE thread = ?1 AND at >= ?2)
                  + (SELECT COUNT(*) FROM issue_comments WHERE thread = ?1 AND at >= ?2)",
            params![thread.as_str(), since],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if filed >= RATE {
        return Err(format!(
            "This thread has filed {filed} reports and comments in the last {} minutes, the most it may. \
Carry on with your task; the issues already filed are enough.",
            WINDOW / 60_000
        ));
    }
    Ok(())
}

fn exists(tx: &Transaction, seq: u64) -> Result<Status, String> {
    let status: Option<String> = tx
        .query_row("SELECT status FROM issues WHERE seq = ?1", [seq], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|error| error.to_string())?;
    status
        .and_then(|status| Status::parse(&status))
        .ok_or_else(|| format!("There is no issue #{seq}."))
}

fn open_issue(tx: &Transaction, seq: u64) -> Result<(), String> {
    let merged: Option<i64> = tx
        .query_row("SELECT merged_into FROM issues WHERE seq = ?1", [seq], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|error| error.to_string())?
        .flatten();
    exists(tx, seq)?;
    match merged {
        Some(into) => Err(format!("Issue #{seq} was merged into #{into}; use that one.")),
        None => Ok(()),
    }
}

fn touch(tx: &Transaction, seq: u64, now: Millis) -> rusqlite::Result<()> {
    tx.execute("UPDATE issues SET updated = ?2 WHERE seq = ?1", params![seq, now])?;
    Ok(())
}

fn count(conn: &Connection, table: &str, seq: u64) -> rusqlite::Result<u32> {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM {table} WHERE issue = ?1"),
        [seq],
        |row| row.get(0),
    )
}

fn add_report(tx: &Transaction, seq: u64, report: &Report, now: Millis) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO issue_reports (issue, thread, project, machine, backend, model, captain, health, checkout, workaround, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            seq,
            report.thread.as_str(),
            report.project.as_str(),
            report.machine.as_str(),
            report.backend,
            report.model,
            report.captain,
            report.health,
            report.checkout.as_ref().and_then(|c| serde_json::to_string(c).ok()),
            report.workaround,
            now
        ],
    )?;
    touch(tx, seq, now)
}

fn add_comment(
    tx: &Transaction,
    seq: u64,
    who: &Who,
    body: &str,
    workaround: bool,
    now: Millis,
) -> rusqlite::Result<()> {
    let (author, thread) = who.author();
    tx.execute(
        "INSERT INTO issue_comments (issue, author, thread, body, workaround, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![seq, author, thread.map(ThreadId::as_str), body, workaround, now],
    )?;
    Ok(())
}

/// The issues a batch's threads filed (each issue once), oldest first.
pub fn filed_by_batch(conn: &Connection, batch: &str) -> rusqlite::Result<Vec<u64>> {
    let mut statement = conn.prepare(
        "SELECT DISTINCT r.issue FROM issue_reports r
         JOIN swarm_items i ON i.thread = r.thread
         WHERE i.batch = ?1
         ORDER BY r.issue",
    )?;
    let rows = statement.query_map([batch], |row| row.get::<_, u64>(0))?;
    rows.collect()
}

/// Whether `thread` is a swarm orchestrator given triage: a project hub's PM, or a named swarm's
/// captain, whose settings say `triage_issues`. People always may; other agents never.
pub fn may_triage(conn: &Connection, thread: &ThreadId) -> crate::Result<bool> {
    if let Some(project) = crate::hub::pm_project(conn, thread)?
        && let Some(hub) = crate::hub::load(conn, &project)?
        && hub.settings.triage_issues == Some(true)
    {
        return Ok(true);
    }
    if let Some(captain) = crate::captain::captain_of(conn, thread)?
        && let Some(row) = crate::captain::load(conn, &captain)?
        && row.settings.triage_issues == Some(true)
    {
        return Ok(true);
    }
    Ok(false)
}

// Likeness

const STOP: &[&str] = &[
    "the", "and", "for", "with", "when", "that", "this", "from", "into", "not", "can", "cannot", "can't",
    "fails", "failed", "fail", "error", "does", "doesn't", "isn't", "are", "was", "has", "have", "but",
    "its",
];

/// A text's words for likeness: lowercase, 3 or more characters, no common ones.
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '\''))
        .map(|word| {
            word.trim_matches(|c: char| c == '.' || c == '-' || c == '\'')
                .to_lowercase()
        })
        .filter(|word| (word.chars().count() >= 3 || word == "ci") && !STOP.contains(&word.as_str()))
        .collect()
}

/// How alike two word sets are: shared words over all words.
pub fn likeness(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let all = a.union(b).count();
    if all == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / all as f64
}

fn fingerprint(text: &str) -> String {
    words(text).into_iter().collect::<Vec<_>>().join(" ")
}

type Match = (u64, String, Option<String>);

/// Prefer an open issue over an older fix. A reproduced regression starts a new issue.
fn similar(
    conn: &Connection,
    repo: &str,
    report: &Report,
    filed: &Filed,
    terms: &BTreeSet<String>,
    cause: Option<&str>,
) -> rusqlite::Result<Option<Match>> {
    let mut statement = conn.prepare(
        "SELECT seq, title, cause, fixed_pr FROM issues
         WHERE (repo = ?1 OR (repo IS NULL AND owner = ?2)) AND merged_into IS NULL
         AND (status != 'closed' OR (fixed_pr IS NOT NULL AND NOT ?3))
         ORDER BY fixed_pr IS NOT NULL, updated DESC, seq DESC",
    )?;
    let mut rows = statement.query(params![repo, report.project.as_str(), filed.regression])?;
    let mut best = None;
    let mut top = 0.0;
    while let Some(row) = rows.next()? {
        let fixed: Option<String> = row.get(3)?;
        if fixed.is_some() && best.is_some() {
            break;
        }
        let title: String = row.get(1)?;
        let same = title.eq_ignore_ascii_case(&filed.title)
            || (cause.is_some() && cause == row.get::<_, Option<String>>(2)?.as_deref());
        let score = if same {
            1.0
        } else {
            likeness(terms, &words(&title))
        };
        if score >= SAME && score > top {
            best = Some((row.get(0)?, title, fixed));
            top = score;
            if same {
                break;
            }
        }
    }
    Ok(best)
}

// Reading

fn tags_of(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

fn summary_of(conn: &Connection, seq: u64) -> rusqlite::Result<Option<Summary>> {
    let row = conn
        .query_row(
            "SELECT title, status, priority, tags, workaround IS NOT NULL, created, updated, task_project, task_seq, merged_into
             FROM issues WHERE seq = ?1",
            [seq],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u8>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, Millis>(5)?,
                    row.get::<_, Millis>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<u64>>(8)?,
                    row.get::<_, Option<u64>>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((
        title,
        status,
        priority,
        tags,
        workaround,
        created,
        updated,
        task_project,
        task_seq,
        merged_into,
    )) = row
    else {
        return Ok(None);
    };
    let first: Option<Report> = reports(conn, seq, 1, true)?.into_iter().next();
    let reports = count(conn, "issue_reports", seq)?;
    let comments = count(conn, "issue_comments", seq)?;
    let commented: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM issue_comments WHERE issue = ?1 AND workaround = 1)
             OR EXISTS (SELECT 1 FROM issue_reports WHERE issue = ?1 AND workaround = 1)",
        [seq],
        |row| row.get(0),
    )?;
    let (project, automatic_cleanup, cleanup) = cleanup::summary(conn, seq)?;
    Ok(Some(Summary {
        project,
        automatic_cleanup,
        cleanup,
        seq,
        title,
        status: Status::parse(&status).unwrap_or(Status::Triage),
        priority,
        tags: tags_of(&tags),
        reporter: first.map(|report| report.who()).unwrap_or_default(),
        reports,
        comments,
        has_workaround: workaround || commented,
        created,
        updated,
        task: match task_project.zip(task_seq) {
            Some((project, seq)) => {
                let status: Option<String> = conn
                    .query_row(
                        "SELECT status FROM board_tasks WHERE project = ?1 AND seq = ?2",
                        params![project, seq],
                        |row| row.get(0),
                    )
                    .optional()?;
                Some(TaskLink {
                    project: ProjectId(project),
                    seq,
                    done: status.as_deref() == Some("done"),
                })
            }
            None => None,
        },
        merged_into,
    }))
}

fn reports(conn: &Connection, seq: u64, limit: usize, oldest: bool) -> rusqlite::Result<Vec<Report>> {
    let order = if oldest { "ASC" } else { "DESC" };
    let mut statement = conn.prepare(&format!(
        "SELECT thread, project, machine, backend, model, captain, health, checkout, workaround, at
         FROM issue_reports WHERE issue = ?1 ORDER BY at {order}, id {order} LIMIT ?2"
    ))?;
    let rows = statement.query_map(params![seq, limit as i64], |row| {
        Ok(Report {
            thread: ThreadId(row.get(0)?),
            project: ProjectId(row.get(1)?),
            machine: MachineId(row.get(2)?),
            backend: row.get(3)?,
            model: row.get(4)?,
            captain: row.get(5)?,
            health: row.get(6)?,
            checkout: row
                .get::<_, Option<String>>(7)?
                .and_then(|text| serde_json::from_str::<Checkout>(&text).ok()),
            workaround: row.get(8)?,
            at: row.get(9)?,
        })
    })?;
    rows.collect()
}

/// An issue in full, or `None`.
pub fn issue(conn: &Connection, seq: u64) -> rusqlite::Result<Option<Issue>> {
    let Some(summary) = summary_of(conn, seq)? else {
        return Ok(None);
    };
    let (intent, details, workaround) = conn.query_row(
        "SELECT intent, details, workaround FROM issues WHERE seq = ?1",
        [seq],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let mut statement = conn.prepare(
        "SELECT author, thread, body, workaround, at FROM (
             SELECT * FROM issue_comments WHERE issue = ?1 ORDER BY id DESC LIMIT ?2
         ) ORDER BY id",
    )?;
    let comments = statement
        .query_map(params![seq, MAX_SHOWN as i64], |row| {
            Ok(Comment {
                author: row.get(0)?,
                thread: row.get::<_, Option<String>>(1)?.map(ThreadId),
                body: row.get(2)?,
                workaround: row.get(3)?,
                at: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(Issue {
        summary,
        intent,
        details,
        workaround,
        filed: reports(conn, seq, MAX_SHOWN, false)?,
        discussion: comments,
    }))
}

/// A page of issues for `query`, with the counts beside it.
pub fn page(conn: &Connection, query: &Query) -> rusqlite::Result<Page> {
    let mut statement = conn.prepare(
        "SELECT seq, status, priority, title, intent, details, tags, updated, workaround IS NOT NULL
         FROM issues WHERE merged_into IS NULL",
    )?;
    struct Row {
        seq: u64,
        status: Status,
        priority: u8,
        text: BTreeSet<String>,
        tags: Vec<String>,
        created_order: u64,
        workaround: bool,
    }
    let wanted = words(&query.text);
    let rows: Vec<Row> = statement
        .query_map([], |row| {
            let title: String = row.get(3)?;
            let intent: String = row.get(4)?;
            let details: String = row.get(5)?;
            let tags = tags_of(&row.get::<_, String>(6)?);
            let mut text = words(&format!("{title} {intent} {details}"));
            text.extend(tags.iter().cloned());
            Ok(Row {
                seq: row.get(0)?,
                status: Status::parse(&row.get::<_, String>(1)?).unwrap_or(Status::Triage),
                priority: row.get(2)?,
                text,
                tags,
                created_order: row.get(0)?,
                workaround: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut stats = Stats::default();
    for row in &rows {
        *stats.statuses.entry(row.status.name().to_owned()).or_default() += 1;
        if row.status.is_open() {
            stats.open += 1;
        } else {
            stats.closed += 1;
        }
    }
    let mut matching: Vec<&Row> = rows
        .iter()
        .filter(|row| match query.scope {
            Scope::Open => row.status.is_open(),
            Scope::Closed => !row.status.is_open(),
            Scope::All => true,
        })
        .filter(|row| query.statuses.is_empty() || query.statuses.contains(&row.status))
        .filter(|row| {
            wanted.is_empty()
                || wanted
                    .iter()
                    .all(|word| row.text.iter().any(|w| w.contains(word.as_str())))
        })
        .collect();
    // The side panel describes open issues, whatever the list shows.
    let mut by_model: BTreeMap<String, u32> = BTreeMap::new();
    let mut by_machine: BTreeMap<String, u32> = BTreeMap::new();
    let mut tags: BTreeMap<String, u32> = BTreeMap::new();
    let mut summaries: BTreeMap<u64, Summary> = BTreeMap::new();
    for row in rows.iter().filter(|row| row.status.is_open()) {
        stats.priorities[usize::from(row.priority.min(LOWEST))] += 1;
        for tag in &row.tags {
            *tags.entry(tag.clone()).or_default() += 1;
        }
        for report in reports(conn, row.seq, usize::MAX >> 1, true)? {
            stats.reports += 1;
            let model = report.who();
            let model = model
                .rsplit_once(" on ")
                .map_or(model.as_str(), |(model, _)| model)
                .to_owned();
            *by_model.entry(model).or_default() += 1;
            *by_machine.entry(report.machine.to_string()).or_default() += 1;
        }
        if let Some(summary) = summary_of(conn, row.seq)? {
            if summary.has_workaround {
                stats.with_workaround += 1;
            }
            summaries.insert(row.seq, summary);
        }
    }
    let ranked = |map: BTreeMap<String, u32>| {
        let mut list: Vec<(String, u32)> = map.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        list
    };
    stats.by_model = ranked(by_model);
    stats.by_machine = ranked(by_machine);
    stats.tags = ranked(tags);

    if query.workarounds {
        let mut keep = Vec::new();
        for row in matching {
            let has = match summaries.get(&row.seq) {
                Some(summary) => summary.has_workaround,
                None => summary_of(conn, row.seq)?.is_some_and(|s| s.has_workaround) || row.workaround,
            };
            if has {
                keep.push(row);
            }
        }
        matching = keep;
    }
    match query.sort {
        Sort::Newest => matching.sort_by_key(|row| std::cmp::Reverse(row.created_order)),
        Sort::Priority => matching.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then(b.created_order.cmp(&a.created_order))
        }),
    }
    let total = u32::try_from(matching.len()).unwrap_or(u32::MAX);
    let limit = query.limit.clamp(1, MAX_LIST) as usize;
    let mut issues = Vec::new();
    for row in matching.into_iter().skip(query.offset as usize).take(limit) {
        let summary = match summaries.remove(&row.seq) {
            Some(summary) => Some(summary),
            None => summary_of(conn, row.seq)?,
        };
        issues.extend(summary);
    }
    Ok(Page {
        query: query.clone(),
        issues,
        total,
        stats,
    })
}

/// The open issues and merged fixes most like `text`, best first.
pub fn search(
    conn: &Connection,
    repo: &str,
    project: &ProjectId,
    text: &str,
    limit: usize,
) -> rusqlite::Result<Vec<(Summary, f64)>> {
    let wanted = words(text);
    let mut statement = conn.prepare(
        "SELECT seq, words || ' ' || coalesce(cause, ''), tags FROM issues
        WHERE (repo = ?1 OR (repo IS NULL AND owner = ?2)) AND (status != 'closed' OR fixed_pr IS NOT NULL)
        AND merged_into IS NULL",
    )?;
    let mut scored: Vec<(u64, f64)> = statement
        .query_map(params![repo, project.as_str()], |row| {
            Ok((
                row.get::<_, u64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .filter_map(Result::ok)
        .map(|(seq, theirs, tags)| {
            let mut theirs: BTreeSet<String> = theirs
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(str::to_owned)
                .collect();
            theirs.extend(tags_of(&tags));
            let shared = wanted.intersection(&theirs).count() as f64;
            (
                seq,
                if wanted.is_empty() {
                    0.0
                } else {
                    shared / wanted.len() as f64
                },
            )
        })
        .filter(|(_, score)| *score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
    let mut out = Vec::new();
    for (seq, score) in scored.into_iter().take(limit) {
        if let Some(summary) = summary_of(conn, seq)? {
            out.push((summary, score));
        }
    }
    Ok(out)
}

/// The report's context for `thread` on `machine`, from the commander's state: the backend and
/// model, the swarm, and the machine's health at this moment.
pub fn context(
    core: &Core,
    fleet: &crate::fleet::Live,
    thread: &ftll_protocol::Thread,
    machine: &MachineId,
    checkout: Option<Checkout>,
) -> Report {
    let status = core
        .machines()
        .into_iter()
        .find(|m| &m.id == machine)
        .map_or_else(
            || "unknown".to_owned(),
            |m| format!("{:?}", m.status).to_lowercase(),
        );
    let health = match fleet.health(machine) {
        Some(backend) if backend.healthy => format!(
            "{status}, {} {} healthy",
            backend.id,
            backend.version.as_deref().unwrap_or("")
        ),
        Some(backend) => format!(
            "{status}, {} unhealthy: {}",
            backend.id,
            backend.error.as_deref().unwrap_or("no reason given")
        ),
        None => status,
    };
    let captain = crate::captain::crew_of(core.conn(), &thread.id)
        .ok()
        .flatten()
        .map(|captain| captain.0);
    Report {
        thread: thread.id.clone(),
        project: thread.project.clone(),
        machine: machine.clone(),
        backend: thread.backend.clone(),
        model: thread.model.clone(),
        captain,
        health: health.split_whitespace().collect::<Vec<_>>().join(" "),
        checkout,
        workaround: false,
        at: core.now(),
    }
}
