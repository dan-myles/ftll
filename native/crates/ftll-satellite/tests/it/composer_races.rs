//! Regressions from the review of #5: the composer's commands racing each other and a restart.
//! Each case pauses one command at a backend call and sends another meanwhile. Before the fix,
//! each of these lost or duplicated a message or left a thread stuck running.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ftll_backend::{
    Backend, BackendEvent, BackendEventKind, Capabilities, MessageRef, Prompt, PromptFile, Result, SessionId,
    StartSession,
};
use ftll_protocol::RunId;
use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    ApprovalDecision, ApprovalId, Attachment, Command, ErrorCode, Reply, RequestId, RunOutcome, ThreadId,
    ThreadSnapshot, ThreadStatus, TurnItemBody,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::Store;
use tokio::sync::Notify;

/// Holds whoever calls [`Pause::wait`] until [`Pause::release`].
#[derive(Default)]
struct Pause {
    entered: AtomicUsize,
    open: Mutex<bool>,
    changed: Condvar,
}

impl Pause {
    fn wait(&self) {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }

    async fn entered(&self, n: usize) {
        for _ in 0..500 {
            if self.entered.load(Ordering::SeqCst) >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("nothing reached the pause");
    }

    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

#[derive(Default)]
struct Mock {
    sent: Mutex<Vec<(SessionId, Sent)>>,
    /// Pauses a command between its first reads and its commit.
    pause: Mutex<Option<Arc<Pause>>>,
    sessions: AtomicUsize,
    hang_send: AtomicBool,
    send_entered: Notify,
    hang_rewind: AtomicBool,
    rewind_entered: Notify,
    release_rewind: Notify,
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
        let pause = self.pause.lock().unwrap().clone();
        if let Some(pause) = pause {
            pause.wait();
        }
        Capabilities {
            steer: true,
            rewind: true,
            ..Capabilities::default()
        }
    }

    async fn start_session(&self, _: StartSession) -> Result<SessionId> {
        Ok(SessionId(format!(
            "s{}",
            self.sessions.fetch_add(1, Ordering::SeqCst)
        )))
    }

    async fn send(
        &self,
        session: &SessionId,
        _run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> Result<()> {
        if self.hang_send.load(Ordering::SeqCst) {
            self.send_entered.notify_one();
            std::future::pending::<()>().await;
        }
        let sent = Sent {
            id: Some(message.clone()),
            prompt,
        };
        self.sent.lock().unwrap().push((session.clone(), sent));
        Ok(())
    }

    async fn interrupt(&self, _: &SessionId, _run: &RunId) -> Result<()> {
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

    async fn prepare_session(&self, _: &SessionId) -> Result<()> {
        Ok(())
    }

    async fn rewind(&self, _: &SessionId, _: &MessageRef) -> Result<()> {
        if self.hang_rewind.load(Ordering::SeqCst) {
            self.rewind_entered.notify_one();
            self.release_rewind.notified().await;
        }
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
        run_command,
        compact,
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
    thread: ThreadId,
    data: tempfile::TempDir,
    _project: tempfile::TempDir,
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn request() -> RequestId {
    RequestId(format!("race{}", NEXT.fetch_add(1, Ordering::SeqCst)))
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::MessageSend {
        thread: thread.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    }
}

async fn setup() -> Setup {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let backend = Arc::new(Mock::default());
    let store = Store::open(&data.path().join("db")).unwrap();
    let orchestrator = Orchestrator::new(store, Some(backend.clone())).unwrap();
    let add = Command::ProjectAdd {
        path: project.path().to_string_lossy().into(),
    };
    let Ok(Reply::Project { project: added }) = orchestrator.handle(request(), add).await else {
        panic!("project.add")
    };
    let create = Command::ThreadCreate {
        project: added.id,
        title: None,
        model: None,
        workspace: Default::default(),
    };
    let Ok(Reply::Thread { thread }) = orchestrator.handle(request(), create).await else {
        panic!("thread.create")
    };
    Setup {
        orchestrator,
        backend,
        thread: thread.id,
        data,
        _project: project,
    }
}

impl Setup {
    async fn command(&self, command: Command) -> std::result::Result<Reply, ftll_protocol::RpcError> {
        self.orchestrator.handle(request(), command).await
    }

    fn spawn(
        &self,
        command: Command,
    ) -> tokio::task::JoinHandle<std::result::Result<Reply, ftll_protocol::RpcError>> {
        let orchestrator = self.orchestrator.clone();
        tokio::spawn(async move { orchestrator.handle(request(), command).await })
    }

    /// Pauses the next command at its backend capability check.
    fn pause(&self) -> Arc<Pause> {
        let pause = Arc::new(Pause::default());
        *self.backend.pause.lock().unwrap() = Some(pause.clone());
        pause
    }

    async fn finish(&self, session: &str) {
        let event = BackendEvent {
            session: SessionId(session.into()),
            run: None,
            kind: BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        };
        self.orchestrator.on_backend(vec![event]).await;
    }

    async fn snapshot(&self) -> ThreadSnapshot {
        let thread = self.thread.clone();
        self.orchestrator
            .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap())
            .await
    }

    fn sent_texts(&self) -> Vec<String> {
        self.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|(_, p)| p.text.clone())
            .collect()
    }

    async fn queue(&self, text: &str) -> ftll_protocol::QueuedId {
        match self.command(send(&self.thread, text)).await {
            Ok(Reply::MessageQueued { id }) => id,
            other => panic!("expected {text:?} to queue, got {other:?}"),
        }
    }
}

/// Lets a spawned command get as far as it can while another is paused.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn two_send_nows_of_one_entry_send_it_once() {
    let s = setup().await;
    s.command(send(&s.thread, "first")).await.unwrap();
    let id = s.queue("second").await;
    let pause = s.pause();
    let send_now = || Command::QueueSendNow {
        thread: s.thread.clone(),
        id: id.clone(),
    };
    let (a, b) = (s.spawn(send_now()), s.spawn(send_now()));
    pause.entered(1).await;
    settle().await;
    pause.release();
    let outcomes = [a.await.unwrap(), b.await.unwrap()];
    let sent = s.sent_texts().iter().filter(|t| *t == "second").count();
    assert_eq!(sent, 1, "the entry went once: {outcomes:?}");
    assert!(
        outcomes.iter().any(
            |o| matches!(o, Err(e) if e.code == ErrorCode::NotFound && e.message.contains("already sent"))
        ),
        "the loser is told the entry is gone: {outcomes:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_removal_during_send_now_fails_instead_of_both_happening() {
    let s = setup().await;
    s.command(send(&s.thread, "first")).await.unwrap();
    let id = s.queue("second").await;
    let pause = s.pause();
    let sending = s.spawn(Command::QueueSendNow {
        thread: s.thread.clone(),
        id: id.clone(),
    });
    pause.entered(1).await;
    let removing = s.spawn(Command::QueueRemove {
        thread: s.thread.clone(),
        id,
    });
    settle().await;
    pause.release();
    assert!(sending.await.unwrap().is_ok());
    let removed = removing.await.unwrap();
    assert!(
        matches!(&removed, Err(e) if e.code == ErrorCode::NotFound),
        "removing a message already on its way fails: {removed:?}"
    );
    assert_eq!(s.sent_texts(), ["first", "second"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn two_queued_sends_to_an_idle_thread_start_one_run_and_queue_the_other() {
    let s = setup().await;
    let pause = s.pause();
    let (a, b) = (s.spawn(send(&s.thread, "one")), s.spawn(send(&s.thread, "two")));
    pause.entered(1).await;
    settle().await;
    pause.release();
    let replies = [a.await.unwrap().unwrap(), b.await.unwrap().unwrap()];
    assert!(
        replies.iter().any(|r| matches!(r, Reply::MessageSent { .. })),
        "{replies:?}"
    );
    assert!(
        replies.iter().any(|r| matches!(r, Reply::MessageQueued { .. })),
        "the other queued instead of steering: {replies:?}"
    );
    assert_eq!(s.sent_texts().len(), 1);
    assert_eq!(s.snapshot().await.queue.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_new_message_waits_behind_a_queue_that_is_about_to_send() {
    let s = setup().await;
    s.command(send(&s.thread, "first")).await.unwrap();
    s.queue("queued earlier").await;
    // The run completes; the drain hasn't run yet (`on_backend` alone doesn't start it).
    s.finish("s0").await;
    let reply = s.command(send(&s.thread, "typed now")).await.unwrap();
    assert!(matches!(reply, Reply::MessageQueued { .. }), "got {reply:?}");
    assert_eq!(
        s.sent_texts(),
        ["first", "queued earlier"],
        "the queue went first"
    );
    let left: Vec<String> = s.snapshot().await.queue.into_iter().map(|m| m.text).collect();
    assert_eq!(left, ["typed now"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_queued_attachment_survives_a_restart_at_the_backend_call() {
    let s = setup().await;
    s.command(send(&s.thread, "first")).await.unwrap();
    let queued = Command::MessageSend {
        thread: s.thread.clone(),
        text: "second".into(),
        attachments: vec![Attachment::Inline {
            name: "note.txt".into(),
            mime: "text/plain".into(),
            data: b"keep this".to_vec().into(),
        }],
        delivery: Delivery::Queue,
    };
    let Ok(Reply::MessageQueued { id }) = s.command(queued).await else {
        panic!("queued")
    };
    s.finish("s0").await;
    s.backend.hang_send.store(true, Ordering::SeqCst);
    let retried = request();
    let command = Command::QueueSendNow {
        thread: s.thread.clone(),
        id,
    };
    let task = {
        let (orchestrator, request, command) = (s.orchestrator.clone(), retried.clone(), command.clone());
        tokio::spawn(async move { orchestrator.handle(request, command).await })
    };
    s.backend.send_entered.notified().await;
    task.abort();
    let _ = task.await;

    let backend = Arc::new(Mock::default());
    let store = Store::open(&s.data.path().join("db")).unwrap();
    let reopened = Orchestrator::new(store, Some(backend.clone())).unwrap();
    reopened.clone().resume_outbox().await;
    let sent = backend.sent.lock().unwrap().clone();
    assert_eq!(
        sent.len(),
        1,
        "the message the backend never got went after the restart"
    );
    let (_, prompt) = &sent[0];
    assert_eq!(prompt.text, "second");
    assert_eq!(
        prompt.files,
        [PromptFile::Bytes {
            name: "note.txt".into(),
            mime: "text/plain".into(),
            data: b"keep this".to_vec().into()
        }]
    );
    let first_id = s.backend.sent.lock().unwrap()[0].1.id.clone();
    assert_ne!(prompt.id, first_id);
    reopened.clone().resume_outbox().await;
    assert_eq!(
        backend.sent.lock().unwrap().len(),
        1,
        "delivered once, then gone from the outbox"
    );
    let reply = reopened.handle(retried, command).await.unwrap();
    assert!(
        matches!(reply, Reply::MessageSent { .. }),
        "a retry gets the first reply: {reply:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_send_during_a_rewind_waits_and_survives_it() {
    let s = setup().await;
    let Ok(Reply::MessageSent { item, .. }) = s.command(send(&s.thread, "old")).await else {
        panic!("sent")
    };
    s.finish("s0").await;
    s.backend.hang_rewind.store(true, Ordering::SeqCst);
    let rewinding = s.spawn(Command::ThreadRewind {
        thread: s.thread.clone(),
        item,
    });
    s.backend.rewind_entered.notified().await;
    let sending = s.spawn(send(&s.thread, "new"));
    settle().await;
    s.backend.release_rewind.notify_one();
    assert!(rewinding.await.unwrap().is_ok());
    assert!(matches!(sending.await.unwrap(), Ok(Reply::MessageSent { .. })));
    let users: Vec<String> = s
        .snapshot()
        .await
        .items
        .into_iter()
        .filter_map(|i| match i.body {
            TurnItemBody::UserMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(
        users,
        ["new"],
        "the rewind took the old message and left the new one"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_clear_during_a_send_waits_for_it_and_the_thread_finishes() {
    let s = setup().await;
    let pause = s.pause();
    let sending = s.spawn(send(&s.thread, "before clear"));
    pause.entered(1).await;
    let clearing = s.spawn(Command::ThreadClear {
        thread: s.thread.clone(),
    });
    settle().await;
    pause.release();
    assert!(sending.await.unwrap().is_ok());
    let cleared = clearing.await.unwrap();
    assert!(
        matches!(&cleared, Err(e) if e.code == ErrorCode::Conflict),
        "clear waits for the agent instead of swapping the session under it: {cleared:?}"
    );
    assert_eq!(s.backend.sent.lock().unwrap()[0].0, SessionId("s0".into()));
    s.finish("s0").await;
    assert_eq!(s.snapshot().await.thread.status, ThreadStatus::Idle);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn messages_from_before_a_clear_cannot_be_rewound() {
    let s = setup().await;
    let Ok(Reply::MessageSent { item, .. }) = s.command(send(&s.thread, "old")).await else {
        panic!("sent")
    };
    s.finish("s0").await;
    s.command(Command::ThreadClear {
        thread: s.thread.clone(),
    })
    .await
    .unwrap();
    assert!(s.snapshot().await.session_from.is_some());
    let rewound = s
        .command(Command::ThreadRewind {
            thread: s.thread.clone(),
            item,
        })
        .await;
    assert!(
        matches!(&rewound, Err(e) if e.code == ErrorCode::Unsupported && e.message.contains("/clear")),
        "got {rewound:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_queued_file_that_disappears_holds_the_queue_with_its_error() {
    let s = setup().await;
    let project = s._project.path().to_path_buf();
    std::fs::write(project.join("notes.txt"), "x").unwrap();
    s.command(send(&s.thread, "first")).await.unwrap();
    let queued = Command::MessageSend {
        thread: s.thread.clone(),
        text: "read the notes".into(),
        attachments: vec![Attachment::Path {
            path: "notes.txt".into(),
        }],
        delivery: Delivery::Queue,
    };
    assert!(matches!(s.command(queued).await, Ok(Reply::MessageQueued { .. })));
    s.queue("after it").await;
    std::fs::remove_file(project.join("notes.txt")).unwrap();
    s.finish("s0").await;
    s.orchestrator.clone().drain_queue(s.thread.clone()).await;
    let queue = s.snapshot().await.queue;
    assert_eq!(queue.len(), 2, "nothing went");
    assert!(
        queue[0].error.as_deref().is_some_and(|e| e.contains("notes.txt")),
        "{queue:?}"
    );
    assert_eq!(s.sent_texts(), ["first"]);
}
