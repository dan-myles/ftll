//! Walk the current patch one file at a time. Generated stops can reorder and
//! explain the first changes. The rest of the patch stays in the tour.
use super::{
    Pulls, Tab,
    view::{action, note},
};
use crate::i18n::Translate;
use crate::{
    app::State,
    theme::{self, Theme, glass, motion, parts::Tone, space, text},
};
use ftll_protocol::{Command, Reply, RequestId, pulls};
use rune::{El, Tx, col, el, row};
use rune_kit::diff::{FileDiff, LineRef, Side};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Guide {
    order: Vec<usize>,
    notes: HashMap<usize, pulls::Stop>,
    seen: HashSet<usize>,
    index: usize,
    pub writing: Option<RequestId>,
    error: Option<String>,
}

impl Guide {
    pub(super) fn from_files(files: &[FileDiff]) -> Self {
        Self {
            order: (0..files.len()).collect(),
            ..Self::default()
        }
    }
}

impl Pulls {
    pub(super) fn guide_reply(&mut self, language: crate::theme::Language, outcome: Result<&Reply, String>) {
        self.guide.writing = None;
        let stops = match outcome {
            Ok(Reply::Pulls(pulls::Reply::Guide { head, stops }))
                if self.diff_of.as_ref().is_some_and(|(_, oid)| oid == head) =>
            {
                stops
            }
            Err(message) => {
                self.guide.error = Some(message);
                return;
            }
            _ => return,
        };
        let mut notes = HashMap::new();
        let mut order = Vec::new();
        for stop in stops {
            if let Some(file) = self.diff.file_index(&stop.path)
                && notes.insert(file, stop.clone()).is_none()
            {
                order.push(file);
            }
        }
        if notes.is_empty() {
            self.guide.error = Some(
                language
                    .tr("The guide didn’t match this diff. Refresh the pull request.")
                    .into(),
            );
            return;
        }
        order.extend((0..self.diff.files().len()).filter(|file| !notes.contains_key(file)));
        self.guide.order = order;
        self.guide.notes = notes;
        self.guide.index = 0;
        self.guide.error = None;
    }
}

pub(super) fn write(s: &mut State) {
    let Some(thread) = s.current_thread() else { return };
    let p = &s.pulls;
    let Some((number, head)) = &p.diff_of else { return };
    if p.open.as_ref() != Some(&thread.project) || p.guide.writing.is_some() || p.busy() {
        return;
    }
    let command = Command::Pulls(pulls::Command::Guide {
        project: thread.project.clone(),
        thread: thread.id.clone(),
        number: *number,
        head: head.clone(),
    });
    s.pulls.guide.error = None;
    s.pulls.guide.writing = s.send(command);
}

pub(super) fn step(s: &mut State, next: bool) {
    let guide = &mut s.pulls.guide;
    if next {
        guide.index = (guide.index + 1).min(guide.order.len().saturating_sub(1));
    } else {
        guide.index = guide.index.saturating_sub(1);
    }
}

pub(super) fn view(s: &State, th: &Theme) -> El {
    let p = &s.pulls;
    let guide = &p.guide;
    if let Some(error) = &p.diff_error {
        return note(th, "pulls-guide-error", th.tr("Couldn’t read the diff"), error);
    }
    let Some((_, head)) = &p.diff_of else {
        return note(
            th,
            "pulls-guide-loading",
            th.tr("Loading"),
            th.tr("Reading the changes on GitHub."),
        );
    };
    let Some(&file) = guide.order.get(guide.index) else {
        return note(
            th,
            "pulls-guide-empty",
            th.tr("No changes to review"),
            th.tr("This diff has no files."),
        );
    };
    let patch = &p.diff.files()[file];
    let generated = guide.notes.get(&file);
    let count = guide.order.len();
    let held = guide.writing.is_some();
    // Reserve each control’s widest label in the current language, including
    // when the row wraps. The next press should land on the same button.
    let width = |labels: &[&str]| {
        labels
            .iter()
            .map(|label| rune::text::measure(label, &[], th.text(text::UI_STRONG), None).0)
            .fold(0.0, f32::max)
            + space::X8
    };
    let titles = [
        th.tr("Write guide"),
        th.tr("Rewrite guide"),
        th.tr("Writing guide…"),
    ];
    let title = if held {
        titles[2]
    } else if guide.notes.is_empty() {
        titles[0]
    } else {
        titles[1]
    };
    let can_write = s
        .current_thread()
        .is_some_and(|t| Some(&t.project) == p.open.as_ref());
    let status = localized!(
        th,
        "{} of {count}  ·  {} reviewed  ·  {}",
        "{} de {count}  ·  Revisados: {}  ·  {}",
        guide.index + 1,
        guide.seen.len(),
        head.chars().take(8).collect::<String>()
    );
    let top = row()
        .key("pulls-guide-progress")
        .w_full()
        .center_y()
        .gap(space::X2)
        .child(
            text::clipped(th, status, text::UI_STRONG)
                .color(th.ink2)
                .grow(1.0)
                .shrink(),
        )
        .children(can_write.then(|| {
            action(
                th,
                "pulls-guide-write",
                title,
                Tone::Secondary,
                held || p.busy(),
                write,
            )
            .min_w(width(&titles))
        }));
    // Retire the whole stop before revealing its replacement. Two sets of
    // code showing through one another are unreadable even for a frame.
    let mut body = col()
        .key(format!("pulls-guide-stop-{file}-{}", generated.is_some()))
        .w_full()
        .gap(space::X3);
    if let Some(error) = &guide.error {
        body = body.child(
            text::para(th, error.clone(), text::UI)
                .key("pulls-guide-failed")
                .color(th.ink2),
        );
    }
    if guide.notes.is_empty() {
        let hint = if held {
            th.tr("Reading the diff. You can keep reviewing.")
        } else if can_write {
            th.tr("Write guide sends excerpts from up to 20 files to the text model for a reading order and review questions.")
        } else {
            th.tr("Select a thread in this project to add a guide from its model.")
        };
        body = body.child(
            text::para(th, hint, text::UI)
                .key("pulls-guide-info")
                .color(th.ink2),
        );
    } else if generated.is_none() {
        body = body.child(
            text::line(th, th.tr("Remaining changes"), text::UI_STRONG)
                .key("pulls-guide-rest")
                .color(th.ink2),
        );
    }
    if p.diff_cut || p.diff_missing > 0 {
        body = body.child(
            text::para(
                th,
                th.tr("Some patches are unavailable. Open the pull request on GitHub for the full diff."),
                text::UI,
            )
            .color(th.ink2),
        );
    }
    if let Some(stop) = generated {
        body = body
            .child(
                text::para(th, stop.title.clone(), text::TITLE)
                    .key("pulls-guide-title")
                    .color(th.ink),
            )
            .child(
                text::para(th, stop.note.clone(), text::READ)
                    .key("pulls-guide-note")
                    .color(th.ink),
            );
    }
    let mut excerpt = glass::card(
        th,
        col()
            .key("pulls-guide-excerpt")
            .w_full()
            .gap(space::X1)
            .px(space::X3)
            .py(space::X3),
    )
    .child(
        text::para(th, patch.path().to_owned(), text::CODE)
            .color(th.ink)
            .pb(space::X2),
    );
    let mut anchor = None;
    if let Some(hunk) = patch.hunks.first() {
        let first = hunk
            .lines
            .iter()
            .position(|l| l.old.is_none() || l.new.is_none())
            .unwrap_or(0);
        if let Some(line) = hunk.lines.get(first) {
            anchor = line
                .new
                .map(|n| LineRef::new(Side::New, n))
                .or_else(|| line.old.map(|n| LineRef::new(Side::Old, n)));
        }
        if !hunk.section.is_empty() {
            excerpt = excerpt.child(text::clipped(th, hunk.section.clone(), text::CODE).color(th.ink2));
        }
        for line in hunk.lines.iter().skip(first.saturating_sub(1)).take(7) {
            let sign = match (line.old, line.new) {
                (None, _) => "+",
                (_, None) => "−",
                _ => " ",
            };
            let n = line.new.or(line.old).unwrap_or_default();
            excerpt = excerpt.child(
                text::clipped(
                    th,
                    format!(
                        "{n:>4}  {sign} {}",
                        line.text.chars().take(240).collect::<String>()
                    ),
                    text::CODE,
                )
                .color(th.ink),
            );
        }
    } else {
        excerpt = excerpt.child(text::line(th, th.tr("No text excerpt available"), text::UI).color(th.ink2));
    }
    let seen = guide.seen.contains(&file);
    let last = guide.index + 1 == count;
    let mark = [th.tr("Mark reviewed"), th.tr("Mark unread")];
    let next = [th.tr("Next"), th.tr("Conversation")];
    let controls = row()
        .key("pulls-guide-controls")
        .w_full()
        .gap(space::X1)
        .center_y()
        .flex_wrap()
        .child(
            theme::button(th, "pulls-guide-open", th.tr("Open diff"), Tone::Secondary).on_press_tx(
                move |s: &mut State, tx: &mut Tx| {
                    s.pulls_tab(Tab::Files);
                    if let Some(at) = anchor {
                        s.pulls.diff.scroll_to_line(file, at, tx);
                        s.pulls
                            .diff
                            .set_selection(Some(rune_kit::diff::LineRange::line(file, at)));
                    } else {
                        s.pulls.diff.scroll_to_file(file, tx);
                    }
                },
            ),
        )
        .child(
            action(
                th,
                "pulls-guide-mark",
                mark[usize::from(seen)],
                Tone::Quiet,
                false,
                move |s| {
                    let seen = &mut s.pulls.guide.seen;
                    if !seen.remove(&file) {
                        seen.insert(file);
                    }
                },
            )
            .min_w(width(&mark)),
        )
        .child(
            row()
                .grow(1.0)
                .center_y()
                .gap(space::X1)
                .child(el().grow(1.0))
                .child(action(
                    th,
                    "pulls-guide-back",
                    th.tr("Previous"),
                    Tone::Quiet,
                    guide.index == 0,
                    |s| step(s, false),
                ))
                .child(
                    action(
                        th,
                        "pulls-guide-next",
                        next[usize::from(last)],
                        Tone::Secondary,
                        false,
                        move |s| {
                            if last {
                                s.pulls_tab(Tab::Conversation);
                            } else {
                                step(s, true);
                            }
                        },
                    )
                    .min_w(width(&next)),
                ),
        );
    col()
        .key("pulls-guide")
        .w_full()
        .gap(space::X3)
        .child(top)
        .child(controls)
        .child(motion::screen(body.child(excerpt)))
}
