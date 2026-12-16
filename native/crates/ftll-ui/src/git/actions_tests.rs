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
                base: None,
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

#[test]
fn unavailable_drafts_keep_edits_and_open_the_threads_text_model() {
    use ftll_protocol::settings::Level;
    let (mut rt, sent) = runtime(|s| {
        actions_scenes::menu(s);
        s.git.actions.menu = false;
        let thread = &mut s.store.shell.threads[0];
        thread.machine = Some("sat-2".into());
        thread.model = Some("gateway/chat".into());
        thread.sidebar.can.generate_title = true;
        let mut values = ftll_protocol::settings::Values::default();
        values.put(
            "models.text",
            Level::Machine {
                machine: "sat-2".into(),
            },
            Some("opencode/big-pickle".into()),
        );
        s.settings.commander = Some(values);
    });
    press(&mut rt, "git-quick");
    let (id, _) = sent.last(|c| matches!(c, Command::GitMessage { .. }));
    for (field, words) in [
        ("git-subject", "My subject"),
        ("git-body", "My details"),
        ("git-pr-title", "My title"),
        ("git-pr-body", "My description"),
    ] {
        press(&mut rt, field);
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(words.into()),
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    let raw = r#"opencode generate.text returned HTTP 404: {"_tag":"ModelNotFoundError"}"#;
    reply(
        &mut rt,
        &id,
        Reply::GitMessage {
            message: GitMessage {
                unwritten: Some(raw.into()),
                commit: Some(Default::default()),
                pr: Some(Default::default()),
            },
        },
    );
    let explanation =
        "opencode/big-pickle can't write drafts. Pick a text model, or finish this one by hand.";
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(explanation))
    );
    assert!(
        !rt.elements()
            .iter()
            .filter_map(|e| e.text.as_deref())
            .any(|text| text.contains("404"))
    );
    let machine = Level::Machine {
        machine: "sat-2".into(),
    };
    press(&mut rt, "git-text-model");
    assert!(rt.find("git-sheet").is_none());
    assert!(rt.find("field-models.text").is_some());
    assert_eq!(rt.state.settings.context, machine);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    assert!(
        !sent
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|(_, c)| matches!(c, Command::GitAction { .. }))
    );
    press(&mut rt, "back-to-draft");
    press(&mut rt, "git-sheet-again");
    let (again, _) = sent.last(|c| matches!(c, Command::GitMessage { .. }));
    assert_ne!(id, again);
    reply(&mut rt, &again, drafted("A new subject"));
    let sheet = rt.state.visible_sheet().unwrap();
    assert_eq!(sheet.subject.text, "My subject");
    assert_eq!(sheet.body.text, "My details");
    assert_eq!(sheet.title.text, "My title");
    assert_eq!(sheet.pr_body.text, "My description");
    assert!(sheet.ready());
    press(&mut rt, "git-sheet-cancel");

    let title = rt.state.store.shell.threads[0].title.clone();
    press(&mut rt, "thread-menu-t-stream");
    press(&mut rt, "menu-regenerate");
    let (id, command) = sent.last(|c| matches!(c, Command::ThreadRegenerateTitle { .. }));
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request: id,
            command: Some(command),
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Backend, raw),
        })
    });
    assert!(rt.state.store.last_error.is_none());
    reply(&mut rt, &"unrelated".into(), Reply::Accepted);
    let (_, why) = rt.state.sidebar.title_error.as_ref().unwrap();
    assert_eq!(why, explanation);
    assert_eq!(rt.state.store.shell.threads[0].title, title);
    press(&mut rt, "title-text-model");
    assert!(rt.find("field-models.text").is_some());
    assert_eq!(rt.state.settings.context, machine);
    assert!(rt.state.sidebar.title_error.is_none());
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

#[test]
fn a_push_without_gh_waits_for_the_current_preview_and_sends_its_digest() {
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
    press(&mut rt, "git-connect");
    assert!(rt.find("git-verify").is_some());
    press(&mut rt, "git-sheet-cancel");
    press(&mut rt, "git-actions-more");
    press(&mut rt, "git-action-push");
    let (old, _) = sent.last(|c| matches!(c, Command::GitPushPreview { .. }));
    press(&mut rt, "git-sheet-cancel");
    rt.update(|s, _| s.git_act(GitAction::Push));
    let (new, _) = sent.last(|c| matches!(c, Command::GitPushPreview { .. }));
    reply(
        &mut rt,
        &old,
        Reply::GitPushPreview {
            preview: actions_scenes::outgoing(),
        },
    );
    assert!(rt.find("push-facts").is_none());
    assert!(
        !sent
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|(_, c)| matches!(c, Command::GitAction { .. }))
    );
    reply(
        &mut rt,
        &new,
        Reply::GitPushPreview {
            preview: actions_scenes::outgoing(),
        },
    );
    assert!(rt.find("push-commit-1").is_some());
    press(&mut rt, "git-sheet-run");
    let (id, push) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    assert!(matches!(
        &push,
        Command::GitAction {
            action: GitAction::Push,
            commit: None,
            pr: None,
            reviewed:Some(digest),
            ..
        } if digest == &actions_scenes::outgoing().digest
    ));
    assert!(rt.state.git.actions.sheet.as_ref().unwrap().running);
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request: id,
            command: Some(push),
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Conflict, "Review the push again."),
        })
    });
    rt.frame(1. / 60.);
    assert!(rt.find("git-sheet-run").is_none());
    press(&mut rt, "push-reload");
    let (fresh, _) = sent.last(|c| matches!(c, Command::GitPushPreview { .. }));
    assert_ne!(fresh, new);
    assert!(rt.find("push-facts").is_none());
    assert_eq!(
        sent.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, c)| matches!(c, Command::GitAction { .. }))
            .count(),
        1
    );
}

#[test]
fn push_hooks_need_an_explicit_press_and_keep_the_edited_message() {
    let (mut rt, sent) = runtime(actions_scenes::sheet);
    press(&mut rt, "git-sheet-run");
    let (run, first) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    let hooks = ftll_protocol::git::PushHooks {
        preview: None,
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

#[test]
fn autopilot_uses_confirmed_state_and_saves_the_controls_for_one_pr() {
    use super::autopilot::scenes;
    use ftll_protocol::autopilot::{Command as Ap, State as Phase};
    let (mut rt, sent) = runtime(scenes::off);
    let last = || sent.last(|c| matches!(c, Command::Autopilot(_))).1;
    press(&mut rt, "ap-header");
    assert!(matches!(last(),Command::Autopilot(Ap::On{thread}) if thread.as_str()=="t-stream"));
    assert!(rt.find("ap-pause").is_none());
    rt.update(|s, _| scenes::working(s));
    rt.frame(1. / 60.);
    assert!(rt.find("pr-watch").is_none());
    press(&mut rt, "ap-pause");
    assert!(matches!(last(), Command::Autopilot(Ap::Pause { .. })));
    rt.update(|s, _| {
        let v = &mut s.store.hubs.autopilot[0];
        v.paused = true;
        v.state = Phase::Paused;
    });
    rt.frame(1. / 60.);
    press(&mut rt, "ap-pause");
    assert!(matches!(last(), Command::Autopilot(Ap::On { .. })));
    press(&mut rt, "ap-settings");
    for key in [
        "ap-attempts-more",
        "ap-attempts-less",
        "ap-attempts-less",
        "ap-budget-more",
        "ap-budget-less",
        "ap-budget-more",
        "ap-personal",
        "ap-merge",
        "ap-save",
    ] {
        press(&mut rt, key);
    }
    assert!(
        matches!(last(),Command::Autopilot(Ap::Configure{limits,merge_when_ready:true,personal:false,..}) if limits.tokens==350_000&&limits.attempts==2)
    );
    press(&mut rt, "ap-settings");
    press(&mut rt, "ap-global");
    assert!(matches!(
        last(),
        Command::Autopilot(Ap::PauseAll { paused: true })
    ));
    press(&mut rt, "ap-switch");
    assert!(matches!(last(), Command::Autopilot(Ap::Off { .. })));
}

#[test]
fn the_inspector_rechecks_sign_in_opens_the_create_sheet_and_routes_to_the_linked_diff() {
    use ftll_protocol::git::Forge;
    let (mut rt, sent) = runtime(actions_scenes::pr_unavailable);
    let (first, _) = sent.last(|c| matches!(c, Command::GitForge { .. }));
    reply(
        &mut rt,
        &first,
        Reply::Forge {
            forge: Forge::SignedOut,
        },
    );
    press(&mut rt, "pr-recheck");
    let (second, _) = sent.last(|c| matches!(c, Command::GitForge { .. }));
    assert_ne!(first, second);
    reply(
        &mut rt,
        &second,
        Reply::Forge {
            forge: Forge::Ready {
                login: Some("ana".into()),
            },
        },
    );
    rt.update(|s, _| s.store.git.get_mut(&ThreadId::from("t-stream")).unwrap().unstaged = 0);
    rt.frame(1. / 60.);
    press(&mut rt, "pr-create");
    let (write, _) = sent.last(|c| {
        matches!(
            c,
            Command::GitMessage {
                action: GitAction::CreatePr,
                ..
            }
        )
    });
    reply(&mut rt, &write, drafted("Restore the diff"));
    assert!(rt.find("git-sheet-branch").is_some());
    press(&mut rt, "git-pr-bases");
    let (refs, _) = sent.last(|c| matches!(c, Command::GitRefs { .. }));
    let release = ftll_protocol::git::GitRef {
        name: "origin/release/v2".into(),
        remote: Some("origin".into()),
        current: false,
        worktree: None,
        tracking: None,
        upstream: None,
        at: 0,
    };
    reply(
        &mut rt,
        &refs,
        Reply::GitRefs {
            refs: vec![release],
            truncated: false,
        },
    );
    press(&mut rt, "git-pr-base-1");
    press(&mut rt, "git-pr-draft");
    press(&mut rt, "git-sheet-run");
    let (_, run) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    assert!(
        matches!(run, Command::GitAction { pr: Some(p), .. } if p.draft && p.title == "Deliver answers" && p.base.as_deref() == Some("release/v2"))
    );

    let (mut rt, sent) = runtime(actions_scenes::pr_details);
    assert!(rt.find("pr-check-2").is_some());
    press(&mut rt, "pr-files");
    assert_eq!(rt.state.pulls.tab, crate::pulls::Tab::Files);
    sent.last(|c| {
        matches!(
            c,
            Command::Pulls(ftll_protocol::pulls::Command::View { number: 92, .. })
        )
    });
}

#[test]
fn autopilot_drops_settings_for_a_different_link_and_expands_a_fix() {
    use super::autopilot::scenes;
    use ftll_protocol::autopilot::{Command as Ap, Reply as Answer};
    let (mut rt, sent) = runtime(scenes::off);
    press(&mut rt, "ap-settings");
    let (request, _) = sent.last(|c| matches!(c, Command::Autopilot(Ap::Status { .. })));
    rt.update(|s, _| scenes::working(s));
    let old = rt.state.store.hubs.autopilot[0].clone();
    rt.update(|s, _| actions_scenes::pr_details(s));
    reply(&mut rt, &request, Reply::Autopilot(Answer::Status(Box::new(old))));
    assert!(rt.find("ap-save").is_none());
    let (mut rt, _) = runtime(scenes::needs_you);
    assert!(rt.find("rail-inbox-badge").is_some());
    assert_eq!(crate::chief::view::nav_version(&rt.state).3, 1);
    press(&mut rt, "ap-decision");
    assert_eq!(rt.state.queue.open.as_deref(), Some("autopilot:workflow"));
    assert!(rt.find("decision-summary").is_some());
    press(&mut rt, "decision-link-0");
    assert!(rt.state.queue.open.is_none());
    rt.update(|s, _| actions_scenes::pr_details(s));
    rt.frame(1. / 60.);
    assert!(rt.find("ap-decision").is_none());

    let (mut rt, _) = runtime(scenes::working);
    let key = "ap-activity-1791821880000";
    press(&mut rt, key);
    assert!(rt.find("ap-commit").is_some());
    press(&mut rt, key);
    assert!(rt.find("ap-commit").is_none());
}

#[test]
fn allow_submits_only_the_commit_displayed_for_the_open_decision() {
    use super::autopilot::scenes;
    use ftll_protocol::{autopilot as ap, queue};
    let (mut rt, sent) = runtime(scenes::needs_you);
    rt.set_viewport((1440., 1680.), 2.);
    rt.frame(0.);
    press(&mut rt, "ap-decision");
    let request = || sent.last(|c| matches!(c, Command::Autopilot(ap::Command::Candidate { .. })));
    let (old, _) = request();
    assert!(rt.find("option-autopilot:workflow-0-2").is_none());
    press(&mut rt, "decision-link-0");
    press(&mut rt, "ap-decision");
    let (new, command) = request();
    assert_ne!(new, old);
    let key = "autopilot:workflow";
    assert!(
        matches!(command, Command::Autopilot(ap::Command::Candidate { thread, entry })
        if thread.as_str() == "t-stream" && entry == key)
    );
    let patch = "diff --git a/.github/workflows/ci.yml b/.github/workflows/ci.yml\n--- a/.github/workflows/ci.yml\n+++ b/.github/workflows/ci.yml\n@@ -1 +1 @@\n-runs-on: ubuntu-22.04\n+runs-on: ubuntu-24.04\n";
    let preview = |oid: &str, diff: &str| {
        Reply::Autopilot(ap::Reply::Candidate {
            entry: key.into(),
            oid: oid.into(),
            diff: diff.into(),
        })
    };
    reply(&mut rt, &old, preview(&"a".repeat(40), patch));
    assert!(rt.find("candidate-review").is_none());
    let truncated = patch.split_once("+runs-on:").unwrap().0;
    reply(&mut rt, &new, preview(&"b".repeat(40), truncated));
    assert!(rt.find("option-autopilot:workflow-0-2").is_none());
    press(&mut rt, "decision-link-0");
    press(&mut rt, "ap-decision");
    let (latest, _) = request();
    reply(&mut rt, &latest, preview(&"c".repeat(40), patch));
    press(&mut rt, "option-autopilot:workflow-0-2");
    assert!(rt.state.can_submit(&key.into()));
    press(&mut rt, "decision-link-0");
    press(&mut rt, "ap-decision");
    let (refreshed, _) = request();
    let oid = "d".repeat(40);
    reply(&mut rt, &refreshed, preview(&oid, patch));
    assert!(!rt.state.can_submit(&key.into()), "review the new commit again");
    assert!(rt.find("candidate-review").is_some());
    press(&mut rt, "option-autopilot:workflow-0-2");
    press(&mut rt, "submit-autopilot:workflow");
    press(&mut rt, "submit-autopilot:workflow");
    let sent = sent.sent.lock().unwrap();
    let answers: Vec<_> = sent
        .iter()
        .filter_map(|(_, c)| match c {
            Command::Queue(queue::Command::Answer { entry, answer }) => Some((entry.as_str(), answer)),
            _ => None,
        })
        .collect();
    assert_eq!(answers, [(key, &ap::allow(&oid))]);
}

#[test]
fn manual_commit_keeps_its_selection_and_ignores_an_older_draft() {
    let (mut rt, sent) = runtime(actions_scenes::menu);
    press(&mut rt, "git-action-commit");
    let (msg, _) = sent.last(|c| matches!(c, Command::GitMessage { .. }));
    let (read, _) = sent.last(|c| matches!(c, Command::GitDiff { .. }));
    press(&mut rt, "git-manual");
    press(&mut rt, "git-subject");
    rt.paste("Keep my words");
    reply(&mut rt, &msg, drafted("Earlier draft"));
    assert!(!rt.state.git.actions.sheet.as_ref().unwrap().ready());
    reply(
        &mut rt,
        &read,
        Reply::Diff {
            diff: Box::new(ftll_protocol::git::Diff {
                kind: ftll_protocol::git::DiffKind::Uncommitted,
                from: "HEAD".into(),
                to: "Working tree".into(),
                files: super::scenes::files(super::scenes::PATCH)
                    .into_iter()
                    .take(2)
                    .collect(),
                blob: None,
            }),
        },
    );
    press(&mut rt, "git-file-1");
    press(&mut rt, "git-sheet-run");
    let (_, action) = sent.last(|c| matches!(c, Command::GitAction { .. }));
    assert!(
        matches!(action,Command::GitAction{paths:Some(paths),commit:Some(message),..}
        if message.subject=="Keep my words" && paths==["crates/ftll-commander/src/outbox.rs"])
    );
}
