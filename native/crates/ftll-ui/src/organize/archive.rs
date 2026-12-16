//! Archive and Restore keep their original target even if the selection changes.

use ftll_design::theme::brand;
use ftll_protocol::{Shelf, Thread, ThreadId};
use rune::El;

use super::ArchiveDialog;
use super::sheet::{actions, sheet};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Keys, Tone};
use crate::theme::{Theme, text};

impl State {
    pub fn ask_archive(&mut self, thread: ThreadId) {
        self.ask_placement(thread, false);
    }

    pub fn ask_restore(&mut self, thread: ThreadId) {
        self.ask_placement(thread, true);
    }

    fn ask_placement(&mut self, thread: ThreadId, restoring: bool) {
        let Some(t) = self.store.shell.thread(&thread) else {
            return;
        };
        if (t.sidebar.shelf == Shelf::Archived) != restoring {
            return;
        }
        self.organize.archive = Some(ArchiveDialog {
            thread,
            from: t.sidebar.shelf,
            revision: t.sidebar.placement_revision,
        });
    }

    pub(super) fn confirm_archive(&mut self) {
        let Some(dialog) = self.organize.archive.take() else {
            return;
        };
        if !self.store.shell.thread(&dialog.thread).is_some_and(|t| {
            t.sidebar.placement_revision == dialog.revision && t.sidebar.shelf == dialog.from
        }) {
            self.notice = Some(localized!(
                self,
                "This thread has moved. Check its current location.",
                "Este hilo se ha movido. Comprueba su ubicación actual."
            ));
            return;
        }
        let target = if dialog.from == Shelf::Archived {
            Shelf::Active
        } else {
            Shelf::Archived
        };
        self.shelve(dialog.thread, target);
    }
}

fn restoration(s: &State, th: &Theme, thread: &Thread) -> String {
    let Some(branch) = thread.workspace.as_ref().and_then(|w| w.parked.as_ref()) else {
        let title = &thread.title;
        return localized!(
            th,
            "{title} will return to the sidebar.",
            "{title} volverá a la barra lateral."
        );
    };
    if let Some(machine) = &thread.machine {
        let name = crate::machines::name_of(s, machine);
        localized!(
            th,
            "Restore the thread and recreate its worktree from {branch} on {name}.",
            "Restaura el hilo y vuelve a crear su árbol de trabajo a partir de {branch} en {name}."
        )
    } else {
        localized!(
            th,
            "Restore the thread and recreate its worktree from {branch}.",
            "Restaura el hilo y vuelve a crear su árbol de trabajo a partir de {branch}."
        )
    }
}

pub(super) fn dialog(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.organize.archive.as_ref()?;
    let thread = s.store.shell.thread(&dialog.thread)?;
    let (heading, detail, action) = if dialog.from == Shelf::Archived {
        (
            localized!(th, "Restore archived thread?", "¿Restaurar el hilo archivado?"),
            restoration(s, th, thread),
            localized!(th, "Restore thread", "Restaurar hilo"),
        )
    } else {
        let title = &thread.title;
        (
            localized!(th, "Archive this thread?", "¿Archivar este hilo?"),
            localized!(
                th,
                "{title} will move to Archived. You can restore it from the sidebar.",
                "{title} pasará a Archivados. Puedes restaurarlo desde la barra lateral."
            ),
            th.tr("Archive").to_owned(),
        )
    };
    let go = parts::Button::new(action)
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .build(th)
        .key("archive-go")
        .on_press(State::confirm_archive);
    Some(
        sheet(th, "archive-thread", &heading)
            .child(
                text::para(th, detail, brand::geist(15., 400., 23.))
                    .color(brand::palette(th).muted_foreground),
            )
            .child(
                actions(th)
                    .child(super::view::cancel(th, "archive-cancel"))
                    .child(go),
            ),
    )
}
