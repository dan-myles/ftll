//! The `ftll` MCP server on this satellite: the tools its agents call (`ftll-mcp`), served on a
//! loopback endpoint that the satellite's own `opencode serve` is configured with.
//!
//! **Who is calling.** OpenCode names the calling session in each `tools/call`
//! (`_meta["ai.opencode/sessionID"]`, which the model can't write). [`Host`] maps it to the thread
//! that owns the session, or, for a subagent's child session, to the thread whose transcript holds
//! that subagent. A session that is no thread's is refused. Arguments never name the caller.
//!
//! **Where tools run.** Every tool so far runs on the commander, so a call goes up the uplink as
//! [`Uplink::ToolCall`] with a fresh request id. The call is sent only on a link that is up: with
//! none for [`GRACE`], it fails with a retryable error, and nothing ran. If the link drops after the call
//! went, it is sent again under the same id on the next link (within [`RELINK`]), which the
//! commander joins to the first attempt or answers from its receipt, so the tool runs once.
//!
//! **Attaching.** OpenCode 2.4.6's runtime MCP routes (`PUT /api/experimental/mcp/{server}` and
//! the client-hosted WebSocket) attach a server to one location (directory) only, and are lost when
//! the server restarts. The satellite starts `opencode serve` itself, so it names this endpoint in
//! the server's start-up config instead ([`ftll_opencode::mcp`]), which applies to every location
//! and to every restart the supervisor makes.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ftll_backend::{Backend, SessionId};
use ftll_link::{Link, LinkError, Payload};
use ftll_mcp::{Call, Registry, ToolResult};
use ftll_protocol::machine::Uplink;
use ftll_protocol::tool::ToolCall;
use ftll_protocol::{MachineId, Reply, RequestId, RunId, ThreadId};
use rusqlite::OptionalExtension;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::Orchestrator;

/// How long a call whose link dropped mid-way waits for the next link to send it again.
pub const RELINK: Duration = Duration::from_secs(30);
/// How long a call waits for a link when there is none, as while the uplink reconnects, before
/// it says the commander is unreachable. Nothing has been sent, so nothing ran.
pub const GRACE: Duration = Duration::from_secs(2);
/// How long a call may take on the commander: more than the longest wait a tool does
/// (`ftll_thread wait`, 15 minutes), less than the execution timeout OpenCode is given.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(16 * 60);
/// The execution timeout OpenCode gets for FTLL's tools, in milliseconds.
pub const EXECUTION_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// The result for a call made while the commander is unreachable.
pub const UNREACHABLE: &str = "FTLL's construct is unreachable from this machine right now, so nothing \
ran. Retry in a moment, or carry on without FTLL's tools.";

/// The link to the commander while it is up, numbered so an old link going down never clears a
/// newer one.
pub type Uplinked = Option<(u64, Link)>;

/// Where the uplink publishes its link for tool calls to use.
#[derive(Clone)]
pub struct UplinkSlot {
    link: Arc<watch::Sender<Uplinked>>,
    next: Arc<AtomicU64>,
}

impl Default for UplinkSlot {
    fn default() -> Self {
        Self {
            link: Arc::new(watch::channel(None).0),
            next: Arc::new(AtomicU64::new(1)),
        }
    }
}

impl UplinkSlot {
    /// `link` is up: the one calls go on. Returns its number for [`UplinkSlot::down`].
    pub fn up(&self, link: Link) -> u64 {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        self.link.send_replace(Some((number, link)));
        number
    }

    /// Puts `link` in the slot until the returned guard drops, which takes it out (unless a newer
    /// link replaced it) and closes it.
    pub fn hold(&self, link: Link) -> Held {
        Held {
            slot: self.clone(),
            number: self.up(link.clone()),
            link,
        }
    }

    /// Link `number` is down, unless a newer one has taken its place.
    pub fn down(&self, number: u64) {
        self.link.send_if_modified(|current| {
            if current.as_ref().is_some_and(|(n, _)| *n == number) {
                *current = None;
                true
            } else {
                false
            }
        });
    }

    pub fn watch(&self) -> watch::Receiver<Uplinked> {
        self.link.subscribe()
    }
}

/// A link in the slot, for as long as this lives. See [`UplinkSlot::hold`].
pub struct Held {
    slot: UplinkSlot,
    number: u64,
    link: Link,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.slot.down(self.number);
        self.link.close("the uplink session ended");
    }
}

/// Runs the calls this satellite's agents make.
pub struct Host<B> {
    orchestrator: Arc<Orchestrator<B>>,
    machine: MachineId,
    uplink: UplinkSlot,
    calls: AtomicU64,
}

impl<B: Backend> Host<B> {
    pub fn new(orchestrator: Arc<Orchestrator<B>>, machine: MachineId, uplink: UplinkSlot) -> Self {
        Self {
            orchestrator,
            machine,
            uplink,
            calls: AtomicU64::new(0),
        }
    }

    /// The thread whose agent runs in `session`: the session's own thread, or the thread whose
    /// transcript holds the subagent working in it.
    pub async fn caller(&self, session: &str) -> Option<ThreadId> {
        self.caller_run(session).await.map(|(thread, _)| thread)
    }

    async fn caller_run(&self, session: &str) -> Option<(ThreadId, Option<RunId>)> {
        let session = SessionId(session.to_owned());
        let owned = self
            .orchestrator
            .with(move |inner, _| {
                inner
                    .sessions
                    .get(&session)
                    .map(|thread| (thread.clone(), inner.active.get(thread).cloned()))
                    .ok_or(session)
            })
            .await;
        let session = match owned {
            Ok(owner) => return Some(owner),
            Err(session) => session,
        };
        self.orchestrator
            .read(move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT thread, run FROM items
                         WHERE json_extract(json, '$.body.type') = 'subagent'
                           AND json_extract(json, '$.body.session') = ?1
                         LIMIT 1",
                        [session.0.as_str()],
                        |row| Ok((ThreadId(row.get(0)?), row.get::<_, Option<String>>(1)?.map(RunId))),
                    )
                    .optional()
                    .ok()
                    .flatten()
            })
            .await
    }

    /// A request id no other call from this machine has.
    fn request(&self) -> RequestId {
        let n = self.calls.fetch_add(1, Ordering::Relaxed);
        RequestId(format!(
            "tool:{}:{}:{n}",
            self.machine,
            uuid::Uuid::new_v4().simple()
        ))
    }

    async fn run(&self, call: Call) -> ToolResult {
        let Some(session) = call.session else {
            return ToolResult::error(
                "FTLL can't tell which thread is calling: the agent harness didn't name its session.",
            );
        };
        let Some((caller, run)) = self.caller_run(&session).await else {
            tracing::info!(%session, tool = %call.tool, "a tool call from a session no thread owns");
            return ToolResult::error(
                "FTLL's tools work only in FTLL threads, and this session is none of them.",
            );
        };
        // Resolve the caller before consulting the durable session guard. A tool can
        // publish indirectly through other threads, so no FTLL MCP calls leave this turn.
        let id = caller.clone();
        if self
            .orchestrator
            .read(move |store| crate::git::autopilot::guarded(store, &id))
            .await
        {
            return ToolResult::error(
                "Autopilot can only read and edit its candidate. The Construct publishes it.",
            );
        }
        if let Some(max) = self.orchestrator.options.max_runtime_mode {
            let id = caller.clone();
            let Ok(Some(thread)) = self.orchestrator.read(move |store| store.thread(&id)).await else {
                return ToolResult::error("Cannot check the calling thread's permission mode.");
            };
            if let Err(error) = crate::approvals::managed::check(Some(max), thread.runtime_mode) {
                return ToolResult::error(error.message);
            }
        }
        // Baku (B1): `ftll_3d` runs here, on this machine's Baku, never on the commander.
        if call.tool == ftll_mcp::tools::three_d::NAME {
            return self.three_d(&caller, &call.arguments).await;
        }
        // Artifacts (H5): a file to publish goes up first, and the call names its blob.
        let upload = match ftll_mcp::tools::artifact::upload_path(&call.tool, &call.arguments) {
            Some(path) => {
                match crate::artifacts::upload(&self.orchestrator, &self.uplink, &caller, &path).await {
                    Ok(upload) => Some(upload),
                    Err(why) => return ToolResult::error(why),
                }
            }
            None => None,
        };
        // Issues agents file (I1): a report carries the caller's checkout, read here.
        let checkout = if call.tool == ftll_mcp::tools::issue::NAME {
            self.checkout(&caller).await
        } else {
            None
        };
        let call = ToolCall {
            request: self.request(),
            caller,
            run,
            tool: call.tool,
            arguments: call.arguments,
            upload,
            checkout,
        };
        forward(&self.uplink, call, CALL_TIMEOUT, RELINK).await
    }
}

impl<B: Backend> Host<B> {
    // Issues agents file (I1)
    /// The caller's checkout: its folder, branch and revision. Best effort: a report without it
    /// is still a report.
    async fn checkout(&self, caller: &ThreadId) -> Option<ftll_protocol::feedback::Checkout> {
        let root = self
            .orchestrator
            .files_root(&ftll_protocol::files::Scope::Thread(caller.clone()))
            .await
            .ok()?;
        let status = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            crate::git::ops::status(&root, false),
        )
        .await
        .ok()?;
        Some(ftll_protocol::feedback::Checkout {
            workspace: root.to_string_lossy().into_owned(),
            branch: status.branch,
            revision: status.head,
        })
    }

    // Baku (B1)
    async fn three_d(&self, caller: &ThreadId, arguments: &serde_json::Value) -> ToolResult {
        let action = match ftll_mcp::tools::three_d::action(arguments) {
            Ok(action) => action,
            Err(result) => return result,
        };
        if !crate::baku::auto::usable() {
            return ToolResult::error(
                "3D isn't available on this machine: Baku isn't installed here, or 3D is off.",
            );
        }
        let Some(home) = crate::baku::home() else {
            return ToolResult::error("3D isn't available on this machine.");
        };
        if crate::baku::program().is_none() {
            return ToolResult::error("Baku is still installing on this machine. Try again in a minute.");
        }
        let root = match self
            .orchestrator
            .files_root(&ftll_protocol::files::Scope::Thread(caller.clone()))
            .await
        {
            Ok(root) => root,
            Err(error) => {
                return ToolResult::error(format!(
                    "FTLL can't find this thread's checkout: {}",
                    error.message
                ));
            }
        };
        let closing = match &action {
            ftll_mcp::tools::three_d::Action::Close { path } => {
                Some(path.clone().unwrap_or_else(|| "scene.blend".into()))
            }
            _ => None,
        };
        match crate::baku::scene::call(home, caller, &root, action).await {
            Ok(mut value) => {
                // A closed scene's .blend and its render go to the thread as artifacts, as a
                // settled one's do.
                let render = value["render"].as_str().map(str::to_owned);
                if let Some(blend) = closing
                    && let Err(why) = crate::baku::settle::publish(
                        &self.orchestrator,
                        &self.uplink,
                        caller,
                        &blend,
                        render.as_deref(),
                    )
                    .await
                {
                    value["artifact"] = format!(
                        "The .blend is saved, but couldn't be added to the thread's artifacts: {why}"
                    )
                    .into();
                }
                ToolResult::json(&value)
            }
            Err(why) => ToolResult::error(why),
        }
    }
}

impl<B: Backend> ftll_mcp::Host for Host<B> {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
        Box::pin(self.run(call))
    }
}

/// Sends `call` to the commander on the link in `uplink` and returns what it answered. See the
/// module docs for what happens when the link is down or drops.
pub async fn forward(uplink: &UplinkSlot, call: ToolCall, timeout: Duration, relink: Duration) -> ToolResult {
    let secret = call.tool == ftll_mcp::tools::secret::NAME;
    let payload = match Payload::json(&Uplink::ToolCall(call)) {
        Ok(payload) => payload,
        Err(error) => return ToolResult::error(format!("FTLL could not send the call: {error}")),
    };
    let mut links = uplink.watch();
    let unsent = Instant::now() + GRACE.min(relink);
    // Set once the call has gone out on some link: from then on it may have run.
    let mut dropped_at: Option<Instant> = None;
    loop {
        let current = links
            .borrow_and_update()
            .clone()
            .filter(|(_, link)| !link.is_closed());
        let Some((number, link)) = current else {
            let deadline = match dropped_at {
                Some(dropped) => dropped + relink,
                None => unsent,
            };
            let back = tokio::time::timeout_at(deadline.into(), links.changed()).await;
            if !matches!(back, Ok(Ok(()))) {
                return ToolResult::error(match dropped_at {
                    None if secret => "The construct isn't reachable. FTLL can't use secrets. Nothing ran.",
                    None => UNREACHABLE,
                    Some(_) => {
                        "The link to FTLL's construct dropped while this call ran, and isn't back, so it may \
                         or may not have run. Check (for a launch, the thread tool's `list`) before calling again."
                    }
                });
            }
            continue;
        };
        match link.request_raw(payload.clone(), timeout).await {
            Ok(reply) => {
                return match reply.decode::<Reply>() {
                    Ok(Reply::ToolResult { result }) => result,
                    Ok(other) => ToolResult::error(format!("FTLL's construct answered {other:?}")),
                    Err(error) => ToolResult::error(format!("FTLL's construct answered badly: {error}")),
                };
            }
            Err(LinkError::Remote(error)) => return ToolResult::error(error.message),
            Err(LinkError::Overloaded(_)) if !link.is_closed() => {
                // Never sent: the link refused to queue it.
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(LinkError::TooLarge { size, limit }) => {
                return ToolResult::error(format!(
                    "The call is {size} bytes, over the link's {limit}-byte limit."
                ));
            }
            Err(LinkError::Timeout(_)) => {
                return ToolResult::error(
                    "FTLL's construct took too long to answer, so this call may or may not have run. Check \
                     before calling again.",
                );
            }
            Err(error) => {
                tracing::debug!(%error, "the uplink dropped during a tool call; it goes again on the next link");
                dropped_at.get_or_insert_with(Instant::now);
                uplink.down(number);
            }
        }
    }
}

/// Serves the `ftll` MCP server's tools on `listener` for `token`, running calls on `host`, until
/// accepting fails.
pub async fn serve<B: Backend>(
    listener: TcpListener,
    token: String,
    host: Arc<Host<B>>,
) -> std::io::Result<()> {
    let mut registry = Registry::with_defaults();
    // Baku (B1): listed only where Baku runs and 3D is on.
    registry.add_gated(
        ftll_mcp::tools::three_d::SPEC,
        ftll_mcp::registry::Gate(Arc::new(crate::baku::auto::usable)),
    );
    ftll_mcp::http::serve(listener, token, registry, host).await
}
