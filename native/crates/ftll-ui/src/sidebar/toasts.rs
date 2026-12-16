//! The undo toast: one at a time, five seconds, Undo or mod+z.

use crate::i18n::Translate;
use ftll_protocol::{Command, RequestId, ThreadId};
use rune::{El, Tx, col, row};

use crate::app::State;
use crate::appearance::TOAST_GLASS;
use crate::theme::{self, Theme, glass, icon, motion, parts, text};
use crate::widgets;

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
    pub detail: Option<String>,
    /// The change whose undo it offers, a key into the sidebar's pending undos.
    pub undo: Option<RequestId>,
    /// When it goes, on the app clock; set by the first poll after it appears.
    pub due: Option<f64>,
}

impl Toast {
    pub fn new(message: &str, undo: Option<RequestId>) -> Self {
        Self {
            message: message.to_owned(),
            detail: None,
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

pub fn view(s: &State, th: &Theme) -> Option<El> {
    let toast = s.sidebar.toast.as_ref()?;
    let undo = toast.undo.is_some().then_some(widgets::ToastAction {
        key: "toast-undo",
        label: th.tr("Undo"),
        act: |s: &mut State| {
            s.undo();
        },
    });
    let th = glass::admitted(th, s.appearance.toast);
    if let Some(detail) = &toast.detail {
        let p = ftll_design::theme::brand::palette(&th);
        let pending = toast
            .undo
            .as_ref()
            .and_then(|id| s.sidebar.undos.get(id))
            .is_some_and(|p| p.restore.is_none());
        let title = if pending {
            localized!(th, "Archiving thread…", "Archivando hilo…")
        } else {
            toast.message.clone()
        };
        let body = glass::toast(
            &th,
            row()
                .key(TOAST_GLASS)
                .on_mount(|s: &mut State, _| s.admit_toast())
                .w(464.)
                .shrink()
                .min_w(0.)
                .padding(12.)
                .gap(12.)
                .center_y(),
        )
        .child(icon::icon(&icon::ARCHIVE, p.foreground))
        .child(
            col()
                .key("toast")
                .role("status")
                .label(format!("{title} · {detail}"))
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(&th, title, text::LIST_STRONG).color(p.foreground))
                .child(text::clipped(&th, detail, text::LIST_META).color(p.muted_foreground)),
        )
        .children(undo.map(|a| theme::button(&th, a.key, a.label, parts::Tone::Secondary).on_press(a.act)));
        return Some(
            row()
                .key("archive-toast")
                .w_full()
                .pl(s.side_width())
                .justify_center()
                .child(motion::rise(body))
                .pin(Some(0.), None, None, Some(23.))
                .raise(),
        );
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
