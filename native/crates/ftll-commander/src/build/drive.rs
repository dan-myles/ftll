//! Taking a placed build through sync and run, one driver per build.
//!
//! - **Sync.** The machine with the thread's code reads its tree (`build.snapshot`); the host
//!   says whether it has the commit and which it has (`build.have`); if it lacks the commit the
//!   code's machine bundles only what the host's commits don't reach (`build.bundle`). Each blob
//!   comes into the commander's store (unless it is there already) and goes on to the host
//!   (which answers at once for a blob it has). Then `build.start`, which a host runs once per
//!   build id.
//! - **Run.** The driver holds a lane of the host's log (`build.watch` from what it has), appends
//!   it to the commander's copy, and asks `build.status` when the lane ends. A dropped link is
//!   picked up from the same byte on the next one. A host away longer than the build's timeout
//!   loses it.
//! - **Cancel.** A cancelled build that is on a host gets `build.stop` whenever its driver talks
//!   to the host, so a stop sent while the host was away still arrives.
//! - **Restart.** The commander opening drives every build not done again from its state: a
//!   sync starts over (its steps are reads, and the start is once per id), a run watches on.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_link::LinkError;
use ftll_protocol::build::{BlobRef, Command, HostStatus, Reply, Start};
use ftll_protocol::fleet::BuildState;
use ftll_protocol::placement::Delivery;
use ftll_protocol::{
    Command as MachineCommand, ErrorCode, MachineId, Reply as MachineReply, RequestId, RpcError,
};

use super::queue::{self, Row};
use crate::server::Commander;
use crate::server::router::forward;

/// How long a sync waits for the machine with the code, or the host, to come back.
const PATIENCE: Duration = Duration::from_secs(120);
/// A host gone longer than its build's timeout plus this loses the build.
const GRACE: Duration = Duration::from_secs(60);
/// How often a running build's log length is written down while it grows.
const RECORD_EVERY: Duration = Duration::from_secs(2);

fn link_error(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        other if other.is_link_lost() => RpcError::new(ErrorCode::Unreachable, other.to_string()),
        other => RpcError::internal(other),
    }
}

/// Sends `command` to `machine`, waiting up to [`PATIENCE`] for it to be online.
async fn call(
    commander: &Arc<Commander>,
    machine: &MachineId,
    id: String,
    command: Command,
) -> Result<Reply, RpcError> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let mut changes = commander.link_changes();
        changes.borrow_and_update();
        let sent = forward(
            commander,
            machine,
            RequestId(id.clone()),
            MachineCommand::Build(command.clone()),
            Delivery::Now,
        )
        .await;
        match sent {
            Ok(MachineReply::Build(reply)) => return Ok(reply),
            Ok(_) => {
                return Err(RpcError::internal(
                    "the machine answered a build step with something else",
                ));
            }
            Err(error) if error.code == ErrorCode::Unreachable && Instant::now() < deadline => {
                let _ = tokio::time::timeout_at(deadline.into(), changes.changed()).await;
            }
            Err(error) => return Err(error),
        }
    }
}

async fn change(
    commander: &Arc<Commander>,
    id: &str,
    edit: impl FnOnce(&mut Row) + Send + 'static,
) -> Option<Row> {
    let id = id.to_owned();
    let changed = commander
        .with(move |inner| queue::update(&mut inner.core, &id, |row, _| edit(row)))
        .await;
    match changed {
        Ok(row) => {
            commander.builds().touch();
            row
        }
        Err(error) => {
            tracing::error!(%error, "could not record a build's progress");
            None
        }
    }
}

async fn fail(commander: &Arc<Commander>, id: &str, why: String) {
    change(commander, id, move |row| {
        row.build.state = BuildState::Failed;
        row.build.error = Some(why);
    })
    .await;
}

/// Drives build `id` until it is done or the commander stops.
pub async fn drive(commander: Arc<Commander>, id: String) {
    let Some(_turn) = commander.builds().take(&id) else {
        return;
    };
    loop {
        let found = {
            let id = id.clone();
            commander.read(move |core| queue::get(core.conn(), &id)).await
        };
        let row = match found {
            Ok(Some(row)) if !row.build.state.is_done() => row,
            Ok(_) => return,
            Err(error) => {
                tracing::error!(%error, %id, "could not read a build");
                return;
            }
        };
        let Some(host) = row.build.host.clone() else {
            return;
        };
        let outcome = match row.build.state {
            BuildState::Syncing => sync(&commander, &row, &host).await,
            BuildState::Running => run(&commander, &row, &host).await,
            _ => return,
        };
        if let Err(error) = outcome {
            if row.build.cancelling {
                change(&commander, &id, |row| row.build.state = BuildState::Cancelled).await;
            } else {
                fail(&commander, &id, error.message).await;
            }
        }
    }
}

/// Copies `blob` from `from` into the commander's store (unless it is there) and on to `to`.
async fn carry(
    commander: &Arc<Commander>,
    blob: &BlobRef,
    from: &MachineId,
    to: &MachineId,
) -> Result<(), RpcError> {
    let store = commander.builds().blobs.clone();
    let here = {
        let (store, blob) = (store.clone(), blob.blob.clone());
        tokio::task::spawn_blocking(move || store.has(&blob))
            .await
            .map_err(RpcError::internal)?
    };
    let link_of = |machine: &MachineId| {
        commander
            .linked(machine)
            .map(|linked| linked.link)
            .ok_or_else(|| RpcError::new(ErrorCode::Unreachable, format!("{machine} is offline")))
    };
    if !here {
        store.fetch_from(&link_of(from)?, &blob.blob, blob.size).await?;
    }
    store.push_to(&link_of(to)?, &blob.blob, blob.size).await
}

/// The steps before a build starts on its host: the caller's snapshot, what the host has
/// already, and the blobs it lacks. Nothing here starts anything, so it can be dropped midway.
async fn prepare(commander: &Arc<Commander>, row: &Row, host: &MachineId) -> Result<Start, RpcError> {
    let build = &row.build;
    let step = |name: &str| format!("{}/{name}", build.id);
    let snapshot = call(
        commander,
        &row.caller,
        step("snapshot"),
        Command::Snapshot {
            thread: build.thread.clone(),
            build: build.id.clone(),
        },
    )
    .await?;
    let Reply::Snapshot {
        commit,
        diff,
        untracked,
    } = snapshot
    else {
        return Err(RpcError::internal("the snapshot came back as something else"));
    };
    let have = call(
        commander,
        host,
        step("have"),
        Command::Have {
            project: build.project.clone(),
            commit: commit.clone(),
        },
    )
    .await?;
    let Reply::Have { has, heads } = have else {
        return Err(RpcError::internal(
            "the host's answer came back as something else",
        ));
    };
    let bundle = if has {
        None
    } else {
        let made = call(
            commander,
            &row.caller,
            step("bundle"),
            Command::Bundle {
                thread: build.thread.clone(),
                build: build.id.clone(),
                commit: commit.clone(),
                not: heads,
            },
        )
        .await?;
        let Reply::Bundle { bundle } = made else {
            return Err(RpcError::internal("the bundle came back as something else"));
        };
        Some(bundle)
    };
    for blob in [&bundle, &diff, &untracked].into_iter().flatten() {
        carry(commander, blob, &row.caller, host).await?;
    }
    let dirty = diff.is_some() || untracked.is_some();
    {
        let commit = commit.clone();
        change(commander, &build.id, move |row| {
            row.build.commit = commit;
            row.build.dirty = dirty;
        })
        .await;
    }
    let start = Start {
        build: build.id.clone(),
        project: build.project.clone(),
        slot: row.slot.unwrap_or_default(),
        commit,
        bundle: bundle.map(|b| b.blob),
        diff: diff.map(|b| b.blob),
        untracked: untracked.map(|b| b.blob),
        spec: row.spec.clone(),
    };
    Ok(start)
}

/// Returns once build `id` is cancelling, or done, or gone.
async fn until_cancelled(commander: &Arc<Commander>, id: &str) {
    let mut builds = commander.builds().changes();
    loop {
        builds.borrow_and_update();
        let found = {
            let id = id.to_owned();
            commander.read(move |core| queue::get(core.conn(), &id)).await
        };
        match found {
            Ok(Some(row)) if !row.build.cancelling && !row.build.state.is_done() => {}
            _ => return,
        }
        let _ = tokio::time::timeout(super::RECHECK, builds.changed()).await;
    }
}

async fn sync(commander: &Arc<Commander>, row: &Row, host: &MachineId) -> Result<(), RpcError> {
    let build = &row.build;
    let step = |name: &str| format!("{}/{name}", build.id);
    let cancelled = || async {
        change(commander, &build.id, |row| {
            row.build.state = BuildState::Cancelled
        })
        .await;
        Ok(())
    };
    if build.cancelling {
        return cancelled().await;
    }
    // A cancel while preparing ends it there: nothing has started on the host yet, and a slow
    // snapshot or copy (a loaded or departing caller) never holds a cancelled build open.
    let start = tokio::select! {
        prepared = prepare(commander, row, host) => prepared?,
        () = until_cancelled(commander, &build.id) => return cancelled().await,
    };
    // A last look before the host starts anything; a cancel after this reaches the running
    // build through its stopper.
    let id = build.id.clone();
    let now = commander.read(move |core| queue::get(core.conn(), &id)).await;
    if matches!(now, Ok(Some(ref row)) if row.build.cancelling) {
        return cancelled().await;
    }
    let started = call(commander, host, step("start"), Command::Start(Box::new(start))).await?;
    if !matches!(started, Reply::Status(_)) {
        return Err(RpcError::internal("the host's start came back as something else"));
    }
    change(commander, &build.id, |row| row.build.state = BuildState::Running).await;
    Ok(())
}

/// Keeps asking `host` to stop build `id` once it is cancelling, until the host says it has
/// stopped it or the build is done here. A cancel's first stop (the tool, an archive, a delete)
/// is sent once, and a slow or relinking host can lose it; the log lane stays open as long as
/// the command runs, so without this a lost stop leaves the build running until it ends.
async fn stop_when_cancelled(commander: Arc<Commander>, id: String, host: MachineId) {
    let mut builds = commander.builds().changes();
    loop {
        builds.borrow_and_update();
        let found = {
            let id = id.clone();
            commander.read(move |core| queue::get(core.conn(), &id)).await
        };
        let Ok(Some(row)) = found else { return };
        if row.build.state.is_done() {
            return;
        }
        if row.build.cancelling {
            // A fresh id each time: a repeated one would get the first answer back unacted.
            let asked = forward(
                &commander,
                &host,
                RequestId(format!("{id}/stop-{}", super::random_suffix())),
                MachineCommand::Build(Command::Stop { build: id.clone() }),
                Delivery::Now,
            )
            .await;
            if let Ok(MachineReply::Build(Reply::Status(status))) = asked
                && (status.cancelled || !status.running)
            {
                return;
            }
        }
        // Not cancelling yet, or the host didn't take the stop: look again at the next change.
        let _ = tokio::time::timeout(super::RECHECK, builds.changed()).await;
    }
}

/// Aborts its task when dropped.
struct Abort(tokio::task::JoinHandle<()>);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn run(commander: &Arc<Commander>, row: &Row, host: &MachineId) -> Result<(), RpcError> {
    let id = row.build.id.clone();
    // While it runs, a cancel reaches the host however its first stop fared.
    let _stopper = Abort(tokio::spawn(stop_when_cancelled(
        commander.clone(),
        id.clone(),
        host.clone(),
    )));
    let logs = commander.builds().logs.clone();
    let lose_after = Duration::from_secs(row.spec.timeout_secs) + GRACE;
    let mut counts = super::progress::Counts::default();
    let mut away_since: Option<Instant> = None;
    loop {
        let current = {
            let id = id.clone();
            commander
                .read(move |core| queue::get(core.conn(), &id))
                .await
                .map_err(RpcError::internal)?
        };
        let Some(current) = current.filter(|row| !row.build.state.is_done()) else {
            return Ok(());
        };
        let Some(linked) = commander.linked(host) else {
            let since = *away_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= lose_after {
                let why = format!("{host} went away for longer than the build's timeout.");
                change(commander, &id, move |row| {
                    row.build.state = BuildState::Lost;
                    row.build.error = Some(why);
                })
                .await;
                return Ok(());
            }
            let mut changes = commander.link_changes();
            changes.borrow_and_update();
            let left = lose_after.saturating_sub(since.elapsed());
            let _ = tokio::time::timeout(left, changes.changed()).await;
            continue;
        };
        away_since = None;
        let link = linked.link;
        if current.build.cancelling {
            let _ = call(
                commander,
                host,
                format!("{id}/stop"),
                Command::Stop { build: id.clone() },
            )
            .await;
        }
        let have = logs.len(&id).await;
        let watch = ftll_protocol::ClientRequest::new(
            RequestId(format!("{id}/watch-{have}-{}", super::random_suffix())),
            ftll_protocol::Request::Command(MachineCommand::Build(Command::Watch {
                build: id.clone(),
                after: have,
            })),
        );
        let ticket = match link.request::<_, MachineReply>(&watch).await {
            Ok(MachineReply::Build(Reply::Watching { ticket })) => ticket,
            Ok(_) => return Err(RpcError::internal("the host's watch came back as something else")),
            Err(error) if error.is_link_lost() => continue,
            Err(LinkError::Remote(error)) if error.code == ErrorCode::NotFound => {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    "The host has no record of this build.",
                ));
            }
            Err(error) => return Err(link_error(error)),
        };
        let mut lane = match link.accept_lane(&ticket).await {
            Ok(lane) => lane,
            Err(error) if error.is_link_lost() => continue,
            Err(error) => return Err(link_error(error)),
        };
        let mut len = have;
        let mut recorded = current.build.log_len;
        // Flush a quiet build too. A link step can run for minutes without another line.
        let mut report = tokio::time::interval(RECORD_EVERY);
        report.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let finished = loop {
            let received = tokio::select! {
                _ = report.tick(), if recorded != len => None,
                received = lane.recv() => Some(received),
            };
            if let Some(Ok(Some(bytes))) = received {
                len = logs.append(&id, &bytes).await.map_err(RpcError::internal)?;
                counts.feed(&bytes);
                commander.builds().logged();
                continue;
            }
            if recorded != len {
                let progress = counts.latest;
                change(commander, &id, move |row| {
                    row.build.log_len = len;
                    if progress.is_some() {
                        row.build.progress = progress;
                    }
                })
                .await;
                recorded = len;
            }
            if let Some(result) = received {
                break result.is_ok();
            }
        };
        if !finished {
            continue;
        }
        let status = call(
            commander,
            host,
            format!("{id}/status"),
            Command::Status { build: id.clone() },
        )
        .await?;
        let Reply::Status(status) = status else {
            return Err(RpcError::internal(
                "the host's status came back as something else",
            ));
        };
        if status.running {
            // The lane ended early; watch again from where it got to.
            continue;
        }
        let len = logs.len(&id).await;
        end(commander, &id, status, len).await;
        return Ok(());
    }
}

/// Records how a build ended on its host.
async fn end(commander: &Arc<Commander>, id: &str, status: HostStatus, len: u64) {
    change(commander, id, move |row| {
        row.build.state = if status.cancelled {
            BuildState::Cancelled
        } else if status.exit_code == Some(0) {
            BuildState::Succeeded
        } else {
            BuildState::Failed
        };
        row.build.exit_code = status.exit_code;
        row.build.error = status.error;
        row.build.artifacts = status.artifacts;
        row.build.log_len = len.max(status.log_len);
    })
    .await;
}
