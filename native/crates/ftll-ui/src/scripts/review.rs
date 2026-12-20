//! Review comments on diff lines. Select lines in the Diff tab (or press a line's "+"), write a
//! comment under them, and it waits in the composer as a chip; the next message carries every
//! waiting comment of its thread as context (each with its file, its lines and their text), and
//! the chip clears. Comments are this app's until sent: nothing reaches a machine before.
//!
//! The diff shows each comment as an annotation under its last line, by file path, so a diff
//! that loads again (a turn ended, another kind chosen) shows them where they still apply.

use crate::i18n::Translate;
use crate::theme::font;
use std::collections::HashMap;

use ftll_protocol::ThreadId;
use rune::{El, TextEdit, Tx, col, row, text_input};
use rune_kit::diff::{Annotation, LineRange, LineRef, Side};

use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, motion, radius, size, space, text};

/// The longest excerpt a comment carries, in characters.
pub const EXCERPT: usize = 4 * 1024;
/// The most comments a thread holds before sending.
pub const MAX: usize = 50;
/// The annotation id of the comment being written.
const DRAFT: &str = "review-draft";

/// One comment on lines of a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Comment {
    pub id: u64,
    pub path: String,
    pub side: Side,
    pub start: u32,
    pub end: u32,
    pub text: String,
    /// The lines it is about, as the diff showed them.
    pub excerpt: String,
}

impl Comment {
    pub fn lines(&self) -> String {
        if self.start == self.end {
            format!("line {}", self.start)
        } else {
            format!("lines {} to {}", self.start, self.end)
        }
    }
}

/// The comment being written.
#[derive(Debug, Clone)]
pub struct Draft {
    pub thread: ThreadId,
    pub path: String,
    pub range: LineRange,
    pub field: TextEdit,
}

#[derive(Debug, Default)]
pub struct Review {
    pub(super) sheet: Option<Comments>,
    sending: HashMap<ftll_protocol::RequestId, (Comments, Vec<Comment>)>,
    notes: HashMap<ThreadId, TextEdit>,
    pub comments: HashMap<ThreadId, Vec<Comment>>,
    pub draft: Option<Draft>,
    next: u64,
}

impl Review {
    pub fn of(&self, thread: &ThreadId) -> &[Comment] {
        self.comments.get(thread).map(Vec::as_slice).unwrap_or_default()
    }
}

fn excerpt(s: &State, range: &LineRange) -> String {
    let Some(file) = s.git.diff.files().get(range.file) else {
        return String::new();
    };
    let (lo, hi) = if range.start.line <= range.end.line {
        (range.start, range.end)
    } else {
        (range.end, range.start)
    };
    let side = hi.side;
    let mut out = String::new();
    for n in lo.line..=hi.line {
        if let Some(line) = file.line_text(LineRef::new(side, n)) {
            out.push_str(line.trim_end_matches('\n'));
            out.push('\n');
        }
        if out.chars().count() > EXCERPT {
            out = out.chars().take(EXCERPT).collect();
            break;
        }
    }
    out
}

impl State {
    /// Starts a comment on `range` of the diff showing.
    pub fn review_start(&mut self, range: LineRange, tx: &mut Tx) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let Some(path) = self.git.diff.files().get(range.file).map(|f| f.path().to_owned()) else {
            return;
        };
        self.scripts.review.draft = Some(Draft {
            thread,
            path,
            range,
            field: TextEdit::default(),
        });
        self.review_sync();
        tx.focus(DRAFT, false);
    }

    pub fn review_cancel(&mut self) {
        self.scripts.review.draft = None;
        self.review_sync();
    }

    /// Keeps the comment being written, for the next message.
    pub fn review_save(&mut self) {
        let Some(draft) = self.scripts.review.draft.take() else {
            return;
        };
        let words = draft.field.text.trim().to_owned();
        if words.is_empty() {
            self.review_sync();
            return;
        }
        let (lo, hi) = if draft.range.start.line <= draft.range.end.line {
            (draft.range.start, draft.range.end)
        } else {
            (draft.range.end, draft.range.start)
        };
        let excerpt = excerpt(self, &draft.range);
        let review = &mut self.scripts.review;
        review.next += 1;
        let comment = Comment {
            id: review.next,
            path: draft.path,
            side: hi.side,
            start: lo.line,
            end: hi.line,
            text: words,
            excerpt,
        };
        let list = review.comments.entry(draft.thread).or_default();
        if list.len() < MAX {
            list.push(comment);
        }
        self.review_sync();
    }

    pub fn review_remove(&mut self, id: u64) {
        if let Some(thread) = &self.selected
            && let Some(list) = self.scripts.review.comments.get_mut(thread)
        {
            list.retain(|c| c.id != id);
        }
        self.review_sync();
    }

    /// Drops every comment waiting in the selected thread.
    pub fn review_clear(&mut self) {
        if let Some(thread) = &self.selected {
            self.scripts.review.comments.remove(thread);
            self.scripts.review.notes.remove(thread);
        }
        self.review_sync();
    }

    /// The selected thread's comments under their lines in the diff showing. Costs a pass over
    /// the diff's files: run on a change of comments or of the diff, never per frame.
    pub(crate) fn review_sync(&mut self) {
        let Some(thread) = self.selected.clone() else {
            self.git.diff.set_annotations(Vec::new());
            return;
        };
        let index: HashMap<&str, usize> = self
            .git
            .diff
            .files()
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path(), i))
            .collect();
        let mut annotations: Vec<Annotation> = self
            .scripts
            .review
            .of(&thread)
            .iter()
            .filter_map(|c| {
                let file = *index.get(c.path.as_str())?;
                Some(Annotation::new(
                    file,
                    LineRef::new(c.side, c.end),
                    format!("review-{}", c.id),
                ))
            })
            .collect();
        if let Some(draft) = &self.scripts.review.draft
            && draft.thread == thread
            && let Some(&file) = index.get(draft.path.as_str())
        {
            let at = if draft.range.start.line <= draft.range.end.line {
                draft.range.end
            } else {
                draft.range.start
            };
            annotations.push(Annotation::new(file, at, DRAFT));
        }
        self.git.diff.set_annotations(annotations);
    }

    /// `text` with the thread's waiting comments after it, as context for the agent.
    pub(crate) fn review_text(&self, thread: &ThreadId, text: String) -> String {
        let comments = self.scripts.review.of(thread);
        if comments.is_empty() {
            return text;
        }
        let mut out = text;
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str("Review comments on the diff:\n");
        for c in comments {
            out.push_str(&format!("\n- {} ({}): {}\n", c.path, c.lines(), c.text));
            if !c.excerpt.is_empty() {
                out.push_str("  ```\n");
                for line in c.excerpt.lines() {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push_str("  ```\n");
            }
        }
        out
    }

    /// The message carrying the thread's comments went: they are let go of.
    pub(crate) fn review_sent(&mut self, thread: &ThreadId) {
        if self.scripts.review.comments.remove(thread).is_some() {
            self.scripts.review.notes.remove(thread);
            self.review_sync();
        }
    }
}

/// What the diff draws under a line: the comment being written, or a waiting one.
pub fn annotation(s: &State, th: &Theme, a: &Annotation) -> El {
    if a.id == DRAFT
        && let Some(draft) = &s.scripts.review.draft
    {
        let field = text_input(&draft.field, th.text(text::UI))
            .key(DRAFT)
            .label(th.tr("Review comment"))
            .placeholder(th.tr("Comment on these lines"), th.ink3)
            .color(th.ink)
            .w_full()
            .min_h(space::X8)
            .px(space::X2)
            .py(space::X1)
            .on_edit(|s: &mut State| match &mut s.scripts.review.draft {
                Some(draft) => &mut draft.field,
                None => &mut s.git.scratch,
            })
            .on_submit(|s: &mut State, _| s.review_save());
        return col()
            .key("review-draft-box")
            .w_full()
            .px(space::X3)
            .py(space::X2)
            .gap(space::X2)
            .child(glass::well(th, row().w_full(), radius::CONTROL).child(field))
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .justify_end()
                    .child(
                        theme::button(th, "review-cancel", th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::review_cancel),
                    )
                    .child(
                        theme::button(th, "review-add", th.tr("Add comment"), Tone::Secondary)
                            .on_press(State::review_save),
                    ),
            );
    }
    let Some(id) = a.id.strip_prefix("review-").and_then(|n| n.parse::<u64>().ok()) else {
        return rune::el();
    };
    let Some(comment) = s
        .selected
        .as_ref()
        .and_then(|t| s.scripts.review.of(t).iter().find(|c| c.id == id))
    else {
        return rune::el();
    };
    row()
        .key(format!("review-comment-{id}"))
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .gap(space::X2)
        .center_y()
        .child(icon::small(&icon::MESSAGES_SQUARE, th.ink3))
        .child(
            text::para(th, comment.text.clone(), text::UI)
                .color(th.ink)
                .grow(1.0)
                .shrink(),
        )
        .child(
            parts::icon_button_at(th, &icon::X, th.tr("Remove comment"), size::CHIP)
                .key(format!("review-remove-{id}"))
                .on_press(move |s: &mut State| s.review_remove(id)),
        )
}

/// The composer's context-strip chip while the thread has comments waiting: how many, and a way
/// to drop them, in the same pill as an attachment.
pub fn chip(s: &State, th: &Theme) -> Option<El> {
    let thread = s.selected.as_ref()?;
    let n = s.scripts.review.of(thread).len();
    if n == 0 {
        return None;
    }
    let label = format!("{n} {}", th.tr(if n == 1 { "comment" } else { "comments" }));
    Some(
        glass::well(
            th,
            row()
                .key("review-chip")
                .role("button")
                .focusable(true)
                .hit()
                .on_press(State::open_review)
                .label(localized!(th, "Review, {label}", "Revisión, {label}"))
                .h(size::PILL)
                .pl(space::X2)
                .gap(space::X1 + 2.0)
                .center_y(),
            radius::CHIP,
        )
        .child(text::line(th, th.tr("Review"), text::FIGURE).color(th.ink3))
        .child(text::line(th, label, text::UI).color(th.ink))
        .child(
            motion::hover(
                row()
                    .key("review-chip-clear")
                    .role("button")
                    .label(th.tr("Drop the review comments"))
                    .hit()
                    .size(size::PILL, size::PILL)
                    .center()
                    .radius(radius::CHIP),
                th.hover,
            )
            .child(parts::glyph(parts::Glyph::Close, th.ink3))
            .on_press(State::review_clear),
        ),
    )
}

/// Sending just the review leaves the composer's draft and attachments alone.
#[derive(Debug)]
pub(super) struct Comments {
    thread: ThreadId,
    pub(super) note: TextEdit,
    error: Option<String>,
}

impl State {
    pub(crate) fn open_review(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if !self.scripts.review.of(&thread).is_empty() && self.scripts.review.sheet.is_none() {
            let note = self.scripts.review.notes.remove(&thread).unwrap_or_default();
            self.scripts.review.sheet = Some(Comments {
                thread,
                note,
                error: None,
            });
        }
    }

    pub(super) fn close_review(&mut self) {
        self.scripts.review.sheet = None;
    }

    pub(super) fn send_review(&mut self) {
        use ftll_protocol::{
            Command,
            composer::{Delivery, MAX_PROMPT_CHARS},
        };
        let Some(dialog) = self.scripts.review.sheet.as_ref() else {
            return;
        };
        if self.selected.as_ref() != Some(&dialog.thread) || self.scripts.review.of(&dialog.thread).is_empty()
        {
            return;
        }
        let thread = dialog.thread.clone();
        let text = self.review_text(&thread, dialog.note.text.trim().to_owned());
        if text.chars().count() > MAX_PROMPT_CHARS {
            let error = localized!(
                self,
                "Shorten the review to {MAX_PROMPT_CHARS} characters.",
                "Acorta la revisión a {MAX_PROMPT_CHARS} caracteres."
            );
            self.scripts.review.sheet.as_mut().unwrap().error = Some(error);
            return;
        }
        let Some(request) = self.send(Command::MessageSend {
            thread: thread.clone(),
            text,
            attachments: Vec::new(),
            delivery: Delivery::Queue,
        }) else {
            self.scripts.review.sheet.as_mut().unwrap().error = self.notice.clone();
            return;
        };
        // The link retries unanswered requests on reconnect. While the outcome is
        // unknown, keep these comments out of subsequent composer messages.
        let review = &mut self.scripts.review;
        let dialog = review.sheet.take().unwrap();
        let comments = review.comments.remove(&thread).unwrap_or_default();
        review.sending.insert(request, (dialog, comments));
        self.review_sync();
    }

    pub(crate) fn review_reply(
        &mut self,
        request: &ftll_protocol::RequestId,
        reply: Option<&ftll_protocol::Reply>,
    ) {
        let review = &mut self.scripts.review;
        let Some((dialog, mut comments)) = review.sending.remove(request) else {
            return;
        };
        if reply.is_none() {
            let waiting = review.comments.entry(dialog.thread.clone()).or_default();
            comments.append(waiting);
            *waiting = comments;
            review.notes.insert(dialog.thread, dialog.note);
            self.review_sync();
        }
    }
}

pub(super) fn comments(s: &State, th: &Theme) -> Option<El> {
    use ftll_design::theme::brand;
    let dialog = s.scripts.review.sheet.as_ref()?;
    let title = localized!(th, "Review comments", "Comentarios de revisión");
    let mut list = col()
        .w_full()
        .key("review-list")
        .max_h(210.)
        .scroll(rune::ScrollSpec { stick_bottom: false });
    for comment in s.scripts.review.of(&dialog.thread) {
        let path = &comment.path;
        let line = comment.start;
        list = list.child(
            col()
                .key(format!("review-note-{}", comment.id))
                .w_full()
                .py(12.)
                .min_h(70.)
                .gap(3.)
                .border_sides(glass::TOP, th.line)
                .child(
                    text::clipped(
                        th,
                        localized!(th, "You · {path}:{line}", "Tú · {path}:{line}"),
                        text::TURN_TITLE,
                    )
                    .color(th.ink),
                )
                .child(
                    text::para(th, comment.text.clone(), text::TURN_DETAIL)
                        .wrap_anywhere()
                        .color(th.ink2),
                ),
        );
    }
    let note = localized!(th, "Comment", "Comentario");
    let input = text_input(&dialog.note, th.text(text::ACTIVITY))
        .key("review-note")
        .label(note.clone())
        .w_full()
        .min_h(100.)
        .max_h(140.)
        .px(14.)
        .py(11.)
        .color(th.ink)
        .on_edit(|s: &mut State| match &mut s.scripts.review.sheet {
            Some(sheet) => &mut sheet.note,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.send_review());
    Some(
        col()
            .key("review-sheet")
            .w(520.)
            .padding(4.)
            .gap(21.)
            .child(text::para(th, title, text::IMAGE_TITLE).color(th.ink))
            .child(list)
            .child(
                col()
                    .w_full()
                    .gap(8.)
                    .child(text::line(th, note, font::LABEL).color(th.ink))
                    .child(glass::well(th, row().w_full(), brand::RADIUS_FIELD).child(input)),
            )
            .children(
                dialog
                    .error
                    .as_ref()
                    .map(|error| text::para(th, error.clone(), text::ACTIVITY).color(th.fail)),
            )
            .child(
                crate::git::workspace::footer(th)
                    .child(
                        theme::button(th, "review-close", th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::close_review),
                    )
                    .child(
                        theme::button_keys(
                            th,
                            "review-send",
                            &localized!(th, "Send to thread", "Enviar al hilo"),
                            Tone::Primary,
                            parts::Keys::CmdReturn,
                        )
                        .disabled(s.selected.as_ref() != Some(&dialog.thread))
                        .on_press(State::send_review),
                    ),
            ),
    )
}
