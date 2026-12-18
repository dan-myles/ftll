//! The composer driven like a user would: keys into the field, presses on the toolbar.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes;
use crate::app::State;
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
    fn commands(&self) -> Vec<Command> {
        self.sent.lock().unwrap().iter().map(|(_, c)| c.clone()).collect()
    }

    fn last(&self) -> (RequestId, Command) {
        self.sent
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("something was sent")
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
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    // App-wide keys: the composer's actions are in the registry.
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

#[test]
fn thread_login_waits_for_confirmation_and_ignores_stale_choices() {
    use ftll_protocol::credential::{Pin, Selection, ThreadLogin};
    use ftll_protocol::{Event, EventRecord, Seq, StreamItem};
    for reduced in [false, true] {
        let (mut rt, recorder) = runtime(scenes::logins);
        rt.set_system_reduced_motion(reduced);
        rt.update(|s, _| s.composer.picker = None);
        rt.frame(0.25);
        let choices = rt.state.composer.logins.choices.clone();
        let thread = ThreadId::from("t-sqlite");
        let work = choices[0].pin.clone();
        let reveal = |rt: &mut Runtime<State>| {
            rt.click("login-chip");
            rt.frame(0.25);
            assert!(rt.find("login-acc_personal").is_some());
        };
        reveal(&mut rt);
        press(&mut rt, Key::Escape, Mods::default());
        assert!(rt.state.composer.picker.is_none());
        assert_eq!(
            recorder.commands(),
            [Command::ThreadLogins {
                thread: thread.clone()
            }]
        );
        reveal(&mut rt);
        press(&mut rt, Key::Up, Mods::default());
        press(&mut rt, Key::Enter, Mods::default());
        let (request, command) = recorder.last();
        assert_eq!(
            command,
            Command::ThreadLoginSet {
                thread: thread.clone(),
                revision: 3,
                selection: Selection::Pin(work.clone()),
            }
        );
        rt.update(|s, _| {
            s.apply(Update::Replied {
                request,
                reply: Reply::Accepted,
            });
            s.composer.set_draft("keep until confirmed");
            s.submit(false);
        });
        assert_eq!(recorder.commands().len(), 3);
        assert_eq!(
            rt.state.current_thread().unwrap().login.pin.as_ref(),
            Some(&choices[1].pin)
        );
        let changed = |seq, pin: Option<Pin>| Update::Stream {
            topic: ftll_client::Topic::Thread(thread.clone()),
            item: StreamItem::Event(EventRecord {
                seq: Seq(seq),
                at: 0,
                event: Event::ThreadLoginChanged {
                    thread: thread.clone(),
                    login: ThreadLogin {
                        revision: seq - 6,
                        pin,
                    },
                },
            }),
        };
        rt.update(|s, _| s.apply(changed(10, Some(work.clone()))));
        let (first, read) = recorder.last();
        assert_eq!(
            read,
            Command::ThreadLogins {
                thread: thread.clone()
            }
        );
        rt.update(|s, _| s.load_thread_logins());
        let latest = recorder.last().0;
        let current = ThreadLogin {
            revision: 4,
            pin: Some(work.clone()),
        };
        rt.update(|s, _| {
            s.apply(Update::Replied {
                request: latest,
                reply: Reply::ThreadLogins {
                    current: current.clone(),
                    choices,
                },
            });
            s.apply(Update::Replied {
                request: first,
                reply: Reply::ThreadLogins {
                    current,
                    choices: Vec::new(),
                },
            });
        });
        rt.frame(0.25);
        reveal(&mut rt);
        rt.click("login-default");
        rt.frame(0.25);
        assert_eq!(
            recorder.last().1,
            Command::ThreadLoginSet {
                thread: thread.clone(),
                revision: 4,
                selection: Selection::Default,
            }
        );
        rt.update(|s, _| s.apply(changed(11, None)));
        assert_eq!(rt.state.composer.draft.text, "keep until confirmed");
        assert!(rt.state.current_thread().unwrap().login.pin.is_none());
        let read = recorder.last().0;
        rt.update(|s, _| {
            let stale = s.composer.logins.choices.clone();
            s.select("t-other".into());
            s.apply(Update::Replied {
                request: read,
                reply: Reply::ThreadLogins {
                    current: ThreadLogin {
                        revision: 5,
                        pin: None,
                    },
                    choices: stale,
                },
            });
        });
        assert!(rt.state.composer.logins.choices.is_empty());
    }

    let (mut rt, recorder) = runtime(scenes::login_running);
    assert!(rt.find("login-chip").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Personal"))
    );
    rt.click("login-current");
    assert!(
        !recorder
            .commands()
            .iter()
            .any(|c| matches!(c, Command::ThreadLoginSet { .. }))
    );
}
