//! A launch can only use repositories already attached through the app. A batch keeps
//! its attachments through retries and review. Cancel it before detaching a busy repo.

use ftll_protocol::{ErrorCode, Millis, ProjectId, RequestId, RpcError};
use rusqlite::{OptionalExtension, params};

use super::{Core, Row, wire};

pub(super) fn check_detach(core: &Core, row: &Row, keep: &[ProjectId]) -> Result<(), RpcError> {
    for project in row.repositories.iter().filter(|p| !keep.contains(p)) {
        let busy: bool = core
            .conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM swarm_batches b JOIN swarm_items i ON b.id = i.batch
             WHERE b.captain = ?1 AND b.state = 'running' AND i.project = ?2)",
                params![row.id.as_str(), project.as_str()],
                |r| r.get(0),
            )
            .map_err(RpcError::internal)?;
        if busy {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("Finish or cancel the batch using {project} first."),
            ));
        }
    }
    Ok(())
}

pub(super) fn checked(
    core: &Core,
    home: &ProjectId,
    mut projects: Vec<ProjectId>,
) -> Result<Vec<ProjectId>, RpcError> {
    if projects.len() >= ftll_protocol::swarm::MAX_ITEMS {
        return Err(RpcError::bad_request("too many repositories for one swarm"));
    }
    projects.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    projects.dedup();
    for project in &projects {
        if project == home {
            return Err(RpcError::bad_request("the home repository is already attached"));
        }
        let repo = core
            .project(project)
            .map_err(RpcError::internal)?
            .ok_or_else(|| RpcError::bad_request("unknown repository"))?;
        if repo.sidebar.scratch || repo.sidebar.archived || repo.git == Some(false) {
            return Err(RpcError::bad_request(
                "choose a repository that is available for new threads",
            ));
        }
    }
    Ok(projects)
}

fn remember(tx: &rusqlite::Connection, receipt: &str, now: Millis) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO captain_receipts (request, outcome, at) VALUES (?1, 'accepted', ?2)",
        params![receipt, now],
    )?;
    tx.execute(
        "DELETE FROM captain_receipts WHERE at < ?1",
        [now - 7 * 86_400_000],
    )?;
    Ok(())
}

/// Called under the core lock. The revision rejects an edit based on an out-of-date list.
pub(super) fn replace(
    core: &mut Core,
    request: &RequestId,
    row: &Row,
    projects: Vec<ProjectId>,
    expected: u64,
    now: Millis,
) -> Result<(), RpcError> {
    let receipt = format!("repositories/{request}");
    if core
        .conn()
        .query_row(
            "SELECT 1 FROM captain_receipts WHERE request = ?1",
            [&receipt],
            |_| Ok(()),
        )
        .optional()
        .map_err(RpcError::internal)?
        .is_some()
    {
        return Ok(());
    }
    let projects = checked(core, &row.project, projects)?;
    if projects == row.repositories {
        return core
            .write(Vec::new(), |tx| remember(tx, &receipt, now))
            .map(|_| ())
            .map_err(RpcError::internal);
    }
    if row.repository_revision != expected || row.archived {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The swarm changed. Reopen its repositories and try again.",
        ));
    }
    check_detach(core, row, &projects)?;
    let revision = row.repository_revision + 1;
    let json = serde_json::to_string(&projects).map_err(RpcError::internal)?;
    let event = ftll_protocol::Event::Captain(wire::Event::RepositoriesChanged {
        captain: row.id.clone(),
        projects,
        revision,
    });
    core.write(vec![event], |tx| {
        tx.execute(
            "UPDATE captains SET repositories = ?2, repository_revision = ?3, updated = ?4 WHERE id = ?1",
            params![row.id.as_str(), json, revision, now],
        )?;
        remember(tx, &receipt, now)
    })
    .map_err(RpcError::internal)?;
    core.hub_signal().bump();
    Ok(())
}
