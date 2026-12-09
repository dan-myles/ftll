#![allow(dead_code)]

pub mod echo;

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
}

pub const ALL: [Transport; 3] = [Transport::Memory, Transport::Tcp, Transport::Stdio];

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
