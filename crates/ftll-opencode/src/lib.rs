//! OpenCode as an FTLL backend.
//!
//! `ftlld` owns one `opencode serve` process per machine (per account profile, later) and talks to
//! its HTTP API. OpenCode does the agent work: sessions, tools, providers and credentials, including
//! several accounts per provider (`credential.list` / `credential.activate`) and Claude subscriptions
//! through its `claude-agent` provider.
//!
//! Status: the process supervisor works; the HTTP client is not wired yet, so the [`Backend`] methods
//! return [`BackendError::Unsupported`]. See `docs/PLAN.md`.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::Stdio;

use ftll_backend::{Backend, BackendError, Capabilities, EventSink, Result, StartThread};
use ftll_protocol::{PermissionId, ThreadId};
use tokio::process::{Child, Command};

const ID: &str = "opencode";

/// How to start `opencode serve`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// The `opencode` binary. FTLL pins and bundles its own build; `PATH` is the dev fallback.
    pub binary: PathBuf,
    /// Port to listen on, or `None` to pick a free one.
    pub port: Option<u16>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("opencode"),
            port: None,
        }
    }
}

/// A running `opencode serve`, bound to loopback. Killed when dropped.
#[derive(Debug)]
pub struct Server {
    child: Child,
    addr: SocketAddr,
}

impl Server {
    pub fn spawn(config: &ServerConfig) -> std::io::Result<Self> {
        let port = match config.port {
            Some(port) => port,
            None => free_port()?,
        };
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let child = Command::new(&config.binary)
            .args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        tracing::info!(%addr, binary = %config.binary.display(), "started opencode serve");
        Ok(Self { child, addr })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// The OpenCode [`Backend`].
pub struct OpenCode {
    server: Server,
    #[allow(dead_code, reason = "used once the event stream is wired")]
    events: EventSink,
}

impl OpenCode {
    pub fn new(server: Server, events: EventSink) -> Self {
        Self { server, events }
    }

    pub fn server(&self) -> &Server {
        &self.server
    }
}

fn not_yet<T>(feature: &'static str) -> Result<T> {
    Err(BackendError::Unsupported { backend: ID, feature })
}

impl Backend for OpenCode {
    fn id(&self) -> &'static str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            interrupt: true,
            permissions: true,
            multiple_accounts: true,
            custom_mcp_tools: true,
        }
    }

    async fn start_thread(&self, _request: StartThread) -> Result<ThreadId> {
        not_yet("start_thread")
    }

    async fn send(&self, _thread: &ThreadId, _text: String) -> Result<()> {
        not_yet("send")
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        not_yet("interrupt")
    }

    async fn answer_permission(
        &self,
        _thread: &ThreadId,
        _permission: &PermissionId,
        _allow: bool,
    ) -> Result<()> {
        not_yet("answer_permission")
    }
}
