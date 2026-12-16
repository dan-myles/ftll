//! Inbox pages that describe the queue as a whole.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::hub::outbox::Held;
use ftll_protocol::queue::{Entry, Kind};
use rune::{El, col, row};

use crate::app::State;
use crate::chief::view::date;
use crate::i18n::Translate;
use crate::sidebar::View;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, motion, parts, size, text};

pub(super) fn heading(th: &Theme, title: String, source: String, action: Option<El>) -> El {
    let p = palette(th);
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(6.)
                .child(text::para(th, title, text::NEW_THREAD_HEAD).color(p.foreground))
                .child(text::para(th, source, brand::BODY.lh(23.)).color(p.muted_foreground)),
        )
        .children(action)
}

pub(super) fn clear(th: &Theme) -> El {
    let p = palette(th);
    col()
        .key("queue-clear")
        .role("main")
        .label(th.tr("Inbox"))
        .w_full()
        .grow(1.)
        .shrink()
        .h(0.)
        .center()
        .gap(16.)
        .pb(40.)
        .px(24.)
        .child(
            text::para(
                th,
                localized!(th, "You’re caught up.", "Estás al día."),
                text::EMPTY_HEAD,
            )
            .color(p.foreground),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "New approvals, questions and alerts will appear here.",
                    "Aquí aparecerán nuevas aprobaciones, preguntas y alertas."
                ),
                brand::BODY.lh(23.),
            )
            .color(p.muted_foreground)
            .max_w(505.),
        )
        .child(
            theme::button(
                th,
                "queue-back",
                &localized!(th, "Back to threads", "Volver a los hilos"),
                Tone::Secondary,
            )
            .mt(10.)
            .on_press_tx(|s: &mut State, tx: &mut rune::Tx| s.show_view(View::Threads, tx)),
        )
}

pub(super) fn section(th: &Theme, title: &str) -> El {
    col()
        .w_full()
        .gap(13.)
        .child(text::line(th, title, text::HOME_SECTION).color(palette(th).foreground))
}

pub(super) fn actions(th: &Theme) -> El {
    row()
        .w_full()
        .center_y()
        .gap(9.)
        .border_sides(glass::TOP, palette(th).border)
        .pt(18.)
        .child(row().grow(1.))
}

fn request(s: &State, th: &Theme, e: &Entry, until: Option<&str>) -> El {
    let p = palette(th);
    let key = e.key.clone();
    let source = if e.swarm {
        super::asker(s, e)
    } else {
        super::place(s, e)
    };
    let line = row()
        .w_full()
        .min_h(size::NEW_THREAD_ROW)
        .center_y()
        .gap(13.)
        .border_sides(glass::TOP, p.border)
        .child(parts::mark(
            th,
            if until.is_some() {
                Status::Idle
            } else {
                Status::Waiting
            },
        ))
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(3.)
                .child(
                    text::clipped(th, super::ask_line(th.language, e), text::NEW_THREAD_TITLE)
                        .color(p.foreground),
                )
                .children(
                    (!source.is_empty())
                        .then(|| text::clipped(th, source, text::NEW_THREAD_META).color(p.muted_foreground)),
                ),
        );
    if let Some(clock) = until {
        motion::hover(
            line.key(format!("held-{key}"))
                .role("button")
                .label(e.title.clone())
                .focusable(true)
                .hit()
                .child(text::line(th, clock, text::NEW_THREAD_TIME).color(p.muted_foreground)),
            p.accent,
        )
        .on_press(move |s: &mut State| s.open_entry(key.clone()))
    } else {
        let label = if e.kind == Kind::Question || (e.kind == Kind::Notice && !e.options.is_empty()) {
            th.tr("Answer")
        } else {
            th.tr("Review")
        };
        line.child(
            theme::button(th, &format!("brief-open-{key}"), label, Tone::Secondary)
                .on_press(move |s: &mut State| s.open_entry(key.clone())),
        )
    }
}

pub(super) fn waiting(s: &State, th: &Theme, entries: &[Entry], featured: Option<&Entry>) -> Option<El> {
    let mut others = entries
        .iter()
        .filter(|e| featured.is_none_or(|shown| shown.key != e.key))
        .peekable();
    others.peek()?;
    Some(
        section(th, &localized!(th, "Needs you", "Te necesita"))
            .key("brief-needs-you")
            .child(col().w_full().children(others.map(|e| request(s, th, e, None)))),
    )
}

pub(super) fn held(s: &State, th: &Theme) -> El {
    let Some((queue, hold)) = s.store.queue.as_ref().and_then(|q| q.held.map(|h| (q, h))) else {
        return clear(th);
    };
    let p = palette(th);
    let until = date(hold.until(), "%-I:%M %p");
    let (source, title, detail) = match hold {
        Held::Quiet { .. } => (
            localized!(
                th,
                "Quiet hours end at {until}.",
                "El horario de silencio termina a las {until}."
            ),
            localized!(th, "Quiet hours are on", "Horario de silencio activo"),
            localized!(
                th,
                "Urgent requests still notify you.",
                "Las solicitudes urgentes aún te avisan."
            ),
        ),
        Held::Dnd { .. } => (
            localized!(
                th,
                "Notifications resume at {until}.",
                "Los avisos se reanudan a las {until}."
            ),
            localized!(th, "Do not disturb is on", "No molestar está activo"),
            localized!(
                th,
                "Urgent questions still appear in your Inbox.",
                "Las preguntas urgentes siguen en tu bandeja."
            ),
        ),
    };
    let settings = theme::button(
        th,
        "held-settings",
        &localized!(th, "Notification settings", "Ajustes de notificaciones"),
        Tone::Secondary,
    )
    .on_press(|s: &mut State| s.open_settings_page(ftll_protocol::settings::Page::Notifications));
    let mut entries = queue.entries.iter().filter(|e| !e.notify).peekable();
    let waiting = entries.peek().is_some();
    col()
        .key("queue-held-page")
        .w_full()
        .gap(size::NEW_THREAD_GAP)
        .child(heading(
            th,
            localized!(th, "Held for later", "Para más tarde"),
            source,
            Some(settings),
        ))
        .child(
            col().w_full().border_sides(glass::TOP, p.border).child(
                col()
                    .w_full()
                    .py(18.)
                    .gap(3.)
                    .border_sides(glass::BOTTOM, p.border)
                    .child(text::line(th, title, text::HOME_ROW).color(p.foreground))
                    .child(text::para(th, detail, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
            ),
        )
        .children(waiting.then(|| {
            section(
                th,
                &localized!(th, "Waiting for delivery", "Pendientes de entrega"),
            )
            .child(
                col()
                    .w_full()
                    .children(entries.map(|e| request(s, th, e, Some(&until)))),
            )
        }))
        .child(
            actions(th)
                .child(
                    theme::button(
                        th,
                        "held-wait",
                        &localized!(th, "Keep waiting", "Seguir esperando"),
                        Tone::Quiet,
                    )
                    .on_press(State::close_entry),
                )
                .children(matches!(hold, Held::Dnd { .. }).then(|| {
                    theme::button_keys(
                        th,
                        "held-deliver",
                        &localized!(th, "Deliver now", "Entregar ahora"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(|s: &mut State| s.pause_notifications(None))
                })),
        )
}
