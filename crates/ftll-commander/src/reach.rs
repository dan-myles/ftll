//! Dogfood follow-ups (F3): who can reach the commander, chosen in the app (`machine.reach`)
//! and changed while it runs.
//!
//! - **This machine only** listens on loopback; **LAN** on every interface; **Tailscale** on the
//!   tailnet address and loopback ([`crate::listen`]). Other machines link over TLS or iroh
//!   either way, and a plaintext link is still admitted only from loopback ([`crate::auth`]).
//! - **A live rebind.** A change stops accepting on the old listeners (links already open stay:
//!   each runs on a task of its own), binds the new ones on the same port, and moves the iroh
//!   endpoint and the commander's relay to the new address. iroh links on the old endpoint
//!   reconnect and resume on their own, as after `--relay auto` switches. If the new address
//!   can't be bound (Tailscale isn't up), the old one is bound again and the change is refused
//!   with the reason.
//! - **Kept.** The choice is written to `reach.json` in the commander's folder, and the next
//!   start uses it.
//! - **The command line wins.** `--listen` on `ftll up` or `ftll commander` (or in a service's
//!   flags) fixes it: the app shows why and can't change it. A listener handed over by a parent
//!   process (`FTLL_LISTEN_ON_STDIN`) can't move either.
//! - Changes are serialized: one at a time, each re-reading where it stands under the lock.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ftll_link::transport::tcp::TcpListener;
use ftll_protocol::machine::Reach as Choice;
use ftll_protocol::{ErrorCode, RpcError};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::Commander;
use crate::listen::{self, Bound, Listen};

/// The file in the commander's folder that keeps the choice.
pub const FILE: &str = "reach.json";

#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    reach: Choice,
}

/// The `Listen` a choice binds.
pub fn listen_for(choice: Choice) -> Listen {
    match choice {
        Choice::ThisMachine => Listen::Loopback,
        Choice::Lan => Listen::Lan,
        Choice::Tailnet => Listen::Tailscale,
    }
}

/// The choice a `Listen` is, when it is one of the three.
pub fn choice_of(listen: &Listen) -> Option<Choice> {
    match listen {
        Listen::Loopback => Some(Choice::ThisMachine),
        Listen::Lan => Some(Choice::Lan),
        Listen::Tailscale => Some(Choice::Tailnet),
        Listen::Addr(_) => None,
    }
}

/// The choice kept in `dir`, if one was. Unreadable is none.
pub fn kept(dir: &Path) -> Option<Choice> {
    let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
    serde_json::from_str::<Kept>(&text).ok().map(|kept| kept.reach)
}

/// Keeps `choice` in `dir`: written beside, then renamed over, so a crash leaves the old one or
/// the new one, never half.
fn keep(dir: &Path, choice: Choice) -> io::Result<()> {
    let text = serde_json::to_string(&Kept { reach: choice }).map_err(io::Error::other)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, dir.join(FILE))
}

/// The listeners serving now, and where.
struct Live {
    listen: Listen,
    port: u16,
    serving: Vec<JoinHandle<()>>,
}

/// Where the commander listens, and the changes to it.
pub struct Reach {
    dir: PathBuf,
    /// Why it can't change, in a sentence, when it can't.
    fixed: Option<String>,
    live: tokio::sync::Mutex<Live>,
    /// What [`Reach::now`] says without the lock.
    now: Mutex<Listen>,
    /// Where an accept loop that ends on its own (a listener failed) says so.
    failed: mpsc::UnboundedSender<io::Result<()>>,
}

impl std::fmt::Debug for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reach")
            .field("now", &self.listen())
            .field("fixed", &self.fixed)
            .finish_non_exhaustive()
    }
}

/// What to listen on at start: `--listen` when given (fixed), else the kept choice, else this
/// machine only. A handed-over listener fixes it too.
pub fn at_start(dir: &Path, given: Option<&Listen>) -> (Listen, Option<String>) {
    let handed = std::env::var_os(ftll_link::transport::tcp::LISTEN_ON_STDIN).is_some_and(|v| v == "1");
    if handed {
        let listen = given.cloned().unwrap_or(Listen::Loopback);
        return (
            listen,
            Some("This commander's listener was handed to it by the process that started it, so it stays where it is.".into()),
        );
    }
    match given {
        Some(listen) => (
            listen.clone(),
            Some(format!(
                "The command line chose where this commander listens (--listen {}). Start it without --listen to choose here.",
                listen.name()
            )),
        ),
        None => (kept(dir).map(listen_for).unwrap_or(Listen::Loopback), None),
    }
}

impl Reach {
    /// Serves `bound` (bound for `listen`) and returns the reach that changes it, and where an
    /// accept loop that fails says so.
    pub fn serve(
        commander: &Arc<Commander>,
        dir: PathBuf,
        listen: Listen,
        fixed: Option<String>,
        bound: Bound,
    ) -> (Arc<Reach>, mpsc::UnboundedReceiver<io::Result<()>>) {
        let (failed, failures) = mpsc::unbounded_channel();
        let port = bound.local.port();
        let serving = spawn(commander, bound.listeners, &failed);
        let reach = Arc::new(Reach {
            dir,
            fixed,
            live: tokio::sync::Mutex::new(Live {
                listen: listen.clone(),
                port,
                serving,
            }),
            now: Mutex::new(listen),
            failed,
        });
        (reach, failures)
    }

    /// Where it listens now.
    pub fn listen(&self) -> Listen {
        self.now.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Why it can't change, when it can't.
    pub fn fixed(&self) -> Option<&str> {
        self.fixed.as_deref()
    }

    /// Lets `choice` reach the commander from now on (see the module docs).
    pub async fn set(&self, commander: &Arc<Commander>, choice: Choice) -> Result<(), RpcError> {
        if let Some(why) = &self.fixed {
            return Err(RpcError::new(ErrorCode::Unsupported, why.clone()));
        }
        let mut live = self.live.lock().await;
        let to = listen_for(choice);
        if live.listen == to {
            return self.persist(choice);
        }
        // Stop accepting on the old listeners, and wait until their sockets are closed, so the
        // same port can be bound again. Links already accepted run on tasks of their own.
        for task in live.serving.drain(..) {
            task.abort();
            let _ = task.await;
        }
        let bound = match listen::bind(&to, live.port).await {
            Ok(bound) => bound,
            Err(error) => {
                // Back where it was; a failure here too is the listener failing.
                match listen::bind(&live.listen, live.port).await {
                    Ok(old) => live.serving = spawn(commander, old.listeners, &self.failed),
                    Err(again) => {
                        let _ = self.failed.send(Err(again));
                    }
                }
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    format!("{}: {}", reason(choice), sentence(&error.to_string())),
                ));
            }
        };
        commander
            .trust()
            .advertise(bound.advertise.clone(), bound.warning.clone());
        let place = crate::network::Place {
            bind: bound
                .listeners
                .first()
                .and_then(|l| l.local_addr().ok())
                .map(|a| a.ip())
                .unwrap_or(bound.local.ip()),
            advertise: bound.advertise.host.parse().unwrap_or(bound.local.ip()),
            port: bound.local.port(),
            fixed: true,
        };
        live.serving = spawn(commander, bound.listeners, &self.failed);
        live.listen = to.clone();
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) = to.clone();
        tracing::info!(reach = ?choice, "the commander listens somewhere else now");
        if let Some(network) = commander.network() {
            // TCP already moved; iroh follows. A failure here leaves TCP where it went.
            network.rebind(commander, to, place).await.map_err(|error| {
                RpcError::new(
                    ErrorCode::Internal,
                    format!("The commander listens there now, but its iroh endpoint didn't move: {error}"),
                )
            })?;
        }
        self.persist(choice)
    }

    fn persist(&self, choice: Choice) -> Result<(), RpcError> {
        keep(&self.dir, choice).map_err(|error| {
            RpcError::new(
                ErrorCode::Internal,
                format!("It changed, but couldn't be kept for the next start: {error}"),
            )
        })
    }
}

/// Why a choice couldn't be bound, as the start of a sentence.
fn reason(choice: Choice) -> &'static str {
    match choice {
        Choice::ThisMachine => "The commander couldn't listen on this machine alone",
        Choice::Lan => "The commander couldn't listen on the local network",
        Choice::Tailnet => "The commander couldn't listen on the tailnet",
    }
}

fn sentence(text: &str) -> String {
    let mut out = text.trim().to_owned();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// An accept loop per listener; one that ends on its own (not aborted) reports to `failed`.
fn spawn(
    commander: &Arc<Commander>,
    listeners: Vec<TcpListener>,
    failed: &mpsc::UnboundedSender<io::Result<()>>,
) -> Vec<JoinHandle<()>> {
    listeners
        .into_iter()
        .map(|listener| {
            let (commander, failed) = (commander.clone(), failed.clone());
            tokio::spawn(async move {
                let _ = failed.send(commander.serve(listener).await);
            })
        })
        .collect()
}

// N3/S5
/// Tailscale vouching on when the commander is reached over the tailnet and
/// `machines.tailscale_approve` is on, with the commander's own tailnet address; off otherwise.
/// Called at start and after a change of either. `FTLL_TAILSCALE` names another `tailscale`.
pub async fn sync_tailnet(commander: &Arc<Commander>) {
    let on = commander
        .read(|core| {
            crate::settings::store::load(core.conn())
                .ok()?
                .resolve("machines.tailscale_approve", None, None)
                .value
                .as_bool()
        })
        .await
        .unwrap_or(false);
    let over_tailnet = commander
        .reach()
        .is_some_and(|reach| reach.listen() == Listen::Tailscale);
    let own = commander
        .trust()
        .advertised()
        .and_then(|endpoint| endpoint.host.parse::<std::net::IpAddr>().ok())
        .filter(|ip| crate::auth::tailnet::is_tailnet(*ip));
    let tailscale = std::env::var_os("FTLL_TAILSCALE").map_or_else(|| "tailscale".into(), PathBuf::from);
    let tailnet = match own {
        Some(own) if on && over_tailnet => Some(crate::auth::tailnet::Tailnet { own, tailscale }),
        _ => None,
    };
    tracing::info!(
        vouching = tailnet.is_some(),
        "Tailscale vouching for new machines"
    );
    commander.trust().set_tailnet(tailnet);
}
