//! A thread in its own Rune window. Each window follows its own subscription and owns its draft.
//! Side chats use the same window, opened on the fork returned by the satellite.

use crate::i18n::Translate;
use ftll_client::{ClientConfig, Update};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::WindowSpec;

use crate::State;
use crate::composer::{Popover, context::Source};

#[derive(Default)]
pub(crate) struct Windows {
    config: Option<ClientConfig>,
    pending: Option<Fork>,
    /// A request made during an event, consumed on the UI thread.
    open: Option<Open>,
    /// What to show once this window has its own shell and outbox.
    start: Option<Open>,
    /// Until Rune confirms creation, report a failed open back to the requesting window.
    opener: Option<rune::AppHandle<State>>,
}

struct Fork {
    request: RequestId,
    source: ThreadId,
    generation: u64,
    draft: String,
    first: First,
}

pub(crate) enum First {
    Empty,
    Quote(String),
    Question(String),
}

struct Open {
    thread: ThreadId,
    first: First,
    // Only a slash command consumes a draft in the opener.
    restore: Option<Draft>,
}

struct Draft {
    source: ThreadId,
    generation: u64,
    text: String,
}

impl Draft {
    fn restore(self, s: &mut State) {
        if s.selected.as_ref() == Some(&self.source)
            && s.composer.generation == self.generation
            && s.composer.draft.text.is_empty()
        {
            s.composer.set_draft(self.text);
        }
    }
}

impl Windows {
    pub(crate) fn connect(&mut self, config: ClientConfig) {
        if self.config.is_some() {
            // The window changed commanders. Its old requests name the other commander's threads.
            *self = Self::default();
        }
        self.config = Some(config);
    }
}

impl State {
    pub(crate) fn pop_out(&mut self, thread: ThreadId) {
        self.sidebar.menu = None;
        self.windows.open = Some(Open {
            thread,
            first: First::Empty,
            restore: None,
        });
    }

    pub(crate) fn can_side_chat(&self) -> bool {
        self.current_thread()
            .is_some_and(|t| t.sidebar.can.fork && !t.sidebar.can.predates_forks)
            && !self.running()
    }

    pub(crate) fn ask_side_chat(&mut self, first: First) {
        let Some(source) = self.selected.clone() else {
            return;
        };
        if !self.can_side_chat() {
            self.notice = Some(if self.running() {
                self.tr("Wait for this reply to finish before starting a side chat.")
                    .into()
            } else {
                self.tr("This thread can't be forked for a side chat.").into()
            });
            return;
        }
        if self.windows.pending.is_some() {
            return;
        }
        if matches!(first, First::Question(_))
            && (!self.composer.attachments.is_empty()
                || self.composer.reading()
                || !self.composer.contexts.is_empty()
                || !self.composer.mentions.is_empty()
                || !self.scripts.review.of(&source).is_empty())
        {
            self.notice = Some(
                self.tr("Open a side chat first, then add files or context there.")
                    .into(),
            );
            return;
        }
        let Some(request) = self.send(Command::ThreadSideChat {
            thread: source.clone(),
        }) else {
            return;
        };
        self.windows.pending = Some(Fork {
            request,
            source,
            first,
            generation: self.composer.generation,
            draft: self.composer.draft.text.clone(),
        });
        self.composer.popover = Popover::Closed;
    }

    pub(crate) fn side_chat_update(&mut self, update: &Update) {
        let Some(pending) = &self.windows.pending else {
            return;
        };
        let thread = match update {
            Update::Failed { request, .. } if request == &pending.request => {
                self.windows.pending = None;
                return;
            }
            Update::Replied {
                request,
                reply: Reply::Thread { thread },
            } if request == &pending.request => thread,
            _ => return,
        };
        let Some(pending) = self.windows.pending.take() else {
            return;
        };
        if self.selected.as_ref() != Some(&pending.source)
            || self.composer.generation != pending.generation
            || thread
                .forked_from
                .as_ref()
                .is_none_or(|origin| !origin.side_chat || origin.thread != pending.source)
        {
            return;
        }
        let restore = if matches!(pending.first, First::Question(_)) {
            if self.composer.draft.text != pending.draft {
                return;
            }
            self.composer.set_draft("");
            Some(Draft {
                source: pending.source,
                generation: pending.generation,
                text: pending.draft,
            })
        } else {
            None
        };
        self.windows.open = Some(Open {
            thread: thread.id.clone(),
            first: pending.first,
            restore,
        });
    }

    fn thread_window(&self, open: Open) -> State {
        let mut child = crate::initial();
        child.keys.keymap = self.keys.keymap.clone();
        child.remember(self.keys.remembered.clone());
        child.load_device_settings(self.settings.device.clone());
        child.speech.sink.clone_from(&self.speech.sink);
        child.sidebar.closed = true;
        child.windows.start = Some(open);
        child.windows.opener = self.keys.app.as_deref().cloned();
        child.keys.windows.clone_from(&self.keys.windows);
        child
    }

    pub(crate) fn poll_windows(&mut self) -> bool {
        if self.windows.start.is_some()
            && self.outbox.is_some()
            && self.store.shell.seq.is_some()
            && let Some(Open {
                thread,
                first,
                restore,
            }) = self.windows.start.take()
        {
            let opener = self.windows.opener.take();
            if self.selected.is_some() || self.store.shell.thread(&thread).is_none() {
                if let (Some(parent), Some(draft)) = (opener, restore) {
                    parent.update(move |s, _| draft.restore(s));
                }
                if self.selected.is_none() {
                    self.notice = Some(self.tr("This thread is no longer available.").into());
                }
                return true;
            }
            self.open_thread(thread.clone());
            match first {
                First::Empty => {}
                First::Quote(text) => self.add_context(Source::Quote, text),
                First::Question(text) if !text.is_empty() => {
                    // A question starting with a slash is still text, never a second command.
                    self.composer.set_draft(&text);
                    if self.send_draft_to(
                        Command::MessageSend {
                            thread,
                            text,
                            attachments: Vec::new(),
                            delivery: ftll_protocol::composer::Delivery::Queue,
                        },
                        false,
                    ) {
                        self.composer.set_draft("");
                    }
                }
                First::Question(_) => {}
            }
            return true;
        }
        let Some(config) = &self.windows.config else {
            return false;
        };
        let Some(open) = self.windows.open.take() else {
            return false;
        };
        let mut config = Some(config.clone());
        let child = self.thread_window(open);
        let app = crate::window_app((840.0, 760.0))
            .color_scheme(child.keys.remembered.scheme.rune())
            .standard_menus()
            .on_quit_request_with_reason(crate::keys::quit::on_quit_request)
            .on_modifiers(crate::keys::quit::on_modifiers)
            .on_open_failed(|s, reason, _| {
                if let Some(parent) = s.windows.opener.take() {
                    let notice = localized!(
                        s,
                        "Could not open the thread window. {reason}",
                        "No se pudo abrir la ventana del hilo. {reason}"
                    );
                    let restore = s.windows.start.take().and_then(|o| o.restore);
                    parent.update(move |s, _| {
                        if let Some(draft) = restore {
                            draft.restore(s);
                        }
                        s.notice = Some(notice);
                    });
                }
            });
        let handle = app.handle();
        let app = app.on_ready(move |_| {
            if let Some(config) = config.take() {
                let app = handle.clone();
                handle.update(move |s, _| {
                    s.register_window(app);
                    crate::keys::menu::sync(s);
                });
                // A thread window opens only once this Mac has a role and a link.
                let name = config.name.clone();
                crate::connect(
                    &handle,
                    &name,
                    Some(config),
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
                );
            }
        });
        let key = format!("thread-{}", ftll_client::new_request_id());
        rune::open_window(WindowSpec::from_app(key, app).state(child));
        true
    }
}

pub(crate) fn slash_scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    s.store
        .threads
        .get_mut(&"t-sqlite".into())
        .unwrap()
        .thread
        .sidebar
        .can
        .fork = true;
    s.composer.set_draft("/");
    s.composer.popover = Popover::Slash {
        query: String::new(),
        selected: 3,
    };
}

pub(crate) fn side_scene(s: &mut State) {
    crate::thread::scenes::quote_chip(s);
    s.sidebar.closed = true;
    if let Some(thread) = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| Some(&t.id) == s.selected.as_ref())
    {
        thread.status = ftll_protocol::ThreadStatus::Idle;
        thread.title = "Two drops in a row".into();
        thread.forked_from = Some(Box::new(ftll_protocol::ForkOrigin {
            side_chat: true,
            thread: "t-sqlite".into(),
            title: "Stream recovery".into(),
            item: None,
        }));
        s.store.threads.get_mut(&thread.id).unwrap().thread = thread.clone();
        let parent = s
            .store
            .shell
            .threads
            .iter_mut()
            .find(|t| t.id.as_str() == "t-sqlite")
            .unwrap();
        parent.title = "Stream recovery".into();
        s.sidebar.list = Default::default();
    }
    s.composer
        .set_draft("What happens if the connection drops twice?");
}

pub(crate) fn nested_scene(s: &mut State) {
    side_scene(s);
    s.sidebar.closed = false;
}

pub(crate) fn window_scene(s: &mut State) {
    crate::scenes::streaming(s);
    s.sidebar.closed = true;
    s.sidebar.tabs = s.selected.iter().cloned().collect();
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use ftll_client::Outbox;
    use ftll_protocol::{ForkOrigin, ThreadStatus};
    use rune::{Env, Key, KeyEvent, Runtime};

    #[derive(Default)]
    struct Link(Mutex<Vec<Command>>);

    impl Outbox for Link {
        fn send(&self, command: Command) -> RequestId {
            let mut commands = self.0.lock().unwrap();
            commands.push(command);
            RequestId(format!("req{}", commands.len()))
        }

        fn watch(&self, _: ThreadId) {}
        fn unwatch(&self, _: ThreadId) {}
    }

    fn runtime(mut s: State, link: &Arc<Link>) -> Runtime<State> {
        s.outbox = Some(link.clone());
        let mut rt = Runtime::new(
            s,
            crate::view,
            (1180.0, 1000.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.on_key = Some(crate::app::on_key);
        rt.poll = Some(crate::app::poll);
        rt.frame(0.0);
        rt
    }

    fn key(rt: &mut Runtime<State>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
    }

    fn reply(s: &State) -> Update {
        let pending = s.windows.pending.as_ref().unwrap();
        let mut thread = s.current_thread().unwrap().clone();
        thread.id = "fork".into();
        thread.forked_from = Some(Box::new(ForkOrigin {
            side_chat: true,
            thread: pending.source.clone(),
            title: thread.title.clone(),
            item: None,
        }));
        Update::Replied {
            request: pending.request.clone(),
            reply: Reply::Thread { thread },
        }
    }

    fn new_window(s: &mut State, link: &Arc<Link>) -> Runtime<State> {
        let open = s.windows.open.take().unwrap();
        let mut child = s.thread_window(open);
        crate::scenes::projects(&mut child);
        let mut side = crate::scenes::thread("fork", "p-ftll", "Fork", ThreadStatus::Idle);
        side.forked_from = Some(Box::new(ForkOrigin {
            side_chat: true,
            thread: s.selected.clone().unwrap(),
            title: "Source".into(),
            item: None,
        }));
        child.store.shell.threads.push(side);
        runtime(child, link)
    }

    #[test]
    fn a_side_question_is_sent_once_in_the_fork_and_a_late_reply_leaves_a_new_draft_alone() {
        let link = Arc::new(Link::default());
        let mut s = crate::initial();
        crate::composer::scenes::idle(&mut s);
        s.store
            .threads
            .get_mut(&"t-sqlite".into())
            .unwrap()
            .thread
            .sidebar
            .can
            .fork = true;
        let mut rt = runtime(s, &link);
        rt.click("composer-input");
        key(&mut rt, Key::Text("/".into()));
        assert!(rt.find("slash-side").is_some() && rt.find("slash-btw").is_some());
        key(&mut rt, Key::Text("side Why?".into()));
        key(&mut rt, Key::Enter);
        key(&mut rt, Key::Enter);
        assert_eq!(
            link.0
                .lock()
                .unwrap()
                .iter()
                .filter(|c| matches!(c, Command::ThreadSideChat { .. }))
                .count(),
            1
        );
        let answer = reply(&rt.state);
        rt.state.apply(answer.clone());
        rt.state.apply(answer);
        let mut child = new_window(&mut rt.state, &link);
        child.frame(1.0 / 60.0);
        assert_eq!(rt.state.selected, Some("t-sqlite".into()));
        assert_eq!(child.state.selected, Some("fork".into()));
        let sent: Vec<_> = link
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|c| match c {
                Command::MessageSend { thread, text, .. } => Some((thread.clone(), text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [(ThreadId::from("fork"), "Why?".into())]);

        key(&mut rt, Key::Text("/btw One more".into()));
        key(&mut rt, Key::Enter);
        let answer = reply(&rt.state);
        rt.state.composer.set_draft("Changed my mind");
        rt.state.apply(answer);
        assert!(rt.state.windows.open.is_none());
        assert_eq!(rt.state.composer.draft.text, "Changed my mind");

        // A failed open restores the original command only into the draft it consumed.
        for typed in ["", "A new draft"] {
            rt.state.composer.set_draft("/btw Another");
            key(&mut rt, Key::Enter);
            rt.state.apply(reply(&rt.state));
            let draft = rt.state.windows.open.take().unwrap().restore.unwrap();
            assert!(rt.state.composer.draft.text.is_empty());
            rt.state.composer.set_draft(typed);
            draft.restore(&mut rt.state);
            assert_eq!(
                rt.state.composer.draft.text,
                if typed.is_empty() { "/btw Another" } else { typed }
            );
        }
    }

    #[test]
    fn a_selection_is_quoted_in_the_new_window_and_popout_leaves_the_source_open() {
        let link = Arc::new(Link::default());
        let mut s = crate::initial();
        crate::thread::scenes::quote(&mut s);
        s.composer.set_draft("Keep this draft");
        let mut rt = runtime(s, &link);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("ask-side-chat").is_some());
        rt.click("ask-side-chat");
        rt.frame(1.0 / 60.0);
        let answer = reply(&rt.state);
        rt.state.apply(answer);
        let mut child = new_window(&mut rt.state, &link);
        assert_eq!(child.state.composer.contexts[0].text, "reconnect path");
        assert!(child.state.sidebar.closed);
        let layout = crate::sidebar::Layout::new(&child.state.store.shell, &child.state.sidebar);
        assert!(
            layout
                .order
                .windows(2)
                .any(|pair| pair[0].as_str() == "t-stream" && pair[1].as_str() == "fork")
        );
        child.click("side-parent");
        child.frame(1.0 / 60.0);
        assert_eq!(child.state.selected, Some("t-stream".into()));
        child
            .state
            .store
            .shell
            .threads
            .retain(|thread| thread.id.as_str() != "t-stream");
        let orphaned = crate::sidebar::Layout::new(&child.state.store.shell, &child.state.sidebar);
        assert!(orphaned.order.iter().any(|id| id.as_str() == "fork"));
        assert_eq!(rt.state.composer.draft.text, "Keep this draft");

        rt.click("thread-menu-t-sqlite");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("menu-popout").is_some());
        rt.click("menu-popout");
        rt.frame(1.0 / 60.0);
        let second = new_window(&mut rt.state, &link);
        assert_eq!(second.state.selected, Some("t-sqlite".into()));
        assert!(second.state.composer.contexts.is_empty());
        assert_eq!(rt.state.selected, Some("t-stream".into()));
        assert!(
            !link
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|c| matches!(c, Command::MessageSend { .. }))
        );
    }
}
