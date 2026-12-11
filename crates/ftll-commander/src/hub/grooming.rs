//! Board grooming (H11): `groom_board` reads a project's Board and suggests what to tidy. It
//! changes nothing; the orchestrator applies what it agrees with through `project_board`.
//!
//! - **Stale:** a task to do or in progress that nothing touched for [`STALE_DAYS`].
//! - **Duplicate labels:** two labels that are one label spelled twice: equal once case, `_` and
//!   `-` are set aside, or one edit apart (a typo) when both are at least [`FUZZY_MIN`] long.
//!   The less used one merges into the other.
//! - **Reprioritize:** an urgent or high task (priority 0 or 1) to do that nobody claimed for
//!   [`URGENT_DAYS`]: it isn't as urgent as it says.
//!
//! The read is bounded: the open tasks and the distinct labels of one project, at most
//! [`MAX_SUGGESTIONS`] suggestions back.

use std::collections::{BTreeMap, HashMap};

use ftll_protocol::{Millis, ProjectId};
use rusqlite::params;
use serde::Serialize;

const DAY: Millis = 24 * 60 * 60 * 1000;
pub const STALE_DAYS: i64 = 14;
pub const URGENT_DAYS: i64 = 7;
pub const FUZZY_MIN: usize = 5;
pub const MAX_SUGGESTIONS: usize = 50;
/// The most distinct labels compared pairwise for typos.
const MAX_FUZZY_LABELS: usize = 200;
/// The most open tasks read.
const MAX_TASKS: i64 = 5_000;

/// One suggestion, as the agent reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Suggestion {
    Stale {
        task: u64,
        title: String,
        days: i64,
    },
    MergeLabel {
        from: String,
        into: String,
        tasks: u32,
        /// `exact` (spelled differently) or `typo` (one edit apart).
        how: &'static str,
    },
    Reprioritize {
        task: u64,
        title: String,
        priority: u8,
        suggested: u8,
        days: i64,
    },
}

/// The key two spellings of one label share: lower case, `_` read as `-`.
fn spelling(label: &str) -> String {
    label.trim().to_lowercase().replace('_', "-")
}

/// Whether `a` and `b` are one insertion, deletion, substitution or swap of neighbours apart.
fn one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a == b || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let mut i = 0;
    while i < a.len().min(b.len()) && a[i] == b[i] {
        i += 1;
    }
    if a.len() == b.len() {
        return a[i + 1..] == b[i + 1..]
            || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..]);
    }
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    short[i..] == long[i + 1..]
}

/// Whether two labels differ only in their digits (`v1` and `v2` are two labels, not a typo).
fn digits_only(a: &str, b: &str) -> bool {
    let strip = |s: &str| s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
    strip(a) == strip(b)
}

/// What to tidy on `project`'s Board at `now`.
pub fn groom(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    now: Millis,
) -> crate::Result<Vec<Suggestion>> {
    let mut out = Vec::new();
    let mut statement = conn.prepare(
        "SELECT seq, title, status, priority, updated, lease_thread FROM board_tasks
          WHERE project = ?1 AND status IN ('todo', 'in_progress') ORDER BY updated LIMIT ?2",
    )?;
    let open = statement.query_map(params![project.as_str(), MAX_TASKS], |r| {
        Ok((
            u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            u8::try_from(r.get::<_, i64>(3)?).unwrap_or(2),
            r.get::<_, Millis>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    })?;
    let mut reprioritize = Vec::new();
    for task in open {
        let (seq, title, status, priority, updated, holder) = task?;
        let days = (now - updated).max(0) / DAY;
        if days >= STALE_DAYS {
            out.push(Suggestion::Stale {
                task: seq,
                title: title.clone(),
                days,
            });
        } else if status == "todo" && priority <= 1 && holder.is_none() && days >= URGENT_DAYS {
            reprioritize.push(Suggestion::Reprioritize {
                task: seq,
                title,
                priority,
                suggested: 2,
                days,
            });
        }
    }
    out.extend(reprioritize);
    // Labels by use, most used first; the less used of a pair merges into the more used.
    let mut statement = conn.prepare(
        "SELECT label, count(*) FROM board_labels WHERE project = ?1 GROUP BY label ORDER BY count(*) DESC, label",
    )?;
    let labels: Vec<(String, u32)> = statement
        .query_map([project.as_str()], |r| {
            Ok((r.get(0)?, u32::try_from(r.get::<_, i64>(1)?).unwrap_or_default()))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_spelling: HashMap<String, &str> = HashMap::new();
    let mut merged: BTreeMap<String, ()> = BTreeMap::new();
    for (label, tasks) in &labels {
        match by_spelling.get(&spelling(label)) {
            Some(into) => {
                merged.insert(label.clone(), ());
                out.push(Suggestion::MergeLabel {
                    from: label.clone(),
                    into: (*into).to_owned(),
                    tasks: *tasks,
                    how: "exact",
                });
            }
            None => {
                by_spelling.insert(spelling(label), label);
            }
        }
    }
    let fuzzy: Vec<&(String, u32)> = labels
        .iter()
        .filter(|(label, _)| !merged.contains_key(label) && label.chars().count() >= FUZZY_MIN)
        .take(MAX_FUZZY_LABELS)
        .collect();
    for (i, (label, tasks)) in fuzzy.iter().enumerate() {
        // Pairs with a more used label only: each typo is named once, toward its likely spelling.
        if let Some((into, _)) = fuzzy[..i].iter().find(|(other, _)| {
            let (a, b) = (spelling(label), spelling(other));
            !digits_only(&a, &b) && one_edit(&a, &b)
        }) {
            out.push(Suggestion::MergeLabel {
                from: label.clone(),
                into: into.clone(),
                tasks: *tasks,
                how: "typo",
            });
        }
    }
    out.truncate(MAX_SUGGESTIONS);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos_are_one_edit_and_versions_are_not() {
        assert!(one_edit("frontend", "frontnd"));
        assert!(one_edit("backend", "bakcend"));
        assert!(one_edit("review", "reviews"));
        assert!(!one_edit("review", "rereview"));
        assert!(digits_only("phase-1", "phase-2"));
        assert_eq!(spelling(" Needs_Review"), "needs-review");
    }
}
