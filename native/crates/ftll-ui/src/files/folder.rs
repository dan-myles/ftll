//! Folder states stay inside the checkout. An empty root can be refreshed, but only
//! a nested folder has a parent we can show.

use ftll_design::theme::brand;
use rune::{Align, El, col, row};

use super::Dir;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, space, text};

impl State {
    fn files_retry(&mut self) {
        let dir = self.files.inspecting.clone().unwrap_or_default();
        if self.outbox.is_none()
            || !matches!(self.files.dirs.get(&dir), Some(Dir::Failed(_)))
                && !matches!(self.files.dirs.get(&dir), Some(Dir::Loaded { entries, .. }) if entries.is_empty())
        {
            return;
        }
        self.files.dirs.remove(&dir);
        self.files_load(&dir);
        self.files.rebuild_rows();
    }

    fn files_up(&mut self) {
        if let Some(path) = self.files.inspecting.take() {
            self.files.expanded.remove(&path);
            self.files.dirs.remove(&path);
            self.files.rebuild_rows();
        }
    }
}

fn loading(s: &State, th: &Theme) -> El {
    let path = s.selected.as_ref().and_then(|id| s.thread_folder(id));
    let machine = crate::machines::thread::of_selected(s)
        .and_then(|id| crate::machines::machine(s, &id))
        .map(|m| m.machine.display_name());
    let label = match (path, machine) {
        (Some(path), Some(machine)) => {
            localized!(th, "Reading {path} on {machine}…", "Leyendo {path} en {machine}…")
        }
        (Some(path), None) => localized!(th, "Reading {path}…", "Leyendo {path}…"),
        _ => th.tr("Loading files…").into(),
    };
    row()
        .key("files-loading")
        .role("status")
        .w_full()
        .center_y()
        .gap(space::X2)
        .child(parts::mark(th, theme::Status::Running))
        .child(
            text::clipped(th, label, text::UI)
                .shrink()
                .color(brand::palette(th).muted_foreground),
        )
}

fn message(th: &Theme, title: &str, reason: &str, actions: El) -> El {
    let p = brand::palette(th);
    col()
        .role("status")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .center()
        .pb(space::X10)
        .gap(space::X4)
        .child(
            text::para(th, title, brand::geist(32., 480., 45.))
                .align(Align::Center)
                .color(p.foreground),
        )
        .child(
            text::para(th, reason, brand::BODY)
                .align(Align::Center)
                .color(p.muted_foreground)
                .wrap_anywhere()
                .max_w(505.)
                .selectable(true),
        )
        .child(actions.mt(10.))
}

fn up(th: &Theme) -> El {
    theme::button(th, "files-up", th.tr("Go up one level"), Tone::Secondary).on_press(State::files_up)
}

pub(super) fn state(s: &State, th: &Theme) -> Option<El> {
    let dir = s.files.inspecting.as_deref().unwrap_or_default();
    let nested = !dir.is_empty();
    match s.files.dirs.get(dir) {
        None | Some(Dir::Loading) if !nested => Some(loading(s, th)),
        Some(Dir::Failed(reason)) => {
            let retry =
                theme::button(th, "files-retry", th.tr("Retry"), Tone::Primary).on_press(State::files_retry);
            let actions = row().gap(space::X3).children(nested.then(|| up(th))).child(retry);
            Some(message(th, th.tr("Can’t read this folder"), reason, actions).key("files-failed"))
        }
        Some(Dir::Loaded { entries, .. }) if entries.is_empty() => {
            let action = if nested {
                up(th)
            } else {
                theme::button(th, "files-refresh", th.tr("Refresh"), Tone::Secondary)
                    .on_press(State::files_retry)
            };
            Some(
                message(th, th.tr("No files here"), th.tr("This folder is empty."), action)
                    .key("files-empty"),
            )
        }
        _ => None,
    }
}
