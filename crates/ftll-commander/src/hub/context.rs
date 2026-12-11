//! The context block every thread of a hub project gets on its session before each turn, built
//! here from the commander's state when its satellite asks (`hub.context`). A thread whose project
//! has no hub on gets none. Capped at [`CONTEXT_CAP`] characters; what is cut says which tool call
//! reads the rest. Memory (H2) reads each file's current revision, never the disk; the Board joins
//! it as its unit lands.
//!
//! [`CONTEXT_CAP`]: ftll_protocol::hub::project::CONTEXT_CAP

use ftll_protocol::hub::project::{CONTEXT_CAP, PLANNER_LINE};
use ftll_protocol::hub::{Context, Purpose, Role};
use ftll_protocol::{MachineId, ThreadId};

use super::{load, mirrored, pm_project, status_word, worker_project, workers};
use crate::core::Core;

// Hub finish (H11)
/// How the orchestrator delegates: the Board first, each worker in its own worktree.
pub const CHARTER: &str = "Delegation charter: 1. Put each piece of work on the Board first (project_board create), \
small enough for one worker. 2. Launch one worker per task with ftll_thread launch, worktree: true, its brief naming \
the task (#seq); it claims the task and completes it with its branch and head. 3. Review with a worker launched with \
purpose: review, then land or reopen the task. Never edit files yourself.\n";

/// Workers listed before the rest are summed up.
const LISTED: usize = 20;

/// What `thread`'s session carries, asked for by `machine`, the satellite it runs on: `None` for
/// a thread in no swarm, or one that isn't that machine's.
pub fn context(core: &Core, machine: &MachineId, thread: &ThreadId) -> crate::Result<Option<Context>> {
    let hub = project_context(core, machine, thread)?;
    // Named swarms (H7): a captain's or crew thread's block goes first.
    crate::captain::context::merge(core, machine, thread, hub)
}

/// The project hub's block for `thread`: `None` for a thread of a project with no hub on, or one
/// that isn't `machine`'s.
fn project_context(core: &Core, machine: &MachineId, thread: &ThreadId) -> crate::Result<Option<Context>> {
    let Some(found) = mirrored(core, thread) else {
        return Ok(None);
    };
    if found.machine.as_ref() != Some(machine) {
        return Ok(None);
    }
    let conn = core.conn();
    let Some(row) = load(conn, &found.project)?.filter(|row| row.enabled) else {
        return Ok(None);
    };
    let role = if pm_project(conn, thread)?.as_ref() == Some(&row.project) {
        Role::Pm
    // Dreaming (H8)
    } else if super::dream::tool::worker_of(conn, &row.project, thread)?.is_some() {
        Role::Dream
    } else if worker_project(conn, thread)?.as_ref() == Some(&row.project) {
        Role::Worker
    } else {
        Role::Member
    };
    let name = core.project(&row.project)?.map(|p| p.name).unwrap_or_default();
    let mut head = format!("FTLL project hub for \"{name}\", current as of this turn.\n");
    match row
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        Some(goal) => head.push_str(&format!("Goal: {goal}\n")),
        None => head.push_str("Goal: none set yet.\n"),
    }
    let pm = row.pm.as_ref().map(ThreadId::as_str).unwrap_or("not started yet");
    match role {
        Role::Pm => {
            head.push_str(PLANNER_LINE);
            head.push_str(
                "\nYou plan and delegate: launch workers with ftll_thread (launch), follow them with wait and read. \
                 Each worker that finishes wakes you with a batch naming it.\n",
            );
            // Hub finish (H11): the delegation charter.
            head.push_str(CHARTER);
        }
        Role::Worker => head.push_str(&format!(
            "Role: worker, launched by this project's orchestrator ({pm}). Do the task in your brief; your last \
             message is your report.\n"
        )),
        // Named swarms (H7): never decided here; a captain's or crew block goes ahead of this one.
        Role::Member | Role::Captain | Role::Crew => head.push_str(&format!(
            "Role: a thread in this project. Its orchestrator is thread {pm}.\n"
        )),
        // Dreaming (H8)
        Role::Dream => {
            head.push_str(ftll_protocol::hub::dream::DREAM_LINE);
            head.push_str(
                "\nYou consolidate this swarm's memory, as your brief says: read with dream_inputs, write facts and \
                 topics with project_memory, end with dream_finish.\n",
            );
        }
    }
    // Memory (H2)
    head.push_str(&super::memory::preview(conn, &row.project)?);
    // Board: what waits, and what this thread holds.
    head.push_str(&super::board::summary(core, &row.project, thread)?);
    // Artifacts (H5)
    head.push_str(&super::artifact::preview(conn, &row.project)?);
    let mut tail = String::new();
    if let Some(models) = row.settings.worker_models.as_ref().filter(|m| !m.is_empty()) {
        tail.push_str(&format!("Preferred worker models: {}\n", models.join(", ")));
    }
    // Hub finish (H11): what a launch without a model runs on.
    for purpose in [Purpose::Implementation, Purpose::Review] {
        if let Some(model) = row.settings.worker_model(purpose) {
            let word = match purpose {
                Purpose::Implementation => "implementation",
                Purpose::Review => "review",
            };
            tail.push_str(&format!(
                "Workers launched for {word} run on {model} unless you name a model.\n"
            ));
        }
    }
    let siblings: Vec<_> = workers(core, &row.project, 200)?
        .into_iter()
        .filter(|w| &w.thread != thread)
        .collect();
    let mut lines: Vec<String> = siblings
        .iter()
        .take(LISTED)
        .map(|w| {
            format!(
                "- {} \"{}\"{}: {}\n",
                w.thread,
                w.title,
                w.machine.as_ref().map(|m| format!(" on {m}")).unwrap_or_default(),
                status_word(w.status)
            )
        })
        .collect();
    let mut hidden = siblings.len().saturating_sub(lines.len());
    let text = loop {
        let mut text = head.clone();
        if siblings.is_empty() {
            text.push_str("Workers: none yet.\n");
        } else {
            text.push_str(&format!("Workers ({}):\n", siblings.len()));
            for line in &lines {
                text.push_str(line);
            }
            if hidden > 0 {
                text.push_str(&format!("- and {hidden} more: call ftll_thread (list).\n"));
            }
        }
        text.push_str(&tail);
        if text.chars().count() <= CONTEXT_CAP || lines.is_empty() {
            break text;
        }
        lines.pop();
        hidden += 1;
        if lines.is_empty() {
            tail.clear();
        }
    };
    let text = if text.chars().count() > CONTEXT_CAP {
        let mut cut: String = text.chars().take(CONTEXT_CAP - 1).collect();
        cut.push('…');
        cut
    } else {
        text
    };
    Ok(Some(Context { role, text }))
}
