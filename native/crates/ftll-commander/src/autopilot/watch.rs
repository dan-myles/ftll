//! One reader for all jobs. The indexed due time survives a restart. An event, control
//! or decision changes the revision, so a slow GitHub response cannot undo it.

use std::sync::Weak;
use std::time::Duration;

use crate::repos::github::Class;
use futures_util::{StreamExt, stream};
use rusqlite::{Connection, OptionalExtension, params};

use super::observe::{self, Read};
use super::{Binding, Commander, Core, Job, Millis, Observation, State, ThreadId, audit, blocked, changed};

const MINUTE: Millis = 60_000;

/// An unlink also cancels a proposal that has never been enabled. A later link
/// with the same URL must never inherit a previous owner's approval.
pub(crate) fn linked_changed(core: &mut Core, thread: &ThreadId) -> crate::Result<()> {
    let rows = {
        let mut stmt=core.conn().prepare("SELECT job FROM autopilot a WHERE thread=?1 AND
            (active=1 OR EXISTS(SELECT 1 FROM autopilot_questions q WHERE q.repo=a.repo AND q.number=a.number))")?;
        stmt.query_map([thread.as_str()], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if rows.is_empty() {
        return Ok(());
    }
    let now = core.now();
    let current = Binding::resolve(core, thread).ok();
    for json in rows {
        let mut job: Job = serde_json::from_str(&json)?;
        if current.as_ref() == Some(&job.binding) {
            wake(core, thread);
        } else {
            job.stop("The thread or pull request changed");
            core.write(vec![], |tx| {
                job.save(tx)?;
                audit(
                    tx,
                    &job.generation,
                    Some(thread),
                    "off",
                    "Linked pull request changed",
                    &job.summary,
                    now,
                )
            })?;
            changed(core);
        }
    }
    Ok(())
}

pub(crate) fn wake(core: &Core, thread: &ThreadId) {
    let updated = core.conn().execute(
        "UPDATE autopilot SET due=?1, revision=revision+1
        WHERE thread=?2 AND active=1 AND due IS NOT NULL",
        params![core.now(), thread.as_str()],
    );
    match updated {
        Ok(0) => (),
        Ok(_) => {
            // An incoming branch or PR event invalidates a proposal. After a push
            // starts, let its read-back reconcile the new head instead.
            if let Err(error) = core.conn().execute(
                "UPDATE autopilot_work SET superseded=1 WHERE phase IN ('claimed','propose','accounted','checks')
                 AND EXISTS (SELECT 1 FROM autopilot a WHERE a.repo=autopilot_work.repo
                   AND a.number=autopilot_work.number AND a.thread=?1)",
                [thread.as_str()],
            ) {
                tracing::warn!(%error, "could not invalidate an old proposal");
            }
            core.hub_signal().bump()
        }
        Err(error) => tracing::warn!(%error,"could not schedule an earlier Autopilot read"),
    }
}

pub(crate) fn reschedule(tx: &Connection, now: Millis) -> crate::Result<()> {
    super::delivery::sync(tx)?;
    tx.execute(
        "UPDATE autopilot SET due=?1, revision=revision+1 WHERE active=1 AND due IS NOT NULL",
        [now],
    )?;
    Ok(())
}

struct Due {
    binding: Binding,
    revision: i64,
    started: Millis,
    wake: bool,
}

enum Next {
    Sleep(Millis),
    Read(Vec<Due>),
}

fn next(core: &Core) -> crate::Result<Next> {
    let conn = core.conn();
    let due: Option<Millis> = conn.query_row(
        "SELECT min(due) FROM autopilot a WHERE active=1 AND NOT EXISTS
            (SELECT 1 FROM autopilot_work w WHERE w.repo=a.repo AND w.number=a.number)",
        [],
        |r| r.get(0),
    )?;
    let Some(due) = due else {
        return Ok(Next::Sleep(10 * MINUTE));
    };
    if blocked(conn)? {
        return Ok(Next::Sleep(10 * MINUTE));
    }
    let wait = due.saturating_sub(core.now());
    if wait > 0 {
        return Ok(Next::Sleep(wait.min(10 * MINUTE)));
    }
    let mut stmt = conn.prepare(
        "SELECT job,revision,due FROM autopilot a WHERE active=1 AND due<=?1 AND NOT EXISTS
            (SELECT 1 FROM autopilot_work w WHERE w.repo=a.repo AND w.number=a.number)
            ORDER BY due LIMIT 25",
    )?;
    let mut rows = stmt.query([core.now()])?;
    let mut reads = Vec::new();
    while let Some(row) = rows.next()? {
        let job: Job = serde_json::from_str(&row.get::<_, String>(0)?)?;
        let due: Millis = row.get(2)?;
        // The SQL deadline moves independently of the saved job on an event.
        // An answer, resume or completed action also requests an immediate read.
        let wake = job.sweep != Some(due) || job.awaiting.is_some() || job.errors > 0;
        reads.push(Due {
            binding: job.binding,
            revision: row.get(1)?,
            started: job.started,
            wake,
        });
    }
    Ok(Next::Read(reads))
}

pub(crate) async fn drive(commander: Weak<Commander>) {
    let Some(mut changes) = commander.upgrade().map(|c| c.hub_signal().subscribe()) else {
        return;
    };
    while let Some(c) = commander.upgrade() {
        let wait = match c.read(next).await {
            Ok(Next::Sleep(wait)) => wait,
            Ok(Next::Read(reads)) => {
                let owner = &c;
                let mut results = stream::iter(reads)
                    .map(|due| async move {
                        let Due {
                            binding,
                            revision,
                            started,
                            wake,
                        } = due;
                        let target = binding.clone();
                        let current = owner
                            .read(move |core| Binding::resolve(core, &target.thread).ok() == Some(target))
                            .await;
                        let result = if current {
                            Some(
                                observe::read(&owner.repos().github, &binding, started, Class::Watch, wake)
                                    .await,
                            )
                        } else {
                            None
                        };
                        let scale = owner.repos().github.interval_scale();
                        owner
                            .with(move |inner| finish(&mut inner.core, &binding, revision, result, scale))
                            .await
                    })
                    .buffer_unordered(25);
                let mut failed = false;
                while let Some(result) = results.next().await {
                    if let Err(error) = result {
                        tracing::warn!(%error,"could not save an Autopilot observation");
                        failed = true;
                    }
                }
                if !failed {
                    continue;
                }
                MINUTE
            }
            Err(error) => {
                tracing::warn!(%error,"could not schedule an Autopilot observation");
                MINUTE
            }
        };
        drop(c);
        tokio::select! {
            _=tokio::time::sleep(Duration::from_millis(wait as u64))=>{},
            result=changes.changed()=>if result.is_err(){return},
        }
    }
}

fn finish(
    core: &mut Core,
    b: &Binding,
    revision: i64,
    result: Option<Read>,
    scale: Millis,
) -> crate::Result<()> {
    let conn = core.conn();
    let json: Option<String> = conn
        .query_row(
            "SELECT job FROM autopilot WHERE repo=?1 AND number=?2
        AND active=1 AND revision=?3 AND due IS NOT NULL",
            params![b.repo.as_str(), b.number, revision],
            |r| r.get(0),
        )
        .optional()?;
    let Some(json) = json else { return Ok(()) };
    if blocked(conn)? {
        return Ok(());
    }
    let mut job: Job = serde_json::from_str(&json)?;
    let now = core.now();
    let previous = (job.state, job.summary.clone(), job.observed);
    let complete = matches!(result, Some(Read::Open(_)));
    if let Some(result) = result
        && Binding::resolve(core, &b.thread).as_ref() == Ok(b)
    {
        let limited = matches!(result, Read::Limited(_));
        job.record(result, now);
        if !limited && job.active && job.due > now {
            job.due = now + (job.due - now) * scale;
        }
    } else {
        job.stop("The thread or pull request changed");
    }
    let complete = complete && job.active && job.errors == 0 && job.observed == Some(now);
    job.sweep = complete.then_some(job.due);
    let mut difference = false;
    core.write(vec![], |tx| {
        if complete {
            super::ledger::stage(tx, &mut job, now)?;
        }
        difference = previous != (job.state, job.summary.clone(), job.observed);
        job.save(tx)?;
        if difference {
            audit(
                tx,
                &format!("{}/{}", job.generation, revision),
                Some(&b.thread),
                "observe",
                &format!("Checked {} #{}", b.repo.short(), b.number),
                &job.summary,
                now,
            )?;
        }
        Ok(())
    })?;
    if difference {
        changed(core)
    }
    Ok(())
}

impl Job {
    fn record(&mut self, result: Read, now: Millis) {
        self.pending = None;
        match result {
            Read::Closed => self.stop("The pull request closed"),
            Read::Limited(until) => {
                self.due = until.max(now + MINUTE);
                self.state = State::Waiting;
                self.summary = "Waiting for GitHub’s rate limit to reset".into();
            }
            Read::Incomplete => {
                self.errors = self.errors.saturating_add(1);
                self.interval = (MINUTE << self.errors.saturating_sub(1).min(4)).min(15 * MINUTE);
                self.due = now + self.interval;
                self.summary = "GitHub did not confirm the branch, checks and reviews".into();
                self.state = State::Waiting;
                if self.errors >= 3 {
                    let reason = "Three reads were incomplete. Check repository access and the linked branches before continuing.";
                    self.ask("read", "incomplete", reason, now);
                    self.state = State::NeedsYou;
                }
            }
            Read::Open(view) => {
                if let Some(oid) = &self.awaiting
                    && view.head != *oid
                {
                    self.record(Read::Incomplete, now);
                    return;
                }
                self.awaiting = None;
                self.errors = 0;
                self.observed = Some(now);
                self.interval = if view.pending_checks || view.updated.is_none_or(|at| at > now - 30 * MINUTE)
                {
                    MINUTE
                } else {
                    5 * MINUTE
                };
                self.due = now + self.interval;
                self.scope.get_or_insert_with(|| view.files.clone());
                self.choose(&view, now);
                self.view = Some(view);
            }
        }
    }

    fn choose(&mut self, view: &Observation, now: Millis) {
        if self.view.as_ref() != Some(view) {
            self.decisions.retain(|d| !self.reviews.contains_key(&d.cause));
            self.reviews.clear();
            self.failed.retain(|key, _| {
                view.causes.iter().any(|c| {
                    &c.key == key
                        && self
                            .view
                            .as_ref()
                            .is_some_and(|prev| prev.head == view.head && prev.causes.contains(c))
                })
            });
        }
        self.decisions.retain(|d| match d.cause.as_str() {
            "daily" => !view.causes.is_empty(),
            "uncertain" => true,
            "handoff" | "checkout" => d.evidence == view.head,
            "checks" => view.checks == 0 && d.evidence == view.head,
            "budget" => self.turns >= 6 || self.spent.saturating_add(50_000) > self.limits.tokens,
            _ => view
                .causes
                .iter()
                .any(|c| c.key == d.cause && c.evidence == d.evidence),
        });
        if self
            .decisions
            .iter()
            .any(|d| matches!(d.cause.as_str(), "handoff" | "uncertain" | "checkout"))
        {
            self.state = State::NeedsYou;
            self.summary = "Check the last action in Construct".into();
            return;
        }
        let exhausted = self.turns >= 6 || self.spent.saturating_add(50_000) > self.limits.tokens;
        for c in &view.causes {
            if let Some(review) = self.reviews.get(&c.key) {
                if review.approved && self.pending.is_none() {
                    self.pending = Some(c.clone());
                }
                continue;
            }
            if c.ask {
                let reason = if c.key.starts_with("check/") {
                    "GitHub needs a person to review this check. No access was granted."
                } else if c.summary.to_ascii_lowercase().contains("workflow") {
                    "The review asks for a workflow change. Inspect the checks and make any CI edits yourself before asking Autopilot to check again."
                } else if ["secret", "access", "permission", "token"]
                    .iter()
                    .any(|word| c.summary.to_ascii_lowercase().contains(word))
                {
                    "The review concerns access or credentials. Handle access separately. Autopilot cannot grant it or supply a secret."
                } else {
                    "The review needs your judgment. Respond on the pull request so the agent can check the new feedback."
                };
                self.ask(&c.key, &c.evidence, reason, now);
            } else if self.attempts.get(&c.key).copied().unwrap_or_default() >= self.limits.attempts {
                let reason = "The same problem reached its attempt limit. Inspect the last result before changing the limit.";
                self.ask(&c.key, &c.evidence, reason, now);
            } else if exhausted {
                self.ask(
                    "budget",
                    "limit",
                    "This pull request has no room for another turn. Review the spend and remaining work.",
                    now,
                );
            } else if self.pending.is_none() && !self.decisions.iter().any(|d| d.cause == c.key) {
                self.pending = Some(c.clone());
            }
        }
        if view.checks == 0 && view.causes.is_empty() {
            self.ask(
                "checks",
                &view.head,
                "No checks reported. Verify the change by hand before review.",
                now,
            );
        }
        self.state = if !self.decisions.is_empty() {
            State::NeedsYou
        } else {
            State::Waiting
        };
        self.summary = if self.pending.is_some() {
            "Waiting for the thread to take the next fix"
        } else if !self.decisions.is_empty() {
            "Review the open decisions in Construct"
        } else if view.green && view.clean && !view.draft && view.causes.is_empty() {
            self.state = State::Ready;
            "Ready for review"
        } else if view.green {
            "Waiting for GitHub to confirm review readiness"
        } else {
            "Waiting on CI"
        }
        .into();
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
