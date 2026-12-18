//! Bind a public thread model to the Vault copy that was admitted.
//! Only the backend sees private model names.

use ftll_backend::{Backend, LoginMethod, SessionConfig, SessionId, SessionUpdate};
use ftll_protocol::{ErrorCode, RpcError, Thread, credential::Pin};

use crate::orchestrator::{Orchestrator, backend_error};

pub(crate) fn public(model: &str) -> bool {
    !model.trim_start().starts_with("ftll-pin-")
}

pub(crate) fn check_model(model: Option<&str>) -> Result<(), RpcError> {
    if model.is_some_and(|m| !public(m)) {
        return Err(RpcError::bad_request(
            "Choose a public model and select its login separately.",
        ));
    }
    Ok(())
}

fn unavailable() -> RpcError {
    RpcError::new(ErrorCode::Conflict, super::LOGIN_GONE)
}

impl<B: Backend> Orchestrator<B> {
    /// The first Vault push can arrive after session recovery has started.
    pub(crate) async fn wait_for_logins(&self) {
        #[cfg(unix)]
        if let Ok(credentials) = self.login_store() {
            let mut applied = credentials.applied.subscribe();
            let _ = tokio::time::timeout_at(credentials.first_apply_by, applied.wait_for(|v| *v)).await;
        }
    }

    fn login_lock(&self, thread: &ftll_protocol::ThreadId) -> std::sync::Arc<tokio::sync::RwLock<()>> {
        let mut locks = self
            .logins
            .readers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks.retain(|_, g| g.strong_count() > 0);
        let entry = locks.entry(thread.clone()).or_default();
        if let Some(lock) = entry.upgrade() {
            return lock;
        }
        let lock = std::sync::Arc::new(tokio::sync::RwLock::new(()));
        *entry = std::sync::Arc::downgrade(&lock);
        lock
    }

    /// Background drafts coexist with live prompts but not a change of account.
    pub(crate) async fn read_login(
        &self,
        thread: &ftll_protocol::ThreadId,
    ) -> tokio::sync::OwnedRwLockReadGuard<()> {
        self.login_lock(thread).read_owned().await
    }

    pub(crate) fn change_login(
        &self,
        thread: &ftll_protocol::ThreadId,
    ) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, RpcError> {
        self.login_lock(thread).try_write_owned().map_err(|_| {
            RpcError::new(
                ErrorCode::Conflict,
                "Wait for this thread's background work to finish.",
            )
        })
    }

    pub(crate) async fn check_login(&self, thread: &Thread) -> Result<(), RpcError> {
        self.with_login(thread, std::future::ready(Ok(()))).await
    }

    /// Hold the Vault view through the SQLite admission, never through backend I/O.
    pub(crate) async fn with_login<T>(
        &self,
        thread: &Thread,
        admit: impl Future<Output = Result<T, RpcError>>,
    ) -> Result<T, RpcError> {
        check_model(thread.model.as_deref())?;
        let Some(pin) = thread.login.pin.as_ref() else {
            return admit.await;
        };
        if self.settings.text_model().is_some_and(|m| !m.is_empty()) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "The Settings text model overrides the thread login. Clear the text model or use the machine default.",
            ));
        }
        #[cfg(unix)]
        {
            let credentials = self.login_store()?;
            let known = credentials.known.read().await;
            if self.login_allowed(thread) && known.choices(thread).iter().any(|choice| &choice.pin == pin) {
                return admit.await;
            }
        }
        #[cfg(not(unix))]
        let _ = pin;
        Err(unavailable())
    }

    pub(crate) async fn session_config(&self, thread: &Thread) -> Result<SessionConfig, RpcError> {
        self.check_login(thread).await?;
        let mut config = SessionConfig {
            model: thread.model.clone(),
            variant: thread.variant.clone(),
        };
        #[cfg(unix)]
        if let Some(pin) = &thread.login.pin
            && self.backend()?.capabilities().thread_login == Some(LoginMethod::Proxy)
        {
            let credentials = self.login_store()?;
            let routes = credentials.dispatch_routes().await?;
            let public = thread.model.as_deref().ok_or_else(unavailable)?;
            config.model = Some(
                routes
                    .model(&pin.account, pin.version, public)
                    .ok_or_else(unavailable)?,
            );
        }
        Ok(config)
    }

    /// A cleared pin must also restore the ordinary provider before the next prompt.
    pub(crate) async fn bind_login(
        &self,
        thread: &Thread,
        session: &SessionId,
        accepted: Option<&Pin>,
        replay: bool,
    ) -> Result<(), RpcError> {
        if accepted.is_some() && self.logins.effective(thread).as_ref() != accepted {
            return Err(unavailable());
        }
        if thread.login.revision == 0 && thread.login.pin.is_none() {
            return check_model(thread.model.as_deref());
        }
        let config = self.session_config(thread).await?;
        self.backend()?
            .configure(
                session,
                SessionUpdate::Login {
                    config,
                    pin: thread.login.pin.clone(),
                    replay,
                },
            )
            .await
            .map_err(backend_error)?;
        self.check_login(thread).await
    }

    pub(crate) async fn generation_login(
        &self,
        thread: &Thread,
        session: &SessionId,
    ) -> Result<(), RpcError> {
        let text = self.settings.text_model();
        check_model(text.as_deref())?;
        self.bind_login(thread, session, None, false).await
    }
}
