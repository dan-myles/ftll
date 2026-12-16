//! The watcher persists a claim. This worker executes it outside the core lock.
//! Every outward step checks both the local lease and fresh host evidence.

use super::*;
use crate::repos::{self, carry, github::Class, mirror::git};
use candidate::Index;
use ftll_protocol::autopilot::{Activity, Response, Step};
use ftll_protocol::hub::outbox::{Level, Notice, NoticeId};
use ledger::{Claim, Work};
use serde_json::{Value, json};
use std::sync::Weak;
use std::time::Duration;

const UNKNOWN: &str = "GitHub did not confirm the last action. Check the pull request before trying again.";
const BILL: &str =
    "Usage is missing or the token limit was reached. Check the Construct's audit log before another turn.";
const REWRITE: &str = "This branch needs a personal-branch declaration, a matching author and a private FTLL worktree before Autopilot can rebase it.";
const CHECKOUT: &str = "The pull request moved but the local checkout did not. Check the branch and local edits before continuing.";

pub(super) enum Outcome {
    Later,
    Check,
    Ask(&'static str),
    Review(candidate::Candidate),
    Failed(String),
    Hold(&'static str),
    Published(String, String),
    Ready,
    Merged,
}
type StepResult<T> = std::result::Result<T, Outcome>;
impl From<&'static str> for Outcome {
    fn from(reason: &'static str) -> Self {
        Self::Ask(reason)
    }
}

async fn fresh(c: &Commander, w: &Work) -> StepResult<Observation> {
    if !w.check(c).await {
        return Err(Outcome::Later);
    }
    match observe::read(&c.repos().github, &w.binding, w.started, Class::Action, false).await {
        observe::Read::Open(v) if w.check(c).await => Ok(v),
        observe::Read::Closed => Err(Outcome::Check),
        _ => Err(Outcome::Later),
    }
}

async fn same(c: &Commander, w: &Work) -> StepResult<()> {
    if fresh(c, w).await? != w.view {
        return Err(Outcome::Check);
    }
    Ok(())
}

impl Work {
    async fn mutate(&self, c: &Commander, phase: &'static str, query: &str, input: Value) -> StepResult<()> {
        if !self.begin(c, phase, None).await {
            return Err(Outcome::Later);
        }
        // A read after the call, including on a lost response, establishes the result.
        let _ = c
            .repos()
            .github
            .graphql_for(Class::Action, query, json!({"input":input}))
            .await;
        Ok(())
    }

    async fn exclusive(&self, c: &Commander) -> bool {
        let b = self.binding.clone();
        c.read(move |core| {
            core.shell_snapshot().is_ok_and(|snapshot| {
                !snapshot.threads.into_iter().any(|t| {
                    t.id != b.thread
                        && t.project == b.project
                        && t.pr
                            .as_ref()
                            .is_some_and(|pr| pr.head == b.branch && pr.state.is_open())
                })
            })
        })
        .await
    }

    async fn verify(&self, c: &Arc<Commander>, rewrite: bool) -> StepResult<()> {
        let step = Step::Verify {
            lease: self.lease.clone(),
            head: self.view.head.clone(),
            rewrite,
        };
        let request = RequestId(format!("{}-verify", self.id()));
        match delivery::send(c, &self.binding.machine, request, step).await {
            Ok(Response::Verified) => Ok(()),
            Ok(Response::Refused { .. }) if rewrite => Err(Outcome::Ask(REWRITE)),
            Ok(Response::Refused { .. }) => Err(Outcome::Ask(
                "Check the machine's current branch, local edits and project trust.",
            )),
            _ => Err(Outcome::Later),
        }
    }

    async fn receipt(&self, c: &Arc<Commander>) -> Response {
        let step = Step::Receipt {
            lease: self.lease.clone(),
        };
        delivery::send(c, &self.binding.machine, self.request.clone(), step)
            .await
            .unwrap_or(Response::Uncertain)
    }

    async fn proposal(&self, c: &Arc<Commander>, brief: String) -> StepResult<String> {
        if !c.is_online(&self.binding.machine) || !self.begin(c, "propose", None).await {
            return Err(Outcome::Later);
        }
        let step = Step::Propose {
            lease: self.lease.clone(),
            head: self.view.head.clone(),
            brief,
        };
        let result = delivery::send(c, &self.binding.machine, self.request.clone(), step).await;
        let reply = match result {
            Ok(Response::Busy) => return Err(Outcome::Later),
            Ok(Response::Refused { .. }) => {
                return Err(Outcome::Ask(
                    "Check the managed checkout, project trust and whether the agent supports isolated turns.",
                ));
            }
            Ok(answer) => answer,
            Err(_) => self.receipt(c).await,
        };
        if reply == Response::Busy {
            return Err(Outcome::Later);
        }
        let proceed = ledger::account(c, self, &reply)
            .await
            .map_err(|_| Outcome::Hold(BILL))?;
        match reply {
            Response::Proposal { patch, .. } if proceed => {
                if self.check(c).await {
                    patch.ok_or(Outcome::Ask(
                        "The agent stopped without a verified fix. Review the turn in its thread.",
                    ))
                } else {
                    Err(Outcome::Later)
                }
            }
            _ => Err(Outcome::Hold(BILL)),
        }
    }

    async fn fix(&self, c: &Arc<Commander>, cause: &Cause) -> StepResult<Outcome> {
        let b = &self.binding;
        let v = &self.view;
        let key = b.clone();
        let j = c
            .read(move |core| load(core.conn(), &key))
            .await
            .ok()
            .flatten()
            .ok_or(Outcome::Later)?;
        let rewrite = cause.key == "base";
        if rewrite && (!j.personal || !v.author_owned || !self.exclusive(c).await) {
            return Err(Outcome::Ask(REWRITE));
        }
        if !c.is_online(&b.machine) {
            return Err(Outcome::Later);
        }
        let (key, url) = repos::checkout(c, &b.machine, b.project.clone())
            .await
            .map_err(|_| Outcome::Later)?;
        if key != b.repo {
            return Err(Outcome::Check);
        }
        let mirrors = &c.repos().mirrors;
        mirrors.fetch(&key, &url).await.map_err(|_| {
            Outcome::Ask("The Construct could not fetch the pull request. Check repository access.")
        })?;
        let path = mirrors.path(&key);
        let reference = format!("refs/heads/{}", b.branch);
        let base = format!("refs/heads/{}", b.base);
        let tip = async |name: String| {
            git(&path, &["rev-parse", "--verify", &name])
                .await
                .map(|s| s.trim().to_owned())
                .ok()
        };
        if tip(reference.clone()).await.as_ref() != Some(&v.head)
            || tip(base.clone()).await.as_ref() != Some(&v.base)
        {
            mirrors.refresh(&key, &url).await.map_err(|_| Outcome::Later)?;
            if tip(reference.clone()).await.as_ref() != Some(&v.head)
                || tip(base.clone()).await.as_ref() != Some(&v.base)
            {
                return Err(Outcome::Later);
            }
        }
        let index = Index::new(path.clone()).await?;
        let candidate = if let Some(review) = j.reviews.get(&cause.key) {
            if !review.approved || review.epoch != self.lease.epoch || review.candidate.rewrite != rewrite {
                return Err(Outcome::Check);
            }
            let start = if rewrite { &v.base } else { &v.head };
            index.check(&j, start, &review.candidate.oid).await?;
            review.candidate.clone()
        } else {
            let brief = index.brief(&j, v, cause).await?;
            if rewrite {
                self.verify(c, true).await?;
            }
            same(c, self).await?;
            let patch = self.proposal(c, brief).await?;
            let candidate = index.prepare(&j, v, cause, &patch).await?;
            if candidate.workflow || candidate.large() {
                let start = if rewrite { &v.base } else { &v.head };
                index.diff(start, &candidate.oid).await?;
                same(c, self).await?;
                return Ok(Outcome::Review(candidate));
            }
            candidate
        };
        let oid = &candidate.oid;
        self.verify(c, candidate.rewrite).await?;
        same(c, self).await?;
        if !self.begin(c, "checks", None).await {
            return Err(Outcome::Later);
        }
        carry::candidate(c, &b.machine, &key, &url, oid)
            .await
            .map_err(|_| Outcome::Ask("The machine could not receive the candidate for checks."))?;
        if !self.check(c).await {
            return Err(Outcome::Later);
        }
        let step = Step::Check {
            lease: self.lease.clone(),
            head: v.head.clone(),
            candidate: oid.clone(),
        };
        let request = RequestId(format!("{}-checks", self.id()));
        match delivery::send(c, &b.machine, request, step).await {
            Ok(Response::Checked) => (),
            Ok(Response::Failed { check }) => return Ok(Outcome::Failed(check)),
            _ => {
                return Err(Outcome::Ask(
                    "The machine could not confirm trusted checks and hooks. Inspect the project and checkout.",
                ));
            }
        }
        self.verify(c, candidate.rewrite).await?;
        let held = mirrors.state(&key).lock_owned().await;
        if tip(reference).await.as_ref() != Some(&v.head) || tip(base).await.as_ref() != Some(&v.base) {
            return Err(Outcome::Check);
        }
        let ancestor = if candidate.rewrite { &v.base } else { &v.head };
        git(&path, &["merge-base", "--is-ancestor", ancestor, oid])
            .await
            .map_err(|_| Outcome::Hold(UNKNOWN))?;
        same(c, self).await?;
        if candidate.rewrite && !self.exclusive(c).await {
            return Err(Outcome::Ask(REWRITE));
        }
        let claim = self.clone();
        let reviewed = oid.clone();
        if !c
            .with(move |inner| claim.claim_push(&mut inner.core, &reviewed))
            .await
            .unwrap_or(false)
        {
            return Err(Outcome::Later);
        }
        let pushed = carry::push_pinned(&path, &key, &url, &b.branch, &v.head, oid).await;
        drop(held);
        if pushed.is_err() {
            let current = fresh(c, self).await.map_err(|_| Outcome::Hold(UNKNOWN))?;
            if current.head != *oid {
                return Err(Outcome::Hold(
                    "The push lease failed or the branch moved. Inspect the remote head before trying again.",
                ));
            }
        }
        self.update(c, oid).await?;
        self.respond(c, cause, oid).await?;
        Ok(Outcome::Published(oid.clone(), candidate.summary))
    }

    async fn update(&self, c: &Arc<Commander>, oid: &str) -> StepResult<()> {
        let b = &self.binding;
        if !self.begin(c, "update", Some(oid)).await {
            return Err(Outcome::Hold(CHECKOUT));
        }
        let branch = ftll_protocol::repos::FetchRef::Branch(b.branch.clone());
        let received = carry::fetch(c, &b.machine, b.project.clone(), branch, false).await;
        if received.as_deref() != Ok(oid) || !self.check(c).await {
            return Err(Outcome::Hold(CHECKOUT));
        }
        let step = Step::Update {
            lease: self.lease.clone(),
            head: self.view.head.clone(),
            candidate: oid.into(),
        };
        let request = RequestId(format!("{}-update", self.id()));
        match delivery::send(c, &b.machine, request, step).await {
            Ok(Response::Updated) => Ok(()),
            _ => Err(Outcome::Hold(CHECKOUT)),
        }
    }

    async fn respond(&self, c: &Commander, cause: &Cause, oid: &str) -> StepResult<()> {
        let thread = cause.key.strip_prefix("review/");
        if thread.is_none() && !cause.key.starts_with("comment/") {
            return Ok(());
        }
        let before = fresh(c, self).await.map_err(|_| Outcome::Hold(UNKNOWN))?;
        if before.head != oid || before.base != self.view.base || !before.causes.contains(cause) {
            return Err(Outcome::Hold(UNKNOWN));
        }
        let body = format!(
            "Updated in {oid}. Local checks passed.\n\n<!-- ftll-autopilot:{} -->",
            cause.evidence
        );
        let id = &self.view.id;
        if let Some(thread) = thread {
            self.mutate(
                c,
                "reply",
                REPLY,
                json!({"pullRequestReviewThreadId":thread,"body":body}),
            )
            .await?;
            let after = fresh(c, self).await.map_err(|_| Outcome::Hold(UNKNOWN))?;
            if after.head != oid
                || after.base != self.view.base
                || after.last_reply.get(&cause.key) != Some(&cause.evidence)
            {
                return Err(Outcome::Hold(UNKNOWN));
            }
            self.mutate(c, "resolve", RESOLVE, json!({"threadId":thread}))
                .await?;
        } else {
            self.mutate(c, "comment", COMMENT, json!({"subjectId":id,"body":body}))
                .await?;
        }
        let confirmed = fresh(c, self).await.map_err(|_| Outcome::Hold(UNKNOWN))?;
        if confirmed.head != oid || confirmed.causes.iter().any(|other| other.key == cause.key) {
            return Err(Outcome::Hold(UNKNOWN));
        }
        Ok(())
    }

    async fn handoff(&self, c: &Commander) -> StepResult<Outcome> {
        same(c, self).await?;
        let v = &self.view;
        if v.draft {
            self.mutate(c, "ready", READY, json!({"pullRequestId":v.id}))
                .await?;
            let confirmed = fresh(c, self).await.map_err(|_| Outcome::Hold(UNKNOWN))?;
            if confirmed.draft {
                return Err(Outcome::Hold(UNKNOWN));
            }
            return Ok(Outcome::Check);
        }
        if self.merge && v.merge_allowed {
            self.mutate(
                c,
                "merge",
                MERGE,
                json!({"pullRequestId":v.id,"expectedHeadOid":v.head}),
            )
            .await?;
            if observe::merged(&c.repos().github, &self.binding, v).await {
                return Ok(Outcome::Merged);
            }
            return Err(Outcome::Hold(
                "GitHub did not confirm a protected merge. Review the pull request and its merge rules.",
            ));
        }
        Ok(Outcome::Ready)
    }
}

const READY: &str = "mutation($input:MarkPullRequestReadyForReviewInput!){markPullRequestReadyForReview(input:$input){pullRequest{id isDraft}}}";
const MERGE: &str =
    "mutation($input:MergePullRequestInput!){mergePullRequest(input:$input){pullRequest{id merged}}}";
const REPLY: &str = "mutation($input:AddPullRequestReviewThreadReplyInput!){addPullRequestReviewThreadReply(input:$input){comment{id}}}";
const COMMENT: &str = "mutation($input:AddCommentInput!){addComment(input:$input){clientMutationId}}";
const RESOLVE: &str =
    "mutation($input:ResolveReviewThreadInput!){resolveReviewThread(input:$input){thread{id isResolved}}}";

pub(super) fn finish(core: &mut Core, w: &Work, result: Outcome) -> crate::Result<()> {
    let b = &w.binding;
    let now = core.now();
    let Some(mut j) = load(core.conn(), b)? else {
        return Ok(());
    };
    let current = w.current(core)?;
    let mut detail = String::from("The binding changed. Discarded the old work.");
    let mut event = None;
    let (pushed, phase): (Option<String>, String) = core.conn().query_row(
        "SELECT candidate,phase FROM autopilot_work WHERE request=?1",
        [w.id()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if phase == "propose" && matches!(result, Outcome::Hold(BILL)) {
        // If accounting failed, leave the durable claim for receipt recovery.
        ledger::settle(core, w, None)?;
        j = load(core.conn(), b)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    }
    // A pause can race the host's acknowledgment. Preserve an uncertain write
    // on this PR, even when its old generation can no longer do work.
    let interrupted =
        !current && j.active && j.binding == *b && (pushed.is_some() || matches!(result, Outcome::Hold(_)));
    if interrupted {
        let reason = match &result {
            Outcome::Hold(reason) => *reason,
            _ if pushed.is_some() => CHECKOUT,
            _ => UNKNOWN,
        };
        j.ask("uncertain", pushed.as_ref().unwrap_or(&w.view.head), reason, now);
        j.summary = reason.into();
        j.state = State::NeedsYou;
        detail = reason.into();
    }
    if current {
        j.due = now;
        j.pending = None;
        j.state = State::Waiting;
        if let Some(cause) = &w.cause
            && !matches!(result, Outcome::Later | Outcome::Check)
        {
            j.reviews.remove(&cause.key);
        }
        detail = match result {
            Outcome::Review(candidate) => {
                let cause = w.cause.as_ref().ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                let why = if candidate.workflow {
                    "The fix changes a workflow. Only you can decide which checks this repository runs."
                } else {
                    "The automatic limits are 8 files, 400 changed lines and 200 deletions."
                };
                let reason = format!(
                    "{why} Commit {} changes {} files and {} lines, including {} deletions.",
                    candidate.oid, candidate.files, candidate.lines, candidate.deleted
                );
                j.ask(&cause.key, &cause.evidence, &reason, now);
                j.reviews.insert(
                    cause.key.clone(),
                    candidate::Review {
                        candidate,
                        epoch: w.lease.epoch,
                        approved: false,
                    },
                );
                j.state = State::NeedsYou;
                reason
            }
            Outcome::Failed(check) => {
                if let Some(cause) = &w.cause {
                    j.failed.insert(cause.key.clone(), check.clone());
                }
                format!("Local check failed ({check}). Discarded the candidate.")
            }
            Outcome::Later => {
                j.due = now + 60_000;
                "Waiting for the machine or GitHub".into()
            }
            Outcome::Check => "Checking the pull request again".into(),
            Outcome::Ask(reason) => {
                if let Some(cause) = &w.cause {
                    j.ask(&cause.key, &cause.evidence, reason, now);
                } else {
                    j.ask("handoff", &w.view.head, reason, now)
                }
                j.state = State::NeedsYou;
                reason.into()
            }
            Outcome::Hold(reason) => {
                j.ask(
                    "uncertain",
                    pushed.as_deref().unwrap_or(&w.view.head),
                    reason,
                    now,
                );
                j.state = State::NeedsYou;
                reason.into()
            }
            Outcome::Published(oid, summary) => {
                j.awaiting = Some(oid.clone());
                j.history.push(Activity {
                    at: now,
                    summary: summary.clone(),
                    commit: Some(oid),
                });
                format!("{summary}. Checking the new head.")
            }
            Outcome::Ready => {
                j.handed = Some(w.view.head.clone());
                j.due = now + 10 * 60_000;
                j.state = State::Ready;
                let changes = j
                    .history
                    .iter()
                    .rev()
                    .take(6)
                    .map(|item| item.summary.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let body = format!(
                    "{} checks passed. The branch is current.\n{changes}\nhttps://{}/pull/{}",
                    w.view.passed, b.repo, b.number
                );
                event = Some((format!("PR #{} is ready for review", b.number), body));
                "Ready for review".into()
            }
            Outcome::Merged => {
                j.stop("Merged through GitHub");
                "Merged through GitHub".into()
            }
        };
        j.summary = detail.clone();
    }
    // The digest belongs to the source thread, even if the Construct's own
    // conversation has never started. One notice per repository, PR and head.
    let mut digest = None;
    let mut events = vec![];
    if let Some((title, body)) = event {
        use sha2::{Digest, Sha256};
        let origin = format!("{}:{}:{}", b.repo, b.number, w.view.head);
        let id = NoticeId(format!("ap-ready-{:x}", Sha256::digest(origin.as_bytes())));
        if crate::hub::outbox::load(core.conn(), &id)?.is_none() {
            let notice = Notice {
                id,
                project: b.project.clone(),
                thread: b.thread.clone(),
                machine: b.machine.clone(),
                level: Level::Digest,
                title,
                body,
                options: vec![],
                decision_card: None,
                recommended: None,
                dedupe: None,
                repeats: 0,
                at: now,
                answer: None,
                answered_at: None,
            };
            events.push(ftll_protocol::Event::Queue(ftll_protocol::queue::Event::Notice {
                notice: Box::new(notice.clone()),
            }));
            digest = Some(notice);
        }
    }
    core.write(events, |tx| {
        if tx.execute("DELETE FROM autopilot_work WHERE request=?1", [w.id()])? == 0 {
            return Ok(());
        }
        tx.execute(
            "UPDATE chief_reservations SET released=1 WHERE request=?1",
            [w.id()],
        )?;
        if let Some(notice) = &digest {
            crate::hub::outbox::insert(tx, notice, notice.id.as_str())?;
            crate::captain::inbox::insert(
                tx,
                &ftll_protocol::captain::CaptainId(crate::chief::ID.into()),
                ftll_protocol::hub::InboxKind::ThreadCompleted,
                Some(&b.thread),
                Some(&b.machine),
                &notice.title,
                &notice.body,
                notice.id.as_str(),
                now,
            )?;
        }
        if current || interrupted {
            j.save(tx)?;
        }
        audit(
            tx,
            w.id(),
            Some(&b.thread),
            "finish",
            "Reconciled the last Autopilot action",
            &detail,
            now,
        )
    })?;
    changed(core);
    Ok(())
}

async fn execute(c: &Arc<Commander>, claim: &Claim) -> StepResult<Outcome> {
    let w = &claim.work;
    if claim.phase != "claimed" {
        // No writes on recovery. Reconcile a known pushed head, otherwise ask
        // rather than guessing which calls the other side accepted.
        if claim.phase == "propose" {
            let response = w.receipt(c).await;
            if response == Response::Busy {
                return Ok(Outcome::Later);
            }
            ledger::account(c, w, &response)
                .await
                .map_err(|_| Outcome::Hold(BILL))?;
            return Ok(Outcome::Hold(
                "The proposal was interrupted. Check its recorded usage before retrying.",
            ));
        }
        if !w.check(c).await {
            return Ok(
                if matches!(
                    claim.phase.as_str(),
                    "ready" | "merge" | "reply" | "resolve" | "comment" | "push" | "update"
                ) {
                    Outcome::Hold(UNKNOWN)
                } else {
                    Outcome::Later
                },
            );
        }
        if claim.phase == "merge" && observe::merged(&c.repos().github, &w.binding, &w.view).await {
            return Ok(Outcome::Merged);
        }
        if let Ok(view) = fresh(c, w).await {
            if claim.phase == "ready" && !view.draft && view.head == w.view.head {
                return Ok(Outcome::Check);
            }
            if claim.candidate.as_ref() == Some(&view.head) {
                if let Some(cause) = &w.cause
                    && matches!(claim.phase.as_str(), "resolve" | "comment")
                    && !view.causes.iter().any(|item| item.key == cause.key)
                {
                    return Ok(Outcome::Published(view.head, "Addressed review feedback".into()));
                }
                return Ok(Outcome::Hold(CHECKOUT));
            }
        }
        return Ok(Outcome::Hold(UNKNOWN));
    }
    if !w.check(c).await {
        return Ok(Outcome::Later);
    }
    match &w.cause {
        Some(cause) => w.fix(c, cause).await,
        None => w.handoff(c).await,
    }
}

pub(crate) async fn run_work(weak: Weak<Commander>) {
    let Some(mut signal) = weak.upgrade().map(|c| c.hub_signal().subscribe()) else {
        return;
    };
    while let Some(c) = weak.upgrade() {
        match c.read(ledger::next).await {
            Ok(Some(claim)) => {
                let outcome = execute(&c, &claim).await.unwrap_or_else(|e| e);
                if let Err(error) = c
                    .with(move |inner| finish(&mut inner.core, &claim.work, outcome))
                    .await
                {
                    tracing::warn!(%error,"could not settle Autopilot work");
                } else {
                    continue;
                }
            }
            Err(error) => tracing::warn!(%error,"could not load Autopilot work"),
            Ok(None) => (),
        }
        drop(c);
        tokio::select! {
            _=tokio::time::sleep(Duration::from_secs(60))=>{},
            result=signal.changed()=>if result.is_err(){return},
        }
    }
}
