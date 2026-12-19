//! The Machines screen's dialogs, one at a time on one sheet: pairing a device (its link as a
//! QR code and as text), comparing a pending device's phrase before letting it in, revoking a
//! device, and connecting this app to another commander by pasting a link.

use crate::i18n::Translate;
use ftll_design::theme::brand::{self, MachineIcon};
use ftll_protocol::link::Role;
use rune::{El, Key, KeyEvent, Tx, col, el, row, text_input};

use super::fleet;
use crate::app::State;
use crate::theme::dither;
use crate::theme::parts::{Keys, Lamp, Look, Tone};
use crate::theme::{self, Theme, glass, icon, motion, parts, radius, size, space, text};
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
            || m.action.is_some()
            // Roles (O2): during setup, connecting is setup's own step, not a dialog.
            || self.connect_dialog()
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
        if self.connect_dialog() {
            self.close_connect();
        }
        let m = &mut self.machines;
        m.pair = None;
        m.approve = None;
        m.revoke = None;
        m.action = None;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PairView {
    Link,
    Options,
    Code,
}

impl State {
    fn copy_pair(&mut self, tx: &mut Tx, command: bool) {
        if let Some(pairing) = self.machines.pair.as_ref().and_then(|p| p.pairing.as_ref())
            && pairing.expires > self.sidebar.now()
        {
            tx.copy(if command {
                format!("ftll join '{}'", pairing.link)
            } else {
                pairing.link.clone()
            });
        }
    }
}

fn toggle_pair(th: &Theme, key: &str, label: &str, target: PairView) -> El {
    theme::button(th, key, label, Tone::Quiet).on_press(move |s: &mut State| {
        if let Some(pair) = &mut s.machines.pair {
            pair.view = if pair.view == target {
                PairView::Link
            } else {
                target
            };
        }
    })
}

fn pair_field(th: &Theme, pairing: &ftll_protocol::machine::Pairing, remaining: i64, reveal: bool) -> El {
    let p = brand::palette(th);
    let minutes = remaining / 60_000;
    let expires = match minutes {
        0 => th.tr("Works once, for less than a minute more.").to_owned(),
        1 => th.tr("Works once, for the next minute.").to_owned(),
        n => localized!(
            th,
            "Works once, for the next {n} minutes.",
            "Un solo uso durante los próximos {n} minutos."
        ),
    };
    let link = &pairing.link;
    let app = pairing.role == Role::Client;
    let reveal_label = if reveal {
        th.tr("Hide").to_owned()
    } else {
        localized!(th, "Show link and QR", "Ver enlace y QR")
    };
    let mut field = col().w_full().gap(8.).child(
        row()
            .w_full()
            .center_y()
            .child(
                text::line(th, th.tr("Pairing link"), brand::geist(14., 500., 21.))
                    .color(p.foreground)
                    .grow(1.),
            )
            .children((!app).then(|| {
                theme::button(th, "pair-command", th.tr("Copy command"), Tone::Quiet)
                    .on_press_tx(|s: &mut State, tx: &mut Tx| s.copy_pair(tx, true))
            }))
            .child(toggle_pair(th, "pair-reveal", &reveal_label, PairView::Code)),
    );
    field = if reveal {
        field
            .child(row().w_full().center().children(parts::qr(th, link, 3.)))
            .child(parts::link_text(th, link))
    } else {
        field.child(
            row()
                .key("pair-masked")
                .w_full()
                .center_y()
                .min_h(44.)
                .py(11.)
                .px(14.)
                .radius(brand::RADIUS_FIELD)
                .fill(p.well)
                .border(1., p.input)
                .child(
                    text::line(th, "ftll://••••••••••••••••", brand::mono(14., 400., 22.))
                        .color(p.foreground),
                ),
        )
    };
    let how = if app {
        localized!(
            th,
            "Choose Connect to a construct on the other device and paste this link.",
            "Elige Conectar a un constructo en el otro dispositivo y pega este enlace."
        )
    } else {
        localized!(
            th,
            "On the other machine, run ftll join with this link, then start its satellite.",
            "En el otro equipo, ejecuta ftll join con este enlace e inicia su satélite."
        )
    };
    col().w_full().gap(12.).child(field).child(
        text::para(th, format!("{how} {expires}"), brand::geist(14., 400., 21.))
            .key("pair-expires")
            .color(p.muted_foreground),
    )
}

fn pair(s: &State, th: &Theme) -> Option<El> {
    let pair = s.machines.pair.as_ref()?;
    let p = brand::palette(th);
    let app = pair.role == Role::Client;
    let title = if app {
        th.tr("Pair an app")
    } else {
        th.tr("Pair a machine")
    };
    let mut sheet = panel(th, "pair-dialog", title.to_owned());
    if pair.view == PairView::Options {
        let picker = parts::segmented_on(
            th,
            "pair-role",
            &[th.tr("Machine"), th.tr("App")],
            usize::from(app),
            |s: &mut State, i| {
                s.pair(if i == 0 { Role::Satellite } else { Role::Client });
                if let Some(pair) = &mut s.machines.pair {
                    pair.view = PairView::Options;
                }
            },
        );
        sheet = sheet.child(picker).children((!app).then(|| pair_roles(th, pair)));
    }
    let mut actions = parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .flex_wrap()
        .child(toggle_pair(
            th,
            "pair-options",
            if pair.view == PairView::Options {
                th.tr("Done")
            } else {
                th.tr("Options")
            },
            PairView::Options,
        ))
        .child(el().grow(1.))
        .child(
            parts::Button::new(th.tr("Cancel"))
                .large()
                .tone(Tone::Quiet)
                .build(th)
                .key("pair-done")
                .on_press(State::close_pair),
        );
    if let Some(pairing) = &pair.pairing {
        let remaining = pairing.expires - s.sidebar.now();
        if remaining <= 0 {
            return Some(
                sheet
                    .child(
                        text::para(
                            th,
                            localized!(th, "This link has expired.", "Este enlace ha caducado."),
                            text::UI,
                        )
                        .color(p.muted_foreground),
                    )
                    .child(
                        actions.child(
                            theme::button(
                                th,
                                "pair-refresh",
                                &localized!(th, "New link", "Nuevo enlace"),
                                Tone::Primary,
                            )
                            .on_press(State::ask_pair),
                        ),
                    ),
            );
        }
        if pair.view != PairView::Options {
            sheet = sheet.child(pair_field(th, pairing, remaining, pair.view == PairView::Code));
        }
        if let Some(warning) = &pairing.warning {
            sheet = sheet.child(parts::failure(th, warning.clone()).key("pair-warning"));
        }
        actions = actions.child(
            parts::Button::new(th.tr("Copy link"))
                .large()
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .build(th)
                .key("pair-copy")
                .on_press_tx(|s: &mut State, tx: &mut Tx| s.copy_pair(tx, false)),
        );
    } else if let Some(error) = &pair.error {
        sheet = sheet.child(parts::failure(th, error.clone()).key("pair-error"));
    } else {
        sheet = sheet.child(
            text::para(th, th.tr("Asking the construct for a link…"), text::READ)
                .key("pair-asking")
                .color(p.muted_foreground),
        );
    }
    Some(sheet.child(actions))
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
pub(super) fn system_name(system: &str) -> &str {
    match system {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
}

pub(crate) fn approval_wait(s: &State, th: &Theme, asking: &super::Asking) -> El {
    let name = asking.nearby.name.as_str();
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
        .child(time_left(s, th, asking))
}

pub(super) fn time_left(s: &State, th: &Theme, asking: &super::Asking) -> El {
    let patience = ftll_client::remote::ASK_PATIENCE.as_secs_f64();
    let left = (patience - (s.onboarding.now - asking.since).max(0.0)).clamp(0.0, patience) as u64;

    text::line(
        th,
        // Whole minutes: a seconds count would draw between the pacer's steps.
        localized!(th, "{} min left", "quedan {} min", left.div_ceil(60)),
        text::FIGURE,
    )
    .color(th.ink3)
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

/// Setup's inline form for nearby constructs, a pairing link or a request under way.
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
    out.extend(connected(s, th));
    out.push(parts::sheet_actions(th).children(vec![
        theme::button_keys(th, "connect-cancel", back_word(s, th), Tone::Quiet, Keys::Text("esc"))
            .on_press(State::close_connect),
        connect_button,
    ]));
    Some(("pick", out))
}

pub(super) fn connected(s: &State, th: &Theme) -> Option<El> {
    s.machines.connector.as_ref()?.remote().map(|name| {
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
    })
}

pub(crate) fn checkbox(th: &Theme, key: &str, name: String, on: bool) -> El {
    let p = brand::palette(th);
    let check = el().center().size(16., 16.).radius(radius::CHECKBOX);
    let check = if on {
        check
            .fill(p.foreground)
            .child(rune::icon(&icon::CHECK, 13.).color(p.background))
    } else {
        check.border(1., p.input)
    };
    row()
        .key(key.to_owned())
        .role("checkbox")
        .checked(on)
        .label(name.clone())
        .focusable(true)
        .hit()
        .gap(10.)
        .center_y()
        .child(check)
        .child(text::line(th, name, brand::geist(14., 400., 22.)).color(p.foreground))
}

pub(crate) fn step(th: &Theme, key: &str, lamp: Lamp, label: String, words: String) -> El {
    let p = brand::palette(th);
    row()
        .key(key.to_owned())
        .w_full()
        .h(47.)
        .center_y()
        .gap(10.)
        .border_sides(glass::TOP, p.border)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            text::clipped(th, label, brand::geist(14., 400., 21.))
                .grow(1.)
                .shrink()
                .color(p.foreground),
        )
        .child(motion::words(
            th,
            text::line(th, words.clone(), brand::geist(12., 400., 18.))
                .key(format!("{key}-{words}"))
                .color(p.muted_foreground),
        ))
}

pub(super) fn panel(th: &Theme, key: &str, title: String) -> El {
    col()
        .key(key)
        .w(526.)
        .padding(4.)
        .gap(21.)
        .role("dialog")
        .label(title.clone())
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, text::IMAGE_TITLE)
                        .grow(1.)
                        .shrink()
                        .color(brand::palette(th).foreground),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("machine-action-close")
                        .on_press(State::close_machines_dialog),
                ),
        )
}

/// Leave the positioning layer mounted between dialogs. A new parent would
/// fade in with the scrim and show the thread list through the picker.
pub fn view(s: &State, th: &Theme) -> El {
    if let Some(menu) = super::actions::menu(s, th) {
        return menu;
    }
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
    // Only a visible thread has a machine button. A move from another
    // thread's context menu keeps the centered confirmation.
    if let Some(mover) = &s.machines.mover
        && s.selected.as_ref() == Some(&mover.thread)
        && crate::home::conversation_visible(s)
        && !s.chief_selected()
        && s.git.overview.is_none()
        && super::thread::of_selected(s).is_some()
        && let Some(content) = super::transfer::view(s, th)
    {
        let panel = glass::menu(
            th,
            col()
                .key(MACHINES_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| s.admit_machines())
                .child(content),
        );
        return widgets::below_picker(th, panel)
            .anchored_fit("thread-machine", rune::Side::Bottom, rune::Align::End, 4.)
            .raise()
            .modal(true, State::close_mover);
    }
    let content = crate::boat::sheets::view(s, th)
        .or_else(|| super::transfer::view(s, th))
        .or_else(|| pair(s, th))
        .or_else(|| approve(s, th))
        .or_else(|| revoke(s, th))
        .or_else(|| super::actions::sheet(s, th))
        .or_else(|| super::connect::sheet(s, th))
        // SSH bootstrap (P2)
        .or_else(|| super::ssh::view(s, th));
    widgets::sheet_with(
        th,
        "machines-dialog",
        MACHINES_GLASS,
        content,
        State::close_machines_dialog,
        State::admit_machines,
        if s.machines.action.is_some()
            || s.connect_dialog()
            || s.machines.pair.is_some()
            || s.machines.ssh.is_some()
            || s.boat.dialog()
        {
            glass::dialog
        } else {
            glass::sheet
        },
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
        Key::Enter if s.machines.pair.is_some() => {
            s.copy_pair(tx, false);
            true
        }
        Key::Enter if s.connect_dialog() => {
            s.submit_connect();
            true
        }
        Key::Enter if super::actions::confirm(s) => true,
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
