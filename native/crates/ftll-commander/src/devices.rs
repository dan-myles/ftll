//! Devices (F1, docs/FLEET.md §4): simulators, emulators and enrolled phones on device hosts,
//! leased to threads. FTLL is the gateway: each host runs Simlock's single-host daemon on
//! loopback, and the commander places leases across hosts and asks the host's satellite
//! (`device.*`, on that satellite's own link).
//!
//! - **One lease per thread.** A lease row is written, under the core's lock, before the host is
//!   asked, so a second call for the same thread finds it and waits on the same lease instead of
//!   leasing another device.
//! - **Crash boundaries.** The lease id is FTLL's (`ftll-<thread>-<n>`) and Simlock keeps it, so a
//!   row left `asking` by a crash is asked again under the same id and answers the same lease. A
//!   row is deleted only after the host said it released the device; a row left `releasing` is
//!   released again. If FTLL is gone for good, Simlock's TTL frees the device.
//! - **Settling.** [`run`] looks every [`LOOK_EVERY`]: a lease whose thread is gone, settled or
//!   archived, or has done nothing for [`IDLE`], is released; the rest are renewed before Simlock's
//!   TTL runs out. A lease Simlock no longer holds (its TTL, a lost device) is dropped.

use std::sync::{Arc, Weak};
use std::time::Duration;

use ftll_protocol::fleet::{self, Device, DeviceAsk, Lease, Platform, Ran, Reply as FleetReply};
use ftll_protocol::placement::Delivery;
use ftll_protocol::sidebar::Shelf;
use ftll_protocol::{
    Command, ErrorCode, MachineId, Millis, Reply, RequestId, RpcError, ThreadId, ThreadStatus,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};

use crate::server::Commander;
use crate::server::router::forward;

/// The commander's device leases.
pub const DEVICES: Subject = Subject {
    name: "devices",
    steps: &[
        // 1: each lease, one per thread at a time: what it asked, where, and how far it got
        // (`asking` until the host granted it, `held`, `releasing` until the host let it go).
        // `counter` numbers each thread's leases, since Simlock refuses an ended lease's id for
        // a day.
        "
    CREATE TABLE device_leases (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL UNIQUE,
        host TEXT NOT NULL,
        ask TEXT NOT NULL,
        phase TEXT NOT NULL,
        lease TEXT,
        asked_at INTEGER NOT NULL
    );
    CREATE TABLE device_counters (thread TEXT PRIMARY KEY, next INTEGER NOT NULL);
    ",
    ],
    legacy: &[],
};

/// How often leases are looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How long a thread may do nothing before its device goes back.
pub const IDLE: Millis = 30 * 60 * 1000;
/// Renew a lease this long before Simlock would end it.
const RENEW_BEFORE: Millis = 6 * 60 * 1000;

/// One lease as the commander keeps it.
#[derive(Debug, Clone)]
struct Row {
    id: String,
    thread: ThreadId,
    host: MachineId,
    ask: DeviceAsk,
    phase: String,
    lease: Option<Lease>,
}

fn rows(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<Row>> {
    let mut statement =
        conn.prepare("SELECT id, thread, host, ask, phase, lease FROM device_leases ORDER BY asked_at")?;
    let rows = statement
        .query_map([], |row| {
            let ask: String = row.get(3)?;
            let lease: Option<String> = row.get(5)?;
            Ok(Row {
                id: row.get(0)?,
                thread: ThreadId(row.get(1)?),
                host: MachineId(row.get(2)?),
                ask: serde_json::from_str(&ask).unwrap_or(DeviceAsk {
                    platform: Platform::Ios,
                    model: None,
                    os: None,
                    physical: false,
                }),
                phase: row.get(4)?,
                lease: lease.and_then(|l| serde_json::from_str(&l).ok()),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every lease the commander holds, for the fleet.
pub async fn held(commander: &Arc<Commander>) -> Vec<Lease> {
    commander
        .read(|core| rows(core.conn()))
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.phase == "held")
        .filter_map(|row| row.lease)
        .collect()
}

/// The lease `thread` holds, if any.
pub async fn of(commander: &Arc<Commander>, thread: &ThreadId) -> Option<Lease> {
    held(commander).await.into_iter().find(|l| &l.thread == thread)
}

/// Whether `host` can lease `platform`: it must say it has the toolchain.
fn fits(host: &fleet::Host, platform: Platform) -> bool {
    let has = |key: &str| host.labels.iter().any(|l| l.key == key);
    host.roles.devices
        && match platform {
            Platform::Ios => {
                has("xcode")
                    && host
                        .labels
                        .iter()
                        .any(|l| l.key == "os" && l.value.as_deref() == Some("macos"))
            }
            Platform::Android => has("android-sdk"),
        }
}

/// The online device hosts with what each offers, for `hosts` and placement.
pub async fn hosts(commander: &Arc<Commander>) -> Vec<(MachineId, fleet::Host)> {
    let (machines, values) = commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    let values = values.unwrap_or_default();
    machines
        .into_iter()
        .filter(|m| commander.is_online(&m.id))
        .map(|m| {
            let host = commander.fleet().host(&m.id, &values);
            (m.id, host)
        })
        .filter(|(_, host)| host.roles.devices)
        .collect()
}

/// Where `lease` is held and why ("studio, the simulator machine").
pub async fn ran_on(commander: &Arc<Commander>, lease: &Lease, caller: &MachineId) -> String {
    let (machines, values) = commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    let name = machines
        .iter()
        .find(|m| m.id == lease.host)
        .map_or_else(|| lease.host.to_string(), |m| m.name.clone());
    let roles = commander
        .fleet()
        .host(&lease.host, &values.unwrap_or_default())
        .roles;
    fleet::ran_on(&name, &roles, &lease.host == caller, fleet::Work::Device)
}

/// Asks `host`'s satellite `device`, now.
async fn ask(
    commander: &Arc<Commander>,
    host: &MachineId,
    step: &str,
    device: Device,
) -> Result<Reply, RpcError> {
    let id = RequestId(format!("device:{step}:{}", ftll_store::now()));
    forward(commander, host, id, Command::Device(device), Delivery::Now).await
}

/// Leases a device for `thread` (on a dedicated simulator machine first, `caller`'s own last),
/// or answers the lease it holds.
pub async fn lease(
    commander: &Arc<Commander>,
    thread: &ThreadId,
    caller: &MachineId,
    ask_for: DeviceAsk,
    wanted: Option<MachineId>,
    wants: &[fleet::Want],
) -> Result<Lease, RpcError> {
    let hosts = hosts(commander).await;
    let platform = ask_for.platform;
    let fitting: Vec<(&MachineId, bool)> = hosts
        .iter()
        .filter(|(id, host)| {
            // A draining machine takes no new lease.
            !host.roles.cordon
                && fits(host, platform)
                && fleet::matches(wants, &host.labels)
                && wanted.as_ref().is_none_or(|w| w == id)
        })
        .map(|(id, host)| (id, host.roles.dedicated()))
        .collect();
    let counts = commander
        .read(|core| rows(core.conn()))
        .await
        .map_err(RpcError::internal)?;
    // A dedicated simulator machine first, then any other device host, and the caller's own
    // machine last: a thread satellite keeps its compute for its agents.
    let host = fitting
        .iter()
        .min_by_key(|(id, dedicated)| {
            (
                *id == caller,
                !dedicated,
                counts.iter().filter(|r| &r.host == *id).count(),
                (*id).clone(),
            )
        })
        .map(|(id, _)| (*id).clone())
        .ok_or_else(|| {
                let what = match platform {
                    Platform::Ios => "a Mac with Xcode",
                    Platform::Android => "a machine with the Android SDK",
                };
                RpcError::new(
                    ErrorCode::Unreachable,
                    match (wanted, wants.is_empty()) {
                        (Some(w), _) => format!("{w} isn't an online device host that can lease this"),
                        (None, false) => {
                            "No online device host has every label asked for; `hosts` lists each one's labels."
                                .to_owned()
                        }
                        (None, true) => format!(
                            "No device host can lease this now. Turn on Devices for {what} on the Machines screen."
                        ),
                    },
                )
            })?;
    // Claim, under the lock: the thread's lease if it has one, else a new row.
    let (thread_c, host_c, ask_json) = (
        thread.clone(),
        host.clone(),
        serde_json::to_string(&ask_for).map_err(RpcError::internal)?,
    );
    let claim = commander
        .with(move |inner| -> Result<Result<Row, Lease>, RpcError> {
            let core = &mut inner.core;
            let existing = rows(core.conn())
                .map_err(RpcError::internal)?
                .into_iter()
                .find(|row| row.thread == thread_c);
            match existing {
                Some(row) if row.phase == "held" => return Ok(Err(row.lease.expect("a held lease has its lease"))),
                Some(row) if row.phase == "asking" => return Ok(Ok(row)),
                Some(_) => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        "this thread's last device is still being released; ask again in a moment",
                    ));
                }
                None => {}
            }
            let next: u32 = core
                .conn()
                .query_row(
                    "SELECT next FROM device_counters WHERE thread = ?1",
                    params![thread_c.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(RpcError::internal)?
                .unwrap_or(1);
            let id = fleet::lease_id(&thread_c, next);
            let now = ftll_store::now();
            let row = Row {
                id: id.clone(),
                thread: thread_c.clone(),
                host: host_c.clone(),
                ask: serde_json::from_str(&ask_json).map_err(RpcError::internal)?,
                phase: "asking".into(),
                lease: None,
            };
            core.write(Vec::new(), |tx| {
                tx.execute(
                    "INSERT INTO device_counters (thread, next) VALUES (?1, ?2)
                     ON CONFLICT(thread) DO UPDATE SET next = excluded.next",
                    params![thread_c.as_str(), next + 1],
                )?;
                tx.execute(
                    "INSERT INTO device_leases (id, thread, host, ask, phase, asked_at) VALUES (?1, ?2, ?3, ?4, 'asking', ?5)",
                    params![id, thread_c.as_str(), host_c.as_str(), ask_json, now],
                )?;
                Ok(())
            })
            .map_err(RpcError::internal)?;
            Ok(Ok(row))
        })
        .await?;
    let row = match claim {
        Ok(row) => row,
        Err(lease) => return Ok(lease),
    };
    grant(commander, row).await
}

/// Asks the host for the lease `row` is, and records the answer.
async fn grant(commander: &Arc<Commander>, row: Row) -> Result<Lease, RpcError> {
    let asked = ask(
        commander,
        &row.host,
        &format!("{}:lease", row.id),
        Device::Lease {
            lease: row.id.clone(),
            thread: row.thread.clone(),
            ask: row.ask.clone(),
        },
    )
    .await;
    match asked {
        Ok(Reply::Fleet(FleetReply::Leased { lease })) => {
            let (id, json) = (
                row.id.clone(),
                serde_json::to_string(&lease).map_err(RpcError::internal)?,
            );
            commander
                .with(move |inner| {
                    inner.core.write(Vec::new(), |tx| {
                        tx.execute(
                            "UPDATE device_leases SET phase = 'held', lease = ?2 WHERE id = ?1 AND phase = 'asking'",
                            params![id, json],
                        )?;
                        Ok(())
                    })
                })
                .await
                .map_err(RpcError::internal)?;
            commander.fleet().touch();
            Ok(lease)
        }
        Ok(other) => Err(RpcError::internal(format!("the device host answered {other:?}"))),
        // The link went while asking: the row stays `asking`, and the next look asks again.
        Err(error) if error.code == ErrorCode::Unreachable && commander.is_online(&row.host) => Err(error),
        Err(error) => {
            // Refused: nothing was leased under this id. Forget the claim.
            let id = row.id.clone();
            let _ = commander
                .with(move |inner| {
                    inner.core.write(Vec::new(), |tx| {
                        tx.execute(
                            "DELETE FROM device_leases WHERE id = ?1 AND phase = 'asking'",
                            params![id],
                        )?;
                        Ok(())
                    })
                })
                .await;
            Err(error)
        }
    }
}

/// Gives `lease` back, whichever thread holds it.
pub async fn release(commander: &Arc<Commander>, lease: &str) -> Result<(), RpcError> {
    let id = lease.to_owned();
    let row = commander
        .with(move |inner| -> Result<Option<Row>, RpcError> {
            let core = &mut inner.core;
            let Some(row) = rows(core.conn())
                .map_err(RpcError::internal)?
                .into_iter()
                .find(|r| r.id == id)
            else {
                return Ok(None);
            };
            core.write(Vec::new(), |tx| {
                tx.execute(
                    "UPDATE device_leases SET phase = 'releasing' WHERE id = ?1",
                    params![id],
                )?;
                Ok(())
            })
            .map_err(RpcError::internal)?;
            Ok(Some(row))
        })
        .await?;
    let Some(row) = row else {
        return Ok(());
    };
    commander.fleet().touch();
    finish_release(commander, &row).await
}

async fn finish_release(commander: &Arc<Commander>, row: &Row) -> Result<(), RpcError> {
    ask(
        commander,
        &row.host,
        &format!("{}:release", row.id),
        Device::Release {
            lease: row.id.clone(),
        },
    )
    .await?;
    let id = row.id.clone();
    commander
        .with(move |inner| {
            inner.core.write(Vec::new(), |tx| {
                tx.execute("DELETE FROM device_leases WHERE id = ?1", params![id])?;
                Ok(())
            })
        })
        .await
        .map_err(RpcError::internal)?;
    commander.fleet().touch();
    Ok(())
}

/// Sets `tool` up on `machine`: Simlock on an online device host, or (B1) Baku on a machine
/// Baku has a build for.
pub async fn setup(
    commander: &Arc<Commander>,
    machine: &MachineId,
    tool: fleet::Tool,
) -> Result<Reply, RpcError> {
    let values = commander
        .read(|core| crate::settings::store::load(core.conn()))
        .await
        .map_err(RpcError::internal)?;
    let host = commander.fleet().host(machine, &values);
    match tool {
        fleet::Tool::Simlock if !host.roles.devices => {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("turn on Devices for {machine} before setting Simlock up there"),
            ));
        }
        // Baku (B1): Linux x86_64 and macOS on Apple silicon only, once the machine has said.
        fleet::Tool::Baku => {
            let label = |key: &str| {
                host.labels
                    .iter()
                    .find(|l| l.key == key)
                    .and_then(|l| l.value.clone())
            };
            if let (Some(os), Some(arch)) = (label("os"), label("arch"))
                && !matches!(
                    (os.as_str(), arch.as_str()),
                    ("macos", "arm64") | ("linux", "x86_64")
                )
            {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    format!(
                        "Baku runs on Linux x86_64 and on Macs with Apple silicon, and {machine} is {os} {arch}"
                    ),
                ));
            }
        }
        fleet::Tool::Simlock => {}
    }
    let reply = ask(commander, machine, "setup", Device::Setup { tool }).await?;
    commander.fleet().touch();
    Ok(reply)
}

/// Runs one device command on `thread`'s leased device.
pub async fn run_on(
    commander: &Arc<Commander>,
    thread: &ThreadId,
    tool: String,
    args: Vec<String>,
) -> Result<Ran, RpcError> {
    let lease = of(commander, thread).await.ok_or_else(|| {
        RpcError::new(
            ErrorCode::NotFound,
            "this thread holds no device; `lease` one first",
        )
    })?;
    match ask(
        commander,
        &lease.host,
        &format!("{}:run", lease.id),
        Device::Run {
            lease: lease.id.clone(),
            tool,
            args,
        },
    )
    .await?
    {
        Reply::Fleet(FleetReply::Ran { ran }) => Ok(ran),
        other => Err(RpcError::internal(format!("the device host answered {other:?}"))),
    }
}

/// What the commander should do with one lease now.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Keep,
    Renew,
    Release,
}

fn next(thread: Option<&ftll_protocol::Thread>, lease: &Lease, now: Millis) -> Next {
    let Some(thread) = thread else {
        return Next::Release;
    };
    if matches!(thread.sidebar.shelf, Shelf::Settled | Shelf::Archived) {
        return Next::Release;
    }
    let working = matches!(
        thread.status,
        ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
    );
    if !working && now - thread.updated_at.max(lease.since) > IDLE {
        return Next::Release;
    }
    if lease.expires - now < RENEW_BEFORE {
        Next::Renew
    } else {
        Next::Keep
    }
}

/// One look at every lease: finish what a crash left, release settled threads' devices, renew
/// the rest, and drop leases their host's Simlock no longer holds.
pub async fn look(commander: &Arc<Commander>) {
    let (all, threads) = match commander
        .read(|core| (rows(core.conn()), core.shell_snapshot().map(|s| s.threads)))
        .await
    {
        (Ok(all), Ok(threads)) => (all, threads),
        _ => return,
    };
    let now = ftll_store::now();
    let mut checked = std::collections::HashSet::new();
    for row in all {
        if !commander.is_online(&row.host) {
            continue;
        }
        // Leases this host's Simlock holds, asked once per host per look.
        if checked.insert(row.host.clone())
            && let Ok(Reply::Fleet(FleetReply::Held { leases })) =
                ask(commander, &row.host, "held", Device::Held).await
        {
            drop_lost(commander, &row.host, &leases).await;
        }
        let outcome = match row.phase.as_str() {
            "asking" => grant(commander, row.clone()).await.map(|_| ()),
            "releasing" => finish_release(commander, &row).await,
            _ => {
                let Some(lease) = &row.lease else { continue };
                match next(threads.iter().find(|t| t.id == row.thread), lease, now) {
                    Next::Keep => Ok(()),
                    Next::Release => release(commander, &row.id).await,
                    Next::Renew => renew(commander, &row, lease).await,
                }
            }
        };
        if let Err(error) = outcome {
            tracing::warn!(lease = %row.id, %error, "a device lease couldn't be settled");
        }
    }
}

async fn renew(commander: &Arc<Commander>, row: &Row, lease: &Lease) -> Result<(), RpcError> {
    let reply = ask(
        commander,
        &row.host,
        &format!("{}:renew", row.id),
        Device::Renew {
            lease: row.id.clone(),
        },
    )
    .await?;
    let Reply::Fleet(FleetReply::Renewed { expires }) = reply else {
        return Err(RpcError::internal(format!("the device host answered {reply:?}")));
    };
    let mut lease = lease.clone();
    lease.expires = expires;
    let (id, json) = (
        row.id.clone(),
        serde_json::to_string(&lease).map_err(RpcError::internal)?,
    );
    commander
        .with(move |inner| {
            inner.core.write(Vec::new(), |tx| {
                tx.execute(
                    "UPDATE device_leases SET lease = ?2 WHERE id = ?1 AND phase = 'held'",
                    params![id, json],
                )?;
                Ok(())
            })
        })
        .await
        .map_err(RpcError::internal)?;
    commander.fleet().touch();
    Ok(())
}

/// Forgets `host`'s held leases that its Simlock no longer has.
async fn drop_lost(commander: &Arc<Commander>, host: &MachineId, holding: &[String]) {
    let (host, holding) = (host.clone(), holding.to_vec());
    let dropped = commander
        .with(move |inner| -> rusqlite::Result<usize> {
            let core = &mut inner.core;
            let lost: Vec<String> = rows(core.conn())?
                .into_iter()
                .filter(|r| r.host == host && r.phase == "held" && !holding.contains(&r.id))
                .map(|r| r.id)
                .collect();
            if lost.is_empty() {
                return Ok(0);
            }
            let _ = core.write(Vec::new(), |tx| {
                for id in &lost {
                    tx.execute("DELETE FROM device_leases WHERE id = ?1", params![id])?;
                }
                Ok(())
            });
            Ok(lost.len())
        })
        .await
        .unwrap_or_default();
    if dropped > 0 {
        tracing::info!(dropped, "device leases ended on their host");
        commander.fleet().touch();
    }
}

/// Looks at leases every [`LOOK_EVERY`] while the commander lives.
pub async fn run(commander: Weak<Commander>) {
    loop {
        tokio::time::sleep(LOOK_EVERY).await;
        let Some(strong) = commander.upgrade() else {
            return;
        };
        look(&strong).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(status: ThreadStatus, shelf: Shelf, updated: Millis) -> ftll_protocol::Thread {
        let mut thread: ftll_protocol::Thread = serde_json::from_value(serde_json::json!({
            "id": "t", "project": "p", "title": "t", "backend": "scripted",
            "status": "idle", "created_at": 0, "updated_at": updated,
        }))
        .expect("a thread");
        thread.status = status;
        thread.sidebar.shelf = shelf;
        thread
    }

    #[test]
    fn a_lease_goes_back_when_its_thread_settles_or_rests_and_is_renewed_otherwise() {
        let now = 10 * IDLE;
        let lease = Lease {
            id: "ftll-t-1".into(),
            thread: "t".into(),
            host: "mac".into(),
            platform: Platform::Ios,
            model: "iPhone 16".into(),
            os: "18.4".into(),
            physical: false,
            since: now - IDLE * 3,
            expires: now + 10 * 60 * 1000,
        };
        assert_eq!(next(None, &lease, now), Next::Release, "a thread that is gone");
        let busy = thread(ThreadStatus::Running, Shelf::Active, now - 2 * IDLE);
        assert_eq!(next(Some(&busy), &lease, now), Next::Keep);
        let settled = thread(ThreadStatus::Idle, Shelf::Settled, now);
        assert_eq!(next(Some(&settled), &lease, now), Next::Release);
        let resting = thread(ThreadStatus::Idle, Shelf::Active, now - IDLE - 1);
        assert_eq!(next(Some(&resting), &lease, now), Next::Release);
        let soon = Lease {
            expires: now + 60_000,
            ..lease.clone()
        };
        let fresh = thread(ThreadStatus::Idle, Shelf::Active, now - 1000);
        assert_eq!(next(Some(&fresh), &soon, now), Next::Renew);
    }
}
