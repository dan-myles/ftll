use ftll_commander::hub;
use ftll_protocol::hub::dream::{self as dream_wire, RunState};

use super::*;

/// Starts a dream and waits for its worker to be briefed: the run and its worker.
pub(super) async fn dream_now(
    app: &mut Client,
    commander: &Commander,
    project: &ftll_protocol::ProjectId,
) -> (u64, Thread) {
    let run = match app
        .command(Command::Dream(dream_wire::Command::Start {
            project: project.clone(),
        }))
        .await
    {
        Ok(Reply::Dream(dream_wire::Reply::Started { run, .. })) => run,
        other => panic!("expected a dream, got {other:?}"),
    };
    let worker = until("the dream's worker briefed", async || {
        let runs = commander.read(hub::dream::audit).await.ok()?;
        let found = runs.into_iter().find(|r| r.id == run)?;
        assert!(found.state.live(), "dream ended before its brief: {found:?}");
        (found.state == RunState::Running).then_some(found.thread?)
    })
    .await;
    let worker = until("the worker mirrored", async || {
        let worker = worker.clone();
        commander.read(move |core| hub::mirrored(core, &worker)).await
    })
    .await;
    // The brief's own turn (the scripted backend answers it plainly) ends before the next call.
    until("the brief's turn to end", async || {
        let id = worker.id.clone();
        let busy = commander.read(move |core| hub::busy(core, &id)).await.ok()?;
        (!busy).then_some(())
    })
    .await;
    (run, worker)
}
