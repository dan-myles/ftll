//! First contact and interrupted work.
use super::*;
use crate::thread::scenes::{Script, reply, user};

pub fn connecting(s: &mut State) {
    s.apply(Update::Connected {
        machine: "studio".into(),
        log: "log_studio".into(),
    });
}

pub fn unavailable(s: &mut State) {
    connecting(s);
    s.machines.commander_route = Some("Tailscale · studio.tail1234.ts.net:7420".into());
    s.first_contact = crate::home::FirstContact::Unreachable;
}

fn status(s: &mut State, status: ThreadStatus) {
    let id = s.selected.as_ref().unwrap();
    let now = s.sidebar.now();
    let view = s.store.threads.get_mut(id).unwrap();
    view.thread.updated_at = now;
    view.thread.created_at = now;
    view.thread.status = status;
    view.thread.sidebar.finished = view.runs.len() as u64;
    let thread = s.store.shell.threads.iter_mut().find(|t| t.id == *id).unwrap();
    *thread = view.thread.clone();
}

fn failed(s: &mut State, why: &str, partial: bool) {
    let mut script = Script::default();
    script.run("r1", RunStatus::Failed).item(
        "u1",
        ItemStatus::Completed,
        user("Where do streamed text deltas get coalesced?"),
    );
    if partial {
        script.item(
            "a1",
            ItemStatus::Completed,
            reply("I found the event pump in `ftll-opencode`. I’ll check when it flushes pending text."),
        );
    }
    script
        .item(
            "e1",
            ItemStatus::Failed,
            TurnItemBody::Error { message: why.into() },
        )
        .apply_folded(s, "Stream replies into the transcript");
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(ftll_protocol::EventRecord {
            seq: Seq(101),
            at: s.sidebar.now(),
            event: ftll_protocol::Event::RunFinished {
                thread: "t-stream".into(),
                run: "r1".into(),
                outcome: ftll_protocol::RunOutcome::Failed { message: why.into() },
            },
        }),
    });
    status(s, ThreadStatus::Failed);
}

pub fn stopped(s: &mut State) {
    failed(
        s,
        "OpenCode stopped unexpectedly (exit status: 1); FTLL is restarting it.",
        true,
    );
}

pub fn unauthorized(s: &mut State) {
    failed(s, "The gateway returned HTTP 401: Unauthorized", false);
}

pub fn limited_unknown(s: &mut State) {
    failed(s, "The gateway returned HTTP 429: Too Many Requests", false);
}

pub fn limited(s: &mut State) {
    limited_unknown(s);
    crate::composer::scenes::exhausted(s);
}

pub fn resuming(s: &mut State) {
    limited(s);
    let at = s.reset_at().unwrap();
    let id = s.selected.as_ref().unwrap();
    let thread = s.store.shell.threads.iter_mut().find(|t| t.id == *id).unwrap();
    thread.resume_at = Some(ftll_protocol::ResumeAt {
        after: thread.sidebar.finished,
        at,
    });
}

pub fn details(s: &mut State) {
    unauthorized(s);
    s.toggle("error-details-e1");
}
