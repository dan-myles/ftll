use crate::support::commander;
use ftll_link::frame::{Frame, read_frame};
use ftll_link::transport::{BoxRead, BoxWrite, memory};
use ftll_link::{Incoming, Link, LinkConfig, LinkError, MIN_FRAME, Trusted};
use ftll_protocol::PROTOCOL_VERSION;
use ftll_protocol::link::{Handshake, Hello, PREAMBLE, RefusalCode, Role, Welcome};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One end of a link driven frame by frame, to play a peer that breaks the rules.
struct Raw {
    reader: BoxRead,
    writer: BoxWrite,
}

impl Raw {
    async fn send(&mut self, frame: &Frame) {
        self.send_bytes(&frame.to_bytes()).await;
    }

    async fn send_bytes(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).await.expect("raw write");
        self.writer.flush().await.expect("raw flush");
    }

    /// The next frame that isn't a keepalive ping.
    async fn recv(&mut self) -> Option<Frame> {
        loop {
            match read_frame(&mut self.reader, 1 << 26).await {
                Ok(Some(Frame::Ping(_))) => continue,
                Ok(frame) => return frame,
                Err(_) => return None,
            }
        }
    }

    async fn handshake(&mut self) -> Handshake {
        let mut preamble = [0u8; PREAMBLE.len()];
        self.reader.read_exact(&mut preamble).await.expect("preamble");
        assert_eq!(&preamble, PREAMBLE);
        match self.recv().await {
            Some(Frame::Handshake(body)) => serde_json::from_slice(&body).expect("handshake json"),
            other => panic!("expected a handshake, got {other:?}"),
        }
    }

    async fn send_handshake(&mut self, message: &Handshake) {
        let mut bytes = PREAMBLE.to_vec();
        Frame::Handshake(serde_json::to_vec(message).unwrap()).encode(&mut bytes);
        self.send_bytes(&bytes).await;
    }
}

/// A real link dialed with `config` to a raw acceptor that has already welcomed it.
async fn raw_acceptor(config: LinkConfig) -> (Link, Incoming, Raw) {
    let (ours, mut raw) = raw_pair();
    let dial = tokio::spawn(Link::dial(ours, config));
    assert!(matches!(raw.handshake().await, Handshake::Hello(_)));
    raw.send_handshake(&Handshake::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        role: Role::Satellite,
        name: "raw".into(),
        max_frame: MIN_FRAME,
        software: None,
        machine: None,
        log: None,
    }))
    .await;
    let (link, incoming, _) = dial.await.unwrap().expect("dial");
    (link, incoming, raw)
}

/// A link stream for the real side and the raw halves of the other end.
fn raw_pair() -> (ftll_link::Stream, Raw) {
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    let (reader, writer) = tokio::io::split(theirs);
    let raw = Raw {
        reader: Box::new(reader),
        writer: Box::new(writer),
    };
    (ftll_link::Stream::from_duplex(ours, "memory"), raw)
}

#[tokio::test]
async fn a_role_the_acceptor_does_not_take_is_refused() {
    let (a, b) = memory::pair();
    let accept =
        tokio::spawn(async move { Link::accept(b, commander(), &Trusted::roles([Role::Satellite])).await });
    let dialed = Link::dial(a, LinkConfig::new(Role::Client, "phone")).await;
    match dialed {
        Err(LinkError::Refused(refusal)) => assert_eq!(refusal.code, RefusalCode::Role),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(matches!(accept.await.unwrap(), Err(LinkError::Refused(_))));
}

#[tokio::test]
async fn another_protocol_version_is_refused() {
    let (b, mut raw) = raw_pair();
    let accept =
        tokio::spawn(async move { Link::accept(b, commander(), &Trusted::roles([Role::Satellite])).await });
    raw.send_handshake(&Handshake::Hello(Hello {
        protocol: 999,
        role: Role::Satellite,
        name: "future".into(),
        auth: None,
        max_frame: MIN_FRAME,
        software: None,
        machine: None,
    }))
    .await;
    match raw.handshake().await {
        Handshake::Refused(refusal) => {
            assert_eq!(refusal.code, RefusalCode::Version);
            let mismatch = refusal.mismatch.unwrap();
            assert_eq!((mismatch.dialer, mismatch.acceptor), (999, PROTOCOL_VERSION));
            assert_eq!(mismatch.release, ftll_link::build::version());
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(matches!(accept.await.unwrap(), Err(LinkError::Refused(_))));
}

#[tokio::test]
async fn unknown_optional_frames_are_skipped_but_unknown_required_ones_end_the_link() {
    let (link, _incoming, mut raw) = raw_acceptor(commander()).await;
    raw.send_bytes(&[0, 0, 0, 4, 0x9a, 1, 2, 3]).await;
    raw.send(&Frame::Ping(77)).await;
    assert_eq!(raw.recv().await, Some(Frame::Pong(77)));
    assert!(!link.is_closed());
    raw.send_bytes(&[0, 0, 0, 1, 0x3c]).await;
    let error = link.closed().await;
    assert!(error.to_string().contains("unknown frame kind"), "{error}");
}
