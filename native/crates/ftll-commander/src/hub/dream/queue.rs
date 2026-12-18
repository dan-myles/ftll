//! Dreaming's part of the decision queue (`docs/COMMANDER.md` §3.8): a dream that proposed tasks
//! or habits waits in the Inbox for a person to accept them.
//!
//! - `dream:<project>:<run>`: "Keep them" keeps the habits (they stay on probation for promotion
//!   to the rules) and leaves the tasks on the Board; "Dismiss them" cancels the tasks and
//!   dismisses the habits; a plain dismissal leaves everything as it is. Each change runs as the
//!   user under `queue/<entry>/...`, so the queue's claim and each change's receipt land it once.

use ftll_protocol::hub::board::TaskStatus;
use ftll_protocol::hub::memory::{Actor, HabitAction};
use ftll_protocol::queue::{Answer, Entry, Kind};
use ftll_protocol::{ErrorCode, Millis, ProjectId, RequestId, RpcError};
use rusqlite::params;

use super::{ROW, row};
use crate::core::Core;
use crate::hub::memory::{self, Signed};

/// The two answers.
pub const KEEP: &str = "Keep them";
pub const DISMISS: &str = "Dismiss them";

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// Every ended dream whose proposals wait on the user, oldest first.
pub fn entries(core: &Core) -> crate::Result<Vec<Entry>> {
    let mut statement = core.conn().prepare_cached(&format!(
        "{ROW} WHERE decided = 0 AND state IN ('finished', 'partial') AND (tasks != '[]' OR habits != '[]')
          AND EXISTS (SELECT 1 FROM hubs h WHERE h.project = dream_runs.project AND h.enabled = 1)
          ORDER BY ended LIMIT 50"
    ))?;
    let runs: Vec<super::Row> = statement.query_map([], row)?.collect::<rusqlite::Result<_>>()?;
    Ok(runs
        .into_iter()
        .map(|run| {
            let mut what = Vec::new();
            if !run.tasks.is_empty() {
                what.push(plural(run.tasks.len(), "task"));
            }
            if !run.habits.is_empty() {
                what.push(plural(run.habits.len(), "habit"));
            }
            let mut lines: Vec<String> = run
                .tasks
                .iter()
                .map(|t| format!("Task #{}: {}", t.seq, t.title))
                .collect();
            lines.extend(run.habits.iter().map(|h| format!("Habit: {}", h.text)));
            Entry {
                key: format!("dream:{}:{}", run.project, run.id),
                kind: Kind::Question,
                urgent: false,
                at: run.ended.unwrap_or(run.started),
                title: format!("A dream proposed {}", what.join(" and ")),
                detail: lines.join("\n"),
                project: Some(run.project),
                thread: run.thread,
                machine: run.machine,
                swarm: true,
                options: vec![KEEP.to_owned(), DISMISS.to_owned()],
                recommended: Some(0),
                other: false,
                in_thread: false,
                decision_card: None,
                push_hooks: None,
                secret_name: None,
                approval: None,
                notify: false,
                failed: None,
                item: None,
            }
        })
        .collect())
}

/// Answers queue entry `dream:<rest>` as the user. Returns the entry's title for the record.
pub fn answer(
    core: &mut Core,
    key: &str,
    rest: &str,
    answer: &Answer,
    now: Millis,
) -> Result<String, RpcError> {
    let (project, run) = rest
        .rsplit_once(':')
        .ok_or_else(|| RpcError::bad_request("no such entry"))?;
    let run: u64 = run.parse().map_err(|_| RpcError::bad_request("no such entry"))?;
    let project = ProjectId(project.to_owned());
    let found = super::load(core.conn(), run)
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
        .filter(|r| r.project == project)
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such dream"))?;
    let keep = match answer {
        Answer::Text { text } if text == KEEP => Some(true),
        Answer::Text { text } if text == DISMISS => Some(false),
        Answer::Dismiss => None,
        _ => {
            return Err(RpcError::bad_request(format!(
                "answer {KEEP} or {DISMISS}, or dismiss it"
            )));
        }
    };
    if let Some(keep) = keep {
        let habits = memory::habits(core.conn(), &project).map_err(RpcError::internal)?;
        for habit in &found.habits {
            // A decision about the original proposal never changes a person's later edit.
            if !habits.iter().any(|h| {
                h.id == habit.id
                    && h.text == habit.text
                    && h.state == ftll_protocol::hub::memory::HabitState::Probation
            }) {
                continue;
            }
            let request = format!("queue/{key}/habit/{}", habit.id);
            let signed = Signed {
                project: &project,
                actor: Actor::User,
                thread: None,
                request: &request,
                now,
            };
            let action = if keep {
                HabitAction::Keep
            } else {
                HabitAction::Dismiss
            };
            // A habit someone settled already stays as they left it.
            let _ = memory::apply(
                core,
                &signed,
                memory::Change::Habit {
                    habit: habit.id,
                    action,
                },
            );
        }
        if !keep {
            for task in &found.tasks {
                // A task someone took up already stays.
                let todo = crate::hub::board::load(core.conn(), &project, task.seq)
                    .ok()
                    .flatten()
                    .is_some_and(|t| t.status == TaskStatus::Todo);
                if !todo {
                    continue;
                }
                let request = RequestId(format!("queue/{key}/task/{}", task.seq));
                let op = crate::hub::board::Op::SetStatus {
                    seq: task.seq,
                    status: TaskStatus::Cancelled,
                };
                let _ = crate::hub::board::apply(core, &request, &crate::hub::board::Who::User, &project, op);
            }
        }
    }
    core.conn()
        .execute(
            "UPDATE dream_runs SET decided = 1 WHERE id = ?1",
            params![run as i64],
        )
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
    core.hub_signal().bump();
    Ok(match keep {
        Some(true) => "Kept a dream's proposals".into(),
        Some(false) => "Dismissed a dream's proposals".into(),
        None => "Left a dream's proposals as they are".into(),
    })
}
