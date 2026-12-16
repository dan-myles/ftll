//! TLS 1.3 for TCP links that leave the machine, with rustls on `aws-lc-rs`, which
//! prefers a post-quantum key exchange (X25519MLKEM768).
//!
//! There is no certificate authority. A commander makes a self-signed certificate on first run
//! ([`ServerIdentity::load_or_create`]) and its SHA-256 [`Fingerprint`] is its identity. A dialer
//! [pins](Pin) that fingerprint, learned from a pairing link, and refuses any other certificate,
//! so names, dates and chains don't matter: only possession of the key behind the pinned
//! certificate does, which the TLS 1.3 handshake signature proves.
//!
//! Both ends wrap a [`Stream`] before the link handshake, so nothing above changes:
//! [`Acceptor::accept`] on the commander, [`TlsDialer`] around any [`Dialer`] on the other end.
//! [`sniff`] tells a TLS client from a plaintext one on a shared port by the first byte.

use std::io;
use std::path::Path;
use std::pin::Pin as StdPin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};

use crate::pairing::Fingerprint;
use crate::transport::{BoxRead, BoxWrite, Dialer, Stream};

/// The first byte of every TLS connection: a handshake record. A link's preamble starts with `F`.
pub const TLS_HANDSHAKE_RECORD: u8 = 0x16;
/// The name a dialer asks for. Ignored by the pinning verifier; it must only be a valid name.
const SERVER_NAME: &str = "ftll-commander";
/// Files under a commander's identity folder.
pub const CERTIFICATE: &str = "cert.der";
pub const KEY: &str = "key.der";

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// A commander's certificate and key.
pub struct ServerIdentity {
    certificate: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
    fingerprint: Fingerprint,
}

impl std::fmt::Debug for ServerIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerIdentity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl ServerIdentity {
    /// A fresh self-signed certificate on a new P-256 key.
    pub fn generate() -> io::Result<Self> {
        let generated =
            rcgen::generate_simple_self_signed(vec![SERVER_NAME.to_owned()]).map_err(io::Error::other)?;
        let certificate = generated.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        Ok(Self {
            fingerprint: Fingerprint::of(&certificate),
            certificate,
            key,
        })
    }

    /// Reads the identity in `dir`, or makes one and writes it there (the key readable only by
    /// this user). The certificate is written last, so a crash mid-way leaves no certificate and
    /// the next start makes a new pair rather than a certificate without its key.
    pub fn load_or_create(dir: &Path) -> io::Result<Self> {
        let (certificate_path, key_path) = (dir.join(CERTIFICATE), dir.join(KEY));
        if certificate_path.exists() {
            let certificate = CertificateDer::from(std::fs::read(&certificate_path)?);
            let key = PrivatePkcs8KeyDer::from(std::fs::read(&key_path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "{} has a certificate but its key {} can't be read: {error}",
                        dir.display(),
                        key_path.display()
                    ),
                )
            })?);
            let identity = Self {
                fingerprint: Fingerprint::of(&certificate),
                certificate,
                key,
            };
            // A key that doesn't match its certificate would fail every handshake; say so now.
            identity.server_config()?;
            return Ok(identity);
        }
        std::fs::create_dir_all(dir)?;
        let identity = Self::generate()?;
        write_private(&key_path, identity.key.secret_pkcs8_der())?;
        write_private(&certificate_path, &identity.certificate)?;
        Ok(identity)
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    fn server_config(&self) -> io::Result<rustls::ServerConfig> {
        rustls::ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(
                vec![self.certificate.clone()],
                PrivateKeyDer::Pkcs8(self.key.clone_key()),
            )
            .map_err(|error| io::Error::other(format!("the TLS certificate and key don't match: {error}")))
    }

    /// What accepts TLS with this identity.
    pub fn acceptor(&self) -> io::Result<Acceptor> {
        Ok(Acceptor {
            inner: tokio_rustls::TlsAcceptor::from(Arc::new(self.server_config()?)),
        })
    }
}

/// Writes `bytes` to `path` through a temporary file, readable and writable only by this user.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let temporary = path.with_extension("tmp");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// The accepting end of TLS links.
#[derive(Clone)]
pub struct Acceptor {
    inner: tokio_rustls::TlsAcceptor,
}

impl Acceptor {
    /// Runs the server's TLS handshake on `stream`. The result carries the link's frames
    /// encrypted; its peer is still the address.
    pub async fn accept(&self, stream: Stream) -> io::Result<Stream> {
        let crate::transport::Parts {
            reader,
            writer,
            peer,
            keep,
            ..
        } = stream.into_parts();
        let tls = self.inner.accept(Joined { reader, writer }).await?;
        let (reader, writer) = tokio::io::split(tls);
        let stream = Stream::new(reader, writer, peer);
        Ok(match keep {
            Some(keep) => stream.keep_alive(keep),
            None => stream,
        })
    }
}

/// How a dialer checks the commander's certificate.
#[derive(Debug, Clone)]
pub enum Pin {
    /// Only this fingerprint, from a pairing link or an earlier pairing.
    Exact(Fingerprint),
    /// Any certificate, recording its fingerprint; then only that one. For a device asking to be
    /// approved, which has no link: a person compares the phrase derived from what it learned.
    Learn(Arc<Mutex<Option<Fingerprint>>>),
}

impl Pin {
    pub fn learn() -> Self {
        Pin::Learn(Arc::new(Mutex::new(None)))
    }

    /// The fingerprint this pin holds or has learned.
    pub fn fingerprint(&self) -> Option<Fingerprint> {
        match self {
            Pin::Exact(fingerprint) => Some(*fingerprint),
            Pin::Learn(slot) => *slot.lock().expect("pin lock"),
        }
    }
}

/// The dialer's certificate check: the pin, then the handshake signature with the pinned key.
#[derive(Debug)]
struct PinVerifier {
    pin: Pin,
    /// The fingerprint the commander presented, for an error a person can act on.
    seen: Mutex<Option<Fingerprint>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let presented = Fingerprint::of(end_entity);
        *self.seen.lock().expect("pin lock") = Some(presented);
        let expected = match &self.pin {
            Pin::Exact(expected) => *expected,
            Pin::Learn(slot) => *slot.lock().expect("pin lock").get_or_insert(presented),
        };
        if presented == expected {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        // The config allows TLS 1.3 only, so this is never reached.
        Err(rustls::Error::PeerIncompatible(
            rustls::PeerIncompatible::Tls13RequiredForQuic,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Dials through `inner` and runs TLS on the result, checking the commander's certificate
/// against `pin`. The reconnect loop dials again through it, so a learned pin stays pinned.
#[derive(Debug, Clone)]
pub struct TlsDialer<D> {
    pub inner: D,
    pub pin: Pin,
}

impl<D> TlsDialer<D> {
    pub fn new(inner: D, pin: Pin) -> Self {
        Self { inner, pin }
    }
}

/// A commander at one `host:port`, over TCP and TLS pinned to its certificate: how a device
/// that paired over TLS dials it. Other paths to the commander are iroh's (T1): one QUIC
/// connection keeps direct, LAN and relayed paths and moves between them on its own.
#[derive(Debug, Clone)]
pub struct Pinned {
    address: String,
    pin: Fingerprint,
}

impl Pinned {
    pub fn new(address: String, pin: Fingerprint) -> Self {
        Self { address, pin }
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.pin
    }
}

impl Dialer for Pinned {
    async fn dial(&self) -> io::Result<Stream> {
        TlsDialer::new(
            crate::transport::tcp::TcpDialer::new(self.address.clone()),
            Pin::Exact(self.pin),
        )
        .dial()
        .await
    }

    fn describe(&self) -> String {
        format!("{} (TLS)", self.address)
    }
}

/// Why a TLS dial failed when the commander presented the wrong certificate.
pub fn mismatch(peer: &str, presented: Fingerprint, expected: Fingerprint) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "the construct at {peer} presented certificate fingerprint {presented}, but this \
             device expects {expected}. The link is for another construct, the construct's \
             identity was reset, or something is in between; ask for a new pairing link"
        ),
    )
}

impl<D: Dialer> Dialer for TlsDialer<D> {
    async fn dial(&self) -> io::Result<Stream> {
        let stream = self.inner.dial().await?;
        let provider = provider();
        let verifier = Arc::new(PinVerifier {
            pin: self.pin.clone(),
            seen: Mutex::new(None),
            provider: provider.clone(),
        });
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth();
        let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
        let name = ServerName::try_from(SERVER_NAME).map_err(io::Error::other)?;
        let crate::transport::Parts {
            reader,
            writer,
            peer,
            keep,
            ..
        } = stream.into_parts();
        let tls = match connector.connect(name, Joined { reader, writer }).await {
            Ok(tls) => tls,
            Err(error) => {
                let seen = *verifier.seen.lock().expect("pin lock");
                return Err(match (seen, self.pin.fingerprint()) {
                    (Some(presented), Some(expected)) if presented != expected => {
                        mismatch(&peer, presented, expected)
                    }
                    _ => io::Error::new(error.kind(), format!("TLS with {peer} failed: {error}")),
                });
            }
        };
        let (reader, writer) = tokio::io::split(tls);
        let stream = Stream::new(reader, writer, peer);
        Ok(match keep {
            Some(keep) => stream.keep_alive(keep),
            None => stream,
        })
    }

    fn describe(&self) -> String {
        format!("{} (TLS)", self.inner.describe())
    }
}

/// Dials `inner` in plaintext, or with TLS pinned to a fingerprint: one dialer type for a
/// reconnect loop that may take either.
#[derive(Debug, Clone)]
pub enum MaybeTls<D> {
    Plain(D),
    Tls(TlsDialer<D>),
}

impl<D: Dialer> Dialer for MaybeTls<D> {
    async fn dial(&self) -> io::Result<Stream> {
        match self {
            MaybeTls::Plain(dialer) => dialer.dial().await,
            MaybeTls::Tls(dialer) => dialer.dial().await,
        }
    }

    fn describe(&self) -> String {
        match self {
            MaybeTls::Plain(dialer) => dialer.describe(),
            MaybeTls::Tls(dialer) => dialer.describe(),
        }
    }
}

/// What a connection on a shared port speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sniffed {
    Tls,
    Plain,
}

/// Reads the first byte of `stream` to tell TLS from a plaintext link, and hands back the stream
/// with that byte still to be read. Fails if nothing arrives within `timeout`.
pub async fn sniff(stream: Stream, timeout: Duration) -> io::Result<(Sniffed, Stream)> {
    let crate::transport::Parts {
        mut reader,
        writer,
        peer,
        keep,
        ..
    } = stream.into_parts();
    let mut first = [0u8; 1];
    let read = tokio::time::timeout(timeout, reader.read(&mut first))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the dialer sent nothing"))??;
    if read == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let kind = if first[0] == TLS_HANDSHAKE_RECORD {
        Sniffed::Tls
    } else {
        Sniffed::Plain
    };
    let reader = std::io::Cursor::new(first.to_vec()).chain(reader);
    let stream = Stream::new(reader, writer, peer);
    Ok((
        kind,
        match keep {
            Some(keep) => stream.keep_alive(keep),
            None => stream,
        },
    ))
}

/// A stream's two halves as one, for rustls, which needs both.
struct Joined {
    reader: BoxRead,
    writer: BoxWrite,
}

impl AsyncRead for Joined {
    fn poll_read(
        mut self: StdPin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        StdPin::new(&mut self.reader).poll_read(cx, buf)
    }
}

impl AsyncWrite for Joined {
    fn poll_write(mut self: StdPin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        StdPin::new(&mut self.writer).poll_write(cx, buf)
    }

    fn poll_flush(mut self: StdPin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        StdPin::new(&mut self.writer).poll_flush(cx)
    }

    fn poll_shutdown(mut self: StdPin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        StdPin::new(&mut self.writer).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::transport::memory;

    /// A dialer that hands out one end of an in-memory pair per dial, the other end to `accept`.
    struct Pipe(tokio::sync::mpsc::UnboundedSender<Stream>);

    impl Dialer for Pipe {
        async fn dial(&self) -> io::Result<Stream> {
            let (ours, theirs) = memory::pair();
            self.0.send(theirs).map_err(|_| io::Error::other("closed"))?;
            Ok(ours)
        }

        fn describe(&self) -> String {
            "pipe".into()
        }
    }

    async fn round_trip(pin: Pin, identity: &ServerIdentity) -> io::Result<()> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let acceptor = identity.acceptor().unwrap();
        let server = tokio::spawn(async move {
            let stream = rx.recv().await.unwrap();
            let (kind, stream) = sniff(stream, Duration::from_secs(5)).await?;
            assert_eq!(kind, Sniffed::Tls);
            let mut stream = acceptor.accept(stream).await?;
            let mut buf = [0u8; 5];
            stream.reader.read_exact(&mut buf).await?;
            stream.writer.write_all(&buf).await?;
            stream.writer.flush().await?;
            Ok::<_, io::Error>(())
        });
        let dialed = TlsDialer::new(Pipe(tx), pin).dial().await;
        let mut stream = match dialed {
            Ok(stream) => stream,
            Err(error) => {
                server.abort();
                return Err(error);
            }
        };
        stream.writer.write_all(b"hello").await?;
        stream.writer.flush().await?;
        let mut echo = [0u8; 5];
        stream.reader.read_exact(&mut echo).await?;
        assert_eq!(&echo, b"hello");
        server.await.unwrap()
    }

    #[tokio::test]
    async fn a_pinned_dialer_talks_only_to_its_commander() {
        let identity = ServerIdentity::generate().unwrap();
        round_trip(Pin::Exact(identity.fingerprint()), &identity)
            .await
            .unwrap();

        let other = ServerIdentity::generate().unwrap();
        let error = round_trip(Pin::Exact(other.fingerprint()), &identity)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let message = error.to_string();
        assert!(message.contains(&identity.fingerprint().to_string()), "{message}");
        assert!(message.contains(&other.fingerprint().to_string()), "{message}");
    }

    #[tokio::test]
    async fn a_learning_pin_keeps_the_first_certificate_it_sees() {
        let identity = ServerIdentity::generate().unwrap();
        let pin = Pin::learn();
        round_trip(pin.clone(), &identity).await.unwrap();
        assert_eq!(pin.fingerprint(), Some(identity.fingerprint()));
        round_trip(pin.clone(), &identity).await.unwrap();
        let impostor = ServerIdentity::generate().unwrap();
        assert!(round_trip(pin, &impostor).await.is_err());
    }

    #[tokio::test]
    async fn sniffing_keeps_the_first_byte_of_a_plaintext_link() {
        let (mut ours, theirs) = memory::pair();
        ours.writer.write_all(b"FTLL").await.unwrap();
        let (kind, mut stream) = sniff(theirs, Duration::from_secs(1)).await.unwrap();
        assert_eq!(kind, Sniffed::Plain);
        let mut got = [0u8; 4];
        stream.reader.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"FTLL");

        let (_quiet, theirs) = memory::pair();
        let error = sniff(theirs, Duration::from_millis(20)).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn identities_persist_with_a_private_key() {
        let dir = std::env::temp_dir().join(format!("ftll-tls-{}", crate::pairing::new_code()));
        let first = ServerIdentity::load_or_create(&dir).unwrap();
        let again = ServerIdentity::load_or_create(&dir).unwrap();
        assert_eq!(first.fingerprint(), again.fingerprint());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(KEY)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A key that doesn't belong to the certificate is reported, not served.
        let other = ServerIdentity::generate().unwrap();
        write_private(&dir.join(KEY), other.key.secret_pkcs8_der()).unwrap();
        assert!(ServerIdentity::load_or_create(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
