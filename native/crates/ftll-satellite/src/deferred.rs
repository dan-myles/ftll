//! OpenCode that may start later. On a Mac without OpenCode (or with a version FTLL can't drive),
//! `opencode serve` fails to start; the satellite still runs, so the app connects and onboarding's
//! agent check can say what is wrong and fix it. Until OpenCode starts, every agent call fails
//! saying why; once `setup.fix` installs it, [`Deferred::start`] starts it with the config,
//! secrets and sessions it would have had at boot, and from then on every call goes to it. `ftll
//! up` never restarts.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ftll_backend::{
    Backend, BackendError, Capabilities, ForkPoint, Forked, MessageRef, Models, Prompt, Result, SessionId,
    StartSession,
};
use ftll_opencode::{OpenCode, ServerConfig};
use ftll_protocol::{Answers, ApprovalDecision, ApprovalId, RunId};
use futures_util::future::BoxFuture;

use crate::backends::Sink;

/// What a start needs, kept until one succeeds.
struct Pending {
    native: ServerConfig,
    restricted: ServerConfig,
    sink: Sink,
    sessions: Vec<ftll_opencode::session::Known>,
}

pub struct Deferred {
    running: OnceLock<Arc<OpenCode>>,
    pending: Mutex<Option<Pending>>,
    /// Why it isn't running, while it isn't.
    why: Mutex<String>,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
}

impl Deferred {
    /// Starts OpenCode with `native` and `restricted` now if it can. If it can't, the satellite
    /// runs on without it, keeping what a later [`Deferred::start`] needs.
    pub async fn boot(
        native: ServerConfig,
        restricted: ServerConfig,
        sink: Sink,
        sessions: Vec<ftll_opencode::session::Known>,
    ) -> Arc<Self> {
        let deferred = Arc::new(Self {
            running: OnceLock::new(),
            pending: Mutex::new(Some(Pending {
                native,
                restricted,
                sink,
                sessions,
            })),
            why: Mutex::new(String::new()),
            starting: tokio::sync::Mutex::new(()),
        });
        if let Err(error) = deferred.start().await {
            tracing::warn!(%error, "opencode serve didn't start; running without it until it is fixed");
        }
        deferred
    }

    // Settings and providers
    /// An OpenCode something else runs, already attached: nothing to start later.
    pub fn attached(opencode: OpenCode) -> Arc<Self> {
        let deferred = Self {
            running: OnceLock::new(),
            pending: Mutex::new(None),
            why: Mutex::new(String::new()),
            starting: tokio::sync::Mutex::new(()),
        };
        let _ = deferred.running.set(Arc::new(opencode));
        Arc::new(deferred)
    }

    /// The running OpenCode, once it started.
    pub fn get(&self) -> Option<&Arc<OpenCode>> {
        self.running.get()
    }

    /// Starts OpenCode if it isn't running. Ok when it runs, now or already.
    pub async fn start(&self) -> std::result::Result<(), String> {
        let _one = self.starting.lock().await;
        if self.running.get().is_some() {
            return Ok(());
        }
        let (native, restricted, sink, sessions) = {
            let pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(p) = pending.as_ref() else {
                return Err("OpenCode has nothing to start with".into());
            };
            (
                p.native.clone(),
                p.restricted.clone(),
                p.sink.clone(),
                p.sessions.clone(),
            )
        };
        match OpenCode::start_with_restricted(&native, restricted, sink).await {
            Ok(opencode) => {
                // Every thread's session is kept up to date, from the start.
                opencode.know(sessions);
                let _ = self.running.set(Arc::new(opencode));
                *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = None;
                self.why.lock().unwrap_or_else(PoisonError::into_inner).clear();
                tracing::info!("opencode serve started");
                Ok(())
            }
            Err(error) => {
                let why = format!("it didn't start ({error})");
                *self.why.lock().unwrap_or_else(PoisonError::into_inner) = why.clone();
                Err(why)
            }
        }
    }

    /// Why it isn't running, in a phrase: "it didn't start (…)".
    fn why(&self) -> String {
        let why = self.why.lock().unwrap_or_else(PoisonError::into_inner);
        if why.is_empty() {
            "it hasn't started yet".into()
        } else {
            why.clone()
        }
    }

    fn running(&self) -> Result<&Arc<OpenCode>> {
        self.running.get().ok_or_else(|| {
            BackendError::Other(format!("OpenCode isn't running on this machine: {}", self.why()))
        })
    }
}

// Loadouts: pushed secrets restart a running OpenCode, or wait in the config it will start with.
impl crate::loadout::Restarter for Deferred {
    fn restart(&self, secrets: BTreeMap<String, String>) -> BoxFuture<'_, std::result::Result<(), String>> {
        Box::pin(async move {
            // A start under way has already taken its config: wait for it, then restart what it
            // started or change what the next start takes.
            let _one = self.starting.lock().await;
            if let Some(opencode) = self.running.get() {
                return crate::loadout::Restarter::restart(opencode.as_ref(), secrets).await;
            }
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(p) = pending.as_mut() {
                ftll_opencode::config::set_secrets(&mut p.native, &secrets);
                ftll_opencode::config::set_secrets(&mut p.restricted, &secrets);
            }
            Ok(())
        })
    }

    fn answers(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            match self.running.get() {
                Some(opencode) => crate::loadout::Restarter::answers(opencode.as_ref()).await,
                None => true,
            }
        })
    }
}

// Onboarding: the doctor's view of it.
impl crate::doctor::Harness for Deferred {
    fn health(&self) -> BoxFuture<'_, std::result::Result<crate::doctor::Health, String>> {
        Box::pin(async move {
            match self.running.get() {
                Some(opencode) => crate::doctor::Harness::health(opencode.as_ref()).await,
                None => Err(self.why()),
            }
        })
    }

    fn started(&self) -> bool {
        self.running.get().is_some()
    }

    fn start(&self) -> BoxFuture<'_, std::result::Result<(), String>> {
        Box::pin(Deferred::start(self))
    }
}

impl Backend for Deferred {
    fn id(&self) -> &'static str {
        "opencode"
    }

    fn capabilities(&self) -> Capabilities {
        ftll_opencode::CAPABILITIES
    }

    async fn version(&self) -> Result<String> {
        self.running()?.version().await
    }

    async fn start_session(&self, request: StartSession) -> Result<SessionId> {
        self.running()?.start_session(request).await
    }

    async fn send(
        &self,
        session: &SessionId,
        run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> Result<()> {
        self.running()?.send(session, run, message, prompt).await
    }

    fn new_message_ref(&self) -> MessageRef {
        match self.running.get() {
            Some(opencode) => opencode.new_message_ref(),
            None => MessageRef(format!("msg_{}", uuid::Uuid::new_v4().simple())),
        }
    }

    async fn interrupt(&self, session: &SessionId, run: &RunId) -> Result<()> {
        self.running()?.interrupt(session, run).await
    }

    async fn answer_approval(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        self.running()?.answer_approval(session, approval, decision).await
    }

    async fn answer_question(
        &self,
        session: &SessionId,
        request: &ApprovalId,
        answers: Option<Answers>,
    ) -> Result<()> {
        self.running()?.answer_question(session, request, answers).await
    }

    async fn prepare_session(&self, session: &SessionId) -> Result<()> {
        self.running()?.prepare_session(session).await
    }

    // Composer: every one reaches the running OpenCode.
    async fn models(&self, directory: &str) -> Result<Models> {
        self.running()?.models(directory).await
    }

    async fn configure(&self, session: &SessionId, config: ftll_backend::SessionUpdate) -> Result<()> {
        self.running()?.configure(session, config).await
    }

    async fn commands(&self, directory: &str) -> Result<Vec<ftll_protocol::SlashCommand>> {
        self.running()?.commands(directory).await
    }

    // Usage limits (U6)
    async fn usage_limits(&self, directory: &str) -> Result<Option<ftll_protocol::composer::UsageLimits>> {
        self.running()?.usage_limits(directory).await
    }

    async fn run_command(&self, session: &SessionId, run: &RunId, name: &str, arguments: &str) -> Result<()> {
        self.running()?.run_command(session, run, name, arguments).await
    }

    async fn compact(&self, session: &SessionId, run: &RunId) -> Result<()> {
        self.running()?.compact(session, run).await
    }

    async fn withdraw(&self, session: &SessionId, message: &MessageRef) -> Result<()> {
        self.running()?.withdraw(session, message).await
    }

    async fn rewind(&self, session: &SessionId, message: &MessageRef) -> Result<()> {
        self.running()?.rewind(session, message).await
    }

    async fn delete_session(&self, session: &SessionId) -> Result<()> {
        self.running()?.delete_session(session).await
    }

    fn forget_session(&self, session: &SessionId) {
        if let Some(opencode) = self.running.get() {
            opencode.forget_session(session);
        }
    }

    async fn fork_session(&self, session: &SessionId, at: ForkPoint) -> Result<Forked> {
        self.running()?.fork_session(session, at).await
    }

    async fn set_title(&self, session: &SessionId, title: &str) -> Result<()> {
        self.running()?.set_title(session, title).await
    }

    async fn generate_title(&self, session: &SessionId) -> Result<String> {
        self.running()?.generate_title(session).await
    }

    async fn generate_text(
        &self,
        session: &SessionId,
        prompt: &str,
        model: Option<&str>,
    ) -> Result<ftll_backend::Generated> {
        self.running()?.generate_text(session, prompt, model).await
    }

    // Hub core: a swarm's standing instructions reach the running OpenCode.
    async fn set_context(
        &self,
        session: &SessionId,
        context: Option<&ftll_protocol::hub::Context>,
    ) -> Result<()> {
        self.running()?.set_context(session, context).await
    }

    // Settings and providers: providers and accounts are the running OpenCode's.
    async fn providers(&self) -> Result<ftll_backend::Providers> {
        self.running()?.providers().await
    }

    async fn sign_in(&self, step: ftll_backend::SignInStep) -> Result<ftll_backend::SignInOutcome> {
        self.running()?.sign_in(step).await
    }

    async fn account(
        &self,
        provider: &str,
        account: &str,
        action: ftll_protocol::provider::AccountAction,
    ) -> Result<()> {
        self.running()?.account(provider, account, action).await
    }

    // BYOK (K1): the commander's accounts go into the running OpenCode's store.
    async fn credentials(&self, op: ftll_backend::CredentialOp) -> Result<ftll_backend::CredentialAnswer> {
        self.running()?.credentials(op).await
    }

    // Thread transfer (H9)
    async fn export_session(&self, session: &SessionId) -> Result<Vec<u8>> {
        self.running()?.export_session(session).await
    }

    async fn import_session(
        &self,
        request: ftll_backend::ImportSession,
    ) -> Result<ftll_backend::ImportedSession> {
        self.running()?.import_session(request).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret_in(config: &ServerConfig) -> bool {
        config
            .env
            .iter()
            .any(|(key, value)| key == "FTLL_SECRET_TOKEN" && value == "new")
    }

    #[tokio::test]
    async fn secrets_pushed_during_a_start_reach_the_server_it_starts() {
        // No watchdog to start one: the start fails at once, as with no OpenCode installed.
        let missing = ServerConfig {
            watchdog: ftll_opencode::watchdog::Launch(Vec::new()),
            ..ServerConfig::default()
        };
        let (sink, _events) = crate::backends::channel();
        let deferred = Deferred::boot(missing.clone(), missing, sink, Vec::new()).await;
        assert!(
            deferred.get().is_none(),
            "a missing binary leaves OpenCode waiting to start"
        );

        let start = deferred.starting.lock().await;
        let secrets = BTreeMap::from([("FTLL_SECRET_TOKEN".to_owned(), "new".to_owned())]);
        let restart = tokio::spawn({
            let deferred = deferred.clone();
            async move { crate::loadout::Restarter::restart(deferred.as_ref(), secrets).await }
        });
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
        assert!(!restart.is_finished(), "a restart waits for the start under way");
        drop(start);
        restart.await.expect("restart task").expect("restart");
        let pending = deferred.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = pending.as_ref().expect("still waiting to start");
        assert!(
            secret_in(&pending.native) && secret_in(&pending.restricted),
            "the next start takes the new secret"
        );
    }
}
