//! iroh's own failover (T1): one QUIC connection keeps its direct and relayed paths and moves
//! between them, so a link survives its direct path dying without closing or resending.
//!
//! The direct path is made to fail on demand: the dialer binds IPv6 loopback only and the
//! acceptor IPv4 loopback only, so the one direct path between them is a UDP proxy this test
//! owns. Both also reach a relay on loopback (over TCP, which the split doesn't touch).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;

use crate::support::{commander, satellite};
use ftll_link::iroh::{self as quic, Relay, SecretKey};
use ftll_link::testing::UdpProxy;
use ftll_link::{Dialer, Inbound, Link, Route, Trusted};
use ftll_protocol::link::Role;
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(60);

async fn route_becomes(link: &Link, want: Route, when: &str) {
    tokio::time::timeout(WAIT, async {
        while link.route() != Some(want) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{when}: the link never went {want:?}; it is {:?}", link.route()));
    println!("{when}: {want:?}");
}

/// Sends `range` as requests, each answered with its own number.
async fn ask(link: &Link, range: std::ops::Range<u64>) {
    for n in range {
        let answer: u64 = link.request(&n).await.expect("answered");
        assert_eq!(answer, n);
    }
}

/// A link's direct path dies mid-stream: it carries on through the relay with no request lost,
/// repeated or failed and no reconnect, and a network change after doesn't break it either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_moves_to_the_relay_when_its_direct_path_dies_mid_stream() {
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new(SocketAddr::from((
        [127, 0, 0, 1],
        0,
    ))));
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let url: quic::RelayUrl = format!("http://{}", relay.http_addr().unwrap()).parse().unwrap();
    let endpoint = |bind: &str, accept: bool| {
        let mut options = quic::Options::new(SecretKey::generate(), Relay::Url(url.clone()));
        options.bind = Some(bind.parse().unwrap());
        options.mdns = false;
        options.accept = accept;
        quic::bind(options)
    };
    let acceptor = endpoint("127.0.0.1:0", true).await.unwrap();
    let dialer = endpoint("[::1]:0", false).await.unwrap();
    let proxy = UdpProxy::start(acceptor.bound_sockets()[0]).await.unwrap();

    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let accepting = acceptor.clone();
    tokio::spawn(async move {
        let incoming = accepting.accept().await.unwrap();
        let (stream, _) = quic::accept(incoming).await.unwrap();
        let (_link, mut inbound, _) = Link::accept(stream, commander(), &Trusted::roles([Role::Satellite]))
            .await
            .unwrap();
        while let Some(message) = inbound.next().await {
            if let Inbound::Request(request) = message {
                let n: u64 = request.decode().unwrap();
                let _ = seen_tx.send(n);
                request.reply(&n).unwrap();
            }
        }
    });
    let target = quic::endpoint_addr(acceptor.id(), Some(url.clone()), &[proxy.front]);
    let stream = quic::IrohDialer::new(dialer.clone(), target)
        .dial()
        .await
        .unwrap();
    let (link, _inbound, _) = Link::dial(stream, satellite()).await.unwrap();

    // Through the proxy: ::1 is this machine, so iroh calls it the LAN.
    route_becomes(&link, Route::Lan, "at first").await;
    ask(&link, 0..50).await;

    // The direct path dies while requests are in flight.
    let busy = tokio::spawn({
        let link = link.clone();
        async move { ask(&link, 50..400).await }
    });
    proxy.cut();
    route_becomes(&link, Route::Relayed, "cut").await;
    tokio::time::timeout(WAIT, busy).await.unwrap().unwrap();
    ask(&link, 400..450).await;

    // The network changes (a new Wi-Fi, a wake from sleep) while relayed: iroh probes again and
    // the connection carries on. Going direct again once a path returns is iroh's own, tested in
    // its patchbay suite (`link_outage_recovery`); here the proxy was the only direct address.
    dialer.network_change().await;
    ask(&link, 450..500).await;
    assert!(!link.is_closed(), "one connection throughout");

    let mut answered = HashSet::new();
    while let Ok(n) = seen.try_recv() {
        assert!(answered.insert(n), "request {n} reached the other side twice");
    }
    assert_eq!(answered.len(), 500, "every request once");
    drop(link);
    dialer.close().await;
    acceptor.close().await;
}
