//! The opening exchange: preamble, `Hello`, then `Welcome` or a refusal.

use ftll_protocol::PROTOCOL_VERSION;
use ftll_protocol::link::{Handshake, Hello, PREAMBLE, Refusal, RefusalCode, Role, Welcome};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::LinkError;
use crate::frame::{Frame, MAX_HANDSHAKE, read_frame};
use crate::link::{LinkConfig, MIN_FRAME};

/// Decides who may link. Runs on the accepting side after the version check, before `Welcome`.
///
/// This is the seam for unit C3's pairing codes and device tokens: an implementation checks
/// `hello.auth` and returns who the dialer is, which the server keeps beside the link.
pub trait Authenticator: Send + Sync {
    /// Who an admitted dialer is.
    type Identity: Send + 'static;

    fn admit(&self, hello: &Hello) -> impl Future<Output = Result<Self::Identity, Refusal>> + Send;
}

/// Admits any dialer whose role is in the list, without a credential. Only for transports that
/// already vouch for the other end: in-memory, and SSH stdio.
#[derive(Debug, Clone)]
pub struct Trusted {
    pub roles: Vec<Role>,
}

impl Trusted {
    pub fn roles(roles: impl IntoIterator<Item = Role>) -> Self {
        Self {
            roles: roles.into_iter().collect(),
        }
    }
}

impl Authenticator for Trusted {
    type Identity = Role;

    async fn admit(&self, hello: &Hello) -> Result<Role, Refusal> {
        if self.roles.contains(&hello.role) {
            Ok(hello.role)
        } else {
            Err(Refusal::new(
                RefusalCode::Role,
                format!("this end does not take {:?} links", hello.role),
            ))
        }
    }
}

fn violation(message: impl Into<String>) -> LinkError {
    LinkError::closed(format!("handshake: {}", message.into()))
}

/// An I/O failure during the handshake. An iroh connection refused by key closes before the
/// handshake can finish, whichever read or write notices first: that is the other side's answer.
fn io_violation(doing: &str, error: &std::io::Error) -> LinkError {
    match crate::iroh::refused(error) {
        Some(refusal) => LinkError::Refused(refusal),
        None => violation(format!("{doing}: {error}")),
    }
}

async fn read_preamble<R: AsyncRead + Unpin>(reader: &mut R) -> Result<(), LinkError> {
    let mut got = [0u8; PREAMBLE.len()];
    reader
        .read_exact(&mut got)
        .await
        .map_err(|error| io_violation("reading the preamble", &error))?;
    if &got == PREAMBLE {
        return Ok(());
    }
    let prefix = &PREAMBLE[..PREAMBLE.len() - 2];
    if got.starts_with(prefix) {
        Err(violation(format!(
            "the other side speaks link framing {:?}, this side {:?}",
            String::from_utf8_lossy(&got[prefix.len()..]).trim_end(),
            String::from_utf8_lossy(&PREAMBLE[prefix.len()..]).trim_end(),
        )))
    } else if got.starts_with(b"{") {
        // FTLL before protocol 7 spoke JSON lines; its first answer is a JSON goodbye.
        Err(violation(
            "the other side speaks FTLL's older JSON-lines protocol; update it",
        ))
    } else {
        Err(violation("the other side is not an FTLL link"))
    }
}

async fn read_handshake<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Handshake, LinkError> {
    match read_frame(reader, MAX_HANDSHAKE).await {
        Ok(Some(Frame::Handshake(body))) => {
            serde_json::from_slice(&body).map_err(|error| violation(format!("unreadable handshake: {error}")))
        }
        Ok(Some(other)) => Err(violation(format!("expected a handshake, got {other:?}"))),
        Ok(None) => Err(violation("the other side hung up")),
        Err(crate::frame::ReadError::Io(error)) => Err(io_violation("reading", &error)),
        Err(error) => Err(violation(error.to_string())),
    }
}

async fn write_handshake<W: AsyncWrite + Unpin>(
    writer: &mut W,
    preamble: bool,
    message: &Handshake,
) -> Result<(), LinkError> {
    let mut bytes = Vec::new();
    if preamble {
        bytes.extend_from_slice(PREAMBLE);
    }
    let body = serde_json::to_vec(message).map_err(LinkError::payload)?;
    Frame::Handshake(body).encode(&mut bytes);
    writer
        .write_all(&bytes)
        .await
        .map_err(|error| io_violation("writing", &error))?;
    writer
        .flush()
        .await
        .map_err(|error| io_violation("writing", &error))
}

/// The dialer's half. Returns the acceptor's `Welcome`.
pub(crate) async fn dial<R, W>(
    reader: &mut R,
    writer: &mut W,
    config: &LinkConfig,
) -> Result<Welcome, LinkError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let hello = Handshake::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        role: config.role,
        name: config.name.clone(),
        auth: config.auth.clone(),
        max_frame: config.max_frame,
        software: config.software.clone(),
        machine: config.machine.clone(),
    });
    write_handshake(writer, true, &hello).await?;
    read_preamble(reader).await?;
    match read_handshake(reader).await? {
        Handshake::Welcome(welcome) => {
            if welcome.protocol != PROTOCOL_VERSION {
                return Err(violation(format!(
                    "welcomed with protocol {} but this side speaks {PROTOCOL_VERSION}",
                    welcome.protocol
                )));
            }
            if welcome.max_frame < MIN_FRAME {
                return Err(violation(format!(
                    "the other side's frame limit {} is below the minimum {MIN_FRAME}",
                    welcome.max_frame
                )));
            }
            Ok(welcome)
        }
        Handshake::Refused(refusal) => Err(LinkError::Refused(refusal)),
        Handshake::Hello(_) => Err(violation("both sides dialed")),
    }
}

/// Tells the dialer why, best effort, and fails: the link closes either way.
async fn refuse<W: AsyncWrite + Unpin, T>(writer: &mut W, refusal: Refusal) -> Result<T, LinkError> {
    let _ = write_handshake(writer, true, &Handshake::Refused(refusal.clone())).await;
    Err(LinkError::Refused(refusal))
}

/// The acceptor's half. Returns the dialer's `Hello` and what the authenticator made of it.
pub(crate) async fn accept<R, W, A>(
    reader: &mut R,
    writer: &mut W,
    config: &LinkConfig,
    auth: &A,
) -> Result<(Hello, A::Identity), LinkError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    A: Authenticator,
{
    read_preamble(reader).await?;
    let hello = match read_handshake(reader).await? {
        Handshake::Hello(hello) => hello,
        _ => return Err(violation("expected a hello")),
    };
    if hello.protocol != PROTOCOL_VERSION {
        let mut refusal = Refusal::new(
            RefusalCode::Version,
            format!(
                "this side speaks protocol {PROTOCOL_VERSION}, the dialer {}",
                hello.protocol
            ),
        );
        // Auto-updates (U7): which build to take to speak this side's protocol.
        refusal.software = config.software.clone();
        refusal.mismatch = Some(ftll_protocol::link::VersionMismatch {
            dialer: hello.protocol,
            acceptor: PROTOCOL_VERSION,
            release: crate::build::version().to_owned(),
        });
        return refuse(writer, refusal).await;
    }
    if hello.max_frame < MIN_FRAME {
        let refusal = Refusal::new(
            RefusalCode::Version,
            format!("frame limit {} is below the minimum {MIN_FRAME}", hello.max_frame),
        );
        return refuse(writer, refusal).await;
    }
    let identity = match auth.admit(&hello).await {
        Ok(identity) => identity,
        Err(refusal) => return refuse(writer, refusal).await,
    };
    let welcome = Handshake::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        role: config.role,
        name: config.name.clone(),
        max_frame: config.max_frame,
        software: config.software.clone(),
        machine: config.machine.clone(),
        log: config.log.clone(),
    });
    write_handshake(writer, true, &welcome).await?;
    Ok((hello, identity))
}
