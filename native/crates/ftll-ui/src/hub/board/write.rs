//! Compose on the Board. Bind drafts to the post or review the person actually saw.

use ftll_client::Update;
use ftll_design::theme::brand;
use ftll_protocol::hub::board::{self, Post, PostKind, Task, TaskStatus};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, col, el, row, text_input};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, icon,
    parts::{self, Tone},
    radius, text,
};
use crate::widgets;

#[derive(Debug)]
enum Target {
    Task(Vec<String>),
    Post(Option<String>),
    Reply(Post),
}

#[derive(Debug)]
struct Form {
    target: Target,
    title: TextEdit,
    body: TextEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    seq: u64,
    round: u32,
    ask: u64,
    updated: i64,
}

fn current_review(task: &Task) -> Option<Version> {
    let review = task.review.as_ref()?;
    (task.status == TaskStatus::InReview || review.waiting).then_some(Version {
        seq: task.seq,
        round: review.round,
        ask: review.ask,
        updated: task.updated_at,
    })
}

#[derive(Debug, Clone, Copy)]
enum Submission {
    Form,
    Grant,
    Changes,
}

#[derive(Debug, Default)]
pub(super) struct Drafts {
    form: Option<Form>,
    review: TextEdit,
    /// The task, review round, request number and last update seen when typing began.
    version: Option<Version>,
    pending: Option<(RequestId, Submission)>,
    error: Option<String>,
}

impl Drafts {
    pub(super) fn begin_review(&mut self, task: &Task, text: String) {
        self.version = current_review(task);
        self.review = TextEdit::new(text);
    }

    pub(super) fn leave_task(&mut self) {
        // A late reply must never close a different task or a new sheet.
        *self = Self::default();
    }
}

impl State {
    fn board_compose(&mut self, target: Target) {
        let drafts = &mut self.hub.board.drafts;
        if drafts.pending.is_some() || drafts.form.is_some() {
            return;
        }
        drafts.form = Some(Form {
            target,
            title: TextEdit::default(),
            body: TextEdit::default(),
        });
        drafts.error = None;
    }

    pub(super) fn board_new_task(&mut self) {
        let labels = self
            .open_captain_page()
            .map(|c| vec![c.label()])
            .unwrap_or_default();
        self.board_compose(Target::Task(labels));
    }

    pub(super) fn board_new_post(&mut self) {
        self.board_compose(Target::Post(self.hub.board.channel.clone()));
    }

    pub(super) fn board_reply(&mut self, id: u64) {
        if let Some(post) = self
            .board_page()
            .and_then(|p| p.posts.iter().find(|p| p.id == id))
            .cloned()
        {
            self.board_compose(Target::Reply(post));
        }
    }

    fn board_cancel(&mut self) {
        let d = &mut self.hub.board.drafts;
        if d.pending.is_none() {
            d.form = None;
            d.error = None;
        }
    }

    fn board_submit(&mut self, command: board::Command, action: Submission) {
        if self.hub.board.drafts.pending.is_none()
            && let Some(id) = self.send(Command::Board(command))
        {
            self.hub.board.drafts.pending = Some((id, action));
            self.hub.board.drafts.error = None;
        }
    }

    pub(super) fn board_grant(&mut self, seq: u64, ask: u64) {
        let Some(page) = self.board_page() else { return };
        if !self.board_hides_chat()
            || self.hub.board.open != Some(seq)
            || !page.detail.as_ref().is_some_and(|d| {
                d.task.seq == seq && d.task.review.as_ref().is_some_and(|r| r.waiting && r.ask == ask)
            })
        {
            return;
        }
        self.board_submit(
            board::Command::ReviewGrant {
                project: page.view.project.clone(),
                seq,
                ask,
            },
            Submission::Grant,
        );
    }

    fn board_save(&mut self) {
        let Some(project) = self
            .hub
            .board
            .project
            .clone()
            .filter(|p| self.hub.open.as_ref() == Some(p))
        else {
            return;
        };
        let d = &self.hub.board.drafts;
        if d.pending.is_some() || !self.hub.board.shown {
            return;
        }
        if let Some(form) = &d.form {
            self.board_submit(form.command(project), Submission::Form);
        } else if let Some(version) = d.version {
            let current = self
                .board_page()
                .and_then(|page| page.detail.as_ref())
                .and_then(|detail| current_review(&detail.task));
            if self.hub.board.open != Some(version.seq)
                || current != Some(version)
                || d.review.text.trim().is_empty()
            {
                return;
            }
            self.board_submit(
                board::Command::ReviewChanges {
                    project,
                    seq: version.seq,
                    expected_round: version.round,
                    expected_ask: version.ask,
                    expected_updated: version.updated,
                    body: d.review.text.trim().into(),
                },
                Submission::Changes,
            );
        }
    }

    pub(crate) fn board_reply_update(&mut self, update: &Update) {
        let d = &mut self.hub.board.drafts;
        let Some((id, action)) = &d.pending else { return };
        match update {
            Update::Failed { request, error, .. } if id == request => {
                d.error = Some(error.message.clone());
                d.pending = None;
            }
            Update::Replied {
                request,
                reply: Reply::Accepted,
            } if id == request => {
                let action = *action;
                d.pending = None;
                match action {
                    Submission::Form => d.form = None,
                    Submission::Grant => d.leave_task(),
                    Submission::Changes => self.board_open(None),
                }
            }
            _ => {}
        }
    }
}

impl Form {
    fn command(&self, project: ProjectId) -> board::Command {
        let body = self.body.text.trim().to_owned();
        match &self.target {
            Target::Task(labels) => board::Command::TaskCreate {
                project,
                title: self.title.text.trim().into(),
                body,
                priority: None,
                labels: labels.clone(),
                artifacts: Vec::new(),
                depends_on: Vec::new(),
            },
            Target::Post(channel) => board::Command::Post {
                project,
                channel: channel.clone(),
                body,
                kind: PostKind::Note,
                task: None,
                answers: None,
            },
            Target::Reply(post) => board::Command::Post {
                project,
                channel: Some(post.channel.clone()),
                body,
                kind: PostKind::Note,
                task: post.task,
                answers: Some(post.id),
            },
        }
    }
}

fn field(th: &Theme, key: &str, edit: &TextEdit, name: &str, multiline: bool) -> El {
    text_input(edit, th.text(brand::geist(14., 400., 22.)))
        .key(key.to_owned())
        .label(name.to_owned())
        .placeholder(name.to_owned(), th.ink3)
        .w_full()
        .min_h(if multiline { 100. } else { 42. })
        .return_inserts_newline(multiline)
        .px(14.)
        .py(11.)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1., th.line)
        .color(th.ink)
}

fn error(th: &Theme, drafts: &Drafts) -> Option<El> {
    drafts.error.as_ref().map(|error| {
        text::para(th, error.clone(), brand::BODY)
            .key("board-write-error")
            .color(th.ink2)
    })
}

fn visible(s: &State) -> bool {
    s.board_hides_chat() && s.hub.board.drafts.form.is_some()
}

pub(crate) fn on_key(s: &mut State, key: &KeyEvent) -> bool {
    if key.key == Key::Escape && visible(s) {
        s.board_cancel();
        return true;
    }
    false
}

pub(crate) fn overlay(s: &State, th: &Theme) -> El {
    widgets::solid_sheet(
        th,
        "board-sheet",
        "board-sheet-glass",
        |th| {
            if !visible(s) {
                return None;
            }
            let d = &s.hub.board.drafts;
            let form = d.form.as_ref()?;
            let (heading, action) = match &form.target {
                Target::Task(_) => (th.tr("New task"), th.tr("Create task")),
                Target::Post(_) => (th.tr("New post"), th.tr("Post")),
                Target::Reply(p) => (
                    th.tr("Board post"),
                    if p.waiting {
                        th.tr("Reply")
                    } else {
                        th.tr("Post reply")
                    },
                ),
            };
            let mut body = col()
                .key("board-form")
                .w(530.)
                .max_h(620.)
                .scroll(ScrollSpec { stick_bottom: false })
                .gap(18.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(text::line(th, heading, brand::geist(24., 480., 36.)).color(th.ink))
                        .child(el().grow(1.))
                        .child(
                            parts::icon_button(th, &icon::X, th.tr("Cancel"))
                                .key("board-sheet-close")
                                .on_press(State::board_cancel),
                        ),
                );
            if let Target::Reply(post) = &form.target {
                body = body
                    .child(
                        text::para(th, format!("{} · #{}", post.author, post.channel), brand::BODY)
                            .color(th.ink3),
                    )
                    .child(text::para(th, post.body.clone(), brand::BODY).color(th.ink));
            }
            let task = matches!(form.target, Target::Task(_));
            let replying = matches!(form.target, Target::Reply(_));
            if task {
                body = body.child(
                    field(th, "board-title", &form.title, th.tr("Task title"), false)
                        .read_only(d.pending.is_some())
                        .on_edit(|s: &mut State| {
                            &mut s.hub.board.drafts.form.as_mut().expect("task sheet").title
                        }),
                );
            }
            let required = if task { &form.title } else { &form.body };
            let mut save = theme::button(th, "board-submit", action, Tone::Primary);
            if d.pending.is_none() && !required.text.trim().is_empty() {
                save = save.on_press(State::board_save);
            } else {
                save = save.disabled(true).opacity(0.6);
            }
            Some(
                body.child(
                    field(
                        th,
                        "board-body",
                        &form.body,
                        if task {
                            th.tr("Description")
                        } else if replying {
                            th.tr("Write a reply…")
                        } else {
                            th.tr("Write a post…")
                        },
                        true,
                    )
                    .read_only(d.pending.is_some())
                    .on_edit(|s: &mut State| {
                        &mut s.hub.board.drafts.form.as_mut().expect("board sheet").body
                    }),
                )
                .children(error(th, d))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(9.)
                        .pt(18.)
                        .border_sides(glass::TOP, th.line)
                        .child(el().grow(1.))
                        .child(
                            theme::button(th, "board-discard", th.tr("Cancel"), Tone::Quiet)
                                .on_press(State::board_cancel),
                        )
                        .child(save),
                ),
            )
        },
        State::board_cancel,
    )
}

pub(super) fn busy(s: &State) -> bool {
    s.hub.board.drafts.pending.is_some()
}

pub(super) fn review(s: &State, th: &Theme, task: &Task) -> Option<El> {
    let version = current_review(task)?;
    let d = &s.hub.board.drafts;
    let mut send = theme::button(
        th,
        "board-request-changes",
        th.tr("Request changes"),
        Tone::Primary,
    );
    if d.pending.is_none() && !d.review.text.trim().is_empty() && d.version == Some(version) {
        send = send.on_press(State::board_save);
    } else {
        send = send.disabled(true).opacity(0.6);
    }
    let stale = !d.review.text.is_empty() && d.version.is_some_and(|v| v != version);
    let mut area = col()
        .w_full()
        .gap(8.)
        .key("board-review-notes")
        .child(text::line(th, th.tr("Reply"), brand::geist(14., 500., 21.)).color(th.ink))
        .child(
            field(
                th,
                "board-review-text",
                &d.review,
                th.tr("Add review notes…"),
                true,
            )
            .read_only(d.pending.is_some())
            .on_edit(move |s: &mut State| {
                let d = &mut s.hub.board.drafts;
                if d.review.text.is_empty() {
                    d.version = Some(version);
                }
                &mut d.review
            })
            .on_submit(|s: &mut State, _| s.board_save()),
        )
        .children(error(th, d));
    if stale && d.pending.is_none() {
        area = area
            .child(
                text::para(
                    th,
                    th.tr("This task changed. Review it before sending your note."),
                    brand::BODY,
                )
                .color(th.ink2),
            )
            .child(row().child(
                theme::button(th, "board-recheck", th.tr("Use latest review"), Tone::Secondary).on_press(
                    move |s: &mut State| {
                        s.hub.board.drafts.version = Some(version);
                        s.hub.board.drafts.error = None;
                    },
                ),
            ));
    }
    Some(
        area.child(
            row()
                .w_full()
                .center_y()
                .gap(9.)
                .pt(18.)
                .border_sides(glass::TOP, th.line)
                .child(el().grow(1.))
                .child(
                    theme::button(th, "board-review-back", th.tr("Back"), Tone::Quiet)
                        .on_press(|s: &mut State| s.board_open(None)),
                )
                .child(send),
        ),
    )
}
