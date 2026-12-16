//! Settings › This Mac (O2): what this Mac is for, whether it runs agents, everything FTLL has put
//! on it, and "Remove FTLL from this Mac". The survey and the removal run in `ftll-client`
//! (`this_mac`), through the window's connector, never on the UI thread.

use ftll_client::role::Role;
use ftll_client::this_mac::Footprint;
use ftll_design::theme::brand::MachineIcon;
use rune::{El, col, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Button, Look, Tone};
use crate::theme::{self, Status, Theme, glass, space, text};

/// What the page holds.
#[derive(Default)]
pub struct ThisMac {
    /// The last survey, once it answered.
    pub footprint: Option<Footprint>,
    pub surveying: bool,
    /// The confirm under Remove is open.
    pub confirming: bool,
    pub removing: bool,
    /// What the removal did, a line each, or why it stopped.
    pub removed: Option<Result<Vec<String>, String>>,
    /// On a commander, the machine's name typed to confirm.
    pub typed: rune::TextEdit,
    // Changing role
    /// The confirm under Change role is open.
    pub changing: bool,
    /// The change is under way.
    pub switching: bool,
    /// Why the change stopped.
    pub switch_error: Option<String>,
}

impl State {
    /// Changing role: the commander becomes a client (its FTLL and login service stop; its
    /// folder stays), or a client becomes the commander (it forgets its commander and starts its
    /// own, through setup's commander start).
    pub fn change_role(&mut self) {
        let mac = &mut self.settings.this_mac;
        let (Some(footprint), Some(connector)) = (mac.footprint.clone(), self.machines.connector.clone())
        else {
            return;
        };
        if !mac.changing || mac.switching {
            return;
        }
        mac.switch_error = None;
        match footprint.role {
            Some(Role::Commander) => {
                mac.switching = true;
                connector.become_client(footprint);
            }
            _ => {
                mac.changing = false;
                connector.go_local();
                self.close_settings();
                self.onboard_starting_commander();
            }
        }
    }

    /// The commander stopped and this Mac is a client: setup's Connect step finds its commander.
    pub fn became_client(&mut self, outcome: Result<(), String>) {
        let mac = &mut self.settings.this_mac;
        mac.switching = false;
        match outcome {
            Ok(()) => {
                mac.changing = false;
                mac.footprint = None;
                self.close_settings();
                self.onboard_as_client();
            }
            Err(error) => mac.switch_error = Some(error),
        }
    }

    /// Asks what FTLL keeps on this Mac.
    pub fn survey_mac(&mut self) {
        let Some(connector) = self.machines.connector.clone() else {
            return;
        };
        if !self.settings.this_mac.surveying && !self.settings.this_mac.removing {
            self.settings.this_mac.surveying = true;
            connector.survey();
        }
    }

    pub fn surveyed(&mut self, footprint: Footprint) {
        let commander = footprint.role == Some(Role::Commander);
        let mac = &mut self.settings.this_mac;
        mac.surveying = false;
        mac.footprint = Some(footprint);
        // Its confirm says how old the last backup is.
        if commander {
            self.read_backups();
        }
    }

    pub fn open_remove_confirm(&mut self) {
        let mac = &mut self.settings.this_mac;
        mac.confirming = true;
        mac.typed = rune::TextEdit::default();
    }

    pub fn close_remove_confirm(&mut self) {
        if !self.settings.this_mac.removing {
            self.settings.this_mac.confirming = false;
        }
    }

    /// Removes everything the last survey found, once confirmed.
    pub fn remove_from_mac(&mut self) {
        let mac = &mut self.settings.this_mac;
        let (Some(footprint), Some(connector)) = (mac.footprint.clone(), self.machines.connector.clone())
        else {
            return;
        };
        if !mac.confirming || mac.removing {
            return;
        }
        // A commander's data goes only once its name is typed.
        if footprint.role == Some(Role::Commander) {
            let name = crate::onboarding::machine(self);
            if self.settings.this_mac.typed.text.trim() != name {
                return;
            }
        }
        let mac = &mut self.settings.this_mac;
        mac.removing = true;
        mac.removed = None;
        connector.remove_from_mac(footprint);
    }

    pub fn removed_from_mac(&mut self, outcome: Result<Vec<String>, String>) {
        let mac = &mut self.settings.this_mac;
        mac.removing = false;
        mac.confirming = outcome.is_err();
        mac.removed = Some(outcome);
    }
}

fn megabytes(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn line(th: &Theme, key: &str, label: String, value: String, mono: bool) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .px(space::X5)
        .py(space::X3)
        .gap(space::X4)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(text::line(th, label, text::UI).color(th.ink3).w(168.0))
        .child(
            text::para(
                th,
                // A path wraps at its slashes, however long the home folder's name is.
                if mono {
                    value.replace('/', "/\u{200B}")
                } else {
                    value
                },
                if mono { text::CODE } else { text::UI },
            )
            .color(th.ink)
            .grow(1.0)
            .shrink(),
        )
}

/// What this Mac is for, and what it runs.
fn role_lines(s: &State, th: &Theme, footprint: &Footprint) -> Vec<El> {
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let (role, agents) = match footprint.role {
        Some(Role::Client) => (
            match remote {
                Some(commander) => localized!(
                    th,
                    "Connected to your construct on {commander}",
                    "Conectado a tu constructo en {commander}"
                ),
                None => localized!(th, "A client", "Un cliente"),
            },
            localized!(
                th,
                "No. Threads run on machines in your fleet.",
                "No. Los hilos se ejecutan en los equipos de tu flota."
            ),
        ),
        Some(Role::Commander) => (
            localized!(
                th,
                "This Mac runs your construct",
                "Este Mac ejecuta tu constructo"
            ),
            localized!(th, "Yes, with OpenCode", "Sí, con OpenCode"),
        ),
        None => (
            localized!(th, "Not chosen yet", "Aún sin elegir"),
            localized!(th, "No", "No"),
        ),
    };
    vec![
        line(
            th,
            "this-mac-role",
            localized!(th, "This Mac is", "Este Mac es"),
            role,
            false,
        ),
        line(
            th,
            "this-mac-agents",
            localized!(th, "Runs agents", "Ejecuta agentes"),
            agents,
            false,
        ),
    ]
}

/// Everything FTLL keeps here, a line each.
fn kept_lines(th: &Theme, footprint: &Footprint) -> Vec<El> {
    let mut out = Vec::new();
    for (i, folder) in footprint.folders.iter().enumerate() {
        out.push(line(
            th,
            &format!("this-mac-folder-{i}"),
            match folder.kind {
                ftll_client::this_mac::FolderKind::Data => localized!(th, "Data", "Datos"),
                ftll_client::this_mac::FolderKind::Preferences => {
                    localized!(th, "Preferences", "Preferencias")
                }
            },
            format!("{}  ({})", folder.path.display(), megabytes(folder.bytes)),
            true,
        ));
    }
    if !footprint.keychain.is_empty() {
        let n = footprint.keychain.len();
        out.push(line(
            th,
            "this-mac-keychain",
            localized!(th, "Keychain", "Llavero"),
            localized!(
                th,
                "{n} item{} in {}",
                "{n} elemento{} en {}",
                if n == 1 { "" } else { "s" },
                footprint.keychain_store
            ),
            false,
        ));
    }
    for (label, file) in &footprint.services {
        out.push(line(
            th,
            &format!("this-mac-service-{label}"),
            localized!(th, "Login service", "Servicio de inicio"),
            // The file names the service (`dev.ftll.up.plist`); one path wraps where two can't.
            file.display().to_string(),
            true,
        ));
    }
    if let Some(command) = &footprint.command {
        out.push(line(
            th,
            "this-mac-command",
            localized!(th, "ftll command", "Comando ftll"),
            command.display().to_string(),
            true,
        ));
    }
    if let Some(port) = footprint.listening {
        out.push(line(
            th,
            "this-mac-port",
            localized!(th, "Listens on", "Escucha en"),
            localized!(th, "Port {port}", "Puerto {port}"),
            false,
        ));
    }
    if out.is_empty() {
        out.push(line(
            th,
            "this-mac-nothing",
            localized!(th, "Kept here", "Guardado aquí"),
            localized!(th, "Nothing", "Nada"),
            false,
        ));
    }
    out
}

/// Remove, its confirm, and what it did.
fn remove_body(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let mac = &s.settings.this_mac;
    let mut body = col()
        .key("this-mac-remove")
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .gap(space::X3);
    if let Some(Ok(done)) = &mac.removed {
        body = body
            .children(done.iter().map(|said| text::para(th, said.clone(), text::UI).color(th.ink2)))
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "FTLL is off this Mac. Quit now; opening the app again starts setup.",
                        "FTLL ya no está en este Mac. Sal ahora; al abrir la app de nuevo empieza la configuración."
                    ),
                    text::UI,
                )
                .color(th.ink),
            )
            .child(
                row().child(
                    Button::new(localized!(th, "Quit FTLL", "Salir de FTLL"))
                        .tone(Tone::Primary)
                        .build(th)
                        .key("this-mac-quit")
                        .on_press_tx(|_: &mut State, tx: &mut rune::Tx| tx.quit()),
                ),
            );
        return body;
    }
    let commander = footprint.role == Some(Role::Commander);
    let what = if commander {
        localized!(
            th,
            "This deletes this Mac's projects, threads, settings and keys, and the machines that joined it lose access to the construct.",
            "Esto borra los proyectos, hilos, ajustes y claves de este Mac, y los equipos que se unieron pierden su constructo."
        )
    } else {
        localized!(
            th,
            "Your construct keeps your projects and threads. This Mac forgets how to reach it.",
            "Tu constructo conserva tus proyectos e hilos. Este Mac olvida cómo llegar a él."
        )
    };
    // Motion (A1): closed, the sentence and Remove are one form; open, the confirm is a block
    // that unfolds from its top as its room grows, so its buttons settle last, and folds shut
    // the same way on Cancel or Esc.
    if !mac.confirming {
        return body.child(theme::motion::folded(
            col()
                .key("this-mac-remove-closed")
                .w_full()
                .gap(space::X3)
                .child(text::para(th, what, text::UI).color(th.ink2))
                .child(
                    row().child(
                        Button::new(localized!(
                            th,
                            "Remove FTLL from this Mac…",
                            "Quitar FTLL de este Mac…"
                        ))
                        .tone(Tone::Destructive)
                        .look(if footprint.is_empty() {
                            Look::Disabled
                        } else {
                            Look::Rest
                        })
                        .build(th)
                        .key("this-mac-remove-open")
                        .on_press(|s: &mut State| s.open_remove_confirm()),
                    ),
                ),
        ));
    }
    // A commander's removal destroys data: its name, typed, is the last step before the key.
    let name = crate::onboarding::machine(s);
    let matches = !commander || mac.typed.text.trim() == name;
    let confirm = col()
        .key("this-mac-remove-confirming")
        .w_full()
        .gap(space::X3)
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Everything listed above goes: the services stop and are removed, the ftll command and the keychain items are taken back, and the folders are deleted. {what}",
                    "Todo lo de arriba se va: los servicios se detienen y se quitan, el comando ftll y los elementos del llavero se retiran y las carpetas se borran. {what}"
                ),
                text::UI,
            )
            .color(th.ink),
        )
        .children(commander.then(|| backup_line(s, th)))
        .children(commander.then(|| {
            col()
                .w_full()
                .gap(space::X2)
                .child(
                    text::para(
                        th,
                        localized!(th, "Type {name} to confirm.", "Escribe {name} para confirmar."),
                        text::UI,
                    )
                    .color(th.ink2),
                )
                .child(
                    rune::text_input(&mac.typed, th.text(text::CODE))
                        .key("this-mac-typed")
                        .label(localized!(th, "The machine's name", "El nombre del equipo"))
                        .placeholder(name.clone(), th.ink3)
                        .color(th.ink)
                        .w_full()
                        .px(space::X3)
                        .py(space::X2)
                        .radius(crate::theme::radius::CONTROL)
                        .fill(th.well)
                        .border(1.0, th.line_strong)
                        .on_edit(|s: &mut State| &mut s.settings.this_mac.typed),
                )
        }))
        .children(mac.removed.as_ref().and_then(|r| r.as_ref().err()).map(|error| {
            row()
                .key("this-mac-error")
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(text::para(th, error.clone(), text::UI).color(th.ink).grow(1.0).shrink())
        }))
        .child(
            row()
                .gap(space::X3)
                .child(
                    Button::new(th.tr("Cancel"))
                        .tone(Tone::Quiet)
                        .keys(parts::Keys::Text("esc"))
                        .look(if mac.removing { Look::Disabled } else { Look::Rest })
                        .build(th)
                        .key("this-mac-remove-cancel")
                        // Focus starts here, so ↵ cancels: nothing destroys data by default.
                        .autofocus()
                        .on_press(|s: &mut State| s.close_remove_confirm()),
                )
                .child(
                    Button::new(localized!(th, "Remove everything", "Quitarlo todo"))
                        .tone(Tone::Destructive)
                        .look(if mac.removing {
                            Look::Busy
                        } else if matches {
                            Look::Rest
                        } else {
                            Look::Disabled
                        })
                        .build(th)
                        .key("this-mac-remove-confirm")
                        .on_press(State::remove_from_mac),
                ),
        );
    body.child(theme::motion::unfold_over(confirm))
}

/// The last backup's age, and the way to Backups (a commander's removal deletes what it holds).
fn backup_line(s: &State, th: &Theme) -> El {
    let status = s.settings.backups.status.as_ref();
    let said = match status.and_then(|status| status.last()) {
        Some(last) => localized!(
            th,
            "Last backup: {}",
            "Última copia: {}",
            super::backups::when(s.language(), s.sidebar.clock.or(s.settings.clock), last.at)
        ),
        None if status.is_some() => localized!(th, "No backup yet", "Aún no hay copias"),
        None => String::new(),
    };
    row()
        .key("this-mac-backup")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(text::line(th, said, text::UI).color(th.ink2))
        .child(el().grow(1.0))
        .child(
            Button::new(localized!(th, "Open Backups", "Abrir Copias"))
                .tone(Tone::Secondary)
                .build(th)
                .key("this-mac-open-backups")
                .on_press(|s: &mut State| s.open_settings_page(ftll_protocol::settings::Page::Backups)),
        )
}

/// Changing role: what moves and what stays, said before anything changes.
fn change_body(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let mac = &s.settings.this_mac;
    let commander = footprint.role == Some(Role::Commander);
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let (offer, consequence, go) = if commander {
        (
            localized!(th, "Make this Mac a client…", "Convertir este Mac en cliente…"),
            localized!(
                th,
                "The construct on this Mac stops, and so does its login service. Its projects and threads stay in its folder, but nothing runs them, and the machines that joined it go offline. To keep using them, move them to the new construct first with a backup.",
                "El constructo de este Mac se detiene, y su servicio de inicio también. Sus proyectos e hilos se quedan en su carpeta, pero nada los ejecuta, y los equipos que se unieron se desconectan. Para seguir usándolos, muévelos antes al nuevo constructo con una copia."
            ),
            localized!(
                th,
                "Stop the construct and connect",
                "Detener el constructo y conectar"
            ),
        )
    } else {
        let from = remote.unwrap_or_else(|| localized!(th, "its construct", "su constructo"));
        (
            localized!(
                th,
                "Run your construct on this Mac…",
                "Ejecutar tu constructo en este Mac…"
            ),
            localized!(
                th,
                "This Mac stops using {from}, whose projects and threads stay there. It starts its own construct, and setup checks OpenCode next.",
                "Este Mac deja de usar {from}, cuyos proyectos e hilos se quedan allí. Inicia su propio constructo, y la configuración revisa OpenCode a continuación."
            ),
            localized!(
                th,
                "Start your construct on this Mac",
                "Iniciar tu constructo en este Mac"
            ),
        )
    };
    let body = col()
        .key("this-mac-change")
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .gap(space::X3);
    // Motion (A1): closed, Change role is one form; open, its confirm unfolds from its top as
    // its room grows, buttons last, and folds shut the same way on Cancel or Esc.
    if !mac.changing {
        return body.child(theme::motion::folded(
            col().key("this-mac-change-closed").w_full().child(
                row().child(
                    Button::new(offer)
                        .tone(Tone::Secondary)
                        .build(th)
                        .key("this-mac-change-open")
                        .on_press(|s: &mut State| {
                            s.settings.this_mac.changing = true;
                            s.settings.this_mac.switch_error = None;
                        }),
                ),
            ),
        ));
    }
    let confirm = col()
        .key("this-mac-change-confirming")
        .w_full()
        .gap(space::X3)
        .child(text::para(th, consequence, text::UI).color(th.ink))
        .children(commander.then(|| backup_line(s, th)))
        .children(mac.switch_error.clone().map(|error| {
            row()
                .key("this-mac-change-error")
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(text::para(th, error, text::UI).color(th.ink).grow(1.0).shrink())
        }))
        .child(
            row()
                .gap(space::X3)
                .child(
                    Button::new(th.tr("Cancel"))
                        .tone(Tone::Quiet)
                        .keys(parts::Keys::Text("esc"))
                        .look(if mac.switching { Look::Disabled } else { Look::Rest })
                        .build(th)
                        .key("this-mac-change-cancel")
                        .autofocus()
                        .on_press(|s: &mut State| {
                            if !s.settings.this_mac.switching {
                                s.settings.this_mac.changing = false;
                            }
                        }),
                )
                .child(
                    Button::new(go)
                        .tone(Tone::Secondary)
                        .look(if mac.switching { Look::Busy } else { Look::Rest })
                        .build(th)
                        .key("this-mac-change-confirm")
                        .on_press(State::change_role),
                ),
        );
    body.child(theme::motion::unfold_over(confirm))
}

/// The page's cards.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let mac = &s.settings.this_mac;
    let Some(footprint) = &mac.footprint else {
        return vec![super::view::card(
            th,
            th.tr("This Mac"),
            vec![
                el().key("this-mac-loading").px(space::X5).py(space::X4).child(
                    text::line(
                        th,
                        localized!(th, "Looking at this Mac…", "Revisando este Mac…"),
                        text::UI,
                    )
                    .color(th.ink3),
                ),
            ],
        )];
    };
    let icon = if ["Mac Studio", "Mac mini", "Mac Pro", "iMac"]
        .iter()
        .any(|model| footprint.device.starts_with(model))
    {
        MachineIcon::Studio
    } else {
        MachineIcon::Mac
    };
    let mut cards = vec![
        super::view::card(
            th,
            th.tr("This Mac"),
            vec![
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X3)
                    .py(space::X3)
                    .child(icon.icon(90.).key("this-mac-art"))
                    .child(
                        col()
                            .w(0.)
                            .grow(1.)
                            .shrink()
                            .children((!footprint.device.is_empty()).then(|| {
                                text::para(th, &footprint.device, text::UI_STRONG)
                                    .px(space::X5)
                                    .color(th.ink)
                            }))
                            .children(role_lines(s, th, footprint)),
                    ),
            ],
        ),
        // Connection lamp (O2): the same facts the lamp's card has.
        super::view::card(
            th,
            &localized!(th, "Connection", "Conexión"),
            crate::connection::facts_rows(s, th),
        ),
        super::view::card(
            th,
            &localized!(th, "What FTLL keeps here", "Lo que FTLL guarda aquí"),
            kept_lines(th, footprint),
        ),
        super::view::card(
            th,
            &localized!(th, "Change role", "Cambiar de función"),
            vec![change_body(s, th, footprint)],
        ),
        super::view::card(
            th,
            &localized!(th, "Remove FTLL from this Mac", "Quitar FTLL de este Mac"),
            vec![remove_body(s, th, footprint)],
        ),
    ];
    if mac.changing || mac.confirming {
        cards.extend(super::view::fleet_rows(s, th, false));
    }
    cards
}
