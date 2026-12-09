//! Transports: how a link gets its byte stream.
//!
//! - [`memory`]: two ends in one process, for `ftll up` and tests.
//! - [`tcp`]: LAN, Tailscale and loopback. TLS wraps a [`Stream`] in unit C3 without changing
//!   anything above it.
//! - [`stdio`]: a satellite speaking the link on its stdin and stdout, started over SSH by the
//!   commander (`ssh host ftll satellite --stdio`).

use std::any::Any;
use std::io;

use tokio::io::{AsyncRead, AsyncWrite};

pub type BoxRead = Box<dyn AsyncRead + Send + Unpin>;
pub type BoxWrite = Box<dyn AsyncWrite + Send + Unpin>;

/// A connected byte stream, before the handshake.
pub struct Stream {
    pub reader: BoxRead,
    pub writer: BoxWrite,
    /// Where the other end is, for logs: an address, `memory`, or the command that was run.
    pub peer: String,
    /// Kept alive as long as the link is, then dropped: a child process to kill, for one.
    keep: Option<Box<dyn Any + Send>>,
}

impl Stream {
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        peer: impl Into<String>,
    ) -> Self {
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            peer: peer.into(),
            keep: None,
        }
    }

    pub fn from_duplex(io: impl AsyncRead + AsyncWrite + Send + 'static, peer: impl Into<String>) -> Self {
        let (reader, writer) = tokio::io::split(io);
        Self::new(reader, writer, peer)
    }

    /// Ties `value`'s lifetime to the link's.
    pub fn keep_alive(mut self, value: impl Any + Send) -> Self {
        self.keep = Some(Box::new(value));
        self
    }

    /// Wraps both halves, for TLS or test shaping. Keeps what [`Stream::keep_alive`] holds.
    pub fn map(
        self,
        read: impl FnOnce(BoxRead) -> BoxRead,
        write: impl FnOnce(BoxWrite) -> BoxWrite,
    ) -> Self {
        Self {
            reader: read(self.reader),
            writer: write(self.writer),
            peer: self.peer,
            keep: self.keep,
        }
    }

    pub(crate) fn into_parts(self) -> (BoxRead, BoxWrite, String, Option<Box<dyn Any + Send>>) {
        (self.reader, self.writer, self.peer, self.keep)
    }
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream")
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

/// Makes outgoing connections. The reconnect loop dials again through the same `Dialer`.
pub trait Dialer: Send + Sync {
    fn dial(&self) -> impl Future<Output = io::Result<Stream>> + Send;

    /// Where this dials, for logs.
    fn describe(&self) -> String;
}

pub mod memory {
    //! In-process links. An [`Address`] stands in for a port: listen on it, dial it, drop the
    //! listener to refuse connections, listen again to come back.

    use std::sync::{Arc, Mutex};

    use tokio::sync::mpsc;

    use super::{Dialer, Stream, io};

    /// Bytes each direction of an in-memory stream buffers before a writer waits.
    const BUFFER: usize = 256 * 1024;

    #[derive(Clone, Default)]
    pub struct Address {
        accept: Arc<Mutex<Option<mpsc::UnboundedSender<Stream>>>>,
    }

    impl Address {
        pub fn new() -> Self {
            Self::default()
        }

        /// Fails with `AddrInUse` while another listener on this address is alive.
        pub fn listen(&self) -> io::Result<Listener> {
            let mut slot = self.accept.lock().expect("memory address lock");
            if slot.as_ref().is_some_and(|tx| !tx.is_closed()) {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            let (tx, rx) = mpsc::unbounded_channel();
            *slot = Some(tx);
            Ok(Listener { rx })
        }
    }

    impl Dialer for Address {
        async fn dial(&self) -> io::Result<Stream> {
            let tx = self.accept.lock().expect("memory address lock").clone();
            let (ours, theirs) = tokio::io::duplex(BUFFER);
            match tx {
                Some(tx) if tx.send(Stream::from_duplex(theirs, "memory")).is_ok() => {
                    Ok(Stream::from_duplex(ours, "memory"))
                }
                _ => Err(io::ErrorKind::ConnectionRefused.into()),
            }
        }

        fn describe(&self) -> String {
            "memory".into()
        }
    }

    pub struct Listener {
        rx: mpsc::UnboundedReceiver<Stream>,
    }

    impl Listener {
        /// The next connection; `None` once another listener took the address.
        pub async fn accept(&mut self) -> Option<Stream> {
            self.rx.recv().await
        }
    }

    /// Two connected ends, for when no listener is needed.
    pub fn pair() -> (Stream, Stream) {
        let (a, b) = tokio::io::duplex(BUFFER);
        (Stream::from_duplex(a, "memory"), Stream::from_duplex(b, "memory"))
    }
}

pub mod tcp {
    use std::net::SocketAddr;

    use super::{Dialer, Stream, io};

    /// Dials `host:port`. Resolves on every dial, so a moved Tailscale or DNS name is followed.
    #[derive(Debug, Clone)]
    pub struct TcpDialer {
        pub addr: String,
    }

    impl TcpDialer {
        pub fn new(addr: impl Into<String>) -> Self {
            Self { addr: addr.into() }
        }
    }

    impl Dialer for TcpDialer {
        async fn dial(&self) -> io::Result<Stream> {
            let stream = tokio::net::TcpStream::connect(&self.addr).await?;
            Ok(from_tcp(stream))
        }

        fn describe(&self) -> String {
            self.addr.clone()
        }
    }

    pub struct TcpListener {
        inner: tokio::net::TcpListener,
    }

    impl From<tokio::net::TcpListener> for TcpListener {
        fn from(inner: tokio::net::TcpListener) -> Self {
            Self { inner }
        }
    }

    impl TcpListener {
        pub async fn bind(addr: impl tokio::net::ToSocketAddrs) -> io::Result<Self> {
            Ok(Self {
                inner: tokio::net::TcpListener::bind(addr).await?,
            })
        }

        pub fn local_addr(&self) -> io::Result<SocketAddr> {
            self.inner.local_addr()
        }

        pub async fn accept(&self) -> io::Result<Stream> {
            let (stream, _) = self.inner.accept().await?;
            Ok(from_tcp(stream))
        }
    }

    fn from_tcp(stream: tokio::net::TcpStream) -> Stream {
        // Control frames are small and latency-bound; the writer batches on its own.
        let _ = stream.set_nodelay(true);
        let peer = stream
            .peer_addr()
            .map(|addr| addr.to_string())
            .unwrap_or_else(|_| "tcp".into());
        let (reader, writer) = stream.into_split();
        Stream::new(reader, writer, peer)
    }
}

pub mod stdio {
    //! A link over a process's standard input and output.

    use std::ffi::OsString;
    use std::process::Stdio;

    use super::{Dialer, Stream, io};

    /// The satellite end: this process's stdin and stdout. Nothing else may write to stdout
    /// while the link is up; log to stderr.
    pub fn current() -> Stream {
        Stream::new(tokio::io::stdin(), tokio::io::stdout(), "stdio")
    }

    /// The commander end: starts `program args…` and links over its stdin and stdout, such as
    /// `ssh host ftll satellite --stdio`. The child is killed when the link ends; its stderr is
    /// inherited so its logs stay visible.
    #[derive(Debug, Clone)]
    pub struct CommandDialer {
        pub program: OsString,
        pub args: Vec<OsString>,
    }

    impl CommandDialer {
        pub fn new(
            program: impl Into<OsString>,
            args: impl IntoIterator<Item = impl Into<OsString>>,
        ) -> Self {
            Self {
                program: program.into(),
                args: args.into_iter().map(Into::into).collect(),
            }
        }
    }

    impl Dialer for CommandDialer {
        async fn dial(&self) -> io::Result<Stream> {
            let mut child = tokio::process::Command::new(&self.program)
                .args(&self.args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn()?;
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("no stdin pipe"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("no stdout pipe"))?;
            Ok(Stream::new(stdout, stdin, self.describe()).keep_alive(child))
        }

        fn describe(&self) -> String {
            let mut out = self.program.to_string_lossy().into_owned();
            for arg in &self.args {
                out.push(' ');
                out.push_str(&arg.to_string_lossy());
            }
            out
        }
    }
}
