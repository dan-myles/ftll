//! The block a captain's thread and each of its crew threads get on their session before every
//! turn, in the same instruction entry as the project hub's block (`hub.context`).
//!
//! - The captain's: the planner line (so the session runs under the `ftll-captain` profile: no
//!   edits, no shell), its goal, how it works, its own rules (`AGENTS.md`, quoted) and its crew.
//! - A crew thread's: who it works for and the captain's `CREW.md`, quoted up to
//!   [`CREW_QUOTE`] characters, with the skills it can read.
//!
//! Either comes first; the project's hub block, when its hub is on, follows in what room the cap
//! leaves.
//!
//! [`CREW_QUOTE`]: ftll_protocol::captain::CREW_QUOTE

use ftll_protocol::captain::{AGENTS, CREW, CREW_QUOTE, RunsOn};
use ftll_protocol::hub::project::{CONTEXT_CAP, PLANNER_LINE};
use ftll_protocol::hub::{Context, Role};
use ftll_protocol::{MachineId, ThreadId};

use super::{Part, crew, drive, load, part};
use crate::core::Core;
use crate::hub::{mirrored, status_word};

/// Crew threads listed before the rest are summed up.
const LISTED: usize = 15;
/// The most characters of the captain's `AGENTS.md` its block quotes.
const RULES_QUOTE: usize = 1_200;

fn quoted(text: &str, cap: usize, rest: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= cap {
        return format!("{text}\n");
    }
    let cut: String = text.chars().take(cap).collect();
    format!("{cut} …\n({rest})\n")
}

fn cut(text: String, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text;
    }
    let mut cut: String = text.chars().take(cap.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// `thread`'s context: its captain's or crew block ahead of `hub` (the project hub's), or `hub`
/// alone for a thread in no named swarm.
pub fn merge(
    core: &Core,
    machine: &MachineId,
    thread: &ThreadId,
    hub: Option<Context>,
) -> crate::Result<Option<Context>> {
    let conn = core.conn();
    let Some(part) = part(conn, thread)? else {
        return Ok(hub);
    };
    let Some(found) = mirrored(core, thread) else {
        return Ok(hub);
    };
    if found.machine.as_ref() != Some(machine) {
        return Ok(None);
    }
    let (role, block) = match part {
        Part::Captain(id) => {
            let Some(row) = load(conn, &id)? else {
                return Ok(hub);
            };
            // The Chief of Staff (C1): its own block.
            if row.id.as_str() == crate::chief::ID {
                (Role::Captain, crate::chief::block(core, &row)?)
            } else {
                (Role::Captain, captain_block(core, &row, thread)?)
            }
        }
        Part::Crew(id) => {
            let Some(row) = load(conn, &id)? else {
                return Ok(hub);
            };
            (Role::Crew, crew_block(core, &row)?)
        }
    };
    let mut text = cut(block, CONTEXT_CAP);
    if let Some(hub) = hub {
        let room = CONTEXT_CAP.saturating_sub(text.chars().count() + 1);
        if room > 200 {
            text.push('\n');
            text.push_str(&cut(hub.text, room));
        }
    }
    Ok(Some(Context { role, text }))
}

fn project_name(core: &Core, row: &super::Row) -> crate::Result<String> {
    Ok(core.project(&row.project)?.map(|p| p.name).unwrap_or_default())
}

fn captain_block(core: &Core, row: &super::Row, thread: &ThreadId) -> crate::Result<String> {
    let conn = core.conn();
    let mut text = format!(
        "FTLL named swarm \"{}\" in project \"{}\", current as of this turn.\n{PLANNER_LINE}\n",
        row.name,
        project_name(core, row)?
    );
    match row
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        Some(goal) => text.push_str(&format!("Goal: {goal}\n")),
        None => text.push_str("Goal: none set yet; ask the user what this swarm is for.\n"),
    }
    let runs_on = match &row.runs_on {
        RunsOn::Any => "wherever FTLL places them".to_owned(),
        RunsOn::Machines { machines } => format!(
            "on {} unless you name a machine",
            machines
                .iter()
                .map(MachineId::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    text.push_str(&format!(
        "You plan and delegate: launch threads with ftll_thread (launch); each joins this swarm and runs \
         {runs_on}. Each one finishing, failing or waiting on the user wakes you with a batch naming it. Track \
         work as Board tasks labelled {} (project_board). Your Drive (captain_drive): AGENTS.md is your own \
         rules, CREW.md goes to every one of your threads each turn, NOTES.md holds your plan, and skills/, \
         reports/, handoffs/ the rest. To coordinate with another named swarm in this project, call \
         ftll_swarm (peers), then ftll_thread (read or send) with its current thread.\n",
        super::wire::label(&row.id)
    ));
    if let Some((_, rules)) = drive::current(conn, &row.id, AGENTS)?.filter(|(_, t)| !t.trim().is_empty()) {
        text.push_str("Your rules (AGENTS.md):\n");
        text.push_str(&quoted(
            &rules,
            RULES_QUOTE,
            "the rest: captain_drive read AGENTS.md",
        ));
    }
    let crew: Vec<_> = crew(core, &row.id, 200)?
        .into_iter()
        .filter(|w| &w.thread != thread)
        .collect();
    if crew.is_empty() {
        text.push_str("Your threads: none yet.\n");
    } else {
        text.push_str(&format!("Your threads ({}):\n", crew.len()));
        for w in crew.iter().take(LISTED) {
            text.push_str(&format!(
                "- {} \"{}\"{}: {}\n",
                w.thread,
                w.title,
                w.machine.as_ref().map(|m| format!(" on {m}")).unwrap_or_default(),
                status_word(w.status)
            ));
        }
        if crew.len() > LISTED {
            text.push_str(&format!(
                "- and {} more: call ftll_thread (list).\n",
                crew.len() - LISTED
            ));
        }
    }
    Ok(text)
}

fn crew_block(core: &Core, row: &super::Row) -> crate::Result<String> {
    let conn = core.conn();
    let lead = row
        .thread
        .as_ref()
        .map(ThreadId::as_str)
        .unwrap_or("not started yet");
    let mut text = format!(
        "FTLL named swarm \"{}\" in project \"{}\": you are one of its threads; its orchestrator is thread \
         {lead}. Do the task in your brief; your last message is your report.\n",
        row.name,
        project_name(core, row)?
    );
    match drive::current(conn, &row.id, CREW)?.filter(|(_, t)| !t.trim().is_empty()) {
        Some((_, rules)) => {
            text.push_str("The swarm's rules for its threads (CREW.md):\n");
            text.push_str(&quoted(
                &rules,
                CREW_QUOTE,
                "the rest: captain_drive read CREW.md",
            ));
        }
        None => text.push_str("The swarm's rules for its threads (CREW.md): none yet.\n"),
    }
    let skills: Vec<String> = drive::files(conn, &row.id)?
        .into_iter()
        .map(|f| f.path)
        .filter(|path| path.starts_with("skills/"))
        .collect();
    if !skills.is_empty() {
        text.push_str(&format!(
            "Skills you can read with captain_drive: {}\n",
            skills.join(", ")
        ));
    }
    Ok(text)
}
