//! The Machines screen's dialogs, one at a time on one sheet: pairing a device (its link as a
//! QR code and as text), comparing a pending device's phrase before letting it in, revoking a
//! device, and connecting this app to another commander by pasting a link.

use crate::i18n::Translate;
use ftll_design::theme::brand::MachineIcon;
use ftll_protocol::link::Role;
use rune::{El, Key, KeyEvent, Tx, col, el, row, text_input};

use super::fleet;
use crate::app::State;
use crate::theme::dither;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, parts, size, space, text};
use crate::widgets;

/// The key of the sheet's glass, as the blur slot knows it.
pub const MACHINES_GLASS: &str = "machines-glass";

impl State {
    /// Whether one of the screen's dialogs is open.
    pub fn machines_dialog(&self) -> bool {
        let m = &self.machines;
        m.pair.is_some()
            || m.approve.is_some()
            || m.revoke.is_some()
            || m.remirror.is_some()
            // Roles (O2): during setup, connecting is setup's own step, not a dialog.
            || (m.connect.is_some() && !self.onboarding.open)
            || m.picker.is_some()
            // SSH bootstrap (P2)
            || m.ssh.is_some()
            // Thread transfer (H9)
            || m.mover.is_some()
            || self.boat.dialog()
    }

    /// Closes whichever dialog is open, as Escape or a press outside does.
    pub fn close_machines_dialog(&mut self) {
        if self.boat.dialog() {
            self.dismiss_boat_sheet();
            return;
        }
        // Roles (O2): stops looking on the LAN and any ask under way.
        self.close_connect();
        let m = &mut self.machines;
        m.pair = None;
        m.approve = None;
        m.revoke = None;
        m.remirror = None;
        m.picker = None;
        // SSH bootstrap (P2)
        m.ssh = None;
        // Thread transfer (H9)
        m.mover = None;
    }

    fn admit_machines(&mut self) {
        glass::BlurSlot::admit(self, MACHINES_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.machines)
        });
    }
}

fn title(th: &Theme, words: impl Into<String>) -> El {
    text::para(th, words, text::TITLE).color(th.ink)
}

// Fleet roles (F1)
/// What a machine is paired as: a thread satellite, a build and simulator machine, or its roles
/// one by one; and in words what it starts with. The link carries it.
fn pair_roles(th: &Theme, pair: &super::Pair) -> El {
    use ftll_protocol::fleet::Duty;
    let picker = parts::segmented_on(
        th,
        "pair-preset",
        &[th.tr("Runs threads"), th.tr("Build & simulator"), th.tr("Custom")],
        pair.preset,
        |s: &mut State, i| s.pair_preset(i),
    );
    let has = |duty| pair.duties.contains(&duty);
    let words = match pair.preset {
        0 => th.tr("Runs agents' threads. Its builds and simulators go to a build and simulator machine when one is online."),
        1 => th.tr("Runs no threads. Takes builds, and devices where Xcode or the Android SDK is found."),
        _ => th.tr("Starts with the roles switched on below. Devices turn on only where Xcode or the Android SDK is found."),
    };
    let mut block = col()
        .key("pair-roles")
        .w_full()
        .gap(space::X3)
        .child(picker)
        .child(
            text::para(th, words, text::UI)
                .key("pair-roles-words")
                .color(th.ink2),
        );
    if pair.preset == 2 {
        for (duty, key, label) in [
            (Duty::Threads, "pair-duty-threads", th.tr("Runs threads")),
            (Duty::Builds, "pair-duty-builds", th.tr("Build host")),
            (Duty::Devices, "pair-duty-devices", th.tr("Device host")),
            (Duty::ThreeD, "pair-duty-3d", th.tr("3D previews")),
        ] {
            block = block.child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(text::caption(th, label).color(th.ink).grow(1.0))
                    .child(
                        parts::switch(th, key, has(duty))
                            .label(label)
                            .on_press(move |s: &mut State| s.pair_duty(duty)),
                    ),
            );
        }
    }
    block
}

fn pair(s: &State, th: &Theme) -> Option<El> {
    let pair = s.machines.pair.as_ref()?;
    let app = pair.role == Role::Client;
    let picker = parts::segmented_on(
        th,
        "pair-role",
        &[th.tr("Machine"), th.tr("App")],
        usize::from(app),
        |s: &mut State, i| s.pair(if i == 0 { Role::Satellite } else { Role::Client }),
    );
    let how = if app {
        th.tr(
            "In the app on the other device, choose Connect to a construct and paste this link, or scan it.",
        )
    } else {
        th.tr("Copy this command and run it on the other machine, then start its satellite there. It joins under the name it runs as.")
    };
    let body = match (&pair.pairing, &pair.error) {
        (Some(pairing), _) => {
            let link = pairing.link.clone();
            let minutes = (pairing.expires - s.sidebar.now()).max(0) / 60_000;
            let expires = match minutes {
                0 => th.tr("Works once, for less than a minute more.").to_owned(),
                1 => th.tr("Works once, for the next minute.").to_owned(),
                n => localized!(
                    th,
                    "Works once, for the next {n} minutes.",
                    "Un solo uso durante los próximos {n} minutos."
                ),
            };
            let copied = if app {
                link.clone()
            } else {
                format!("ftll join '{link}'")
            };
            col()
                .w_full()
                .gap(space::X4)
                .child(
                    row()
                        .w_full()
                        .gap(space::X5)
                        .child(parts::qr(th, &link, parts::QR_MODULE).unwrap_or_else(el))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(space::X3)
                                .child(text::para(th, how, text::READ).color(th.ink2))
                                .child(parts::link_text(th, &link))
                                .child(
                                    text::para(th, expires, text::UI)
                                        .key("pair-expires")
                                        .color(th.ink3),
                                )
                                .children(pairing.warning.as_ref().map(|warning| {
                                    row()
                                        .w_full()
                                        .gap(space::X2)
                                        .child(parts::mark(th, Status::Failed))
                                        .child(
                                            text::para(th, warning.clone(), text::UI)
                                                .color(th.ink)
                                                .grow(1.0)
                                                .shrink(),
                                        )
                                })),
                        ),
                )
                .child(parts::sheet_actions(th).children(vec![
                    theme::button(
                        th,
                        "pair-copy",
                        if app { th.tr("Copy link") } else { th.tr("Copy command") },
                        Tone::Secondary,
                    )
                    .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copied.clone())),
                    theme::button_keys(th, "pair-done", th.tr("Done"), Tone::Primary, Keys::Text("esc"))
                        .on_press(State::close_pair),
                ]))
        }
        (None, Some(error)) => col()
            .w_full()
            .gap(space::X3)
            .child(
                row()
                    .key("pair-error")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Failed))
                    .child(
                        text::para(th, error.clone(), text::READ)
                            .color(th.ink)
                            .grow(1.0)
                            .shrink(),
                    ),
            )
            .child(parts::sheet_actions(th).children(vec![
                theme::button(th, "pair-done", th.tr("Close"), Tone::Secondary).on_press(State::close_pair),
            ])),
        (None, None) => col().w_full().child(
            text::para(th, th.tr("Asking the construct for a link…"), text::READ)
                .key("pair-asking")
                .color(th.ink3),
        ),
    };
    Some(
        col()
            .key("pair-dialog")
            .role("dialog")
            .label(if app {
                th.tr("Pair an app")
            } else {
                th.tr("Pair a machine")
            })
            .w(size::DIALOG + space::X12 * 2.0)
            .gap(space::X4)
            .child(
                row()
                    .w_full()
                    .gap(space::X3)
                    .center_y()
                    .child(
                        title(
                            th,
                            if app {
                                th.tr("Pair an app")
                            } else {
                                th.tr("Pair a machine")
                            },
                        )
                        .grow(1.0),
                    )
                    .child(picker),
            )
            .children((!app).then(|| pair_roles(th, pair)))
            .child(body),
    )
}

fn approve(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.approve.as_ref()?;
    let device = fleet(s)?.devices.iter().find(|d| &d.id == id)?;
    let phrase = device.phrase.clone().unwrap_or_default();
    Some(
        col()
            .key("approve-dialog")
            .role("dialog")
            .label(localized!(th, "Let {} join?", "¿Permitir que se una {}?", device.name))
            .w(size::DIALOG)
            .gap(space::X4)
            .child(row().center_y().gap(space::X3)
                .child(if device.role == Role::Client {
                    MachineIcon::viewer(96.)
                } else {
                    // A pending satellite hasn't reported its hardware yet.
                    MachineIcon::Studio.node(96.)
                }.key("approve-device-art"))
                .child(title(th, localized!(th, "Let {} join?", "¿Permitir que se una {}?", device.name)).shrink()))
            .child(
                text::para(
                    th,
                    localized!(th, "{} shows six words while it waits. Let it in only if they are these, in this order. If any differ, something else is asking: deny it.", "{} muestra seis palabras mientras espera. Permite el acceso solo si coinciden en este orden. Si alguna es distinta, deniega la solicitud.",
                        device.name
                    ),
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(parts::phrase(th, &phrase))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "approve-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::cancel_review),
                theme::button_keys(th, "approve-yes", th.tr("They match, let it in"), Tone::Primary, Keys::Return)
                    .on_press(State::approve),
            ])),
    )
}

fn revoke(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.revoke.as_ref()?;
    let device = fleet(s)?.devices.iter().find(|d| &d.id == id)?;
    let pending = device.status == ftll_protocol::machine::DeviceStatus::Pending;
    let (head, body, yes) = if pending {
        (
            localized!(th, "Deny {}?", "¿Denegar el acceso a {}?", device.name),
            th.tr("It is told no. It can ask again only if someone joins from that machine again.")
                .to_owned(),
            th.tr("Deny"),
        )
    } else if device.role == Role::Satellite {
        (
            localized!(th, "Revoke {}?", "¿Revocar el acceso de {}?", device.name),
            th.tr("Its link closes now and it can't link again until it pairs anew. Its threads stay readable here.").to_owned(),
            th.tr("Revoke"),
        )
    } else {
        (
            localized!(th, "Revoke {}?", "¿Revocar el acceso de {}?", device.name),
            th.tr("The app is signed out now and can't connect again until it pairs anew.")
                .to_owned(),
            th.tr("Revoke"),
        )
    };
    Some(
        col()
            .key("revoke-dialog")
            .role("dialog")
            .label(head.clone())
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, head))
            .child(text::para(th, body, text::READ).color(th.ink2))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "revoke-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::cancel_revoke),
                theme::button(th, "revoke-yes", yes, Tone::Secondary).on_press(State::revoke),
            ])),
    )
}

/// S5: mirroring again a machine whose history went backwards.
fn remirror(s: &State, th: &Theme) -> Option<El> {
    let id = s.machines.remirror.as_ref()?;
    let name = super::name_of(s, id);
    let head = localized!(th, "Mirror {name} again?", "¿Volver a sincronizar {name}?");
    let said = fleet(s)
        .and_then(|f| f.machines.iter().find(|m| &m.machine.id == id))
        .and_then(|m| m.machine.diverged.as_ref())
        .map(|d| localized!(th, "It says {}. ", "Indica {}. ", d.reason))
        .unwrap_or_default();
    let body = localized!(
        th,
        "Its history went backwards, as after restoring an older backup. {said}The construct sets its copy aside \
         (kept on disk, with the history only it holds) and copies this machine's threads again from the start. \
         Until then they leave the list.",
        "Su historial ha retrocedido, como al restaurar una copia de seguridad anterior. {said}El constructo guarda su copia en disco con el historial exclusivo que contiene y vuelve a copiar desde el principio los hilos de este equipo. Hasta entonces, no aparecerán en la lista."
    );
    Some(
        col()
            .key("remirror-dialog")
            .role("dialog")
            .label(head.clone())
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, head))
            .child(text::para(th, body, text::READ).color(th.ink2))
            .child(parts::sheet_actions(th).children(vec![
                    theme::button_keys(
                        th,
                        "remirror-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(State::cancel_remirror),
                    theme::button(th, "remirror-yes", th.tr("Mirror again"), Tone::Secondary)
                        .on_press(State::remirror),
                ])),
    )
}

/// Roles (O2): esc's word. In setup the connect page is a step, so it goes back; over Machines
/// it is a dialog, so it cancels.
fn back_word(s: &State, th: &Theme) -> &'static str {
    if s.onboarding.open {
        th.tr("Back")
    } else {
        th.tr("Cancel")
    }
}

/// Roles (O2): what a system is called on screen.
fn system_name(system: &str) -> &str {
    match system {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
}

pub(crate) fn approval_wait(s: &State, th: &Theme, asking: &super::Asking) -> El {
    let name = asking.nearby.name.as_str();
    let patience = ftll_client::remote::ASK_PATIENCE.as_secs_f64();
    let left = (patience - (s.onboarding.now - asking.since).max(0.0)).clamp(0.0, patience) as u64;

    row()
        .key("connect-waiting")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(parts::thinking(
            th,
            dither::id::HOST,
            s.appearance.pacer.tick(),
            th.ink3,
        ))
        .child(
            text::clipped(
                th,
                localized!(
                    th,
                    "Waiting for {name} to approve",
                    "Esperando a que {name} apruebe"
                ),
                text::UI,
            )
            .color(th.ink2)
            .grow(1.)
            .shrink()
            .min_w(0.),
        )
        .child(
            text::line(
                th,
                // Whole minutes: a seconds count would draw between the pacer's steps.
                localized!(th, "{} min left", "quedan {} min", left.div_ceil(60)),
                text::FIGURE,
            )
            .color(th.ink3),
        )
}

/// Roles (O2): waiting for the commander found on the LAN to let this app in: the words to
/// compare there, a live line with the time left, and on a refusal or timeout what happened and
/// Ask again.
fn asking(s: &State, th: &Theme, asking: &super::Asking) -> Vec<El> {
    let name = asking.nearby.name.as_str();
    let lead = match (&asking.failed, &asking.words) {
        (Some(_), _) => localized!(
            th,
            "Check this Mac's request on {name}, then ask again.",
            "Revisa la solicitud de este Mac en {name} y vuelve a pedirlo."
        ),
        (None, Some(_)) => localized!(
            th,
            "On {name}, open Machines. Approve this Mac only if it shows these six words.",
            "En {name}, abre Equipos. Aprueba este Mac solo si muestra estas seis palabras."
        ),
        (None, None) => localized!(
            th,
            "Reaching {name} on this network.",
            "Contactando con {name} en esta red."
        ),
    };
    let waiting = asking.failed.is_none().then(|| approval_wait(s, th, asking));
    let failed = asking
        .failed
        .as_ref()
        .map(|error| parts::failure(th, error.clone()).key("connect-error"));
    let mut actions = vec![
        theme::button_keys(
            th,
            "connect-stop",
            back_word(s, th),
            Tone::Quiet,
            Keys::Text("esc"),
        )
        .on_press(State::stop_asking),
    ];
    if asking.failed.is_some() {
        actions.push(
            parts::Button::new(localized!(th, "Ask again", "Pedir de nuevo"))
                .tone(Tone::Primary)
                .build(th)
                .key("connect-ask-again")
                .on_press(State::ask_again),
        );
    }
    // Motion (A1): the title and the lead change with the ask (reaching, the words arrived,
    // refused) as words: the old clear before the new settle.
    let form = match (&asking.failed, &asking.words) {
        (Some(_), _) => "refused",
        (None, Some(_)) => "words",
        (None, None) => "reaching",
    };
    let heading = match (&asking.failed, &asking.words) {
        (Some(_), _) => localized!(
            th,
            "{name} didn't let this Mac in",
            "{name} no dejó entrar a este Mac"
        ),
        (None, Some(_)) if s.onboarding.open => {
            localized!(th, "Approve this Mac on {name}.", "Aprueba este Mac en {name}.")
        }
        _ => localized!(
            th,
            "Asking {name} to let this Mac in",
            "Pidiendo a {name} que deje entrar a este Mac"
        ),
    };
    let heading = if s.onboarding.open {
        ftll_design::theme::onboarding::heading(th, heading)
    } else {
        title(th, heading)
    };
    vec![
        theme::motion::words(th, heading.key(format!("connect-ask-title.{form}"))),
        theme::motion::words(
            th,
            text::para(th, lead, text::READ)
                .key(format!("connect-ask-lead.{form}"))
                .color(th.ink2),
        ),
    ]
    .into_iter()
    .chain(
        asking
            .words
            .as_deref()
            .filter(|_| asking.failed.is_none())
            .map(|w| parts::phrase(th, w).key("connect-phrase")),
    )
    .chain(waiting)
    .chain(failed)
    .chain(Some(parts::sheet_actions(th).children(actions)))
    .collect()
}

/// Roles (O2): commanders this Mac can see on the LAN, each one press from asking to join.
fn nearby(s: &State, th: &Theme, found: &[ftll_client::Nearby]) -> El {
    let busy = s.machines.connect.as_ref().is_some_and(|c| c.busy.is_some());
    col()
        .key("connect-nearby")
        .w_full()
        .gap(space::X2)
        .child(text::caption(
            th,
            localized!(th, "On this network", "En esta red"),
        ))
        .child(if found.is_empty() {
            text::para(
                th,
                localized!(
                    th,
                    "No nearby constructs yet. A construct appears here when it accepts connections from other machines.",
                    "No hay constructos cerca. Aparecerán cuando acepten conexiones de otros equipos."
                ),
                text::UI,
            )
            .color(th.ink3)
            .key("connect-nearby-none")
        } else {
            col()
                .w_full()
                .border_sides(glass::TOP, th.line)
                .children(found.iter().enumerate().map(|(i, n)| {
                    row()
                        .key(format!("nearby-{}", n.id.fmt_short()))
                        .w_full()
                        .min_h(size::THREAD)
                        .gap(space::X3)
                        .center_y()
                        .border_sides(glass::BOTTOM, th.line)
                        .child(
                            col()
                                .gap(2.0)
                                .child(text::line(th, n.name.clone(), text::READ_STRONG).color(th.ink))
                                .child(text::caption(th, system_name(&n.system).to_owned())),
                        )
                        .child(el().grow(1.0))
                        .child(text::line(th, n.id.fmt_short().to_string(), text::CODE).color(th.ink3))
                        .child(
                            parts::Button::new(localized!(th, "Ask to join", "Pedir unirse"))
                                .tone(Tone::Secondary)
                                .look(if busy { Look::Disabled } else { Look::Rest })
                                .build(th)
                                .key(format!("nearby-ask-{i}"))
                                .on_press(move |s: &mut State| s.ask_nearby(i)),
                        )
                }))
        })
}

/// What connecting to a commander shows, whether in the dialog (from Machines) or in setup's
/// own frame (Roles, O2): the commanders on this network, the link field, or an ask under way.
pub(crate) fn connect_body(s: &State, th: &Theme) -> Option<Vec<El>> {
    // Motion (A1): picking a commander and asking one are two forms of the sheet, each a screen
    // of its own: the new one fades in and the old goes at once, so their titles and leads never
    // swap in place.
    let (form, body) = connect_form(s, th)?;
    Some(vec![theme::motion::screen(
        col()
            .key(format!("connect-form.{form}"))
            .w_full()
            .gap(space::X4)
            .children(body),
    )])
}

fn connect_form(s: &State, th: &Theme) -> Option<(&'static str, Vec<El>)> {
    let connect = s.machines.connect.as_ref()?;
    if let Some(ask) = &connect.asking {
        return Some(("asking", asking(s, th, ask)));
    }
    let busy = connect.busy.is_some();
    let field = text_input(&connect.link, th.text(text::CODE))
        .key("connect-link")
        .single_line()
        .secure()
        .label(th.tr("Pairing link"))
        .placeholder("ftll://…", th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(theme::radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(|s: &mut State| &mut s.machines.connect.as_mut().expect("connect is open").link)
        .on_submit(|s: &mut State, _| s.connect());
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let connect_button = parts::Button::new(th.tr("Connect"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy {
            Look::Busy
        } else if connect.link.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("connect-go")
        .on_press(State::connect);
    let mut out = vec![
        title(th, th.tr("Connect to a construct")),
        text::para(
            th,
            localized!(
                th,
                "Pick your construct, or paste its pairing link.",
                "Elige tu constructo, o pega su enlace de emparejamiento."
            ),
            text::READ,
        )
        .color(th.ink2),
        nearby(s, th, &connect.nearby),
        col()
            .w_full()
            .gap(space::X2)
            .child(text::caption(
                th,
                localized!(th, "Pairing link", "Enlace de emparejamiento"),
            ))
            .child(field)
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "The link names the construct's key, so nothing else can stand in for it.",
                        "El enlace nombra la clave del constructo, así que nada más puede suplantarlo."
                    ),
                    text::UI,
                )
                .color(th.ink3),
            ),
    ];
    out.extend(
        connect
            .error
            .as_ref()
            .map(|error| parts::failure(th, error.clone()).key("connect-error")),
    );
    out.extend(remote.map(|name| {
        row()
            .key("connect-remote")
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(
                text::para(
                    th,
                    localized!(th, "Connected to {name} now.", "Conexión establecida con {name}."),
                    text::UI,
                )
                .color(th.ink3)
                .grow(1.0)
                .shrink(),
            )
            .child(
                theme::button(
                    th,
                    "connect-local",
                    th.tr("Use the construct on this machine"),
                    Tone::Quiet,
                )
                .on_press(State::go_local),
            )
    }));
    out.push(parts::sheet_actions(th).children(vec![
        theme::button_keys(th, "connect-cancel", back_word(s, th), Tone::Quiet, Keys::Text("esc"))
            .on_press(State::close_connect),
        connect_button,
    ]));
    Some(("pick", out))
}

fn connect(s: &State, th: &Theme) -> Option<El> {
    // Roles (O2): during setup the connect step lives in setup's own frame, not over it.
    if s.onboarding.open {
        return None;
    }
    let body = connect_body(s, th)?;
    Some(
        col()
            .key("connect-dialog")
            .role("dialog")
            .label(th.tr("Connect to a construct"))
            .w(size::DIALOG)
            .gap(space::X4)
            .children(body),
    )
}

/// Leave the positioning layer mounted between dialogs. A new parent would
/// fade in with the scrim and show the thread list through the picker.
pub fn view(s: &State, th: &Theme) -> El {
    let leaving = s.appearance.blur.holder() == Some(MACHINES_GLASS);
    if s.machines.picker.is_some() || (!s.machines_dialog() && !leaving) {
        return widgets::solid_sheet(
            th,
            "machines-dialog",
            "picker-panel",
            |th| super::picker::view(s, th),
            State::close_picker,
        );
    }
    let th = glass::admitted(th, s.appearance.machines);
    let th = &th;
    let content = crate::boat::sheets::view(s, th)
        .or_else(|| super::transfer::view(s, th))
        .or_else(|| pair(s, th))
        .or_else(|| approve(s, th))
        .or_else(|| revoke(s, th))
        .or_else(|| remirror(s, th))
        .or_else(|| connect(s, th))
        // SSH bootstrap (P2)
        .or_else(|| super::ssh::view(s, th));
    widgets::sheet(
        th,
        "machines-dialog",
        MACHINES_GLASS,
        content,
        State::close_machines_dialog,
        State::admit_machines,
    )
}

/// Escape closes a dialog; Return approves a phrase under review.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.machines_dialog() {
        return false;
    }
    if crate::boat::sheets::on_key(s, key) || super::picker::on_key(s, key, tx) {
        return true;
    }
    // Thread transfer (H9)
    if super::transfer::on_key(s, key, tx) {
        return true;
    }
    match key.key {
        Key::Escape => {
            s.close_machines_dialog();
            true
        }
        Key::Enter if s.machines.approve.is_some() => {
            s.approve();
            true
        }
        // SSH bootstrap (P2): the field submits on its own; this is Return everywhere else.
        Key::Enter if s.machines.ssh.is_some() => {
            s.ssh_return();
            true
        }
        _ => false,
    }
}
