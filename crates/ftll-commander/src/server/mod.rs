//! The commander's listener: one port for clients and satellites, told apart by `Hello.role`.
//!
//! - [`clients`]: apps. Shell and thread subscriptions are served from the mirrors; commands for
//!   a machine are refused until routing (unit C4b).
//! - [`satellites`]: a satellite's link: registration, the replication feed into its mirror,
//!   heartbeats, and going offline.
//! - [`subscriptions`]: following the commander's log and the mirrors for clients.
//!
//! All state lives in [`Core`], behind one lock, on the blocking pool. A satellite's link holds a
//! [`Generation`]; only the newest link of a machine feeds its mirror or takes it offline, so two
//! links of one machine (a reconnect before the old link is noticed dead) never interleave.

mod clients;
mod satellites;
mod subscriptions;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ftll_link::transport::tcp::TcpListener;
use ftll_link::{Link, LinkConfig, LinkError, Stream};
use ftll_protocol::link::Role;
use ftll_protocol::{LogId, MachineId};

use crate::auth::Trust;
use crate::core::{Core, Generation};

/// This build, as the handshake names it.
pub const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));

/// Everything behind the commander's lock.
pub(crate) struct Inner {
    pub core: Core,
    /// Each online machine's newest link, to close when a newer one registers.
    links: HashMap<MachineId, (Generation, Link)>,
}

pub struct Commander {
    inner: Arc<Mutex<Inner>>,
    log: LogId,
    name: String,
    // Trust
    trust: Arc<Trust>,
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Commander {
    /// Opens the commander's data in `dir` (finishing anything a crash left) as `name`.
    pub async fn open(dir: &Path, name: impl Into<String>) -> std::io::Result<Arc<Self>> {
        let dir = dir.to_owned();
        let (core, trust) = tokio::task::spawn_blocking(move || {
            let core = Core::open(&dir).map_err(std::io::Error::other)?;
            let trust = Trust::open(&dir, &dir.join(crate::core::DATABASE))?;
            Ok::<_, std::io::Error>((core, trust))
        })
        .await
        .map_err(std::io::Error::other)??;
        Ok(Arc::new(Self {
            trust,
            log: core.log().clone(),
            inner: Arc::new(Mutex::new(Inner {
                core,
                links: HashMap::new(),
            })),
            name: name.into(),
        }))
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Who may link: the certificate, the local token and the devices.
    pub fn trust(&self) -> &Arc<Trust> {
        &self.trust
    }

    /// Runs `f` on the state, under the lock, on the blocking pool.
    pub(crate) async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Inner) -> T + Send + 'static,
    ) -> T {
        let inner = self.inner.clone();
        match tokio::task::spawn_blocking(move || f(&mut lock(&inner))).await {
            Ok(value) => value,
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }

    /// Reads the core, for tests and checks.
    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&Core) -> T + Send + 'static) -> T {
        self.with(move |inner| f(&inner.core)).await
    }

    /// This side of every link: the commander, naming itself and its log.
    fn link_config(&self) -> LinkConfig {
        let mut config = LinkConfig::new(Role::Commander, self.name.as_str());
        config.software = Some(SOFTWARE.into());
        config.machine = Some(MachineId(self.name.clone()));
        config.log = Some(self.log.clone());
        config
    }

    /// Accepts links until the listener fails. Pairing links name the listener's address unless
    /// [`Trust::advertise`] set another.
    pub async fn serve(self: Arc<Self>, listener: impl Into<TcpListener>) -> std::io::Result<()> {
        let listener = listener.into();
        if self.trust.advertised().is_none() {
            let addr = listener.local_addr()?;
            let warning = addr
                .ip()
                .is_loopback()
                .then(|| crate::listen::LOOPBACK_ONLY.to_owned());
            let endpoint = ftll_link::pairing::Endpoint {
                host: addr.ip().to_string(),
                port: addr.port(),
            };
            self.trust.advertise(endpoint, warning);
        }
        loop {
            let stream = listener.accept().await?;
            let commander = self.clone();
            tokio::spawn(async move {
                let peer = stream.peer.clone();
                if let Err(error) = commander.connection(stream).await {
                    tracing::debug!(%peer, %error, "link ended with an error");
                }
            });
        }
    }

    /// Serves one link on a byte stream until it closes: TLS if the dialer starts it, then the
    /// handshake, where the trust admits it as its owner or a paired device.
    pub async fn connection(self: Arc<Self>, stream: Stream) -> Result<(), LinkError> {
        let (stream, admission) = self
            .trust
            .secure(stream)
            .await
            .map_err(|error| LinkError::closed(format!("opening the link: {error}")))?;
        let (link, incoming, accepted) = Link::accept(stream, self.link_config(), &admission).await?;
        // Kept with its device until the link ends, so revoking the device closes it.
        let Some(_attached) = self.trust.attach(&accepted.identity, &link).await else {
            return Ok(());
        };
        let identity = accepted.identity;
        match identity.role() {
            Role::Satellite => {
                let bound = identity.machine().map(str::to_owned);
                satellites::serve(self, link, incoming, accepted.hello, bound).await
            }
            Role::Client => clients::serve(self, link, incoming, identity).await,
            // Refused by the admission.
            Role::Commander => Ok(()),
        }
    }
}

/// A goodbye or hang-up is how links normally end.
fn closed_cleanly(error: &LinkError) -> bool {
    match error {
        LinkError::Closed(reason) => {
            reason.starts_with("the other side said goodbye") || reason.starts_with("the other side hung up")
        }
        _ => false,
    }
}
