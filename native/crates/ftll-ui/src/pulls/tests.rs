//! The Pull requests screen driven like a user on a headless runtime: filters and search, picking
//! one while an older reply is still out, the Files tab's diff, a review, and a merge that names
//! the head it was reviewed at and holds the page while it's on its way and until it's read again.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::pulls::{self, Act, Command as Pr, Filter, Method, Verdict};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Runtime};

use super::scenes;
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(RequestId, Command)>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        let id = RequestId(format!("r{}", sent.len() + 1));
        sent.push((id.clone(), command));
        id
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn pulls(&self) -> Vec<(RequestId, Pr)> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, c)| match c {
                Command::Pulls(pr) => Some((id.clone(), pr.clone())),
                _ => None,
            })
            .collect()
    }

    fn last(&self) -> (RequestId, Pr) {
        self.pulls().pop().expect("a pr command was sent")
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
    let mut rt = Runtime::new(state, view, (1440.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn type_into(rt: &mut Runtime<State>, key: &str, text: &str) {
    rt.click(key);
    rt.paste(text);
    rt.frame(1.0 / 60.0);
}

/// Whether the action `key` is on screen but held: dimmed, not focusable or pressable.
fn held(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting && !e.focusable)
}

fn answer(rt: &mut Runtime<State>, id: &RequestId, outcome: Result<Reply, RpcError>) {
    let update = match outcome {
        Ok(reply) => Update::Replied {
            request: id.clone(),
            reply,
        },
        Err(error) => Update::Failed {
            request: id.clone(),
            command: None,
            error,
        },
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(1.0 / 60.0);
}

fn page_of(number: u64) -> Reply {
    let mut view = scenes::page();
    view.row.number = number;
    view.row.title = format!("Pull request {number}");
    Reply::Pulls(pulls::Reply::View { view: Box::new(view) })
}

#[test]
fn retrying_a_failed_listing_waits_for_the_new_answer() {
    let (mut rt, recorder) = runtime(scenes::no_gh);
    press(&mut rt, "pulls-list-retry");
    assert!(rt.find("pulls-list-loading").is_some());
    assert!(rt.find("pulls-list-empty").is_none());
    let failed = |request| Update::Failed {
        request,
        command: None,
        error: RpcError::new(ErrorCode::Unreachable, "Offline"),
    };
    let pending = recorder.pulls();
    let [(id, Pr::List { .. })] = pending.as_slice() else {
        panic!("expected one pull request listing")
    };
    let pulls = failed(id.clone());
    assert!(crate::motion::ui_beat(&rt.state, &pulls));
    rt.update(|s, _| {
        s.pulls.kind = super::Kind::Issues;
        s.pulls.issues.list_error = Some("offline".into());
    });
    rt.frame(0.);
    press(&mut rt, "issues-list-retry");
    let issues = failed(rt.state.pulls.issues.listing.clone().unwrap());
    assert!(rt.find("issues-list-loading").is_some());
    assert!(!crate::motion::ui_beat(&rt.state, &pulls), "hidden pull requests");
    rt.update(move |s, tx| crate::motion::apply(s, issues, tx));
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    let fade = rt.presented("issues-list-error").unwrap().1;
    assert!(fade > 0. && fade < 1., "issue list error opacity {fade}");
}

#[test]
fn a_swarm_narrows_the_current_search_and_replaces_an_outstanding_list() {
    let (mut rt, recorder) = runtime(scenes::swarm);
    let list_top = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("pulls-list-scroll"))
            .unwrap()
            .rect[1]
    };
    let before = list_top(&rt);
    press(&mut rt, "pulls-swarm");
    assert!(rt.find("pulls-swarm-menu").is_some());
    assert_eq!(before, list_top(&rt));
    // A raised menu can still inherit the frame’s rounded clip. Its frost
    // must sample the list on the window target, outside that isolated layer.
    let mut depth = 0;
    let mut frosted = false;
    for instance in &rt.instances {
        use rune::render::Kind;
        match instance.kind() {
            Some(Kind::Layer) => depth += 1,
            Some(Kind::LayerEnd) => depth -= 1,
            Some(Kind::BackdropBlur) => {
                assert_eq!(depth, 0);
                frosted = true;
            }
            _ => {}
        }
    }
    assert!(frosted);
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.pulls.choose_swarm);
    assert!(recorder.pulls().is_empty());
    press(&mut rt, "pulls-swarm");
    press(&mut rt, "pulls-swarm-all");
    let (first, command) = recorder.last();
    assert!(matches!(command, Pr::List { captain: None, .. }));
    type_into(&mut rt, "pulls-search", "label:ui");
    press(&mut rt, "pulls-swarm");
    let id = crate::captains::scenes::ID;
    press(&mut rt, &format!("pulls-swarm-{id}"));
    assert!(
        matches!(recorder.last().1, Pr::List { captain: Some(ref c), ref query, .. }
        if c.as_str() == id && query == "label:ui")
    );
    answer(
        &mut rt,
        &first,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: scenes::rows(),
            me: None,
        })),
    );
    assert!(rt.state.pulls.rows.is_empty());
}

#[test]
fn filters_search_and_a_pick_drop_replies_a_newer_request_replaced() {
    let (mut rt, recorder) = runtime(scenes::list);
    press(&mut rt, "pulls-filter-Needs my review");
    let (first, command) = recorder.last();
    assert!(matches!(
        command,
        Pr::List {
            filter: Filter::ReviewRequested,
            ..
        }
    ));
    // A search before that list came back replaces it.
    type_into(&mut rt, "pulls-search", "label:perf");
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    let (second, command) = recorder.last();
    let Pr::List { query, filter, .. } = command else {
        panic!("a list")
    };
    assert_eq!((query.as_str(), filter), ("label:perf", Filter::ReviewRequested));
    answer(
        &mut rt,
        &first,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: Vec::new(),
            me: None,
        })),
    );
    assert!(!rt.state.pulls.listed, "the replaced list's answer is dropped");
    answer(
        &mut rt,
        &second,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: scenes::rows()[..2].to_vec(),
            me: Some("you".into()),
        })),
    );
    assert_eq!(rt.state.pulls.rows.len(), 2);

    // Picking #95, then #96 again before #95's page comes: only #96's page shows.
    press(&mut rt, "pull-95");
    let (late, _) = recorder.last();
    press(&mut rt, "pull-96");
    let (current, command) = recorder.last();
    assert!(matches!(command, Pr::View { number: 96, .. }));
    answer(&mut rt, &late, Ok(page_of(95)));
    answer(&mut rt, &current, Ok(page_of(96)));
    assert_eq!(rt.state.pulls.page.as_ref().unwrap().row.number, 96);

    // The Files tab reads the diff once for this head.
    press(&mut rt, "pulls-tab-Files");
    press(&mut rt, "pulls-tab-Conversation");
    press(&mut rt, "pulls-tab-Files");
    let diffs = recorder
        .pulls()
        .into_iter()
        .filter(|(_, c)| matches!(c, Pr::Diff { .. }))
        .count();
    assert_eq!(diffs, 1, "one diff while the first is on its way");
    press(&mut rt, "pulls-search-clear");
    assert!(
        matches!(recorder.last().1, Pr::List { query, filter: Filter::ReviewRequested, .. } if query.is_empty())
    );
}

#[test]
fn a_review_and_a_merge_hold_the_page_until_github_answers() {
    let (mut rt, recorder) = runtime(scenes::list);
    press(&mut rt, "pulls-unrequest-bo");
    let (remove, command) = recorder.last();
    assert!(matches!(command, Pr::Act {act: Act::Reviewers {remove, ..}, ..} if remove == ["bo"]));
    answer(
        &mut rt,
        &remove,
        Err(RpcError::new(ErrorCode::Conflict, "Already reviewed")),
    );
    // An empty comment never leaves.
    let before = recorder.pulls().len();
    press(&mut rt, "pulls-comment");
    assert_eq!(recorder.pulls().len(), before);
    assert!(rt.find("pulls-said").is_some(), "it says why");

    type_into(&mut rt, "pulls-reply", "Split the migration out, please.");
    press(&mut rt, "pulls-request-changes");
    let (review, command) = recorder.last();
    assert!(matches!(
        command,
        Pr::Act {
            number: 96,
            act: Act::Review {
                verdict: Verdict::RequestChanges,
                ..
            },
            ..
        }
    ));
    // While it's on its way the page's actions are held, so a second click can't send it twice.
    assert!(held(&rt, "pulls-approve") && held(&rt, "pulls-merge"));
    let sent = recorder.pulls().len();
    rt.state.pulls_say(Some(Verdict::Approve));
    assert_eq!(
        recorder.pulls().len(),
        sent,
        "nothing more goes while it's on its way"
    );
    answer(&mut rt, &review, Ok(Reply::Accepted));
    assert_eq!(
        rt.state.pulls.reply.text, "",
        "the field clears once GitHub took it"
    );
    let reread = recorder.pulls();
    assert!(matches!(reread[reread.len() - 2].1, Pr::View { number: 96, .. }));
    assert!(matches!(reread[reread.len() - 1].1, Pr::List { .. }));
    // Until the page is read again it may be stale (merged, say), so its actions stay held.
    assert!(held(&rt, "pulls-merge"));
    answer(
        &mut rt,
        &reread[reread.len() - 2].0,
        Ok(Reply::Pulls(pulls::Reply::View {
            view: Box::new(scenes::page()),
        })),
    );

    // The merge card: a method, and the head the page was read at.
    let close_x = rt.presented("pulls-close-pr").unwrap().0[0];
    press(&mut rt, "pulls-merge");
    for frame in 1..=30 {
        let x = rt.presented("pulls-close-pr").unwrap().0[0];
        assert!(
            (x - close_x).abs() < 0.5,
            "Close moved from {close_x} to {x} on frame {frame}"
        );
        rt.frame(1.0 / 60.0);
    }
    assert!(held(&rt, "pulls-merge"));
    assert_eq!(rt.presented("pulls-merge").unwrap().1, 0.0);
    press(&mut rt, "pulls-method-Rebase and merge");
    press(&mut rt, "pulls-merge-go");
    let (merge, command) = recorder.last();
    let Pr::Act {
        act: Act::Merge {
            method,
            head,
            delete_branch,
        },
        ..
    } = command
    else {
        panic!("a merge")
    };
    assert_eq!(method, Method::Rebase);
    assert_eq!(head, scenes::page().head_oid);
    assert!(delete_branch);
    // GitHub refuses it (the branch moved): the page says so, not the app's banner.
    answer(
        &mut rt,
        &merge,
        Err(RpcError::new(ErrorCode::Conflict, "Head branch was modified")),
    );
    assert_eq!(
        rt.state.pulls.act_error.as_deref(),
        Some("Head branch was modified")
    );
    assert!(rt.state.store.last_error.is_none());
    assert!(rt.state.pulls.merge.is_some(), "the card stays to try again");
}

// Issues (N3)
#[test]
fn an_issue_starts_a_linked_thread_and_closes_with_its_reason() {
    use ftll_protocol::issues::{Act, Command as Issue, Reason};
    let (mut rt, recorder) = runtime(scenes::issues);
    let issues_sent = |recorder: &Recorder| -> Vec<(RequestId, Issue)> {
        recorder
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, c)| match c {
                Command::Issues(i) => Some((id.clone(), i.clone())),
                _ => None,
            })
            .collect()
    };
    type_into(&mut rt, "issues-search", "label:perf");
    press(&mut rt, "issues-search-clear");
    assert!(matches!(issues_sent(&recorder).pop().unwrap().1, Issue::List { query, .. } if query.is_empty()));
    // The thread already on it is listed on its page and opens from there.
    assert!(rt.find("issues-thread-t-stream").is_some());

    press(&mut rt, "issues-close");
    press(&mut rt, "issues-close-not-planned");
    let (close, command) = issues_sent(&recorder).pop().unwrap();
    assert!(matches!(
        command,
        Issue::Act {
            number: 42,
            act: Act::Close {
                reason: Reason::NotPlanned
            },
            ..
        }
    ));
    // Held while it's on its way: no second close, no thread start.
    assert!(held(&rt, "issues-start") && held(&rt, "issues-close-done"));
    answer(&mut rt, &close, Ok(Reply::Accepted));
    // Still held, card and all, until the page is read again: it may be stale until then.
    assert!(rt.state.pulls.issues.closing && held(&rt, "issues-start"));
    let (reread, _) = issues_sent(&recorder)
        .into_iter()
        .rev()
        .find(|(_, c)| matches!(c, Issue::View { .. }))
        .expect("the page read again");
    let mut closed = scenes::issue_page();
    closed.row.state = ftll_protocol::issues::IssueState::NotPlanned;
    answer(
        &mut rt,
        &reread,
        Ok(Reply::Issues(ftll_protocol::issues::Reply::View {
            view: Box::new(closed),
        })),
    );
    assert!(
        !rt.state.pulls.issues.closing,
        "the card goes as the issue shows closed"
    );
    assert!(rt.find("issues-reopen").is_some());

    // Start a thread on an open issue: a new thread in the project, then its link, with the brief
    // in its composer.
    let (mut rt, recorder) = runtime(scenes::issues);
    press(&mut rt, "issues-start");
    let (create, command) = {
        let sent = recorder.sent.lock().unwrap();
        sent.last().cloned().unwrap()
    };
    let Command::ThreadCreate { title, .. } = command else {
        panic!("a thread.create, got {command:?}")
    };
    assert_eq!(
        title.as_deref(),
        Some("#42 The sidebar flickers when a swarm wakes")
    );
    // The button is held while it's made; the action itself refuses a second one too.
    assert!(held(&rt, "issues-start"));
    rt.update(|s, _| s.issues_start_thread());
    let creates = recorder
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, c)| matches!(c, Command::ThreadCreate { .. }))
        .count();
    assert_eq!(creates, 1, "a second press while it's made sends nothing");
    let mut made = rt.state.store.shell.threads[0].clone();
    made.id = "t-new".into();
    answer(&mut rt, &create, Ok(Reply::Thread { thread: made }));
    let (_, link) = issues_sent(&recorder).pop().unwrap();
    assert_eq!(
        link,
        Issue::Link {
            thread: "t-new".into(),
            number: Some(42)
        }
    );
    assert_eq!(rt.state.selected.as_ref().map(|t| t.as_str()), Some("t-new"));
    assert!(
        rt.state
            .composer
            .draft
            .text
            .starts_with("Work on issue #42: The sidebar flickers when a swarm wakes"),
        "{}",
        rt.state.composer.draft.text
    );
}

#[test]
fn a_saved_view_survives_relaunch_and_replaces_the_list_without_losing_a_review() {
    let (mut rt, _) = runtime(scenes::swarm);
    press(&mut rt, "pulls-filter-Mine");
    type_into(&mut rt, "pulls-search", "label:perf");
    press(&mut rt, "pulls-sort");
    press(&mut rt, "pulls-sort-Updated");
    press(&mut rt, "pulls-views");
    type_into(&mut rt, "pulls-view-name", "Performance");
    press(&mut rt, "pulls-view-save");
    let saved = rt.state.keys.remembered.write();
    let (mut rt, calls) = runtime(scenes::list);
    rt.update(move |s, _| s.remember(crate::keys::Remembered::parse(&saved)));
    type_into(&mut rt, "pulls-reply", "One more test");
    press(&mut rt, "pulls-views");
    press(&mut rt, "pulls-view-0");
    assert!(matches!(calls.last().1, Pr::List { filter: Filter::Mine, query, .. } if query == "label:perf"));
    assert_eq!(
        rt.state.pulls.captain.as_ref().unwrap().as_str(),
        crate::captains::scenes::ID
    );
    assert_eq!(rt.state.pulls.views.sort, super::saved::Sort::Updated);
    assert_eq!(rt.state.pulls.reply.text, "One more test");
    assert_eq!(rt.state.pulls.number, Some(96));
    press(&mut rt, "pulls-views");
    press(&mut rt, "pulls-edit-0");
    press(&mut rt, "pulls-view-delete");
    assert!(rt.state.keys.remembered.pull_views.is_empty());
}

#[test]
fn stack_navigation_discards_the_old_patch_and_line_comments_name_the_reviewed_head() {
    let (mut rt, calls) = runtime(scenes::stack);
    press(&mut rt, "pulls-tab-Files");
    let (old, _) = calls.last();
    press(&mut rt, "pulls-layer-95");
    let (new, _) = calls.last();
    answer(&mut rt, &new, Ok(page_of(95)));
    answer(
        &mut rt,
        &old,
        Ok(Reply::Pulls(pulls::Reply::Diff {
            files: vec![],
            cut: false,
        })),
    );
    assert!(rt.state.pulls.diff_of.is_none());
    assert!(matches!(calls.last().1, Pr::Diff { number: 95, .. }));
    let (mut rt, calls) = runtime(scenes::inline);
    assert!(rt.find("pulls-note-7").is_some());
    type_into(&mut rt, "pulls-inline-body", "How is this indexed?");
    press(&mut rt, "pulls-inline-post");
    let (id, cmd) = calls.last();
    assert!(
        matches!(cmd,Pr::Act{number:96,act:Act::LineComment{ref head,ref path,line:11,side:pulls::Side::Right,ref body,..},..}
        if head==&scenes::page().head_oid && path.ends_with("overview.rs") && body=="How is this indexed?")
    );
    answer(&mut rt, &id, Ok(Reply::Accepted));
    assert!(rt.state.pulls.line.range.is_none());
    let (mut rt, calls) = runtime(scenes::inline);
    press(&mut rt, "pulls-inline-cancel");
    press(&mut rt, "pulls-reply-7");
    type_into(&mut rt, "pulls-inline-body", "Yes, in the same transaction.");
    press(&mut rt, "pulls-inline-post");
    assert!(
        matches!(calls.last().1,Pr::Act{number:96,act:Act::LineReply{parent:7,body},..} if body.starts_with("Yes,"))
    );
}

#[test]
fn the_guide_opens_the_reviewed_file_and_drops_a_late_rewrite() {
    let (mut rt, calls) = runtime(scenes::tour);
    press(&mut rt, "pulls-guide-write");
    let (request, command) = calls.last();
    assert!(
        matches!(command,Pr::Guide{number:96,head,thread,..} if head==scenes::page().head_oid && thread.0=="t-sqlite")
    );
    assert!(held(&rt, "pulls-guide-write"));
    answer(&mut rt, &request, Ok(scenes::written()));
    assert!(rt.find("pulls-guide-note").is_some());
    let controls = |rt: &Runtime<State>| {
        ["pulls-guide-back", "pulls-guide-next"].map(|key| rt.presented(key).unwrap().0)
    };
    rt.settle_all();
    let before = controls(&rt);
    press(&mut rt, "pulls-guide-mark");
    press(&mut rt, "pulls-guide-next");
    rt.settle_all();
    assert_eq!(before, controls(&rt));
    assert!(rt.find("pulls-guide-note").is_none());
    press(&mut rt, "pulls-guide-open");
    assert_eq!(rt.state.pulls.tab, super::Tab::Files);
    assert_eq!(rt.state.pulls.diff.selection().unwrap().file, 1);
    assert!(
        rt.state
            .pulls
            .diff
            .selected_text()
            .unwrap()
            .contains("update_totals")
    );
    press(&mut rt, "pulls-tab-Guide");
    press(&mut rt, "pulls-guide-back");
    press(&mut rt, "pulls-guide-write");
    let (late, _) = calls.last();
    press(&mut rt, "pull-95");
    answer(&mut rt, &late, Ok(scenes::written()));
    assert!(rt.find("pulls-guide-note").is_none());
    assert!(rt.state.pulls.guide.writing.is_none());
}

#[test]
fn empty_github_lists_switch_to_closed_and_clear_a_search_without_losing_the_other_list() {
    use crate::scenes::states;
    use ftll_protocol::issues::{self, Command as Issue};
    use rune::{Key, KeyEvent, Mods};

    let (mut rt, recorder) = runtime(states::pulls_loading);
    let empty = || {
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: vec![],
            me: None,
        }))
    };
    let search = |rt: &mut Runtime<State>, query: &str| {
        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        });
        rt.frame(1. / 60.);
        rt.paste(query);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1. / 60.);
    };
    assert!(rt.find("pulls-list-loading").is_some());
    assert!(rt.find("pulls-view-closed").is_none());
    answer(&mut rt, &"pull-list".into(), empty());
    press(&mut rt, "pulls-view-closed");
    let (first, closed) = recorder.last();
    assert!(matches!(closed, Pr::List { filter: Filter::Closed, query, .. } if query.is_empty()));
    search(&mut rt, "author:lee label:desktop");
    let (filtered, command) = recorder.last();
    assert!(
        matches!(command, Pr::List { filter: Filter::Closed, query, .. } if query == "author:lee label:desktop")
    );
    answer(&mut rt, &first, empty());
    assert!(rt.find("pulls-list-loading").is_some());
    assert!(rt.find("pulls-no-matches").is_none());
    answer(&mut rt, &filtered, empty());
    assert!(rt.find("pulls-no-matches").is_some());

    press(&mut rt, "pulls-kind-Issues");
    let issues = || recorder.sent.lock().unwrap().last().unwrap().clone();
    let no_issues = || {
        Ok(Reply::Issues(issues::Reply::List {
            rows: vec![],
            me: None,
        }))
    };
    answer(&mut rt, &issues().0, no_issues());
    press(&mut rt, "issues-view-closed");
    let (closed, request) = issues();
    assert!(matches!(
        request,
        Command::Issues(Issue::List {
            filter: issues::Filter::Closed,
            ..
        })
    ));
    answer(&mut rt, &closed, no_issues());
    search(&mut rt, "label:mobile");
    let (query, request) = issues();
    assert!(
        matches!(request, Command::Issues(Issue::List { filter: issues::Filter::Closed, query, .. }) if query == "label:mobile")
    );
    answer(&mut rt, &query, no_issues());
    assert!(rt.find("issues-no-matches").is_some());
    press(&mut rt, "issues-clear-filters");
    let (cleared, request) = issues();
    assert!(
        matches!(request, Command::Issues(Issue::List { filter: issues::Filter::Open, query, .. }) if query.is_empty())
    );
    answer(&mut rt, &cleared, no_issues());
    assert!(rt.find("issues-view-closed").is_some());

    press(&mut rt, "pulls-kind-Pull requests");
    press(&mut rt, "pulls-clear-filters");
    let (clear, command) = recorder.last();
    assert!(
        matches!(command, Pr::List { filter: Filter::Open, query, captain: None, .. } if query.is_empty())
    );
    answer(
        &mut rt,
        &clear,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: scenes::rows(),
            me: None,
        })),
    );
    assert!(rt.find("pull-96").is_some());
    assert!(rt.find("pulls-no-matches").is_none());
}

#[test]
fn a_github_merge_rechecks_the_reviewed_branch_and_sends_the_confirmed_method_once() {
    use ftll_protocol::git::{PrChecks, PrReview};
    for change in ["approval", "checks", "base", "head", "cancel", "unchanged"] {
        let (mut rt, recorder) = runtime(scenes::github_approved);
        let mut view = rt.state.pulls.page.clone().unwrap();
        let reviewed = view.head_oid.clone();
        press(&mut rt, "pulls-merge");
        press(&mut rt, "pulls-method-Rebase and merge");
        press(&mut rt, "pulls-merge-go");
        let (read, command) = recorder.last();
        assert!(matches!(command, Pr::View { number: 96, .. }));
        match change {
            "approval" => view.row.review = PrReview::ChangesRequested,
            "checks" => view.row.checks = PrChecks::Pending,
            "base" => view.row.base = "release".into(),
            "head" => view.head_oid = "d".repeat(40),
            "cancel" => press(&mut rt, "pulls-back"),
            _ => {}
        }
        answer(&mut rt, &read, Ok(Reply::Pulls(pulls::Reply::View { view })));
        let actions: Vec<_> = recorder
            .pulls()
            .into_iter()
            .filter_map(|(_, c)| match c {
                Pr::Act { act, .. } => Some(act),
                _ => None,
            })
            .collect();
        if change == "unchanged" {
            assert_eq!(
                actions,
                vec![Act::Merge {
                    method: Method::Rebase,
                    head: reviewed,
                    delete_branch: true
                }]
            );
        } else {
            assert!(actions.is_empty(), "{change} changed during confirmation");
            assert!(rt.state.pulls.merge.is_none());
        }
    }
}

#[test]
fn github_detail_keeps_the_project_and_draft_while_moving_between_tabs() {
    let (mut rt, recorder) = runtime(scenes::github_tour);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert!(rt.find("pulls-guide-forward").is_none());
    press(&mut rt, "pulls-guide-back");
    press(&mut rt, "pulls-guide-forward");
    press(&mut rt, "pulls-guide-open");
    assert_eq!(rt.state.pulls.tab, super::Tab::Files);
    press(&mut rt, "pulls-tab-Guide");
    press(&mut rt, "pulls-guide-exit");
    assert!(rt.find("pulls-merge").is_none());
    press(&mut rt, "pulls-work");
    assert!(rt.find("work-on-pr-field").is_some());
    assert!(recorder.sent.lock().unwrap().iter().any(|(_,c)|matches!(c,Command::GitPrResolve{project,pr} if project.as_str()==scenes::PROJECT && pr=="96")));
    press(&mut rt, "work-on-pr-cancel");
    press(&mut rt, "pulls-add-comment");
    type_into(&mut rt, "pulls-reply", "Please split the migration.");
    press(&mut rt, "pulls-tab-Checks");
    press(&mut rt, "pulls-tab-Conversation");
    assert_eq!(rt.state.pulls.reply.text, "Please split the migration.");
    press(&mut rt, "pulls-review");
    press(&mut rt, "pulls-request-changes");
    press(&mut rt, "pulls-submit-review");
    assert!(matches!(recorder.last().1, Pr::View { number: 96, .. }));
    answer(&mut rt, &recorder.last().0, Ok(page_of(96)));
    assert!(
        matches!(recorder.last().1,Pr::Act{number:96,act:Act::Review{verdict:Verdict::RequestChanges,body,head},..} if head == scenes::page().head_oid && body=="Please split the migration.")
    );
    let review = recorder.last().0;
    press(&mut rt, "pulls-submit-review");
    assert_eq!(recorder.last().0, review);
    answer(&mut rt, &review, Ok(Reply::Accepted));
    press(&mut rt, "pulls-back");
    assert!(rt.find("pull-96").is_some());
}

#[test]
fn a_review_belongs_to_one_revision_and_cancel_never_sends_it() {
    use rune_kit::diff::DiffMode;
    let (mut rt, recorder) = runtime(scenes::github_files);
    press(&mut rt, "pulls-mode-Split");
    assert_eq!(rt.state.pulls.diff.mode(), DiffMode::Split);
    press(&mut rt, "pulls-mode-Unified");
    assert_eq!(rt.state.pulls.diff.mode(), DiffMode::Unified);
    press(&mut rt, "pulls-files-pick");
    press(&mut rt, "pulls-file-1");
    assert!(!rt.state.pulls.diff.collapsed(1));
    press(&mut rt, "pulls-mark-viewed");
    assert!(rt.state.pulls.guide.seen.contains(&1));
    press(&mut rt, "pulls-tab-Guide");
    press(&mut rt, "pulls-guide-next");
    press(&mut rt, "pulls-guide-mark");
    assert!(rt.state.pulls.guide.seen.is_empty());
    press(&mut rt, "pulls-guide-open");
    press(&mut rt, "pulls-review");
    press(&mut rt, "pulls-submit-review");
    assert!(rt.find("pulls-review-error").is_some());
    press(&mut rt, "pulls-request-changes");
    type_into(&mut rt, "pulls-review-body", "  ");
    press(&mut rt, "pulls-submit-review");
    assert!(rt.find("pulls-review-error").is_some());
    type_into(&mut rt, "pulls-review-body", "Review this");
    press(&mut rt, "pulls-review-cancel");
    assert!(rt.state.pulls.review.is_none());
    assert!(recorder.pulls().is_empty());
    press(&mut rt, "pulls-review");
    press(&mut rt, "pulls-approve");
    press(&mut rt, "pulls-submit-review");
    assert!(matches!(recorder.last().1, Pr::View { number: 96, .. }));
    answer(&mut rt, &recorder.last().0, Ok(page_of(96)));
    let (id, command) = recorder.last();
    assert!(
        matches!(command,Pr::Act{act:Act::Review{verdict:Verdict::Approve,body,head},..} if head == scenes::page().head_oid && body.is_empty())
    );
    answer(
        &mut rt,
        &id,
        Err(RpcError::new(ErrorCode::Unreachable, "Offline")),
    );
    assert_eq!(rt.state.pulls.review.as_ref().unwrap().verdict, Verdict::Approve);
    press(&mut rt, "pulls-review-close");
    press(&mut rt, "pulls-mark-viewed");
    press(&mut rt, "pulls-review");
    press(&mut rt, "pulls-approve");
    press(&mut rt, "pulls-submit-review");
    assert!(matches!(recorder.last().1, Pr::View { number: 96, .. }));
    let mut page = scenes::page();
    page.head_oid = "b".repeat(40);
    page.me = page.row.author.clone();
    answer(
        &mut rt,
        &recorder.last().0,
        Ok(Reply::Pulls(pulls::Reply::View { view: Box::new(page) })),
    );
    assert_eq!(
        recorder
            .pulls()
            .iter()
            .filter(|(_, cmd)| matches!(cmd, Pr::Act { .. }))
            .count(),
        1
    );
    assert!(rt.state.pulls.guide.seen.is_empty());
    assert!(rt.state.pulls.review.is_none());
    assert_eq!(
        rt.state.pulls.act_error.as_deref(),
        Some("New commits since you reviewed. Review again.")
    );
    press(&mut rt, "pulls-tab-Conversation");
    press(&mut rt, "pulls-review");
    assert!(rt.find("pulls-approve").is_none());
    assert!(rt.find("pulls-request-changes").is_none());
}

#[test]
fn an_existing_checkout_must_match_the_pr_and_link_before_the_first_message() {
    use ftll_protocol::git::{WorkspaceChoice, WorktreeInfo};
    for linked in [false, true] {
        let (mut rt, recorder) = runtime(scenes::github_changes);
        press(&mut rt, "pulls-work");
        let pending = recorder.sent.lock().unwrap().clone();
        let page = scenes::page();
        let mut replies = 0;
        for (id, cmd) in pending {
            let reply = match cmd {
                Command::GitPrResolve { .. } => Reply::PullRequest {
                    pr: ftll_protocol::git::PrInfo {
                        number: 96,
                        state: page.row.state,
                        head: page.row.head.clone(),
                        title: page.row.title.clone(),
                        ..Default::default()
                    },
                },
                Command::GitWorktrees { .. } => Reply::Worktrees {
                    worktrees: ["old", "current"]
                        .map(|path| WorktreeInfo {
                            path: path.into(),
                            branch: Some(page.row.head.clone()),
                            head: Some(if path == "old" {
                                "a".repeat(40)
                            } else {
                                page.head_oid.clone()
                            }),
                            main: false,
                            ours: true,
                        })
                        .to_vec(),
                },
                _ => continue,
            };
            answer(&mut rt, &id, Ok(reply));
            replies += 1;
        }
        assert_eq!(replies, 2);
        press(&mut rt, "work-choose-tree");
        assert!(rt.find("work-tree-1").is_none());
        press(&mut rt, "work-tree-0");
        press(&mut rt, "work-on-pr-make");
        assert!(rt.find("work-error").is_some());
        type_into(&mut rt, "work-on-pr-field", "Check rollbacks.");
        press(&mut rt, "work-on-pr-make");
        press(&mut rt, "work-on-pr-make");
        let makes: Vec<_> = recorder
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, c)| match c {
                Command::ThreadCreate { workspace, .. } => Some((id.clone(), workspace.clone())),
                _ => None,
            })
            .collect();
        let [(make, WorkspaceChoice::Worktree { path })] = makes.as_slice() else {
            panic!("{makes:?}")
        };
        assert_eq!(path, "current");
        let mut thread = rt.state.store.shell.threads[0].clone();
        thread.id = "pr-work".into();
        thread.pr = None;
        answer(&mut rt, make, Ok(Reply::Thread { thread }));
        let sent = || {
            recorder
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(_, c)| match c {
                    Command::MessageSend { thread, text, .. } => Some((thread.clone(), text.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(sent().is_empty());
        let link = recorder
            .sent
            .lock()
            .unwrap()
            .iter()
            .find_map(|(id, c)| match c {
                Command::GitPrLink { thread, pr } if thread.as_str() == "pr-work" && pr == "96" => {
                    Some(id.clone())
                }
                _ => None,
            })
            .unwrap();
        if linked {
            answer(&mut rt, &link, Ok(Reply::Accepted));
            assert_eq!(sent(), vec![("pr-work".into(), "Check rollbacks.".into())]);
        } else {
            answer(
                &mut rt,
                &link,
                Err(RpcError::new(ErrorCode::Unreachable, "Offline")),
            );
            assert!(sent().is_empty());
            assert_eq!(rt.state.composer.draft.text, "Check rollbacks.");
        }
    }
}

#[test]
fn the_browser_fetches_details_on_demand_and_keeps_the_management_view() {
    let (mut rt, recorder) = runtime(scenes::github_browser);
    press(&mut rt, "pulls-filter-Saved");
    assert!(rt.find("pulls-view-name").is_some());
    press(&mut rt, "pulls-filter-Closed");
    let (id, command) = recorder.last();
    assert!(matches!(
        command,
        Pr::List {
            filter: Filter::Closed,
            ..
        }
    ));
    let mut merged = scenes::rows().remove(0);
    merged.number = 91;
    merged.state = ftll_protocol::git::PrState::Merged;
    answer(
        &mut rt,
        &id,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: vec![merged],
            me: None,
        })),
    );
    assert_eq!(recorder.last().0, id);
    press(&mut rt, "pull-91");
    let (id, command) = recorder.last();
    assert!(matches!(command, Pr::View { number: 91, .. }));
    answer(&mut rt, &id, Ok(page_of(91)));
    press(&mut rt, "pulls-back");
    press(&mut rt, "pulls-layout");
    assert!(rt.find("pulls-list-scroll").is_some());
    press(&mut rt, "pulls-layout");
    assert!(rt.find("pulls-browser").is_some());
    press(&mut rt, "pulls-views");
    press(&mut rt, "pulls-views");
    press(&mut rt, "pulls-filter-Needs my review");
    assert!(matches!(
        recorder.last().1,
        Pr::List {
            filter: Filter::ReviewRequested,
            ..
        }
    ));
}

#[test]
fn github_saves_the_swarm_by_id_and_only_sends_search_terms_to_github() {
    let (mut rt, calls) = runtime(scenes::github_browser);
    let submit = |rt: &mut Runtime<State>| {
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: Default::default(),
        });
        rt.frame(1. / 60.);
    };
    type_into(&mut rt, "pulls-search", r#"label:"test swarm:word" swarm:parity"#);
    submit(&mut rt);
    let (sent, command) = calls.last();
    assert!(
        matches!(command, Pr::List { captain:Some(id), query,.. } if id.as_str() == crate::captains::scenes::ID && query == r#"label:"test swarm:word""#)
    );
    answer(
        &mut rt,
        &sent,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: scenes::rows(),
            me: None,
        })),
    );
    press(&mut rt, "pulls-views");
    type_into(&mut rt, "pulls-view-name", "Test PRs");
    press(&mut rt, "pulls-view-save");
    let saved = rt.state.keys.remembered.write();
    let (mut rt, calls) = runtime(scenes::github_browser);
    rt.update(move |s, _| {
        s.store.hubs.captains[0].name = "Rust upgrades".into();
        s.remember(crate::keys::Remembered::parse(&saved));
    });
    press(&mut rt, "pulls-filter-Saved");
    assert_eq!(
        rt.state.pulls.query.text,
        r#"swarm:rust-upgrades label:"test swarm:word""#
    );
    let (pending, command) = calls.last();
    assert!(
        matches!(command, Pr::List { captain:Some(id), query,.. } if id.as_str() == crate::captains::scenes::ID && query == r#"label:"test swarm:word""#)
    );
    assert!(rt.state.pulls.views.applied);
    press(&mut rt, "pulls-search-clear");
    assert!(matches!(calls.last().1, Pr::List { captain:None, query,.. } if query.is_empty()));
    assert!(!rt.state.pulls.views.applied);
    let count = calls.pulls().len();
    type_into(&mut rt, "pulls-search", "swarm:missing");
    submit(&mut rt);
    answer(
        &mut rt,
        &pending,
        Ok(Reply::Pulls(pulls::Reply::List {
            rows: scenes::rows(),
            me: None,
        })),
    );
    assert!(rt.find("pulls-list-error").is_some());
    assert!(rt.state.pulls.rows.is_empty());
    assert_eq!(calls.pulls().len(), count);
    rt.update(|s, _| {
        let mut other = s.store.hubs.captains[0].clone();
        other.id = "other".into();
        s.store.hubs.captains.push(other);
    });
    press(&mut rt, "pulls-search-clear");
    let count = calls.pulls().len();
    type_into(&mut rt, "pulls-search", "swarm:rust-upgrades");
    submit(&mut rt);
    assert!(rt.find("pulls-list-error").is_some());
    assert_eq!(calls.pulls().len(), count);
    press(&mut rt, "pulls-swarm");
    press(&mut rt, &format!("pulls-swarm-{}", crate::captains::scenes::ID));
    assert_eq!(
        rt.state.pulls.query.text,
        format!("swarm:#{}", crate::captains::scenes::ID)
    );
    assert!(
        matches!(calls.last().1, Pr::List { captain:Some(id), query,.. } if id.as_str() == crate::captains::scenes::ID && query.is_empty())
    );
}
