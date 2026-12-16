#![allow(
    dead_code,
    reason = "shared by the test binary and the echo binary, which each use part of it"
)]

pub mod echo;

use ftll_link::iroh::{self as quic, Relay, SecretKey};
use ftll_link::testing::Chunky;
use ftll_link::transport::{BoxRead, BoxWrite, memory, stdio, tcp};
use ftll_link::{Dialer, Incoming, Link, LinkConfig, Stream, Trusted};
use ftll_protocol::link::Role;
use tokio::sync::mpsc;

pub const ECHO_BIN: &str = env!("CARGO_BIN_EXE_ftll-link-echo");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Memory,
    Tcp,
    Stdio,
    /// QUIC on loopback, no relay: lanes get streams of their own.
    Iroh,
}

pub const ALL: [Transport; 4] = [
    Transport::Memory,
    Transport::Tcp,
    Transport::Stdio,
    Transport::Iroh,
];

/// Two iroh endpoints on loopback with no relay and no mDNS: one that takes `ftll/1` links, and
/// one to dial it from, with the address to dial.
pub async fn iroh_pair() -> (quic::Endpoint, quic::Endpoint, quic::EndpointAddr) {
    let endpoint = |accept: bool| async move {
        let mut options = quic::Options::new(SecretKey::generate(), Relay::Off);
        options.bind = Some("127.0.0.1:0".parse().unwrap());
        options.mdns = false;
        options.accept = accept;
        quic::bind(options).await.expect("bind iroh")
    };
    let acceptor = endpoint(true).await;
    let dialer = endpoint(false).await;
    let addr = quic::endpoint_addr(acceptor.id(), None, &acceptor.bound_sockets());
    (dialer, acceptor, addr)
}

pub fn commander() -> LinkConfig {
    LinkConfig::new(Role::Commander, "commander")
}

pub fn satellite() -> LinkConfig {
    LinkConfig::new(Role::Satellite, "satellite")
}

/// Splits every read and write into random pieces.
pub fn chunky(stream: Stream, seed: u64) -> Stream {
    stream.map(
        |r| Box::new(Chunky::new(r, seed)) as BoxRead,
        |w| Box::new(Chunky::new(w, seed ^ 0xABCD)) as BoxWrite,
    )
}

/// A dialed link to an echo peer over `transport`, both sides' reads and writes chopped up when
/// `seed` is given. The dialer's own incoming side runs the echo peer too, forwarding notes to
/// the returned receiver.
pub async fn echo_link(
    transport: Transport,
    seed: Option<u64>,
) -> (Link, mpsc::UnboundedReceiver<echo::Note>) {
    let shape = move |stream: Stream, salt: u64| match seed {
        Some(seed) => chunky(stream, seed.wrapping_mul(31).wrapping_add(salt)),
        None => stream,
    };
    let ours = match transport {
        Transport::Memory => {
            let (ours, theirs) = memory::pair();
            let theirs = shape(theirs, 1);
            tokio::spawn(async move {
                let (_link, incoming, _) =
                    Link::accept(theirs, satellite(), &Trusted::roles([Role::Commander]))
                        .await
                        .expect("accept");
                echo::serve(incoming, None).await;
            });
            ours
        }
        Transport::Tcp => {
            let listener = tcp::TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                let theirs = shape(listener.accept().await.expect("accept tcp"), 1);
                let (_link, incoming, _) =
                    Link::accept(theirs, satellite(), &Trusted::roles([Role::Commander]))
                        .await
                        .expect("accept");
                echo::serve(incoming, None).await;
            });
            tcp::TcpDialer::new(addr.to_string())
                .dial()
                .await
                .expect("dial tcp")
        }
        Transport::Stdio => stdio::CommandDialer::new(ECHO_BIN, Vec::<String>::new())
            .dial()
            .await
            .expect("spawn echo"),
        Transport::Iroh => {
            let (dialer, acceptor, addr) = iroh_pair().await;
            tokio::spawn(async move {
                let incoming = acceptor.accept().await.expect("incoming");
                let (theirs, _) = quic::accept(incoming).await.expect("accept iroh");
                let theirs = shape(theirs, 1);
                let (_link, incoming, _) =
                    Link::accept(theirs, satellite(), &Trusted::roles([Role::Commander]))
                        .await
                        .expect("accept");
                echo::serve(incoming, None).await;
                drop(acceptor);
            });
            quic::IrohDialer::new(dialer, addr)
                .dial()
                .await
                .expect("dial iroh")
        }
    };
    let ours = shape(ours, 2);
    let (link, incoming, welcome) = Link::dial(ours, commander()).await.expect("dial");
    assert_eq!(welcome.role, Role::Satellite);
    let (notes_tx, notes) = mpsc::unbounded_channel();
    tokio::spawn(echo::serve(incoming, Some(notes_tx)));
    (link, notes)
}

/// Both ends of an in-memory link, without echo peers.
pub async fn memory_pair(dialer: LinkConfig, acceptor: LinkConfig) -> ((Link, Incoming), (Link, Incoming)) {
    let (a, b) = memory::pair();
    let accept = tokio::spawn(async move {
        let (link, incoming, _) = Link::accept(
            b,
            acceptor,
            &Trusted::roles([Role::Commander, Role::Satellite, Role::Client]),
        )
        .await
        .expect("accept");
        (link, incoming)
    });
    let (link, incoming, _) = Link::dial(a, dialer).await.expect("dial");
    ((link, incoming), accept.await.expect("accept task"))
}

/// Both ends of a link over iroh on loopback, without echo peers.
pub async fn iroh_link_pair(
    dialer: LinkConfig,
    acceptor: LinkConfig,
) -> ((Link, Incoming), (Link, Incoming)) {
    let (ours, theirs, addr) = iroh_pair().await;
    let accept = tokio::spawn(async move {
        let incoming = theirs.accept().await.expect("incoming");
        let (stream, _) = quic::accept(incoming).await.expect("accept iroh");
        let (link, incoming, _) = Link::accept(
            stream,
            acceptor,
            &Trusted::roles([Role::Commander, Role::Satellite, Role::Client]),
        )
        .await
        .expect("accept");
        // The accepting endpoint lives as long as its link.
        let keep = theirs;
        tokio::spawn({
            let link = link.clone();
            async move {
                link.closed().await;
                drop(keep);
            }
        });
        (link, incoming)
    });
    let stream = quic::IrohDialer::new(ours, addr).dial().await.expect("dial iroh");
    let (link, incoming, _) = Link::dial(stream, dialer).await.expect("dial");
    ((link, incoming), accept.await.expect("accept task"))
}
