//! A generation binds the answer to the choice the person actually saw. No answer raises
//! a budget, authorizes an expense or approves a merge.

use ftll_protocol::queue::{Answer, Decision, Diagram, Entry, Evidence, Kind, OptionChange};
use ftll_protocol::{ErrorCode, Millis, ProjectId, RpcError, ThreadId};
use rusqlite::{Connection, params};

use super::{DAY, STARTS, audit, db, entry_key, ready};
use crate::{
    core::Core,
    queue::{self, Answered},
};

const ACTIVATE: &str = "Activate cleanup";
const OFF: &str = "Turn off automatic cleanup";
const MANUAL: &str = "Keep for manual triage";
const DEFER: &str = "Try tomorrow";
const SCOPE: &str = "Propose a small fix";
const CLOSE: &str = "Close without a fix";

pub(super) fn activate(core: &mut Core, seq: u64, repo: &str, name: &str, now: Millis) -> crate::Result<()> {
    core.write(Vec::new(), |tx| {
        if tx.execute(
            "INSERT OR IGNORE INTO cleanup_activation (repo, name, at) VALUES (?1, ?2, ?3)",
            params![repo, name, now],
        )? > 0
        {
            audit(
                tx,
                seq,
                "Waiting for activation",
                "The project swarm is asleep.",
                now,
            )?;
        }
        Ok(())
    })?;
    core.queue_signal().bump();
    Ok(())
}

fn activations(conn: &Connection) -> crate::Result<Vec<Entry>> {
    let mut statement = conn.prepare(
        "SELECT a.id, a.repo, a.name, a.at, count(*)
        FROM cleanup_activation a JOIN issues i ON i.repo = a.repo
        WHERE NOT a.approved AND i.route = 'pending' AND i.risk IS NULL
        GROUP BY a.id ORDER BY a.id LIMIT 50",
    )?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let id: u64 = row.get(0)?;
        let repo: String = row.get(1)?;
        let name: String = row.get(2)?;
        let total: u32 = row.get(4)?;
        let mut entry = queue::bare(
            format!("cleanup:activate:{id}"),
            Kind::Notice,
            row.get(3)?,
            format!("Activate the cleanup for {}?", crate::swarm::cut(&name, 160)),
        );
        let mut issues = conn.prepare("SELECT seq, title, owner,
            (SELECT thread FROM issue_reports WHERE issue = i.seq ORDER BY id LIMIT 1)
            FROM issues i WHERE i.repo = ?1 AND route = 'pending' AND risk IS NULL ORDER BY priority, seq LIMIT 6")?;
        let mut list = issues.query([&repo])?;
        let mut lines = Vec::new();
        let mut sources = Vec::new();
        while let Some(issue) = list.next()? {
            let seq: u64 = issue.get(0)?;
            let title: String = issue.get(1)?;
            let thread = ThreadId(issue.get(3)?);
            entry.project.get_or_insert(ProjectId(issue.get(2)?));
            entry.thread.get_or_insert(thread.clone());
            lines.push(format!("#{seq} {}", crate::swarm::cut(&title, 100)));
            sources.push((seq, thread));
        }
        if total > 6 {
            lines.push(format!("And {} more", total - 6));
        }
        let context = format!(
            "{}\nUp to {STARTS} cleanup starts per UTC day, within Construct's budget.",
            lines.join("\n")
        );
        let why = "The project swarm is asleep. Only you can authorize ongoing work in this repository.";
        let yes = "Start the project swarm for these issues and future eligible reports. Each worker opens a PR for review. Pause still applies.";
        let no = "Leave these issues open. No automatic work starts until you turn cleanup on again.";
        entry.options = vec![ACTIVATE.into(), OFF.into()];
        entry.recommended = Some(0);
        let links = sources
            .into_iter()
            .map(|(seq, thread)| Evidence::Thread {
                label: format!("Issue #{seq} · reporting thread"),
                thread,
            })
            .collect();
        explain(&mut entry, context, why, links, [yes, no], false)?;
        out.push(entry);
    }
    Ok(out)
}

pub(super) fn ask(
    core: &mut Core,
    seq: u64,
    reason: &str,
    budget: Option<&str>,
    now: Millis,
) -> crate::Result<()> {
    core.write(Vec::new(), |tx| {
        tx.execute(
            "UPDATE issues SET route = 'waiting', generation = generation + 1,
            decision = ?2, updated = ?3, budget_reason = ?4 WHERE seq = ?1",
            params![seq, reason, now, budget],
        )?;
        audit(tx, seq, "Waiting for a decision", budget.unwrap_or(reason), now)
    })?;
    core.queue_signal().bump();
    Ok(())
}

pub(crate) fn entries(conn: &Connection) -> crate::Result<Vec<Entry>> {
    let mut statement = conn.prepare(
        "SELECT seq, generation, title, updated, owner, decision, worker, budget_reason, risk_context, risk_thread
        FROM issues i LEFT JOIN cleanup_settings s ON s.repo = i.repo
        WHERE route = 'waiting' AND coalesce(enabled,1) AND status != 'closed'
        ORDER BY priority, updated, seq LIMIT 50",
    )?;
    let mut rows = statement.query([])?;
    let mut entries = activations(conn)?;
    while let Some(row) = rows.next()? {
        let seq: u64 = row.get(0)?;
        let key = entry_key(seq, row.get(1)?);
        let title: String = row.get(2)?;
        let mut entry = queue::bare(
            key,
            Kind::Notice,
            row.get(3)?,
            format!("How should the swarm handle issue #{seq}?"),
        );
        entry.project = Some(ProjectId(row.get(4)?));
        let reason: String = row.get(5)?;
        let worker = row.get::<_, Option<String>>(6)?.map(ThreadId);
        let reports = super::super::count(conn, "issue_reports", seq)?;
        let count = if reports == 1 {
            "1 report".to_owned()
        } else {
            format!("{reports} reports")
        };
        let sources = super::super::reports(conn, seq, 4, true)?;
        entry.thread = worker
            .clone()
            .or_else(|| sources.first().map(|r| r.thread.clone()));
        let (choice, why, effect) = match reason.as_str() {
            "budget" => (DEFER, format!("{} You decide whether to retry tomorrow.", row.get::<_, String>(7)?),
                "Check both limits again after midnight UTC. The caps stay in place."),
            "blocked" => (CLOSE, "The swarm could not confirm a reviewed fix. You decide whether to keep tracking the issue.".into(),
                "Archive the issue without claiming it was fixed. No PR will merge."),
            "architecture" => (SCOPE, "Changing package boundaries affects other teams. You decide whether to ask for a narrower change.".into(),
                "Ask one worker for a localized PR. It must stop before changing the architecture."),
            "cost" => (SCOPE, "This proposal may add a recurring charge. Only you can authorize spending.".into(),
                "Ask one worker for a no-cost alternative. No purchase or subscription is approved."),
            _ => (SCOPE, "The reporter flagged a choice outside the worker's authority.".into(),
                "Ask one worker for a small, reversible PR within the current budget."),
        };
        let manual = "Leave the issue open for you. Construct will start no more work on it.";
        entry.options = vec![MANUAL.into(), choice.into()];
        entry.recommended = Some(u32::from(choice != CLOSE));
        let concern = row.get::<_, Option<String>>(9)?.map(ThreadId);
        let mut links: Vec<_> = sources
            .into_iter()
            .enumerate()
            .filter(|(_, source)| Some(&source.thread) != concern.as_ref())
            .map(|(index, source)| Evidence::Thread {
                label: format!("Issue #{seq} · report {}", index + 1),
                thread: source.thread,
            })
            .collect();
        if let Some(thread) = concern {
            links.insert(
                0,
                Evidence::Thread {
                    label: format!("Issue #{seq} · report that raised the concern"),
                    thread,
                },
            );
        }
        if let Some(thread) = worker {
            links.push(Evidence::Thread {
                label: format!("Issue #{seq} · cleanup worker"),
                thread,
            });
        }
        let mut context = format!("Issue #{seq} · {count}\n{}", crate::swarm::cut(&title, 480));
        if let Some(details) = row.get::<_, Option<String>>(8)? {
            let evidence = details
                .strip_prefix(&title)
                .and_then(|s| s.strip_prefix('\n'))
                .unwrap_or(&details);
            context.push_str(&format!("\n{evidence}"));
        }
        explain(
            &mut entry,
            context,
            &why,
            links,
            [manual, effect],
            reason == "architecture",
        )?;
        entries.push(entry);
    }
    Ok(entries)
}

fn explain(
    entry: &mut Entry,
    context: String,
    why: &str,
    links: Vec<Evidence>,
    changes: [&str; 2],
    architecture: bool,
) -> crate::Result<()> {
    const SCOPE_CHECK: &str = "flowchart LR
  Report --> Scope{Changes package boundaries?}
  Scope -->|Yes| Stop[Ask for architecture review]
  Scope -->|No| PR[Propose localized fix]";
    let options = entry
        .options
        .iter()
        .zip(changes)
        .enumerate()
        .map(|(i, (label, consequence))| OptionChange {
            label: label.clone(),
            consequence: consequence.into(),
            diagram: (architecture && i == 1).then(|| Diagram::Mermaid {
                source: SCOPE_CHECK.into(),
            }),
        })
        .collect();
    let mut card = Decision {
        question: entry.title.clone(),
        context,
        why_human: why.into(),
        links,
        options,
        // The client uses the recommended index to name the option in the user's language.
        recommendation: None,
    };
    ftll_mcp::tools::decision::check(&mut card, Some(&entry.title), &entry.options)
        .map_err(|error| std::io::Error::other(error.text))?;
    entry.decision_card = Some(Box::new(card));
    Ok(())
}

pub(crate) fn answer(core: &mut Core, key: &str, answer: &Answer, now: Millis) -> Result<Answered, RpcError> {
    let stale = || RpcError::new(ErrorCode::Conflict, "This issue no longer needs that decision.");
    let entry = entries(core.conn())
        .map_err(db)?
        .into_iter()
        .find(|entry| entry.key == key)
        .ok_or_else(stale)?;
    let activation = key
        .strip_prefix("cleanup:activate:")
        .and_then(|id| id.parse::<u64>().ok());
    let seq = match activation {
        Some(id) => id,
        None => key
            .split(':')
            .nth(1)
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or_else(stale)?,
    };
    let choice = match answer {
        Answer::Text { text } if entry.options.contains(text) => text.as_str(),
        Answer::Dismiss if activation.is_some() => OFF,
        Answer::Dismiss => MANUAL,
        _ => {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "Choose one of the issue's options.",
            ));
        }
    };
    if matches!(choice, SCOPE | DEFER | ACTIVATE) && !ready(core.conn()).map_err(db)? {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Resume Construct before scheduling cleanup.",
        ));
    }
    let due = if choice == DEFER {
        now - now.rem_euclid(DAY) + DAY
    } else {
        now
    };
    let event = ftll_protocol::Event::Queue(ftll_protocol::queue::Event::Answered {
        entry: key.to_owned(),
        answer: answer.clone(),
    });
    core.write(vec![event], |tx| {
        queue::claim_in(
            tx,
            key,
            &entry.title,
            &serde_json::to_string(answer)?,
            0,
            "done",
            None,
            now,
        )?;
        if let Some(id) = activation {
            let (repo, issue): (String, u64) = tx.query_row(
                "SELECT a.repo, min(i.seq) FROM cleanup_activation a JOIN issues i ON i.repo = a.repo
                WHERE a.id = ?1 AND NOT a.approved AND i.route = 'pending' AND i.risk IS NULL GROUP BY a.id",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if choice == ACTIVATE {
                tx.execute("UPDATE cleanup_activation SET approved = 1 WHERE id = ?1", [id])?;
            } else {
                tx.execute("DELETE FROM cleanup_activation WHERE id = ?1", [id])?;
                tx.execute(
                    "INSERT INTO cleanup_settings VALUES (?1, 0) ON CONFLICT(repo) DO UPDATE SET enabled = 0",
                    [&repo],
                )?;
            }
            return audit(
                tx,
                issue,
                choice,
                "User answered the repository activation request.",
                now,
            );
        }
        tx.execute(
            "UPDATE issues SET route = CASE
                WHEN ?2 = 'manual' OR task_seq IS NULL THEN ?2
                WHEN batch IS NULL THEN 'assigned'
                WHEN worker IS NULL THEN 'queued'
                ELSE 'active' END,
            due = ?3, decision = NULL, risk = NULL, risk_context = NULL, risk_thread = NULL,
            status = CASE WHEN ?4 THEN 'closed' ELSE 'todo' END, updated = ?5 WHERE seq = ?1",
            params![
                seq,
                if matches!(choice, SCOPE | DEFER) {
                    "pending"
                } else {
                    "manual"
                },
                due,
                choice == CLOSE,
                now
            ],
        )?;
        audit(tx, seq, choice, "User answered the cleanup decision.", now)
    })
    .map_err(db)?;
    core.hub_signal().bump();
    Ok(Answered::Here {
        question: false,
        hub: true,
    })
}
