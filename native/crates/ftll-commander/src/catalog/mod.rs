//! The MCP catalog's Executor side on the commander. See `docs/COMMANDER.md` §2.7 and
//! `ftll_protocol::catalog`. The entries themselves are loadouts' (`config.mcp_*`,
//! [`crate::loadout::mcp`]); this module starts them here and puts them in Executor.
//!
//! - [`store`]: where each entry is registered in Executor, and receipts.
//! - [`secrets`]: references resolved on the commander, for the servers it starts or reaches.
//! - [`client`]: a small MCP client (HTTP and stdio), for tests, the gateway and Executor.
//! - [`gateway`]: entries registered in Executor, served on a loopback port for it to reach.
//!
//! Registrations run one at a time; each answers a repeat of its request id from a receipt.

pub mod client;
pub mod gateway;
pub mod secrets;
pub mod store;

use std::sync::Arc;
use std::time::Duration;

use ftll_protocol::catalog::{self, Command, Exposed, Reply};
use ftll_protocol::config::McpServer;
use ftll_protocol::{ErrorCode, Event, RequestId, RpcError};
use serde_json::json;

use crate::Commander;
pub use store::CATALOG;

/// How long a test waits for a server's tools.
const TEST: Duration = Duration::from_secs(60);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// The catalog's live state beside the core.
#[derive(Default)]
pub struct Catalog {
    gateway: gateway::Gateway,
    /// One registration with Executor at a time.
    registering: tokio::sync::Mutex<()>,
}

impl Catalog {
    pub fn gateway(&self) -> &gateway::Gateway {
        &self.gateway
    }
}

/// Starts the gateway, for entries already registered in Executor.
pub async fn start(commander: &Arc<Commander>) {
    if let Err(error) = gateway::start(commander).await {
        tracing::warn!(%error, "the catalog gateway didn't start; entries in Executor can't be reached");
    }
}

/// Catalog entry `name`'s definition.
pub fn entry(conn: &rusqlite::Connection, name: &str) -> crate::Result<Option<McpServer>> {
    Ok(crate::loadout::store::mcp(conn)?
        .remove(name)
        .map(|row| row.server))
}

async fn server(commander: &Arc<Commander>, name: &str) -> Result<McpServer, RpcError> {
    let wanted = name.to_owned();
    commander
        .read(move |core| entry(core.conn(), &wanted))
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("the catalog has no mcp:{name}; add it with `ftll mcp add {name}`"),
            )
        })
}

/// Answers one `catalog.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    let reply = match command {
        Command::Exposed => commander
            .read(|core| store::exposed(core.conn()))
            .await
            .map(|rows| Reply::Exposures {
                exposed: rows
                    .into_iter()
                    .filter(|(_, row)| row.registered())
                    .map(|(name, row)| (name, row.exposed))
                    .collect(),
            })
            .map_err(internal)?,
        Command::Test { name } => test(commander, &name).await?,
        Command::ToExecutor { name } => to_executor(commander, id, &name).await?,
    };
    Ok(ftll_protocol::Reply::Catalog(reply))
}

/// Starts or reaches entry `name`'s server here and lists its tools.
async fn test(commander: &Arc<Commander>, name: &str) -> Result<Reply, RpcError> {
    let server = server(commander, name).await?;
    let resolved = secrets::resolve(commander, &server).await?;
    let failed = |error: String| RpcError::new(ErrorCode::Backend, format!("{name}: {error}"));
    let listed = match resolved {
        secrets::Resolved::Local {
            command,
            env,
            cwd,
            secrets,
        } => {
            let log = commander
                .executor()
                .dir()
                .with_file_name("catalog")
                .join(format!("{name}.test.log"));
            let stdio = tokio::time::timeout(
                TEST,
                client::Stdio::start(&command, &env, cwd.as_deref(), &log, secrets),
            )
            .await
            .map_err(|_| failed("its server didn't start in time".into()))?
            .map_err(failed)?;
            stdio
                .request("tools/list", json!({}), TEST)
                .await
                .map_err(failed)?
        }
        secrets::Resolved::Remote {
            url,
            headers,
            secrets,
        } => {
            let (mut http, _) = client::Http::connect(commander.executor().http(), &url, headers, secrets)
                .await
                .map_err(failed)?;
            http.request("tools/list", json!({}), TEST)
                .await
                .map_err(failed)?
        }
    };
    Ok(Reply::Tested {
        tools: client::tools(&listed),
    })
}

/// A token for an entry's gateway URL.
fn token() -> Result<String, RpcError> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(internal)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Registers entry `name` as an Executor app reaching it through the gateway.
async fn to_executor(commander: &Arc<Commander>, id: RequestId, name: &str) -> Result<Reply, RpcError> {
    let _registering = commander.catalog().registering.lock().await;
    let (receipt_id, wanted) = (id.clone(), name.to_owned());
    let (receipt, existing) = commander
        .read(move |core| {
            let receipt = store::receipt(core.conn(), &receipt_id)?;
            let existing = store::exposed(core.conn())?.remove(&wanted);
            Ok::<_, crate::Error>((receipt, existing))
        })
        .await
        .map_err(internal)?;
    if let Some(reply) = receipt {
        return Ok(reply);
    }
    let server = server(commander, name).await?;
    // The gateway resolves the entry on each request: a reference that can't be resolved here
    // fails now, not in Executor.
    secrets::resolve(commander, &server).await?;
    let token = match &existing {
        Some(existing) => existing.token.clone(),
        None => {
            // Kept before Executor is asked: it reaches the gateway while it registers the app,
            // and a registration cut short reuses the token next time.
            let token = token()?;
            let (row, wanted) = (token.clone(), name.to_owned());
            commander
                .with(move |inner| {
                    let pending = Exposed {
                        app: String::new(),
                        slug: String::new(),
                        at: ftll_store::now(),
                    };
                    let tx = inner.core.conn().unchecked_transaction()?;
                    store::expose(&tx, &wanted, &pending, &row)?;
                    tx.commit()?;
                    Ok::<_, crate::Error>(())
                })
                .await
                .map_err(internal)?;
            token
        }
    };
    let app = existing
        .as_ref()
        .filter(|existing| existing.registered())
        .map(|existing| existing.exposed.app.clone());
    let gateway = commander
        .catalog()
        .gateway()
        .url(name, &token)
        .ok_or_else(|| internal("the catalog gateway isn't running"))?;
    let registered = crate::executor::apps::register(commander.executor(), name, &gateway, app.as_deref())
        .await
        .map_err(|error| RpcError::new(ErrorCode::Backend, error))?;
    let exposed = Exposed {
        app: registered.app,
        slug: registered.slug,
        at: ftll_store::now(),
    };
    let reply = Reply::Exposed {
        exposed: exposed.clone(),
        tools: registered.tools,
    };
    let (receipt, entry) = (reply.clone(), name.to_owned());
    commander
        .with(move |inner| {
            let event = Event::Catalog(catalog::Event::Exposed {
                name: entry.clone(),
                exposed: exposed.clone(),
            });
            inner.core.write(vec![event], |tx| {
                store::expose(tx, &entry, &exposed, &token)?;
                store::save_receipt(tx, &id, &receipt, exposed.at)
            })
        })
        .await
        .map_err(internal)?;
    Ok(reply)
}
