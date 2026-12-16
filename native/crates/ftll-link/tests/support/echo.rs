//! An echo peer, shared by the tests and the `ftll-link-echo` binary (the far end of the stdio
//! transport). Both ends of a test link run it, so requests flow both ways.

#![allow(
    dead_code,
    reason = "shared by the test binary and the echo binary, which each use part of it"
)]

use ftll_link::testing::Rng;
use ftll_link::{Inbound, Incoming, Link, LinkError};
use ftll_protocol::lane::LaneTicket;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    /// Answer with the same data.
    Echo { data: String },
    /// Send these echo requests back to the asker, all at once, and check the answers.
    CallBack { sizes: Vec<usize>, seed: u64 },
    /// Accept the lane and send every byte back, then finish.
    LaneEcho { ticket: LaneTicket },
    /// Accept the lane and read it to the end, answering with its length and checksum.
    LaneSink { ticket: LaneTicket },
    /// Send notes `after + 1 ..= upto` on `stream`, then answer.
    Feed { stream: u64, after: u64, upto: u64 },
    /// Exit the process at once, without a goodbye (stdio peer only).
    Exit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Echo { data: String },
    Done { n: u64 },
    Sunk { bytes: u64, checksum: u64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub stream: u64,
    pub seq: u64,
    pub data: String,
}

const ALPHABET: &[char] = &['a', 'b', 'Z', '0', ' ', '\n', '"', '\\', '{', 'é', '🚀', '\u{0}'];

/// Deterministic text of about `len` bytes for `seed`, with escapes and multibyte characters.
pub fn text(seed: u64, len: usize) -> String {
    let mut rng = Rng::new(seed);
    let mut out = String::with_capacity(len + 4);
    while out.len() < len {
        out.push(ALPHABET[rng.below(ALPHABET.len() as u64) as usize]);
    }
    out
}

/// What note `seq` of `stream` carries.
pub fn note(stream: u64, seq: u64) -> Note {
    let seed = stream.wrapping_mul(1_000_003).wrapping_add(seq);
    let len = Rng::new(seed).below(2048) as usize;
    Note {
        stream,
        seq,
        data: text(seed, len),
    }
}

/// A position-weighted sum, the same however the bytes are chunked.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Checksum {
    pub bytes: u64,
    pub sum: u64,
}

impl Checksum {
    pub fn add(&mut self, data: &[u8]) {
        for &byte in data {
            self.bytes += 1;
            self.sum = self.sum.wrapping_add(u64::from(byte).wrapping_mul(self.bytes));
        }
    }
}

/// Serves `incoming` until the link closes. Notes go to `notes` when given, and are echoed back
/// otherwise.
pub async fn serve(mut incoming: Incoming, notes: Option<mpsc::UnboundedSender<Note>>) {
    let link = incoming.link().clone();
    while let Some(inbound) = incoming.next().await {
        match inbound {
            Inbound::Notify(payload) => {
                let note: Note = payload.decode().expect("a note");
                match &notes {
                    Some(notes) => {
                        let _ = notes.send(note);
                    }
                    None => {
                        let _ = link.notify(&note);
                    }
                }
            }
            Inbound::Request(request) => {
                let link = link.clone();
                tokio::spawn(async move {
                    let ask: Ask = request.decode().expect("an ask");
                    match handle(&link, ask).await {
                        Ok(answer) => {
                            let _ = request.reply(&answer);
                        }
                        Err(error) => {
                            let _ = request.fail(ftll_protocol::RpcError::new(
                                ftll_protocol::ErrorCode::Internal,
                                error.to_string(),
                            ));
                        }
                    }
                });
            }
        }
    }
}

pub async fn handle(link: &Link, ask: Ask) -> Result<Answer, LinkError> {
    match ask {
        Ask::Echo { data } => Ok(Answer::Echo { data }),
        Ask::CallBack { sizes, seed } => {
            let mut calls = tokio::task::JoinSet::new();
            for (i, size) in sizes.iter().copied().enumerate() {
                let link = link.clone();
                let data = text(seed.wrapping_add(i as u64), size);
                calls.spawn(async move {
                    let answer: Answer = link.request(&Ask::Echo { data: data.clone() }).await?;
                    assert_eq!(
                        answer,
                        Answer::Echo { data },
                        "a call-back echo came back changed"
                    );
                    Ok::<(), LinkError>(())
                });
            }
            while let Some(done) = calls.join_next().await {
                done.expect("call-back task")?;
            }
            Ok(Answer::Done {
                n: sizes.len() as u64,
            })
        }
        Ask::LaneEcho { ticket } => {
            let lane = link.accept_lane(&ticket).await?;
            let (mut tx, mut rx) = lane.split();
            let mut n = 0u64;
            while let Some(chunk) = rx.recv().await? {
                n += chunk.len() as u64;
                tx.send(&chunk).await?;
            }
            tx.finish()?;
            Ok(Answer::Done { n })
        }
        Ask::LaneSink { ticket } => {
            let mut lane = link.accept_lane(&ticket).await?;
            let mut sum = Checksum::default();
            while let Some(chunk) = lane.recv().await? {
                sum.add(&chunk);
            }
            lane.finish()?;
            Ok(Answer::Sunk {
                bytes: sum.bytes,
                checksum: sum.sum,
            })
        }
        Ask::Feed { stream, after, upto } => {
            for seq in after + 1..=upto {
                link.notify(&note(stream, seq))?;
            }
            Ok(Answer::Done { n: upto - after })
        }
        Ask::Exit => std::process::exit(3),
    }
}
