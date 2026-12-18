//! The MCP catalog: every MCP server defined once on the commander, by name. Loadouts reference
//! entries (`Item::McpRef`, reference `mcp:<name>`) instead of carrying copies, and every bundle
//! carries the catalog's definition in their place, so changing an entry reaches every machine
//! whose loadouts use it.
//!
//! The public functions here are the catalog's API inside the commander, for whatever builds on
//! it (`ftll mcp`, a built-in item): they go through the same `config.mcp_*` commands, so every
//! change is a revision with a receipt and wakes the pushes.

use std::collections::BTreeMap;
use std::sync::Arc;

use ftll_protocol::config::{self, Catalogued, Effective, Expect, Item, McpRef, McpServer, Reply};
use ftll_protocol::{ErrorCode, RequestId, RpcError};

use super::store::{self, McpRow, Row};
use crate::Commander;
use crate::core::Core;

/// The most MCP servers the catalog holds.
pub const MAX_ENTRIES: usize = 1024;

/// A loadout item naming the catalog entry `name`.
pub fn reference(name: impl Into<String>) -> Item {
    Item::McpRef(McpRef { name: name.into() })
}

/// `item` with a catalog reference replaced by the entry's definition (itself otherwise, or when
/// the entry is gone).
pub fn expand(item: &Item, entries: &BTreeMap<String, McpRow>) -> Item {
    match item {
        Item::McpRef(reference) => match entries.get(&reference.name) {
            Some(row) => Item::Mcp(row.server.clone()),
            None => item.clone(),
        },
        item => item.clone(),
    }
}

/// Puts the catalog's definitions in place of references in `effective`; a reference to no entry
/// is dropped, saying so.
pub fn expand_effective(effective: &mut Effective, entries: &BTreeMap<String, McpRow>) {
    let mut dangling = Vec::new();
    effective.items.retain_mut(|resolved| {
        if let Item::McpRef(reference) = &resolved.item {
            match entries.get(&reference.name) {
                Some(row) => resolved.item = Item::Mcp(row.server.clone()),
                None => {
                    dangling.push(format!(
                        "mcp:{} from {} names no catalog entry, so it is left out",
                        reference.name, resolved.loadout
                    ));
                    return false;
                }
            }
        }
        true
    });
    effective.overridden.extend(dangling);
}

/// The loadouts that reference `name`.
pub fn used_by(rows: &BTreeMap<String, Row>, name: &str) -> Vec<String> {
    rows.values()
        .filter(|row| {
            row.loadout
                .items
                .iter()
                .any(|item| matches!(item, Item::McpRef(reference) if reference.name == name))
        })
        .map(|row| row.loadout.name.clone())
        .collect()
}

fn entry(row: &McpRow, rows: &BTreeMap<String, Row>) -> Catalogued {
    Catalogued {
        server: row.server.clone(),
        revision: row.revision,
        updated_at: row.updated_at,
        used_by: used_by(rows, &row.server.name),
    }
}

/// Every catalog entry.
pub fn entries(core: &Core) -> crate::Result<Vec<Catalogued>> {
    let rows = store::loadouts(core.conn())?;
    Ok(store::mcp(core.conn())?
        .values()
        .map(|row| entry(row, &rows))
        .collect())
}

/// One catalog entry.
pub fn entry_named(core: &Core, name: &str) -> crate::Result<Option<Catalogued>> {
    let rows = store::loadouts(core.conn())?;
    Ok(store::mcp(core.conn())?.get(name).map(|row| entry(row, &rows)))
}

pub(crate) fn list_reply(core: &Core) -> Result<Reply, RpcError> {
    Ok(Reply::McpServers {
        servers: entries(core).map_err(RpcError::internal)?,
    })
}

pub(crate) fn get_reply(core: &Core, name: &str) -> Result<Reply, RpcError> {
    match entry_named(core, name).map_err(RpcError::internal)? {
        Some(entry) => Ok(Reply::McpServer {
            entry: Box::new(entry),
        }),
        None => Err(RpcError::new(
            ErrorCode::NotFound,
            format!("the catalog has no mcp:{name}"),
        )),
    }
}

/// Every catalog entry, from the commander.
pub async fn list(commander: &Commander) -> Result<Vec<Catalogued>, RpcError> {
    commander
        .read(|core| entries(core).map_err(RpcError::internal))
        .await
}

/// One catalog entry, from the commander.
pub async fn get(commander: &Commander, name: &str) -> Result<Option<Catalogued>, RpcError> {
    let name = name.to_owned();
    commander
        .read(move |core| entry_named(core, &name).map_err(RpcError::internal))
        .await
}

/// Adds or replaces `server` in the catalog, under `request` (a repeat answers the first outcome).
pub async fn put(
    commander: &Arc<Commander>,
    request: RequestId,
    server: McpServer,
    expect: Expect,
) -> Result<config::Reply, RpcError> {
    unwrap(super::command(commander, request, config::Command::McpPut { server, expect }).await)
}

/// Removes `name` from the catalog; refused while a loadout references it.
pub async fn delete(
    commander: &Arc<Commander>,
    request: RequestId,
    name: &str,
) -> Result<config::Reply, RpcError> {
    unwrap(
        super::command(
            commander,
            request,
            config::Command::McpDelete {
                name: name.to_owned(),
            },
        )
        .await,
    )
}

fn unwrap(reply: Result<ftll_protocol::Reply, RpcError>) -> Result<config::Reply, RpcError> {
    match reply? {
        ftll_protocol::Reply::Config(reply) => Ok(reply),
        other => Err(RpcError::internal(format!("a config command answered {other:?}"))),
    }
}
