//! Hub core: a thread's project hub context on its session (`docs/COMMANDER.md` §3.3).
//!
//! Before each turn of any thread, the satellite asks its commander what the thread's session
//! should carry ([`Uplink::HubContext`]): the context block of its project's hub, or nothing for a
//! project with no hub on. The backend sets it on the session ([`Backend::set_context`]): an
//! instruction entry, and for a PM the planner profile. The commander builds the block, so it is
//! current at every turn wherever the thread runs.
//!
//! A turn never waits long on this: with no link to the commander the session keeps what it has,
//! and an answer that takes over [`ASK`] is given up on. A backend that can't carry context
//! ([`ftll_backend::Capabilities::session_context`]) is never asked.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use ftll_backend::{Backend, SessionId};
use ftll_protocol::machine::Uplink;
use ftll_protocol::{Reply, ThreadId};

use crate::mcp::UplinkSlot;
use crate::orchestrator::Orchestrator;

/// How long a turn waits for the commander's answer.
pub const ASK: Duration = Duration::from_secs(2);

/// Where the hub context comes from: the uplink, once the server has one.
#[derive(Default)]
pub struct Hub {
    uplink: Mutex<Option<UplinkSlot>>,
}

impl Hub {
    /// Asks the commander on `slot`'s link from now on.
    pub fn attach(&self, slot: UplinkSlot) {
        *self.uplink.lock().unwrap_or_else(PoisonError::into_inner) = Some(slot);
    }

    fn slot(&self) -> Option<UplinkSlot> {
        self.uplink.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// What `thread`'s session should carry, as the commander says now; `None` when it can't be asked.
async fn ask(slot: &UplinkSlot, thread: &ThreadId) -> Option<Option<ftll_protocol::hub::Context>> {
    let link = slot
        .watch()
        .borrow()
        .clone()
        .map(|(_, link)| link)
        .filter(|link| !link.is_closed())?;
    let uplink = Uplink::HubContext {
        thread: thread.clone(),
    };
    match tokio::time::timeout(ASK, link.request::<_, Reply>(&uplink)).await {
        Ok(Ok(Reply::HubContext { context })) => Some(context),
        Ok(Ok(other)) => {
            tracing::debug!(?other, "the commander answered hub.context oddly");
            None
        }
        Ok(Err(error)) => {
            tracing::debug!(%error, "the commander couldn't say a thread's hub context");
            None
        }
        Err(_) => {
            tracing::debug!(%thread, "the commander took too long to say a thread's hub context");
            None
        }
    }
}

impl<B: Backend> Orchestrator<B> {
    /// Sets `thread`'s hub context on `session` before a turn. Never fails the turn: a session
    /// that couldn't be given its context runs with what it had.
    pub(crate) async fn hub_context(&self, thread: &ThreadId, session: &SessionId) {
        let Ok(backend) = self.backend() else { return };
        if !backend.capabilities().session_context {
            return;
        }
        let Some(slot) = self.hub.slot() else { return };
        let Some(context) = ask(&slot, thread).await else {
            return;
        };
        if let Err(error) = backend.set_context(session, context.as_ref()).await {
            tracing::warn!(%thread, %error, "could not set the thread's hub context; it runs with what it had");
        }
    }
}
