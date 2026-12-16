//! Scripts, clones, restores and review comments driven like a user on a headless runtime, with
//! a recorder standing in for the commander.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::git::FileChange;
use ftll_protocol::repo::{
    self, CloneJob, CloneStage, CloneState, RestoreFile, RestorePlan, Restored, ScriptRun, Why,
};
use ftll_protocol::terminal::{Status, TerminalId};
use ftll_protocol::{Command, ErrorCode, ProjectTrust, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Runtime};
use rune_kit::diff::{LineRange, LineRef, Side};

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
    fn last(&self, pick: impl Fn(&Command) -> bool) -> (RequestId, Command) {
        let sent = self.sent.lock().unwrap();
        sent.iter()
            .rev()
            .find(|(_, c)| pick(c))
            .cloned()
            .expect("a matching command was sent")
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

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    step(rt);
}

fn answer(rt: &mut Runtime<State>, request: &RequestId, outcome: Result<Reply, RpcError>) {
    let update = match outcome {
        Ok(reply) => Update::Replied {
            request: request.clone(),
            reply,
        },
        Err(error) => Update::Failed {
            request: request.clone(),
            command: None,
            error,
        },
    };
    rt.update(move |s, _| s.apply(update));
    step(rt);
}

fn is_repo(c: &Command, f: impl Fn(&repo::Command) -> bool) -> bool {
    matches!(c, Command::Repo(r) if f(r))
}

/// A script runs from the menu, its ports show as links and in the bar, and Stop ends it. Run on
/// a project not yet trusted brings up the trust card, which runs it once the user trusts it.
#[test]
fn the_scripts_menu_runs_a_script_shows_its_port_and_stops_it() {
    let (mut rt, sent) = runtime(|s| {
        super::scenes::menu(s);
        s.close_scripts_menu();
    });
    press(&mut rt, super::view::CONTROL);
    assert!(rt.find("scripts-menu").is_some());
    press(&mut rt, "script-run-dev");
    let (first, command) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::ScriptsRun { .. })));
    // The project isn't trusted: the card asks, and the run goes again once it's answered.
    let untrusted = Update::Failed {
        request: first,
        command: Some(command.clone()),
        error: RpcError::new(
            ErrorCode::Untrusted,
            "This repository's ftll.json runs scripts on this machine",
        ),
    };
    rt.update(move |s, _| s.apply(untrusted));
    step(&mut rt);
    assert!(rt.find("trust-card").is_some(), "the trust card asks");
    press(&mut rt, "trust-yes");
    let (trusting, trust) = sent.last(|c| matches!(c, Command::ProjectTrustSet { .. }));
    assert!(matches!(
        trust,
        Command::ProjectTrustSet {
            trust: ProjectTrust::Trusted,
            ..
        }
    ));
    answer(&mut rt, &trusting, Ok(Reply::Accepted));
    let (second, again) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::ScriptsRun { .. })));
    assert_eq!(again, command, "the same run, sent again");

    let run = ScriptRun {
        script: "dev".into(),
        name: "Dev".into(),
        terminal: TerminalId::parse("script-dev").unwrap(),
        status: Status::Running,
        ports: vec![5173],
        preview_url: Some("http://localhost:5173".into()),
        why: Why::User,
        started_at: 1,
    };
    answer(&mut rt, &second, Ok(Reply::Repo(repo::Reply::ScriptRun { run })));
    // The bar says where it listens; its menu has the link.
    assert_eq!(rt.state.scripts_bar().unwrap().port, Some(5173));
    press(&mut rt, super::view::CONTROL);
    assert!(rt.find("script-port-dev-5173").is_some(), "the port is a link");
    assert!(
        rt.find("script-preview-dev").is_none(),
        "a preview at that port is the same link"
    );
    press(&mut rt, "script-port-dev-5173");
    assert_eq!(rt.take_url_requests(), ["http://localhost:5173"]);

    press(&mut rt, "script-stop-dev");
    let (_, stop) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::ScriptsStop { .. })));
    assert_eq!(
        stop,
        Command::Repo(repo::Command::ScriptsStop {
            thread: "t-stream".into(),
            script: "dev".into()
        })
    );
}

#[test]
fn a_migrated_folder_needs_git_before_it_can_start_a_thread() {
    let (mut rt, sent) = runtime(super::scenes::folder);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("ftll · Not a git repo"))
    );
    press(&mut rt, "init-cancel");
    press(&mut rt, "new-thread-p-ftll");
    assert!(rt.find("init-dialog").is_some());
    assert!(rt.state.opening().is_none());
    rt.update(|s, _| s.scripts.init.as_mut().unwrap().remote = rune::TextEdit::new("bad"));
    step(&mut rt);
    press(&mut rt, "init-go");
    assert!(rt.find("init-error").is_some());
    rt.update(|s, _| s.scripts.init.as_mut().unwrap().remote = rune::TextEdit::new("acme/site"));
    step(&mut rt);
    press(&mut rt, "init-go");
    let init = |c: &Command| is_repo(c, |r| matches!(r, repo::Command::GitInit { .. }));
    let (request, command) = sent.last(init);
    assert_eq!(
        command,
        Command::Repo(repo::Command::GitInit {
            project: "p-ftll".into(),
            remote: Some("https://github.com/acme/site.git".into()),
        })
    );
    press(&mut rt, "init-go");
    assert_eq!(sent.last(init).0, request, "one init in flight");
    answer(
        &mut rt,
        &request,
        Err(RpcError::new(ErrorCode::BadRequest, "read only")),
    );
    assert!(rt.find("init-error").is_some());
    press(&mut rt, "init-cancel");
    press(&mut rt, "new-thread-p-ftll");
    press(&mut rt, "init-go");
    let (second, command) = sent.last(init);
    assert!(matches!(
        command,
        Command::Repo(repo::Command::GitInit { remote: None, .. })
    ));
    answer(&mut rt, &request, Ok(Reply::Accepted));
    assert!(rt.find("init-dialog").is_some());
    answer(&mut rt, &second, Ok(Reply::Accepted));
    assert!(rt.find("init-dialog").is_none());
    assert_eq!(
        rt.state.store.shell.projects[0].git,
        Some(false),
        "wait for the shell"
    );
}

/// Add a repo (G1): picked from the commander's GitHub list, added by its address through the
/// commander, and gone once it is a project. A clone already running is followed and stopped.
#[test]
fn a_repo_is_picked_added_through_the_commander_and_a_running_clone_followed() {
    use ftll_protocol::placement;
    use ftll_protocol::repos::{self, GitHubBudget};
    let (mut rt, sent) = runtime(crate::composer::scenes::idle);
    rt.update(|s, _| super::scenes::fleet(s));
    step(&mut rt);
    press(&mut rt, "add-project");
    let (asked, _) = sent.last(|c| matches!(c, Command::Placement(placement::Command::GitHubRepos)));
    let repos = vec![repo::HostRepo {
        description: String::new(),
        name: "octocat/Hello-World".into(),
        url: "https://github.com/octocat/Hello-World".into(),
        private: false,
        default_branch: Some("trunk".into()),
        updated_at: Some(rt.state.sidebar.now()),
    }];
    answer(
        &mut rt,
        &asked,
        Ok(Reply::Repos(repos::Reply::GitHub {
            repos,
            budget: GitHubBudget::default(),
            why: None,
        })),
    );
    press(&mut rt, "clone-machine-devbox");
    press(&mut rt, "clone-url");
    rt.paste("other/repo");
    step(&mut rt);
    assert!(rt.find("clone-preview").is_some());
    press(&mut rt, "clone-github");
    assert!(rt.find("clone-url").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Public · updated just now"))
    );
    press(&mut rt, "clone-query");
    rt.paste("hello");
    step(&mut rt);
    press(&mut rt, "clone-repo-octocat/Hello-World");
    press(&mut rt, "clone-paste");
    assert_eq!(
        rt.state.scripts.clone.as_ref().unwrap().address(),
        Some("other/repo")
    );
    press(&mut rt, "clone-github");
    press(&mut rt, "clone-query");
    rt.paste("missing");
    step(&mut rt);
    assert!(rt.find("clone-repo-octocat/Hello-World").is_none());
    // Return in the query cannot submit the now-hidden repository.
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    step(&mut rt);
    assert!(rt.state.scripts.clone.as_ref().unwrap().starting.is_none());
    rt.update(|s, _| s.scripts.clone.as_mut().unwrap().query = rune::TextEdit::default());
    step(&mut rt);
    press(&mut rt, "clone-repo-octocat/Hello-World");
    press(&mut rt, "clone-go");
    let (added, add) = sent.last(|c| matches!(c, Command::Placement(placement::Command::RepoAdd { .. })));
    assert_eq!(
        add,
        Command::Placement(placement::Command::RepoAdd {
            destination: None,
            url: "https://github.com/octocat/Hello-World".into(),
            machine: Some("devbox".into()),
        })
    );
    // A second press while the commander works can't add it twice.
    press(&mut rt, "clone-go");
    let adds = |sent: &Recorder| {
        sent.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, c)| matches!(c, Command::Placement(placement::Command::RepoAdd { .. })))
            .count()
    };
    assert_eq!(adds(&sent), 1);
    let mut project = rt.state.store.shell.projects[0].clone();
    project.repo = ftll_protocol::repos::RepoKey::parse("https://github.com/octocat/Hello-World");
    answer(&mut rt, &added, Ok(Reply::Project { project }));
    assert!(rt.state.scripts.clone.is_none(), "added, the sheet closes");
    assert_eq!(
        rt.state.transcript.toast.as_deref(),
        Some("Added octocat/hello-world")
    );

    // A clone the app found running: followed through progress, then stopped.
    let mut job = CloneJob {
        id: "clone-1".into(),
        machine: Some("studio".into()),
        url: "https://github.com/octocat/Hello-World".into(),
        path: "/Users/you/Developer/Hello-World".into(),
        stage: CloneStage::Receiving,
        percent: Some(64),
        ..CloneJob::default()
    };
    rt.update({
        let job = job.clone();
        move |s, _| s.scripts.clones = vec![job]
    });
    rt.update(|s, _| s.follow_clone("clone-1".into()));
    step(&mut rt);
    assert!(rt.find("clone-progress").is_some());
    assert!(rt.state.live(), "the open clone moves over an idle thread");
    press(&mut rt, "clone-hide");
    assert!(!rt.state.live(), "the background job needs no animation");
    rt.update(|s, _| s.follow_clone("clone-1".into()));
    step(&mut rt);
    press(&mut rt, "clone-stop");
    let (_, cancel) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::CloneCancel { .. })));
    assert_eq!(
        cancel,
        Command::Repo(repo::Command::CloneCancel {
            job: "clone-1".into(),
            machine: Some("studio".into())
        })
    );
    job.state = CloneState::Cancelled;
    rt.update(move |s, _| s.scripts.clones = vec![job]);
    step(&mut rt);
    assert!(!rt.state.live(), "a stopped clone needs no animation");
    press(&mut rt, "clone-close");
    assert!(rt.state.scripts.clone.is_none());
}

#[test]
fn clone_into_keeps_the_picker_choice_and_cancels_on_the_selected_machine() {
    use ftll_protocol::placement::{CloneDestination, Command as Place};
    let (mut rt, sent) = runtime(super::scenes::clone_github);
    let selected = rt
        .state
        .scripts
        .clone
        .as_ref()
        .unwrap()
        .address()
        .unwrap()
        .to_owned();
    press(&mut rt, "clone-into");
    assert_eq!(rt.state.scripts.clone.as_ref().unwrap().url.text, selected);
    press(&mut rt, "clone-machine-choice");
    press(&mut rt, "checkout-on-devbox");
    press(&mut rt, "checkout-path");
    rt.paste("relative");
    step(&mut rt);
    press(&mut rt, "checkout-go");
    assert!(rt.find("clone-error").is_some());
    assert!(rt.state.scripts.clone.as_ref().unwrap().starting.is_none());
    rt.update(|s, _| {
        s.scripts.clone.as_mut().unwrap().destination = Some(rune::TextEdit::new("~/Work/Local name"))
    });
    step(&mut rt);
    press(&mut rt, "checkout-go");
    let (id, command) = sent.last(|c| matches!(c, Command::Placement(Place::RepoAdd { .. })));
    assert_eq!(
        command,
        Command::Placement(Place::RepoAdd {
            url: selected.clone(),
            machine: Some("devbox".into()),
            destination: Some(CloneDestination {
                parent: Some("~/Work".into()),
                folder: Some("Local name".into())
            }),
        })
    );
    let mut job = CloneJob {
        id: "clone-local".into(),
        machine: Some("devbox".into()),
        url: selected,
        ..Default::default()
    };
    answer(
        &mut rt,
        &id,
        Ok(Reply::Repo(repo::Reply::Clone { job: job.clone() })),
    );
    assert!(rt.find("clone-progress").is_some());
    press(&mut rt, "clone-hide");
    press(&mut rt, "add-project");
    press(&mut rt, "clone-show");
    press(&mut rt, "clone-stop");
    let (cancel, command) = sent.last(|c| is_repo(c, |c| matches!(c, repo::Command::CloneCancel { .. })));
    assert_eq!(
        command,
        Command::Repo(repo::Command::CloneCancel {
            job: job.id.clone(),
            machine: job.machine.clone()
        })
    );
    let (stale, _) = sent.last(|c| is_repo(c, |c| matches!(c, repo::Command::CloneList { .. })));
    let running = job.clone();
    job.state = CloneState::Cancelled;
    answer(&mut rt, &cancel, Ok(Reply::Repo(repo::Reply::Clone { job })));
    answer(
        &mut rt,
        &stale,
        Ok(Reply::Repo(repo::Reply::Clones { jobs: vec![running] })),
    );
    assert_eq!(rt.state.scripts.followed().unwrap().state, CloneState::Cancelled);
    assert!(rt.find("clone-stop").is_none());
    assert!(rt.find("clone-dismiss").is_some());
}

#[test]
fn a_rate_limit_keeps_add_by_address_available_without_retrying_the_list() {
    use ftll_protocol::{placement, repos};
    let (mut rt, sent) = runtime(crate::composer::scenes::idle);
    press(&mut rt, "add-project");
    let list = |c: &Command| matches!(c, Command::Placement(placement::Command::GitHubRepos));
    let (asked, _) = sent.last(list);
    let at = rt.state.sidebar.now() + 120_000;
    answer(
        &mut rt,
        &asked,
        Ok(Reply::Repos(repos::Reply::GitHub {
            repos: Vec::new(),
            budget: repos::GitHubBudget {
                waiting_until: Some(at),
                ..Default::default()
            },
            why: Some("rate limited".into()),
        })),
    );
    let when = crate::sidebar::threads::clock(at);
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("clone-repos-note")
            && e.text
                .as_deref()
                .is_some_and(|words| words.contains(&when) && words.contains("owner/name"))
    }));
    press(&mut rt, "clone-url");
    rt.paste("acme/website");
    step(&mut rt);
    press(&mut rt, "clone-go");
    let (_, add) = sent.last(|c| matches!(c, Command::Placement(placement::Command::RepoAdd { .. })));
    assert!(
        matches!(add, Command::Placement(placement::Command::RepoAdd { url, .. })
        if url == "https://github.com/acme/website.git")
    );
    assert_eq!(
        sent.sent.lock().unwrap().iter().filter(|(_, c)| list(c)).count(),
        1
    );
}

/// A turn's Restore asks for the plan first; the confirmation says whose work goes; Restore
/// sends the plan's `now`, so files that changed since are refused rather than lost.
#[test]
fn restore_shows_the_plan_and_restores_what_it_showed() {
    let (mut rt, sent) = runtime(crate::thread::scenes::real_run);
    let thread = rt.state.selected.clone().unwrap();
    let run = rt.state.thread().unwrap().runs[0].id.clone();
    // A finished turn's end shows Restore.
    press(&mut rt, &format!("restore-{run}"));
    let (asked, plan) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::GitRestorePlan { .. })));
    assert_eq!(
        plan,
        Command::Repo(repo::Command::GitRestorePlan {
            thread: thread.clone(),
            run: run.clone()
        })
    );
    let plan = RestorePlan {
        run: run.clone(),
        now: "tree-now".into(),
        files: vec![
            RestoreFile {
                path: "notes.md".into(),
                change: FileChange::Deleted,
                yours: true,
            },
            RestoreFile {
                path: "src/lib.rs".into(),
                change: FileChange::Modified,
                yours: false,
            },
        ],
        more: 0,
        yours: 1,
        later_turns: 0,
    };
    answer(
        &mut rt,
        &asked,
        Ok(Reply::Repo(repo::Reply::RestorePlan { plan })),
    );
    assert!(rt.find("restore-dialog").is_some());
    assert!(
        rt.find("restore-yours").is_some(),
        "the user's own work is called out"
    );
    // No file is restored when the last checked row is cleared.
    press(&mut rt, "restore-file-src/lib.rs");
    let count = sent.sent.lock().unwrap().len();
    press(&mut rt, "restore-yes");
    assert_eq!(sent.sent.lock().unwrap().len(), count);
    press(&mut rt, "restore-file-src/lib.rs");
    press(&mut rt, "restore-yes");
    let (restoring, restore) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::GitRestore { .. })));
    assert_eq!(
        restore,
        Command::Repo(repo::Command::GitRestore {
            paths: Some(vec!["src/lib.rs".into()]),
            thread: thread.clone(),
            run,
            expect: "tree-now".into()
        })
    );
    // A second press while it runs sends nothing more.
    let before = sent.sent.lock().unwrap().len();
    press(&mut rt, "restore-yes");
    assert_eq!(sent.sent.lock().unwrap().len(), before);
    let restored = Restored {
        files: 1,
        kept: "refs/ftll/restores/t-stream/1".into(),
    };
    answer(
        &mut rt,
        &restoring,
        Ok(Reply::Repo(repo::Reply::Restored { restored })),
    );
    assert!(rt.state.scripts.restore.is_none());
    assert_eq!(rt.state.transcript.toast.as_deref(), Some("Restored 1 file"));

    // The thread records it, and its notice undoes it.
    let kept = format!("refs/ftll/restores/{thread}/1");
    let seq = rt.state.thread().unwrap().seq.0 + 1;
    let notice = ftll_protocol::TurnItem {
        id: ftll_protocol::TurnItemId("item-restore".into()),
        thread: thread.clone(),
        run: None,
        ordinal: 10_000,
        status: ftll_protocol::ItemStatus::Completed,
        body: ftll_protocol::TurnItemBody::SystemNotice {
            message: format!(
                "Restored 1 file to before that turn. Your versions from before the restore are saved at {kept}; Undo restore puts them back."
            ),
        },
        parent: None,
        started_at: Some(1),
        ended_at: Some(1),
    };
    let update = Update::Stream {
        topic: ftll_client::Topic::Thread(thread.clone()),
        item: ftll_protocol::StreamItem::Event(ftll_protocol::EventRecord {
            seq: ftll_protocol::Seq(seq),
            at: 1,
            event: ftll_protocol::Event::ItemUpserted { item: notice },
        }),
    };
    rt.update(move |s, _| s.apply(update));
    step(&mut rt);
    if rt.find("jump-latest").is_some() {
        press(&mut rt, "jump-latest");
        for _ in 0..30 {
            step(&mut rt);
        }
    }
    press(&mut rt, &format!("undo-{kept}"));
    let (_, undo) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::GitRestoreUndo { .. })));
    assert_eq!(
        undo,
        Command::Repo(repo::Command::GitRestoreUndo { thread, kept })
    );
}

/// Comments on diff lines wait as a composer chip and go with the next message, once.
#[test]
fn review_comments_wait_in_the_composer_and_ride_the_next_message_once() {
    let (mut rt, sent) = runtime(crate::git::scenes::diff_turn);
    rt.update(|s, tx| {
        s.review_start(
            LineRange {
                file: 0,
                start: LineRef::new(Side::New, 42),
                end: LineRef::new(Side::New, 43),
            },
            tx,
        )
    });
    step(&mut rt);
    assert!(
        rt.find("review-draft").is_some(),
        "the comment box opens under the lines"
    );
    rt.click("review-draft");
    rt.paste("Say why");
    step(&mut rt);
    press(&mut rt, "review-add");
    assert!(
        rt.find("review-chip").is_some(),
        "the comment waits in the composer"
    );
    assert!(rt.find("review-comment-1").is_some(), "and shows under its lines");

    // The thread is running in the scene; let it be idle so the message goes.
    rt.update(|s, _| {
        if let Some(view) = s.store.threads.get_mut(&ThreadId::from("t-stream")) {
            for r in &mut view.runs {
                r.status = ftll_protocol::RunStatus::Completed;
            }
            view.thread.status = ftll_protocol::ThreadStatus::Idle;
        }
        s.composer.set_draft("Tighten these");
    });
    step(&mut rt);
    rt.update(|s, _| s.send_message());
    step(&mut rt);
    let (_, message) = sent.last(|c| matches!(c, Command::MessageSend { .. }));
    let Command::MessageSend { text, .. } = message else {
        unreachable!()
    };
    assert!(
        text.starts_with("Tighten these\n\nReview comments on the diff:"),
        "{text}"
    );
    assert!(
        text.contains("crates/ftll-commander/src/outbox.rs (lines 42 to 43): Say why"),
        "{text}"
    );
    assert!(
        text.contains("let Some(asked)"),
        "the lines' text goes with it: {text}"
    );
    assert!(rt.find("review-chip").is_none(), "sent once, then gone");
    assert!(rt.state.git.diff.annotations().is_empty());
}

#[test]
fn sending_a_review_by_itself_keeps_the_composer_and_waits_for_acceptance() {
    let (mut rt, sent) = runtime(super::scenes::comments);
    let draft = rt.state.composer.draft.text.clone();
    press(&mut rt, "review-send");
    let (id, command) = sent.last(|c| matches!(c, Command::MessageSend { .. }));
    let Command::MessageSend {
        text, attachments, ..
    } = command
    else {
        unreachable!()
    };
    assert!(attachments.is_empty() && !text.contains(&draft));
    assert!(text.contains("Please cover folded lines") && text.contains("git/panel.rs (line 127)"));
    assert_eq!(rt.state.composer.draft.text, draft);
    assert!(rt.state.scripts.review.sheet.is_none());
    assert_eq!(rt.state.review_text(&"t-stream".into(), draft.clone()), draft);
    answer(
        &mut rt,
        &id,
        Err(RpcError::new(ErrorCode::Conflict, "Please retry")),
    );
    press(&mut rt, "review-chip");
    press(&mut rt, "review-send");
    let (retry, again) = sent.last(|c| matches!(c, Command::MessageSend { .. }));
    assert_ne!(retry, id);
    assert!(matches!(again,Command::MessageSend{text:retry_text,..} if retry_text==text));
    answer(
        &mut rt,
        &retry,
        Ok(Reply::MessageSent {
            run: "r2".into(),
            item: "u2".into(),
        }),
    );
    assert!(rt.state.scripts.review.sheet.is_none());
    assert!(rt.state.scripts.review.of(&"t-stream".into()).is_empty());
    assert_eq!(rt.state.composer.draft.text, draft);
}

#[test]
fn script_shortcut_uses_the_first_manual_entry_and_edit_opens_its_config() {
    use ftll_protocol::files::{self, Body, FileContent};
    let (mut rt, sent) = runtime(|s| {
        super::scenes::menu(s);
        let scripts = &mut s
            .scripts
            .listed
            .get_mut(s.selected.as_ref().unwrap())
            .unwrap()
            .config
            .as_mut()
            .unwrap()
            .scripts;
        scripts[0].run_on_worktree_create = true;
        s.close_scripts_menu();
    });
    press(&mut rt, "project-menu-p-ftll");
    press(&mut rt, "menu-project-scripts");
    assert!(rt.find("scripts-pull").is_none());
    let shortcut = || rune::KeyEvent {
        key: rune::Key::Command('r'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    };
    rt.key(shortcut());
    rt.key(shortcut());
    step(&mut rt);
    let (_, command) = sent.last(|c| is_repo(c, |r| matches!(r, repo::Command::ScriptsRun { .. })));
    assert!(matches!(command, Command::Repo(repo::Command::ScriptsRun { script, .. }) if script == "test"));
    assert_eq!(rt.state.scripts.acting.len(), 1);
    press(&mut rt, "scripts-edit");
    let (read, command) = sent.last(|c| matches!(c, Command::Files(files::Command::Read { .. })));
    assert!(matches!(command, Command::Files(files::Command::Read { path, .. }) if path == "ftll.json"));
    answer(
        &mut rt,
        &read,
        Ok(Reply::Workspace(files::Reply::Content {
            file: FileContent {
                path: "ftll.json".into(),
                hash: "original".into(),
                size: 2,
                body: Body::Text { text: "{}".into() },
            },
        })),
    );
    assert!(rt.find("files-editor").is_some());
    let file = rt.state.files.viewer.as_ref().unwrap().file;
    press(&mut rt, super::view::CONTROL);
    press(&mut rt, "scripts-edit");
    assert_eq!(rt.state.files.viewer.as_ref().unwrap().file, file);
    assert!(rt.find("files-editor").is_some(), "keep the unsaved edit");
}

#[test]
fn script_output_follows_the_running_pane_and_opens_it_without_launching_a_shell() {
    let (mut rt, sent) = runtime(super::scenes::running);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Iris · 00:18"))
    );
    let last = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("script-line-2"))
            .and_then(|e| e.text.clone())
    };
    assert_eq!(last(&rt).as_deref(), Some("Running target/debug/ftll-desktop"));
    rt.update(|s, _| {
        let pane = s
            .terminal
            .threads
            .get_mut(s.selected.as_ref().unwrap())
            .unwrap()
            .panes
            .values_mut()
            .next()
            .unwrap();
        pane.session.feed(b"\x1b[32mReady\x1b[0m on port 8000\r\n");
    });
    step(&mut rt);
    assert_eq!(last(&rt).as_deref(), Some("Ready on port 8000"));
    press(&mut rt, "script-output");
    assert_eq!(rt.state.git.tab, crate::git::Tab::Terminal);
    let group = &rt.state.terminal.threads[rt.state.selected.as_ref().unwrap()];
    assert_eq!(group.panes.len(), 1);
    assert_eq!(group.focused().unwrap().terminal.as_str(), "script-dev");
    press(&mut rt, "script-running-stop");
    sent.last(|c| {
        is_repo(
            c,
            |r| matches!(r, repo::Command::ScriptsStop { script, .. } if script == "dev"),
        )
    });
}
