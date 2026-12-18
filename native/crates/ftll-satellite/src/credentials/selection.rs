use std::sync::Arc;

use ftll_backend::Backend;
use ftll_protocol::credential::{LoginChoice, Selection, ThreadLogin};
use ftll_protocol::{ErrorCode, Event, Reply, RequestId, RpcError, Thread, ThreadId};

use super::{Credentials, Known};
use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::store::{Batch, Outcome};

impl Known {
    pub(super) fn choices(&self, thread: &Thread) -> Vec<LoginChoice> {
        let Some((provider, model)) = thread.model.as_deref().and_then(|m| m.split_once('/')) else {
            return vec![];
        };
        self.pin_targets
            .iter()
            .filter_map(|(id, target)| {
                let copy = self.copies.get(id)?;
                (target.endpoint.id == provider
                    && target.endpoint.models.iter().any(|m| m.id == model)
                    && target.choice.pin.version == copy.version
                    && !self.pins.as_ref().is_some_and(|p| p.gateway.refused(id))
                    && !self.reported.contains(&(id.clone(), copy.version)))
                .then(|| target.choice.clone())
            })
            .collect()
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) fn login_store(&self) -> Result<Arc<Credentials>, RpcError> {
        let unsupported = || {
            RpcError::new(
                ErrorCode::Unsupported,
                "This machine can't pin a login. Use a managed OpenCode server with thread logins.",
            )
        };
        let method = self.backend()?.capabilities().thread_login;
        if !self.settings.managed()
            || method.is_none()
            || (method == Some(ftll_backend::LoginMethod::Proxy) && !cfg!(bundled_cliproxy))
        {
            return Err(unsupported());
        }
        self.logins
            .credentials
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(unsupported)
    }

    pub(crate) fn login_allowed(&self, thread: &Thread) -> bool {
        let Some((provider, _)) = thread.model.as_deref().and_then(|m| m.split_once('/')) else {
            return false;
        };
        if self.settings.text_model().is_some_and(|m| !m.is_empty()) {
            return false;
        }
        !self
            .settings
            .get()
            .get("providers.disabled", Some(&thread.project))
            .as_array()
            .is_some_and(|off| off.iter().any(|id| id.as_str() == Some(provider)))
    }

    pub(crate) async fn thread_logins(&self, thread: ThreadId) -> Outcome {
        let credentials = self.login_store()?;
        let known = credentials.known.read().await;
        let stored = self
            .read(move |s| s.thread(&thread))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("thread"))?;
        let choices = if self.login_allowed(&stored) {
            known.choices(&stored)
        } else {
            Vec::new()
        };
        Ok(Reply::ThreadLogins {
            current: stored.login,
            choices,
        })
    }

    pub(crate) async fn set_thread_login(
        &self,
        request: RequestId,
        thread: ThreadId,
        revision: u64,
        selection: Selection,
    ) -> Outcome {
        let _gate = self.enter_thread(&thread).await;
        self.transfer.refuse(&thread)?;
        let _changing = self.change_login(&thread)?;
        let credentials = self.login_store()?;
        let known = credentials.known.read().await;
        let id = thread.clone();
        let before = self
            .read(move |s| s.thread(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("thread"))?;
        let pin = match selection {
            Selection::Default => None,
            Selection::Pin(pin) => {
                if !self.login_allowed(&before) || !known.choices(&before).iter().any(|c| c.pin == pin) {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        "This login isn't available for the selected model. Refresh the list and choose again.",
                    ));
                }
                Some(pin)
            }
        };
        self.with(move |inner, live| {
            let stored = inner
                .store
                .thread(&thread)
                .map_err(internal)?
                .ok_or_else(|| not_found("thread"))?;
            if stored.login.revision != revision || stored.model != before.model {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "The login or model changed. Refresh the list and choose again.",
                ));
            }
            if stored.login.pin == pin {
                return Ok(Reply::Accepted);
            }
            if inner.active.contains_key(&thread)
                || inner.waiting.contains_key(&thread)
                || inner.allowed.stopping.contains_key(&thread)
                || inner.store.has_pending_input(&thread).map_err(internal)?
                || inner.store.has_running_items(&thread).map_err(internal)?
            {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "Wait for this thread and its agents to finish. Send or discard pending messages first.",
                ));
            }
            let login = ThreadLogin {
                revision: revision
                    .checked_add(1)
                    .ok_or_else(|| RpcError::internal("login revision exhausted"))?,
                pin,
            };
            inner.commit(
                live,
                Batch {
                    events: vec![Event::ThreadLoginChanged { thread, login }],
                    receipt: Some((request, Reply::Accepted)),
                    ..Batch::default()
                },
            )?;
            Ok(Reply::Accepted)
        })
        .await
    }
}
