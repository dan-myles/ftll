//! Prompt links read strictly, and followed through to a draft that waits for the person.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::{Command, ProjectId, Reply, RequestId, ThreadId};

use super::{PromptLink, link, parse};
use crate::app::State;
use crate::links::{self, Link};

#[derive(Default)]
struct Recorder(Mutex<Vec<(RequestId, Command)>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        let id = RequestId(format!("r{}", sent.len() + 1));
        sent.push((id.clone(), command));
        id
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

#[test]
fn prompt_links_are_read_strictly_and_copy_round_trips() {
    assert_eq!(
        links::parse("ftll://new?project=rune&prompt=Fix+the%20build%0Athen%20test"),
        Ok(Link::Prompt(PromptLink {
            prompt: "Fix the build\nthen test".into(),
            project: Some("rune".into()),
        }))
    );
    for bad in [
        "ftll://new",
        "ftll://new?prompt=",
        "ftll://new?prompt=%E2%28",
        "ftll://new?prompt=%zz",
        "ftll://new?prompt=a%00b",
        "ftll://newer?prompt=hi",
    ] {
        assert!(links::parse(bad).is_err(), "{bad}");
    }
    let prompt = "Why does `cargo test` fail? 100% & more: é ✓\n\tindented";
    let copied = link(&ProjectId("p-ftll".into()), prompt);
    assert!(copied.is_ascii(), "{copied}");
    assert_eq!(
        parse(copied.strip_prefix("ftll://new").unwrap()),
        Ok(PromptLink {
            prompt: prompt.into(),
            project: Some("p-ftll".into()),
        })
    );
}

#[test]
fn a_prompt_link_opens_a_new_thread_with_its_draft_and_never_sends() {
    let recorder = Arc::new(Recorder::default());
    let mut s = State::default();
    s.outbox = Some(recorder.clone());
    // Before the commander's projects are here, the link waits.
    s.follow_link("ftll://new?project=Marketing-Site&prompt=Tighten+the+hero+copy");
    assert!(recorder.0.lock().unwrap().is_empty());
    crate::scenes::sidebar_statuses(&mut s);
    s.prompt_poll();
    assert!(
        matches!(&s.prompt_link, Some(super::Pending::Review { project, .. }) if project.as_str() == "p-site")
    );
    // Connecting also asks for setup. The link must wait for Open draft.
    assert!(!recorder.0.lock().unwrap().iter().any(|(_, command)| {
        matches!(
            command,
            Command::ThreadCreate { .. } | Command::Placement(_) | Command::MessageSend { .. }
        )
    }));
    s.open_prompt_draft();
    let (request, command) = recorder
        .0
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a thread create");
    assert!(
        matches!(&command, Command::ThreadCreate { project, .. } if project.0 == "p-site"),
        "{command:?}"
    );

    // Another thread opening (another create's reply) doesn't take the prompt.
    let some = |s: &State, id: &str| s.store.shell.thread(&ThreadId(id.into())).cloned().unwrap();
    let other = some(&s, "t-idle");
    let made = some(&s, "t-unread");
    let unrelated = Update::Replied {
        request: RequestId("elsewhere".into()),
        reply: Reply::Thread { thread: other },
    };
    assert!(!crate::motion::ui_beat(&s, &unrelated));
    s.apply(unrelated);
    assert!(s.composer.draft.text.is_empty());

    // Its own reply opens the new thread with the prompt in the draft, focused, unsent.
    let opened = Update::Replied {
        request,
        reply: Reply::Thread { thread: made.clone() },
    };
    assert!(crate::motion::ui_beat(&s, &opened));
    s.apply(opened);
    s.prompt_poll();
    assert_eq!(s.selected, Some(made.id));
    assert_eq!(s.composer.draft.text, "Tighten the hero copy");
    assert!(s.composer.draft.focused);
    assert!(s.prompt_link.is_none());
    let sent = recorder.0.lock().unwrap();
    assert!(
        !sent.iter().any(|(_, c)| matches!(c, Command::MessageSend { .. })),
        "a link never sends"
    );
}

#[test]
fn a_link_to_a_project_the_commander_lacks_says_so() {
    let mut s = State::default();
    s.outbox = Some(Arc::new(Recorder::default()));
    crate::scenes::sidebar_statuses(&mut s);
    s.follow_link("ftll://new?project=nowhere&prompt=hi");
    assert!(s.prompt_link.is_none());
    assert!(s.notice.as_deref().is_some_and(|n| n.contains("doesn't have")));
}

#[test]
fn the_palette_copies_only_links_the_app_can_open() {
    use rune::{Env, Key, KeyEvent, Runtime};
    let mut s = State::default();
    super::scene(&mut s);
    let mut rt = Runtime::new(
        s,
        crate::view,
        (1180., 760.),
        Env {
            system_dark: true,
            scale: 2.,
        },
    );
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    let url = rt.take_copy_request().expect("the palette copied a prompt link");
    assert_eq!(
        links::parse(&url),
        Ok(Link::Prompt(PromptLink {
            prompt: rt.state.composer.draft.text.clone(),
            project: Some("p-ftll".into()),
        }))
    );
    rt.update(|s: &mut State, tx| {
        s.composer.set_draft("é".repeat(800));
        s.copy_prompt_link(tx);
    });
    assert!(
        rt.take_copy_request().is_none(),
        "percent encoding crosses the URL limit"
    );
}

#[test]
fn a_picker_keeps_its_prompt_across_an_earlier_create_reply() {
    use rune::{Env, Runtime};
    let mut s = State::default();
    crate::machines::scenes::fleet_projects(&mut s);
    s.outbox = Some(Arc::new(Recorder::default()));
    s.new_thread("p-ftll".into());
    let prior = s.opening().unwrap();
    let reply = |id: &str, project: &str| Reply::Thread {
        thread: crate::scenes::thread(id, project, "New thread", ftll_protocol::ThreadStatus::Idle),
    };
    let mut rt = Runtime::new(
        s,
        crate::view,
        (1180., 760.),
        Env {
            system_dark: true,
            scale: 2.,
        },
    );
    rt.poll = Some(crate::app::poll);
    rt.frame(0.);
    rt.update(|s, tx| links::on_open_url(s, "ftll://new?project=p-site&prompt=Review+the+copy", tx));
    rt.frame(1. / 60.);
    assert!(rt.find("prompt-review").is_some());
    assert!(rt.find("picker-panel").is_none());
    rt.update(|_, tx| tx.focus("prompt-cancel", false));
    rt.frame(1. / 60.);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert!(rt.state.prompt_link.is_none());
    assert_eq!(rt.state.opening().as_ref(), Some(&prior));
    rt.update(|s, tx| links::on_open_url(s, "ftll://new?project=p-site&prompt=Review+the+copy", tx));
    rt.frame(1. / 60.);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    let glass = "picker-panel";
    for _ in 0..24 {
        rt.frame(1.0 / 60.0);
        let panel = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(glass))
            .unwrap();
        assert_eq!(
            panel.fill.a, 1.0,
            "the thread list must not show through the picker"
        );
        assert_eq!(rt.presented(glass).unwrap().1, 1.0, "opaque even while arriving");
    }
    rt.update(move |s, tx| {
        crate::motion::apply(
            s,
            Update::Replied {
                request: prior,
                reply: reply("earlier", "p-ftll"),
            },
            tx,
        )
    });
    assert!(rt.state.composer.draft.text.is_empty());
    rt.click("place-auto");
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: s.opening().expect("the pick sent its create"),
            reply: reply("linked", "p-site"),
        });
    });
    assert_eq!(rt.state.composer.draft.text, "Review the copy");
}
