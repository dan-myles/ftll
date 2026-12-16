//! Connection state over an open transcript. Leave the draft and its selections in place.
use super::*;

pub(crate) fn banner(s: &State, th: &Theme) -> Option<El> {
    let name = s.disconnected_commander()?;
    let current = phase(s);
    let draft = s.has_unsent_draft();
    let (title, caption) = if draft {
        (
            localized!(th, "Disconnected from {name}", "Sin conexión con {name}"),
            localized!(
                th,
                "Your draft stays on this Mac.",
                "Tu borrador se queda en este Mac."
            ),
        )
    } else if current == Phase::Offline {
        let when = s
            .offline
            .lost_at
            .map(crate::sidebar::threads::clock)
            .unwrap_or_default();
        (
            th.tr("Offline").to_owned(),
            localized!(
                th,
                "Lost contact with {name} at {when}. You can still read open threads.",
                "Se perdió la conexión con {name} a las {when}. Puedes seguir leyendo los hilos abiertos."
            ),
        )
    } else {
        (
            localized!(th, "Reconnecting to {name}…", "Reconectando con {name}…"),
            localized!(
                th,
                "Your threads can keep running on their machines.",
                "Tus hilos pueden seguir ejecutándose en sus equipos."
            ),
        )
    };
    let running = matches!(current, Phase::Reconnecting { .. });
    let light = if running {
        parts::thinking(
            th,
            crate::theme::dither::id::HOST,
            s.appearance.pacer.tick(),
            th.ink2,
        )
    } else {
        parts::lamp(th, parts::Lamp::Offline, 7.)
    };
    let retry = if draft {
        localized!(th, "Reconnect", "Reconectar")
    } else {
        th.tr("Try again").to_owned()
    };
    let actions = row()
        .key("connection-actions")
        .center_y()
        .gap(8.)
        .child(
            crate::thread::items::details_button(th, "connection-details", s.offline.details)
                .on_press(|s: &mut State| s.offline.details = !s.offline.details),
        )
        .child(
            theme::button(th, "retry-connection", &retry, Tone::Secondary).on_press(|s: &mut State| {
                if s.offline.reason.is_some()
                    && let Some(outbox) = &s.outbox
                {
                    outbox.reconnect();
                }
            }),
        );
    let info = localized!(
        th,
        "Keep FTLL open to send queued messages. You can answer approvals when you reconnect.",
        "Mantén FTLL abierto para enviar los mensajes en cola. Podrás responder a las solicitudes de aprobación cuando vuelvas a conectarte."
    );
    let status = if running { Status::Running } else { Status::Offline };
    // A change in the connection or draft can change both lines.
    // Keep Details and Retry mounted while their explanation changes.
    let body = row()
        .key("connection-line")
        .w_full()
        .center_y()
        .gap(12.)
        .child(motion::swap("connection-mark", format_args!("{status:?}"), light))
        .child(motion::words(
            th,
            col()
                .key(format!("connection-state.{status:?}.{draft}"))
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    text::para(th, title, brand::geist(14., 500., 20.))
                        .key("connection-strip")
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .child(
                    text::para(th, caption, brand::geist(13., 400., 18.))
                        .color(th.ink2)
                        .wrap_anywhere(),
                ),
        ))
        .child(actions);
    let more = s.offline.details.then(|| {
        let remaining = s.outbox.as_ref().and_then(|out| out.retry_in());
        let elapsed = if let Some(delay) = remaining {
            let seconds = delay.as_secs_f64().ceil() as u64;
            Some(match seconds {
                0 => localized!(th, "Retrying…", "Reintentando…"),
                1 => localized!(th, "Retrying in 1 second…", "Se reintentará en 1 segundo…"),
                _ => localized!(
                    th,
                    "Retrying in {seconds} seconds…",
                    "Se reintentará en {seconds} segundos…"
                ),
            })
        } else if let Phase::Reconnecting { secs, attempt } = current {
            Some(localized!(
                th,
                "Retrying for {secs} s · Attempt {attempt}",
                "Reintentando durante {secs} s · Intento {attempt}"
            ))
        } else {
            None
        };
        motion::unfold_late(col().key("connection-report"))
            .w_full()
            .gap(6.)
            .children(s.offline.lost_at.map(|at| {
                let when = crate::sidebar::threads::clock(at);
                text::line(
                    th,
                    localized!(
                        th,
                        "Lost connection at {when}",
                        "Se perdió la conexión a las {when}"
                    ),
                    brand::CODE,
                )
                .color(th.ink2)
            }))
            .children(s.machines.commander_route.as_ref().map(|route| {
                text::para(th, route.clone(), brand::CODE)
                    .color(th.ink2)
                    .wrap_anywhere()
            }))
            .children(s.offline.reason.as_ref().map(|reason| {
                text::para(th, reason.clone(), brand::CODE)
                    .key("connection-error")
                    .color(th.ink2)
                    .wrap_anywhere()
                    .selectable(true)
            }))
            .children(elapsed.map(|line| {
                motion::screen(
                    text::line(th, line, brand::CODE)
                        .key("connection-elapsed")
                        .color(th.ink2),
                )
            }))
            .child(
                text::para(th, info.clone(), brand::BODY)
                    .key("connection-info")
                    .color(th.ink2),
            )
    });
    Some(
        motion::unfold(col())
            .key("banner")
            .role("status")
            .help(info)
            .w_full()
            .px(space::X5)
            .py(12.)
            .gap(10.)
            .fill(brand::palette(th).sidebar)
            .border_sides(glass::BOTTOM, th.line)
            .child(motion::cut(body))
            .children(more),
    )
}
