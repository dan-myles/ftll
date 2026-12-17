//! Anchors come from Rune's diff, never from typed filenames or line numbers.
use crate::i18n::Translate;
use ftll_protocol::pulls::{Act, Side as GitSide};
use rune::{El, TextEdit, col, el, row, text_input};
use rune_kit::diff::{Annotation, LineRange, LineRef, Side};

use super::Pulls;
use crate::app::State;
use crate::theme::{Theme, glass, parts::Tone, radius, space, text};

const FIELD: &str = "pulls-inline-body";

#[derive(Default)]
pub struct Draft {
    pub range: Option<LineRange>,
    pub body: TextEdit,
    pub parent: Option<u64>,
}

impl Pulls {
    pub(super) fn reset_diff(&mut self) {
        self.files = Default::default();
        self.review = None;
        self.diffing = None;
        self.diff_of = None;
        self.diff_error = None;
        self.diff = Default::default();
        self.guide = Default::default();
        self.line = Draft::default();
    }

    pub(super) fn anchors(&mut self) {
        let Some(page) = self.page.as_ref() else { return };
        let paths: std::collections::HashMap<_, _> = self
            .diff
            .files()
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path(), i))
            .collect();
        let mut roots = std::collections::HashSet::new();
        let mut notes: Vec<_> = page
            .inline
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let file = *paths.get(c.path.as_str())?;
                let side = if c.side == GitSide::Left {
                    Side::Old
                } else {
                    Side::New
                };
                let at = LineRef::new(side, c.line?);
                roots
                    .insert(c.parent.unwrap_or(c.id))
                    .then(|| Annotation::new(file, at, i.to_string()))
            })
            .collect();
        if let Some(range) = self.line.range {
            notes.push(Annotation::new(range.file, range.end, FIELD));
        }
        self.diff.set_annotations(notes);
    }

    pub(super) fn start_line(&mut self, language: crate::theme::Language, mut range: LineRange) -> bool {
        if self.busy() || self.diff_of.is_none() || self.line.range.is_some() {
            return false;
        }
        if range.start.side != range.end.side {
            self.act_error = Some(language.tr("Select lines on one side of the diff.").into());
            return false;
        }
        if range.start.line > range.end.line {
            std::mem::swap(&mut range.start, &mut range.end);
        }
        if self.diff.line_text(range.file, range.end).is_none() {
            return false;
        }
        self.act_error = None;
        self.line.range = Some(range);
        self.anchors();
        true
    }

    pub(super) fn clear_line(&mut self) {
        self.line = Draft::default();
        self.anchors();
    }
}

fn post(s: &mut State) {
    let p = &s.pulls;
    let (Some(range), Some((number, head)), Some(page)) = (p.line.range, &p.diff_of, &p.page) else {
        return;
    };
    if *number != page.row.number || head != &page.head_oid {
        return;
    }
    let Some(file) = p.diff.files().get(range.file) else {
        return;
    };
    if let Some(parent) = p.line.parent {
        s.pulls_act(Act::LineReply {
            parent,
            body: p.line.body.text.trim().into(),
        });
        return;
    }
    s.pulls_act(Act::LineComment {
        head: head.clone(),
        path: file.path().into(),
        line: range.end.line,
        start: (range.start.line != range.end.line).then_some(range.start.line),
        side: if range.end.side == Side::Old {
            GitSide::Left
        } else {
            GitSide::Right
        },
        body: p.line.body.text.trim().into(),
    });
}

pub(super) fn annotation(s: &State, th: &Theme, note: &Annotation) -> El {
    let p = &s.pulls;
    let wrap = |body: El| {
        col()
            .w_full()
            .pl(space::X12 + space::X8)
            .pr(space::X3)
            .py(space::X2)
            .child(glass::card(th, body))
    };
    let content = col().w_full().px(space::X3).py(space::X2).gap(space::X2);
    if note.id == FIELD {
        let field = text_input(&p.line.body, th.text(text::UI))
            .key(FIELD)
            .label(th.tr("Line comment"))
            .placeholder(
                if p.line.parent.is_some() {
                    th.tr("Reply to this thread")
                } else {
                    th.tr("Comment on this change")
                },
                th.ink3,
            )
            .w_full()
            .color(th.ink)
            .min_h(space::X8)
            .px(space::X2)
            .py(space::X1)
            .on_edit(|s: &mut State| &mut s.pulls.line.body);
        let held = p.busy();
        return wrap(
            content
                .child(glass::well(th, row().w_full(), radius::CONTROL).child(if held {
                    field.inert()
                } else {
                    field
                }))
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(space::X2)
                        .child(super::view::action(
                            th,
                            "pulls-inline-cancel",
                            th.tr("Cancel"),
                            Tone::Quiet,
                            held,
                            |s| s.pulls.clear_line(),
                        ))
                        .child(super::view::action(
                            th,
                            "pulls-inline-post",
                            if p.line.parent.is_some() {
                                th.tr("Post reply")
                            } else {
                                th.tr("Post comment")
                            },
                            Tone::Secondary,
                            held,
                            post,
                        )),
                ),
        );
    }
    let Some(c) = note
        .id
        .parse::<usize>()
        .ok()
        .and_then(|i| p.page.as_ref()?.inline.get(i))
    else {
        return el();
    };
    let root = c.parent.unwrap_or(c.id);
    let at = LineRange::line(note.file, note.at);
    let now = s.sidebar.now();
    let page = p.page.as_ref().unwrap();
    let held = p.busy() || p.line.range.is_some();
    let mut thread = content.key(format!("pulls-note-{root}"));
    for item in page
        .inline
        .iter()
        .filter(|item| item.parent.unwrap_or(item.id) == root)
    {
        let mut byline = row()
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(
                text::line(
                    th,
                    item.author.as_deref().unwrap_or(th.tr("Someone")),
                    text::UI_STRONG,
                )
                .color(th.ink),
            )
            .children((item.at != 0).then(|| {
                text::line(
                    th,
                    crate::sidebar::threads::ago(th.language, now, item.at),
                    text::FIGURE,
                )
                .color(th.ink3)
            }));
        if item.id == c.id {
            let key = format!("pulls-reply-{root}");
            let button = if held {
                super::view::action(th, &key, th.tr("Reply"), Tone::Quiet, true, |_| {})
            } else {
                crate::theme::button(th, &key, th.tr("Reply"), Tone::Quiet).on_press_tx(
                    move |s: &mut State, tx: &mut rune::Tx| {
                        if s.pulls.start_line(s.language(), at) {
                            s.pulls.line.parent = Some(root);
                            tx.focus(FIELD, false);
                        }
                    },
                )
            };
            byline = byline.child(el().grow(1.0)).child(button);
        }
        thread = thread
            .child(byline)
            .child(text::para(th, item.body.clone(), text::UI).color(th.ink));
    }
    wrap(thread)
}
