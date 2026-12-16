//! Habits and file conflicts use the same sheet. A conflict keeps the draft open until
//! the person cancels the edit or saves against the exact revision shown in the sheet.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::hub::memory::{self as wire, HabitState};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, col, el, row, text_input};

use super::{Asked, Editing, Pick, title};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, icon, motion,
    parts::{self, Tone},
    radius, text,
};
use crate::widgets;

#[derive(Debug)]
pub(super) struct HabitEditor {
    original: Option<(u32, String)>,
    draft: TextEdit,
    pub(super) saving: bool,
    pub(super) error: Option<String>,
}

impl State {
    pub(super) fn memory_edit_habit(&mut self, id: Option<u32>) {
        let memory = &mut self.hub.memory;
        if memory.pick != Pick::Habits || memory.habit.is_some() {
            return;
        }
        let original = match id {
            Some(id) => {
                let Some(habit) = memory.listing.as_ref().and_then(|l| {
                    l.habits
                        .iter()
                        .find(|h| h.id == id && h.state == HabitState::Kept)
                }) else {
                    return;
                };
                Some((id, habit.text.clone()))
            }
            None => None,
        };
        memory.habit = Some(HabitEditor {
            draft: TextEdit::new(
                original
                    .as_ref()
                    .map(|(_, text)| text.clone())
                    .unwrap_or_default(),
            ),
            original,
            saving: false,
            error: None,
        });
    }

    fn save_habit(&mut self) {
        let Some(project) = self.hub.memory.project.clone() else {
            return;
        };
        let Some(edit) = &mut self.hub.memory.habit else {
            return;
        };
        if edit.saving {
            return;
        }
        let text = edit.draft.text.trim().to_owned();
        if text.is_empty() || text.len() > wire::MAX_ITEM || text.contains(['\n', '\r']) {
            let limit = wire::MAX_ITEM;
            edit.error = Some(format!("Use one line of up to {limit} bytes."));
            return;
        }
        let command = match &edit.original {
            Some((habit, expected)) => wire::Command::HabitEdit {
                project: project.clone(),
                habit: *habit,
                expected_text: expected.clone(),
                text,
            },
            None => wire::Command::HabitAdd {
                project: project.clone(),
                text,
            },
        };
        if let Some(id) = self.send(ftll_protocol::Command::Memory(command)) {
            let memory = &mut self.hub.memory;
            memory.asked.insert(id, Asked::Habit(project));
            if let Some(edit) = &mut memory.habit {
                edit.saving = true;
            }
        } else if let Some(edit) = &mut self.hub.memory.habit {
            edit.error = self.notice.take();
        }
    }
}

pub(super) fn close(s: &mut State) {
    let memory = &mut s.hub.memory;
    if memory.habit.as_ref().is_some_and(|h| !h.saving) {
        memory.habit = None;
    } else if let Some(edit) = &mut memory.editing {
        edit.conflict = false;
    }
}

fn visible(s: &State) -> bool {
    s.memory_hides_chat()
        && (s.hub.memory.habit.is_some() || s.hub.memory.editing.as_ref().is_some_and(|e| e.conflict))
}

pub(crate) fn on_key(s: &mut State, event: &KeyEvent) -> bool {
    if event.key == Key::Escape && visible(s) {
        close(s);
        return true;
    }
    false
}

fn sheet(th: &Theme, key: &str, heading: &str) -> El {
    col()
        .key(key.to_owned())
        .w(530.)
        .max_h(640.)
        .scroll(ScrollSpec { stick_bottom: false })
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, heading.to_owned(), brand::geist(24., 480., 36.))
                        .color(th.ink)
                        .grow(1.)
                        .min_w(0.)
                        .shrink(),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Cancel"))
                        .key("memory-close-sheet")
                        .on_press(close),
                ),
        )
}

fn actions(th: &Theme, save: Option<El>) -> El {
    row()
        .w_full()
        .center_y()
        .gap(9.)
        .pt(18.)
        .border_sides(glass::TOP, palette(th).border)
        .child(el().grow(1.))
        .child(theme::button(th, "memory-sheet-cancel", th.tr("Cancel"), Tone::Quiet).on_press(close))
        .children(save)
}

fn habit(th: &Theme, edit: &HabitEditor) -> El {
    let heading = if edit.original.is_some() {
        th.tr("Edit habit")
    } else {
        th.tr("New habit")
    };
    let save = theme::button(
        th,
        "memory-habit-save",
        if edit.saving {
            th.tr("Saving…")
        } else {
            th.tr("Save")
        },
        Tone::Primary,
    )
    .disabled(edit.saving)
    .on_press(State::save_habit);
    sheet(th, "memory-habit-form", heading)
        .child(
            text_input(&edit.draft, th.text(brand::BODY))
                .key("memory-habit-draft")
                .disabled(edit.saving)
                .read_only(edit.saving)
                .label(heading)
                .w_full()
                .padding(14.)
                .fill(th.well)
                .color(th.ink)
                .radius(radius::CONTROL)
                .border(1., th.line)
                .on_edit(|s: &mut State| &mut s.hub.memory.habit.as_mut().expect("habit sheet").draft)
                .on_submit(|s: &mut State, _| s.save_habit()),
        )
        .children(
            edit.error
                .as_ref()
                .map(|error| text::para(th, error.clone(), brand::BODY).color(th.ink2)),
        )
        .child(actions(th, Some(save)))
}

/// Remove only identical complete lines at either end. Keep the draft intact for Save.
pub(super) fn changed_lines<'a>(mine: &'a str, theirs: &'a str) -> (&'a str, &'a str) {
    if mine == theirs {
        return (mine, theirs);
    }
    let prefix: usize = mine
        .split_inclusive('\n')
        .zip(theirs.split_inclusive('\n'))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum();
    let (mine, theirs) = (&mine[prefix..], &theirs[prefix..]);
    let suffix: usize = mine
        .split_inclusive('\n')
        .rev()
        .zip(theirs.split_inclusive('\n').rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum();
    (&mine[..mine.len() - suffix], &theirs[..theirs.len() - suffix])
}

fn conflict(s: &State, th: &Theme, editing: &Editing) -> El {
    let memory = &s.hub.memory;
    let newer = memory
        .file
        .as_ref()
        .filter(|f| f.path == editing.path && f.revision > editing.base);
    let name = title(th, &editing.path);
    let heading = localized!(
        th,
        "{name} changed while you edited",
        "{name} cambió mientras editabas"
    );
    let mut body = sheet(th, "memory-conflict", &heading);
    let Some(latest) = newer else {
        return body
            .child(
                text::para(
                    th,
                    memory.error.clone().unwrap_or_else(|| th.tr("Reading…").into()),
                    brand::BODY,
                )
                .color(th.ink2),
            )
            .child(actions(th, None));
    };
    let n = latest.revision;
    let full = (memory.draft.text.as_str(), latest.text.as_str());
    let changes = changed_lines(full.0, full.1);
    let (mine, theirs) = if editing.full { full } else { changes };
    let toggle = (full != changes).then(|| {
        let label = if editing.full {
            localized!(th, "Changes only", "Solo cambios")
        } else {
            localized!(th, "Show full text", "Mostrar todo")
        };
        motion::words(
            th,
            row().key(format!("memory-compare-{}", editing.full)).child(
                theme::button(th, "memory-compare-full", &label, Tone::Secondary).on_press(
                    |s: &mut State| {
                        if let Some(edit) = &mut s.hub.memory.editing {
                            edit.full = !edit.full;
                        }
                    },
                ),
            ),
        )
    });
    body = body.child(
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .border_sides([1., 0., 1., 0.], palette(th).border)
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .py(18.)
                    .gap(3.)
                    .child(
                        text::line(
                            th,
                            localized!(th, "Revision {n} is newer", "La revisión {n} es más reciente"),
                            brand::geist(15., 510., 23.),
                        )
                        .color(th.ink),
                    )
                    .child(
                        text::para(th, th.tr("Review both versions before saving."), brand::BODY)
                            .color(th.ink3),
                    ),
            )
            .children(toggle),
    );
    for (key, label, value) in [
        ("memory-mine", th.tr("Your changes"), mine),
        ("memory-theirs", th.tr("Latest version"), theirs),
    ] {
        let value = if value.is_empty() {
            localized!(th, "No text here", "Sin texto")
        } else {
            value.to_owned()
        };
        body = body.child(
            col()
                .w_full()
                .gap(8.)
                .child(text::line(th, label, brand::geist(14., 500., 21.)).color(th.ink))
                .child(
                    col()
                        .key(key)
                        .w_full()
                        .min_h(100.)
                        .max_h(145.)
                        .px(14.)
                        .py(11.)
                        .radius(radius::CONTROL)
                        .fill(th.well)
                        .border(1., th.line)
                        .scroll(ScrollSpec { stick_bottom: false })
                        .child(motion::words(
                            th,
                            text::para(th, value, brand::geist(14., 400., 22.))
                                .key(format!("{key}-full-{}", editing.full))
                                .color(th.ink),
                        )),
                ),
        );
    }
    let project = memory.project.clone();
    let path = editing.path.clone();
    let save = theme::button(th, "memory-keep-mine", th.tr("Save my version"), Tone::Primary).on_press(
        move |s: &mut State| {
            if s.hub
                .memory
                .file
                .as_ref()
                .is_some_and(|f| f.revision == n && f.path == path)
                && s.hub.memory.project == project
                && s.hub.memory.editing.as_ref().is_some_and(|e| e.conflict)
            {
                s.memory_save(true);
            }
        },
    );
    body.child(actions(th, Some(save)))
}

pub(crate) fn overlay(s: &State, th: &Theme) -> El {
    widgets::solid_sheet(
        th,
        "memory-sheet",
        "memory-sheet-glass",
        |th| {
            if !visible(s) {
                return None;
            }
            if let Some(edit) = &s.hub.memory.habit {
                return Some(habit(th, edit));
            }
            Some(conflict(s, th, s.hub.memory.editing.as_ref()?))
        },
        close,
    )
}
