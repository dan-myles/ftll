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
            scan: scan_shown(commander, sources).await?,
        })),
        Command::ImportApply { sources, items } => import_apply(commander, id, sources, items).await,
    }
}

/// Where onboarding is. A commander that never saved any but already has projects was set up
/// before onboarding existed: it reads as finished, so nobody is walked through it again.
async fn progress(commander: &Arc<Commander>) -> Result<Progress, RpcError> {
    commander
        .read(|core| {
            let folder = Some(folder_shown(core.dir(), std::env::var_os("HOME").as_deref()));
            if let Some(progress) = store::load(core.conn())? {
                return Ok(Progress { folder, ..progress });
            }
            Ok(Progress {
                finished: !core.projects()?.is_empty(),
                folder,
                ..Progress::default()
            })
        })
        .await
        .map_err(|error: crate::Error| internal(error))
}

/// Dogfood follow-ups (F3): the FTLL folder holding the commander's own (`dir`), with the home
/// folder written `~`, as onboarding names it: `~/.ftll`, or wherever `FTLL_DATA_DIR` put it.
fn folder_shown(dir: &std::path::Path, home: Option<&std::ffi::OsStr>) -> String {
    let root = dir.parent().unwrap_or(dir);
    match home
        .map(std::path::Path::new)
        .and_then(|home| root.strip_prefix(home).ok())
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => root.display().to_string(),
    }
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

// Dogfood follow-ups (F3): a relaunch doesn't read every setup again when none changed.

/// A file or folder a scan reads, as it looked: its modification time and size, or `None` when
/// it isn't there.
type Stamp = (PathBuf, Option<(std::time::SystemTime, u64)>);

/// The last scan shown for a home folder, its sources and this commander's name, with the
/// stamps of what it read then. Only what the app is shown: no secret's value is kept.
type Shown = std::collections::HashMap<(PathBuf, Vec<setup::Source>, String), (Vec<Stamp>, setup::Scan)>;

static SHOWN: LazyLock<std::sync::Mutex<Shown>> = LazyLock::new(Default::default);

/// At most this many scans are kept (one per home folder and choice of sources, in practice).
const SHOWN_KEPT: usize = 16;

/// What `sources` read under `home`: their config files, and each skill or agent folder with the
/// entries in it, so adding, removing or editing one shows as a change.
fn stamps(home: &std::path::Path, sources: &[setup::Source]) -> Vec<Stamp> {
    let stamp = |path: PathBuf| {
        let seen = std::fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        (path, seen)
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut folders: Vec<PathBuf> = Vec::new();
    for source in sources {
        match source {
            setup::Source::Claude => {
                paths.extend(
                    [
                        ".claude.json",
                        ".claude/settings.json",
                        ".claude/settings.local.json",
                        ".mcp.json",
                        ".claude/CLAUDE.md",
                    ]
                    .map(|p| home.join(p)),
                );
                folders.extend([".claude/skills", ".claude/agents"].map(|p| home.join(p)));
            }
            setup::Source::OpenCode => {
                let dir = home.join(".config/opencode");
                paths.extend(
                    ["opencode.json", "opencode.jsonc", "config.json", "AGENTS.md"].map(|p| dir.join(p)),
                );
                folders.extend(["agent", "agents", "skill", "skills"].map(|p| dir.join(p)));
            }
            setup::Source::Codex => {
                paths.extend([".codex/config.toml", ".codex/AGENTS.md"].map(|p| home.join(p)));
                folders.push(home.join(".codex/skills"));
            }
            setup::Source::Cursor => paths.push(home.join(".cursor/mcp.json")),
        }
    }
    let mut out: Vec<Stamp> = paths.into_iter().map(stamp).collect();
    for folder in folders {
        let mut inside: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .take(1024)
                    .collect()
            })
            .unwrap_or_default();
        inside.sort();
        out.push(stamp(folder));
        for entry in inside {
            out.push(stamp(entry.join("SKILL.md")));
            out.push(stamp(entry));
        }
    }
    out
}

/// `setup.import_scan`: the scan shown last time when nothing it read has changed since, else
/// a new one, which is kept for next time.
async fn scan_shown(
    commander: &Arc<Commander>,
    sources: Vec<setup::Source>,
) -> Result<setup::Scan, RpcError> {
    let home = home()?;
    let mut sources = if sources.is_empty() {
        setup::Source::ALL.to_vec()
    } else {
        sources
    };
    sources.sort_by_key(|s| s.name());
    sources.dedup();
    let key = (home.clone(), sources.clone(), commander.name().to_owned());
    let now = {
        let (home, sources) = (home.clone(), sources.clone());
        tokio::task::spawn_blocking(move || stamps(&home, &sources))
            .await
            .map_err(internal)?
    };
    if let Some((then, shown)) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && *then == now
    {
        return Ok(shown.clone());
    }
    let shown = scan(commander, sources).await?.0;
    let mut kept = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= SHOWN_KEPT && !kept.contains_key(&key) {
        kept.clear();
    }
    kept.insert(key, (now, shown.clone()));
    Ok(shown)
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

#[cfg(test)]
mod tests {
    /// F3: onboarding names the folder the commander really uses, `~` for the home folder.
    #[test]
    fn the_folder_is_named_from_the_commanders_own() {
        let home = std::ffi::OsStr::new("/Users/me");
        let shown = |dir: &str| super::folder_shown(std::path::Path::new(dir), Some(home));
        assert_eq!(shown("/Users/me/.ftll/commander"), "~/.ftll");
        assert_eq!(shown("/Users/me/ftll-dogfood/commander"), "~/ftll-dogfood");
        assert_eq!(shown("/srv/ftll/commander"), "/srv/ftll");
    }

    /// F3: a scan is shown again only when nothing it reads changed: a new skill, an edited
    /// one or a new config file each count; a file of a tool not asked for doesn't.
    #[test]
    fn what_a_scan_reads_is_stamped_so_an_unchanged_setup_is_not_read_again() {
        use ftll_protocol::setup::Source;
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let skill = home.join(".claude/skills/review");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "one").unwrap();
        let claude = [Source::Claude];
        let first = super::stamps(home, &claude);
        assert_eq!(super::stamps(home, &claude), first, "nothing changed");
        std::fs::write(skill.join("SKILL.md"), "one, edited").unwrap();
        let edited = super::stamps(home, &claude);
        assert_ne!(edited, first);
        std::fs::create_dir_all(home.join(".claude/skills/notes")).unwrap();
        let added = super::stamps(home, &claude);
        assert_ne!(added, edited);
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/config.toml"), "[mcp_servers]").unwrap();
        assert_eq!(super::stamps(home, &claude), added, "another tool's file");
        std::fs::write(home.join(".claude.json"), "{}").unwrap();
        assert_ne!(super::stamps(home, &claude), added);
    }
}
