//! Git actions driven like a user on a headless runtime: the quick action through the message
//! sheet, the Pull request tab and Work on a pull request, and a machine without the GitHub CLI.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::git::{
    CommitMessage, GitAction, GitActionDone, GitMessage, PrInfo, PrState, PrText, WorkspaceChoice,
};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::{Env, Runtime, TextEdit};

use super::actions_scenes;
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
    /// The last command sent that `pick` accepts.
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

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn reply(rt: &mut Runtime<State>, id: &RequestId, reply: Reply) {
    let update = Update::Replied {
        request: id.clone(),
        reply,
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(1.0 / 60.0);
}

fn drafted(subject: &str) -> Reply {
    Reply::GitMessage {
        message: GitMessage {
            commit: Some(CommitMessage {
                subject: subject.into(),
                body: "- details".into(),
            }),
            pr: Some(PrText {
                title: "Deliver answers".into(),
                body: "## Summary".into(),
                draft: false,
            }),
            unwritten: None,
        },
    }
}

/// Branch, three files changed, signed in: the quick action is commit, push and open a pull
/// request, and it runs only from the sheet, with what the fields hold then.
#[test]
fn the_quick_action_drafts_in_the_sheet_and_runs_what_the_user_kept() {
    let (mut rt, sent) = runtime(|s| {
        actions_scenes::menu(s);
        s.git.actions.menu = false;
    });
    press(&mut rt, "git-quick");
    let (first, command) = sent.last(|c| matches!(c, Command::GitMessage { .. }));
    assert!(matches!(
        command,
        Command::GitMessage {
            action: GitAction::CommitPushPr,
            ..
        }
    ));
    assert!(rt.find("git-sheet").is_some());
    // Nothing ran yet, and the run button waits for a message.
    assert!(rt.state.git.actions.sheet.as_ref().is_some_and(|s| !s.ready()));

    // Closed and opened again: the first draft is late and lands nowhere.
    press(&mut rt, "git-sheet-cancel");
    assert!(rt.state.git.actions.sheet.is_none());
    press(&mut rt, "git-quick");
    let (second, _) = sent.last(|c| matches!(c, Command::GitMessage { .. }));
    assert_ne!(first, second);
    reply(&mut rt, &first, drafted("A stale draft"));
    assert_eq!(rt.state.git.actions.sheet.as_ref().unwrap().subject.text, "");
    // The user writes the subject while the model is still at it; the draft fills the rest.
    rt.update(|s, _| s.git.actions.sheet.as_mut().unwrap().subject = TextEdit::new("My own subject"));
    reply(&mut rt, &second, drafted("The model's subject"));
    let sheet = rt.state.git.actions.sheet.as_ref().unwrap();
    assert_eq!(sheet.subject.text, "My own subject");
    assert_eq!(sheet.body.text, "- details");
    assert_eq!(sheet.title.text, "Deliver answers");

    // ⌘↩ runs it with the caret in a message field, which would otherwise take the key.
    press(&mut rt, "git-subject");
    let cmd = rune::Mods {
        cmd: true,
        ..rune::Mods::default()
    };
    // As a keyboard reports it: ⌘ held, then Return.
    rt.physical_input(rune::PhysicalInput::Modifiers(cmd));
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: cmd,
    });
    rt.frame(1.0 / 60.0);
    let (run, command) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    let Command::GitAction {
        action, commit, pr, ..
    } = command
    else {
        unreachable!()
    };
    assert_eq!(action, GitAction::CommitPushPr);
    assert_eq!(commit.unwrap().subject, "My own subject");
    assert_eq!(pr.unwrap().title, "Deliver answers");
    // A second press while it runs sends nothing more.
    press(&mut rt, "git-sheet-run");
    assert_eq!(sent.last(|c| matches!(c, Command::GitAction { .. })).0, run);

    reply(
        &mut rt,
        &run,
        Reply::GitActionDone {
            done: GitActionDone {
                commit: Some("abc1234".into()),
                pushed: Some("origin/ftll/outbox-answers".into()),
                pr: None,
            },
        },
    );
    assert!(rt.state.git.actions.sheet.is_none());
    assert!(rt.find("git-said").is_some());
}

/// The Pull request tab links one by number, watches it, and Work on a pull request makes a
/// worktree thread with a brief in its composer.
#[test]
fn the_pull_request_tab_links_watches_and_works_on_one() {
    let (mut rt, sent) = runtime(actions_scenes::pr_tab_empty);
    rt.update(|s, _| s.git.actions.link = TextEdit::new("#128"));
    press(&mut rt, "pr-link");
    let (_, link) = sent.last(|c| matches!(c, Command::GitPrLink { .. }));
    assert!(matches!(link, Command::GitPrLink { pr, .. } if pr == "#128"));

    // Once linked (the event lands), the watch switch sends its change.
    rt.update(|s, _| {
        actions_scenes::link(
            s,
            Some(actions_scenes::pr(ftll_protocol::git::PrChecks::Failing, false)),
        )
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "pr-watch");
    let (_, watch) = sent.last(|c| matches!(c, Command::GitPrWatch { .. }));
    assert!(matches!(watch, Command::GitPrWatch { watch: true, .. }));

    // Work on a pull request.
    rt.update(|s, _| s.open_work_on_pr());
    rt.frame(1.0 / 60.0);
    rt.update(|s, _| s.git.actions.work.as_mut().unwrap().field = TextEdit::new("128"));
    press(&mut rt, "work-on-pr-find");
    let (find, _) = sent.last(|c| matches!(c, Command::GitPrResolve { .. }));
    let info = PrInfo {
        number: 128,
        url: "https://github.com/you/ftll/pull/128".into(),
        title: "Deliver answers".into(),
        state: PrState::Open,
        head: "feat/x".into(),
        base: "main".into(),
        ..PrInfo::default()
    };
    reply(&mut rt, &find, Reply::PullRequest { pr: info });
    press(&mut rt, "work-on-pr-make");
    let (make, command) = sent.last(|c| matches!(c, Command::ThreadCreate { .. }));
    let Command::ThreadCreate { workspace, title, .. } = command else {
        unreachable!()
    };
    assert_eq!(workspace, WorkspaceChoice::PullRequest { number: 128 });
    assert_eq!(title.as_deref(), Some("#128 Deliver answers"));
    let mut thread = rt.state.store.shell.threads[0].clone();
    thread.id = "t-pr".into();
    reply(&mut rt, &make, Reply::Thread { thread });
    assert_eq!(rt.state.selected.as_ref().map(|t| t.as_str()), Some("t-pr"));
    assert!(
        rt.state
            .composer
            .draft
            .text
            .starts_with("This thread works on pull request #128")
    );
    assert!(rt.state.git.actions.work.is_none());
}

/// Without the GitHub CLI the menu says why in one line and offers no pull request; a push
/// alone runs straight away, with no sheet.
#[test]
fn without_gh_the_menu_says_why_and_a_push_needs_no_sheet() {
    let (mut rt, sent) = runtime(|s| {
        actions_scenes::no_gh(s);
        // Committed already: only a push is left.
        let id: ThreadId = "t-stream".into();
        let mut status = actions_scenes::status();
        status.unstaged = 0;
        status.ahead = 1;
        s.store.git.insert(id, status);
    });
    let menu = rt.find("git-actions-menu-glass").is_some();
    assert!(menu, "the menu is open");
    assert!(rt.find("git-action-create-pull-request").is_none());
    assert!(rt.find("git-work-on-pr").is_none());
    press(&mut rt, "git-action-push");
    let (_, push) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    assert!(matches!(
        push,
        Command::GitAction {
            action: GitAction::Push,
            commit: None,
            pr: None,
            ..
        }
    ));
    assert!(rt.state.git.actions.sheet.is_none());
}

#[test]
fn push_hooks_need_an_explicit_press_and_keep_the_edited_message() {
    let (mut rt, sent) = runtime(actions_scenes::sheet);
    press(&mut rt, "git-sheet-run");
    let (run, first) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    let hooks = ftll_protocol::git::PushHooks {
        project: "p-ftll".into(),
        thread: Some("t-stream".into()),
        destination: "origin/topic".into(),
        names: vec![".git/hooks/pre-push".into()],
        digest: "a".repeat(64),
    };
    reply(&mut rt, &run, Reply::PushHooks { hooks: hooks.clone() });
    assert!(rt.find("git-push-hooks").is_some());
    press(&mut rt, "git-hook-0");
    let (read, _) = sent.last(|c| {
        matches!(
            c,
            Command::Repo(ftll_protocol::repo::Command::GitHookPreview { .. })
        )
    });
    reply(
        &mut rt,
        &read,
        Reply::Repo(ftll_protocol::repo::Reply::GitHookPreview {
            text: "cargo test".into(),
        }),
    );
    assert!(rt.find("git-hook-preview").is_some());
    press(&mut rt, "git-hook-0");
    assert!(rt.find("git-hook-preview").is_none());
    rt.update(|s, _| s.run_sheet());
    assert_eq!(sent.last(|c| matches!(c, Command::GitAction { .. })).0, run);
    press(&mut rt, "git-hook-allow");
    let (_, second) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    let mut expected = first;
    if let Command::GitAction { approved_hooks, .. } = &mut expected {
        *approved_hooks = Some(ftll_protocol::git::HookApproval {
            digest: hooks.digest,
            choice: ftll_protocol::git::HookChoice::Once,
        });
    }
    assert_eq!(second, expected);
    for (key, expected) in [
        ("git-hook-always", ftll_protocol::git::HookChoice::Always),
        ("git-hook-skip", ftll_protocol::git::HookChoice::Skip),
    ] {
        let (mut rt, sent) = runtime(actions_scenes::push_hooks);
        assert!(!rt.state.git.actions.sheet.as_ref().unwrap().remember_hooks);
        press(&mut rt, key);
        if key == "git-hook-always" {
            assert!(rt.state.git.actions.sheet.as_ref().unwrap().remember_hooks);
            assert!(
                sent.sent
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|(_, c)| !matches!(c, Command::GitAction { .. }))
            );
            press(&mut rt, "git-hook-allow");
        }
        let (_, action) = sent.last(|c| matches!(c, Command::GitAction { .. }));
        assert!(matches!(action, Command::GitAction { approved_hooks: Some(a), .. } if a.choice == expected));
    }
    let (mut rt, sent) = runtime(actions_scenes::push_hooks);
    press(&mut rt, "git-sheet-cancel");
    assert!(rt.state.git.actions.sheet.is_none());
    assert!(
        !sent
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|(_, c)| matches!(c, Command::GitAction { .. }))
    );
}
