//! A bulk lane must never starve the control link. One TCP loopback link carries a large blob on
//! a lane while a chat-like stream of small notifications (one per millisecond, the rate of
//! streamed text deltas) and periodic requests run on the same link, in the same direction as
//! the blob. We measure each notification's one-way latency and each request's round trip.
//!
//! The 500 MB run is the evidence and runs in release:
//!
//! ```sh
//! cargo test --release -p ftll-link --test it lane_load:: -- --ignored --nocapture
//! ```
//!
//! Over iroh each lane is a QUIC stream of its own, so the same measurement runs there too:
//! direct on loopback (100 MB, chat p99 under 5 ms, release), and forced through a relay on
//! loopback, which reports the relayed throughput.

use std::sync::OnceLock;
use std::time::Duration;

use crate::support::echo::{self, Answer, Ask};
use crate::support::{commander, satellite};
use ftll_link::iroh;
use ftll_link::transport::tcp;
use ftll_link::{Dialer, Inbound, Link, Stream, Trusted};
use ftll_protocol::lane::LaneKind;
use ftll_protocol::link::Role;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

static BASE: OnceLock<std::time::Instant> = OnceLock::new();

fn now_ns() -> u64 {
    BASE.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

#[derive(Serialize, Deserialize)]
struct Chat {
    seq: u64,
    sent_ns: u64,
    text: String,
}

struct Report {
    bytes: u64,
    seconds: f64,
    chat: Vec<Duration>,
    rtt: Vec<Duration>,
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[index]
}

impl Report {
    fn print(&mut self, label: &str) {
        self.chat.sort();
        self.rtt.sort();
        println!(
            "{label}: {} MB in {:.2} s ({:.0} MB/s)",
            self.bytes >> 20,
            self.seconds,
            self.bytes as f64 / (1 << 20) as f64 / self.seconds
        );
        println!(
            "  chat one-way, {} messages: p50 {:?}, p99 {:?}, max {:?}",
            self.chat.len(),
            percentile(&self.chat, 0.5),
            percentile(&self.chat, 0.99),
            self.chat.last().copied().unwrap_or_default()
        );
        println!(
            "  request round trip, {} requests: p50 {:?}, p99 {:?}, max {:?}",
            self.rtt.len(),
            percentile(&self.rtt, 0.5),
            percentile(&self.rtt, 0.99),
            self.rtt.last().copied().unwrap_or_default()
        );
    }

    fn chat_p99(&self) -> Duration {
        let mut sorted = self.chat.clone();
        sorted.sort();
        percentile(&sorted, 0.99)
    }
}

/// The checksum of `blocks` copies of `block` sent back to back, without reading them all.
fn expected_checksum(block: &[u8], blocks: u64) -> u64 {
    let len = block.len() as u64;
    let (mut weighted, mut plain) = (0u64, 0u64);
    for (i, &b) in block.iter().enumerate() {
        weighted = weighted.wrapping_add(u64::from(b).wrapping_mul(i as u64 + 1));
        plain = plain.wrapping_add(u64::from(b));
    }
    (0..blocks).fold(0u64, |sum, k| {
        sum.wrapping_add(weighted)
            .wrapping_add(plain.wrapping_mul(k.wrapping_mul(len)))
    })
}

async fn transfer(total: u64) -> Report {
    let listener = tcp::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let theirs = tokio::spawn(async move { listener.accept().await.unwrap() });
    let ours = tcp::TcpDialer::new(addr.to_string()).dial().await.unwrap();
    transfer_over(ours, theirs, total).await
}

/// Two iroh endpoints on loopback; with `relay`, neither has UDP paths of its own, so every byte
/// goes through the relay.
async fn iroh_streams(
    relay: Option<iroh::RelayUrl>,
) -> (Stream, tokio::task::JoinHandle<Stream>, Vec<iroh::Endpoint>) {
    let endpoint = |accept: bool| {
        let relay = relay.clone();
        async move {
            let mode = match relay {
                Some(url) => iroh::Relay::Url(url),
                None => iroh::Relay::Off,
            };
            let mut options = iroh::Options::new(iroh::SecretKey::generate(), mode);
            options.mdns = false;
            options.accept = accept;
            if options.relay == iroh::Relay::Off {
                options.bind = Some("127.0.0.1:0".parse().unwrap());
            } else {
                options.direct = false;
            }
            iroh::bind(options).await.unwrap()
        }
    };
    let acceptor = endpoint(true).await;
    let dialer = endpoint(false).await;
    let addr = iroh::endpoint_addr(acceptor.id(), relay.clone(), &acceptor.bound_sockets());
    let accepting = acceptor.clone();
    let theirs = tokio::spawn(async move {
        let incoming = accepting.accept().await.unwrap();
        iroh::accept(incoming).await.unwrap().0
    });
    let ours = iroh::IrohDialer::new(dialer.clone(), addr).dial().await.unwrap();
    (ours, theirs, vec![acceptor, dialer])
}

/// A relay on loopback, plain HTTP: what the commander's relay does, without its TLS.
async fn loopback_relay() -> (iroh_relay::server::Server, iroh::RelayUrl) {
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new(std::net::SocketAddr::from(
        ([127, 0, 0, 1], 0),
    )));
    let server = iroh_relay::server::Server::spawn(config).await.unwrap();
    let url = format!("http://{}", server.http_addr().unwrap()).parse().unwrap();
    (server, url)
}

/// The accepting side arrives as a task: over QUIC it has a stream only once the dialer writes.
async fn transfer_over(ours: Stream, theirs: tokio::task::JoinHandle<Stream>, total: u64) -> Report {
    now_ns();
    let (latency_tx, mut latency_rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let stream = theirs.await.unwrap();
        let (_link, mut incoming, _) = Link::accept(stream, satellite(), &Trusted::roles([Role::Commander]))
            .await
            .unwrap();
        let link = incoming.link().clone();
        while let Some(inbound) = incoming.next().await {
            match inbound {
                Inbound::Notify(payload) => {
                    let chat: Chat = payload.decode().unwrap();
                    let _ = latency_tx.send((chat.seq, Duration::from_nanos(now_ns() - chat.sent_ns)));
                }
                Inbound::Request(request) => {
                    let link = link.clone();
                    tokio::spawn(async move {
                        let ask: Ask = request.decode().unwrap();
                        let answer = echo::handle(&link, ask).await.unwrap();
                        request.reply(&answer).unwrap();
                    });
                }
            }
        }
    });
    let (link, _incoming, _) = Link::dial(ours, commander()).await.unwrap();

    let (done_tx, done) = tokio::sync::watch::channel(false);
    // Chat: one small notification per millisecond for as long as the blob is moving.
    let chat = tokio::spawn({
        let link = link.clone();
        let mut done = done.clone();
        async move {
            let mut tick = tokio::time::interval(Duration::from_millis(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut seq = 0;
            let text = "streamed text delta ".repeat(10);
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = done.wait_for(|d| *d) => return seq,
                }
                seq += 1;
                link.notify(&Chat {
                    seq,
                    sent_ns: now_ns(),
                    text: text.clone(),
                })
                .unwrap();
            }
        }
    });
    // Requests: a round trip every 10 ms.
    let rtt = tokio::spawn({
        let link = link.clone();
        let mut done = done.clone();
        async move {
            let mut rtt = Vec::new();
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = done.wait_for(|d| *d) => return rtt,
                }
                let started = std::time::Instant::now();
                let answer: Answer = link.request(&Ask::Echo { data: "ping".into() }).await.unwrap();
                assert_eq!(answer, Answer::Echo { data: "ping".into() });
                rtt.push(started.elapsed());
            }
        }
    });

    let block: Vec<u8> = {
        let mut rng = ftll_link::testing::Rng::new(5);
        (0..1 << 20).map(|_| rng.next_u64() as u8).collect()
    };
    let blocks = total / block.len() as u64;
    let (ticket, pending) = link
        .open_lane(LaneKind::Blob, Some(blocks * block.len() as u64))
        .unwrap();
    let sink = tokio::spawn({
        let link = link.clone();
        async move {
            link.request_within::<_, Answer>(&Ask::LaneSink { ticket }, Duration::from_secs(600))
                .await
        }
    });
    let mut lane = pending.accepted().await.unwrap();
    let started = std::time::Instant::now();
    for _ in 0..blocks {
        lane.send(&block).await.unwrap();
    }
    lane.finish().unwrap();
    let answer = sink.await.unwrap().unwrap();
    let seconds = started.elapsed().as_secs_f64();
    assert_eq!(
        answer,
        Answer::Sunk {
            bytes: blocks * block.len() as u64,
            checksum: expected_checksum(&block, blocks),
        },
        "the blob arrived intact"
    );
    assert_eq!(lane.recv().await.unwrap(), None);

    done_tx.send(true).unwrap();
    let sent = chat.await.unwrap();
    let rtt = rtt.await.unwrap();
    let mut chat = Vec::new();
    for expected in 1..=sent {
        let (seq, latency) = tokio::time::timeout(Duration::from_secs(5), latency_rx.recv())
            .await
            .expect("every chat message arrives")
            .unwrap();
        assert_eq!(seq, expected, "chat arrives in order");
        chat.push(latency);
    }
    assert!(!link.is_closed());
    Report {
        bytes: blocks * block.len() as u64,
        seconds,
        chat,
        rtt,
    }
}

/// The evidence: 500 MB while chat keeps p99 one-way latency under 5 ms. Release only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "load test; run in release: cargo test --release -p ftll-link --test it lane_load:: -- --ignored --nocapture"]
async fn a_500_mb_lane_keeps_control_p99_under_5_ms() {
    let mut report = transfer(500 << 20).await;
    report.print("500 MB lane");
    assert!(report.chat.len() > 50, "too few chat messages to measure");
    let p99 = report.chat_p99();
    assert!(
        p99 < Duration::from_millis(5),
        "chat p99 {p99:?} with a lane running"
    );
}

/// The same shape, small enough for every `cargo test`: the blob is intact and every chat
/// message arrives in order. Latency is printed, not asserted, since debug builds are slow.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lane_and_chat_share_a_link() {
    let mut report = transfer(24 << 20).await;
    report.print("24 MB lane (debug)");
}

/// Over iroh on loopback, direct: 100 MB on a lane, its own QUIC stream, while chat keeps p99
/// one-way latency under 5 ms. Release only; the debug build runs a smaller one below.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(debug_assertions, ignore = "a wall-clock budget; run in release")]
async fn a_100_mb_lane_over_iroh_keeps_chat_p99_under_5_ms() {
    let (ours, theirs, _endpoints) = iroh_streams(None).await;
    let mut report = transfer_over(ours, theirs, 100 << 20).await;
    report.print("100 MB lane over iroh, direct");
    assert!(report.chat.len() > 50, "too few chat messages to measure");
    let p99 = report.chat_p99();
    assert!(
        p99 < Duration::from_millis(5),
        "chat p99 {p99:?} with a lane running"
    );
}

/// Forced through a relay (neither endpoint has a UDP path): the blob arrives intact, chat in
/// order, and the throughput is reported. 100 MB in release, 8 MB in debug.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lane_forced_through_a_relay_arrives_intact() {
    let (_relay, url) = loopback_relay().await;
    let (ours, theirs, _endpoints) = iroh_streams(Some(url)).await;
    let total = if cfg!(debug_assertions) {
        8 << 20
    } else {
        100 << 20
    };
    let mut report = transfer_over(ours, theirs, total).await;
    report.print("lane over iroh, relayed");
}
