//! The Issues screen through `rune::Runtime`: the rail opens it and asks for the list; filters,
//! search and an issue's page send what they should; an older list answer never replaces a newer
//! one; triage and comments go to the commander; a report's thread opens.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::feedback::{self as wire, Scope, Sort, Status};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::{Env, Runtime};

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
    fn last(&self) -> (RequestId, Command) {
        let sent = self.0.lock().unwrap();
        (
            RequestId(format!("r{}", sent.len())),
            sent.last().cloned().expect("something was sent"),
        )
    }
}

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    crate::machines::scenes::fleet_projects(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1180.0, 1400.0),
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

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    step(rt);
}

/// The key of the element whose key starts with `prefix`.
fn keyed(rt: &Runtime<State>, prefix: &str) -> String {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .find(|k| k.starts_with(prefix))
        .unwrap_or_else(|| panic!("nothing keyed {prefix}…"))
}

fn answer(rt: &mut Runtime<State>, request: RequestId, reply: Reply) {
    rt.update(move |s: &mut State, _| s.apply(Update::Replied { request, reply }));
    step(rt);
}

fn page_reply() -> Reply {
    Reply::Feedback(wire::Reply::Page(Box::new(super::scenes::page())))
}

#[test]
fn the_issues_screen_lists_filters_opens_triages_and_jumps_to_threads() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "rail-issues");
    assert!(rt.state.feedback.open);
    for _ in 0..30 {
        step(&mut rt);
    }
    let (first, command) = recorder.last();
    assert!(matches!(command, Command::Feedback(wire::Command::List { .. })));

    // A newer list is asked for before the first answers: the older answer doesn't replace it.
    press(&mut rt, "issues-sort");
    press(&mut rt, "issues-sort-Priority");
    let (newer, command) = recorder.last();
    let Command::Feedback(wire::Command::List { query }) = command else {
        panic!("expected a list")
    };
    assert_eq!(query.sort, Sort::Priority);
    let mut empty = super::scenes::page();
    empty.issues.clear();
    answer(
        &mut rt,
        newer,
        Reply::Feedback(wire::Reply::Page(Box::new(empty))),
    );
    answer(&mut rt, first, page_reply());
    assert!(rt.find("issue-42").is_none(), "the older answer was dropped");
    // The scope's labels carry their counts.
    let open = keyed(&rt, "issues-scope-Open");
    press(&mut rt, &open);
    let (fresh, _) = recorder.last();
    let mut first_page = super::scenes::page();
    first_page.total = 51;
    answer(
        &mut rt,
        fresh,
        Reply::Feedback(wire::Reply::Page(Box::new(first_page))),
    );
    press(&mut rt, "issues-next");
    let (next, Command::Feedback(wire::Command::List { query })) = recorder.last() else {
        panic!("expected the second page");
    };
    assert_eq!(query.offset, 50);
    let mut second = super::scenes::page();
    second.query = query;
    second.issues.clear();
    answer(
        &mut rt,
        next,
        Reply::Feedback(wire::Reply::Page(Box::new(second))),
    );
    press(&mut rt, "issues-previous");
    let (fresh, command) = recorder.last();
    assert!(matches!(command, Command::Feedback(wire::Command::List {query}) if query.offset == 0));
    answer(&mut rt, fresh, page_reply());
    assert!(rt.find("issue-42").is_some());

    rt.click("issues-search");
    rt.paste("Simulator");
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    step(&mut rt);
    assert!(
        matches!(recorder.last().1, Command::Feedback(wire::Command::List { query }) if query.text == "Simulator")
    );

    // A status chip narrows the list; pressed again, it widens it.
    press(&mut rt, "issues-status-blocked");
    let (_, command) = recorder.last();
    let Command::Feedback(wire::Command::List { query }) = command else {
        panic!("expected a list")
    };
    assert_eq!(
        (query.statuses, query.scope),
        (vec![Status::Blocked], Scope::Open)
    );

    press(&mut rt, "issues-workarounds");
    assert!(matches!(recorder.last().1, Command::Feedback(wire::Command::List {query}) if query.workarounds));
    // An issue's page, then triage and a comment.
    press(&mut rt, "issue-42");
    let (get, command) = recorder.last();
    assert!(matches!(
        command,
        Command::Feedback(wire::Command::Get { seq: 42 })
    ));
    answer(
        &mut rt,
        get,
        Reply::Feedback(wire::Reply::Issue(Box::new(super::scenes::issue()))),
    );
    assert!(rt.find("issue-page-42").is_some());
    press(&mut rt, "issue-priority-P0");
    assert!(
        matches!(recorder.last().1, Command::Feedback(wire::Command::Triage {triage,..}) if triage.priority==Some(0))
    );
    press(&mut rt, "issue-status-Todo");
    let (_, command) = recorder.last();
    let Command::Feedback(wire::Command::Triage { seq: 42, triage }) = command else {
        panic!("expected triage")
    };
    assert_eq!(triage.status, Some(Status::Todo));
    rt.click("issue-comment");
    rt.paste("Pinned nextest in the template.");
    step(&mut rt);
    press(&mut rt, "issue-comment-send");
    let (_, command) = recorder.last();
    assert!(
        matches!(command, Command::Feedback(wire::Command::Comment { seq: 42, ref body, .. }) if body == "Pinned nextest in the template.")
    );
    assert!(rt.state.feedback.comment.text.is_empty());

    // A delayed merge reply must not replace an unrelated page.
    press(&mut rt, "issue-merge");
    press(&mut rt, "issue-merge-cancel");
    assert!(rt.find("issue-merge-into").is_none());
    press(&mut rt, "issue-merge");
    rt.click("issue-merge-into");
    rt.paste("#38");
    step(&mut rt);
    press(&mut rt, "issue-merge");
    let (merge, command) = recorder.last();
    assert!(matches!(
        command,
        Command::Feedback(wire::Command::Merge { seq: 42, into: 38 })
    ));
    press(&mut rt, "issue-back");
    press(&mut rt, "issue-40");
    let mut target = super::scenes::issue();
    target.summary.seq = 38;
    answer(
        &mut rt,
        merge,
        Reply::Feedback(wire::Reply::Issue(Box::new(target))),
    );
    assert_eq!(rt.state.feedback.viewing, Some(40));
    rt.update(|s, _| super::scenes::issue_page(s));
    step(&mut rt);

    // Make a task, on the Board of the project that hit it.
    press(&mut rt, "issue-make-task");
    let (_, command) = recorder.last();
    assert!(
        matches!(command, Command::Feedback(wire::Command::Task { seq: 42, ref project }) if project.as_str() == "p-ftll")
    );

    // A report's thread opens, leaving the screen.
    press(&mut rt, "issue-report-0-thread");
    assert!(!rt.state.feedback.open);
    assert_eq!(
        rt.state.selected.as_ref().map(ThreadId::as_str),
        Some("thr_45ae18c")
    );
}

#[test]
fn cleanup_actions_open_the_bound_decision_worker_and_fix_and_wait_for_the_setting() {
    let (mut rt, recorder) = runtime();
    rt.update(|s, _| super::scenes::activation(s));
    step(&mut rt);
    assert!(rt.find("issue-make-task").is_none());
    press(&mut rt, "issue-auto");
    let (request, sent) = recorder.last();
    assert!(
        matches!(sent, Command::Feedback(wire::Command::Cleanup { project, enabled: false }) if project.as_str() == "p-ftll")
    );
    assert!(
        rt.state
            .feedback
            .issue
            .as_ref()
            .unwrap()
            .summary
            .automatic_cleanup
    );
    answer(&mut rt, request, Reply::Accepted);
    let (get, cmd) = recorder.last();
    assert!(matches!(cmd, Command::Feedback(wire::Command::Get { seq: 42 })));
    let mut off = super::scenes::issue();
    off.summary.automatic_cleanup = false;
    answer(&mut rt, get, Reply::Feedback(wire::Reply::Issue(Box::new(off))));
    assert!(
        !rt.state
            .feedback
            .issue
            .as_ref()
            .unwrap()
            .summary
            .automatic_cleanup
    );
    rt.update(|s, _| {
        super::scenes::activation(s);
        crate::queue::scenes::pending_cleanup(s);
    });
    step(&mut rt);
    press(&mut rt, "issue-decision");
    assert_eq!(rt.state.queue.open.as_deref(), Some("cleanup:activate:1"));
    assert!(!rt.state.feedback.open);
    assert!(rt.find("decision-summary").is_some());
    press(&mut rt, "option-cleanup:activate:1-0-0");
    press(&mut rt, "submit-cleanup:activate:1");
    assert!(
        matches!(recorder.last().1, Command::Queue(ftll_protocol::queue::Command::Answer {
        entry, answer: ftll_protocol::queue::Answer::Text {text}
    }) if entry == "cleanup:activate:1" && text == "Activate cleanup")
    );

    let (mut rt, _) = runtime();
    rt.update(|s, _| super::scenes::fixing(s));
    step(&mut rt);
    press(&mut rt, "issue-worker");
    assert_eq!(
        rt.state.selected.as_ref().map(ThreadId::as_str),
        Some("thr_studio")
    );
    rt.update(|s, _| super::scenes::fixed(s));
    step(&mut rt);
    press(&mut rt, "issue-fix");
    assert_eq!(rt.take_url_requests(), ["https://example.org/team/app/pull/42"]);
}

#[test]
fn refresh_an_empty_fleet_and_follow_the_reported_task_to_its_own_board() {
    let (mut rt, recorder) = runtime();
    rt.update(|s: &mut State, _| super::scenes::issues_empty(s));
    step(&mut rt);
    press(&mut rt, "issues-refresh");
    assert!(matches!(
        recorder.last().1,
        Command::Feedback(wire::Command::List { .. })
    ));
    for (key, expected) in [("issue-open-task", Some(10_412)), ("issue-view-board", None)] {
        let (mut rt, _) = runtime();
        rt.update(|s: &mut State, _| {
            super::scenes::issue_assigned(s);
            let mut hub = crate::hub::scenes::hub();
            hub.enabled = false;
            hub.pm = None;
            crate::hub::scenes::with_hubs(s, vec![hub]);
        });
        step(&mut rt);
        press(&mut rt, key);
        assert!(!rt.state.feedback.open && rt.state.hub.board.shown);
        assert_eq!(rt.state.hub.board.project.as_ref().unwrap().as_str(), "p-ftll");
        assert_eq!(rt.state.hub.board.open, expected);
        assert!(rt.find("board").is_some());
        assert!(rt.find("hub-start-state").is_none());
    }
}
