//! One durable claim per PR. Only the one driver executes claims. A repeat after a
//! crash reconciles accepted work, and never retries an outward write on faith.

use super::*;
use crate::chief::guard;
use ftll_protocol::autopilot::{Lease, Response};

pub(super) const RESERVE: u64 = 50_000;
pub(super) const STEP: &str = "
    CREATE TABLE autopilot_work(
        repo TEXT NOT NULL, number INTEGER NOT NULL, request TEXT UNIQUE NOT NULL,
        work TEXT NOT NULL, phase TEXT NOT NULL, candidate TEXT, at INTEGER NOT NULL,
        superseded INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(repo,number));
";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Work {
    pub request: RequestId,
    pub binding: Binding,
    pub generation: String,
    pub lease: Lease,
    pub started: Millis,
    pub view: Observation,
    pub cause: Option<Cause>,
    pub merge: bool,
}

impl Work {
    pub fn id(&self) -> &str {
        self.request.as_str()
    }

    pub fn current(&self, core: &Core) -> crate::Result<bool> {
        let conn = core.conn();
        let Some(j) = load(conn, &self.binding)? else {
            return Ok(false);
        };
        Ok(j.active
            && !j.paused
            && !blocked(conn)?
            && j.binding == self.binding
            && j.generation == self.generation
            && j.view.as_ref() == Some(&self.view)
            && delivery::confirmed(conn, &j)?.as_ref() == Some(&self.lease)
            && Binding::resolve(core, &self.binding.thread).ok().as_ref() == Some(&self.binding)
            && (!self.merge || policy(conn, self.binding.repo.as_str())?)
            && conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM autopilot_work WHERE request=?1 AND superseded=0)",
                [self.id()],
                |r| r.get::<_, bool>(0),
            )?)
    }

    pub async fn check(&self, c: &Commander) -> bool {
        let owned = self.clone();
        c.read(move |core| owned.current(core)).await.unwrap_or(false)
    }

    /// Consume the grant in the same transaction that records an attempted
    /// push. Recovery reconciles the remote tip and cannot spend it again.
    pub fn claim_push(&self, core: &mut Core, oid: &str) -> crate::Result<bool> {
        if !self.current(core)? {
            return Ok(false);
        }
        let Some(cause) = &self.cause else {
            return Ok(false);
        };
        let Some(mut job) = load(core.conn(), &self.binding)? else {
            return Ok(false);
        };
        let review = job.reviews.remove(&cause.key);
        if review
            .as_ref()
            .is_some_and(|r| !r.approved || r.epoch != self.lease.epoch || r.candidate.oid != oid)
        {
            return Ok(false);
        }
        let now = core.now();
        let mut claimed = false;
        core.write(vec![], |tx| {
            if tx.execute(
                "UPDATE autopilot_work SET phase='push',candidate=?2
                 WHERE request=?1 AND phase='checks' AND candidate IS NULL AND superseded=0",
                params![self.id(), oid],
            )? == 0
            {
                return Ok(());
            }
            if review.is_some() {
                job.save(tx)?;
            }
            claimed = true;
            audit(
                tx,
                self.id(),
                Some(&self.binding.thread),
                "push",
                self.reason(),
                oid,
                now,
            )
        })?;
        Ok(claimed)
    }

    /// A write consumes its phase before the network call. A crash from this point
    /// is uncertain until the next observation proves the outcome.
    pub async fn begin(&self, c: &Commander, phase: &'static str, oid: Option<&str>) -> bool {
        let w = self.clone();
        let oid = oid.map(str::to_owned);
        c.with(move |inner| {
            let core = &mut inner.core;
            if !w.current(core)? {
                return Ok(false);
            }
            let now = core.now();
            core.write(vec![], |tx| {
                tx.execute(
                    "UPDATE autopilot_work SET phase=?2,candidate=coalesce(?3,candidate) WHERE request=?1",
                    params![w.id(), phase, oid],
                )?;
                audit(
                    tx,
                    w.id(),
                    Some(&w.binding.thread),
                    phase,
                    w.reason(),
                    "Started",
                    now,
                )
            })?;
            Ok::<_, crate::Error>(true)
        })
        .await
        .unwrap_or(false)
    }

    fn reason(&self) -> &'static str {
        match self.cause.as_ref().map(|c| c.key.as_str()) {
            Some("base") => "Branch behind the base",
            Some(key) if key.starts_with("check/") => "Failed check",
            Some(_) => "Review feedback",
            None => "Verified the pull request for review",
        }
    }
}

pub(super) fn stage(tx: &Connection, j: &mut Job, now: Millis) -> crate::Result<()> {
    if !j.active || j.paused || j.observed != Some(now) || blocked(tx)? {
        return Ok(());
    }
    let Some(view) = j.view.clone() else { return Ok(()) };
    let Some(lease) = delivery::confirmed(tx, j)? else {
        return Ok(());
    };
    let stale = j
        .reviews
        .iter()
        .filter(|(_, r)| r.epoch != lease.epoch)
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    if !stale.is_empty() {
        j.reviews.retain(|key, _| !stale.contains(key));
        j.decisions.retain(|d| !stale.contains(&d.cause));
        j.due = now;
        return Ok(());
    }
    let b = &j.binding;
    if pending(tx, b)? {
        return Ok(());
    }
    let merge = policy(tx, b.repo.as_str())? && view.merge_allowed && !view.draft && j.state == State::Ready;
    let handoff = j.decisions.is_empty()
        && view.causes.is_empty()
        && view.green
        && !view.conflicts
        && view.behind == 0
        && (view.draft || view.clean && (j.handed.as_ref() != Some(&view.head) || merge));
    if j.pending.is_none() && !handoff {
        return Ok(());
    }
    let request = RequestId(format!("ap-{}", crate::build::random_suffix()));
    if j.pending
        .as_ref()
        .is_some_and(|c| !j.reviews.contains_key(&c.key))
    {
        let (spent, held) = guard::tokens(tx, now)?;
        if spent.saturating_add(held).saturating_add(RESERVE) > guard::TOKENS {
            let reason = "The Construct's daily token limit leaves no room for this fix. Check the budget or wait for tomorrow.";
            j.ask("daily", "limit", reason, now);
            j.state = State::NeedsYou;
            j.summary = "Waiting for the Construct's daily budget".into();
            return Ok(());
        }
        j.decisions.retain(|d| d.cause != "daily");
        tx.execute(
            "INSERT INTO chief_reservations(request,tokens,at) VALUES(?1,?2,?3)",
            params![request.as_str(), RESERVE, now],
        )?;
    }
    let work = Work {
        request,
        binding: b.clone(),
        generation: j.generation.clone(),
        lease,
        started: j.started,
        view,
        cause: j.pending.clone(),
        merge,
    };
    tx.execute(
        "INSERT INTO autopilot_work VALUES(?1,?2,?3,?4,'claimed',NULL,?5,0)",
        params![
            b.repo.as_str(),
            b.number,
            work.id(),
            serde_json::to_string(&work)?,
            now
        ],
    )?;
    j.state = State::Working;
    j.summary = if handoff {
        "Checking review readiness"
    } else {
        "Preparing the next fix"
    }
    .into();
    audit(
        tx,
        work.id(),
        Some(&b.thread),
        "claim",
        work.reason(),
        &j.summary,
        now,
    )
}

pub fn pending(conn: &Connection, b: &Binding) -> crate::Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM autopilot_work WHERE repo=?1 AND number=?2)",
        params![b.repo.as_str(), b.number],
        |r| r.get(0),
    )?)
}

pub(super) struct Claim {
    pub work: Work,
    pub phase: String,
    pub candidate: Option<String>,
}

pub(super) fn next(core: &Core) -> crate::Result<Option<Claim>> {
    let row = core
        .conn()
        .query_row(
            "SELECT work,phase,candidate FROM autopilot_work w WHERE NOT EXISTS (
                SELECT 1 FROM autopilot_delivery d JOIN autopilot a ON d.thread=a.thread
                WHERE a.repo=w.repo AND a.number=w.number AND d.due=0 AND d.active=1 AND d.paused=0
            ) ORDER BY at LIMIT 1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((json, phase, candidate)) = row else {
        return Ok(None);
    };
    Ok(Some(Claim {
        work: serde_json::from_str(&json)?,
        phase,
        candidate,
    }))
}

pub(super) async fn account(c: &Commander, w: &Work, response: &Response) -> crate::Result<bool> {
    let actual = match response {
        Response::Proposal { tokens, run, .. } if run.as_str() == format!("run_autopilot_{}", w.id()) => {
            Some(*tokens)
        }
        Response::Uncertain => None,
        _ => return Ok(false),
    };
    let work = w.clone();
    c.with(move |inner| settle(&mut inner.core, &work, actual)).await
}

pub(super) fn settle(core: &mut Core, work: &Work, actual: Option<u64>) -> crate::Result<bool> {
    let now = core.now();
    let Some(mut j) = load(core.conn(), &work.binding)? else {
        return Ok(false);
    };
    let mut proceed = false;
    core.write(vec![], |tx| {
        if tx.execute(
            "UPDATE chief_reservations SET released=1 WHERE request=?1 AND released=0",
            [work.id()],
        )? == 0
        {
            return Ok(());
        }
        let amount = actual.unwrap_or(RESERVE).min(i64::MAX as u64);
        tx.execute(
            "INSERT OR IGNORE INTO chief_usage(run,thread,tokens,at) VALUES(?1,?2,?3,?4)",
            params![
                format!("run_autopilot_{}", work.id()),
                work.binding.thread.as_str(),
                amount,
                now
            ],
        )?;
        j.turns = j.turns.saturating_add(1);
        j.spent = j.spent.saturating_add(amount);
        if let Some(cause) = &work.cause {
            let n = j.attempts.entry(cause.key.clone()).or_default();
            *n = n.saturating_add(1);
        }
        let (spent, held) = guard::tokens(tx, now)?;
        proceed =
            actual.is_some() && j.spent <= j.limits.tokens && spent.saturating_add(held) <= guard::TOKENS;
        tx.execute(
            "UPDATE autopilot_work SET phase='accounted' WHERE request=?1",
            [work.id()],
        )?;
        j.save(tx)?;
        audit(
            tx,
            work.id(),
            Some(&work.binding.thread),
            "usage",
            work.reason(),
            &format!(
                "{amount} tokens{}",
                if actual.is_some() {
                    ""
                } else {
                    " reserved, usage unknown"
                }
            ),
            now,
        )
    })?;
    Ok(proceed)
}
