//! Property test of link framing over every transport: random message sizes, requests in both
//! directions at once, notifications and lanes interleaved, through random partial reads and
//! writes on both ends.

use std::collections::HashMap;
use std::time::Duration;

use crate::support::echo::{Answer, Ask, Checksum, Note, note, text};
use crate::support::{Transport, echo_link};
use ftll_link::testing::Rng;
use ftll_link::{Link, LinkError};
use ftll_protocol::lane::LaneKind;
use tokio::task::JoinSet;

/// Mostly chat-sized, sometimes a large tool output, rarely a few megabytes.
fn size(rng: &mut Rng) -> usize {
    match rng.below(100) {
        0..70 => rng.below(256) as usize,
        70..90 => rng.below(64 * 1024) as usize,
        90..99 => rng.below(512 * 1024) as usize,
        _ => rng.below(3 * 1024 * 1024) as usize,
    }
}

enum Op {
    Echo(usize),
    CallBack(Vec<usize>),
    Notes { stream: u64, count: u64 },
    Feed { stream: u64, count: u64 },
    Lane(usize),
}

fn plan(rng: &mut Rng) -> Vec<Op> {
    let ops = 5 + rng.below(30);
    let mut stream = 0;
    (0..ops)
        .map(|_| match rng.below(10) {
            0..4 => Op::Echo(size(rng)),
            4..6 => Op::CallBack((0..1 + rng.below(6)).map(|_| size(rng)).collect()),
            6 => {
                stream += 1;
                Op::Notes {
                    stream,
                    count: 1 + rng.below(40),
                }
            }
            7..9 => {
                stream += 1;
                Op::Feed {
                    stream: 1000 + stream,
                    count: 1 + rng.below(40),
                }
            }
            _ => Op::Lane(rng.below(2 * 1024 * 1024) as usize),
        })
        .collect()
}

async fn run(link: Link, op: Op, seed: u64) -> Result<(), LinkError> {
    match op {
        Op::Echo(len) => {
            let data = text(seed, len);
            let answer: Answer = link.request(&Ask::Echo { data: data.clone() }).await?;
            assert_eq!(answer, Answer::Echo { data });
        }
        Op::CallBack(sizes) => {
            let n = sizes.len() as u64;
            let answer: Answer = link.request(&Ask::CallBack { sizes, seed }).await?;
            assert_eq!(answer, Answer::Done { n });
        }
        Op::Notes { stream, count } => {
            for seq in 1..=count {
                link.notify(&note(stream, seq))?;
            }
        }
        Op::Feed { stream, count } => {
            let answer: Answer = link
                .request(&Ask::Feed {
                    stream,
                    after: 0,
                    upto: count,
                })
                .await?;
            assert_eq!(answer, Answer::Done { n: count });
        }
        Op::Lane(len) => {
            let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(len as u64))?;
            let ask = {
                let link = link.clone();
                tokio::spawn(async move { link.request::<_, Answer>(&Ask::LaneEcho { ticket }).await })
            };
            let (mut tx, mut rx) = pending.accepted().await?.split();
            let mut rng = Rng::new(seed);
            let data: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
            let mut expected = Checksum::default();
            expected.add(&data);
            let writer = tokio::spawn(async move {
                let mut rng = Rng::new(seed ^ 1);
                let mut rest = &data[..];
                while !rest.is_empty() {
                    let n = rest.len().min(1 + rng.below(200_000) as usize);
                    tx.send(&rest[..n]).await?;
                    rest = &rest[n..];
                }
                tx.finish()?;
                Ok::<_, LinkError>(tx)
            });
            let mut got = Checksum::default();
            while let Some(chunk) = rx.recv().await? {
                got.add(&chunk);
            }
            let _tx = writer.await.expect("lane writer")?;
            assert_eq!(got, expected, "lane bytes came back changed");
            let answer = ask.await.expect("lane ask")?;
            assert_eq!(answer, Answer::Done { n: len as u64 });
        }
    }
    Ok(())
}

async fn one_seed(transport: Transport, seed: u64) {
    let (link, mut notes) = echo_link(transport, Some(seed)).await;
    let mut rng = Rng::new(seed);
    let ops = plan(&mut rng);
    let mut expected: HashMap<u64, u64> = HashMap::new();
    for op in &ops {
        match op {
            Op::Notes { stream, count } | Op::Feed { stream, count } => {
                expected.insert(*stream, *count);
            }
            _ => {}
        }
    }
    let mut tasks = JoinSet::new();
    for (i, op) in ops.into_iter().enumerate() {
        tasks.spawn(run(
            link.clone(),
            op,
            seed.wrapping_mul(1000).wrapping_add(i as u64),
        ));
    }
    while let Some(done) = tasks.join_next().await {
        if let Err(error) = done.expect("op task") {
            panic!("{transport:?} seed {seed}: {error}");
        }
    }
    // Notes arrive once each, in order per stream, unchanged.
    let mut seen: HashMap<u64, u64> = HashMap::new();
    let total: u64 = expected.values().sum();
    for _ in 0..total {
        let got: Note = tokio::time::timeout(Duration::from_secs(10), notes.recv())
            .await
            .unwrap_or_else(|_| panic!("{transport:?} seed {seed}: notes stopped"))
            .expect("notes channel");
        let last = seen.entry(got.stream).or_default();
        *last += 1;
        assert_eq!(got, note(got.stream, *last), "{transport:?} seed {seed}");
    }
    assert_eq!(seen, expected, "{transport:?} seed {seed}");
    assert!(!link.is_closed(), "{transport:?} seed {seed}: {:?}", link.error());
    link.close("done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_holds_over_memory() {
    for seed in 0..48 {
        one_seed(Transport::Memory, seed).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_holds_over_tcp() {
    for seed in 100..124 {
        one_seed(Transport::Tcp, seed).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_holds_over_stdio() {
    for seed in 200..208 {
        one_seed(Transport::Stdio, seed).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_holds_over_iroh() {
    for seed in 400..448 {
        one_seed(Transport::Iroh, seed).await;
    }
}

/// Without the random chopping, the same plans also hold at full speed on every transport.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn framing_holds_unshaped() {
    for transport in crate::support::ALL {
        for seed in 300..306 {
            let (link, _notes) = echo_link(transport, None).await;
            let mut rng = Rng::new(seed);
            let mut tasks = JoinSet::new();
            for (i, op) in plan(&mut rng).into_iter().enumerate() {
                tasks.spawn(run(link.clone(), op, seed * 1000 + i as u64));
            }
            while let Some(done) = tasks.join_next().await {
                done.expect("op task")
                    .unwrap_or_else(|error| panic!("{transport:?} seed {seed}: {error}"));
            }
        }
    }
}
