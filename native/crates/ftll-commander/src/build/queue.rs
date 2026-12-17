//! The build queue in the commander's database: submitting, placing on a host's slot, moving
//! through states, cancelling. Every change is one transaction under the core's lock, so two
//! submits, two placements or a cancel racing a placement can't overfill a host or act twice.

use ftll_protocol::build::{self, Spec};
use ftll_protocol::fleet::{Build, BuildState, Label};
use ftll_protocol::{ErrorCode, MachineId, Millis, ProjectId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};

use crate::core::Core;

/// A build host as placement sees it: online with the build role, its labels and slot count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub machine: MachineId,
    /// Its name, which a build may name it by.
    pub name: String,
    pub slots: u32,
    pub labels: Vec<Label>,
    /// A build machine that runs no threads: builds go here first.
    pub dedicated: bool,
}

/// A build to queue.
#[derive(Debug, Clone)]
pub struct Submit {
    /// The tool call's (or client's) request id: a resend gets the first build.
    pub request: String,
    /// The caller's idempotency key: the same key from the same thread gets the first build.
    pub key: Option<String>,
    pub thread: ThreadId,
    pub project: ProjectId,
    /// The machine the caller's checkout is on, where the tree is read.
    pub caller: MachineId,
    pub spec: Spec,
}

/// A build placed on `host`'s `slot` that a driver now takes through sync and run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub id: String,
    pub host: MachineId,
    pub slot: u32,
}

/// A build as its driver needs it: what clients see, plus what it asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub build: Build,
    pub spec: Spec,
    pub caller: MachineId,
    pub slot: Option<u32>,
}

/// How placement ranks a host for a build: not the caller's own machine (a thread satellite
/// keeps its compute for its agents), then a dedicated build machine, then a slot that built the
/// project last, then fewest busy.
type Rank = (bool, bool, bool, std::cmp::Reverse<usize>);

const DONE: &str = "('succeeded','failed','cancelled','lost')";

fn state_name(state: BuildState) -> &'static str {
    match state {
        BuildState::Queued => "queued",
        BuildState::Syncing => "syncing",
        BuildState::Running => "running",
        BuildState::Succeeded => "succeeded",
        BuildState::Failed => "failed",
        BuildState::Cancelled => "cancelled",
        BuildState::Lost => "lost",
    }
}

fn refused(code: ErrorCode, message: impl Into<String>) -> RpcError {
    RpcError::new(code, message)
}

fn random_id() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the OS's random numbers");
    format!(
        "b_{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String, Option<u32>)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

fn decode(found: (String, String, String, Option<u32>)) -> crate::Result<Row> {
    let (json, spec, caller, slot) = found;
    Ok(Row {
        build: serde_json::from_str(&json)?,
        spec: serde_json::from_str(&spec)?,
        caller: MachineId(caller),
        slot,
    })
}

const COLUMNS: &str = "json, spec, caller, slot";

/// The build `id`.
pub fn get(conn: &rusqlite::Connection, id: &str) -> crate::Result<Option<Row>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM builds WHERE id = ?1"),
        [id],
        read_row,
    )
    .optional()?
    .map(decode)
    .transpose()
}

fn many(conn: &rusqlite::Connection, sql: &str, params: impl rusqlite::Params) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params, read_row)?;
    rows.map(|row| decode(row?)).collect()
}

/// Every build not done yet, oldest first: what drivers resume after a restart.
pub fn open(conn: &rusqlite::Connection) -> crate::Result<Vec<Row>> {
    many(
        conn,
        &format!("SELECT {COLUMNS} FROM builds WHERE state NOT IN {DONE} ORDER BY seq"),
        [],
    )
}

/// `thread`'s builds, newest first, at most `limit`.
pub fn of_thread(conn: &rusqlite::Connection, thread: &ThreadId, limit: usize) -> crate::Result<Vec<Row>> {
    many(
        conn,
        &format!("SELECT {COLUMNS} FROM builds WHERE thread = ?1 ORDER BY seq DESC LIMIT ?2"),
        params![thread.as_str(), limit as i64],
    )
}

/// Every open build and the `recent` newest done ones, newest first: the Builds tab.
pub fn shown(conn: &rusqlite::Connection, recent: usize) -> crate::Result<Vec<Build>> {
    let rows = many(
        conn,
        &format!(
            "SELECT {COLUMNS}, queued_at, seq FROM builds WHERE state NOT IN {DONE}
             UNION ALL
             SELECT * FROM (SELECT {COLUMNS}, queued_at, seq FROM builds WHERE state IN {DONE}
                            ORDER BY seq DESC LIMIT ?1)
             ORDER BY queued_at DESC, seq DESC"
        ),
        [recent as i64],
    )?;
    Ok(rows.into_iter().map(|row| row.build).collect())
}

/// Builds running or being sent per host.
pub fn busy(conn: &rusqlite::Connection) -> crate::Result<Vec<(MachineId, u32)>> {
    let mut statement =
        conn.prepare("SELECT host, COUNT(*) FROM builds WHERE state IN ('syncing','running') GROUP BY host")?;
    let rows = statement.query_map([], |row| Ok((MachineId(row.get(0)?), row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn save(tx: &rusqlite::Transaction<'_>, row: &Row) -> crate::Result<()> {
    let build = &row.build;
    tx.execute(
        "UPDATE builds SET json = ?2, state = ?3, host = ?4, slot = ?5 WHERE id = ?1",
        params![
            build.id,
            serde_json::to_string(build)?,
            state_name(build.state),
            build.host.as_ref().map(MachineId::as_str),
            row.slot,
        ],
    )?;
    Ok(())
}

/// Queues `submit`, or answers with the build an earlier call with its request or key made.
pub fn submit(core: &mut Core, submit: Submit) -> crate::Result<Result<Build, RpcError>> {
    let conn = core.conn();
    let earlier: Option<String> = conn
        .query_row(
            "SELECT id FROM builds WHERE request = ?1
             OR (key IS NOT NULL AND key = ?2 AND thread = ?3)",
            params![submit.request, submit.key, submit.thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = earlier {
        return Ok(Ok(get(conn, &id)?.expect("just found").build));
    }
    if let Err(why) = submit.spec.check() {
        return Ok(Err(refused(ErrorCode::BadRequest, why)));
    }
    if submit
        .key
        .as_ref()
        .is_some_and(|key| key.is_empty() || key.len() > build::MAX_KEY)
    {
        return Ok(Err(refused(
            ErrorCode::BadRequest,
            format!("A key is 1 to {} bytes.", build::MAX_KEY),
        )));
    }
    let open_here: usize = conn.query_row(
        &format!("SELECT COUNT(*) FROM builds WHERE thread = ?1 AND state NOT IN {DONE}"),
        [submit.thread.as_str()],
        |row| row.get(0),
    )?;
    if open_here >= build::MAX_PER_THREAD {
        return Ok(Err(refused(
            ErrorCode::Conflict,
            format!(
                "This thread has {} builds queued or running, the most it may. Wait for one or cancel one.",
                build::MAX_PER_THREAD
            ),
        )));
    }
    let queued: usize = conn.query_row("SELECT COUNT(*) FROM builds WHERE state = 'queued'", [], |row| {
        row.get(0)
    })?;
    if queued >= build::MAX_QUEUED {
        return Ok(Err(refused(
            ErrorCode::Conflict,
            format!(
                "{} builds are waiting already, the most the fleet holds. Try again soon.",
                build::MAX_QUEUED
            ),
        )));
    }
    let now = core.now();
    let build = Build {
        id: random_id(),
        thread: submit.thread.clone(),
        host: None,
        command: submit.spec.command.clone(),
        target: submit.spec.target.clone(),
        progress: None,
        labels: submit.spec.labels.clone(),
        commit: String::new(),
        dirty: false,
        state: BuildState::Queued,
        exit_code: None,
        queued_at: now,
        started_at: None,
        ended_at: None,
        artifacts: Vec::new(),
        log_len: 0,
        project: submit.project.clone(),
        error: None,
        cancelling: false,
    };
    let json = serde_json::to_string(&build)?;
    let spec = serde_json::to_string(&submit.spec)?;
    let id = build.id.clone();
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "INSERT INTO builds (id, request, key, thread, project, caller, spec, state, json, queued_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, ?9)",
            params![
                id,
                submit.request,
                submit.key,
                submit.thread.as_str(),
                submit.project.as_str(),
                submit.caller.as_str(),
                spec,
                json,
                now
            ],
        )?;
        Ok(())
    })?;
    Ok(Ok(build))
}

/// Places every queued build it can, oldest first, on `hosts`: among those whose labels match
/// (and that are the host it named, if it named one) with a free slot, the one that last built
/// its project, then the least busy. One transaction: what it returns is claimed.
pub fn place(core: &mut Core, hosts: &[Candidate]) -> crate::Result<Vec<Placed>> {
    let queued = many(
        core.conn(),
        &format!("SELECT {COLUMNS} FROM builds WHERE state = 'queued' ORDER BY seq"),
        [],
    )?;
    if queued.is_empty() || hosts.is_empty() {
        return Ok(Vec::new());
    }
    let mut taken: Vec<(MachineId, u32)> = {
        let mut statement = core
            .conn()
            .prepare("SELECT host, slot FROM builds WHERE state IN ('syncing','running')")?;
        let rows = statement.query_map([], |row| Ok((MachineId(row.get(0)?), row.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let warm: Vec<(MachineId, u32, String)> = {
        let mut statement = core
            .conn()
            .prepare("SELECT host, slot, project FROM build_slots")?;
        let rows = statement.query_map([], |row| Ok((MachineId(row.get(0)?), row.get(1)?, row.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let now = core.now();
    let mut placed = Vec::new();
    let mut changed = Vec::new();
    for mut row in queued {
        let wants = row.spec.wants();
        let named = row.spec.host.as_ref();
        // [`Rank`]; the first host listed wins a tie.
        let mut best: Option<(Rank, &Candidate, u32)> = None;
        for host in hosts {
            if named.is_some_and(|n| n != &host.machine && n.as_str() != host.name) {
                continue;
            }
            if !build::matches(&wants, &host.labels) {
                continue;
            }
            let used: Vec<u32> = taken
                .iter()
                .filter(|(m, _)| m == &host.machine)
                .map(|(_, s)| *s)
                .collect();
            let free: Vec<u32> = (0..host.slots).filter(|s| !used.contains(s)).collect();
            let Some(&first) = free.first() else { continue };
            // The slot that last built this project, if it's free: its ignored outputs are the cache.
            let warm_slot = free.iter().copied().find(|slot| {
                warm.iter()
                    .any(|(m, s, p)| m == &host.machine && s == slot && p == row.build.project.as_str())
            });
            let rank = (
                host.machine != row.caller,
                host.dedicated,
                warm_slot.is_some(),
                std::cmp::Reverse(used.len()),
            );
            if best.as_ref().is_none_or(|(top, ..)| rank > *top) {
                best = Some((rank, host, warm_slot.unwrap_or(first)));
            }
        }
        let Some((_, host, slot)) = best else { continue };
        taken.push((host.machine.clone(), slot));
        row.build.state = BuildState::Syncing;
        row.build.host = Some(host.machine.clone());
        row.build.started_at = Some(now);
        row.slot = Some(slot);
        placed.push(Placed {
            id: row.build.id.clone(),
            host: host.machine.clone(),
            slot,
        });
        changed.push(row);
    }
    if changed.is_empty() {
        return Ok(placed);
    }
    core.write(Vec::new(), move |tx| {
        for row in &changed {
            save(tx, row)?;
            tx.execute(
                "INSERT OR REPLACE INTO build_slots (host, slot, project, at) VALUES (?1, ?2, ?3, ?4)",
                params![
                    row.build.host.as_ref().map(MachineId::as_str),
                    row.slot,
                    row.build.project.as_str(),
                    now
                ],
            )?;
        }
        Ok(())
    })?;
    Ok(placed)
}

/// Changes build `id` with `change` unless it is done; `None` when there is no such build or it
/// was done already. The change may end it; a build never leaves a done state.
pub fn update(
    core: &mut Core,
    id: &str,
    change: impl FnOnce(&mut Row, Millis),
) -> crate::Result<Option<Row>> {
    let Some(mut row) = get(core.conn(), id)? else {
        return Ok(None);
    };
    if row.build.state.is_done() {
        return Ok(None);
    }
    let now = core.now();
    change(&mut row, now);
    if row.build.state.is_done() && row.build.ended_at.is_none() {
        row.build.ended_at = Some(now);
    }
    if row.build.state.is_done() {
        row.build.cancelling = false;
    }
    let saved = row.clone();
    core.write(Vec::new(), move |tx| save(tx, &saved))?;
    Ok(Some(row))
}

/// What a cancel did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cancelled {
    /// It was queued (or done already): it is final now.
    Final(Build),
    /// It is on `host`, which must stop it; the build says it is cancelling.
    OnHost(Build, MachineId),
}

/// Cancels build `id`, as `thread` asks (`None`: anyone may, the app's admin).
pub fn cancel(
    core: &mut Core,
    id: &str,
    thread: Option<&ThreadId>,
) -> crate::Result<Result<Cancelled, RpcError>> {
    let Some(row) = get(core.conn(), id)? else {
        return Ok(Err(refused(ErrorCode::NotFound, format!("No build {id}."))));
    };
    if thread.is_some_and(|t| t != &row.build.thread) {
        // A build another thread started is as good as missing.
        return Ok(Err(refused(ErrorCode::NotFound, format!("No build {id}."))));
    }
    if row.build.state.is_done() {
        return Ok(Ok(Cancelled::Final(row.build)));
    }
    let row = update(core, id, |row, _| {
        if row.build.state == BuildState::Queued {
            row.build.state = BuildState::Cancelled;
        } else {
            row.build.cancelling = true;
        }
    })?
    .expect("open, under the lock");
    Ok(Ok(match (&row.build.host, row.build.state) {
        (Some(host), state) if !state.is_done() => Cancelled::OnHost(row.build.clone(), host.clone()),
        _ => Cancelled::Final(row.build),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(command: &str, labels: &[&str]) -> Spec {
        Spec {
            command: command.into(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            timeout_secs: build::DEFAULT_TIMEOUT_SECS,
            ..Spec::default()
        }
    }

    fn ask(
        core: &mut Core,
        request: &str,
        thread: &str,
        project: &str,
        spec: Spec,
    ) -> Result<Build, RpcError> {
        submit(
            core,
            Submit {
                request: request.into(),
                key: None,
                thread: thread.into(),
                project: project.into(),
                caller: "laptop".into(),
                spec,
            },
        )
        .unwrap()
    }

    fn host(machine: &str, slots: u32, labels: &[(&str, &str)]) -> Candidate {
        Candidate {
            machine: machine.into(),
            name: machine.into(),
            slots,
            labels: labels.iter().map(|(k, v)| Label::detected(k, Some(v))).collect(),
            dedicated: false,
        }
    }

    fn placed_on(placed: &[Placed], id: &str) -> Option<(String, u32)> {
        placed
            .iter()
            .find(|p| p.id == id)
            .map(|p| (p.host.to_string(), p.slot))
    }

    /// The queue end to end without hosts: labels and slots decide placement, a slot that built a
    /// project gets it again, a resend or a key joins the first build, limits hold, cancel acts on
    /// queued and running builds differently, and all of it is still there after a restart.
    #[test]
    fn builds_queue_place_by_labels_and_warmth_cancel_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        // Force every submission into one millisecond, including the completed builds.
        core.set_clock(Some(1000));
        let mac = host("mac", 1, &[("os", "macos"), ("xcode", "16.4")]);
        let linux = host("linux", 2, &[("os", "linux")]);
        let hosts = [mac.clone(), linux.clone()];

        let ios = ask(&mut core, "r1", "t1", "app", spec("xcodebuild", &["xcode>=16"])).unwrap();
        let tests = ask(&mut core, "r2", "t1", "app", spec("cargo test", &["os=linux"])).unwrap();
        let ios2 = ask(&mut core, "r3", "t2", "app", spec("xcodebuild", &["os=macos"])).unwrap();
        let any = ask(&mut core, "r4", "t2", "web", spec("make", &[])).unwrap();
        let nowhere = ask(&mut core, "r5", "t3", "app", spec("x", &["gpu"])).unwrap();
        // A resend joins the first build; so does a repeat with the same key from the same thread.
        assert_eq!(
            ask(&mut core, "r1", "t1", "app", spec("other", &[])).unwrap().id,
            ios.id
        );
        let keyed = |core: &mut Core, request: &str, thread: &str| {
            submit(
                core,
                Submit {
                    request: request.into(),
                    key: Some("nightly".into()),
                    thread: thread.into(),
                    project: "app".into(),
                    caller: "laptop".into(),
                    spec: spec("make", &["gpu"]),
                },
            )
            .unwrap()
            .unwrap()
        };
        let first = keyed(&mut core, "k1", "t3");
        assert_eq!(keyed(&mut core, "k2", "t3").id, first.id);
        assert_ne!(keyed(&mut core, "k3", "t4").id, first.id, "keys are per thread");
        // Bad specs and a thread over its limit are refused.
        assert_eq!(
            ask(&mut core, "bad", "t1", "app", spec("", &[]))
                .unwrap_err()
                .code,
            ErrorCode::BadRequest
        );
        ask(&mut core, "r6", "t1", "app", spec("a", &["gpu"])).unwrap();
        ask(&mut core, "r7", "t1", "app", spec("b", &["gpu"])).unwrap();
        let over = ask(&mut core, "r8", "t1", "app", spec("c", &[])).unwrap_err();
        assert_eq!(over.code, ErrorCode::Conflict, "{over:?}");

        let placed = place(&mut core, &hosts).unwrap();
        assert_eq!(placed_on(&placed, &ios.id), Some(("mac".into(), 0)));
        assert_eq!(placed_on(&placed, &tests.id), Some(("linux".into(), 0)));
        assert_eq!(placed_on(&placed, &ios2.id), None, "the Mac's one slot is taken");
        assert_eq!(placed_on(&placed, &any.id), Some(("linux".into(), 1)));
        assert_eq!(placed_on(&placed, &nowhere.id), None, "no host has gpu");
        assert_eq!(placed.len(), 3, "nothing else fits: {placed:?}");
        assert!(
            place(&mut core, &hosts).unwrap().is_empty(),
            "a second pass claims nothing twice"
        );

        // Finishing the iOS build frees the Mac for the next.
        update(&mut core, &ios.id, |row, _| {
            row.build.state = BuildState::Succeeded;
            row.build.exit_code = Some(0);
        })
        .unwrap()
        .unwrap();
        assert!(
            update(&mut core, &ios.id, |row, _| row.build.state = BuildState::Running)
                .unwrap()
                .is_none(),
            "done stays done"
        );
        let placed = place(&mut core, &hosts).unwrap();
        assert_eq!(placed_on(&placed, &ios2.id), Some(("mac".into(), 0)));

        // Linux slot 1 built `web` last; with both slots free, the next `web` build goes back there.
        for id in [&tests.id, &any.id] {
            update(&mut core, id, |row, _| row.build.state = BuildState::Failed).unwrap();
        }
        let web = ask(&mut core, "r9", "t5", "web", spec("make", &["os=linux"])).unwrap();
        let placed = place(&mut core, std::slice::from_ref(&linux)).unwrap();
        assert_eq!(
            placed_on(&placed, &web.id),
            Some(("linux".into(), 1)),
            "{placed:?}"
        );

        // Cancel: a queued build ends at once; a running one waits on its host; another thread's
        // build is as good as missing.
        match cancel(&mut core, &nowhere.id, Some(&"t3".into()))
            .unwrap()
            .unwrap()
        {
            Cancelled::Final(build) => assert_eq!(build.state, BuildState::Cancelled),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            cancel(&mut core, &web.id, Some(&"t1".into()))
                .unwrap()
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        match cancel(&mut core, &web.id, None).unwrap().unwrap() {
            Cancelled::OnHost(build, host) => {
                assert!(build.cancelling && build.state == BuildState::Syncing);
                assert_eq!(host.as_str(), "linux");
            }
            other => panic!("{other:?}"),
        }

        // A restart keeps the queue as it was.
        let before: Vec<Row> = open(core.conn()).unwrap();
        drop(core);
        let core = Core::open(dir.path()).unwrap();
        assert_eq!(open(core.conn()).unwrap(), before);
        assert!(
            before
                .iter()
                .any(|row| row.build.id == web.id && row.build.cancelling)
        );
        let shown = shown(core.conn(), 50).unwrap();
        assert_eq!(shown.first().map(|b| &b.id), Some(&web.id), "newest first");
        assert_eq!(shown.last().map(|b| &b.id), Some(&ios.id), "oldest last");
        assert_eq!(of_thread(core.conn(), &"t1".into(), 50).unwrap().len(), 4);
        assert_eq!(
            busy(core.conn()).unwrap(),
            vec![("linux".into(), 1), ("mac".into(), 1)]
        );
    }

    /// A thread satellite's builds leave it: a dedicated build machine first, then any other
    /// build host, and the caller's own machine only when nothing else has a free slot.
    #[test]
    fn builds_go_to_a_dedicated_machine_before_the_callers_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let laptop = host("laptop", 1, &[("os", "linux")]);
        let other = host("other", 1, &[("os", "linux")]);
        let forge = Candidate {
            dedicated: true,
            ..host("forge", 1, &[("os", "linux")])
        };
        // The caller first and the dedicated machine last, so the order listed decides nothing.
        let hosts = [laptop, other, forge];
        let builds: Vec<_> = ["r1", "r2", "r3"]
            .iter()
            .map(|r| ask(&mut core, r, "t1", "app", spec("cargo test", &[])).unwrap())
            .collect();
        let placed = place(&mut core, &hosts).unwrap();
        let on: Vec<_> = builds
            .iter()
            .map(|b| placed_on(&placed, &b.id).map(|(host, _)| host))
            .collect();
        assert_eq!(
            on,
            [Some("forge".into()), Some("other".into()), Some("laptop".into())]
        );
    }
}
