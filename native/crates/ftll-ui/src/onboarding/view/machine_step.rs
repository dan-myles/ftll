//! Local access and the one-use link to add a thread host.
use super::*;
use ftll_protocol::machine::Reach;

fn network(s: &State, th: &Theme) -> El {
    let reach = &s.machines.reach;
    let fixed = reach.network.as_ref().and_then(|n| n.reach_fixed.as_ref());
    let outside = reach.outside();
    let detail = if reach.setting.is_some() {
        th.tr("Changing where the construct listens.").to_owned()
    } else if outside {
        localized!(
            th,
            "Nearby machines can ask to join.",
            "Los equipos cercanos pueden solicitar acceso."
        )
    } else if reach.now().is_some() {
        th.tr("This Mac only").to_owned()
    } else {
        th.tr("Asking the construct where it listens.").to_owned()
    };
    let key = if outside {
        "reach-This Mac only"
    } else {
        "reach-Other machines"
    };
    let action = el().key(key).label(localized!(th, "Local network", "Red local"));
    let switch = if fixed.is_none() && reach.now().is_some() && reach.setting.is_none() {
        let action = action.on_press(move |s: &mut State| {
            s.set_reach(if outside { Reach::ThisMachine } else { Reach::Lan });
        });
        parts::action_switch(th, "setup-reach", outside, action)
    } else {
        parts::action_switch(th, "setup-reach", outside, action).opacity(0.5)
    };
    col()
        .key("machine-reach")
        .w_full()
        .gap(12.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .py(15.)
                .border_sides([1., 0., 1., 0.], th.line)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(
                            text::line(th, localized!(th, "Local network", "Red local"), brand::BODY)
                                .color(th.ink),
                        )
                        .child(
                            text::para(th, detail, brand::geist(13., 400., 18.))
                                .color(th.ink2)
                                .key("machine-reach-needed"),
                        ),
                )
                .child(switch),
        )
        .children(fixed.map(|why| text::para(th, why.clone(), brand::BODY).color(th.ink2)))
        .children(reach.error.as_ref().map(|e| parts::failure(th, e.clone())))
}

/// A compact reference to the target. Never include the invitation code, addresses or relay hints.
fn masked(link: &str) -> String {
    let host = link
        .strip_prefix("ftll://")
        .unwrap_or_default()
        .split(['?', '/', '#'])
        .next()
        .unwrap_or_default();
    let head: String = host.chars().take(4).collect();
    let tail: String = host
        .chars()
        .skip(host.chars().count().saturating_sub(4))
        .collect();
    if host.chars().count() > 8 {
        format!("ftll://{head}…{tail}#••••••")
    } else {
        "ftll://…#••••••".into()
    }
}

fn invitation(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    let Some(pairing) = ob.active_invitation() else {
        return col()
            .key("pairing-expired")
            .gap(14.)
            .child(
                text::para(
                    th,
                    localized!(th, "This link expired.", "El enlace ha caducado."),
                    brand::BODY,
                )
                .color(th.ink2),
            )
            .child(row().child(create(th, ob.pairing_ask.busy(), false)));
    };
    let left = (pairing.expires - super::super::now_ms()).max(1) as u64;
    let minutes = left.div_ceil(60_000);
    let expiry = match minutes {
        1 => localized!(
            th,
            "The link works once and expires in less than a minute.",
            "El enlace es de un solo uso y caduca en menos de un minuto."
        ),
        _ => localized!(
            th,
            "The link works once and expires in {minutes} minutes.",
            "El enlace es de un solo uso y caduca en {minutes} minutos."
        ),
    };
    let show = ob.show_machine_qr;
    col()
        .key("pairing")
        .w_full()
        .gap(10.)
        .child(
            row()
                .key("pairing-command")
                .w_full()
                .center_y()
                .gap(12.)
                .px(14.)
                .py(8.)
                .fill(th.well)
                .border(1., th.line)
                .radius(brand::RADIUS_CARD)
                .child(
                    text::clipped(th, format!("ftll join '{}'", masked(&pairing.link)), brand::CODE)
                        .color(th.ink)
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    theme::button_keys(
                        th,
                        "pairing-copy",
                        th.tr("Copy command"),
                        Tone::Secondary,
                        Keys::Text("⌘C"),
                    )
                    .on_press_tx(State::copy_machine_command),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(10.)
                .child(parts::thinking(
                    th,
                    SLOT_PROGRESS,
                    s.appearance.pacer.tick(),
                    th.ink2,
                ))
                .child(text::para(th, expiry, brand::geist(13., 400., 18.)).color(th.ink2)),
        )
        .children(
            pairing
                .warning
                .as_ref()
                .map(|w| text::para(th, w.clone(), brand::BODY).color(th.ink2)),
        )
        .child(
            row().gap(8.).child(
                theme::button(
                    th,
                    "pairing-show-qr",
                    &if show {
                        localized!(th, "Hide QR code", "Ocultar código QR")
                    } else {
                        localized!(th, "Show QR code", "Ver código QR")
                    },
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| s.onboarding.show_machine_qr = !s.onboarding.show_machine_qr),
            ),
        )
        .children(if show {
            // Keep the code square. Reveal it whole once the controls have moved away.
            parts::qr(th, &pairing.link, parts::QR_MODULE).map(motion::after_room)
        } else {
            None
        })
}

fn create(th: &Theme, busy: bool, enter: bool) -> El {
    let button = Button::new(localized!(th, "Create link", "Crear enlace")).tone(if enter {
        Tone::Primary
    } else {
        Tone::Secondary
    });
    let button = if enter { button.keys(Keys::Return) } else { button };
    button
        .look(if busy { Look::Busy } else { Look::Rest })
        .build(th)
        .key("machine-add")
        .on_press(State::add_machine)
}

pub(super) fn page(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let outside = s.machines.reach.outside();
    let joined = ob.joined_machine();
    let (title, lead, mut body, button) = if let Some(joined) = joined {
        (
            localized!(th, "Your fleet is online.", "Tu flota está en línea."),
            localized!(
                th,
                "This Mac runs your construct and coordinates the other machines. Each new machine needs its own link.",
                "Este Mac ejecuta tu constructo y coordina los demás equipos. Cada nuevo equipo necesita su propio enlace."
            ),
            col()
                .key("machine-joined")
                .w_full()
                .gap(14.)
                .child(text::para(th, fact_text(th, joined), brand::BODY).color(th.ink))
                .children(outside.then(|| {
                    if ob.pairing.is_some() {
                        invitation(s, th)
                    } else {
                        row().child(create(th, ob.pairing_ask.busy(), false))
                    }
                })),
            localized!(th, "Open fleet map", "Abrir mapa de la flota"),
        )
    } else if outside && ob.pairing.is_some() {
        (
            localized!(th, "Pair a machine.", "Empareja un equipo."),
            localized!(
                th,
                "To run threads on another Mac, copy this command and run it in Terminal on that Mac.",
                "Para ejecutar hilos en otro Mac, copia este comando y ejecútalo en Terminal en ese Mac."
            ),
            invitation(s, th),
            th.tr("Done").to_owned(),
        )
    } else if outside {
        (
            localized!(
                th,
                "Ready for another machine.",
                "Todo listo para añadir otro equipo."
            ),
            localized!(
                th,
                "Use a pairing link to run threads on another computer.",
                "Usa un enlace de emparejamiento para ejecutar hilos en otro equipo."
            ),
            network(s, th),
            localized!(th, "Create link", "Crear enlace"),
        )
    } else {
        (
            localized!(
                th,
                "Allow nearby machines.",
                "Permite el acceso de equipos cercanos."
            ),
            if s.machines.reach.now() == Some(Reach::ThisMachine) {
                localized!(
                    th,
                    "Only this Mac can reach your construct. Enable local network access to pair another machine.",
                    "Solo este Mac puede acceder a tu constructo. Activa el acceso a la red local para emparejar otro equipo."
                )
            } else {
                String::new()
            },
            network(s, th),
            localized!(th, "Enable access", "Permitir acceso"),
        )
    };
    if let Some(n) = ob.online_machines
        && (joined.is_some() || ob.pairing.is_some())
    {
        let count = if n == 1 {
            localized!(th, "1 machine connected", "1 equipo conectado")
        } else {
            localized!(th, "{n} machines connected", "{n} equipos conectados")
        };
        body = body.child(
            row()
                .key("machine-online")
                .gap(10.)
                .center_y()
                .py(12.)
                .child(parts::lamp(
                    th,
                    if n == 0 {
                        parts::Lamp::Off
                    } else {
                        parts::Lamp::Live
                    },
                    7.,
                ))
                .child(text::line(th, count, brand::BODY).color(th.ink)),
        );
    }
    (th.tr("Other machines"), title, lead, body, Some((button, true)))
}

pub(super) fn foot(s: &State, th: &Theme, label: String) -> El {
    let ob = &s.onboarding;
    let reach = &s.machines.reach;
    let mut buttons = row().key("onboarding-foot").w_full().center_y().gap(10.);
    if ob.joined_machine().is_some() || (reach.outside() && ob.pairing.is_some()) {
        return buttons.child(action(th, label, !ob.running(), true)).child(
            theme::button(
                th,
                "machine-tour",
                &localized!(th, "Take the tour", "Hacer el recorrido"),
                Tone::Quiet,
            )
            .on_press(|s: &mut State| s.finish_machines(true)),
        );
    }
    let ready = reach.setting.is_none();
    if reach.outside() {
        buttons = buttons.child(motion::words(th, create(th, ob.running() || !ready, true)));
    } else if reach
        .network
        .as_ref()
        .is_some_and(|n| n.reach_fixed.is_none() && n.reach.is_some())
    {
        buttons = buttons.child(action(th, label, ready, true));
    }
    let main = buttons
        .child(
            theme::button(
                th,
                "machine-later",
                &localized!(th, "Later", "Más tarde"),
                Tone::Quiet,
            )
            .on_press(|s: &mut State| s.finish_machines(false)),
        )
        .child(
            theme::button(th, "onboarding-back", th.tr("Back"), Tone::Quiet).on_press(State::onboarding_back),
        );
    col()
        .w_full()
        .gap(8.)
        .child(main)
        .child(row().child(ssh_button(th)))
}
