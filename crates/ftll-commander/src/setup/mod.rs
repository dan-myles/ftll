//! Onboarding's commands (`setup.*`, `ftll_protocol::setup`): its progress, kept here so a
//! restart opens it where the user left; the agent check, run by the machine it checks; and
//! importing the agent setups on this commander's machine into a loadout.

pub mod store;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use ftll_protocol::config::{self, Assignment, Scope};
use ftll_protocol::placement::Delivery;
use ftll_protocol::setup::{self, Command, Progress, Reply};
use ftll_protocol::{ErrorCode, RequestId, RpcError};

use crate::Commander;
use crate::loadout::import;

pub use store::SETUP;

/// One import at a time: two would race for the same loadout's revision.
static IMPORTING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn wrap(reply: Reply) -> ftll_protocol::Reply {
    ftll_protocol::Reply::Setup(reply)
}

/// Answers one `setup.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<ftll_protocol::Reply, RpcError> {
    command.validate().map_err(bad)?;
    match command {
        Command::State => Ok(wrap(Reply::Progress {
            progress: progress(commander).await?,
        })),
        Command::Save { progress } => {
            let kept = progress.clone();
            commander
                .with(move |inner| store::save(inner.core.conn(), &kept, ftll_store::now()))
                .await
                .map_err(internal)?;
            Ok(wrap(Reply::Progress {
                progress: self::progress(commander).await?,
            }))
        }
        Command::Doctor { ref machine } | Command::Fix { ref machine, .. } => {
            let machine = match machine.clone() {
                Some(machine) => machine,
                None => commander.read(|core| core.home_machine()).await?,
            };
            let command = ftll_protocol::Command::Setup(command);
            crate::server::router::forward(commander, &machine, id, command, delivery).await
        }
        Command::ImportScan { sources } => Ok(wrap(Reply::Scan {
            scan: scan(commander, sources).await?.0,
        })),
        Command::ImportApply { sources, items } => import_apply(commander, id, sources, items).await,
    }
}

/// Where onboarding is. A commander that never saved any but already has projects was set up
/// before onboarding existed: it reads as finished, so nobody is walked through it again.
async fn progress(commander: &Arc<Commander>) -> Result<Progress, RpcError> {
    commander
        .read(|core| {
            if let Some(progress) = store::load(core.conn())? {
                return Ok(progress);
            }
            Ok(Progress {
                finished: !core.projects()?.is_empty(),
                ..Progress::default()
            })
        })
        .await
        .map_err(|error: crate::Error| internal(error))
}

/// The commander machine's home folder.
fn home() -> Result<PathBuf, RpcError> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
        RpcError::new(
            ErrorCode::Unsupported,
            "this commander has no HOME to read setups from",
        )
    })
}

fn source(source: setup::Source) -> import::Source {
    match source {
        setup::Source::Claude => import::Source::Claude,
        setup::Source::OpenCode => import::Source::OpenCode,
        setup::Source::Codex => import::Source::Codex,
        setup::Source::Cursor => import::Source::Cursor,
    }
}

fn protocol_source(source: import::Source) -> setup::Source {
    match source {
        import::Source::Claude => setup::Source::Claude,
        import::Source::OpenCode => setup::Source::OpenCode,
        import::Source::Codex => setup::Source::Codex,
        import::Source::Cursor => setup::Source::Cursor,
    }
}

/// Reads `sources` on this machine, off the async workers: what the app is shown, and the scan
/// itself, values included, which never leaves the commander.
async fn scan(
    commander: &Arc<Commander>,
    sources: Vec<setup::Source>,
) -> Result<(setup::Scan, import::Scan), RpcError> {
    let home = home()?;
    let machine = commander.name().to_owned();
    let sources: Vec<import::Source> = if sources.is_empty() {
        import::Source::ALL.to_vec()
    } else {
        sources.into_iter().map(source).collect()
    };
    tokio::task::spawn_blocking(move || {
        let env = |name: &str| std::env::var(name).ok();
        // No project folder: onboarding brings the user's own setups, not a repository's.
        let scanned = import::scan(&home, &home, &sources, &env);
        let shown = setup::Scan {
            machine,
            found: scanned
                .found
                .iter()
                .map(|found| setup::Found {
                    source: protocol_source(found.source),
                    item: found.candidate.reference(),
                    from: import::tilde(&found.from, &home),
                    detail: found.detail.clone(),
                    secrets: found
                        .secrets
                        .iter()
                        .map(|secret| setup::FoundSecret {
                            name: secret.name.clone(),
                            what: secret.what.clone(),
                            has_value: secret.value.is_some(),
                        })
                        .collect(),
                })
                .collect(),
            notes: scanned.notes.clone(),
        };
        (shown, scanned)
    })
    .await
    .map_err(internal)
}

/// Writes in process, each step under an id derived from the import's, so a resent import
/// answers each step with its first outcome instead of doing it twice.
struct Here<'a> {
    commander: &'a Arc<Commander>,
    id: RequestId,
    step: std::sync::atomic::AtomicU32,
}

impl import::Sink for Here<'_> {
    async fn call(&self, command: config::Command) -> Result<config::Reply, String> {
        let step = self.step.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = RequestId::from(format!("{}/{step}", self.id).as_str());
        match crate::loadout::command(self.commander, id, command).await {
            Ok(ftll_protocol::Reply::Config(reply)) => Ok(reply),
            Ok(other) => Err(format!("the commander answered {other:?}")),
            Err(error) => Err(error.message),
        }
    }

    async fn put_blob(&self, bytes: Vec<u8>) -> Result<ftll_protocol::lane::BlobId, String> {
        let commander = self.commander.clone();
        tokio::task::spawn_blocking(move || commander.loadouts().blobs().store(&bytes))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }
}

async fn import_apply(
    commander: &Arc<Commander>,
    id: RequestId,
    sources: Vec<setup::Source>,
    items: Vec<String>,
) -> Result<ftll_protocol::Reply, RpcError> {
    let _one = IMPORTING.lock().await;
    let wanted: BTreeSet<String> = items.into_iter().collect();
    if wanted.is_empty() {
        return Err(bad("name at least one item to import"));
    }
    // Read again: the files may have changed since the user looked, and only what is still
    // there and still chosen is copied.
    let (_, scanned) = scan(commander, sources).await?;
    let found: Vec<&import::Found> = scanned
        .found
        .iter()
        .filter(|found| wanted.contains(&found.candidate.reference()))
        .collect();
    if found.is_empty() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            "none of those items is on this machine any more",
        ));
    }
    let here = Here {
        commander,
        id: id.clone(),
        step: Default::default(),
    };
    let applied = import::apply(&here, &found, setup::LOADOUT, true)
        .await
        .map_err(internal)?;
    import::Sink::call(
        &here,
        config::Command::Assign {
            assignment: Assignment {
                loadout: setup::LOADOUT.into(),
                scope: Scope::Global,
            },
        },
    )
    .await
    .map_err(internal)?;
    Ok(wrap(Reply::Imported {
        imported: setup::Imported {
            loadout: setup::LOADOUT.into(),
            items: applied.items,
            stored: applied.stored,
            unset: applied.unset,
        },
    }))
}
