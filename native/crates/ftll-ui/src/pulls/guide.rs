//! Walk the current patch one file at a time. Generated stops can reorder and
//! explain the first changes. The rest of the patch stays in the tour.
use super::{
    Pulls, Tab, detail,
    view::{action, note},
};
use crate::i18n::Translate;
use crate::theme::font;
use crate::{
    app::State,
    theme::{self, Theme, glass, icon, motion, parts::Tone, radius, space, text, tint},
};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{Command, Reply, RequestId, pulls};
use rune::{El, Tx, col, el, row};
use rune_kit::diff::{FileDiff, LineRef, Side};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Guide {
    order: Vec<usize>,
    notes: HashMap<usize, pulls::Stop>,
    pub(super) seen: HashSet<usize>,
    index: usize,
    pub writing: Option<RequestId>,
    error: Option<String>,
}

impl Guide {
    pub(super) fn toggle(&mut self, file: usize) {
        if !self.seen.remove(&file) {
            self.seen.insert(file);
        }
    }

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

impl State {
    pub(crate) fn pulls_step_guide(&mut self) {
        if self.pulls.guide.index + 1 >= self.pulls.guide.order.len() {
            self.pulls_tab(Tab::Conversation);
        } else {
            step(self, true);
        }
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
            th.tr("Loading changes."),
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
    let write_button = can_write.then(|| {
        action(
            th,
            "pulls-guide-write",
            title,
            if p.detail { Tone::Quiet } else { Tone::Secondary },
            held || p.busy(),
            write,
        )
        .min_w(width(&titles))
    });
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
                th.tr("Open the pull request in your browser to see the full diff."),
                text::UI,
            )
            .color(th.ink2),
        );
    }
    let (excerpt, anchor) = excerpt(th, p, patch);
    let mut stop = col().w_full().gap(if p.detail { 20. } else { 12. });
    if let Some(generated) = generated {
        stop = stop
            .child(
                text::para(
                    th,
                    &generated.title,
                    if p.detail { text::GUIDE_TITLE } else { text::TITLE },
                )
                .wrap_anywhere()
                .key("pulls-guide-title")
                .color(th.ink),
            )
            .child(
                text::para(
                    th,
                    &generated.note,
                    if p.detail { text::REPLY } else { text::READ },
                )
                .wrap_anywhere()
                .key("pulls-guide-note")
                .color(th.ink),
            );
    } else if p.detail {
        let title = if count == 1 {
            localized!(th, "Review the change", "Revisa el cambio")
        } else {
            localized!(
                th,
                "Follow the change across {count} files",
                "Sigue el cambio en {count} archivos"
            )
        };
        stop = stop.child(text::para(th, title, text::GUIDE_TITLE).color(th.ink));
        if let Some(next) = guide.order.get(guide.index + 1) {
            let next = p.diff.files()[*next].path();
            stop = stop.child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Review the highlighted lines, then check {next}.",
                        "Revisa las líneas resaltadas y luego {next}."
                    ),
                    text::REPLY,
                )
                .wrap_anywhere()
                .color(th.ink2),
            );
        }
    }
    stop = stop.child(excerpt);
    let seen = guide.seen.contains(&file);
    let last = guide.index + 1 == count;
    let mark = [th.tr("Mark reviewed"), th.tr("Mark unread")];
    let next = [th.tr("Next"), th.tr("Conversation")];
    let open = theme::button(
        th,
        "pulls-guide-open",
        th.tr("Open diff"),
        if p.detail { Tone::Quiet } else { Tone::Secondary },
    )
    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
        s.pulls_tab(Tab::Files);
        s.pulls.files.current = file;
        s.pulls.diff.set_collapsed(file, false);
        if let Some(at) = anchor {
            s.pulls.diff.scroll_to_line(file, at, tx);
            s.pulls
                .diff
                .set_selection(Some(rune_kit::diff::LineRange::line(file, at)));
        } else {
            s.pulls.diff.scroll_to_file(file, tx);
        }
    });
    let mark = action(
        th,
        "pulls-guide-mark",
        mark[usize::from(seen)],
        Tone::Quiet,
        false,
        move |s| s.pulls.guide.toggle(file),
    )
    .min_w(width(&mark));
    let back = action(
        th,
        "pulls-guide-back",
        th.tr("Previous"),
        Tone::Quiet,
        guide.index == 0,
        |s| step(s, false),
    );
    let advance = State::pulls_step_guide;
    if p.detail {
        let colors = palette(th);
        let path = patch.path();
        let label = localized!(
            th,
            "{} of {count} / {path}",
            "{} de {count} / {path}",
            guide.index + 1
        );
        let progress = row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                text::clipped(th, label, brand::SECTION)
                    .grow(1.)
                    .shrink()
                    .color(colors.foreground),
            )
            .children((!last).then(|| {
                let next = localized!(th, "Next file →", "Archivo siguiente →");
                motion::hover(
                    row()
                        .key("pulls-guide-forward")
                        .role("button")
                        .label(next.clone())
                        .focusable(true)
                        .hit()
                        .child(text::line(th, next, text::TURN_META).color(colors.muted_foreground))
                        .on_press(advance),
                    colors.accent,
                )
            }));
        let footer = detail::footer(th)
            .child(open)
            .child(mark)
            .children(write_button)
            .child(el().grow(1.))
            .children((guide.index > 0).then_some(back))
            .child(
                detail::control(
                    th,
                    "pulls-guide-exit",
                    localized!(th, "Exit guide", "Salir de la guía"),
                    detail::Button::Quiet,
                )
                .on_press(|s: &mut State| s.pulls_tab(Tab::Conversation)),
            )
            .child(
                detail::control(
                    th,
                    "pulls-guide-next",
                    if last {
                        th.tr("Overview").into()
                    } else {
                        localized!(th, "Next file", "Archivo siguiente")
                    },
                    detail::Button::Default,
                )
                .on_press(advance),
            );
        return col()
            .w_full()
            .gap(20.)
            .child(progress)
            .child(motion::screen(
                stop.key(format!("guide-file-{file}-{}", generated.is_some())),
            ))
            .child(body)
            .child(footer);
    }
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
                .grow(1.)
                .shrink(),
        )
        .children(write_button);
    let controls = row()
        .key("pulls-guide-controls")
        .w_full()
        .gap(space::X1)
        .center_y()
        .flex_wrap()
        .child(open)
        .child(mark)
        .child(el().grow(1.))
        .child(back)
        .child(
            action(
                th,
                "pulls-guide-next",
                next[usize::from(last)],
                Tone::Secondary,
                false,
                advance,
            )
            .min_w(width(&next)),
        );
    col()
        .key("pulls-guide")
        .w_full()
        .gap(space::X3)
        .child(top)
        .child(controls)
        .child(motion::screen(body.child(stop)))
}

fn excerpt(th: &Theme, p: &Pulls, patch: &FileDiff) -> (El, Option<LineRef>) {
    let colors = palette(th);
    let path = patch.path();
    let file = p
        .page
        .as_ref()
        .and_then(|page| page.files.iter().find(|f| f.path == path));
    let header = row()
        .w_full()
        .h(52.)
        .px(16.)
        .gap(13.)
        .center_y()
        .border_sides(glass::BOTTOM, colors.border)
        .child(icon::icon(&icon::FILE_TEXT, colors.muted_foreground))
        .child(
            text::clipped(th, path.to_owned(), font::LABEL)
                .grow(1.)
                .shrink()
                .color(colors.foreground),
        )
        .children(file.map(|f| {
            row()
                .gap(12.)
                .child(text::line(th, format!("+{}", f.additions), text::TURN_META).color(colors.live))
                .child(text::line(th, format!("−{}", f.deletions), text::TURN_META).color(colors.destructive))
        }));
    let card = col()
        .key("pulls-guide-excerpt")
        .w_full()
        .radius(radius::PATCH)
        .border(1., colors.border)
        .child(header);
    let mut lines = col().w_full().py(12.);
    let Some(hunk) = patch.hunks.first() else {
        return (
            card.child(
                lines.child(
                    text::line(th, th.tr("No text excerpt available"), text::UI)
                        .px(16.)
                        .color(th.ink2),
                ),
            ),
            None,
        );
    };
    if !p.detail && !hunk.section.is_empty() {
        lines = lines.child(
            text::clipped(th, &hunk.section, text::CODE)
                .px(10.)
                .color(colors.muted_foreground),
        );
    }
    let first = hunk
        .lines
        .iter()
        .position(|l| l.old.is_none() || l.new.is_none())
        .unwrap_or(0);
    let anchor = hunk.lines.get(first).and_then(|line| {
        line.new
            .map(|n| LineRef::new(Side::New, n))
            .or_else(|| line.old.map(|n| LineRef::new(Side::Old, n)))
    });
    for line in hunk.lines.iter().skip(first.saturating_sub(1)).take(7) {
        let (sign, ink) = match (line.old, line.new) {
            (None, _) => ("+", colors.live),
            (_, None) => ("−", colors.destructive),
            _ => (" ", colors.foreground),
        };
        let n = line.new.or(line.old).unwrap_or_default();
        let code = format!("{sign}{}", line.text.chars().take(240).collect::<String>());
        let mut item = row()
            .w_full()
            .py(1.)
            .px(10.)
            .gap(16.)
            .center_y()
            .child(
                row()
                    .w(30.)
                    .justify_end()
                    .child(text::line(th, n.to_string(), text::TURN_META).color(colors.muted_foreground)),
            )
            .child(text::clipped(th, code, text::PATCH).shrink().color(ink));
        if sign != " " {
            item = item.fill(ink.alpha(tint::CHANGED_LINE));
        }
        lines = lines.child(item);
    }
    (card.child(lines), anchor)
}
