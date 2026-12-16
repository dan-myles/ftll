//! Rank existing leads. A word counts once per source, so a long Board
//! cannot outweigh an explicit project name by repeating a term.

use std::collections::{BTreeMap, BTreeSet};

use ftll_protocol::ProjectId;
use ftll_protocol::captain::CaptainId;
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::{captain, hub};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Lead {
    pub project: ProjectId,
    pub captain: Option<CaptainId>,
    pub name: String,
}

impl Lead {
    pub fn active(&self, core: &Core) -> crate::Result<bool> {
        Ok(match &self.captain {
            Some(id) => captain::load(core.conn(), id)?.is_some_and(|row| {
                !row.archived && row.project == self.project && row.settings.accepts_messages()
            }),
            None => hub::load(core.conn(), &self.project)?
                .is_some_and(|row| row.enabled && row.settings.accepts_messages()),
        })
    }
}

pub(super) enum Route {
    Direct(Lead),
    Ask(Vec<Lead>),
}

fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .filter(|w| {
            !matches!(
                w.as_str(),
                "the"
                    | "for"
                    | "and"
                    | "with"
                    | "idea"
                    | "add"
                    | "our"
                    | "can"
                    | "new"
                    | "should"
                    | "want"
                    | "would"
                    | "need"
                    | "make"
                    | "this"
                    | "that"
                    | "from"
                    | "into"
                    | "about"
                    | "please"
                    | "could"
                    | "have"
                    | "let"
                    | "support"
            )
        })
        .collect()
}

pub(super) fn route(
    core: &Core,
    text: &str,
    hint: Option<&str>,
    caller: Option<&ProjectId>,
) -> crate::Result<Route> {
    let terms = words(text);
    let score = |body: &str| words(body).intersection(&terms).count().min(5);
    let conn = core.conn();
    let mut shell = core.shell_snapshot()?;
    shell
        .threads
        .sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    let mut recent: BTreeMap<ProjectId, Vec<String>> = BTreeMap::new();
    for thread in shell.threads {
        let titles = recent.entry(thread.project).or_default();
        if titles.len() < 12 {
            titles.push(thread.title.chars().take(160).collect());
        }
    }
    let projects: BTreeMap<_, _> = shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.scratch)
        .map(|p| (&p.id, p))
        .collect();
    let mut ranked = Vec::new();
    let mut tasks = conn.prepare_cached(
        "SELECT substr(title || ' ' || body, 1, 400) FROM board_tasks WHERE project = ?1 ORDER BY updated DESC, seq DESC LIMIT 12"
    )?;
    for row in hub::rows(conn)?
        .into_iter()
        .filter(|r| r.enabled && r.settings.accepts_messages())
    {
        let Some(project) = projects.get(&row.project) else {
            continue;
        };
        let board = tasks
            .query_map([row.project.as_str()], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .join(" ");
        let titles = recent.get(&row.project).map(|v| v.join(" ")).unwrap_or_default();
        let notes = hub::memory::preview(conn, &row.project)?;
        let name: String = project.name.chars().take(80).collect();
        let points = 8 * score(&name)
            + 4 * score(row.settings.goal.as_deref().unwrap_or_default())
            + 3 * score(&titles)
            + 3 * score(&board)
            + 3 * score(&notes)
            + usize::from(caller == Some(&row.project))
            + 2 * usize::from(hint.is_some_and(|h| h.eq_ignore_ascii_case(&name)));
        ranked.push((
            points,
            Lead {
                project: row.project,
                captain: None,
                name,
            },
        ));
    }
    for row in captain::rows(conn)?
        .into_iter()
        .filter(|r| !r.archived && r.id.as_str() != super::super::ID && r.settings.accepts_messages())
    {
        let notes = captain::drive::current(conn, &row.id, ftll_protocol::captain::NOTES)?
            .map(|(_, text)| text.chars().take(1800).collect::<String>())
            .unwrap_or_default();
        let points = 8 * score(&row.name)
            + 4 * score(row.settings.goal.as_deref().unwrap_or_default())
            + 3 * score(&notes);
        ranked.push((
            points,
            Lead {
                project: row.project,
                captain: Some(row.id),
                name: row.name.chars().take(80).collect(),
            },
        ));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let best = ranked.first().map_or(0, |r| r.0);
    let next = ranked.get(1).map_or(0, |r| r.0);
    if best >= 4 && best >= next + 3 {
        return Ok(Route::Direct(ranked.remove(0).1));
    }
    Ok(Route::Ask(
        ranked
            .into_iter()
            .filter(|(points, _)| *points >= 3)
            .take(3)
            .map(|(_, lead)| lead)
            .collect(),
    ))
}
