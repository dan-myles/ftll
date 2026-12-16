//! Deliver the latest desired binding even while Commander is paused. A newer epoch
//! wins on the satellite, including when an old request arrives after a disconnect.

use super::*;
use ftll_protocol::{
    autopilot::{Lease, Response, Step},
    placement::Delivery,
    repos,
};
use std::sync::Weak;
use std::time::Duration;

pub(super) const STEP: &str = "
    CREATE TABLE autopilot_delivery (
        epoch INTEGER PRIMARY KEY AUTOINCREMENT, machine TEXT NOT NULL, thread TEXT NOT NULL,
        binding TEXT NOT NULL, generation TEXT NOT NULL, active INTEGER NOT NULL,
        paused INTEGER NOT NULL, due INTEGER, UNIQUE(machine,thread)
    );
    CREATE INDEX autopilot_delivery_due ON autopilot_delivery(due);
";

pub(super) fn schedule(tx: &Connection, j: &Job) -> crate::Result<()> {
    let b = &j.binding;
    let previous: Option<(String, bool, bool)> = tx
        .query_row(
            "SELECT generation,active,paused FROM autopilot_delivery WHERE machine=?1 AND thread=?2",
            params![b.machine.as_str(), b.thread.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let paused = j.paused || blocked(tx)?;
    if !j.active && previous.as_ref().is_none_or(|(_, active, _)| !*active)
        || previous.as_ref().is_some_and(|(generation, active, p)| {
            generation == &j.generation && *active == j.active && *p == paused
        })
    {
        return Ok(());
    }
    tx.execute(
        "INSERT OR REPLACE INTO autopilot_delivery(machine,thread,binding,generation,active,paused,due)
        VALUES(?1,?2,?3,?4,?5,?6,0)",
        params![
            b.machine.as_str(),
            b.thread.as_str(),
            serde_json::to_string(b)?,
            j.generation,
            j.active,
            paused
        ],
    )?;
    Ok(())
}

pub(super) fn sync(tx: &Connection) -> crate::Result<()> {
    let mut stmt = tx.prepare("SELECT job FROM autopilot WHERE active=1")?;
    for json in stmt.query_map([], |r| r.get::<_, String>(0))? {
        schedule(tx, &serde_json::from_str(&json?)?)?;
    }
    Ok(())
}

fn lease(b: &Binding, epoch: i64) -> Lease {
    Lease {
        thread: b.thread.clone(),
        epoch,
        repo: b.repo.clone(),
        number: b.number,
        branch: b.branch.clone(),
        base: b.base.clone(),
    }
}

pub(super) fn confirmed(conn: &Connection, j: &Job) -> crate::Result<Option<Lease>> {
    let b = &j.binding;
    let epoch = conn
        .query_row(
            "SELECT epoch FROM autopilot_delivery WHERE machine=?1 AND thread=?2
        AND generation=?3 AND active=1 AND paused=0 AND due IS NULL",
            params![b.machine.as_str(), b.thread.as_str(), j.generation],
            |r| r.get(0),
        )
        .optional()?;
    Ok(epoch.map(|epoch| lease(b, epoch)))
}

pub(super) async fn send(
    c: &Arc<Commander>,
    machine: &MachineId,
    id: RequestId,
    work: Step,
) -> Result<Response, RpcError> {
    let deadline = match work {
        Step::Bind { .. } | Step::Receipt { .. } => Duration::from_secs(10),
        Step::Verify { .. } | Step::Update { .. } => Duration::from_secs(60),
        Step::Propose { .. } | Step::Check { .. } => Duration::from_secs(31 * 60),
    };
    let command = ftll_protocol::Command::Repos(repos::Command::Autopilot { work: Box::new(work) });
    let sent = crate::server::router::forward(c, machine, id, command, Delivery::Now);
    match tokio::time::timeout(deadline, sent)
        .await
        .map_err(|_| RpcError::new(ErrorCode::Unreachable, "Timed out waiting for the agent machine"))??
    {
        Reply::Repos(repos::Reply::Autopilot { result }) => Ok(result),
        _ => Err(conflict("The machine did not confirm the Autopilot step")),
    }
}

struct Change {
    binding: Binding,
    epoch: i64,
    active: bool,
    paused: bool,
}
fn next(core: &Core) -> crate::Result<Option<Change>> {
    let row = core
        .conn()
        .query_row(
            "SELECT binding,epoch,active,paused FROM autopilot_delivery
        WHERE due<=?1 ORDER BY due,epoch LIMIT 1",
            [core.now()],
            |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((json, epoch, active, paused)) = row else {
        return Ok(None);
    };
    Ok(Some(Change {
        binding: serde_json::from_str(&json)?,
        epoch,
        active,
        paused,
    }))
}

fn record(core: &mut Core, change: Change, reply: Result<Response, RpcError>) -> crate::Result<()> {
    let now = core.now();
    let b = &change.binding;
    let mut active = job(core.conn(), &b.thread)?.filter(|j| j.binding == *b);
    let mut notify = false;
    core.write(vec![], |tx| {
        let retry = (!matches!(reply, Ok(Response::Bound))).then_some(now + 60_000);
        if tx.execute(
            "UPDATE autopilot_delivery SET due=?1 WHERE epoch=?2 AND due IS NOT NULL",
            params![retry, change.epoch],
        )? == 0
        {
            return Ok(());
        }
        if let Some(j) = &mut active {
            match reply {
                Ok(Response::Bound) if !change.paused => {
                    j.due = now;
                    j.save(tx)?;
                    notify = true;
                }
                Ok(Response::Refused { .. }) if !change.paused => {
                    j.stop("Finish the Watch update and check the linked branch before turning on Autopilot");
                    j.save(tx)?;
                    audit(
                        tx,
                        &j.generation,
                        Some(&b.thread),
                        "off",
                        "Machine refused the binding",
                        &j.summary,
                        now,
                    )?;
                    notify = true;
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    if notify {
        changed(core)
    }
    Ok(())
}

async fn deliver(c: &Arc<Commander>) -> crate::Result<bool> {
    let Some(change) = c.read(next).await? else {
        return Ok(false);
    };
    let work = Step::Bind {
        lease: lease(&change.binding, change.epoch),
        active: change.active,
        paused: change.paused,
    };
    let request = RequestId(format!("autopilot-bind-{}", change.epoch));
    let result = send(c, &change.binding.machine, request, work).await;
    c.with(move |inner| record(&mut inner.core, change, result))
        .await?;
    Ok(true)
}

pub(crate) async fn drive(weak: Weak<Commander>) {
    let Some(c) = weak.upgrade() else { return };
    let mut changes = c.hub_signal().subscribe();
    let mut links = c.link_changes();
    if let Err(error) = c
        .with(|inner| {
            inner.core.write(vec![], |tx| {
                sync(tx)?;
                // Reassert ownership on boot, including after a machine has been restored.
                tx.execute("UPDATE autopilot_delivery SET due=0", [])?;
                Ok(())
            })
        })
        .await
    {
        tracing::warn!(%error,"could not restore Autopilot bindings")
    }
    drop(c);
    while let Some(c) = weak.upgrade() {
        match deliver(&c).await {
            Ok(true) => continue,
            Ok(false) => (),
            Err(error) => tracing::warn!(%error,"could not deliver an Autopilot binding"),
        }
        drop(c);
        tokio::select! {
            _=tokio::time::sleep(Duration::from_secs(60))=>{},
            result=changes.changed()=>if result.is_err(){return},
            result=links.changed()=>if result.is_err(){return},
        }
    }
}
