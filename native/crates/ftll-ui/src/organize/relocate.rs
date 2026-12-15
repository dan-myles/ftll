//! Move a conversation between projects with checkouts on the same machine.

use crate::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Button, Look, Tone};
use crate::theme::{Theme, icon, motion, radius, size, space, text};
use ftll_client::Update;
use ftll_protocol::{Command, LogId, Project, ProjectId, Reply, RequestId, Thread, ThreadId};
use rune::{El, col, row};

#[derive(Debug, Default)]
pub struct Relocate {
    pub(super) picker: Option<Picker>,
    pending: Option<Pending>,
}

#[derive(Debug)]
pub(super) struct Picker {
    source: ThreadId,
    chosen: Option<ProjectId>,
}

#[derive(Debug)]
struct Pending {
    id: RequestId,
    source: ThreadId,
    target: ProjectId,
    log: Option<LogId>,
    generation: u64,
    follow: bool,
}

fn folder<'a>(p: &'a Project, t: &Thread) -> Option<&'a str> {
    if p.id == t.project || p.sidebar.archived || p.sidebar.scratch {
        return None;
    }
    match &t.machine {
        None => Some(&p.path),
        Some(id) => p
            .checkouts
            .iter()
            .find(|c| &c.machine == id)
            .map(|c| c.path.as_str()),
    }
}

impl Relocate {
    pub(crate) fn request(&self) -> Option<&RequestId> {
        self.pending.as_ref().map(|pending| &pending.id)
    }

    pub(super) fn moving(&self) -> bool {
        self.pending.is_some() && self.picker.is_some()
    }
}

impl State {
    pub(crate) fn choose_project(&mut self, source: ThreadId) {
        self.sidebar.menu = None;
        if self.organize.relocate.pending.is_some() {
            self.notice = Some(self.tr("Wait for the current move to finish.").into());
            return;
        }
        let Some(thread) = self.store.shell.thread(&source) else {
            return;
        };
        if thread.status.is_running() {
            self.notice = Some(
                self.tr("Finish or stop the current turn before moving this thread.")
                    .into(),
            );
            return;
        }
        self.organize.relocate.picker = Some(Picker { source, chosen: None });
    }

    fn submit_move_project(&mut self) {
        if self.organize.relocate.moving() {
            return;
        }
        let Some(picker) = &self.organize.relocate.picker else {
            return;
        };
        let Some(thread) = self.store.shell.thread(&picker.source) else {
            return;
        };
        let Some(project) = self
            .store
            .shell
            .projects
            .iter()
            .find(|p| Some(&p.id) == picker.chosen.as_ref() && folder(p, thread).is_some())
        else {
            return;
        };
        let source = thread.id.clone();
        let target = project.id.clone();
        let follow = self.selected.as_ref() == Some(&source);
        if follow && self.has_unsent_draft() {
            self.notice = Some(
                self.tr("Send or put aside your draft before moving this thread.")
                    .into(),
            );
            self.close_organize();
            return;
        }
        let command = Command::ThreadMoveProject {
            model: None,
            thread: source.clone(),
            project: target.clone(),
            machine: thread.machine.clone(),
        };
        if let Some(id) = self.sidebar_send(command) {
            self.organize.relocate.pending = Some(Pending {
                id,
                source,
                target,
                follow,
                log: self.store.log.clone(),
                generation: self.composer.generation,
            });
            // Keep the sheet up while the source is being retired. A draft typed
            // under it would be thrown away when ThreadDeleted clears the selection.
            self.composer.draft.focused = false;
        } else {
            self.close_organize();
        }
    }

    pub(crate) fn relocate_update(&mut self, update: &Update) {
        let request = match update {
            Update::Stream {
                topic: ftll_client::Topic::Shell,
                item: ftll_protocol::StreamItem::Event(record),
            } => {
                if let ftll_protocol::Event::ThreadDeleted { thread } = &record.event {
                    self.organize.relocate.picker.take_if(|p| &p.source == thread);
                }
                return;
            }
            Update::Disconnected { .. } => {
                self.organize.relocate.picker = None;
                return;
            }
            Update::Replied { request, .. } | Update::Failed { request, .. } => request,
            _ => return,
        };
        let Some(pending) = self.organize.relocate.pending.take_if(|p| &p.id == request) else {
            return;
        };
        self.organize.relocate.picker = None;
        let Update::Replied {
            reply: Reply::Thread { thread },
            ..
        } = update
        else {
            return;
        };
        // The deletion may already have cleared our selection by the time the reply arrives.
        let here =
            self.selected.as_ref() == Some(&pending.source) && self.composer.generation == pending.generation;
        let retired = self.selected.is_none() && self.composer.generation == pending.generation + 1;
        if pending.follow
            && (here || retired)
            && !self.has_unsent_draft()
            && thread.project == pending.target
            && self.store.log == pending.log
        {
            self.open_thread(thread.id.clone());
        }
    }
}

pub(super) fn dialog(s: &State, th: &Theme) -> Option<El> {
    let picker = s.organize.relocate.picker.as_ref()?;
    let thread = s.store.shell.thread(&picker.source)?;
    let moving = s.organize.relocate.moving();
    let mut choices = col().w_full().max_h(size::MENU).scroll(Default::default());
    let mut any = false;
    let mut ready = false;
    for project in &s.store.shell.projects {
        let Some(path) = folder(project, thread) else {
            continue;
        };
        any = true;
        let id = project.id.clone();
        let chosen = picker.chosen.as_ref() == Some(&id);
        ready |= chosen;
        let choice = row()
            .key(format!("relocate-to-{id}"))
            .role("radio")
            .label(project.name.clone())
            .checked(chosen)
            .disabled(moving)
            .focusable(true)
            .hit()
            .w_full()
            .min_h(size::ROW_TWO)
            .px(space::X3)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL)
            .child(icon::small(&icon::FOLDER, th.ink2))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(text::clipped(th, project.name.clone(), text::UI_STRONG).color(th.ink))
                    .child(text::clipped(th, path.to_owned(), text::CODE).color(th.ink2)),
            )
            .children(chosen.then(|| motion::appear(icon::small(&icon::CHECK, th.ink))))
            .on_press(move |s: &mut State| {
                if let Some(p) = &mut s.organize.relocate.picker {
                    p.chosen = Some(id.clone());
                }
            });
        choices = choices.child(if chosen {
            choice.fill(th.select)
        } else {
            motion::hover(choice, th.hover)
        });
    }
    let hint = if any {
        th.tr("Messages and attachments move. Files stay in the original folder. The thread gets a new link and a fresh agent session with no saved permissions.")
    } else {
        th.tr("Add another project on this machine to move the conversation there.")
    };
    Some(
        col()
            .key("relocate-project")
            .role("dialog")
            .label(th.tr("Move to project"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(
                text::clipped(
                    th,
                    localized!(
                        th,
                        "Move “{}” to project",
                        "Mover «{}» a un proyecto",
                        thread.title
                    ),
                    text::TITLE,
                )
                .color(th.ink),
            )
            .child(choices)
            .child(text::para(th, hint, text::UI).color(th.ink2))
            .child(
                parts::sheet_actions(th)
                    .child(
                        Button::new(th.tr("Cancel"))
                            .tone(Tone::Quiet)
                            .look(if moving { Look::Disabled } else { Look::Rest })
                            .build(th)
                            .key("relocate-cancel")
                            .on_press(State::close_organize),
                    )
                    .child(
                        // Busy keeps the label's width, so Cancel stays under the pointer.
                        Button::new(th.tr("Move thread"))
                            .tone(Tone::Primary)
                            .look(if moving {
                                Look::Busy
                            } else if ready {
                                Look::Rest
                            } else {
                                Look::Disabled
                            })
                            .build(th)
                            .key("relocate-move")
                            .disabled(!ready || moving)
                            .on_press(State::submit_move_project),
                    ),
            ),
    )
}

pub fn scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    s.choose_project("t-sqlite".into());
    s.organize.relocate.picker.as_mut().unwrap().chosen = Some("p-site".into());
}

/// Move a neighbouring thread without leaving the open conversation.
pub fn motion_scene(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_client::Topic;
    use ftll_protocol::{Event, ThreadStatus};

    crate::composer::scenes::idle(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    fn moved() -> Thread {
        crate::scenes::thread(
            "t-moved",
            "p-site",
            "Split the protocol into modules",
            ThreadStatus::Idle,
        )
    }
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(|s| s.choose_project("t-proto".into()))),
        (
            0.8,
            Step::Act(|s| {
                if let Some(picker) = &mut s.organize.relocate.picker {
                    picker.chosen = Some("p-site".into());
                }
            }),
        ),
        (1.3, Step::Act(State::submit_move_project)),
        // A reply can beat the shell batch. The old row leaves in the same
        // batch as the imported thread, with a fresh id at its destination.
        (
            1.8,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: s.organize.relocate.request()?.clone(),
                    reply: Reply::Thread { thread: moved() },
                })
            }),
        ),
        (
            1.9,
            Step::update(event(
                Topic::Shell,
                10,
                Event::ThreadDeleted {
                    thread: "t-proto".into(),
                },
            )),
        ),
        (
            1.9,
            Step::update(event(
                Topic::Shell,
                11,
                Event::ThreadImported {
                    thread: moved(),
                    runs: vec![],
                    items: vec![],
                },
            )),
        ),
    ]));
}
