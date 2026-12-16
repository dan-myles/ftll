//! Search driven like a user: a hit opens its thread at the message, and ⌘K asks the commander
//! about messages once per query, keeping only the latest answer.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{
    Command, ItemStatus, Reply, RequestId, RunStatus, Seq, StreamItem, ThreadId, ThreadSnapshot,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1000.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    recorder.take();
    (rt, recorder)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    frame(rt);
}

/// `t-run`'s transcript arriving, with the message the hit names deep in it.
fn transcript(s: &mut State) {
    let mut script = crate::thread::scenes::Script::default();
    script.run("r1", RunStatus::Completed);
    for n in 0..40 {
        script.item(
            &format!("m{n}"),
            ItemStatus::Completed,
            crate::thread::scenes::reply(&format!("Paragraph {n} about rendering.")),
        );
    }
    script.item(
        "a1",
        ItemStatus::Completed,
        crate::thread::scenes::reply("So every event the mirror ingests updates the index."),
    );
    let mut view = State::default();
    script.apply(&mut view, "Stream replies into the transcript");
    let mut snapshot = view.thread().unwrap().clone();
    snapshot.thread.id = "t-run".into();
    for item in &mut snapshot.items {
        item.thread = "t-run".into();
    }
    s.apply(Update::Stream {
        topic: Topic::Thread("t-run".into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(10),
            thread: snapshot.thread,
            runs: snapshot.runs,
            items: snapshot.items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}

#[test]
fn clearing_a_pending_query_drops_its_reply_and_keeps_the_field_focused() {
    let (mut rt, sent) = runtime(crate::scenes::states::searching);
    rt.click("sidebar-search-clear");
    frame(&mut rt);
    rt.update(|s, _| {
        s.apply(Update::Replied {
            request: "search-1".into(),
            reply: Reply::SearchResults {
                query: "worktree".into(),
                hits: crate::search::scenes::hits(),
            },
        });
    });
    frame(&mut rt);
    assert!(rt.state.sidebar.search.hits.is_empty());
    assert!(rt.find("search-hint").is_some());
    key(&mut rt, Key::Text("new".into()));
    assert!(matches!(&sent.take()[..], [Command::ThreadSearch { query, .. }] if query == "new"));
}

#[test]
fn a_failed_palette_lookup_is_distinct_from_an_empty_answer() {
    let (mut rt, _) = runtime(|s| {
        crate::palette::scenes::empty(s);
        s.palette.query = rune::TextEdit::new("tablet layout");
    });
    assert!(rt.find("palette-searching").is_some());
    assert!(rt.find("palette-new-draft").is_none());
    rt.update(|s, _| {
        s.apply(Update::Failed {
            request: s.search_ui.palette_pending.clone().unwrap(),
            command: None,
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Unreachable, "offline"),
        });
    });
    frame(&mut rt);
    assert!(rt.find("palette-search-failed").is_some());
    assert!(rt.find("palette-new-draft").is_none());
    rt.click("palette-query-clear");
    frame(&mut rt);
    assert!(rt.find("palette-search-failed").is_none());
    assert!(rt.find("palette-rows").is_some());
}

#[test]
fn an_empty_answer_can_start_a_draft_but_never_sends_it() {
    let (mut rt, sent) = runtime(crate::scenes::states::palette_empty);
    assert!(rt.find("palette-new-draft").is_some());
    rt.click("palette-query");
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    let request = rt.state.opening().unwrap();
    assert!(matches!(&sent.take()[..], [Command::ThreadCreate { .. }]));
    rt.update(move |s, _| {
        let thread = s.store.shell.thread(&"t-idle".into()).unwrap().clone();
        s.apply(Update::Replied {
            request,
            reply: Reply::Thread { thread },
        });
    });
    frame(&mut rt);
    assert_eq!(rt.state.composer.draft.text, "tablet layout");
    assert!(
        !sent
            .take()
            .iter()
            .any(|c| matches!(c, Command::MessageSend { .. }))
    );
}

#[test]
fn a_message_hit_opens_its_thread_at_the_message_with_the_word_marked() {
    let (mut rt, _) = runtime(crate::search::scenes::sidebar);
    assert!(rt.find("hit-t-fail").is_some(), "a branch hit from pi shows");
    rt.click("hit-t-run");
    frame(&mut rt);
    assert_eq!(rt.state.selected, Some("t-run".into()));
    assert!(rt.state.search_ui.reveal.is_some(), "waits for the transcript");
    assert_eq!(rt.state.sidebar.search.cursor, 3);
    assert!(rt.find("hit-t-approve").is_some(), "other matches stay in reach");
    rt.update(|s: &mut State, _| transcript(s));
    frame(&mut rt);
    frame(&mut rt);
    assert!(rt.state.search_ui.reveal.is_none());
    let find = rt.state.transcript.find.as_ref().expect("the find bar opened");
    assert_eq!(find.query.text, "event");
    assert_eq!(find.current_item().map(|i| i.as_str()), Some("a1"));
    rt.click("hit-t-approve");
    frame(&mut rt);
    assert!(rt.find("pulls-page-loading").is_some());
    rt.click("hit-t-run");
    frame(&mut rt);
    assert!(rt.state.pulls.open.is_none());
    assert!(
        rt.find("find-count").is_some(),
        "the same conversation is visible again"
    );
    rt.click("find-close");
    frame(&mut rt);
    assert!(rt.state.transcript.find.is_none());
    assert!(rt.find("hit-t-run").is_some());
}

#[test]
fn a_pull_hit_opens_the_linked_page_and_the_search_can_be_repeated() {
    let (mut rt, outbox) = runtime(crate::search::scenes::sidebar);
    rt.click("hit-t-approve");
    frame(&mut rt);
    assert!(matches!(
        &outbox.take()[..], [Command::Pulls(ftll_protocol::pulls::Command::View { project, number: 42 })]
            if project.as_str() == "p-ftll"
    ));
    assert!(rt.find("pulls-page-loading").is_some());
    rt.update(|s, _| {
        let mut page = crate::pulls::scenes::page();
        page.row.number = 42;
        s.apply(Update::Replied {
            request: s.pulls.viewing.clone().unwrap(),
            reply: Reply::Pulls(ftll_protocol::pulls::Reply::View { view: Box::new(page) }),
        });
    });
    frame(&mut rt);
    assert!(rt.find("pulls-open-github").is_some());
    assert!(rt.find("pulls-list-scroll").is_none());
    assert!(rt.find("hit-t-run").is_some());
    rt.click("sidebar-search-clear");
    frame(&mut rt);
    assert!(rt.find("search-recent-0").is_some());
    rt.click("search-recent-0");
    frame(&mut rt);
    assert!(matches!(&outbox.take()[..], [Command::ThreadSearch { query, .. }] if query == "event"));
    assert!(
        rt.find("hit-t-unread").is_some(),
        "local titles are available immediately"
    );
}

#[test]
fn the_palette_asks_once_per_query_keeps_the_latest_answer_and_opens_a_message() {
    let (mut rt, sent) = runtime(|s| {
        crate::scenes::sidebar_statuses(s);
        s.deselect();
    });
    rt.key(KeyEvent {
        key: Key::Command('k'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    frame(&mut rt);
    key(&mut rt, Key::Text("e".into()));
    assert!(sent.take().is_empty(), "one letter asks nothing");
    key(&mut rt, Key::Text("v".into()));
    key(&mut rt, Key::Text("e".into()));
    frame(&mut rt);
    let asked = sent.take();
    assert!(
        matches!(&asked[..], [
            Command::ThreadSearch { query: a, channel: Some(c1), .. },
            Command::ThreadSearch { query: b, channel: Some(c2), limit }
        ] if a == "ev" && b == "eve" && c1 == c2 && *limit == crate::search::PALETTE_LIMIT),
        "{asked:?}"
    );
    let hits = crate::search::scenes::hits();
    // The older query's answer comes late: dropped.
    let late = hits.clone();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r1".into(),
            reply: Reply::SearchResults {
                query: "ev".into(),
                hits: late.clone(),
            },
        })
    });
    frame(&mut rt);
    assert!(rt.find("palette-message-0").is_none());
    assert!(rt.state.search_ui.palette_times.is_empty());
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r2".into(),
            reply: Reply::SearchResults {
                query: "eve".into(),
                hits: hits.clone(),
            },
        })
    });
    frame(&mut rt);
    assert!(
        rt.find("palette-message-0").is_none(),
        "the local title appears once"
    );
    assert_eq!(
        rt.state.search_ui.palette_times[3],
        rt.state.store.shell.thread(&"t-run".into()).map(|t| t.updated_at)
    );
    assert!(rt.find("palette-message-3").is_some(), "the Messages rows");
    rt.click("palette-message-3");
    frame(&mut rt);
    assert_eq!(rt.state.selected, Some("t-run".into()));
    assert!(!rt.state.palette.open);
    assert!(
        !rt.state.palette.recents.iter().any(|r| r.starts_with("message:")),
        "a hit isn't a recent"
    );
}
