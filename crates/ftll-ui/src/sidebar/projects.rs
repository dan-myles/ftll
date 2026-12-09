//! A project's group: a header with its monogram, collapse and actions, its pinned and active
//! threads, and folds for snoozed and settled ones. Scratch folders share one group.

use std::rc::Rc;

use ftll_protocol::{Project, ProjectId, ThreadId};
use rune::tok::{radius, type_};
use rune::{El, PointerPress, Tx, col, icon, row, text};
use rune_kit::glyphs;

use super::layout::{Fold, Group, SCRATCH};
use super::threads::{self, drop_line};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::Palette;
use crate::widgets::MenuAt;

const MONOGRAM: rune::TextStyle = rune::TextStyle::new(9.5, 700.0);

/// Up to two letters for a project's icon: the initials of its first two words, else its first
/// letter.
pub fn monogram(name: &str) -> String {
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let first = words.next().and_then(|w| w.chars().next());
    let second = words.next().and_then(|w| w.chars().next());
    first
        .into_iter()
        .chain(second)
        .flat_map(char::to_uppercase)
        .collect()
}

/// A stable hue per name, so a project keeps its colour.
fn hue(name: &str) -> f32 {
    let hash = name.bytes().fold(2_166_136_261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    });
    #[allow(clippy::cast_precision_loss, reason = "a hue needs no precision")]
    let hue = (hash % 360) as f32;
    hue
}

fn badge(p: &Palette, name: &str) -> El {
    let fill = rune::oklch(if p.dark { 0.55 } else { 0.62 }, 0.13, hue(name));
    row()
        .size(18.0, 18.0)
        .center()
        .radius(radius::SM)
        .fill(fill)
        .child(text(monogram(name)).font(MONOGRAM).color(p.on_accent).nowrap())
}

fn icon_button(p: &Palette, key: String, label: &str, glyph: El) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .size(20.0, 20.0)
        .center()
        .radius(radius::SM)
        .hover_fill(p.control)
        .child(glyph)
}

fn header(s: &State, p: &Palette, project: Option<&Project>, count: usize) -> El {
    let (id, name) = match project {
        Some(project) => (project.id.clone(), project.name.clone()),
        None => (ProjectId::from(SCRATCH), "Scratch".to_owned()),
    };
    let collapsed = s.sidebar.collapsed.contains(&id);
    let chevron = if collapsed {
        &glyphs::CHEVRON_RIGHT
    } else {
        &glyphs::CHEVRON_DOWN
    };
    let toggle = id.clone();
    let mut header = row()
        .key(format!("project-header-{id}"))
        .role("button")
        .label(format!("{name}, {count} threads"))
        .focusable(true)
        .hover_group()
        .w_full()
        .h(26.0)
        .px(4.0)
        .gap(6.0)
        .center_y()
        .radius(radius::SM)
        .hover_fill(p.hover)
        .on_press(move |s: &mut State| s.toggle_collapsed(toggle.clone()))
        .child(icon(chevron, 12.0).color(p.muted))
        .child(match project {
            Some(_) => badge(p, &name),
            None => row()
                .size(18.0, 18.0)
                .center()
                .child(icon(&glyphs::FILE_TEXT, 14.0).color(p.muted)),
        })
        .child(
            text(name.clone())
                .font(type_::TITLE)
                .color(p.text)
                .grow(1.0)
                .truncate(),
        );
    if project.is_some_and(|p| p.sidebar.pinned) {
        header = header.child(icon(&glyphs::STAR_FILLED, 10.0).color(p.muted));
    }
    match project {
        Some(project) => {
            let menu = project.id.clone();
            let secondary = project.id.clone();
            let new = project.id.clone();
            header
                .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
                    s.sidebar.menu = Some(MenuState::new(
                        Target::Project(secondary.clone()),
                        MenuAt::Point(at.x, at.y),
                    ));
                })
                .child(
                    icon_button(
                        p,
                        format!("project-menu-{}", project.id),
                        "Project actions",
                        text("⋯").font(type_::LABEL).color(p.muted),
                    )
                    .group_opacity(0.0, 1.0)
                    .on_press(move |s: &mut State| {
                        s.sidebar.menu = Some(MenuState::new(
                            Target::Project(menu.clone()),
                            MenuAt::Below(format!("project-menu-{menu}")),
                        ));
                    }),
                )
                .child(
                    icon_button(
                        p,
                        format!("new-thread-{}", project.id),
                        "New thread",
                        icon(&glyphs::PLUS, 12.0).color(p.muted),
                    )
                    .on_press(move |s: &mut State| s.new_thread(new.clone())),
                )
        }
        None => header.child(
            icon_button(
                p,
                "new-scratch".into(),
                "New scratch thread",
                icon(&glyphs::PLUS, 12.0).color(p.muted),
            )
            .on_press(|s: &mut State| s.new_scratch_thread()),
        ),
    }
}

fn section(s: &State, p: &Palette, rows: &mut Vec<El>, threads: &[&ftll_protocol::Thread]) {
    let ids: Rc<[ThreadId]> = threads.iter().map(|t| t.id.clone()).collect();
    for (index, thread) in threads.iter().enumerate() {
        rows.extend(drop_line(s, p, &ids, index));
        rows.push(threads::row_for(s, p, thread, &ids, index));
    }
    rows.extend(drop_line(s, p, &ids, ids.len()));
}

fn fold(s: &State, p: &Palette, rows: &mut Vec<El>, project: &ProjectId, group: &Group, fold: Fold) {
    let threads = group.fold(fold);
    if threads.is_empty() {
        return;
    }
    let open = s.sidebar.open_folds.contains(&(project.clone(), fold));
    let name = match fold {
        Fold::Snoozed => "Snoozed",
        Fold::Settled => "Settled",
    };
    let slug = name.to_lowercase();
    let toggle = project.clone();
    rows.push(
        row()
            .key(format!("fold-{project}-{slug}"))
            .role("button")
            .label(format!("{name}, {}", threads.len()))
            .focusable(true)
            .w_full()
            .h(24.0)
            .pl(24.0)
            .gap(6.0)
            .center_y()
            .radius(radius::SM)
            .hover_fill(p.hover)
            .on_press(move |s: &mut State| s.toggle_fold(toggle.clone(), fold))
            .child(
                text(format!("{name} ({})", threads.len()))
                    .font(type_::LABEL)
                    .color(p.muted),
            )
            .child(
                icon(
                    if open {
                        &glyphs::CHEVRON_DOWN
                    } else {
                        &glyphs::CHEVRON_RIGHT
                    },
                    10.0,
                )
                .color(p.muted),
            ),
    );
    if open {
        rows.extend(
            threads
                .iter()
                .map(|thread| threads::row_for(s, p, thread, &Rc::from([]), 0)),
        );
    }
}

/// A project's group, or the scratch group when `project` is `None`. Empty scratch draws nothing.
pub fn group(s: &State, p: &Palette, project: Option<&Project>, group: &Group) -> Option<El> {
    let count = group.pinned.len() + group.active.len() + group.snoozed.len() + group.settled.len();
    if project.is_none() && count == 0 {
        return None;
    }
    let id = project.map_or_else(|| ProjectId::from(SCRATCH), |p| p.id.clone());
    let mut rows = Vec::new();
    if !s.sidebar.collapsed.contains(&id) {
        section(s, p, &mut rows, &group.pinned);
        section(s, p, &mut rows, &group.active);
        fold(s, p, &mut rows, &id, group, Fold::Snoozed);
        fold(s, p, &mut rows, &id, group, Fold::Settled);
    }
    Some(
        col()
            .key(format!("project-{id}"))
            .w_full()
            .gap(2.0)
            .child(header(s, p, project, count))
            .child(col().w_full().gap(1.0).children(rows)),
    )
}

#[cfg(test)]
mod tests {
    use super::monogram;

    #[test]
    fn monograms_take_the_first_letters_of_two_words() {
        assert_eq!(monogram("ftll"), "F");
        assert_eq!(monogram("my-website"), "MW");
        assert_eq!(monogram("t3 code app"), "TC");
        assert_eq!(monogram("--"), "");
    }
}
