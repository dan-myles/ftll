//! Builds on build hosts (unit F2, `docs/FLEET.md` §3): the commander owns the queue.
//!
//! - [`queue`]: the builds table. A build is `queued → syncing → running → succeeded | failed |
//!   cancelled | lost`. Submitting checks a thread's and the fleet's limits and joins a resend
//!   (same request) or a repeat (same key from the same thread) to the first build; placing claims
//!   a free slot on a matching host, preferring the slot that last built the project; each is one
//!   transaction under the core's lock, so racing calls can't overfill a host or act twice.
//!
//! The commander restarting loses nothing: the table is the queue, and builds not done are taken
//! up again from their state.

pub mod queue;

use ftll_store::Subject;

/// The build queue's tables. A step on main never changes.
pub const BUILD: Subject = Subject {
    name: "build",
    steps: &[
        // 1: every build, its order (`seq`), the request and key that made it, where it reads its
        // tree (`caller`) and runs (`host`, `slot`), what it asked for (`spec`) and the build as
        // clients see it (`json`); the project each host's slot last built, for warm placement; and
        // the threads the user let run builds without asking again.
        "
    CREATE TABLE builds (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL UNIQUE,
        request TEXT NOT NULL UNIQUE,
        key TEXT,
        thread TEXT NOT NULL,
        project TEXT NOT NULL,
        caller TEXT NOT NULL,
        spec TEXT NOT NULL,
        state TEXT NOT NULL,
        host TEXT,
        slot INTEGER,
        json TEXT NOT NULL,
        queued_at INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX builds_by_key ON builds (thread, key) WHERE key IS NOT NULL;
    CREATE INDEX builds_by_thread ON builds (thread, seq);
    CREATE INDEX builds_by_state ON builds (state, seq);
    CREATE TABLE build_slots (
        host TEXT NOT NULL,
        slot INTEGER NOT NULL,
        project TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (host, slot)
    );
    CREATE TABLE build_grants (thread TEXT PRIMARY KEY, at INTEGER NOT NULL);
    ",
    ],
    legacy: &[],
};

pub mod drive;
pub mod logs;
mod progress;
pub mod tool;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::MachineId;
use tokio::sync::watch;

use crate::server::Commander;

/// How often placement looks again even when nothing said to: labels and roles change with
/// settings, which don't signal here.
const RECHECK: Duration = Duration::from_secs(5);

/// Builds beside the database: the signal waiters and subscribers follow, which builds have a
/// driver, and where their blobs and logs go.
pub struct Live {
    changed: watch::Sender<u64>,
    /// Bumped as logs grow, apart from `changed`, so log bytes don't wake placement.
    logged: watch::Sender<u64>,
    driving: Mutex<HashSet<String>>,
    /// Builds this commander has sent a stop for, for threads archived or deleted.
    stopped: Mutex<HashSet<String>>,
    pub(crate) blobs: crate::blobs::Blobs,
    pub(crate) logs: Arc<logs::Logs>,
}

/// A build's driver holds this; dropping it lets another take the build.
pub(crate) struct Turn<'a> {
    live: &'a Live,
    id: String,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.live
            .driving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

impl Live {
    pub(crate) fn new(dir: &std::path::Path) -> Self {
        Self {
            changed: watch::channel(0).0,
            logged: watch::channel(0).0,
            driving: Mutex::default(),
            stopped: Mutex::default(),
            blobs: crate::blobs::Blobs::new(dir.join(crate::blobs::FOLDER)),
            logs: Arc::new(logs::Logs::new(dir.join("builds"))),
        }
    }

    /// Something about a build changed.
    pub fn touch(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// A build's log grew.
    pub fn logged(&self) {
        self.logged.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn log_changes(&self) -> watch::Receiver<u64> {
        self.logged.subscribe()
    }

    /// Whether a stop for build `id` is yet to be sent by this commander; marks it sent.
    pub(crate) fn stopping(&self, id: &str) -> bool {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned())
    }

    /// The right to drive build `id`, unless a driver has it.
    pub(crate) fn take(&self, id: &str) -> Option<Turn<'_>> {
        let fresh = self
            .driving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned());
        fresh.then(|| Turn {
            live: self,
            id: id.to_owned(),
        })
    }
}

/// Open builds whose thread is gone or archived: their work is no longer wanted.
fn abandoned(core: &crate::Core) -> crate::Result<Vec<String>> {
    let mut found = Vec::new();
    // One already stopping has been asked; its driver asks again after a relink or restart.
    for row in queue::open(core.conn())?
        .into_iter()
        .filter(|row| !row.build.cancelling)
    {
        let thread = &row.build.thread;
        let kept = match core.thread_store(thread)? {
            Some(store) => store
                .thread(thread)?
                .is_some_and(|t| t.sidebar.shelf != ftll_protocol::sidebar::Shelf::Archived),
            None => false,
        };
        if !kept {
            found.push(row.build.id);
        }
    }
    Ok(found)
}

/// Cancels the builds of threads that were deleted or archived, stopping them on their hosts.
/// Read from state rather than from the events, so a restart between the two still catches them.
async fn cancel_abandoned(commander: &Arc<Commander>) {
    let cancelled = commander
        .with(|inner| -> crate::Result<Vec<queue::Cancelled>> {
            let mut done = Vec::new();
            for id in abandoned(&inner.core)? {
                if let Ok(cancelled) = queue::cancel(&mut inner.core, &id, None)? {
                    done.push(cancelled);
                }
            }
            Ok(done)
        })
        .await;
    match cancelled {
        Ok(cancelled) if !cancelled.is_empty() => {
            commander.builds().touch();
            for cancelled in cancelled {
                if let queue::Cancelled::OnHost(build, host) = cancelled {
                    // Once per build while this commander runs; its driver sends it again after a relink.
                    if commander.builds().stopping(&build.id) {
                        tool::stop_on(commander, &host, &build.id).await;
                    }
                }
            }
        }
        Ok(_) => {}
        Err(error) => tracing::error!(%error, "could not cancel the builds of archived or deleted threads"),
    }
}

pub(crate) fn random_suffix() -> String {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).expect("the OS's random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The build hosts placement may use now: online machines with the build role, their labels
/// and slots.
pub async fn candidates(commander: &Arc<Commander>) -> Vec<queue::Candidate> {
    let (machines, values) = commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    let Ok(values) = values else {
        return Vec::new();
    };
    machines
        .into_iter()
        .filter(|machine| commander.is_online(&machine.id))
        .filter_map(|machine| {
            let host = commander.fleet().host(&machine.id, &values);
            // A draining machine takes no new build.
            (host.roles.build && !host.roles.cordon).then(|| queue::Candidate {
                machine: machine.id.clone(),
                name: machine.name.clone(),
                slots: host.roles.build_slots,
                labels: host.labels,
                dedicated: host.roles.dedicated(),
            })
        })
        .collect()
}

/// Places queued builds whenever something may have changed, and drives each placed build;
/// at start, drives every build a restart left placed.
pub async fn run(commander: Weak<Commander>) {
    let Some(strong) = commander.upgrade() else {
        return;
    };
    let mut builds = strong.builds().changes();
    let mut links = strong.link_changes();
    let mut fleet = strong.fleet().changes();
    // A mirrored batch can delete or archive a thread with builds.
    let mut ingests = strong.ingests();
    match strong.read(|core| queue::open(core.conn())).await {
        Ok(open) => {
            for row in open.into_iter().filter(|row| row.build.host.is_some()) {
                tokio::spawn(drive::drive(strong.clone(), row.build.id));
            }
        }
        Err(error) => tracing::error!(%error, "could not read the builds a restart left"),
    }
    drop(strong);
    loop {
        let Some(commander) = commander.upgrade() else {
            return;
        };
        builds.borrow_and_update();
        links.borrow_and_update();
        fleet.borrow_and_update();
        ingests.borrow_and_update();
        cancel_abandoned(&commander).await;
        let hosts = candidates(&commander).await;
        let placed = commander
            .with(move |inner| queue::place(&mut inner.core, &hosts))
            .await;
        match placed {
            Ok(placed) if !placed.is_empty() => {
                commander.builds().touch();
                for build in placed {
                    tokio::spawn(drive::drive(commander.clone(), build.id));
                }
            }
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "could not place builds"),
        }
        drop(commander);
        tokio::select! {
            _ = builds.changed() => {}
            _ = links.changed() => {}
            _ = fleet.changed() => {}
            _ = ingests.changed() => {}
            _ = tokio::time::sleep(RECHECK) => {}
        }
    }
}

/// For tests: marks build `id` cancelling here without sending its host a stop, as a cancel
/// whose one stop was lost to an overloaded or relinking host. Its driver must still stop it.
#[doc(hidden)]
pub async fn cancel_without_stop(commander: &Arc<Commander>, id: &str) -> crate::Result<()> {
    let id = id.to_owned();
    commander
        .with(move |inner| queue::cancel(&mut inner.core, &id, None).map(|_| ()))
        .await?;
    commander.builds().touch();
    Ok(())
}

/// The done builds the fleet shows beside the open ones.
pub const RECENT: usize = 50;

/// Builds running or being sent, per host.
pub fn busy(core: &crate::Core) -> crate::Result<Vec<(MachineId, u32)>> {
    queue::busy(core.conn())
}

/// A client's `build.*` command: cancel and logs. The rest are the commander's own steps.
pub async fn command(
    commander: &Arc<Commander>,
    command: ftll_protocol::build::Command,
) -> Result<ftll_protocol::Reply, ftll_protocol::RpcError> {
    use ftll_protocol::build::{Command, LOG_PAGE, Reply};
    use ftll_protocol::{ErrorCode, RpcError};
    let internal = |error: crate::Error| RpcError::new(ErrorCode::Internal, error.to_string());
    match command {
        Command::Cancel { build } => {
            let id = build.clone();
            let outcome = commander
                .with(move |inner| queue::cancel(&mut inner.core, &id, None))
                .await
                .map_err(internal)??;
            commander.builds().touch();
            let build = match outcome {
                queue::Cancelled::Final(build) => build,
                queue::Cancelled::OnHost(build, host) => {
                    tool::stop_on(commander, &host, &build.id).await;
                    build
                }
            };
            Ok(ftll_protocol::Reply::Build(Reply::One {
                build: Box::new(build),
            }))
        }
        Command::Logs { build, after } => {
            let id = build.clone();
            let known = commander
                .read(move |core| queue::get(core.conn(), &id))
                .await
                .map_err(internal)?;
            if known.is_none() {
                return Err(RpcError::new(ErrorCode::NotFound, format!("No build {build}.")));
            }
            let page = commander
                .builds()
                .logs
                .read(&build, after, LOG_PAGE)
                .await
                .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
            Ok(ftll_protocol::Reply::Build(Reply::Log {
                next: page.from + page.bytes.len() as u64,
                text: String::from_utf8_lossy(&page.bytes).into_owned(),
                from: page.from,
                len: page.len,
                build,
            }))
        }
        _ => Err(RpcError::new(
            ErrorCode::BadRequest,
            "only a construct sends a build's steps, to its own machines",
        )),
    }
}

/// Every open build and the `recent` newest done ones, newest first.
pub fn shown(core: &crate::Core, recent: usize) -> crate::Result<Vec<ftll_protocol::fleet::Build>> {
    queue::shown(core.conn(), recent)
}

/// Which machine runs `id` now, if it is placed.
pub async fn host_of(commander: &Arc<Commander>, id: &str) -> Option<MachineId> {
    let id = id.to_owned();
    commander
        .read(move |core| queue::get(core.conn(), &id))
        .await
        .ok()
        .flatten()
        .and_then(|row| row.build.host)
}
