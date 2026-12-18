//! Regressions: what the satellite does with messages admitted before a restart
//! that the backend may not have. Each case seeds the outbox as a crash would leave it, reopens,
//! and races the user's next commands against the replay. A command for a thread with deliveries
//! from before the restart recovers them first, under that thread's gate, whether or not the
//! startup replay has reached the thread yet.

mod thread_slots;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{
    Backend, BackendError, Capabilities, Intent, MessageRef, Prompt, PromptFile, Result, SessionId,
    StartSession,
};
use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    ApprovalDecision, ApprovalId, Attachment, Command, DeliveryState, ErrorCode, Event, ItemStatus, Reply,
    RunId, RunOutcome, ThreadId, ThreadSnapshot, ThreadStatus, TurnItem, TurnItemBody, TurnItemId,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::{Batch, Outbound, OutboundPrompt, Store};
use tokio::sync::Notify;

#[derive(Default)]
struct Mock {
    sent: Mutex<Vec<(SessionId, Sent)>>,
    /// Every pre-dispatch call and send, in order: `"prepare s1"`, `"send s1"`.
    calls: Mutex<Vec<String>>,
    fail: AtomicBool,
    /// Fail as a backend that answered no.
    refuse: AtomicBool,
    /// Busy with work of its own: a prompt that would start a run isn't taken.
    busy: AtomicBool,
    /// Every send asked for, taken or not: (message id, replay).
    attempts: Mutex<Vec<(String, bool)>>,
    /// Busy for the next start only.
    busy_once: AtomicBool,
    hold_next: AtomicBool,
    entered: Notify,
    delivered: Notify,
    release: Notify,
    interrupts: AtomicUsize,
}

/// What the mock was sent: the prompt, with the id it came under.
#[derive(Debug, Clone)]
struct Sent {
    id: Option<MessageRef>,
    prompt: Prompt,
}

impl std::ops::Deref for Sent {
    type Target = Prompt;
    fn deref(&self) -> &Prompt {
        &self.prompt
    }
}

impl Backend for Mock {
    fn id(&self) -> &'static str {
        "review"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            steer: true,
            slash_commands: true,
            compact: true,
            rewind: true,
            ..Capabilities::default()
        }
    }

    async fn start_session(&self, _: StartSession) -> Result<SessionId> {
        Ok(SessionId("fresh".into()))
    }

    async fn prepare_session(&self, session: &SessionId) -> Result<()> {
        self.calls.lock().unwrap().push(format!("prepare {session}"));
        Ok(())
    }

    async fn send(
        &self,
        session: &SessionId,
        _run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> Result<()> {
        if self.hold_next.swap(false, Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        if self.fail.load(Ordering::SeqCst) {
            return Err(BackendError::Other("connection reset".into()));
        }
        let id = message.0.clone();
        self.attempts.lock().unwrap().push((id, prompt.replay));
        let busy = self.busy.load(Ordering::SeqCst) || self.busy_once.swap(false, Ordering::SeqCst);
        if busy && prompt.intent == Intent::Start {
            return Err(BackendError::Busy);
        }
        if self.refuse.load(Ordering::SeqCst) {
            return Err(BackendError::Refused("400 Bad Request: unknown model".into()));
        }
        self.calls.lock().unwrap().push(format!("send {session}"));
        let sent = Sent {
            id: Some(message.clone()),
            prompt,
        };
        self.sent.lock().unwrap().push((session.clone(), sent));
        self.delivered.notify_one();
        Ok(())
    }

    async fn run_command(&self, session: &SessionId, _: &RunId, name: &str, args: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{session} ran {name} {args}"));
        self.delivered.notify_one();
        Ok(())
    }

    async fn compact(&self, session: &SessionId, _: &RunId) -> Result<()> {
        self.calls.lock().unwrap().push(format!("{session} compacted"));
        self.delivered.notify_one();
        Ok(())
    }

    async fn interrupt(&self, _: &SessionId, _run: &RunId) -> Result<()> {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn answer_approval(&self, _: &SessionId, _: &ApprovalId, _: ApprovalDecision) -> Result<()> {
        Ok(())
    }

    async fn answer_question(
        &self,
        _: &SessionId,
        _: &ApprovalId,
        _: Option<ftll_protocol::Answers>,
    ) -> Result<()> {
        Ok(())
    }

    async fn rewind(&self, _: &SessionId, _: &MessageRef) -> Result<()> {
        Ok(())
    }

    fn new_message_ref(&self) -> ftll_backend::MessageRef {
        ftll_backend::message_ref()
    }

    ftll_backend::unsupported!(
        version,
        models,
        configure,
        commands,
        usage_limits,
        withdraw,
        delete_session,
        fork_session,
        set_title,
        generate_title,
        generate_text,
        set_context,
        providers,
        sign_in,
        account,
        credentials,
        export_session,
        import_session
    );
}

struct Setup {
    orchestrator: Arc<Orchestrator<Mock>>,
    backend: Arc<Mock>,
    threads: Vec<ThreadId>,
    items: Vec<TurnItemId>,
    dir: tempfile::TempDir,
}

/// The database a crash leaves: `count` threads, each with one message admitted to session
/// `s<n>` and not delivered.
fn crashed(count: usize) -> (tempfile::TempDir, Vec<ThreadId>, Vec<TurnItemId>) {
    admitted(count, None)
}

pub(super) fn admitted(
    count: usize,
    login: Option<ftll_protocol::credential::Pin>,
) -> (tempfile::TempDir, Vec<ThreadId>, Vec<TurnItemId>) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("db")).unwrap();
    let project = ftll_satellite::projects::new_project(dir.path().to_string_lossy().into_owned(), 0);
    store
        .append(Batch {
            events: vec![Event::ProjectAdded {
                project: project.clone(),
            }],
            ..Batch::default()
        })
        .unwrap();
    let (mut threads, mut items) = (Vec::new(), Vec::new());
    for n in 0..count {
        let mut thread = ftll_satellite::threads::new_thread(project.id.clone(), "review", None, None, 0);
        let mut run = ftll_satellite::threads::new_run(thread.id.clone(), 0);
        if login.is_some() {
            thread.model = Some("openai/gpt-4.1".into());
            thread.login.revision = 1;
            thread.login.pin.clone_from(&login);
            run.login.clone_from(&login);
        }
        let item = TurnItem {
            id: ftll_satellite::threads::new_item_id(),
            thread: thread.id.clone(),
            run: Some(run.id.clone()),
            ordinal: 0,
            status: ItemStatus::Completed,
            body: TurnItemBody::UserMessage {
                text: format!("pending-{n}"),
                attachments: Vec::new(),
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let session = SessionId(format!("s{n}"));
        let outbound = Outbound {
            login: login.clone(),
            item: item.id.clone(),
            thread: thread.id.clone(),
            session: session.clone(),
            message: format!("msg_stable_{n}"),
            prompt: OutboundPrompt {
                text: format!("pending-{n}"),
                attachments: vec![Attachment::Inline {
                    name: "note.txt".into(),
                    mime: "text/plain".into(),
                    data: b"saved bytes".to_vec().into(),
                }],
            },
        };
        store
            .append(Batch {
                events: vec![
                    Event::ThreadCreated {
                        thread: thread.clone(),
                    },
                    Event::RunStarted { run },
                    Event::ItemUpserted { item: item.clone() },
                ],
                session: Some((thread.id.clone(), "review".into(), session)),
                outbound: Some(outbound),
                ..Batch::default()
            })
            .unwrap();
        threads.push(thread.id);
        items.push(item.id);
    }
    (dir, threads, items)
}

/// The satellite starting again on the database `crashed` left.
fn restart(dir: tempfile::TempDir, threads: Vec<ThreadId>, items: Vec<TurnItemId>) -> Setup {
    let backend = Arc::new(Mock::default());
    let store = Store::open(&dir.path().join("db")).unwrap();
    let orchestrator = Orchestrator::new(store, Some(backend.clone())).unwrap();
    Setup {
        orchestrator,
        backend,
        threads,
        items,
        dir,
    }
}

fn after_a_crash(count: usize) -> Setup {
    let (dir, threads, items) = crashed(count);
    restart(dir, threads, items)
}

impl Setup {
    /// Starts the startup replay and waits until it is inside its first send.
    async fn replay_paused(&self) -> tokio::task::JoinHandle<()> {
        self.backend.hold_next.store(true, Ordering::SeqCst);
        let replay = tokio::spawn(self.orchestrator.clone().resume_outbox());
        tokio::time::timeout(Duration::from_secs(5), self.backend.entered.notified())
            .await
            .expect("the replay reached the backend");
        replay
    }

    fn spawn(&self, id: &str, command: Command) -> tokio::task::JoinHandle<ftll_satellite::store::Outcome> {
        let (orchestrator, id) = (self.orchestrator.clone(), id.to_owned());
        tokio::spawn(async move { orchestrator.handle(id.as_str().into(), command).await })
    }

    async fn snapshot(&self, n: usize) -> ThreadSnapshot {
        let thread = self.threads[n].clone();
        self.orchestrator
            .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap())
            .await
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|(s, p)| (s.0.clone(), p.text.clone()))
            .collect()
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

/// Regression: a failed replay deleted the only copy of the attachment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_replay_keeps_the_message_for_a_retry_with_the_same_id() {
    let s = after_a_crash(1);
    s.backend.fail.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    let snapshot = s.snapshot(0).await;
    assert_eq!(snapshot.undelivered.len(), 1, "kept and shown as not delivered");
    assert!(snapshot.undelivered[0].error.contains("connection reset"));
    // The thread shows how its last run ended: the one the replay held, failed with it.
    assert_eq!(
        snapshot.thread.status,
        ThreadStatus::Failed,
        "the run it held ended"
    );

    s.backend.fail.store(false, Ordering::SeqCst);
    let retry = Command::DeliveryRetry {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    assert_eq!(
        s.orchestrator.handle("retry".into(), retry).await,
        Ok(Reply::Accepted)
    );
    let sent = s.backend.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].1.id,
        Some(MessageRef("msg_stable_0".into())),
        "the id it was admitted with"
    );
    assert!(sent[0].1.replay, "the backend is told it may already have it");
    assert_eq!(
        sent[0].1.files,
        [PromptFile::Bytes {
            name: "note.txt".into(),
            mime: "text/plain".into(),
            data: b"saved bytes".to_vec().into()
        }],
        "the bytes survived the failed attempt"
    );
    assert!(s.snapshot(0).await.undelivered.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_undelivered_message_can_be_discarded() {
    let s = after_a_crash(1);
    s.backend.fail.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    let discard = Command::DeliveryDiscard {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    assert_eq!(
        s.orchestrator.handle("discard".into(), discard).await,
        Ok(Reply::Accepted)
    );
    let snapshot = s.snapshot(0).await;
    assert_eq!(
        snapshot.undelivered.iter().map(|u| u.state).collect::<Vec<_>>(),
        [DeliveryState::Discarded { maybe_received: true }],
        "discarded, not delivered: the broken-off send may still have reached the backend"
    );
    assert!(
        snapshot.items.iter().any(|i| i.id == s.items[0]),
        "the message stays in the transcript"
    );
    let retry = Command::DeliveryRetry {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    assert_eq!(
        s.orchestrator
            .handle("retry".into(), retry)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound,
        "a discarded message isn't sent again"
    );
    assert!(s.sent().is_empty());
}

/// "Not delivered" only when the backend said no; a send that broke off is
/// unconfirmed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_and_a_broken_off_send_are_told_apart() {
    let s = idle_thread().await;
    s.backend.refuse.store(true, Ordering::SeqCst);
    s.send("m1", "never sent before", Delivery::Queue).await.unwrap();
    let refused = s.snapshot(0).await.undelivered;
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].state, DeliveryState::Refused);
    assert!(refused[0].error.contains("unknown model"));

    let discard = Command::DeliveryDiscard {
        thread: s.threads[0].clone(),
        item: refused[0].item.clone(),
    };
    s.orchestrator.handle("discard".into(), discard).await.unwrap();
    assert_eq!(
        s.snapshot(0).await.undelivered[0].state,
        DeliveryState::Discarded {
            maybe_received: false
        },
        "refused, so the backend never had it"
    );
}

/// Regression: a refusal of a replay marked the message Refused, though an
/// earlier attempt may have arrived. Startup replay, Retry, drain and Send now share the rule:
/// only a message never sent before can be refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_replay_stays_unconfirmed() {
    let s = after_a_crash(1);
    s.backend.refuse.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    let undelivered = s.snapshot(0).await.undelivered;
    assert_eq!(undelivered[0].state, DeliveryState::Unconfirmed, "startup replay");

    let retry = Command::DeliveryRetry {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    s.orchestrator.handle("retry".into(), retry).await.unwrap();
    assert_eq!(
        s.snapshot(0).await.undelivered[0].state,
        DeliveryState::Unconfirmed,
        "Retry"
    );
    let discard = Command::DeliveryDiscard {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    s.orchestrator.handle("discard".into(), discard).await.unwrap();
    assert_eq!(
        s.snapshot(0).await.undelivered[0].state,
        DeliveryState::Discarded { maybe_received: true }
    );
}

/// Regression: an accepted Retry reserved its run and receipt, but the row
/// stayed failed until the send, so a crash in between lost the retry: the run was interrupted,
/// the receipt said accepted, and nothing sent it. Now the row goes back to waiting in the same
/// transaction, and recovery sends it, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retry_accepted_before_a_crash_is_sent_once_after_it() {
    let s = after_a_crash(1);
    s.backend.fail.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    assert_eq!(s.snapshot(0).await.undelivered.len(), 1);
    s.backend.fail.store(false, Ordering::SeqCst);

    // The retry commits, then the satellite dies inside the send, before the backend has it.
    s.backend.hold_next.store(true, Ordering::SeqCst);
    let retry = Command::DeliveryRetry {
        thread: s.threads[0].clone(),
        item: s.items[0].clone(),
    };
    let crashed = s.spawn("retry", retry.clone());
    tokio::time::timeout(Duration::from_secs(5), s.backend.entered.notified())
        .await
        .expect("the retry reached the backend");
    crashed.abort();
    let Setup {
        dir,
        threads,
        items,
        backend: dead,
        orchestrator: _dead,
    } = s;
    assert!(
        dead.sent.lock().unwrap().is_empty(),
        "the first satellite never sent it"
    );

    let s = restart(dir, threads, items);
    s.orchestrator.clone().resume_outbox().await;
    let sent = s.backend.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "sent once after the restart: {:?}", s.sent());
    assert_eq!(sent[0].1.id, Some(MessageRef("msg_stable_0".into())));
    assert!(sent[0].1.replay);
    assert!(s.snapshot(0).await.undelivered.is_empty());

    // The client resending its retry gets the first answer, not a second send.
    assert_eq!(
        s.orchestrator.handle("retry".into(), retry).await,
        Ok(Reply::Accepted)
    );
    s.orchestrator.clone().resume_outbox().await;
    assert_eq!(s.backend.sent.lock().unwrap().len(), 1, "still once");
}

/// Regression: with no backend (`--no-opencode`), recovery reserved a run
/// for each delivery and then had nothing to send it with, so the thread showed running forever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_backend_recovered_messages_wait_as_undelivered() {
    let (dir, threads, items) = crashed(1);
    let store = Store::open(&dir.path().join("db")).unwrap();
    let orchestrator = Orchestrator::<Mock>::new(store, None).unwrap();
    orchestrator.clone().resume_outbox().await;
    let thread = threads[0].clone();
    let snapshot = orchestrator
        .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap())
        .await;
    // Not running forever: it shows the run the restart ended.
    assert_eq!(
        snapshot.thread.status,
        ThreadStatus::Interrupted,
        "not running forever"
    );
    assert_eq!(snapshot.undelivered.len(), 1);
    assert_eq!(snapshot.undelivered[0].item, items[0]);
    assert_eq!(
        snapshot.undelivered[0].state,
        DeliveryState::Unconfirmed,
        "it may have reached the backend before the restart"
    );
    assert!(snapshot.undelivered[0].error.contains("without an agent backend"));
    let retry = Command::DeliveryRetry {
        thread: threads[0].clone(),
        item: items[0].clone(),
    };
    assert_eq!(
        orchestrator.handle("retry".into(), retry).await.unwrap_err().code,
        ErrorCode::Backend,
        "a retry with no backend is refused before it reserves anything"
    );
    let thread = threads[0].clone();
    let status = orchestrator
        .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap().thread.status)
        .await;
    assert_eq!(
        status,
        ThreadStatus::Interrupted,
        "no run started: it still shows the restart's"
    );
}

/// Regression: a /clear during the replay swapped the session, and the replay used the old one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clear_waits_for_the_threads_replay() {
    let s = after_a_crash(2);
    let replay = s.replay_paused().await;
    let clearing = s.spawn(
        "clear",
        Command::ThreadClear {
            thread: s.threads[1].clone(),
        },
    );
    settle().await;
    s.backend.release.notify_one();
    replay.await.unwrap();
    let cleared = clearing.await.unwrap();
    assert!(
        matches!(&cleared, Err(e) if e.code == ErrorCode::Conflict),
        "the replayed message is running, so the clear waits for it: {cleared:?}"
    );
    assert!(
        s.sent().contains(&("s1".into(), "pending-1".into())),
        "thread 1's message went to its own session: {:?}",
        s.sent()
    );
}

/// Regression: a rewind during the replay removed the message, and the replay still sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rewind_waits_for_the_threads_replay() {
    let s = after_a_crash(2);
    let replay = s.replay_paused().await;
    let rewinding = s.spawn(
        "rewind",
        Command::ThreadRewind {
            thread: s.threads[1].clone(),
            item: s.items[1].clone(),
        },
    );
    settle().await;
    s.backend.release.notify_one();
    replay.await.unwrap();
    assert!(matches!(rewinding.await.unwrap(), Err(e) if e.code == ErrorCode::Conflict));
    assert_eq!(s.sent().iter().filter(|(_, t)| t == "pending-1").count(), 1);
    assert_eq!(
        s.snapshot(1).await.items.len(),
        1,
        "nothing was removed under the replay"
    );
}

/// Regression: a newer message reached the backend before an older admitted one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_message_waits_behind_the_threads_replay() {
    let s = after_a_crash(2);
    let replay = s.replay_paused().await;
    let newer = s.spawn(
        "newer",
        Command::MessageSend {
            thread: s.threads[1].clone(),
            text: "newer".into(),
            attachments: Vec::new(),
            delivery: Delivery::Queue,
        },
    );
    settle().await;
    s.backend.release.notify_one();
    replay.await.unwrap();
    let reply = newer.await.unwrap().unwrap();
    assert!(
        matches!(reply, Reply::MessageQueued { .. }),
        "behind the replayed run: {reply:?}"
    );
    let on_s1: Vec<String> = s
        .sent()
        .into_iter()
        .filter(|(session, _)| session == "s1")
        .map(|(_, text)| text)
        .collect();
    assert_eq!(on_s1, ["pending-1"]);
}

/// Regression: the replay ran with no run, so the thread looked idle and Stop was refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_holds_a_run_that_stop_can_end() {
    let s = after_a_crash(1);
    let replay = s.replay_paused().await;
    let snapshot = s.snapshot(0).await;
    assert_eq!(snapshot.thread.status, ThreadStatus::Running);
    let run: RunId = snapshot.runs.last().unwrap().id.clone();
    let stop = Command::RunInterrupt {
        thread: s.threads[0].clone(),
        run,
    };
    assert_eq!(
        s.orchestrator.handle("stop".into(), stop).await,
        Ok(Reply::Accepted)
    );
    assert_eq!(
        s.backend.interrupts.load(Ordering::SeqCst),
        1,
        "Stop reached the backend"
    );
    s.backend.release.notify_one();
    replay.await.unwrap();
}

/// Approvals' seam: every prompt, a replay too, passes `before_dispatch` first, which makes the
/// thread's session ask FTLL before acting, once per thread after the daemon starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_goes_through_the_pre_dispatch_hook() {
    let s = after_a_crash(1);
    s.orchestrator.clone().resume_outbox().await;
    assert_eq!(*s.backend.calls.lock().unwrap(), ["prepare s0", "send s0"]);
}

/// A live send after the replay goes through the same step, which prepared the session already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_send_goes_through_the_pre_dispatch_hook_too() {
    let s = after_a_crash(1);
    s.orchestrator.clone().resume_outbox().await;
    s.orchestrator
        .on_backend(vec![ftll_backend::BackendEvent {
            session: SessionId("s0".into()),
            run: None,
            kind: ftll_backend::BackendEventKind::RunFinished {
                outcome: ftll_protocol::RunOutcome::Completed,
            },
        }])
        .await;
    s.backend.calls.lock().unwrap().clear();
    let live = Command::MessageSend {
        thread: s.threads[0].clone(),
        text: "live".into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    };
    s.orchestrator.handle("live".into(), live).await.unwrap();
    assert_eq!(*s.backend.calls.lock().unwrap(), ["send s0"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delivery_whose_message_was_rewound_or_whose_session_changed_is_dropped() {
    let (dir, threads, items) = crashed(2);
    {
        let conn = rusqlite::Connection::open(dir.path().join("db")).unwrap();
        conn.execute("DELETE FROM items WHERE thread = ?1", [threads[0].as_str()])
            .unwrap();
        conn.execute(
            "UPDATE sessions SET session = 'replaced' WHERE thread = ?1",
            [threads[1].as_str()],
        )
        .unwrap();
    }
    let s = restart(dir, threads, items);
    s.orchestrator.clone().resume_outbox().await;
    assert!(
        s.backend.sent.lock().unwrap().is_empty(),
        "nothing stale was sent"
    );
    let left = s.orchestrator.read(|store| store.outbox_threads().unwrap()).await;
    assert!(left.is_empty(), "the stale rows are gone");
    let _ = s.dir.path();
}

/// A thread whose crash-time delivery went through, and whose run then completed: idle.
async fn idle_thread() -> Setup {
    let s = after_a_crash(1);
    s.orchestrator.clone().resume_outbox().await;
    s.finish(RunOutcome::Completed).await;
    s.backend.sent.lock().unwrap().clear();
    s.backend.attempts.lock().unwrap().clear();
    s
}

impl Setup {
    /// The backend says the session's run ended.
    async fn finish(&self, outcome: RunOutcome) {
        self.orchestrator
            .on_backend(vec![ftll_backend::BackendEvent {
                session: SessionId("s0".into()),
                run: None,
                kind: ftll_backend::BackendEventKind::RunFinished { outcome },
            }])
            .await;
    }

    async fn send(&self, id: &str, text: &str, delivery: Delivery) -> ftll_satellite::store::Outcome {
        let command = Command::MessageSend {
            thread: self.threads[0].clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery,
        };
        self.orchestrator.handle(id.into(), command).await
    }

    fn intents(&self) -> Vec<(String, Intent)> {
        self.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|(_, p)| (p.text.clone(), p.intent))
            .collect()
    }
}

/// Ends the session's run through `follow_backend`, as the backend would.
/// The work the backend started on its own (what kept it busy) shows as a run of its own, and ends
/// with `outcome`, through `follow_backend`, as from OpenCode.
async fn backend_finishes(s: &Setup, outcome: RunOutcome) {
    let own = RunId(format!("run_own_{}", uuid_like()));
    follow(
        s,
        vec![
            (Some(own.clone()), ftll_backend::BackendEventKind::RunStarted),
            (Some(own), ftll_backend::BackendEventKind::RunFinished { outcome }),
        ],
    )
    .await;
}

/// The daemon's own run going ends with `outcome`.
async fn run_finishes(s: &Setup, outcome: RunOutcome) {
    follow(
        s,
        vec![(None, ftll_backend::BackendEventKind::RunFinished { outcome })],
    )
    .await;
}

async fn follow(s: &Setup, events: Vec<(Option<RunId>, ftll_backend::BackendEventKind)>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let follow = tokio::spawn(s.orchestrator.clone().follow_backend(rx));
    for (run, kind) in events {
        tx.send(ftll_backend::BackendEvent {
            session: SessionId("s0".into()),
            run,
            kind,
        })
        .unwrap();
    }
    drop(tx);
    follow.await.unwrap();
}

fn uuid_like() -> String {
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst).to_string()
}

async fn sent_within(s: &Setup, count: usize) -> bool {
    tokio::time::timeout(Duration::from_secs(2), async {
        while s.backend.sent.lock().unwrap().len() < count {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .is_ok()
}

/// Regression: a message admitted to start a run went out as a
/// steer and joined work the backend had started on its own. Now it goes as a start; a busy
/// backend takes nothing, and the message goes back to the head of the queue, visible there. It
/// goes when that work completes, with a new id, since the backend never had the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_the_backend_was_too_busy_for_goes_back_to_the_head_of_the_queue() {
    let s = idle_thread().await;
    s.backend.busy.store(true, Ordering::SeqCst);
    s.send("m0", "already queued", Delivery::Queue).await.unwrap();
    let snapshot = s.snapshot(0).await;
    assert!(s.sent().is_empty(), "nothing went into the backend's own work");
    assert_eq!(snapshot.queue.len(), 1);
    assert!(snapshot.queue[0].returned && !snapshot.queue[0].maybe_received);
    assert_eq!(snapshot.queue[0].text, "already queued");
    let item = snapshot
        .items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::UserMessage { text, .. } if text == "already queued"))
        .map(|i| i.id.clone())
        .expect("its item stays in the transcript");
    assert_eq!(snapshot.queue[0].item.as_ref(), Some(&item), "linked to it");
    assert!(snapshot.undelivered.is_empty());
    assert_eq!(
        snapshot.thread.status,
        ThreadStatus::Running,
        "the thread shows the work"
    );
    let first_id = s.backend.attempts.lock().unwrap()[0].0.clone();

    s.backend.busy.store(false, Ordering::SeqCst);
    backend_finishes(&s, RunOutcome::Completed).await;
    assert!(sent_within(&s, 1).await, "sent once the work completed");
    assert_eq!(s.intents(), [("already queued".to_owned(), Intent::Start)]);
    let sent = s.backend.sent.lock().unwrap()[0].1.clone();
    assert_ne!(
        sent.id,
        Some(MessageRef(first_id)),
        "never sent, it goes with a new id, in the backend's order of now"
    );
    assert!(!sent.replay);
    let after = s.snapshot(0).await;
    assert!(after.queue.is_empty());
    let messages = after
        .items
        .iter()
        .filter(|i| matches!(&i.body, TurnItemBody::UserMessage { text, .. } if text == "already queued"))
        .count();
    assert_eq!(messages, 1, "sent as the same item, not a second one");
}

/// The crash-time message, after its replay met a busy backend whose work then stopped: back in
/// the queue, possibly received.
async fn returned_and_held() -> Setup {
    let s = after_a_crash(1);
    s.backend.busy.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    s.backend.busy.store(false, Ordering::SeqCst);
    backend_finishes(
        &s,
        RunOutcome::Interrupted {
            reason: "stopped".into(),
        },
    )
    .await;
    let queue = s.snapshot(0).await.queue;
    assert!(queue[0].maybe_received && queue[0].item.as_ref() == Some(&s.items[0]));
    s
}

/// Regression: removing a message that may already have arrived erased it,
/// though OpenCode might be answering it. Now it stays in the transcript, discarded, in its own
/// place and run, with its bytes, and isn't sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_message_that_may_have_arrived_keeps_it_discarded_in_place() {
    let s = returned_and_held().await;
    let before = s.snapshot(0).await;
    let original = before.items.iter().find(|i| i.id == s.items[0]).cloned().unwrap();
    let remove = Command::QueueRemove {
        thread: s.threads[0].clone(),
        id: before.queue[0].id.clone(),
    };
    s.orchestrator.handle("remove".into(), remove).await.unwrap();
    let after = s.snapshot(0).await;
    assert!(after.queue.is_empty());
    let kept = after.items.iter().find(|i| i.id == s.items[0]).cloned();
    assert_eq!(kept, Some(original), "same item, run and place");
    assert_eq!(
        after
            .undelivered
            .iter()
            .map(|u| (u.item.clone(), u.state))
            .collect::<Vec<_>>(),
        [(
            s.items[0].clone(),
            DeliveryState::Discarded { maybe_received: true }
        )]
    );
    let item = s.items[0].clone();
    let bytes = s
        .orchestrator
        .read(move |store| store.attachment(&item, 0).unwrap())
        .await;
    assert!(bytes.is_some(), "its bytes stay with it");
    backend_finishes(&s, RunOutcome::Completed).await;
    s.orchestrator.clone().resume_outbox().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(s.sent().is_empty(), "never sent again");
}

/// A message never sent, removed from the queue it came back to, simply goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_message_never_sent_takes_it_out() {
    let s = idle_thread().await;
    s.backend.busy.store(true, Ordering::SeqCst);
    s.send("m1", "never went", Delivery::Queue).await.unwrap();
    let queued = s.snapshot(0).await.queue[0].clone();
    assert!(!queued.maybe_received);
    let remove = Command::QueueRemove {
        thread: s.threads[0].clone(),
        id: queued.id,
    };
    s.orchestrator.handle("remove".into(), remove).await.unwrap();
    let after = s.snapshot(0).await;
    assert!(after.queue.is_empty() && after.undelivered.is_empty());
    assert!(!after.items.iter().any(|i| Some(&i.id) == queued.item.as_ref()));
}

/// The database the satellite leaves if it stops right after a message came back to the queue: the
/// message (possibly received) at the head, linked to its item and row, and the backend's run
/// ended with `outcome`.
fn returned_at_stop(outcome: RunOutcome) -> Setup {
    returned_at_stop_with(outcome, true)
}

fn returned_at_stop_with(outcome: RunOutcome, maybe_received: bool) -> Setup {
    let (dir, threads, items) = crashed(1);
    {
        let mut store = Store::open(&dir.path().join("db")).unwrap();
        let run = store.running_runs().unwrap().remove(0);
        let message = ftll_protocol::QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            id: "que_back".into(),
            text: "pending-0".into(),
            attachments: Vec::new(),
            error: None,
            returned: true,
            maybe_received,
            item: Some(items[0].clone()),
        };
        store
            .append(Batch {
                events: vec![
                    Event::QueueReturned {
                        thread: threads[0].clone(),
                        message,
                    },
                    Event::RunFinished {
                        thread: threads[0].clone(),
                        run: run.id,
                        outcome,
                    },
                ],
                ..Batch::default()
            })
            .unwrap();
    }
    restart(dir, threads, items)
}

/// Regression: a restart right after a message came back, its backend run
/// already completed, left it in the queue with nothing to send it. Startup now drains a queue
/// that's due, as the end of a run would; Stop and failure still hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queue_due_at_a_restart_still_sends() {
    let s = returned_at_stop(RunOutcome::Completed);
    s.orchestrator.clone().resume_outbox().await;
    let sent = s.backend.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "sent after the restart");
    assert_eq!(sent[0].1.id, Some(MessageRef("msg_stable_0".into())));
    assert!(sent[0].1.replay, "as a replay, so it's read back");
    assert!(s.snapshot(0).await.queue.is_empty());

    let held = returned_at_stop(RunOutcome::Interrupted {
        reason: "stopped".into(),
    });
    held.orchestrator.clone().resume_outbox().await;
    assert!(held.sent().is_empty(), "held after Stop, as before");
    assert_eq!(held.snapshot(0).await.queue.len(), 1);
}

/// Regression: the backend's run ended before the Busy answer came back, so
/// nothing was left to send the message. Both orders now converge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_answer_after_the_backends_run_ended_still_sends() {
    let s = idle_thread().await;
    s.backend.hold_next.store(true, Ordering::SeqCst);
    let sending = s.spawn("m0", send_command(&s, "must go"));
    tokio::time::timeout(Duration::from_secs(5), s.backend.entered.notified())
        .await
        .unwrap();
    // The backend's own work ends while the Busy answer is still on its way.
    backend_finishes(&s, RunOutcome::Completed).await;
    // The answer still says Busy, as it was decided before the work ended.
    s.backend.busy_once.store(true, Ordering::SeqCst);
    s.backend.release.notify_one();
    sending.await.unwrap().unwrap();
    assert!(
        sent_within(&s, 1).await,
        "no other event was needed: {:?}",
        s.backend.attempts.lock().unwrap()
    );
    assert_eq!(s.intents(), [("must go".to_owned(), Intent::Start)]);
}

/// Regression: a replay that met a busy backend lost its uncertainty. It
/// comes back marked as possibly received, still goes as a replay (so the backend reads back
/// what it may have finished), and keeps its first id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_the_backend_was_too_busy_for_stays_a_replay() {
    let s = after_a_crash(1);
    s.backend.busy.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    let queue = s.snapshot(0).await.queue;
    assert_eq!(queue.len(), 1);
    assert!(queue[0].returned && queue[0].maybe_received);
    s.backend.busy.store(false, Ordering::SeqCst);
    backend_finishes(&s, RunOutcome::Completed).await;
    assert!(sent_within(&s, 1).await);
    let sent = s.backend.sent.lock().unwrap()[0].1.clone();
    assert_eq!(sent.id, Some(MessageRef("msg_stable_0".into())));
    assert!(sent.replay, "it still owes a read-back");
}

/// Regression: when the backend's own work was stopped, a waiting replay
/// was marked Refused, though it may have arrived before the restart. Now it waits in the queue,
/// as queued messages do after Stop, still marked as possibly received; it can't be edited, and
/// Send now sends it as a replay with its first id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_replay_is_never_called_refused() {
    let s = after_a_crash(1);
    s.backend.busy.store(true, Ordering::SeqCst);
    s.orchestrator.clone().resume_outbox().await;
    s.backend.busy.store(false, Ordering::SeqCst);
    backend_finishes(
        &s,
        RunOutcome::Interrupted {
            reason: "stopped".into(),
        },
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(s.sent().is_empty(), "the queue holds after Stop");
    let snapshot = s.snapshot(0).await;
    assert!(snapshot.undelivered.is_empty(), "not Refused, not anything else");
    let id = snapshot.queue[0].id.clone();
    assert!(snapshot.queue[0].maybe_received);
    let edit = Command::QueueUpdate {
        thread: s.threads[0].clone(),
        id: id.clone(),
        text: "changed".into(),
    };
    assert_eq!(
        s.orchestrator.handle("edit".into(), edit).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    let now = Command::QueueSendNow {
        thread: s.threads[0].clone(),
        id,
    };
    s.orchestrator.handle("now".into(), now).await.unwrap();
    let sent = s.backend.sent.lock().unwrap()[0].1.clone();
    assert_eq!(sent.id, Some(MessageRef("msg_stable_0".into())));
    assert!(sent.replay);
}

fn send_command(s: &Setup, text: &str) -> Command {
    Command::MessageSend {
        thread: s.threads[0].clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    }
}

/// Only what the user steers joins a run going; a message the backend was too busy for keeps its
/// place ahead of what was queued after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_steer_joins_and_waiting_messages_keep_their_order() {
    let s = idle_thread().await;
    s.send("m1", "starts", Delivery::Queue).await.unwrap();
    s.send("m2", "steered", Delivery::Steer).await.unwrap();
    assert_eq!(
        s.intents(),
        [
            ("starts".to_owned(), Intent::Start),
            ("steered".to_owned(), Intent::Steer)
        ]
    );
    s.finish(RunOutcome::Completed).await;
    s.backend.sent.lock().unwrap().clear();

    s.backend.busy.store(true, Ordering::SeqCst);
    s.send("m3", "first", Delivery::Queue).await.unwrap();
    s.send("m4", "second", Delivery::Queue).await.unwrap();
    let queue: Vec<String> = s.snapshot(0).await.queue.into_iter().map(|m| m.text).collect();
    assert_eq!(queue, ["first", "second"]);
    s.backend.busy.store(false, Ordering::SeqCst);
    backend_finishes(&s, RunOutcome::Completed).await;
    assert!(sent_within(&s, 1).await);
    assert_eq!(
        s.intents(),
        [("first".to_owned(), Intent::Start)],
        "the rest waits behind it"
    );
    run_finishes(&s, RunOutcome::Completed).await;
    assert!(sent_within(&s, 2).await);
    assert_eq!(
        s.intents(),
        [
            ("first".to_owned(), Intent::Start),
            ("second".to_owned(), Intent::Start)
        ]
    );
}

/// A thread with an earlier delivered message, then a message back in the queue (linked, with an
/// attachment) after a run that was stopped.
fn earlier_then_returned() -> (Setup, TurnItemId) {
    let (dir, threads, items) = crashed(1);
    let earlier = TurnItemId("earlier-item".into());
    {
        let mut store = Store::open(&dir.path().join("db")).unwrap();
        let run = store.running_runs().unwrap().remove(0);
        // The crash-time message moves after an earlier one that went through.
        let mut linked = store.item(&items[0]).unwrap().unwrap();
        linked.ordinal = 1;
        {
            let conn = rusqlite::Connection::open(dir.path().join("db")).unwrap();
            conn.execute(
                "UPDATE items SET ordinal = 1, json = ?2 WHERE id = ?1",
                rusqlite::params![linked.id.as_str(), serde_json::to_string(&linked).unwrap()],
            )
            .unwrap();
        }
        let first = TurnItem {
            id: earlier.clone(),
            thread: threads[0].clone(),
            run: Some(run.id.clone()),
            ordinal: 0,
            status: ItemStatus::Completed,
            body: TurnItemBody::UserMessage {
                text: "earlier".into(),
                attachments: Vec::new(),
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let message = ftll_protocol::QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            id: "que_back".into(),
            text: "pending-0".into(),
            attachments: vec![ftll_protocol::AttachmentMeta {
                name: "note.txt".into(),
                kind: ftll_protocol::AttachmentKind::File,
                size: Some(11),
                mime: Some("text/plain".into()),
            }],
            error: None,
            returned: true,
            maybe_received: true,
            item: Some(items[0].clone()),
        };
        store
            .append(Batch {
                events: vec![
                    Event::ItemUpserted { item: first },
                    Event::QueueReturned {
                        thread: threads[0].clone(),
                        message,
                    },
                    Event::RunFinished {
                        thread: threads[0].clone(),
                        run: run.id,
                        outcome: RunOutcome::Interrupted {
                            reason: "stopped".into(),
                        },
                    },
                ],
                ..Batch::default()
            })
            .unwrap();
        store.set_message_ref(&earlier, "msg_earlier").unwrap();
    }
    (restart(dir, threads, items), earlier)
}

/// Regression: rewinding to an earlier message deleted a returned message's
/// item, row and bytes but left its queue entry, which then went as text alone. Now the entry
/// becomes an ordinary queued message that keeps its bytes, and goes as a new message (the rewind
/// took the old one out of the session).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rewind_past_a_returned_message_keeps_its_attachments() {
    let (s, earlier) = earlier_then_returned();
    let rewind = Command::ThreadRewind {
        thread: s.threads[0].clone(),
        item: earlier,
    };
    s.orchestrator.handle("rewind".into(), rewind).await.unwrap();
    let queue = s.snapshot(0).await.queue;
    assert_eq!(queue.len(), 1, "the queued message stays");
    assert!(
        queue[0].item.is_none() && !queue[0].maybe_received,
        "no longer linked: {:?}",
        queue[0]
    );
    let now = Command::QueueSendNow {
        thread: s.threads[0].clone(),
        id: queue[0].id.clone(),
    };
    s.orchestrator.handle("now".into(), now).await.unwrap();
    let sent = s.backend.sent.lock().unwrap()[0].1.clone();
    assert_eq!(
        sent.files,
        [PromptFile::Bytes {
            name: "note.txt".into(),
            mime: "text/plain".into(),
            data: b"saved bytes".to_vec().into()
        }],
        "it went with its attachment"
    );
    assert_ne!(
        sent.id,
        Some(MessageRef("msg_stable_0".into())),
        "as a new message"
    );
    assert!(!sent.replay);
}

/// A queued message whose link broke can't go without what it was sent
/// with; it says so instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broken_link_is_refused_not_sent_without_its_bytes() {
    let s = returned_at_stop(RunOutcome::Interrupted {
        reason: "stopped".into(),
    });
    {
        let conn = rusqlite::Connection::open(s.dir.path().join("db")).unwrap();
        conn.execute("DELETE FROM outbox", []).unwrap();
    }
    let now = Command::QueueSendNow {
        thread: s.threads[0].clone(),
        id: "que_back".into(),
    };
    let refused = s.orchestrator.handle("now".into(), now).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert!(s.sent().is_empty());
}

/// Regression: after `/clear`, a returned message went to the new session
/// but stayed in its old place, before the clear, where it couldn't be rewound to. Now it goes as
/// a new item of the new session, with its bytes; the original stays discarded if it may have
/// reached the old session, and goes if it never did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_returned_message_sent_after_a_clear_belongs_to_the_new_session() {
    for maybe_received in [true, false] {
        let s = returned_at_stop_with(
            RunOutcome::Interrupted {
                reason: "stopped".into(),
            },
            maybe_received,
        );
        let clear = Command::ThreadClear {
            thread: s.threads[0].clone(),
        };
        s.orchestrator.handle("clear".into(), clear).await.unwrap();
        let now = Command::QueueSendNow {
            thread: s.threads[0].clone(),
            id: "que_back".into(),
        };
        let Reply::MessageSent { item, .. } = s.orchestrator.handle("now".into(), now).await.unwrap() else {
            panic!("it starts a run")
        };
        let (session, prompt) = s.backend.sent.lock().unwrap()[0].clone();
        assert_eq!(session.0, "fresh");
        assert!(!prompt.replay);
        assert_eq!(prompt.files.len(), 1, "with its bytes");
        assert_ne!(item, s.items[0], "a new item");
        let snapshot = s.snapshot(0).await;
        let new = snapshot.items.iter().find(|i| i.id == item).unwrap();
        assert!(
            snapshot.session_from.is_some_and(|from| new.ordinal >= from),
            "after the clear"
        );
        let original = snapshot.items.iter().find(|i| i.id == s.items[0]);
        if maybe_received {
            assert!(original.is_some());
            assert_eq!(
                snapshot.undelivered[0].state,
                DeliveryState::Discarded { maybe_received: true }
            );
        } else {
            assert!(original.is_none(), "never sent, it goes");
        }
        s.orchestrator
            .on_backend(vec![ftll_backend::BackendEvent {
                session: SessionId("fresh".into()),
                run: None,
                kind: ftll_backend::BackendEventKind::RunFinished {
                    outcome: RunOutcome::Completed,
                },
            }])
            .await;
        let rewind = Command::ThreadRewind {
            thread: s.threads[0].clone(),
            item,
        };
        assert!(
            s.orchestrator.handle("rewind".into(), rewind).await.is_ok(),
            "the new message can be rewound to"
        );
    }
}
