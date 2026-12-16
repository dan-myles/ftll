//! Startup and the local agent check. Only a successful report can advance setup.
use super::*;
use parts::Lamp;

pub(super) fn line(th: &Theme, light: Lamp, name: &str, detail: &str) -> El {
    row()
        .w_full()
        .min_h(46.)
        .gap(12.)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(parts::lamp(th, light, 7.))
        .child(text::para(th, name, brand::BODY).color(th.ink).grow(1.).min_w(0.))
        .child(
            text::para(th, detail, brand::geist(13., 400., 18.))
                .color(th.ink2)
                .shrink()
                .min_w(0.),
        )
}

pub(super) fn starting(s: &State, th: &Theme, since: f64) -> El {
    let ob = &s.onboarding;
    let trouble = ob.trouble.as_ref().filter(|_| ob.now - since > 8.);
    let status = if ob.started {
        let name = machine(s);
        col()
            .w_full()
            .border_sides(glass::TOP, th.line)
            .child(line(
                th,
                Lamp::Live,
                &localized!(th, "Opened local storage", "Almacenamiento local abierto"),
                "",
            ))
            .child(line(
                th,
                Lamp::Live,
                &localized!(th, "Started your construct", "Tu constructo se ha iniciado"),
                &name,
            ))
            .child(running_track(
                s,
                th,
                &localized!(th, "Reading setup", "Leyendo la configuración"),
                since,
            ))
    } else {
        running_track(
            s,
            th,
            &localized!(th, "Starting the construct", "Iniciando el constructo"),
            since,
        )
    };
    col()
        .key("starting")
        .w_full()
        .gap(22.)
        .child(header(
            th,
            localized!(th, "Starting FTLL…", "Iniciando FTLL…"),
            localized!(
                th,
                "This Mac runs your construct. Keep it awake while you work from another device.",
                "Este Mac ejecuta tu constructo. Mantenlo activo mientras trabajas desde otro dispositivo."
            ),
        ))
        .child(status)
        .children(trouble.map(|t| paper::lead(th, t).key("welcome-trouble")))
}

fn construct(s: &State, th: &Theme) -> El {
    if matches!(s.store.connection, ftll_client::Connection::Connected { .. }) {
        line(th, Lamp::Live, th.tr("Construct"), th.tr("Running"))
    } else {
        line(th, Lamp::Offline, th.tr("Construct"), th.tr("Offline"))
    }
}

pub(super) fn page(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let rows = col().w_full().border_sides(glass::TOP, th.line);
    let (title, lead, body, action) = if ob.fixing.busy() {
        let work = match ob.fix {
            Some(Fix::RestartOpenCode) => localized!(th, "Restarting OpenCode", "Reiniciando OpenCode"),
            _ => localized!(th, "Installing OpenCode", "Instalando OpenCode"),
        };
        (
            localized!(th, "Setting up OpenCode…", "Configurando OpenCode…"),
            localized!(
                th,
                "FTLL will check the agent again when setup finishes.",
                "FTLL volverá a comprobar el agente al terminar."
            ),
            running_track(s, th, &work, ob.fixing.since),
            localized!(th, "Hide", "Ocultar"),
        )
    } else if ob.doctor.busy() {
        (
            localized!(th, "Checking OpenCode…", "Comprobando OpenCode…"),
            localized!(
                th,
                "FTLL is checking whether this Mac can run agents.",
                "FTLL está comprobando si este Mac puede ejecutar agentes."
            ),
            rows.key("onboarding-progress").child(construct(s, th)).child(
                row()
                    .w_full()
                    .min_h(46.)
                    .center_y()
                    .gap(12.)
                    .child(parts::lamp(th, Lamp::Signal, 7.))
                    .child(text::line(th, "OpenCode", brand::BODY).color(th.ink).grow(1.))
                    .child(parts::running(
                        th,
                        SLOT_PROGRESS,
                        s.appearance.pacer.tick(),
                        &localized!(th, "Checking…", "Comprobando…"),
                    )),
            ),
            localized!(th, "Run in background", "Ejecutar en segundo plano"),
        )
    } else if let Some(report) = &ob.report {
        let failure = report.first_failure();
        let rows = rows.key(if failure.is_none() { "checks-ok" } else { "checks" });
        let (title, lead, rows, action) = match failure {
            None => {
                let rows = rows
                    .child(construct(s, th))
                    .child(
                        line(th, Lamp::Live, "OpenCode", &localized!(th, "Ready", "Listo"))
                            .key("check-opencode"),
                    )
                    .children(report.harness.as_ref().map(|version| {
                        line(
                            th,
                            Lamp::Live,
                            &localized!(th, "Agent connection", "Conexión del agente"),
                            &localized!(th, "Verified", "Verificada"),
                        )
                        .help(version.clone())
                    }));
                (
                    localized!(th, "The agent is ready.", "El agente está listo."),
                    localized!(
                        th,
                        "This Mac can start threads and receive work.",
                        "Este Mac puede iniciar hilos y recibir tareas."
                    ),
                    rows,
                    th.tr("Continue").to_owned(),
                )
            }
            Some(check) if check.fix == Some(Fix::InstallOpenCode) => (
                localized!(th, "Install OpenCode.", "Instala OpenCode."),
                localized!(
                    th,
                    "This Mac can coordinate your fleet now. To run OpenCode threads here, install the agent.",
                    "Este Mac ya puede coordinar tu flota. Instala el agente para ejecutar hilos de OpenCode aquí."
                ),
                rows.child(
                    line(
                        th,
                        Lamp::Offline,
                        "OpenCode",
                        check.next.as_deref().unwrap_or(th.tr("Install OpenCode")),
                    )
                    .key("check-opencode"),
                ),
                localized!(th, "Install", "Instalar"),
            ),
            Some(check) if check.fix == Some(Fix::RestartOpenCode) => (
                localized!(th, "Restart OpenCode.", "Reinicia OpenCode."),
                localized!(
                    th,
                    "FTLL will restart the local agent and check the connection again.",
                    "FTLL reiniciará el agente local y volverá a comprobar la conexión."
                ),
                rows.child(line(
                    th,
                    Lamp::Signal,
                    "OpenCode",
                    &localized!(th, "Not responding", "No responde"),
                )),
                localized!(th, "Restart", "Reiniciar"),
            ),
            Some(check) => (
                if check.id == "server" {
                    localized!(th, "The agent didn’t respond.", "El agente no respondió.")
                } else {
                    th.tr("The agent check failed").to_owned()
                },
                localized!(
                    th,
                    "Check the local agent before starting a thread.",
                    "Comprueba el agente local antes de iniciar un hilo."
                ),
                rows.child(check_row(th, check)),
                th.tr("Try again").to_owned(),
            ),
        };
        let details = ob.show_checks.then(|| {
            motion::unfold_late(
                col().key("check-details").w_full().children(
                    report
                        .checks
                        .iter()
                        .filter(|c| !(failure == Some(*c) && c.fix.is_none()))
                        .map(|c| check_row(th, c).key(format!("report-{}", c.id))),
                ),
            )
        });
        (title, lead, rows.children(details), action)
    } else {
        (
            th.tr("The agent check failed").to_owned(),
            localized!(
                th,
                "Try the check again when your construct is connected.",
                "Repite la comprobación cuando se conecte tu constructo."
            ),
            rows.child(construct(s, th)),
            th.tr("Try again").to_owned(),
        )
    };
    (
        th.tr("The agent"),
        title,
        lead,
        motion::words(th, body),
        Some((action, true)),
    )
}

pub(super) fn foot(s: &State, th: &Theme, primary: String) -> El {
    let ob = &s.onboarding;
    let mut buttons = row().key("onboarding-foot").w_full().center_y().gap(12.);
    if ob.running() {
        buttons = buttons.child(
            paper::primary(th, primary, true, true)
                .key("agent-background")
                .on_press_tx(|s: &mut State, tx: &mut Tx| s.background_agent_check(tx)),
        );
    } else {
        buttons = buttons.child(action(th, primary, true, true));
    }
    let failure = ob.report.as_ref().and_then(|r| r.first_failure());
    if !ob.fixing.busy() {
        if failure.is_some_and(|c| c.fix == Some(Fix::InstallOpenCode)) {
            buttons = buttons.child(
                theme::button(
                    th,
                    "agent-later",
                    &localized!(th, "Later", "Más tarde"),
                    Tone::Quiet,
                )
                .on_press(State::onboarding_leave),
            );
        } else if failure.is_none_or(|c| c.fix.is_some()) {
            buttons = buttons.child(
                theme::button(th, "onboarding-back", th.tr("Back"), Tone::Quiet)
                    .on_press(State::onboarding_back),
            );
        }
    }
    if !ob.running()
        && let Some(report) = &ob.report
        && (report.checks.len() > 1 || failure.is_none_or(|c| c.fix.is_some()))
    {
        let label = if ob.show_checks {
            localized!(th, "Hide details", "Ocultar detalles")
        } else {
            localized!(th, "Show details", "Ver detalles")
        };
        buttons = buttons.child(
            theme::button(th, "agent-details", &label, Tone::Quiet)
                .on_press(|s: &mut State| s.onboarding.show_checks = !s.onboarding.show_checks),
        );
    }
    buttons
}
