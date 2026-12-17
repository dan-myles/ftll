//! The undo toast: one at a time, five seconds, Undo or mod+z.

use crate::i18n::Translate;
use ftll_protocol::{Command, RequestId, ThreadId};
use rune::{El, Tx, col, row};

use crate::app::State;
use crate::appearance::TOAST_GLASS;
use crate::theme::{self, Theme, glass, icon, motion, parts, space, text};
use crate::widgets;
use ftll_design::theme::brand;

/// How long a toast stays, in seconds.
pub const TOAST_SECONDS: f64 = 5.0;

/// An undo the user may still ask for, or already asked for, kept apart from the toast so a click
/// made in time survives the toast leaving before the daemon answered.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingUndo {
    pub thread: ThreadId,
    /// The restore to send, once the change it reverses has replied.
    pub restore: Option<Command>,
    /// The user asked for it before that reply arrived.
    pub asked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub message: String,
    pub archive_title: Option<String>,
    /// The change whose undo it offers, a key into the sidebar's pending undos.
    pub undo: Option<RequestId>,
    /// When it goes, on the app clock; set by the first poll after it appears.
    pub due: Option<f64>,
}

impl Toast {
    pub fn new(message: &str, undo: Option<RequestId>) -> Self {
        Self {
            message: message.to_owned(),
            archive_title: None,
            undo,
            due: None,
        }
    }
}

/// Starts a new toast's countdown and drops an expired one. True when the toast changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let Some(toast) = &mut s.sidebar.toast else {
        return false;
    };
    match toast.due {
        None => {
            let due = now + TOAST_SECONDS;
            toast.due = Some(due);
            tx.wake_at(due);
            false
        }
        Some(due) if now >= due => {
            s.withdraw_toast();
            true
        }
        Some(_) => false,
    }
}

pub fn view(s: &State, th: &Theme, width: f32) -> Option<El> {
    let toast = s.sidebar.toast.as_ref()?;
    let undo = toast.undo.is_some().then_some(widgets::ToastAction {
        key: "toast-undo",
        label: th.tr("Undo"),
        act: |s: &mut State| {
            s.undo();
        },
    });
    let th = glass::admitted(th, s.appearance.toast);
    if let Some(title) = &toast.archive_title
        && let Some(pending) = toast.undo.as_ref().and_then(|id| s.sidebar.undos.get(id))
    {
        return Some(archive(s, &th, width, title, pending.restore.is_some()));
    }
    Some(widgets::toast(
        &th,
        "toast",
        TOAST_GLASS,
        &toast.message,
        undo,
        State::admit_toast,
    ))
}

fn archive(s: &State, th: &Theme, width: f32, title: &str, confirmed: bool) -> El {
    let message = if confirmed {
        localized!(th, "Thread archived", "Hilo archivado")
    } else {
        localized!(th, "Archiving thread…", "Archivando hilo…")
    };
    let w = 464_f32.min(width - 2. * space::X3);
    let x = ((width + s.side_width() - w) / 2.).min(width - w - space::X3);
    let panel = glass::toast(
        th,
        col()
            .key(TOAST_GLASS)
            .w(w)
            .on_mount(|s: &mut State, _| s.admit_toast()),
    )
    .child(
        row()
            .key("toast")
            .role("status")
            .label(format!("{message}, {title}"))
            .w_full()
            .center_y()
            .padding(space::X3)
            .gap(space::X3)
            .child(if confirmed {
                rune::icon(&icon::CHECK, 17.)
                    .key("archive-confirmed")
                    .color(th.live)
            } else {
                rune::icon(&icon::ARCHIVE, 17.).color(th.ink2)
            })
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .gap(2.)
                    .child(
                        text::clipped(th, message, brand::geist(14., 400., 22.))
                            .key("archive-status")
                            .color(th.ink),
                    )
                    .child(
                        text::clipped(th, title.to_owned(), text::TURN_DETAIL)
                            .key("archive-title")
                            .color(th.ink2),
                    ),
            )
            .child(
                theme::button(th, "toast-undo", th.tr("Undo"), parts::Tone::Secondary).on_press(
                    |s: &mut State| {
                        s.undo();
                    },
                ),
            ),
    );
    motion::rise(panel).pin(Some(x), None, None, Some(23.)).raise()
}
