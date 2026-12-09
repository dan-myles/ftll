//! A bulk lane must never starve the control link. One TCP loopback link carries a large blob on
//! a lane while a chat-like stream of small notifications (one per millisecond, the rate of
//! streamed text deltas) and periodic requests run on the same link, in the same direction as
//! the blob. We measure each notification's one-way latency and each request's round trip.
//!
//! The 500 MB run is the evidence and runs in release:
//!
//! ```sh
//! cargo test --release -p ftll-link --test lane_load -- --ignored --nocapture
//! ```

mod support;

use std::sync::OnceLock;
use std::time::Duration;

use ftll_link::transport::tcp;
use ftll_link::{Dialer, Inbound, Link, Trusted};
use ftll_protocol::lane::LaneKind;
use ftll_protocol::link::Role;
use serde::{Deserialize, Serialize};
use support::echo::{self, Answer, Ask};
use support::{commander, satellite};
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
    now_ns();
    let listener = tcp::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (latency_tx, mut latency_rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let stream = listener.accept().await.unwrap();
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
    let stream = tcp::TcpDialer::new(addr.to_string()).dial().await.unwrap();
    let (link, _incoming, _) = Link::dial(stream, commander()).await.unwrap();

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
#[ignore = "load test; run in release: cargo test --release -p ftll-link --test lane_load -- --ignored --nocapture"]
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
