//! Test helpers shared across FTLL's crates. Dev-only: nothing ships with it.
//!
//! - [`Scripted`]: a deterministic agent backend.
//! - [`Daemon`]: a satellite on that backend, in this process, on a loopback port.
//! - [`Client`]: a client on `ftll-link` to drive a satellite.
//! - [`fleet`]: a commander and satellites as child processes, each with its own data folder and
//!   port.
//! - [`scripted`]: a satellite on the scripted backend as a process of its own.

pub mod fleet;
pub mod gateway;
pub mod scripted;
// Build hosts and device mirrors (F1)
pub mod simlock;
pub mod slack;
pub mod tier;

pub use fleet::Fleet;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_backend::{
    Backend, BackendError, BackendEvent, BackendEventKind, Capabilities, EventSink, ForkPoint, Forked,
    MessageRef, Models, Prompt, Result, SessionConfig, SessionId, StartSession,
};
use ftll_link::{Inbound, Incoming, Link, LinkConfig, LinkError, Payload, Stream};
use ftll_protocol::link::{Role, Welcome};
use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ApprovalKind, ClientRequest, Command, ItemStatus, ModelInfo,
    Notification, Reply, Request, RequestId, RpcError, RunId, RunOutcome, StreamItem, TurnItemBody,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::Store;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// A message's own words: without the `[FTLL: …]` lines another agent's message starts with,
/// and cut before any `[FTLL: …]` instructions after it.
fn scripted_words(text: &str) -> String {
    let mut rest = text;
    while rest.starts_with('[') && (rest.starts_with("[FTLL: ") || rest.starts_with("[To answer, ")) {
        match rest.split_once('\n') {
            Some((_, after)) => rest = after,
            None => return String::new(),
        }
    }
    let rest = rest.trim_start_matches('\n');
    match rest.find("\n\n[FTLL: ") {
        Some(end) => rest[..end].to_owned(),
        None => rest.to_owned(),
    }
}

/// The provider's raw error the scripted backend fails a "refused login" run with.
pub const REFUSED_LOGIN: &str = r#"401 Unauthorized: {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;

/// Answers every message with "pong" in two deltas, unless the message says "hang" (it starts a
/// reply and waits for an interrupt) or "fail" (the send fails). Sessions for folders named
/// `slow*` take 300 ms to start. "say WORDS" answers with WORDS. "drip N" answers with N deltas
/// `0 1 2 …`, one every [`DRIP`], and then finishes, so a run can be caught mid-stream; "flood N"
/// does the same with no pause, for throughput; "items N" makes N tool calls, each running then
/// done, with no pause.
/// "tool NAME {json}" calls FTLL's tool NAME over MCP, as OpenCode does ([`Scripted::tools`]), and
/// answers with its result. "ask" asks approval `per_1` and "question" asks question `frm_1`, each
/// waiting for its answer. "refused login" fails the run as a provider refusing the key does
/// ([`REFUSED_LOGIN`]).
pub struct Scripted {
    sink: EventSink,
    pub sent: Mutex<Vec<String>>,
    /// The message id each run's prompt was sent under.
    pub prompts: Mutex<std::collections::HashMap<RunId, String>>,
    pub sessions_started: AtomicUsize,
    pub interrupts: AtomicUsize,
    // Sidebar & thread management
    pub deleted: Mutex<Vec<SessionId>>,
    /// Sessions the daemon said no thread runs on any more.
    pub forgotten: Mutex<Vec<SessionId>>,
    pub forked: Mutex<Vec<(SessionId, ForkPoint)>>,
    pub titles: Mutex<Vec<(SessionId, String)>>,
    /// Deletes that remove the session and then fail, as a timed-out request does.
    pub delete_timeouts: AtomicUsize,
    /// When set, title generation waits here (after notifying `generating`) before answering.
    pub hold_titles: std::sync::atomic::AtomicBool,
    pub generating: tokio::sync::Notify,
    pub release_title: tokio::sync::Notify,
    /// What `capabilities` reports for titles and forks.
    pub abilities: std::sync::atomic::AtomicBool,
    // Settings and providers
    /// Whether the stub provider "acme" has an account.
    pub signed_in: std::sync::atomic::AtomicBool,
    /// Title writes that fail (after being recorded), and how long each write takes, in ms.
    pub title_failures: AtomicUsize,
    pub title_delay: std::sync::atomic::AtomicU64,
    /// When set, a title write waits here (after notifying `title_writing`) until
    /// `release_title_write`, so a test knows a write is on its way and decides when it lands.
    pub hold_title_writes: std::sync::atomic::AtomicBool,
    pub title_writing: tokio::sync::Notify,
    pub release_title_write: tokio::sync::Notify,
    // Agent tools
    /// The `ftll` MCP server "tool" messages call, as OpenCode would.
    pub tools: Mutex<Option<ftll_mcp::Endpoint>>,
    // Approvals
    /// Every answer the backend took. A request answered once is gone, as in OpenCode.
    pub answered: Mutex<Vec<String>>,
    /// Sessions made ready for FTLL's policy, and sends, in the order they reached the backend.
    pub calls: Mutex<Vec<String>>,
    /// The agent stopped waiting: answers fail as OpenCode's 404 does.
    pub gone: std::sync::atomic::AtomicBool,
    /// Answers fail as if OpenCode didn't answer in time.
    pub refuse_answers: std::sync::atomic::AtomicBool,
    /// How long answers take to be acknowledged, to let concurrent ones overlap.
    pub delay_ms: std::sync::atomic::AtomicU64,
    /// Answers being acknowledged right now, and the most there ever were at once.
    pub answering: AtomicUsize,
    pub most_answering: AtomicUsize,
    /// How long stopping takes.
    pub interrupt_ms: std::sync::atomic::AtomicU64,
    /// Sessions from before this backend kept its own data are unknown to it.
    pub forgot_sessions: std::sync::atomic::AtomicBool,
    /// Whether each session started reads its project's own config.
    pub project_config: Mutex<Vec<bool>>,
    /// Requests asked and not yet answered, by session: a Stop expires them, as an execution's end
    /// does in OpenCode.
    pub asking: Mutex<Vec<(SessionId, RunId, String, TurnItemBody)>>,
    // Git actions
    /// A scripted provider refusal for both session titles and standalone drafts.
    pub generation_error: Mutex<Option<String>>,
    /// Every prompt `generate_text` was given, in order.
    pub generated: Mutex<Vec<String>>,
    // Text model (U6)
    /// The model each `generate_text` was asked to write with, in order.
    pub text_models: Mutex<Vec<Option<String>>>,
    /// Answers `generate_text` gives next, oldest first; when empty it answers [`COMMIT_TEXT`] to
    /// a commit prompt and [`PR_TEXT`] to any other.
    pub texts: Mutex<std::collections::VecDeque<String>>,
    // Hub core
    /// Every context set on a session, in order: `None` for one taken off.
    pub contexts: Mutex<Vec<(SessionId, Option<ftll_protocol::hub::Context>)>>,
    // Composer
    /// Each prompt sent, with the id it went under.
    pub sent_prompts: Mutex<Vec<(MessageRef, Prompt)>>,
    pub configured: Mutex<Vec<SessionConfig>>,
    /// Durable session state for crash and reconnect tests.
    pub session_logins: Mutex<std::collections::HashMap<SessionId, ftll_protocol::credential::Pin>>,
    pub deliveries: Mutex<std::collections::HashMap<String, ftll_protocol::credential::Pin>>,
    pub rewound: Mutex<Vec<MessageRef>>,
    // BYOK (K1)
    /// Its credential store, as OpenCode keeps one: ids, providers, labels, values, the active flag.
    pub credentials: Mutex<Vec<ftll_backend::StoredCredential>>,
    /// Logins it says are broken, by credential id.
    pub broken: Mutex<std::collections::BTreeMap<String, String>>,
    /// Meet the next login scan once on entry and again to let it finish.
    pub pause_problems: Mutex<Option<Arc<tokio::sync::Barrier>>>,
    /// Scripted allowances keyed by the local credential id.
    pub allowances: Mutex<std::collections::BTreeMap<String, Vec<ftll_protocol::credential::Meter>>>,
    /// Removing a credential fails, as if the machine died first.
    pub refuse_deletes: std::sync::atomic::AtomicBool,
    // Thread transfer (H9)
    /// Every session import asked of it, in order.
    pub imports: Mutex<Vec<ftll_backend::ImportSession>>,
    /// Imports start a fresh session with the brief, as when OpenCode refuses the export.
    pub refuse_imports: std::sync::atomic::AtomicBool,
}

// BYOK (K1)
/// A key the scripted provider check refuses starts with this.
pub const BAD_KEY: &str = "sk-bad";

impl Scripted {
    // BYOK (K1)
    /// Its credentials, by id.
    pub fn credential_ids(&self) -> Vec<String> {
        self.credentials
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.id.clone())
            .collect()
    }

    /// Changes credential `id`'s value as OpenCode's own refresh does.
    pub fn refresh(&self, id: &str, value: ftll_protocol::credential::Value) {
        if let Some(found) = self.credentials.lock().unwrap().iter_mut().find(|c| c.id == id) {
            found.value = value;
        }
    }

    fn store_credential(&self, credential: ftll_backend::StoredCredential, activate: bool) -> Result<()> {
        let mut all = self.credentials.lock().unwrap();
        if all.iter().any(|c| c.id == credential.id) {
            return Err(ftll_backend::BackendError::Refused(format!(
                "opencode credential.create returned HTTP 409 ({})",
                credential.id
            )));
        }
        let first = !all.iter().any(|c| c.integration == credential.integration);
        if activate || first {
            for other in all.iter_mut().filter(|c| c.integration == credential.integration) {
                other.active = false;
            }
        }
        all.push(ftll_backend::StoredCredential {
            active: activate || first,
            ..credential
        });
        Ok(())
    }

    async fn pause(&self) {
        let now = self.answering.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_answering.fetch_max(now, Ordering::SeqCst);
        let ms = self.delay_ms.load(Ordering::Relaxed);
        if ms > 0 {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        self.answering.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn approval(decision: Option<ApprovalDecision>) -> TurnItemBody {
    TurnItemBody::ApprovalRequest {
        approval: "per_1".into(),
        action: "shell".into(),
        resources: vec!["git push".into()],
        decision,
        kind: ApprovalKind::Command,
        always: vec!["git push *".into()],
        diff: None,
        reason: None,
        subagent: None,
    }
}

pub fn question(answers: Option<Answers>) -> TurnItemBody {
    TurnItemBody::UserInputRequest {
        request: "frm_1".into(),
        title: "Questions".into(),
        questions: Vec::new(),
        answers,
        subagent: None,
    }
}

// Agent questions (U6)
/// Question `frm_1` with one question, `q0`, that takes the user's own words (and files): what a
/// prompt with "question" and "files" asks.
pub fn open_question(answers: Option<Answers>) -> TurnItemBody {
    TurnItemBody::UserInputRequest {
        request: "frm_1".into(),
        title: "Questions".into(),
        questions: vec![ftll_protocol::Question {
            key: "q0".into(),
            header: "Screenshot".into(),
            question: "Show me what you see".into(),
            options: Vec::new(),
            multiple: false,
            custom: true,
            required: true,
        }],
        answers,
        subagent: None,
    }
}

// Git actions
/// What the scripted model writes for a commit message.
pub const COMMIT_TEXT: &str = r#"{"subject":"Add the scripted change","body":"- one file\n- another"}"#;
/// What the scripted model writes for a pull request.
pub const PR_TEXT: &str =
    r###"{"title":"Scripted change","body":"## Summary\n- a change\n\n## Testing\n- Not run"}"###;

/// How far apart a "drip" reply's deltas come.
pub const DRIP: Duration = Duration::from_millis(5);

impl Scripted {
    pub fn new(sink: EventSink) -> Arc<Self> {
        Arc::new(Scripted {
            sink,
            sent: Mutex::default(),
            prompts: Mutex::default(),
            sessions_started: AtomicUsize::new(0),
            interrupts: AtomicUsize::new(0),
            deleted: Mutex::default(),
            forgotten: Mutex::default(),
            forked: Mutex::default(),
            titles: Mutex::default(),
            delete_timeouts: AtomicUsize::new(0),
            hold_titles: std::sync::atomic::AtomicBool::new(false),
            generating: tokio::sync::Notify::new(),
            release_title: tokio::sync::Notify::new(),
            abilities: std::sync::atomic::AtomicBool::new(true),
            signed_in: std::sync::atomic::AtomicBool::new(false),
            title_failures: AtomicUsize::new(0),
            title_delay: std::sync::atomic::AtomicU64::new(0),
            hold_title_writes: std::sync::atomic::AtomicBool::new(false),
            title_writing: tokio::sync::Notify::new(),
            release_title_write: tokio::sync::Notify::new(),
            tools: Mutex::default(),
            answered: Mutex::default(),
            calls: Mutex::default(),
            gone: Default::default(),
            refuse_answers: Default::default(),
            delay_ms: Default::default(),
            answering: Default::default(),
            most_answering: Default::default(),
            interrupt_ms: Default::default(),
            forgot_sessions: Default::default(),
            project_config: Mutex::default(),
            asking: Mutex::default(),
            generation_error: Mutex::default(),
            generated: Mutex::default(),
            text_models: Mutex::default(),
            texts: Mutex::default(),
            contexts: Mutex::default(),
            sent_prompts: Mutex::default(),
            configured: Mutex::default(),
            session_logins: Mutex::default(),
            deliveries: Mutex::default(),
            rewound: Mutex::default(),
            credentials: Mutex::default(),
            broken: Mutex::default(),
            pause_problems: Mutex::default(),
            allowances: Mutex::default(),
            refuse_deletes: Default::default(),
            // Thread transfer (H9)
            imports: Mutex::default(),
            refuse_imports: Default::default(),
        })
    }

    // Agent tools
    /// Calls FTLL's tool `name` with `arguments` over MCP as `session`, the way OpenCode does, and
    /// shows the call and its result as the run's items.
    fn tool_call(&self, session: &SessionId, run: &RunId, name: String, arguments: serde_json::Value) {
        let endpoint = self.tools.lock().unwrap().clone();
        let (sink, session, run) = (self.sink.clone(), session.clone(), run.clone());
        tokio::spawn(async move {
            let emit = |kind| {
                let _ = sink.send(BackendEvent {
                    session: session.clone(),
                    run: Some(run.clone()),
                    kind,
                });
            };
            let tool = |output: Option<String>| TurnItemBody::Tool {
                name: format!("ftll_{name}"),
                input: arguments.clone(),
                output,
                images: Vec::new(),
                metadata: serde_json::Value::Null,
            };
            let key = format!("tool:{run}");
            emit(BackendEventKind::Item {
                key: key.clone(),
                status: ItemStatus::Running,
                body: tool(None),
                parent: None,
            });
            let (text, failed) = match endpoint {
                Some(endpoint) => mcp_call(&endpoint, &session, &name, &arguments).await,
                None => ("no ftll MCP server is configured".to_owned(), true),
            };
            emit(BackendEventKind::Item {
                key,
                status: if failed {
                    ItemStatus::Failed
                } else {
                    ItemStatus::Completed
                },
                body: tool(Some(text.clone())),
                parent: None,
            });
            emit(BackendEventKind::Item {
                key: format!("text:{run}"),
                status: ItemStatus::Completed,
                body: TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                },
                parent: None,
            });
            emit(BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            });
        });
    }

    // Commander
    /// A reply of `count` deltas, one every [`DRIP`], then the run's end. Runs on its own task.
    /// `count` deltas `0 1 2 …`, one every `pace` (none: as fast as they go), then the run ends.
    fn drip(&self, session: &SessionId, run: &RunId, key: String, count: usize, pace: Option<Duration>) {
        let (sink, session, run) = (self.sink.clone(), session.clone(), run.clone());
        tokio::spawn(async move {
            let emit = |kind| {
                let _ = sink.send(BackendEvent {
                    session: session.clone(),
                    run: Some(run.clone()),
                    kind,
                });
            };
            let mut text = String::new();
            for index in 0..count {
                if let Some(pace) = pace {
                    tokio::time::sleep(pace).await;
                }
                let delta = format!("{index} ");
                text.push_str(&delta);
                emit(BackendEventKind::TextDelta {
                    key: key.clone(),
                    text: delta,
                });
            }
            emit(BackendEventKind::Item {
                key,
                status: ItemStatus::Completed,
                body: TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                },
                parent: None,
            });
            emit(BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            });
        });
    }

    /// An event about the session as a whole, not one run of it (a rename, say).
    pub fn emit_any(&self, session: &SessionId, kind: BackendEventKind) {
        let _ = self.sink.send(BackendEvent {
            session: session.clone(),
            run: None,
            kind,
        });
    }

    // Transcript
    /// A subagent card, its child's read under it, then the card closing. An `orphan` child
    /// reports first, before the card it belongs to exists, then again once it does.
    fn subagent(&self, session: &SessionId, run: &RunId, orphan: bool) {
        let card = |result: Option<&str>| TurnItemBody::Subagent {
            session: "ses_child".into(),
            agent: "explore".into(),
            description: "Summarize README.md".into(),
            prompt: "Summarize it.".into(),
            result: result.map(Into::into),
        };
        let item = |key: &str, status, body, parent: Option<&str>| BackendEventKind::Item {
            key: key.into(),
            status,
            body,
            parent: parent.map(Into::into),
        };
        let read = TurnItemBody::Tool {
            name: "read".into(),
            input: serde_json::json!({"path": "README.md"}),
            output: Some("# demo".into()),
            images: vec![],
            metadata: serde_json::Value::Null,
        };
        if orphan {
            let early = TurnItemBody::Tool {
                name: "read".into(),
                input: serde_json::json!({"path": "README.md"}),
                output: None,
                images: vec![],
                metadata: serde_json::Value::Null,
            };
            self.emit(
                session,
                run,
                item(
                    "ses_child/tool:read",
                    ItemStatus::Running,
                    early,
                    Some("tool:card"),
                ),
            );
        }
        self.emit(
            session,
            run,
            item("tool:card", ItemStatus::Running, card(None), None),
        );
        self.emit(
            session,
            run,
            item(
                "ses_child/tool:read",
                ItemStatus::Completed,
                read,
                Some("tool:card"),
            ),
        );
        self.emit(
            session,
            run,
            item("tool:card", ItemStatus::Completed, card(Some("A demo.")), None),
        );
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
    }

    /// A shell that streams some output, then is reported again with no output yet (a late
    /// update, as from a read-back), all at once, then the run ends.
    fn shell(&self, session: &SessionId, run: &RunId) {
        let command = || TurnItemBody::CommandExecution {
            command: "ls".into(),
            output: None,
            exit_code: None,
        };
        let item = || BackendEventKind::Item {
            key: "tool:sh".into(),
            status: ItemStatus::Running,
            body: command(),
            parent: None,
        };
        self.emit(session, run, item());
        self.emit(
            session,
            run,
            BackendEventKind::TextDelta {
                key: "tool:sh".into(),
                text: "README.md\n".into(),
            },
        );
        self.emit(session, run, item());
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
    }

    /// Ends the session's hung reply as completed.
    pub fn complete(&self, session: &SessionId) {
        let _ = self.sink.send(BackendEvent {
            session: session.clone(),
            run: None,
            kind: BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        });
    }

    pub fn last_session(&self) -> SessionId {
        let started = self.sessions_started.load(Ordering::SeqCst);
        SessionId(format!(
            "ses_{}",
            started.checked_sub(1).expect("a session was started")
        ))
    }

    /// One finished assistant message for `run`, then the run's end.
    fn reply_once(&self, session: &SessionId, run: &RunId, text: String) {
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: format!("text:{run}"),
                status: ItemStatus::Completed,
                body: TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                },
                parent: None,
            },
        );
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
    }

    pub fn emit(&self, session: &SessionId, run: &RunId, kind: BackendEventKind) {
        let _ = self.sink.send(BackendEvent {
            session: session.clone(),
            run: Some(run.clone()),
            kind,
        });
    }
}

impl Backend for Scripted {
    fn id(&self) -> &'static str {
        "scripted"
    }

    fn new_message_ref(&self) -> MessageRef {
        ftll_backend::message_ref()
    }

    // What the script can't do, and doesn't claim to.
    ftll_backend::unsupported!(usage_limits, withdraw);

    // Composer: it claims slash commands and compacting, so it serves them. One command, `review`;
    // running a command or compacting answers in a line and ends the run, as OpenCode's do.
    async fn commands(&self, _directory: &str) -> Result<Vec<ftll_protocol::SlashCommand>> {
        Ok(vec![ftll_protocol::SlashCommand {
            name: "review".into(),
            description: Some("Review the changes so far".into()),
            skill: None,
        }])
    }

    async fn run_command(&self, session: &SessionId, run: &RunId, name: &str, arguments: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("command {name} {arguments}").trim_end().to_owned());
        self.reply_once(session, run, format!("Ran /{name}."));
        Ok(())
    }

    async fn compact(&self, session: &SessionId, run: &RunId) -> Result<()> {
        self.calls.lock().unwrap().push("compact".into());
        self.reply_once(session, run, "Compacted the conversation.".into());
        Ok(())
    }

    // Fleet UI
    async fn version(&self) -> ftll_backend::Result<String> {
        Ok("scripted 1".into())
    }

    fn capabilities(&self) -> Capabilities {
        let able = self.abilities.load(Ordering::SeqCst);
        Capabilities {
            generate_title: able,
            fork: able,
            generate_text: able,
            candidate_turns: false,
            session_context: true,
            // Settings and providers
            providers: true,
            // Composer
            steer: true,
            compact: true,
            rewind: true,
            slash_commands: true,
            // `$` skills (U6)
            skills: true,
            // BYOK (K1)
            credentials: true,
            thread_login: Some(ftll_backend::LoginMethod::Native),
            // Thread transfer (H9)
            session_transfer: true,
            ..Capabilities::default()
        }
    }

    // Thread transfer (H9): an export names the session; an import makes a new one, which is the
    // exported session unless imports are refused or there is no export.
    async fn export_session(&self, session: &SessionId) -> Result<Vec<u8>> {
        Ok(format!("{{\"session\":\"{session}\"}}").into_bytes())
    }

    async fn import_session(
        &self,
        request: ftll_backend::ImportSession,
    ) -> Result<ftll_backend::ImportedSession> {
        let refused = self.refuse_imports.load(Ordering::SeqCst);
        let native = request.export.is_some() && !refused;
        self.imports.lock().unwrap().push(request);
        let n = self.sessions_started.fetch_add(1, Ordering::SeqCst);
        Ok(ftll_backend::ImportedSession {
            session: SessionId(format!("ses_{n}")),
            carried: if native {
                ftll_protocol::transfer::Carried::Session
            } else {
                ftll_protocol::transfer::Carried::Brief
            },
            note: (!native).then(|| "the scripted backend refused the import".to_owned()),
            kept_ids: native,
        })
    }

    // BYOK (K1): a credential store with OpenCode 2.4.6's semantics, as measured: a repeated id
    // is refused, the first credential of a provider is active, removing the active one makes
    // another active, and removing or activating one that isn't there succeeds.
    async fn credentials(&self, op: ftll_backend::CredentialOp) -> Result<ftll_backend::CredentialAnswer> {
        use ftll_backend::{CredentialAnswer, CredentialOp, StoredCredential};
        use ftll_protocol::credential::Check;
        Ok(match op {
            CredentialOp::List => CredentialAnswer::List(self.credentials.lock().unwrap().clone()),
            CredentialOp::Create {
                id,
                integration,
                label,
                value,
                activate,
            } => {
                self.store_credential(
                    StoredCredential {
                        id,
                        integration,
                        label,
                        active: false,
                        value,
                    },
                    activate,
                )?;
                CredentialAnswer::Done
            }
            CredentialOp::Delete { .. } if self.refuse_deletes.load(Ordering::SeqCst) => {
                return Err(ftll_backend::BackendError::Other("the store went away".into()));
            }
            CredentialOp::Delete { id } => {
                let mut all = self.credentials.lock().unwrap();
                if let Some(at) = all.iter().position(|c| c.id == id) {
                    let gone = all.remove(at);
                    if gone.active
                        && let Some(next) = all.iter_mut().find(|c| c.integration == gone.integration)
                    {
                        next.active = true;
                    }
                }
                CredentialAnswer::Done
            }
            CredentialOp::Activate { id } => {
                let mut all = self.credentials.lock().unwrap();
                if let Some(integration) = all.iter().find(|c| c.id == id).map(|c| c.integration.clone()) {
                    for credential in all.iter_mut().filter(|c| c.integration == integration) {
                        credential.active = credential.id == id;
                    }
                }
                CredentialAnswer::Done
            }
            CredentialOp::Relabel { id, label } => {
                if let Some(found) = self.credentials.lock().unwrap().iter_mut().find(|c| c.id == id) {
                    found.label = label;
                }
                CredentialAnswer::Done
            }
            CredentialOp::Problems { .. } => {
                let pause = self.pause_problems.lock().unwrap().take();
                if let Some(pause) = pause {
                    tokio::time::timeout(std::time::Duration::from_secs(60), async {
                        pause.wait().await;
                        pause.wait().await;
                    })
                    .await
                    .expect("release the paused login scan");
                }
                CredentialAnswer::Problems(self.broken.lock().unwrap().clone())
            }
            CredentialOp::Usage { local, .. } => CredentialAnswer::Usage(
                self.allowances
                    .lock()
                    .unwrap()
                    .get(&local)
                    .cloned()
                    .unwrap_or_default(),
            ),
            CredentialOp::Known { integration } => CredentialAnswer::Known(
                ["opencode", "acme", "anthropic", "openai"].contains(&integration.as_str()),
            ),
            CredentialOp::Check { value, .. } => {
                let bad = value.expose().contains(BAD_KEY);
                CredentialAnswer::Check(if bad {
                    Check::Rejected {
                        reason: "the provider refused the key (HTTP 401)".into(),
                    }
                } else {
                    Check::Accepted {
                        models: vec!["m1".into()],
                    }
                })
            }
        })
    }

    // Settings and providers: stub providers, never a real one. OpenCode's free provider is
    // ready; "acme" signs in with a device flow whose code is ABCD-1234 and completes at once.
    async fn providers(&self) -> Result<ftll_backend::Providers> {
        use ftll_protocol::provider::{Account, Method, MethodKind, Model, Provider};
        let signed_in = self.signed_in.load(Ordering::SeqCst);
        Ok(ftll_backend::Providers {
            harness: "scripted 1".into(),
            default_model: Some("opencode/big-pickle".into()),
            providers: vec![
                Provider {
                    id: "opencode".into(),
                    name: "OpenCode".into(),
                    ready: true,
                    disabled: false,
                    accounts: Vec::new(),
                    methods: Vec::new(),
                    models: vec![Model {
                        id: "big-pickle".into(),
                        name: "Big Pickle".into(),
                        context: Some(200_000),
                        status: None,
                        free: true,
                    }],
                },
                Provider {
                    id: "acme".into(),
                    name: "Acme".into(),
                    ready: signed_in,
                    disabled: false,
                    accounts: signed_in
                        .then(|| Account {
                            id: "cred_acme".into(),
                            label: "Acme account".into(),
                            kind: MethodKind::Oauth,
                            active: true,
                            problem: None,
                        })
                        .into_iter()
                        .collect(),
                    methods: vec![Method {
                        id: Some("device".into()),
                        kind: MethodKind::Oauth,
                        label: "Acme account".into(),
                        startable: true,
                        env: Vec::new(),
                        questions: Vec::new(),
                    }],
                    models: Vec::new(),
                },
            ],
        })
    }

    async fn sign_in(&self, step: ftll_backend::SignInStep) -> Result<ftll_backend::SignInOutcome> {
        use ftll_backend::{SignInOutcome, SignInStep};
        use ftll_protocol::provider::SignInState;
        Ok(match step {
            SignInStep::Start { .. } => SignInOutcome::Started {
                attempt: "att-1".into(),
                url: "https://acme.test/device".into(),
                instructions: "Enter code: ABCD-1234".into(),
                paste: false,
                expires_at: 0,
            },
            SignInStep::Wait { .. } | SignInStep::Code { .. } => {
                self.signed_in.store(true, Ordering::SeqCst);
                // BYOK (K1): the login lands in its store, as OpenCode's does.
                if !self
                    .credentials
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|c| c.id == "cred_acme")
                {
                    let value = serde_json::json!({
                        "type": "oauth", "methodID": "device", "refresh": "rt-acme-1", "access": "at-acme-1", "expires": 1
                    });
                    let _ = self.store_credential(
                        ftll_backend::StoredCredential {
                            id: "cred_acme".into(),
                            integration: "acme".into(),
                            label: "Acme account".into(),
                            active: true,
                            value: ftll_protocol::credential::Value(ftll_protocol::credential::Secret::new(
                                value.to_string(),
                            )),
                        },
                        true,
                    );
                }
                SignInOutcome::State(SignInState::Complete)
            }
            SignInStep::Cancel { .. } => SignInOutcome::State(SignInState::Expired),
        })
    }

    async fn account(&self, _: &str, _: &str, action: ftll_protocol::provider::AccountAction) -> Result<()> {
        if action == ftll_protocol::provider::AccountAction::SignOut {
            self.signed_in.store(false, Ordering::SeqCst);
        }
        Ok(())
    }

    async fn start_session(&self, request: StartSession) -> Result<SessionId> {
        let n = self.sessions_started.fetch_add(1, Ordering::SeqCst);
        self.project_config.lock().unwrap().push(request.project_config);
        let folder = Path::new(&request.directory)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if folder.starts_with("slow") {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        Ok(SessionId(format!("ses_{n}")))
    }

    async fn send(
        &self,
        session: &SessionId,
        run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> Result<()> {
        if let Some(login) = self.session_logins.lock().unwrap().get(session).cloned() {
            let mut delivered = self.deliveries.lock().unwrap();
            if let Some(previous) = delivered.get(&message.0) {
                if previous != &login {
                    return Err(ftll_backend::BackendError::Refused(
                        "A replay changed its login".into(),
                    ));
                }
                return Ok(());
            }
            delivered.insert(message.0.clone(), login);
        }
        let raw = prompt.text.clone();
        self.sent_prompts.lock().unwrap().push((message.clone(), prompt));
        self.sent.lock().unwrap().push(raw.clone());
        // MCP for everything: what another agent sent is read past its attribution, and up to
        // the instructions FTLL adds after it.
        let text = scripted_words(&raw);
        self.prompts
            .lock()
            .unwrap()
            .insert(run.clone(), message.0.clone());
        // Agent tools
        if let Some((name, arguments)) = text
            .strip_prefix("tool ")
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(name, json)| Some((name.to_owned(), serde_json::from_str(json).ok()?)))
        {
            self.tool_call(session, run, name, arguments);
            return Ok(());
        }
        // One key per reply, as a real backend's message ids are, so a thread's second reply
        // isn't taken for its first.
        let key = format!("text:{run}");
        self.calls.lock().unwrap().push("send".into());
        // Hub core: what a hub sends its PM is answered plainly, whatever words it holds.
        let plain = text.starts_with("<ftll-");
        // S5: the provider refuses the login, as OpenCode reports it: an error, then the run fails.
        if !plain && text.contains("refused login") {
            let message = REFUSED_LOGIN.to_owned();
            self.emit(
                session,
                run,
                BackendEventKind::Item {
                    key: format!("error:{run}"),
                    status: ItemStatus::Failed,
                    body: TurnItemBody::Error {
                        message: message.clone(),
                    },
                    parent: None,
                },
            );
            self.emit(
                session,
                run,
                BackendEventKind::RunFinished {
                    outcome: RunOutcome::Failed { message },
                },
            );
            return Ok(());
        }
        if !plain && text.contains("fail") {
            return Err(ftll_backend::BackendError::Other(
                "the scripted backend refused it".into(),
            ));
        }
        // Transcript
        if !plain && text.contains("subagent") {
            self.subagent(session, run, text.contains("orphan"));
            return Ok(());
        }
        if !plain && text.contains("shell") {
            self.shell(session, run);
            return Ok(());
        }
        if !plain && (text.contains("ask") || text.contains("question")) {
            let (key, body) = if text.contains("ask") {
                ("approval:per_1", approval(None))
            } else if text.contains("files") {
                // Agent questions (U6): a question that takes the user's own words, and files.
                ("question:frm_1", open_question(None))
            } else {
                ("question:frm_1", question(None))
            };
            self.asking
                .lock()
                .unwrap()
                .push((session.clone(), run.clone(), key.into(), body.clone()));
            self.emit(
                session,
                run,
                BackendEventKind::Item {
                    key: key.into(),
                    status: ItemStatus::Running,
                    body,
                    parent: None,
                },
            );
            return Ok(());
        }
        let started = TurnItemBody::AssistantMessage {
            text: String::new(),
            streaming: true,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: key.clone(),
                status: ItemStatus::Running,
                body: started,
                parent: None,
            },
        );
        if !plain && text.contains("hang") {
            return Ok(());
        }
        // Commander
        if let Some(count) = text
            .strip_prefix("drip ")
            .and_then(|count| count.trim().parse().ok())
        {
            self.drip(session, run, key, count, Some(DRIP));
            return Ok(());
        }
        // Runtime benchmarks (Q2): `count` tool calls, each running then done, unpaced: events
        // the satellite can't join, for the log's and the mirror's own throughput.
        if let Some(count) = text
            .strip_prefix("items ")
            .and_then(|count| count.trim().parse::<usize>().ok())
        {
            for n in 0..count {
                for status in [ItemStatus::Running, ItemStatus::Completed] {
                    self.emit(
                        session,
                        run,
                        BackendEventKind::Item {
                            key: format!("tool:{run}:{n}"),
                            status,
                            body: TurnItemBody::Tool {
                                name: "read".into(),
                                input: serde_json::json!({"path": format!("src/{n}.rs")}),
                                output: (status == ItemStatus::Completed)
                                    .then(|| format!("{n}: fn f() {{}}")),
                                images: Vec::new(),
                                metadata: serde_json::Value::Null,
                            },
                            parent: None,
                        },
                    );
                }
            }
            self.emit(
                session,
                run,
                BackendEventKind::RunFinished {
                    outcome: RunOutcome::Completed,
                },
            );
            return Ok(());
        }
        // Runtime benchmarks (Q2): a burst of `count` deltas, unpaced.
        if let Some(count) = text
            .strip_prefix("flood ")
            .and_then(|count| count.trim().parse().ok())
        {
            self.drip(session, run, key, count, None);
            return Ok(());
        }
        for delta in ["po", "ng"] {
            self.emit(
                session,
                run,
                BackendEventKind::TextDelta {
                    key: key.clone(),
                    text: delta.into(),
                },
            );
        }
        let reply = text.strip_prefix("say ").unwrap_or("pong");
        let done = TurnItemBody::AssistantMessage {
            text: reply.into(),
            streaming: false,
        };
        self.emit(
            session,
            run,
            BackendEventKind::Item {
                key: key.clone(),
                status: ItemStatus::Completed,
                body: done,
                parent: None,
            },
        );
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        );
        Ok(())
    }

    async fn interrupt(&self, session: &SessionId, run: &RunId) -> Result<()> {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
        let ms = self.interrupt_ms.load(Ordering::Relaxed);
        if ms > 0 {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        // Approvals: what the stopped execution asked, nobody waits for.
        let expired: Vec<_> = {
            let mut asking = self.asking.lock().unwrap();
            let (gone, kept) = asking.drain(..).partition(|(s, ..)| s == session);
            *asking = kept;
            gone
        };
        for (session, run, key, body) in expired {
            self.emit(
                &session,
                &run,
                BackendEventKind::Item {
                    parent: None,
                    key,
                    status: ItemStatus::Failed,
                    body,
                },
            );
        }
        self.emit(
            session,
            run,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Interrupted {
                    reason: "user".into(),
                },
            },
        );
        Ok(())
    }

    async fn answer_approval(
        &self,
        _: &SessionId,
        id: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        if self.refuse_answers.load(Ordering::Relaxed) {
            // Refused only after waiting, as a timeout is.
            self.pause().await;
        }
        // OpenCode takes the answer at once and replies later; a repeat finds nothing waiting.
        self.answer(id, format!("{id} {decision:?}"))?;
        self.pause().await;
        Ok(())
    }

    async fn answer_question(&self, _: &SessionId, id: &ApprovalId, answers: Option<Answers>) -> Result<()> {
        self.answer(id, format!("{id} {answers:?}"))?;
        self.pause().await;
        Ok(())
    }

    async fn prepare_session(&self, session: &SessionId) -> Result<()> {
        self.calls.lock().unwrap().push(format!("prepare {session}"));
        if self.forgot_sessions.load(Ordering::Relaxed) {
            return Err(ftll_backend::BackendError::UnknownSession(session.clone()));
        }
        Ok(())
    }

    async fn models(&self, _: &str) -> Result<Models> {
        let model = |id: &str, variants: &[&str]| ModelInfo {
            id: format!("scripted/{id}"),
            name: id.into(),
            provider: "scripted".into(),
            provider_name: "Scripted".into(),
            variants: variants.iter().map(|v| (*v).into()).collect(),
            context: Some(1000),
            images: false,
        };
        Ok(Models {
            models: vec![model("fast", &[]), model("deep", &["low", "high"])],
            default: Some("scripted/fast".into()),
        })
    }

    async fn configure(&self, session: &SessionId, config: ftll_backend::SessionUpdate) -> Result<()> {
        let config = match config {
            ftll_backend::SessionUpdate::Model(config) => config,
            ftll_backend::SessionUpdate::Login { config, pin, replay } => {
                let mut bindings = self.session_logins.lock().unwrap();
                if replay && bindings.get(session) != pin.as_ref() {
                    return Err(ftll_backend::BackendError::Refused(
                        "The session login changed".into(),
                    ));
                }
                if let Some(pin) = &pin
                    && !self
                        .credentials
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|c| c.id == pin.account.local(pin.version))
                {
                    return Err(ftll_backend::BackendError::Refused(
                        "Missing session login".into(),
                    ));
                }
                if let Some(pin) = pin {
                    bindings.insert(session.clone(), pin);
                } else {
                    bindings.remove(session);
                }
                config
            }
            ftll_backend::SessionUpdate::Worktree { .. } => {
                return Err(ftll_backend::BackendError::Other("No worktree support".into()));
            }
        };
        self.configured.lock().unwrap().push(config);
        Ok(())
    }

    async fn rewind(&self, _: &SessionId, message: &MessageRef) -> Result<()> {
        self.rewound.lock().unwrap().push(message.clone());
        Ok(())
    }

    // Sidebar & thread management

    fn forget_session(&self, session: &SessionId) {
        self.forgotten.lock().unwrap().push(session.clone());
    }

    async fn delete_session(&self, session: &SessionId) -> Result<()> {
        let mut deleted = self.deleted.lock().unwrap();
        if deleted.contains(session) {
            return Ok(());
        }
        deleted.push(session.clone());
        let timeouts = self.delete_timeouts.load(Ordering::SeqCst);
        if timeouts > 0 {
            self.delete_timeouts.store(timeouts - 1, Ordering::SeqCst);
            return Err(BackendError::Other("the scripted delete timed out".into()));
        }
        Ok(())
    }

    async fn fork_session(&self, session: &SessionId, at: ForkPoint) -> Result<Forked> {
        let mut forked = self.forked.lock().unwrap();
        forked.push((session.clone(), at.clone()));
        let n = forked.len();
        Ok(Forked {
            session: SessionId(format!("{session}-fork{n}")),
            messages: at
                .keep
                .iter()
                .map(|id| (id.clone(), format!("{id}@fork{n}")))
                .collect(),
        })
    }

    async fn set_title(&self, session: &SessionId, title: &str) -> Result<()> {
        if self.hold_title_writes.load(Ordering::SeqCst) {
            self.title_writing.notify_one();
            self.release_title_write.notified().await;
        }
        let delay = self.title_delay.load(Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        self.titles
            .lock()
            .unwrap()
            .push((session.clone(), title.to_owned()));
        let failures = self.title_failures.load(Ordering::SeqCst);
        if failures > 0 {
            self.title_failures.store(failures - 1, Ordering::SeqCst);
            return Err(BackendError::Other("the scripted title write failed".into()));
        }
        Ok(())
    }

    async fn generate_title(&self, _: &SessionId) -> Result<String> {
        if self.hold_titles.load(Ordering::SeqCst) {
            self.generating.notify_one();
            self.release_title.notified().await;
        }
        if let Some(message) = self.generation_error.lock().unwrap().clone() {
            return Err(BackendError::Refused(message));
        }
        Ok("A generated title".into())
    }

    // Git actions
    async fn generate_text(
        &self,
        _: &SessionId,
        prompt: &str,
        model: Option<&str>,
    ) -> Result<ftll_backend::Generated> {
        self.generated.lock().unwrap().push(prompt.to_owned());
        // Text model (U6)
        self.text_models.lock().unwrap().push(model.map(str::to_owned));
        if let Some(message) = self.generation_error.lock().unwrap().clone() {
            return Err(BackendError::Refused(message));
        }
        let text = self.texts.lock().unwrap().pop_front().unwrap_or_else(|| {
            if prompt.contains("commit message") {
                COMMIT_TEXT
            } else {
                PR_TEXT
            }
            .to_owned()
        });
        Ok(ftll_backend::Generated {
            text,
            usage: Some(ftll_protocol::TokenUsage {
                input: 100,
                output: 20,
                reasoning: 10,
                cache_read: 5,
                cache_write: 2,
                cost: 0.0,
            }),
        })
    }

    // Hub core
    async fn set_context(
        &self,
        session: &SessionId,
        context: Option<&ftll_protocol::hub::Context>,
    ) -> Result<()> {
        self.contexts
            .lock()
            .unwrap()
            .push((session.clone(), context.cloned()));
        Ok(())
    }
}

/// One `tools/call` as OpenCode 2.4.6 makes it: the calling session in `_meta`. Returns the
/// result's text and whether it is an error.
pub async fn mcp_call(
    endpoint: &ftll_mcp::Endpoint,
    session: &SessionId,
    name: &str,
    arguments: &serde_json::Value,
) -> (String, bool) {
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {
            "name": name, "arguments": arguments,
            "_meta": { (ftll_mcp::SESSION_META): session.0, "progressToken": 1 }
        }
    });
    let sent = reqwest::Client::new()
        .post(&endpoint.url)
        .header("authorization", endpoint.authorization())
        .json(&call)
        .send()
        .await;
    let reply: serde_json::Value = match sent {
        Ok(response) => match response.json().await {
            Ok(reply) => reply,
            Err(error) => return (format!("the MCP reply was not JSON: {error}"), true),
        },
        Err(error) => return (format!("the MCP call failed: {error}"), true),
    };
    match reply.get("result") {
        Some(result) => (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            result["isError"].as_bool().unwrap_or(false),
        ),
        None => (format!("MCP error: {}", reply["error"]), true),
    }
}

impl Scripted {
    fn answer(&self, id: &ApprovalId, answer: String) -> Result<()> {
        let suffix = format!(":{id}");
        self.asking
            .lock()
            .unwrap()
            .retain(|(_, _, key, _)| !key.ends_with(&suffix));
        if self.refuse_answers.load(Ordering::Relaxed) {
            return Err(ftll_backend::BackendError::Other("timed out".into()));
        }
        let mut answered = self.answered.lock().unwrap();
        let again = answered.iter().any(|given| given.starts_with(&format!("{id} ")));
        if self.gone.load(Ordering::Relaxed) || again {
            return Err(ftll_backend::BackendError::RequestGone(id.clone()));
        }
        answered.push(answer);
        Ok(())
    }
}

pub struct Daemon {
    pub addr: std::net::SocketAddr,
    pub backend: Arc<Scripted>,
    pub orchestrator: Arc<Orchestrator<Scripted>>,
    // Agent tools
    /// The `ftll` MCP server this satellite serves its agents, which the backend calls.
    pub tools: ftll_mcp::Endpoint,
    /// Where its uplink, once dialed, puts its link for tool calls.
    pub uplink: ftll_satellite::mcp::UplinkSlot,
    // Executor
    /// The `executor` tunnel this satellite serves its agents.
    pub executor: ftll_mcp::Endpoint,
    // Loadouts
    /// Applies the config its commander pushes, into `<data>/opencode`.
    pub loadout: Arc<ftll_satellite::loadout::Applier>,
    /// Stands in for restarting OpenCode: counts restarts and keeps the secrets of the last.
    pub restarts: Arc<FakeRestarter>,
    // BYOK (K1)
    /// The commander's accounts on this satellite, in the scripted backend's credential store.
    pub credentials: Arc<ftll_satellite::credentials::Credentials>,
    // Thread transfer (H9)
    /// Its data folder: blobs go in `<data>/blobs`.
    pub data: std::path::PathBuf,
    // Build hosts and device mirrors (F1)
    /// The Simlock its uplink hands `device.*` to; none until a test sets one.
    pub simlock: Option<ftll_satellite::devices::Source>,
    /// The roles its registration asks for, as `ftll join --as` saves them; none by default.
    pub fleet: Option<Vec<ftll_protocol::fleet::Duty>>,
    tasks: Vec<JoinHandle<()>>,
}

// Loadouts
/// A backend restart that only records itself, for config tests on the scripted backend.
#[derive(Debug, Default)]
pub struct FakeRestarter {
    pub count: std::sync::atomic::AtomicUsize,
    pub secrets: Mutex<std::collections::BTreeMap<String, String>>,
}

impl ftll_satellite::loadout::Restarter for FakeRestarter {
    fn restart(
        &self,
        secrets: std::collections::BTreeMap<String, String>,
    ) -> ftll_satellite::loadout::BoxFuture<'_, std::result::Result<(), String>> {
        Box::pin(async move {
            self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *self.secrets.lock().unwrap() = secrets;
            Ok(())
        })
    }

    fn answers(&self) -> ftll_satellite::loadout::BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
}

impl Daemon {
    pub async fn start(data: &Path) -> Self {
        Self::start_with(data, ftll_satellite::manage::Options::default()).await
    }

    pub async fn start_with(data: &Path, options: ftll_satellite::manage::Options) -> Self {
        let store = Store::open(&data.join(ftll_satellite::config::DATABASE)).unwrap();
        let (sink, events) = tokio::sync::mpsc::unbounded_channel();
        let backend = Scripted::new(sink);
        let orchestrator = Orchestrator::with_options(store, Some(backend.clone()), options).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let follow = tokio::spawn(orchestrator.clone().follow_backend(events));
        let titles = tokio::spawn(orchestrator.clone().keep_titles());
        let server = ftll_satellite::Server::new("test".into(), orchestrator.clone())
            .with_blobs(data.join(ftll_satellite::config::BLOBS));
        let serve = tokio::spawn(async move {
            let _ = Arc::new(server).serve(listener).await;
        });
        // Agent tools
        let uplink = ftll_satellite::mcp::UplinkSlot::default();
        let (bound, tools) = ftll_mcp::http::bind().await.unwrap();
        let host = Arc::new(ftll_satellite::mcp::Host::new(
            orchestrator.clone(),
            "test".into(),
            uplink.clone(),
        ));
        let token = tools.token.clone();
        let tunnel_host = host.clone();
        let serve_tools = tokio::spawn(async move {
            let _ = ftll_satellite::mcp::serve(bound, token, host).await;
        });
        // Executor
        let (bound, executor) = ftll_mcp::http::bind().await.unwrap();
        let (token, slot) = (executor.token.clone(), uplink.clone());
        let serve_executor = tokio::spawn(async move {
            let _ = ftll_satellite::executor::serve(bound, token, tunnel_host, slot).await;
        });
        *backend.tools.lock().unwrap() = Some(tools.clone());
        // Loadouts
        let restarts = Arc::new(FakeRestarter::default());
        let slot = ftll_satellite::loadout::RestarterSlot::default();
        let _ = slot.set(restarts.clone() as Arc<dyn ftll_satellite::loadout::Restarter>);
        let loadout = ftll_satellite::loadout::Applier::open(
            data.join(ftll_satellite::loadout::FOLDER),
            ftll_satellite::server::Blobs::new(data.join(ftll_satellite::config::BLOBS)),
            None,
            orchestrator.clone() as Arc<dyn ftll_satellite::loadout::Runs>,
            orchestrator.gate.clone(),
            slot,
            uplink.clone(),
        )
        .unwrap();
        // Settings and providers: as a satellite takes them, with a keychain in a file.
        loadout.on_settings(ftll_satellite::settings::hook(
            Arc::downgrade(&orchestrator),
            "ftll/".into(),
            ftll_keychain::Keychain::file(data),
        ));
        // BYOK (K1): scanned by the tests, not on a timer.
        let credentials = ftll_satellite::credentials::Credentials::new(
            "test".into(),
            orchestrator.clone(),
            Some(loadout.clone()),
            uplink.clone(),
            orchestrator.logins.clone(),
        );
        Self {
            addr,
            backend,
            orchestrator,
            tools,
            uplink,
            executor,
            loadout,
            restarts,
            credentials,
            data: data.to_owned(),
            simlock: None,
            fleet: None,
            tasks: vec![follow, serve, titles, serve_tools, serve_executor],
        }
    }

    pub fn stop(self) {
        drop(self.stop_and_wait());
    }

    /// Stop serving immediately. Before restarting on the same data, wait
    /// for clone workers to exit so recovery can remove partial checkouts.
    pub fn stop_and_wait(self) -> impl Future<Output = ()> {
        for task in self.tasks {
            task.abort();
        }
        self.orchestrator.clones.stop()
    }

    // Build hosts and device mirrors (F1)
    /// Hands this satellite's `device.*` to the stand-in `simlock`.
    pub fn use_simlock(&mut self, simlock: &simlock::Simlock) {
        let client = ftll_satellite::devices::Simlock::new(&simlock.url, Some(simlock::TOKEN.into()))
            .expect("a loopback stand-in");
        self.simlock = Some(ftll_satellite::devices::Source::Fixed(Arc::new(client)));
    }

    // Commander
    /// Dials the commander at `addr` as machine `name`, and keeps the uplink up until the returned
    /// task is aborted (or the daemon stops). `heartbeat` paces load reports.
    pub fn dial_commander(
        &mut self,
        name: &str,
        target: impl Into<ftll_satellite::uplink::Target>,
        heartbeat: Duration,
    ) -> tokio::task::AbortHandle {
        let target = target.into();
        // BYOK (K1)
        self.credentials.set_machine(name.into());
        let server = Arc::new(
            ftll_satellite::Server::new(name.into(), self.orchestrator.clone())
                .with_uplink(self.uplink.clone())
                .with_loadout(self.loadout.clone())
                // BYOK (K1)
                .with_credentials(self.credentials.clone())
                // Thread transfer (H9): the commander carries a move's blobs on this link.
                .with_blobs(self.data.join(ftll_satellite::config::BLOBS))
                // Builds (F2)
                .with_builds(
                    self.data.join("builds"),
                    self.data.join(ftll_satellite::config::BLOBS),
                )
                // Repos, not folders (G1)
                .with_repos(
                    self.data.join("repos"),
                    self.data.join(ftll_satellite::config::BLOBS),
                )
                // Build hosts and device mirrors (F1)
                .with_simlock(self.simlock.clone())
                .with_fleet(self.fleet.clone()),
        );
        let uplink = tokio::spawn(async move {
            ftll_satellite::uplink::run_with(server, target, heartbeat, std::future::pending()).await;
        });
        let handle = uplink.abort_handle();
        self.tasks.push(uplink);
        handle
    }
}

/// A client linked to a satellite, for tests: requests in, replies and stream items out.
pub struct Client {
    link: Link,
    incoming: Incoming,
    /// What the satellite said about itself.
    pub welcome: Welcome,
    /// Set by [`Client::reset`]: the stream fails every call from then on.
    killed: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// How long a test client waits for a reply or a stream item: long enough that only a real hang
/// fails, on a machine loaded by parallel builds.
const WAIT: Duration = Duration::from_secs(60);

/// How a test client presents itself.
pub fn client_config() -> LinkConfig {
    let mut config = LinkConfig::new(Role::Client, "test");
    // As the app does: a satellite's snapshots may be large.
    config.max_frame = 256 * 1024 * 1024;
    config
}

impl Client {
    pub async fn connect(addr: std::net::SocketAddr) -> Self {
        Self::try_connect(addr).await.expect("the satellite links")
    }

    pub async fn try_connect(addr: std::net::SocketAddr) -> std::result::Result<Self, LinkError> {
        Self::try_connect_as(addr, None).await
    }

    // Trust
    /// Links presenting `auth` (`Hello.auth`), such as a commander's local credential.
    pub async fn connect_as(addr: std::net::SocketAddr, auth: Option<String>) -> Self {
        Self::try_connect_as(addr, auth).await.expect("the machine links")
    }

    pub async fn try_connect_as(
        addr: std::net::SocketAddr,
        auth: Option<String>,
    ) -> std::result::Result<Self, LinkError> {
        let stream = ftll_link::Dialer::dial(&ftll_link::transport::tcp::TcpDialer::new(addr.to_string()))
            .await
            .map_err(|error| LinkError::closed(error.to_string()))?;
        let mut config = client_config();
        config.auth = auth;
        Self::over(stream, config).await
    }

    /// Links over a stream the test opened itself.
    pub async fn over(stream: Stream, config: LinkConfig) -> std::result::Result<Self, LinkError> {
        let (link, incoming, welcome) = Link::dial(stream, config).await?;
        Ok(Self {
            link,
            incoming,
            welcome,
            killed: None,
        })
    }

    /// Links on a TCP stream the test opened itself, so that [`Client::reset`] can end it with a
    /// TCP reset instead of a goodbye.
    pub async fn from_stream(stream: TcpStream) -> Self {
        stream.set_zero_linger().unwrap();
        let killed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stream = Stream::from_duplex(
            Killable {
                inner: stream,
                killed: killed.clone(),
            },
            "test",
        );
        let mut client = Self::over(stream, client_config()).await.unwrap();
        client.killed = Some(killed);
        client
    }

    /// Ends the link with a TCP reset and no goodbye. Only for [`Client::from_stream`].
    pub fn reset(self) {
        self.killed
            .as_ref()
            .expect("reset needs a client from from_stream")
            .store(true, Ordering::SeqCst);
        drop(self);
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Unique across every client in the process, as request ids must be per daemon.
    pub fn id(&mut self) -> RequestId {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        RequestId(format!("req-{next}"))
    }

    pub async fn request_as(
        &mut self,
        id: RequestId,
        request: Request,
    ) -> std::result::Result<Reply, RpcError> {
        self.send(ClientRequest::new(id, request)).await
    }

    // Commander
    /// `command` under `id`, with `delivery` for a commander.
    pub async fn command_with(
        &mut self,
        id: RequestId,
        command: Command,
        delivery: ftll_protocol::Delivery,
    ) -> std::result::Result<Reply, RpcError> {
        self.send(ClientRequest {
            delivery,
            ..ClientRequest::new(id, Request::Command(command))
        })
        .await
    }

    async fn send(&mut self, request: ClientRequest) -> std::result::Result<Reply, RpcError> {
        let payload = Payload::json(&request).unwrap();
        match self.link.request_raw(payload, WAIT).await {
            Ok(reply) => Ok(reply.decode().expect("a readable reply")),
            Err(LinkError::Remote(error)) => Err(error),
            Err(other) => panic!("the request failed on the link: {other}"),
        }
    }

    pub async fn request(&mut self, request: Request) -> std::result::Result<Reply, RpcError> {
        let id = self.id();
        self.request_as(id, request).await
    }

    pub async fn command(&mut self, command: Command) -> std::result::Result<Reply, RpcError> {
        self.request(Request::Command(command)).await
    }

    /// As [`Client::command`], or `None` when the link closes before the answer: the other side
    /// hung up, as a commander does when it restarts on an update.
    pub async fn try_command(&mut self, command: Command) -> Option<std::result::Result<Reply, RpcError>> {
        let id = self.id();
        let payload = Payload::json(&ClientRequest::new(id, Request::Command(command))).unwrap();
        match self.link.request_raw(payload, WAIT).await {
            Ok(reply) => Some(Ok(reply.decode().expect("a readable reply"))),
            Err(LinkError::Remote(error)) => Some(Err(error)),
            Err(_) => None,
        }
    }

    pub async fn next_item(&mut self) -> StreamItem {
        self.next_item_within(WAIT).await
    }

    /// The next stream item, waiting up to `limit`: a real model can take a while.
    pub async fn next_item_within(&mut self, limit: Duration) -> StreamItem {
        self.next_stream_within(limit).await.1
    }

    /// The next stream item and the subscription it belongs to.
    pub async fn next_stream_within(&mut self, limit: Duration) -> (RequestId, StreamItem) {
        self.try_next_stream_within(limit)
            .await
            .expect("the daemon sends in time: Elapsed(())")
    }

    /// As [`Client::next_stream_within`], or `None` when nothing came within `limit`, so the
    /// caller can say what it was waiting for.
    pub async fn try_next_stream_within(&mut self, limit: Duration) -> Option<(RequestId, StreamItem)> {
        let inbound = tokio::time::timeout(limit, self.incoming.next())
            .await
            .ok()?
            .expect("the daemon hung up");
        match inbound {
            Inbound::Notify(payload) => match payload.decode().expect("a readable notification") {
                Notification::Stream { subscription, item } => Some((subscription, item)),
            },
            Inbound::Request(request) => panic!("the daemon sent a request: {request:?}"),
        }
    }
}

/// A stream that fails every call once killed, so the link can neither say goodbye nor shut the
/// socket down cleanly, and dropping it resets the connection.
struct Killable {
    inner: TcpStream,
    killed: Arc<std::sync::atomic::AtomicBool>,
}

impl Killable {
    fn check(&self) -> std::io::Result<()> {
        if self.killed.load(Ordering::SeqCst) {
            Err(std::io::ErrorKind::ConnectionReset.into())
        } else {
            Ok(())
        }
    }
}

impl tokio::io::AsyncRead for Killable {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        self.check()?;
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Killable {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        self.check()?;
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        self.check()?;
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        self.check()?;
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// The features `backend` claims in its [`Capabilities`] but answers "unsupported" for, asked
/// once each against `session` in `directory`. Empty for an honest backend. For test doubles: it
/// really compacts, rewinds and titles the session it is given.
pub async fn unserved_claims<B: Backend>(
    backend: &B,
    session: &SessionId,
    directory: &str,
) -> Vec<&'static str> {
    use ftll_backend::BackendError::Unsupported;
    let can = backend.capabilities();
    let run = RunId("claims".into());
    let message = backend.new_message_ref();
    let mut unserved = Vec::new();
    let mut check = |claimed: bool, name: &'static str, unsupported: bool| {
        if claimed && unsupported {
            unserved.push(name);
        }
    };
    check(
        can.generate_title,
        "generate_title",
        matches!(backend.generate_title(session).await, Err(Unsupported { .. })),
    );
    check(
        can.fork,
        "fork",
        matches!(
            backend.fork_session(session, ForkPoint::default()).await,
            Err(Unsupported { .. })
        ),
    );
    check(
        can.generate_text,
        "generate_text",
        matches!(
            backend.generate_text(session, "a line", None).await,
            Err(Unsupported { .. })
        ),
    );
    check(
        can.session_context,
        "session_context",
        matches!(backend.set_context(session, None).await, Err(Unsupported { .. })),
    );
    check(
        can.providers,
        "providers",
        matches!(backend.providers().await, Err(Unsupported { .. })),
    );
    check(
        can.compact,
        "compact",
        matches!(backend.compact(session, &run).await, Err(Unsupported { .. })),
    );
    check(
        can.rewind,
        "rewind",
        matches!(backend.rewind(session, &message).await, Err(Unsupported { .. })),
    );
    check(
        can.slash_commands,
        "slash_commands (commands)",
        matches!(backend.commands(directory).await, Err(Unsupported { .. })),
    );
    check(
        can.slash_commands,
        "slash_commands (run_command)",
        matches!(
            backend.run_command(session, &run, "review", "").await,
            Err(Unsupported { .. })
        ),
    );
    check(
        can.usage_limits,
        "usage_limits",
        matches!(backend.usage_limits(directory).await, Err(Unsupported { .. })),
    );
    check(
        can.credentials,
        "credentials",
        matches!(
            backend.credentials(ftll_backend::CredentialOp::List).await,
            Err(Unsupported { .. })
        ),
    );
    check(
        can.session_transfer,
        "session_transfer",
        matches!(backend.export_session(session).await, Err(Unsupported { .. })),
    );
    unserved
}
