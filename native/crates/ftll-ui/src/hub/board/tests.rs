//! The Board tab driven as a person would: from the swarm's chat to its Board, a label filter and
//! the sort each ask the commander for a new page, a task's row opens its detail, and the grant
//! for a review round past its cap sends the one command only a person can.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::hub::board::{self, BoardView, Sort};
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
    views: Mutex<Vec<Option<BoardView>>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn watch_board(&self, view: Option<BoardView>) {
        self.views.lock().unwrap().push(view);
    }
}

impl Recorder {
    fn view(&self) -> BoardView {
        self.views
            .lock()
            .unwrap()
            .last()
            .cloned()
            .flatten()
            .expect("a Board page was asked for")
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    state.outbox = Some(recorder.clone());
    scene(&mut state);
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 1600.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
}

#[test]
fn the_board_tab_filters_sorts_and_opens_a_task_by_asking_the_commander_for_pages() {
    let (mut rt, recorder) = runtime(crate::hub::scenes::page);
    assert!(rt.find("board").is_none(), "the chat shows first");
    press(&mut rt, "panel-tab-swarm-board");
    assert_eq!(recorder.view().project.as_str(), "p-ftll");
    // The page arrives (the scene's), and its pills and rows show.
    rt.update(|s: &mut State, _| crate::hub::board::scenes::board(s));
    rt.frame(3.0 / 60.0);
    for lane in ["Ready", "Running", "Review", "Blocked"] {
        assert!(rt.find(&format!("board-lane-{lane}")).is_some());
    }
    press(&mut rt, "board-label-leases");
    assert_eq!(recorder.view().labels, ["leases"]);
    press(&mut rt, "board-sort-Newest");
    let view = recorder.view();
    assert_eq!((view.sort, view.offset), (Sort::Newest, 0));
    press(&mut rt, "board-next");
    assert_eq!(recorder.view().offset, 50);
    press(&mut rt, "board-task-10402");
    assert_eq!(recorder.view().open, Some(10_402));
    // Its detail comes with the next page: the round past the cap waits on you.
    rt.update(|s: &mut State, _| crate::hub::board::scenes::task_detail(s));
    rt.frame(4.0 / 60.0);
    assert!(rt.find("board-detail").is_some());
    press(&mut rt, "board-grant");
    let n = recorder.sent.lock().unwrap().len();
    press(&mut rt, "board-grant");
    assert_eq!(recorder.sent.lock().unwrap().len(), n);
    let sent = recorder.sent.lock().unwrap().clone();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::Board(board::Command::ReviewGrant {
                seq: 10_402,
                ask: 3,
                ..
            })
        )),
        "{sent:?}"
    );
    press(&mut rt, "board-back");
    assert_eq!(recorder.view().open, None);
    // Back to the chat: the Board stops following.
    press(&mut rt, "panel-tab-swarm-chat");
    assert_eq!(recorder.views.lock().unwrap().last(), Some(&None));
}

#[test]
fn what_on_the_board_waits_on_you_is_in_the_one_count_the_rail_row_and_page_show() {
    let (rt, _) = runtime(crate::hub::board::scenes::board);
    // One agent asking for approval, a review round past its cap and an unasked question.
    let waits = crate::sidebar::list::waiting_on_you(&rt.state);
    assert_eq!(waits, 3);
    assert_eq!(crate::notify::inbox_count(&rt.state) as usize, waits);
    assert_eq!(rt.state.orchestrators[0].waiting as usize, waits);
    let labelled = |label: &str| rt.elements().iter().any(|e| e.label.as_deref() == Some(label));
    assert!(labelled(&format!("Inbox, {waits} waiting")), "the rail's badge");
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.contains(&format!("{waits} waiting on you"))),
        "the swarm's row and its page say the same: {texts:?}"
    );
    assert!(rt.find("board-waiting").is_some(), "the Board tab's mark");
    // With the commander's decision queue, which holds the same three (the agent's approval and
    // the Board's grant and question), the count is the queue's, and still the swarm's row's.
    let mut rt = rt;
    rt.update(|s: &mut State, _| {
        s.apply(ftll_client::Update::Stream {
            topic: ftll_client::Topic::Queue,
            item: ftll_protocol::StreamItem::Queue(Box::new(ftll_protocol::queue::Queue {
                total: 3,
                ..Default::default()
            })),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(crate::sidebar::list::waiting_on_you(&rt.state), 3);
    assert_eq!(rt.state.orchestrators[0].waiting, 3);
}

/// S5: a task's detail opens an artifact it links in the Artifacts tab and asks to read it, and
/// the artifact's own head opens a task that links it back on the Board. One not published yet
/// shows as such and opens nothing.
#[test]
fn a_task_and_the_artifacts_it_links_open_each_other() {
    use ftll_protocol::hub::artifact;
    let (mut rt, recorder) = runtime(crate::hub::board::scenes::task_detail);
    assert!(
        rt.find("board-artifact-facet-bench").is_some(),
        "the unpublished one shows"
    );
    press(&mut rt, "board-artifact-board-paging");
    rt.update(|s: &mut State, _| {
        assert!(
            s.hub.artifacts.shown && !s.hub.board.shown,
            "the Artifacts tab, not the Board"
        );
        assert_eq!(s.hub.artifacts.pick.as_deref(), Some("board-paging"));
    });
    let sent = recorder.sent.lock().unwrap().clone();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::Artifact(artifact::Command::Read { slug, .. }) if slug == "board-paging"
        )),
        "{sent:?}"
    );

    // From an artifact's head to a task that links it.
    rt.update(|s: &mut State, _| crate::hub::artifacts::scenes::markdown(s));
    rt.frame(4.0 / 60.0);
    press(&mut rt, "artifact-task-14");
    rt.update(|s: &mut State, _| {
        assert!(
            s.hub.board.shown && !s.hub.artifacts.shown,
            "the Board, not the Artifacts tab"
        );
    });
    let view = recorder.view();
    assert_eq!((view.tab, view.open), (board::Tab::Tasks, Some(14)));
}

fn type_into(rt: &mut Runtime<State>, key: &str, text: &str) {
    press(rt, key);
    rt.key(rune::KeyEvent {
        key: rune::Key::Text(text.into()),
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
}

#[test]
fn replies_keep_their_post_and_a_failed_send_keeps_the_text_for_retry() {
    use ftll_client::Update;
    use ftll_protocol::{ErrorCode, Reply, RpcError};
    let (mut rt, recorder) = runtime(super::scenes::posts);
    press(&mut rt, "board-post-open-44");
    type_into(&mut rt, "board-body", "Check both widths.");
    press(&mut rt, "board-submit");
    let first = recorder.sent.lock().unwrap().last().unwrap().clone();
    assert!(matches!(&first,
        Command::Board(board::Command::Post {
            answers: Some(44), task: Some(10_402), channel: Some(channel), body, ..
        }) if channel == "general" && body == "Check both widths."
    ));
    let id = RequestId(format!("r{}", recorder.sent.lock().unwrap().len()));
    rt.update(|s, _| {
        s.apply(Update::Failed {
            request: id.clone(),
            command: Some(first.clone()),
            error: RpcError::new(ErrorCode::Conflict, "Try again"),
        })
    });
    rt.frame(0.2);
    assert!(rt.find("board-write-error").is_some());
    press(&mut rt, "board-submit");
    assert_eq!(recorder.sent.lock().unwrap().last(), Some(&first));
    rt.update(|s, _| {
        s.apply(Update::Replied {
            request: id,
            reply: Reply::Accepted,
        })
    });
    rt.frame(0.3);
    assert!(
        rt.find("board-form").is_some(),
        "the first reply cannot close the retry"
    );
    let retry = RequestId(format!("r{}", recorder.sent.lock().unwrap().len()));
    rt.update(|s, _| {
        s.apply(Update::Replied {
            request: retry,
            reply: Reply::Accepted,
        })
    });
    rt.frame(0.4);
    rt.frame(0.8);
    assert!(rt.find("board-form").is_none());
}

#[test]
fn requesting_changes_needs_the_current_review_and_preserves_the_next_task() {
    let (mut rt, recorder) = runtime(super::scenes::task_detail);
    type_into(&mut rt, "board-review-text", "Check both widths.");
    rt.update(|s, _| {
        let detail = s.store.board.as_mut().unwrap().detail.as_mut().unwrap();
        detail.task.review.as_mut().unwrap().ask += 1;
    });
    rt.frame(0.2);
    let n = recorder.sent.lock().unwrap().len();
    rt.update(|s, _| s.board_grant(10_402, 3));
    press(&mut rt, "board-request-changes");
    assert_eq!(recorder.sent.lock().unwrap().len(), n);
    press(&mut rt, "board-recheck");
    press(&mut rt, "board-request-changes");
    assert!(matches!(recorder.sent.lock().unwrap().last(),
        Some(Command::Board(board::Command::ReviewChanges {
            seq: 10_402, expected_round: 2, expected_ask: 4, body, ..
        })) if body == "Check both widths."
    ));
    let id = RequestId(format!("r{}", recorder.sent.lock().unwrap().len()));
    rt.update(|s, _| {
        s.board_open(Some(10_406));
        s.apply(ftll_client::Update::Replied {
            request: id,
            reply: ftll_protocol::Reply::Accepted,
        });
    });
    assert_eq!(rt.state.hub.board.open, Some(10_406));
}

#[test]
fn empty_board_can_create_a_task_or_open_the_swarm_chat() {
    let (mut rt, recorder) = runtime(super::scenes::empty);
    press(&mut rt, "board-new-task");
    type_into(&mut rt, "board-title", "Refresh release notes");
    type_into(&mut rt, "board-body", "Include Windows");
    press(&mut rt, "board-submit");
    assert!(matches!(recorder.sent.lock().unwrap().last(),
        Some(Command::Board(board::Command::TaskCreate { title, body, .. }))
        if title == "Refresh release notes" && body == "Include Windows"
    ));
    let (mut rt, _) = runtime(super::scenes::empty);
    press(&mut rt, "board-new-task");
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.2);
    rt.frame(0.6);
    assert!(rt.find("board-form").is_none());
    press(&mut rt, "board-to-chat");
    assert!(!rt.state.hub.board.shown);
}
