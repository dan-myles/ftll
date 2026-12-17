//! New project and Publish driven like a user.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::repo::{Command as RepoCommand, Reply as RepoReply};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::{scenes, view};

#[derive(Default)]
struct Recorder(Mutex<Vec<(RequestId, Command)>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        // Clearing recorded calls must not reuse an ID still held by a background request.
        let id = ftll_client::new_request_id();
        self.0.lock().unwrap().push((id.clone(), command));
        id
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    /// What was sent, with its request id, but the composer's catalog fetches.
    fn take(&self) -> Vec<(RequestId, Command)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, c)| {
                matches!(
                    c,
                    Command::Repo(_) | Command::ThreadCreate { .. } | Command::Placement(_)
                )
            })
            .cloned()
            .collect()
    }
}

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scenes::streaming(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1000.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    recorder.0.lock().unwrap().clear();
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

fn reply(rt: &mut Runtime<State>, request: RequestId, reply: Result<RepoReply, RpcError>) {
    rt.update(move |s: &mut State, _| {
        s.apply(match reply.clone() {
            Ok(reply) => Update::Replied {
                request: request.clone(),
                reply: Reply::Repo(reply),
            },
            Err(error) => Update::Failed {
                request: request.clone(),
                command: None,
                error,
            },
        })
    });
    frame(rt);
}

fn run(rt: &mut Runtime<State>, action: &str) {
    let index = crate::keys::find(action).expect("a palette action");
    rt.update(move |s: &mut State, tx| {
        s.run_action(index, tx);
    });
    frame(rt);
}

#[test]
fn a_new_project_is_named_made_on_its_machine_and_opens_a_thread_in_it() {
    let (mut rt, recorder) = runtime();
    run(&mut rt, super::NEW);
    assert!(rt.find("new-project").is_some());
    for reduced in [false, true, false] {
        rt.set_system_reduced_transparency(reduced);
        rt.frame(1.0);
        let shell = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(super::GLASS))
            .unwrap();
        assert_eq!(shell.backdrop_blur > 0.0, !reduced);
        assert_eq!(shell.fill.a == 1.0, reduced);
    }
    key(&mut rt, Key::Text("Weather station".into()));
    assert!(rt.find("new-project-lands").is_some(), "it says where it goes");
    key(&mut rt, Key::Enter);
    let sent = recorder.take();
    assert_eq!(
        sent.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(),
        [Command::Repo(RepoCommand::ProjectCreate {
            name: "Weather station".into(),
            parent: None,
            machine: None,
        })]
    );
    let request = sent[0].0.clone();

    // Refused: it says why and stays to fix it.
    reply(
        &mut rt,
        request.clone(),
        Err(RpcError::new(
            ErrorCode::Conflict,
            "/Users/you/Developer/weather-station is already there. Pick another name or folder",
        )),
    );
    assert!(rt.find("new-project-error").is_some());

    rt.update(|s, _| crate::scripts::scenes::fleet(s));
    frame(&mut rt);
    rt.click("new-project-machines");
    frame(&mut rt);
    key(&mut rt, Key::Escape);
    assert!(rt.find("new-project").is_some() && rt.find("new-project-machine-devbox").is_none());
    rt.click("new-project-machines");
    frame(&mut rt);
    rt.click("new-project-machine-devbox");
    frame(&mut rt);
    rt.click("new-project-folder");
    key(&mut rt, Key::Text("/tmp/lab".into()));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("new-project-destination")
                && e.text.as_deref() == Some("/tmp/lab/weather-station"))
    );

    // A machine can disappear between the choice and Return.
    let fleet = rt.state.store.fleet.clone();
    rt.update(|s, _| {
        s.store
            .fleet
            .as_mut()
            .unwrap()
            .machines
            .retain(|m| m.machine.id.0 != "devbox")
    });
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(rt.find("new-project-error").is_some());
    assert_eq!(recorder.take(), sent);
    rt.update(move |s, _| s.store.fleet = fleet);
    frame(&mut rt);

    // Again, made: the dialog goes and a thread starts in the new project.
    recorder.0.lock().unwrap().clear();
    key(&mut rt, Key::Enter);
    let sent = recorder.take();
    assert_eq!(
        sent[0].1,
        Command::Repo(RepoCommand::ProjectCreate {
            name: "Weather station".into(),
            parent: Some("/tmp/lab".into()),
            machine: Some("devbox".into())
        })
    );
    let request = sent[0].0.clone();
    let mut project = rt.state.store.shell.projects[0].clone();
    project.id = "p-weather".into();
    reply(&mut rt, request, Ok(RepoReply::Created { project, note: None }));
    assert!(rt.find("new-project").is_none());
    assert!(
        recorder.take().iter().any(
            |(_, c)| matches!(c, Command::ThreadCreate { project, .. } if project.0 == "p-weather")
                || matches!(c, Command::Placement(_))
        ),
        "a thread is started in the new project"
    );
}

#[test]
fn publish_says_whose_account_it_lands_under_before_it_sends_and_shows_where_it_went() {
    let (mut rt, recorder) = runtime();
    let project = rt.state.store.shell.projects[0].clone();
    recorder.0.lock().unwrap().clear();
    let folder = project.path.rsplit('/').next().unwrap().to_owned();
    rt.click(&format!("project-menu-{}", project.id));
    frame(&mut rt);
    rt.click("menu-project-publish");
    frame(&mut rt);
    assert_eq!(
        rt.state.create.publish.as_ref().map(|p| p.name.text.clone()),
        Some(folder.clone())
    );

    // It asks the machine whose accounts there are, and holds Publish until it knows.
    let sent = recorder.take();
    assert_eq!(
        sent.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(),
        [Command::Repo(RepoCommand::GitPublishOwners {
            project: project.id.clone(),
        })]
    );
    assert!(rt.find("publish-under-asking").is_some());
    key(&mut rt, Key::Enter);
    assert_eq!(
        recorder.take().len(),
        1,
        "nothing published while the account is unknown"
    );
    reply(
        &mut rt,
        sent[0].0.clone(),
        Ok(RepoReply::PublishOwners {
            login: Some("dan-myles".into()),
            orgs: vec!["acme".into()],
            why: None,
        }),
    );
    assert!(
        rt.find("publish-owner-dan-myles").is_some(),
        "the sign-in is named before Publish"
    );

    // The project's checkout can differ from both the selected thread and the first worktree.
    let trees = rt.state.create.publish.as_ref().unwrap().trees.clone().unwrap();
    let path = project.path.clone();
    rt.update(move |s, _| {
        let tree = |path: String, branch: &str, main| ftll_protocol::git::WorktreeInfo {
            path,
            branch: Some(branch.into()),
            head: Some("c0ffee".into()),
            main,
            ours: false,
        };
        s.apply(Update::Replied {
            request: trees,
            reply: Reply::Worktrees {
                worktrees: vec![
                    tree("/another".into(), "unrelated", true),
                    tree(path, "garden-check", false),
                ],
            },
        });
    });
    frame(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Create dan-myles/ftll on GitHub and push garden-check."))
    );

    // Under the organization, in public.
    rt.click("publish-owner-toggle");
    frame(&mut rt);
    key(&mut rt, Key::Escape);
    assert!(rt.find("publish-owner-options").is_none());
    rt.click("publish-owner-toggle");
    frame(&mut rt);
    rt.click("publish-owner-acme");
    frame(&mut rt);
    rt.click("publish-private-Public");
    frame(&mut rt);
    recorder.0.lock().unwrap().clear();
    key(&mut rt, Key::Enter);
    let sent = recorder.take();
    assert_eq!(
        sent.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(),
        [Command::Repo(RepoCommand::GitPublish {
            project: project.id.clone(),
            name: Some(format!("acme/{folder}")),
            private: false,
            approved_hooks: None,
        })]
    );
    key(&mut rt, Key::Enter);
    rt.click("publish-private-Private");
    frame(&mut rt);
    assert!(!rt.state.create.publish.as_ref().unwrap().private);
    let request = sent[0].0.clone();
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::PushHooks {
                hooks: ftll_protocol::git::PushHooks {
                    preview: None,
                    project: "p-ftll".into(),
                    thread: None,
                    destination: "origin/main".into(),
                    names: vec![".git/hooks/pre-push".into()],
                    digest: "a".repeat(64),
                },
            },
        })
    });
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(recorder.take().len(), 1);
    rt.click("git-hook-allow");
    frame(&mut rt);
    let sent = recorder.take();
    assert!(matches!(
        &sent[1].1,
        Command::Repo(RepoCommand::GitPublish {
            approved_hooks: Some(_),
            ..
        })
    ));
    assert_eq!(
        sent[1].1,
        Command::Repo(RepoCommand::GitPublish {
            project: project.id,
            name: Some(format!("acme/{folder}")),
            private: false,
            approved_hooks: Some(ftll_protocol::git::HookApproval {
                digest: "a".repeat(64),
                choice: ftll_protocol::git::HookChoice::Once,
            }),
        })
    );
    let url = format!("https://github.com/acme/{folder}");
    let expected = url.clone();
    reply(&mut rt, sent[1].0.clone(), Ok(RepoReply::Published { url }));
    assert!(rt.find("publish-done").is_some());
    assert!(rt.find("publish-url").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Public repository · main"))
    );
    rt.click("publish-copy");
    frame(&mut rt);
    assert_eq!(rt.take_copy_request().as_deref(), Some(expected.as_str()));
    assert!(rt.take_url_requests().is_empty());
    key(&mut rt, Key::Enter);
    assert!(rt.find("publish-done").is_none(), "Return closes it");
    assert_eq!(rt.take_url_requests(), [expected]);
}

#[test]
fn publish_checks_the_typed_destination_and_inspects_hooks_before_skipping_them() {
    let (mut rt, recorder) = runtime();
    run(&mut rt, super::PUBLISH);
    reply(
        &mut rt,
        recorder.take()[0].0.clone(),
        Ok(RepoReply::PublishOwners {
            login: Some("tester".into()),
            orgs: vec!["garden".into()],
            why: None,
        }),
    );
    key(&mut rt, Key::Text("other/".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(recorder.take().len(), 1);
    key(&mut rt, Key::Text("station".into()));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("other/station")))
    );
    rt.click("publish-owner-toggle");
    frame(&mut rt);
    rt.click("publish-owner-garden");
    frame(&mut rt);
    rt.click("publish-go");
    frame(&mut rt);
    let (request, command) = recorder.take().pop().unwrap();
    assert!(
        matches!(command, Command::Repo(RepoCommand::GitPublish {name: Some(name), private:true, ..}) if name == "garden/station")
    );
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::PushHooks {
                hooks: super::scenes::hooks(),
            },
        })
    });
    frame(&mut rt);
    rt.click("git-hook-0");
    frame(&mut rt);
    let (request, command) = recorder.take().pop().unwrap();
    assert!(matches!(
        command,
        Command::Repo(RepoCommand::GitHookPreview { index: 0, .. })
    ));
    reply(
        &mut rt,
        request,
        Ok(RepoReply::GitHookPreview {
            text: "echo review".into(),
        }),
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("echo review"))
    );
    rt.click("git-hook-always");
    frame(&mut rt);
    rt.click("git-hook-0");
    frame(&mut rt);
    assert!(rt.find("git-hook-preview").is_none());
    assert!(
        rt.find("git-hook-always").is_some(),
        "persistent approval stays visible"
    );
    rt.update(|_, tx| tx.focus("git-hook-allow", false));
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    let (request, command) = recorder.take().pop().unwrap();
    assert!(
        matches!(command, Command::Repo(RepoCommand::GitPublish { approved_hooks: Some(a), .. })
        if a.choice == ftll_protocol::git::HookChoice::Always && a.digest == "a".repeat(64))
    );

    // A new fingerprint clears persistent consent, even on the same project.
    rt.update(move |s, _| {
        let mut hooks = super::scenes::hooks();
        hooks.digest = "b".repeat(64);
        s.apply(Update::Replied {
            request,
            reply: Reply::PushHooks { hooks },
        });
    });
    frame(&mut rt);
    assert!(!rt.state.create.publish.as_ref().unwrap().remember_hooks);
    rt.click("git-hook-0");
    frame(&mut rt);
    rt.click("git-hook-skip");
    frame(&mut rt);
    let (_, command) = recorder.take().pop().unwrap();
    assert!(
        matches!(command, Command::Repo(RepoCommand::GitPublish { approved_hooks: Some(a), .. })
        if a.choice == ftll_protocol::git::HookChoice::Skip && a.digest == "b".repeat(64))
    );
}
