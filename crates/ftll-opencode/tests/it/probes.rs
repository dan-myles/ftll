//! The eighth review's probes of the session task, kept as they were written: a stand-in OpenCode
//! (`Server`) drives one session task directly, and each test asserts what must hold.
use ftll_backend::{BackendError, BackendEvent, BackendEventKind as K, Result, SessionId};
use ftll_opencode::{
    api::{Api, Call},
    session::{Input, Options, Shared, Work},
};
use ftll_protocol::{ApprovalDecision, ApprovalId, RunId, RunOutcome};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Default)]
struct State {
    seq: u64,
    active: bool,
    messages: Vec<Value>, // newest first
    permissions: Vec<Value>,
    inbox: Vec<String>,
    prompts: Vec<String>,
    interrupts: usize,
    cancel_fails: bool,
    interrupt_fails: bool,
    /// OpenCode answers the interrupt with an error: settled.
    interrupt_refused: bool,
    /// Reads of pending permissions that fail before one answers.
    permission_reads_fail: usize,
    /// Reads of the history stop at their bounds before reaching where they were asked to.
    history_cut: bool,
    delayed_prompts: bool,
    answers: Vec<oneshot::Sender<Result<()>>>,
    seq_reads: usize,
    churn: bool,
}
#[derive(Clone)]
struct Server(Arc<Mutex<State>>);
impl Server {
    fn read<T: Send + 'static>(&self, f: impl FnOnce(&mut State) -> T + Send + 'static) -> Call<T> {
        let state = self.0.clone();
        Box::pin(async move { Ok(f(&mut state.lock().unwrap())) })
    }
}
impl Api for Server {
    fn create_session(&self, _: String, _: Option<String>) -> Call<SessionId> {
        self.read(|_| SessionId("s".into()))
    }
    fn prompt(&self, _: SessionId, id: String, _: ftll_backend::Prompt) -> Call<()> {
        let state = self.0.clone();
        Box::pin(async move {
            let rx = {
                let mut s = state.lock().unwrap();
                s.prompts.push(id.clone());
                if s.delayed_prompts {
                    let (tx, rx) = oneshot::channel();
                    s.answers.push(tx);
                    Some(rx)
                } else {
                    s.seq += 1;
                    s.inbox.push(id);
                    None
                }
            };
            match rx {
                Some(rx) => rx.await.unwrap(),
                None => Ok(()),
            }
        })
    }
    fn interrupt(&self, _: SessionId) -> Call<bool> {
        let state = self.0.clone();
        Box::pin(async move {
            let mut s = state.lock().unwrap();
            s.interrupts += 1;
            if s.interrupt_refused {
                return Err(BackendError::Other(
                    "opencode session.interrupt returned HTTP 500".into(),
                ));
            }
            if s.interrupt_fails {
                // The request went out and its answer was lost: OpenCode may still act on it.
                Err(BackendError::InDoubt)
            } else {
                Ok(s.active)
            }
        })
    }
    fn cancel_prompt(&self, _: SessionId, id: String) -> Call<()> {
        let state = self.0.clone();
        Box::pin(async move {
            let mut s = state.lock().unwrap();
            if s.cancel_fails {
                Err(BackendError::Other(
                    "DELETE connection failed before effect".into(),
                ))
            } else {
                s.inbox.retain(|p| p != &id);
                s.seq += 1;
                Ok(())
            }
        })
    }
    fn reply_permission(&self, _: SessionId, _: ApprovalId, _: ApprovalDecision) -> Call<()> {
        self.read(|_| ())
    }
    fn active_sessions(&self) -> Call<HashSet<SessionId>> {
        self.read(|s| {
            if s.active {
                HashSet::from([SessionId("s".into())])
            } else {
                HashSet::new()
            }
        })
    }
    fn session_seq(&self, _: SessionId) -> Call<Option<u64>> {
        self.read(|s| {
            s.seq_reads += 1;
            if s.churn {
                s.seq += 1;
            }
            Some(s.seq)
        })
    }
    fn messages_back_to(&self, _: SessionId, _: Option<String>) -> Call<Vec<Value>> {
        self.read(|s| s.messages.clone())
    }
    fn history_back_to(&self, _: SessionId, _: Option<String>) -> Call<(Vec<Value>, bool)> {
        self.read(|s| (s.messages.clone(), !s.history_cut))
    }
    fn pending_permissions(&self, _: SessionId) -> Call<Vec<Value>> {
        let state = self.0.clone();
        Box::pin(async move {
            let mut s = state.lock().unwrap();
            if s.permission_reads_fail > 0 {
                s.permission_reads_fail -= 1;
                return Err(BackendError::Other("opencode permission.list: timed out".into()));
            }
            Ok(s.permissions.clone())
        })
    }
    fn pending_prompts(&self, _: SessionId) -> Call<Vec<String>> {
        self.read(|s| s.inbox.clone())
    }
    fn session_title(&self, _: SessionId) -> Call<Option<String>> {
        self.read(|_| None)
    }
    fn set_title(&self, _: SessionId, _: String) -> Call<()> {
        self.read(|_| ())
    }
    // Transcript: the probes run no subagents or shells.
    fn session_parent(&self, _: String) -> Call<ftll_opencode::routes::Lookup> {
        self.read(|_| ftll_opencode::routes::Lookup::Root)
    }
    fn messages_all(&self, _: SessionId) -> Call<Option<(Vec<Value>, bool)>> {
        self.read(|_| None)
    }
    fn shell_output(&self, _: String, _: Option<String>, _: u64) -> Call<(String, u64)> {
        self.read(|_| (String::new(), 0))
    }
}
struct H {
    state: Arc<Mutex<State>>,
    shared: Arc<Shared>,
    rx: mpsc::UnboundedReceiver<BackendEvent>,
}
async fn tick() {
    for _ in 0..40 {
        tokio::task::yield_now().await;
    }
}
impl H {
    async fn new() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::with_api(
            Arc::new(Server(state.clone())),
            tx,
            Options {
                wait_limit: Duration::from_secs(30),
                evict_after: Duration::from_secs(300),
                inbox: 1024,
            },
        ));
        shared.stream_up().await;
        Self { state, shared, rx }
    }
    async fn send(&mut self, run: &str) -> oneshot::Receiver<Result<()>> {
        let (done, rx) = oneshot::channel();
        self.shared
            .session(&SessionId("s".into()))
            .send(Input::Send {
                run: RunId(run.into()),
                work: Work::Prompt {
                    id: ftll_opencode::ids::ascending_id("msg"),
                    prompt: run.into(),
                },
                done,
            })
            .await
            .unwrap();
        tick().await;
        rx
    }
    async fn stop(&self, run: &str) {
        let (done, rx) = oneshot::channel();
        self.shared
            .session(&SessionId("s".into()))
            .send(Input::Stop {
                run: RunId(run.into()),
                done,
            })
            .await
            .unwrap();
        rx.await.unwrap().unwrap();
        tick().await;
    }
    fn id(&self, n: usize) -> String {
        self.state.lock().unwrap().prompts[n].clone()
    }
    fn events(&mut self) -> Vec<BackendEvent> {
        let mut out = vec![];
        while let Ok(e) = self.rx.try_recv() {
            out.push(e)
        }
        out
    }
    async fn event(&self, kind: &str, mut data: Value, durable: bool) {
        data["sessionID"] = json!("s");
        let mut event = json!({"type":kind,"data":data});
        if durable {
            let mut s = self.state.lock().unwrap();
            s.seq += 1;
            event["durable"] = json!({"aggregateID":"s","seq":s.seq,"version":1});
        }
        self.shared.live(event).await;
        tick().await;
    }
    async fn start(&self) {
        self.state.lock().unwrap().active = true;
        self.event("session.execution.started", json!({}), true).await;
    }
    async fn deliver(&self, id: &str) {
        {
            let mut s = self.state.lock().unwrap();
            s.inbox.retain(|p| p != id);
            s.messages
                .insert(0, json!({"id":id,"type":"user","text":"prompt"}));
        }
        self.event("session.inbox.delivered", json!({"inboxID":id}), true)
            .await;
    }
    async fn begin(&mut self, run: &str) {
        let rx = self.send(run).await;
        rx.await.unwrap().unwrap();
        let n = self.state.lock().unwrap().prompts.len() - 1;
        let id = self.id(n);
        self.start().await;
        self.deliver(&id).await;
        self.events();
    }
    async fn ask(&self) {
        let request = json!({"id":"per_A","sessionID":"s","action":"shell","resources":["echo hi"],"source":{"type":"tool","id":"tool_A","messageID":"assistant_A"}});
        self.state.lock().unwrap().permissions = vec![request.clone()];
        self.event("permission.asked", request, false).await;
    }
    fn stored_end(&self, active: bool) -> u64 {
        let mut s = self.state.lock().unwrap();
        s.active = active;
        s.permissions.clear();
        s.seq += 1;
        let seq = s.seq;
        s.messages.insert(
            0,
            json!({"id":format!("idle_{seq}"),"type":"idle","outcome":"succeeded"}),
        );
        seq
    }
    async fn gap(&self) {
        self.shared.stream_down().await;
        tick().await;
        self.shared.stream_up().await;
        tick().await;
    }
}

#[tokio::test(start_paused = true)]
async fn settlement_snapshot_must_not_create_a_phantom_run() {
    let mut h = H::new().await;
    h.begin("A").await;
    // OpenCode commits terminal + idle, but isActive remains true through settled hook.
    let seq = h.stored_end(true);
    h.gap().await;
    h.state.lock().unwrap().active = false; // settle deletes coordinator entry without a durable event
    h.shared.live(json!({"type":"session.execution.succeeded","data":{"sessionID":"s"},"durable":{"aggregateID":"s","seq":seq,"version":1}})).await;
    tick().await;
    let events = h.events();
    eprintln!("settlement events: {events:#?}");
    let rx = h.send("B").await;
    let result = rx.await.unwrap();
    assert!(
        result.is_ok(),
        "valid Send after settled period was refused: {result:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e.kind, K::RunStarted)),
        "invented period after marker"
    );
}

#[tokio::test(start_paused = true)]
async fn idle_read_must_not_release_a_lost_interrupt() {
    let mut h = H::new().await;
    h.begin("A").await;
    // A completes before a received, delayed session-wide interrupt is applied.
    h.stored_end(false);
    h.state.lock().unwrap().interrupt_fails = true;
    h.stop("A").await;
    let _rx = h.send("B").await;
    let s = h.state.lock().unwrap();
    eprintln!("interrupts={}, prompts={:?}", s.interrupts, s.prompts);
    assert_eq!(
        s.prompts.len(),
        1,
        "B dispatched while timed-out remote interrupt can still land"
    );
}

#[tokio::test(start_paused = true)]
async fn failed_delete_must_not_interrupt_with_a_pending_steer() {
    let mut h = H::new().await;
    h.send("P").await.await.unwrap().unwrap();
    h.start().await;
    h.ask().await;
    h.state.lock().unwrap().cancel_fails = true;
    h.stop("P").await;
    let s = h.state.lock().unwrap();
    eprintln!("interrupts={}, pending={:?}", s.interrupts, s.inbox);
    assert_eq!(
        s.interrupts, 0,
        "interrupt(resume=true) can restart the uncancelled prompt"
    );
}

#[tokio::test(start_paused = true)]
async fn an_asking_period_must_not_claim_a_prompt_that_a_successor_takes() {
    let mut h = H::new().await;
    h.send("P").await.await.unwrap().unwrap();
    let id = h.id(0);
    h.start().await;
    h.ask().await;
    // The ask is allowed, but the step fails before the next promotion; pending wake starts B.
    h.state.lock().unwrap().permissions.clear();
    h.event(
        "permission.replied",
        json!({"requestID":"per_A","reply":"once"}),
        false,
    )
    .await;
    h.event(
        "session.execution.failed",
        json!({"error":{"type":"unknown","message":"model stream failed"}}),
        true,
    )
    .await;
    h.start().await;
    h.deliver(&id).await;
    h.event("session.execution.succeeded", json!({}), true).await;
    let events = h.events();
    eprintln!("claim events: {events:#?}");
    assert!(
        events.iter().any(|e| e.run.as_ref() == Some(&RunId("P".into()))
            && matches!(
                e.kind,
                K::RunFinished {
                    outcome: RunOutcome::Completed
                }
            )),
        "delivered P's actual successful period was assigned to another run"
    );
}

#[tokio::test(start_paused = true)]
async fn a_restart_must_not_fail_a_prompt_still_in_the_durable_inbox() {
    let mut h = H::new().await;
    h.send("P").await.await.unwrap().unwrap();
    h.shared.server_down("server died").await;
    tick().await;
    h.shared.server_up(Arc::new(Server(h.state.clone())), None).await;
    h.shared.stream_up().await;
    tick().await;
    tokio::time::advance(Duration::from_secs(121)).await;
    tick().await;
    let events = h.events();
    eprintln!(
        "restart events: {events:#?}; pending={:?}",
        h.state.lock().unwrap().inbox
    );
    assert!(
        !events.iter().any(|e| matches!(e.kind, K::RunFinished { .. }))
            || h.state.lock().unwrap().inbox.is_empty(),
        "run ended while its durable prompt remains able to execute on next wake"
    );
}

#[tokio::test(start_paused = true)]
async fn an_old_prompt_answer_must_not_fail_the_next_prompt() {
    let mut h = H::new().await;
    h.state.lock().unwrap().delayed_prompts = true;
    let a = h.send("A").await;
    let id = h.id(0);
    h.start().await;
    h.deliver(&id).await;
    a.await.unwrap().unwrap();
    h.event("session.execution.succeeded", json!({}), true).await;
    h.stored_end(false);
    h.events();
    let mut b = h.send("B").await;
    let old = h.state.lock().unwrap().answers.remove(0);
    old.send(Err(BackendError::Other("A response lost".into())))
        .unwrap();
    tick().await;
    let answer = b.try_recv();
    let events = h.events();
    eprintln!("B answer={answer:?}, events={events:#?}");
    assert!(
        matches!(answer, Err(oneshot::error::TryRecvError::Empty)),
        "A response was applied to B's outstanding request"
    );
}

#[tokio::test(start_paused = true)]
async fn an_idle_standalone_permission_must_not_be_lost() {
    let mut h = H::new().await;
    h.ask().await;
    let events = h.events();
    assert!(
        events.iter().any(|e| matches!(e.kind, K::Item { .. })),
        "supported standalone permission.create ask was silently dropped"
    );
}

/// S2-1 (approvals review): a standalone ask that arrives late, after OpenCode stopped holding
/// it, shows and is checked. The check fails: a read-back is owed, and it closes the card, which
/// nothing else would. And one whose server dies closes with it.
#[tokio::test(start_paused = true)]
async fn a_late_standalone_ask_whose_check_fails_is_closed_by_a_read() {
    let mut h = H::new().await;
    h.state.lock().unwrap().permission_reads_fail = 1;
    let request = json!({"id":"per_late","sessionID":"s","action":"shell","resources":["ls"]});
    h.event("permission.asked", request, false).await;
    tokio::time::advance(Duration::from_secs(1)).await;
    tick().await;
    let statuses: Vec<_> = h
        .events()
        .into_iter()
        .filter_map(|e| match e.kind {
            K::Item { key, status, .. } if key.contains("per_late") => Some(status),
            _ => None,
        })
        .collect();
    assert_eq!(
        statuses.first(),
        Some(&ftll_protocol::ItemStatus::Running),
        "it showed"
    );
    assert!(
        statuses
            .last()
            .is_some_and(|status| *status != ftll_protocol::ItemStatus::Running),
        "the read-back closed the card: {statuses:?}"
    );

    // From the spine's report: a standalone card whose ask died with its server closes too.
    let request = json!({"id":"per_dies","sessionID":"s","action":"shell","resources":["ls"]});
    h.state.lock().unwrap().permissions = vec![request.clone()];
    h.event("permission.asked", request, false).await;
    h.state.lock().unwrap().permissions.clear();
    h.shared.server_down("OpenCode stopped unexpectedly.").await;
    tick().await;
    let statuses: Vec<_> = h
        .events()
        .into_iter()
        .filter_map(|e| match e.kind {
            K::Item { key, status, .. } if key.contains("per_dies") => Some(status),
            _ => None,
        })
        .collect();
    assert!(
        statuses
            .last()
            .is_some_and(|status| *status != ftll_protocol::ItemStatus::Running),
        "the dead server's ask closed: {statuses:?}"
    );
}

/// Recovery (the 100-page read cap): a read-back that stops at its bounds before reaching where
/// FTLL left off says so at the top of the thread, rather than taking what it read as all there is.
#[tokio::test(start_paused = true)]
async fn a_read_back_cut_short_by_its_bounds_says_so() {
    let mut h = H::new().await;
    h.begin("A").await;
    h.stored_end(false);
    h.state.lock().unwrap().history_cut = true;
    h.gap().await;
    let notice = h.events().into_iter().any(|e| {
        matches!(&e.kind, K::Item { body: ftll_protocol::TurnItemBody::SystemNotice { message }, .. }
            if message.contains("older work from then isn't shown"))
    });
    assert!(notice, "the thread says older work isn't shown");
}

#[tokio::test(start_paused = true)]
async fn changing_seq_has_a_bounded_retry_and_recovers() {
    let mut h = H::new().await;
    h.state.lock().unwrap().churn = true;
    let _rx = h.send("P").await;
    assert_eq!(h.state.lock().unwrap().seq_reads, 8);
    assert!(h.state.lock().unwrap().prompts.is_empty());
    h.state.lock().unwrap().churn = false;
    tokio::time::advance(Duration::from_millis(201)).await;
    tick().await;
    assert_eq!(h.state.lock().unwrap().prompts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn persisted_seq_drops_old_events_across_a_server_swap() {
    let mut h = H::new().await;
    h.begin("A").await;
    let seq = h.stored_end(false);
    h.shared.server_down("died after A ended").await;
    tick().await;
    h.shared.server_up(Arc::new(Server(h.state.clone())), None).await;
    h.shared.stream_up().await;
    tick().await;
    h.events();
    h.shared
        .live(json!({"type":"session.execution.started","data":{"sessionID":"s"},"durable":{"seq":seq-1}}))
        .await;
    h.shared
        .live(json!({"type":"session.execution.succeeded","data":{"sessionID":"s"},"durable":{"seq":seq}}))
        .await;
    tick().await;
    assert!(h.events().is_empty());
    let b = h.send("B").await;
    assert!(b.await.unwrap().is_ok());
}

#[tokio::test(start_paused = true)]
async fn an_old_ephemeral_ask_must_not_be_attached_to_the_recovered_next_period() {
    let mut h = H::new().await;
    h.begin("A").await;
    h.shared.stream_down().await;
    tick().await;
    // New SSE connection is subscribed before the following server activity. Its frames are
    // buffered at the reader while the HTTP read-back overtakes them.
    h.shared.stream_up().await;
    h.stored_end(false);
    {
        let mut s = h.state.lock().unwrap();
        s.messages[0]["outcome"] = json!("failed");
        s.active = true;
        s.seq += 2;
        s.messages
            .insert(0, json!({"id":"assistant_B","type":"assistant","content":[]}));
    }
    tick().await;
    h.events();
    // A's permission.asked was published on that connection before its failure and B's start;
    // its delivery to FTLL was delayed behind recovery. It no longer exists in pending asks.
    h.event("permission.asked",json!({"id":"per_A","action":"shell","resources":["old command"],"source":{"type":"tool","id":"tool_A","messageID":"assistant_A"}}),false).await;
    let events = h.events();
    eprintln!("late ask events: {events:#?}");
    assert!(!events.iter().any(|e|matches!(&e.kind,K::Item{body:ftll_protocol::TurnItemBody::ApprovalRequest{approval,..},..} if approval.0=="per_A")),"A's ended permission was made an answerable item on B");
}

/// S2 (from the spine's final report): an interrupt whose answer was lost while its server lived
/// may still land on whatever runs next, so the session's prompts wait for that server to go. FTLL
/// asks for it to be retired once nothing else runs on it (here a stand-in for the supervisor
/// replaces it), and the next Send goes out on the new server. While another session still works,
/// the retirement waits for it.
#[tokio::test(start_paused = true)]
async fn a_lost_interrupt_answer_is_settled_by_retiring_the_server_once_it_is_quiet() {
    let mut h = H::new().await;
    h.begin("A").await;
    h.state.lock().unwrap().interrupt_fails = true;
    h.stop("A").await;
    // A ends (whether the interrupt did it isn't known); B must not go out on this server.
    h.stored_end(false);
    h.event("session.execution.interrupted", json!({"reason":"user"}), true)
        .await;
    h.state.lock().unwrap().interrupt_fails = false;
    // Another session is still working on the server: no retirement under it.
    h.shared
        .live(json!({"type":"session.execution.started","data":{"sessionID":"other"},"durable":{"aggregateID":"other","seq":1,"version":1}}))
        .await;
    tick().await;
    let b = h.send("B").await;
    assert_eq!(h.state.lock().unwrap().prompts.len(), 1, "B waits");
    assert!(h.shared.retirement_wanted());
    let supervisor = {
        let (shared, state) = (h.shared.clone(), h.state.clone());
        tokio::spawn(async move {
            shared.retirement_due().await;
            shared
                .server_down("OpenCode restarted to settle a Stop it never answered.")
                .await;
            shared.server_up(Arc::new(Server(state)), None).await;
            shared.stream_up().await;
        })
    };
    tick().await;
    assert!(
        !supervisor.is_finished(),
        "the other session's work holds the server"
    );
    h.shared
        .live(json!({"type":"session.execution.succeeded","data":{"sessionID":"other"},"durable":{"aggregateID":"other","seq":2,"version":1}}))
        .await;
    tick().await;
    tokio::time::advance(Duration::from_secs(1)).await;
    tick().await;
    assert!(supervisor.is_finished(), "retired once quiet");
    assert!(!h.shared.retirement_wanted());
    assert_eq!(
        h.state.lock().unwrap().prompts.len(),
        2,
        "B went out once the lost interrupt was settled"
    );
    assert!(b.await.unwrap().is_ok());
}

/// An interrupt that never reached OpenCode, or that OpenCode answered with an error, is settled:
/// a read shows what it did, a Stop still wanted goes again, and no server is retired for it.
#[tokio::test(start_paused = true)]
async fn a_failed_interrupt_that_was_answered_is_read_and_asked_again() {
    let mut h = H::new().await;
    h.begin("A").await;
    h.state.lock().unwrap().interrupt_refused = true;
    h.stop("A").await;
    assert_eq!(h.state.lock().unwrap().interrupts, 1);
    // Refused again and again: asked again after a read, with a growing wait, not in a loop.
    tokio::time::advance(Duration::from_secs(10)).await;
    tick().await;
    let refused = h.state.lock().unwrap().interrupts;
    assert!((2..=6).contains(&refused), "{refused} interrupts in 10 s");
    h.state.lock().unwrap().interrupt_refused = false;
    tokio::time::advance(Duration::from_secs(6)).await;
    tick().await;
    assert_eq!(
        h.state.lock().unwrap().interrupts,
        refused + 1,
        "the read found A still running, so the Stop went again, and was answered"
    );
    assert!(!h.shared.retirement_wanted());
}

/// The Transcript unit's seed 29655: a prompt stopped on its way was taken (its period started
/// live) before the answer to sending it came back; the next prompt went out, and that late answer
/// must not mark the next one admitted before OpenCode has it.
#[tokio::test(start_paused = true)]
async fn a_stopped_prompts_late_answer_admits_nothing_later() {
    let mut h = H::new().await;
    h.state.lock().unwrap().delayed_prompts = true;
    let _a = h.send("A").await;
    let a = h.id(0);
    h.stop("A").await;
    h.start().await;
    h.deliver(&a).await;
    h.event("session.execution.interrupted", json!({"reason":"user"}), true)
        .await;
    h.stored_end(false);
    h.events();
    let mut b = h.send("B").await;
    assert_eq!(h.state.lock().unwrap().prompts.len(), 2, "B went out");
    let old = h.state.lock().unwrap().answers.remove(0);
    old.send(Ok(())).unwrap();
    tick().await;
    assert!(
        matches!(b.try_recv(), Err(oneshot::error::TryRecvError::Empty)),
        "A's answer was applied to B"
    );
}

/// The Approvals unit's seed 23026: an event of another session handed to this task (a subagent's,
/// routed to its thread) carries that session's durable number. It is not judged against this
/// session's read-back floor, so it isn't dropped.
#[tokio::test(start_paused = true)]
async fn another_sessions_event_is_not_judged_by_this_sessions_floor() {
    let mut h = H::new().await;
    h.begin("A").await;
    let ours = h.state.lock().unwrap().seq;
    assert!(ours >= 2, "this session's floor is past the child's number");
    let child = json!({
        "type": "session.tool.called",
        "data": { "sessionID": "child", "assistantMessageID": "msg_child", "id": "tool_child",
                  "input": { "command": "ls" } },
        "durable": { "aggregateID": "child", "seq": 1, "version": 1 }
    });
    h.shared
        .session(&SessionId("s".into()))
        .send(Input::Live(child))
        .await
        .unwrap();
    tick().await;
    // No card names the child: its work waits for one, then goes under a stand-in.
    tokio::time::sleep(ftll_opencode::mapper::UNCLAIMED_AFTER + Duration::from_secs(1)).await;
    tick().await;
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|e| matches!(&e.kind, K::Item { key, .. } if key.contains("tool_child"))),
        "the child's tool was dropped: {events:#?}"
    );
}

/// A session task is never evicted while something still needs it: an obligation a unit holds
/// (an unfinished child, a watched request), or an ask it showed that is still unanswered. Once
/// none is outstanding, the idle task goes.
#[tokio::test(start_paused = true)]
async fn a_task_with_an_obligation_outlives_its_idle_limit() {
    let mut h = H::new().await;
    let session = SessionId("s".into());
    drop(h.shared.session(&session));
    let held = h.shared.oblige(&session);
    tokio::time::advance(Duration::from_secs(301)).await;
    tick().await;
    assert_eq!(h.shared.tasks(), 1, "kept while the obligation lives");
    drop(held);
    tokio::time::advance(Duration::from_secs(301)).await;
    tick().await;
    assert_eq!(h.shared.tasks(), 0, "evicted once nothing is outstanding");

    // An ask it showed is its own obligation until it is answered.
    h.ask().await;
    assert!(
        h.events().iter().any(|e| matches!(e.kind, K::Item { .. })),
        "the ask shows"
    );
    tokio::time::advance(Duration::from_secs(601)).await;
    tick().await;
    assert_eq!(h.shared.tasks(), 1, "kept while its card is open");
    h.state.lock().unwrap().permissions.clear();
    h.event(
        "permission.replied",
        json!({"requestID":"per_A","reply":"once"}),
        false,
    )
    .await;
    assert!(
        h.events().iter().any(|e| matches!(
            &e.kind,
            K::Item {
                body: ftll_protocol::TurnItemBody::ApprovalRequest {
                    decision: Some(_),
                    ..
                },
                ..
            }
        )),
        "its answer reaches the card"
    );
    tokio::time::advance(Duration::from_secs(301)).await;
    tick().await;
    assert_eq!(h.shared.tasks(), 0);
}
