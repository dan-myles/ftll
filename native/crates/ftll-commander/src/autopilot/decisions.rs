//! An answer can opt in, request a new observation or authorize one reviewed commit.
//! Neither the question nor its answer contains an executable command.

use ftll_protocol::captain::CaptainId;
use ftll_protocol::hub::InboxKind;
use ftll_protocol::queue::{self, Answer, Entry, Kind};
use ftll_protocol::{Event, autopilot as ap};

use super::{Binding, Connection, Core, Job, Millis, RpcError, State, audit, blocked, changed, conflict};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

const START: &str = "Turn on Autopilot";
const CHECK: &str = "Check again";
const HOLD: &str = "Keep on hold";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Decision {
    key: String,
    pub cause: String,
    pub evidence: String,
    reason: String,
    at: Millis,
    dismissed: bool,
}

impl Job {
    pub(super) fn has_question(&self) -> bool {
        self.decisions.iter().any(|d| !d.dismissed)
    }

    pub(super) fn ask(&mut self, cause: &str, evidence: &str, reason: &str, now: Millis) {
        if self
            .decisions
            .iter()
            .any(|d| d.cause == cause && d.evidence == evidence)
        {
            return;
        }
        self.decisions.retain(|d| d.cause != cause);
        self.decisions.push(Decision {
            key: format!("autopilot:{}", crate::build::random_suffix()),
            cause: cause.into(),
            evidence: evidence.into(),
            reason: reason.into(),
            at: now,
            dismissed: false,
        });
    }

    fn entry(&self, d: &Decision) -> Entry {
        let b = &self.binding;
        let review = self.reviews.get(&d.cause);
        let mut entry = crate::queue::bare(
            d.key.clone(),
            Kind::Notice,
            d.at,
            if review.is_some() {
                format!("Allow this change to PR #{}?", b.number)
            } else if d.cause == "start" {
                format!("Turn on Autopilot for PR #{}?", b.number)
            } else {
                format!("Recheck PR #{} or keep this change on hold?", b.number)
            },
        );
        entry.thread = Some(b.thread.clone());
        entry.machine = Some(b.machine.clone());
        entry.project = Some(b.project.clone());
        let (yes, effect, no) = if d.cause == "start" {
            (
                START,
                "Let this thread work on the pull request under these limits.",
                "Leave Autopilot stopped.",
            )
        } else {
            (
                CHECK,
                "Read GitHub again without granting access or resetting attempts.",
                "Leave this change on hold. Other fixes can continue.",
            )
        };
        use queue::{Evidence, OptionChange};
        let mut options = vec![
            OptionChange {
                label: HOLD.into(),
                consequence: no.into(),
                diagram: None,
            },
            OptionChange {
                label: yes.into(),
                consequence: effect.into(),
                diagram: None,
            },
        ];
        if let Some(review) = review {
            let later = if review.candidate.workflow {
                "Later changes to workflows still ask."
            } else {
                "Later fixes over the limit still ask."
            };
            options.push(OptionChange {
                label: ap::ALLOW.into(),
                consequence: format!(
                    "Pushes this exact change to #{} after checks pass. {later}",
                    b.number
                ),
                diagram: None,
            });
        }
        entry.options = options.iter().map(|o| o.label.clone()).collect();
        entry.recommended = Some(0);
        let context = format!(
            "{} into {}. {} of {} attempts, {} of {} tokens.",
            b.branch,
            b.base,
            self.attempts.get(&d.cause).copied().unwrap_or_default(),
            self.limits.attempts,
            self.spent,
            self.limits.tokens
        );
        let url = format!("https://{}/pull/{}", b.repo, b.number);
        let choices = options
            .iter()
            .map(|o| format!("{}. {}", o.label, o.consequence))
            .collect::<Vec<_>>()
            .join("\n");
        entry.detail = format!(
            "{}\n\n{choices}\n\n{url} · {context}\nThread {}",
            d.reason, b.thread
        );
        let mut links = vec![
            Evidence::Source {
                label: "Thread that owns the pull request".into(),
            },
            Evidence::Web {
                label: format!("Pull request #{}", b.number),
                url,
            },
        ];
        if let Some(issue) = self.issue {
            let url = format!("https://{}/issues/{issue}", b.repo);
            entry.detail.push_str(&format!("\n{url}"));
            links.push(Evidence::Web {
                label: format!("Issue #{issue}"),
                url,
            });
        }
        entry.decision_card = Some(Box::new(queue::Decision {
            question: entry.title.clone(),
            context,
            links,
            options,
            recommendation: Some(HOLD.into()),
            why_human: d.reason.clone(),
        }));
        entry
    }

    pub(super) fn announce(&self, tx: &Connection) -> crate::Result<()> {
        let b = &self.binding;
        tx.execute(
            "DELETE FROM autopilot_questions WHERE repo=?1 AND number=?2",
            params![b.repo.as_str(), b.number],
        )?;
        for d in self.decisions.iter().filter(|d| !d.dismissed) {
            let entry = self.entry(d);
            tx.execute(
                "INSERT INTO autopilot_questions VALUES(?1,?2,?3,?4,?5)",
                params![
                    d.key,
                    b.repo.as_str(),
                    b.number,
                    d.at,
                    serde_json::to_string(&entry)?
                ],
            )?;
            let now = d.at;
            if crate::captain::inbox::insert(
                tx,
                &CaptainId(crate::chief::ID.into()),
                InboxKind::ThreadWaiting,
                Some(&b.thread),
                Some(&b.machine),
                &entry.title,
                &entry.detail,
                &d.key,
                now,
            )? {
                audit(
                    tx,
                    &d.key,
                    Some(&b.thread),
                    "ask",
                    &entry.title,
                    "Waiting for a decision",
                    now,
                )?;
            }
        }
        Ok(())
    }
}

pub(crate) fn entries(core: &Core) -> crate::Result<Vec<Entry>> {
    let mut stmt = core
        .conn()
        .prepare("SELECT entry FROM autopilot_questions ORDER BY at,key LIMIT ?1")?;
    stmt.query_map([queue::MAX_ENTRIES], |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

/// Read only the immutable pair named by a live question. Never put candidate
/// source in the queue snapshot, notifications or the Construct's audit log.
pub(super) async fn preview(
    commander: &std::sync::Arc<super::Commander>,
    thread: ftll_protocol::ThreadId,
    entry: String,
) -> Result<ftll_protocol::Reply, RpcError> {
    let key = entry.clone();
    let (repo, start, oid) = commander.read(move |core| reviewed(core, &thread, &key)).await?;
    let index = super::candidate::Index::new(commander.repos().mirrors.path(&repo))
        .await
        .map_err(conflict)?;
    let diff = index.diff(&start, &oid).await.map_err(conflict)?;
    Ok(ftll_protocol::Reply::Autopilot(ap::Reply::Candidate {
        entry,
        oid,
        diff,
    }))
}

pub(super) fn reviewed(
    core: &Core,
    thread: &ftll_protocol::ThreadId,
    key: &str,
) -> Result<(super::RepoKey, String, String), RpcError> {
    let expired = || conflict("This candidate has expired. Wait for a fresh check.");
    let job = super::job(core.conn(), thread)
        .map_err(RpcError::internal)?
        .ok_or_else(expired)?;
    let d = job
        .decisions
        .iter()
        .find(|d| d.key == key && !d.dismissed)
        .ok_or_else(expired)?;
    let review = job.reviews.get(&d.cause).ok_or_else(expired)?;
    let view = job.view.as_ref().ok_or_else(expired)?;
    if Binding::resolve(core, thread)? != job.binding
        || super::delivery::confirmed(core.conn(), &job)
            .map_err(RpcError::internal)?
            .is_none_or(|l| l.epoch != review.epoch)
    {
        return Err(expired());
    }
    let start = if review.candidate.rewrite {
        &view.base
    } else {
        &view.head
    };
    Ok((job.binding.repo, start.clone(), review.candidate.oid.clone()))
}

pub(crate) fn answer(
    core: &mut Core,
    key: &str,
    answer: &Answer,
    now: Millis,
) -> Result<crate::queue::Answered, RpcError> {
    let conn = core.conn();
    let json: Option<String> = conn
        .query_row(
            "SELECT a.job FROM autopilot_questions q JOIN autopilot a USING(repo,number) WHERE q.key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()
        .map_err(RpcError::internal)?;
    let mut job: Job =
        serde_json::from_str(&json.ok_or_else(|| conflict("This decision is no longer open"))?)
            .map_err(RpcError::internal)?;
    let d = job
        .decisions
        .iter()
        .find(|d| d.key == key && !d.dismissed)
        .ok_or_else(|| conflict("The proposal changed"))?;
    let entry = job.entry(d);
    let start = d.cause == "start";
    let allow = job
        .reviews
        .get(&d.cause)
        .is_some_and(|r| answer == &ap::allow(&r.candidate.oid));
    match answer {
        Answer::Dismiss => (),
        Answer::Text { text } if text == HOLD => (),
        _ if allow || matches!(answer, Answer::Text { text } if text == &entry.options[1]) => {
            if blocked(conn).map_err(RpcError::internal)? || (!start && job.paused) {
                return Err(conflict("Resume Autopilot and the Construct first"));
            }
            if Binding::resolve(core, &job.binding.thread)? != job.binding {
                return Err(conflict("The linked pull request changed"));
            }
            if start {
                if super::job(conn, &job.binding.thread)
                    .map_err(RpcError::internal)?
                    .is_some_and(|j| j.binding != job.binding)
                {
                    return Err(conflict("This thread already owns a different pull request"));
                }
                job.start(now);
            } else {
                let mut repeat = None;
                let lease = super::delivery::confirmed(conn, &job).map_err(RpcError::internal)?;
                if let Some(review) = job.reviews.get_mut(&d.cause) {
                    if !job.active || lease.is_none_or(|lease| lease.epoch != review.epoch) {
                        return Err(conflict("This candidate has expired. Wait for a fresh check."));
                    }
                    if allow {
                        review.approved = true;
                    } else {
                        // Rechecking must neither spend another turn nor grant
                        // permission. A changed observation retires this review.
                        repeat = Some(d.clone());
                    }
                }
                if d.cause == "read" {
                    // The owner inspected the remote after a different head was published.
                    job.awaiting = None;
                }
                job.state = State::Waiting;
                job.summary = "Checking the pull request".into();
                job.due = now;
                job.decisions.retain(|d| d.key != key);
                if let Some(d) = repeat {
                    job.ask(&d.cause, &d.evidence, &d.reason, now);
                }
            }
        }
        _ => return Err(conflict("Choose one of the offered actions")),
    }
    if let Some(d) = job.decisions.iter_mut().find(|d| d.key == key) {
        d.dismissed = true;
    }
    let event = Event::Queue(queue::Event::Answered {
        entry: key.into(),
        answer: answer.clone(),
    });
    core.write(vec![event], |tx| {
        job.save(tx)?;
        audit(
            tx,
            key,
            Some(&job.binding.thread),
            "answer",
            &entry.title,
            &answer.words(),
            now,
        )?;
        crate::queue::claim_in(
            tx,
            key,
            &entry.title,
            &serde_json::to_string(answer)?,
            0,
            "done",
            None,
            now,
        )
    })
    .map_err(RpcError::internal)?;
    changed(core);
    Ok(crate::queue::Answered::Here {
        question: false,
        hub: true,
    })
}
