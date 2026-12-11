//! Organize driven like a user: a snooze until a typed time, and a thread's Copy page.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::{Command, GitStatus, RequestId, Shelf, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes::{NOW, pin_clock};
use crate::app::{self, State};
use crate::{scenes, view};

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
    /// What the sidebar and the dialogs sent, without the composer's catalog fetches.
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *self.0.lock().unwrap())
            .into_iter()
            .filter(|c| matches!(c, Command::ThreadShelve { .. }))
            .collect()
    }
}

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scenes::sidebar_statuses(&mut state);
    pin_clock(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_typed_wake_time_reads_back_as_you_type_and_return_snoozes_until_it() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "thread-menu-t-idle");
    press(&mut rt, "menu-snooze");
    press(&mut rt, "snooze-custom");
    assert!(
        rt.find("context-menu").is_none(),
        "the menu gave way to the dialog"
    );
    assert!(rt.find("snooze-custom").is_some());

    // Nonsense says what reads, and Return does nothing with it.
    key(&mut rt, Key::Text("someday".into()));
    assert!(rt.find("snooze-custom-error").is_some());
    key(&mut rt, Key::Enter);
    assert!(recorder.take().is_empty());
    assert!(rt.find("snooze-custom").is_some(), "the dialog stays to fix it");

    // An example fills the field in; what it reads as shows before anything is sent.
    press(&mut rt, "snooze-example-tomorrow-9am");
    assert!(rt.find("snooze-custom-wakes").is_some());
    assert!(recorder.take().is_empty());
    key(&mut rt, Key::Enter);
    let tomorrow_nine = NOW + 19 * 3_600_000;
    assert_eq!(
        recorder.take(),
        [Command::ThreadShelve {
            thread: "t-idle".into(),
            shelf: Shelf::Snoozed {
                until: Some(tomorrow_nine)
            },
        }]
    );
    assert!(rt.find("snooze-custom").is_none());
    assert!(
        rt.find("toast").is_some(),
        "the snooze offers its undo like a preset"
    );

    // Escape leaves without snoozing.
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-snooze");
    press(&mut rt, "snooze-custom");
    key(&mut rt, Key::Text("2h".into()));
    key(&mut rt, Key::Escape);
    assert!(rt.find("snooze-custom").is_none());
    assert!(recorder.take().is_empty());
}

#[test]
fn copy_offers_the_link_id_worktree_and_branch() {
    let (mut rt, _) = runtime();
    // The thread works in a worktree on a branch, as its git status says.
    rt.update(|s: &mut State, _| {
        s.store.git.insert(
            "t-idle".into(),
            GitStatus {
                workspace: "/Users/you/.ftll/worktrees/ftll/fix-sidebar".into(),
                worktree: true,
                repo: true,
                branch: Some("ftll/fix-sidebar".into()),
                ..GitStatus::default()
            },
        );
    });
    for (entry, copied) in [
        ("menu-copy-link", "ftll://thread/t-idle"),
        ("menu-copy-id", "t-idle"),
        ("menu-copy-path", "/Users/you/.ftll/worktrees/ftll/fix-sidebar"),
        ("menu-copy-branch", "ftll/fix-sidebar"),
    ] {
        press(&mut rt, "thread-menu-t-idle");
        press(&mut rt, "menu-copy");
        assert!(rt.find("context-menu").is_some(), "Copy opens its page");
        press(&mut rt, entry);
        let write = rt.take_copy_request().expect(entry);
        assert_eq!(write.content().text(), copied, "{entry}");
        assert!(rt.find("context-menu").is_none());
    }
    // A thread whose branch isn't known yet has no Branch, and its path is its project's.
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-copy");
    assert!(rt.find("menu-copy-branch").is_none());
    press(&mut rt, "menu-copy-path");
    assert!(
        rt.take_copy_request()
            .expect("a path")
            .content()
            .text()
            .starts_with("/Users/you/src/")
    );
}
