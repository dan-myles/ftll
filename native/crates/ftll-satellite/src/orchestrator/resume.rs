//! Resume at reset (U6): a thread whose run stopped on a used-up usage limit, set to go on when
//! the limit resets. The machine keeps the time on the thread ([`Thread::resume_at`]) and sends
//! `thread.resume` itself when it comes, so it goes with no app open and after a restart.
//!
//! The resume goes through [`Orchestrator::handle`] under a request id fixed by the thread and its
//! finished-run count, so a crash between sending it and clearing the time replays the first
//! outcome rather than resuming twice; and `thread.resume`'s own check refuses a thread that ran
//! again meanwhile. Either way the time is cleared.
//!
//! [`Thread::resume_at`]: ftll_protocol::Thread::resume_at

use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::{Command, Event, Reply, RequestId, ResumeAt, ThreadId};

use super::{Orchestrator, internal, not_found};
use crate::store::{Batch, Outcome, now};

/// The request id a resume goes with: one per thread and stopped run.
pub fn request(thread: &ThreadId, resume: &ResumeAt) -> RequestId {
    RequestId(format!("resume-at:{thread}:{}", resume.after))
}

impl<B: Backend> Orchestrator<B> {
    /// `thread.resume_at`: keeps `resume` on the thread, or takes it off.
    pub(crate) async fn set_resume_at(
        &self,
        request: RequestId,
        thread: ThreadId,
        resume: Option<ResumeAt>,
    ) -> Outcome {
        self.with(move |inner, live| {
            let stored = inner
                .store
                .thread(&thread)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("thread {thread}")))?;
            if stored.resume_at != resume {
                let batch = Batch {
                    events: vec![Event::ThreadResumeSet { thread, resume }],
                    receipt: Some((request, Reply::Accepted)),
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
            }
            Ok(Reply::Accepted)
        })
        .await
    }

    /// Resumes each thread whose time has come, then clears its time; returns how many went.
    pub async fn resume_due(self: &Arc<Self>) -> usize {
        let at = now();
        let due: Vec<(ThreadId, ResumeAt)> = match self.read(|store| store.threads()).await {
            Ok(threads) => threads
                .into_iter()
                .filter_map(|t| Some((t.id, t.resume_at?)))
                .filter(|(_, r)| r.at <= at)
                .collect(),
            Err(error) => {
                tracing::error!(%error, "reading threads to resume");
                return 0;
            }
        };
        let mut resumed = 0;
        for (thread, resume) in due {
            let outcome = self
                .handle(
                    request(&thread, &resume),
                    Command::ThreadResume {
                        thread: thread.clone(),
                        after: resume.after,
                    },
                )
                .await;
            match &outcome {
                Ok(_) => {
                    resumed += 1;
                    tracing::info!(%thread, "resumed at its limit's reset");
                }
                Err(error) => tracing::info!(%thread, %error, "a resume at reset was refused"),
            }
            // Cleared whatever the outcome: refused means the thread went on without it.
            let (owner, kept) = (thread.clone(), resume);
            let cleared = self
                .with(move |inner, live| {
                    let still = inner
                        .store
                        .thread(&owner)
                        .map_err(internal)?
                        .is_some_and(|t| t.resume_at == Some(kept));
                    if still {
                        let batch = Batch {
                            events: vec![Event::ThreadResumeSet {
                                thread: owner,
                                resume: None,
                            }],
                            ..Batch::default()
                        };
                        inner.commit(live, batch)?;
                    }
                    Ok::<_, ftll_protocol::RpcError>(())
                })
                .await;
            if let Err(error) = cleared {
                tracing::error!(%thread, %error, "clearing a resume time");
            }
        }
        resumed
    }

    /// Looks for resumes that are due every `every`, for as long as the machine runs.
    pub async fn keep_resumes(self: Arc<Self>, every: Duration) {
        let mut ticks = tokio::time::interval(every);
        loop {
            ticks.tick().await;
            self.resume_due().await;
        }
    }
}
