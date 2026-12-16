//! Terminal requests on a link, and an attach's lane.
//!
//! An attach opens a lane and answers with its ticket. Once the app accepts it, one task sends
//! output frames from the terminal's history at the lane's pace, starting where the app left off
//! (or with a reset and the whole history), and another writes the app's input bytes to the PTY.
//! The output side never buffers beyond the history: an app that reads slower than the terminal
//! writes falls behind, and when the history has moved past it, it gets a reset and the history
//! again. Nothing here waits on the link's other traffic, or holds it up.

use std::sync::Arc;

use ftll_backend::Backend;
use ftll_link::{IncomingRequest, Lane, LaneSender, Link, LinkError};
use ftll_protocol::lane::LaneKind;
use ftll_protocol::terminal::{Frame, MAX_OUTPUT, Open, Size, Status, TerminalId};
use ftll_protocol::{ErrorCode, Reply, Request, RpcError, ThreadId};

use super::{State, Term};
use crate::orchestrator::Orchestrator;

/// Answers a terminal request, returning it untouched when it is not one.
pub fn request<B: Backend>(
    orchestrator: &Arc<Orchestrator<B>>,
    incoming: IncomingRequest,
    link: &Link,
    request: Request,
) -> Option<(IncomingRequest, Request)> {
    let orchestrator = orchestrator.clone();
    match request {
        Request::TerminalAttach {
            thread,
            terminal,
            size,
            open,
            after,
        } => {
            let link = link.clone();
            tokio::spawn(async move {
                attach(orchestrator, incoming, link, thread, terminal, size, open, after).await;
            });
        }
        Request::TerminalResize {
            thread,
            terminal,
            size,
        } => {
            let outcome = match orchestrator.terminals.get(&thread, &terminal) {
                Some(term) => term.resize(size).map(|()| Reply::Accepted),
                None => Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such terminal {terminal}"),
                )),
            };
            answer(incoming, outcome);
        }
        Request::TerminalClose { thread, terminal } => {
            orchestrator.terminals.close(&thread, &terminal);
            answer(incoming, Ok(Reply::Accepted));
        }
        Request::TerminalList { thread } => {
            answer(
                incoming,
                Ok(Reply::Terminals {
                    terminals: orchestrator.terminals.list(&thread),
                }),
            );
        }
        other => return Some((incoming, other)),
    }
    None
}

fn answer(incoming: IncomingRequest, outcome: Result<Reply, RpcError>) {
    let _ = match outcome {
        Ok(reply) => incoming.reply(&reply),
        Err(error) => incoming.fail(error),
    };
}

#[expect(
    clippy::too_many_arguments,
    reason = "the request and the terminal's id, size, open options and cursor"
)]
async fn attach<B: Backend>(
    orchestrator: Arc<Orchestrator<B>>,
    incoming: IncomingRequest,
    link: Link,
    thread: ThreadId,
    terminal: TerminalId,
    size: Size,
    open: Option<Open>,
    after: Option<u64>,
) {
    let dir = orchestrator.terminal_dir(&thread);
    let term = match orchestrator
        .terminals
        .get_or_open(&thread, &terminal, open, size, dir)
        .await
    {
        Ok(term) => term,
        Err(error) => {
            let _ = incoming.fail(error);
            return;
        }
    };
    if let Err(error) = term.resize(size) {
        let _ = incoming.fail(error);
        return;
    }
    let (from, reset) = {
        let history = super::lock(&term.history);
        match after {
            Some(after) if (history.start()..=history.end()).contains(&after) => (after, false),
            _ => (history.start(), true),
        }
    };
    let (ticket, pending) = match link.open_lane(LaneKind::Terminal, None) {
        Ok(opened) => opened,
        Err(error) => {
            let _ = incoming.fail(RpcError::new(ErrorCode::Internal, error.to_string()));
            return;
        }
    };
    // A second client may resize the PTY before this one accepts the lane.
    // Follow changes since the size we reported, including that interval.
    let (info, resized) = term.snapshot();
    let reply = Reply::TerminalAttached {
        terminal: info,
        ticket,
        from,
        reset,
    };
    if incoming.reply(&reply).is_err() {
        return;
    }
    let Ok(lane) = pending.accepted().await else {
        return;
    };
    if let Err(error) = follow(term, lane, from, reset, resized).await {
        tracing::debug!(%thread, %terminal, %error, "a terminal attach ended");
    }
}

/// Serves one attach until the terminal ends or the app lets go of the lane.
async fn follow(
    term: Arc<Term>,
    lane: Lane,
    from: u64,
    reset: bool,
    mut resized: u64,
) -> Result<(), LinkError> {
    let (mut tx, mut rx) = lane.split();
    // Input: the app's bytes, in order, to the PTY. Ends when the app finishes its side or the
    // terminal stops taking input.
    let input_term = term.clone();
    let input = tokio::spawn(async move {
        while let Ok(Some(bytes)) = rx.recv().await {
            let Some(input) = input_term.input() else { break };
            if input.send(bytes).await.is_err() {
                break;
            }
        }
    });
    struct Abort(tokio::task::JoinHandle<()>);
    impl Drop for Abort {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _input = Abort(input);

    let mut state = term.state.subscribe();
    let mut cursor = from;
    if reset {
        replay_from_start(&term, &mut tx, &mut cursor).await?;
    }
    loop {
        // Everything new, at the lane's pace.
        loop {
            let chunk = super::lock(&term.history).read(cursor, MAX_OUTPUT);
            match chunk {
                None => replay_from_start(&term, &mut tx, &mut cursor).await?,
                Some(bytes) if bytes.is_empty() => break,
                Some(bytes) => {
                    cursor += bytes.len() as u64;
                    send(&mut tx, Frame::Output(bytes)).await?;
                }
            }
        }
        let now: State = state.borrow_and_update().clone();
        if now.closed {
            send(&mut tx, Frame::Closed).await?;
            return tx.finish();
        }
        if now.resized != resized {
            resized = now.resized;
            send(&mut tx, Frame::Resized(now.size)).await?;
        }
        if let Status::Exited { code } = now.status
            && cursor >= now.end
        {
            send(&mut tx, Frame::Exited { code }).await?;
            return tx.finish();
        }
        if now.end > cursor {
            continue;
        }
        if state.changed().await.is_err() {
            return Ok(());
        }
    }
}

/// A reset, then the whole history from its oldest byte.
async fn replay_from_start(term: &Term, tx: &mut LaneSender, cursor: &mut u64) -> Result<(), LinkError> {
    let (from, preamble) = {
        let history = super::lock(&term.history);
        (history.start(), history.modes().preamble())
    };
    let full_screen = !preamble.is_empty();
    *cursor = from;
    send(tx, Frame::Reset { from, preamble }).await?;
    if full_screen {
        // A full-screen program's last full draw may be gone: ask it for a new one.
        term.redraw();
    }
    Ok(())
}

async fn send(tx: &mut LaneSender, frame: Frame) -> Result<(), LinkError> {
    tx.send(&frame.to_bytes()).await
}
