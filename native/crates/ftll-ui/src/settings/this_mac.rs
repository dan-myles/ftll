//! Settings › This Mac (O2): what this Mac is for, whether it runs agents, everything FTLL has put
//! on it, and "Remove FTLL from this Mac". The survey and the removal run in `ftll-client`
//! (`this_mac`), through the window's connector, never on the UI thread.

use crate::connection::{self, Phase};
use ftll_client::role::Role;
use ftll_client::this_mac::{Footprint, Removal};
use ftll_design::theme::brand::{self, MachineIcon};
use rune::{El, col, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Button, Look, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, space, text};

/// What the page holds.
#[derive(Default)]
pub struct ThisMac {
    /// The last survey, once it answered.
    pub footprint: Option<Footprint>,
    pub surveying: bool,
    /// Expand the connection facts even when the sidebar is hidden.
    pub details: bool,
    /// The removal dialog is open.
    pub confirming: bool,
    pub removing: bool,
    /// What the removal did, a line each, or why it stopped.
    pub removed: Option<Result<Vec<String>, String>>,
    pub erase: bool,
    pub run_here: bool,
    pub typed: rune::TextEdit,
    // Changing role
    /// The role dialog is open.
    pub changing: bool,
    /// The change is under way.
    pub switching: bool,
    /// Why the change stopped.
    pub switch_error: Option<String>,
}

impl State {
    /// Opening the pairing dialog keeps the current connection until a new one succeeds.
    pub fn change_role(&mut self) {
        let mac = &mut self.settings.this_mac;
        let (Some(footprint), Some(connector)) = (mac.footprint.clone(), self.machines.connector.clone())
        else {
            return;
        };
        if !mac.changing || mac.switching || mac.removing || mac.confirming {
            return;
        }
        mac.switch_error = None;
        match footprint.role {
            Some(Role::Commander) => {
                mac.switching = true;
                connector.become_client(footprint);
            }
            _ if !mac.run_here => {
                self.close_settings();
                self.open_connect();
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
        if mac.changing
            || mac.switching
            || mac.removing
            || mac.footprint.as_ref().is_none_or(Footprint::is_empty)
        {
            return;
        }
        mac.confirming = true;
        mac.erase = false;
        mac.typed = rune::TextEdit::default();
    }

    pub fn close_remove_confirm(&mut self) {
        let mac = &mut self.settings.this_mac;
        if !mac.removing {
            mac.confirming = false;
            mac.erase = false;
            mac.typed = rune::TextEdit::default();
        }
    }

    pub(super) fn dismiss_mac(&mut self) {
        self.close_remove_confirm();
        let mac = &mut self.settings.this_mac;
        if !mac.switching {
            mac.changing = false;
            mac.run_here = false;
            mac.switch_error = None;
        }
    }

    fn removal(&self, footprint: &Footprint) -> Option<Removal> {
        let mac = &self.settings.this_mac;
        if !mac.confirming || mac.removing || mac.changing || mac.switching || footprint.is_empty() {
            return None;
        }
        if !mac.erase {
            return Some(Removal::App);
        }
        let name = confirmation(self, footprint);
        (!name.trim().is_empty() && mac.typed.text == name).then_some(Removal::IncludingConstruct)
    }

    pub fn remove_from_mac(&mut self) {
        let mac = &self.settings.this_mac;
        let (Some(found), Some(connector)) = (&mac.footprint, &self.machines.connector) else {
            return;
        };
        let Some(scope) = self.removal(found) else {
            return;
        };
        let found = found.clone();
        let mac = &mut self.settings.this_mac;
        mac.removing = true;
        mac.removed = None;
        connector.remove_from_mac(found, scope);
    }

    pub fn removed_from_mac(&mut self, outcome: Result<Vec<String>, String>) {
        let mac = &mut self.settings.this_mac;
        mac.removing = false;
        mac.confirming = outcome.is_err();
        mac.removed = Some(outcome);
        if !mac.confirming {
            self.close_remove_confirm();
        }
    }
}

fn megabytes(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn line(th: &Theme, key: &str, label: String, value: String, measure: Option<String>) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(50.)
        .py(9.)
        .gap(12.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(
            text::para(th, label, brand::geist(14., 400., 21.))
                .color(th.ink2)
                .w(165.)
                .shrink(),
        )
        .child(
            text::para(th, value, brand::CODE)
                .color(th.ink)
                .grow(1.)
                .min_w(0.)
                .wrap_anywhere(),
        )
        .children(measure.map(|number| text::line(th, number, brand::mono(12., 400., 18.)).color(th.ink2)))
}

fn title(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let mac = &s.settings.this_mac;
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(6.)
                .child(text::line(th, th.tr("This Mac"), brand::PAGE_TITLE).color(th.ink))
                .children((!footprint.device.is_empty()).then(|| {
                    text::para(th, footprint.device.clone(), brand::geist(15., 400., 23.)).color(th.ink2)
                })),
        )
        .children((!matches!(mac.removed, Some(Ok(_)))).then(|| {
            theme::button(
                th,
                "this-mac-change-open",
                &localized!(th, "Change role", "Cambiar de función"),
                Tone::Secondary,
            )
            .on_press(|s: &mut State| {
                if s.settings.this_mac.confirming || s.settings.this_mac.switching {
                    return;
                }
                s.settings.this_mac.changing = true;
                s.settings.this_mac.switch_error = None;
            })
        }))
}

/// The connection card retains the build, key and uptime behind the route.
fn identity(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let icon = if ["Mac Studio", "Mac mini", "Mac Pro", "iMac"]
        .iter()
        .any(|model| footprint.device.starts_with(model))
    {
        MachineIcon::Studio
    } else {
        MachineIcon::Mac
    };
    let (status, lamp) = connection::lamp_line(s, th);
    let phase = connection::phase(s);
    let (title, detail) = match footprint.role {
        Some(Role::Client) => {
            let name = connection::commander(s);
            let title = match phase {
                Phase::Connected | Phase::Back => localized!(
                    th,
                    "Connected to your construct on {name}",
                    "Conectado a tu constructo en {name}"
                ),
                Phase::Here => localized!(th, "This Mac is a client", "Este Mac es un cliente"),
                _ => lamp.clone(),
            };
            (
                title,
                localized!(
                    th,
                    "This Mac is a viewer. Your construct assigns work to the machines in your fleet.",
                    "Este Mac es un visor. Tu constructo asigna el trabajo a los equipos de tu flota."
                ),
            )
        }
        Some(Role::Commander) => (
            match phase {
                Phase::Here | Phase::Connected | Phase::Back => localized!(
                    th,
                    "This Mac runs your construct",
                    "Este Mac ejecuta tu constructo"
                ),
                _ => lamp.clone(),
            },
            localized!(
                th,
                "Your construct manages your projects, threads and fleet here.",
                "Tu constructo gestiona aquí tus proyectos, hilos y flota."
            ),
        ),
        None => (
            localized!(th, "No role chosen", "Sin función elegida"),
            localized!(
                th,
                "Choose whether to run your construct here or connect to another machine.",
                "Elige si ejecutar tu constructo aquí o conectarte a otro equipo."
            ),
        ),
    };
    let route = match phase {
        Phase::Here => th.tr("This Mac").to_owned(),
        Phase::Connected | Phase::Back => {
            let link = s.store.link.as_ref();
            connection::route_chip(th, link.and_then(|l| l.route), link.and_then(|l| l.rtt_ms))
        }
        _ => th.tr("Details").to_owned(),
    };
    row()
        .key("this-mac-role")
        .w_full()
        .center_y()
        .gap(23.)
        .pt(15.)
        .pb(20.)
        .border_sides([1., 0., 1., 0.], th.line)
        .child(icon.icon(90.).key("this-mac-art"))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(5.)
                .child(text::para(th, title, text::DEVICE_TITLE).color(th.ink))
                .child(
                    text::para(th, detail, brand::geist(14., 400., 21.))
                        .key("this-mac-agents")
                        .color(th.ink2),
                ),
        )
        .child(
            theme::motion::hover(
                row()
                    .key("this-mac-link")
                    .role("button")
                    .hit()
                    .focusable(true)
                    .checked(s.settings.this_mac.details)
                    .label(localized!(th, "Connection details", "Detalles de conexión"))
                    .gap(7.)
                    .center_y()
                    .min_h(32.)
                    .child(parts::lamp(
                        th,
                        match status {
                            Status::Online => parts::Lamp::Live,
                            Status::Running => parts::Lamp::On,
                            _ => parts::Lamp::Offline,
                        },
                        7.,
                    ))
                    .child(text::line(th, route, brand::mono(12., 400., 18.)).color(th.status(status))),
                th.hover,
            )
            .on_press(|s: &mut State| s.settings.this_mac.details = !s.settings.this_mac.details),
        )
}

/// Everything FTLL keeps here, a line each.
fn kept_lines(th: &Theme, footprint: &Footprint) -> Vec<El> {
    let mut out = Vec::new();
    for (i, folder) in footprint.folders.iter().enumerate() {
        out.push(line(
            th,
            &format!("this-mac-folder-{i}"),
            match folder.kind {
                ftll_client::this_mac::FolderKind::Data if footprint.role == Some(Role::Client) => {
                    localized!(th, "Pairing data", "Datos de enlace")
                }
                ftll_client::this_mac::FolderKind::Data => localized!(th, "Data", "Datos"),
                ftll_client::this_mac::FolderKind::Preferences => {
                    localized!(th, "Preferences", "Preferencias")
                }
            },
            folder.path.display().to_string(),
            Some(megabytes(folder.bytes)),
        ));
    }
    if !footprint.keychain.is_empty() {
        let n = footprint.keychain.len();
        out.push(line(
            th,
            "this-mac-keychain",
            localized!(th, "Keychain", "Llavero"),
            footprint.keychain_store.to_owned(),
            Some(localized!(
                th,
                "{n} item{}",
                "{n} elemento{}",
                if n == 1 { "" } else { "s" }
            )),
        ));
    }
    if footprint.services.is_empty() && !footprint.is_empty() {
        out.push(line(
            th,
            "this-mac-no-service",
            localized!(th, "Login service", "Servicio de inicio"),
            th.tr("Off").to_owned(),
            None,
        ));
    }
    for (label, file) in &footprint.services {
        out.push(line(
            th,
            &format!("this-mac-service-{label}"),
            localized!(th, "Login service", "Servicio de inicio"),
            // The file names the service (`dev.ftll.up.plist`); one path wraps where two can't.
            file.display().to_string(),
            None,
        ));
    }
    if let Some(command) = &footprint.command {
        out.push(line(
            th,
            "this-mac-command",
            localized!(th, "ftll command", "Comando ftll"),
            command.display().to_string(),
            None,
        ));
    }
    if let Some(port) = footprint.listening {
        out.push(line(
            th,
            "this-mac-port",
            localized!(th, "Listens on", "Escucha en"),
            localized!(th, "Port {port}", "Puerto {port}"),
            None,
        ));
    }
    if out.is_empty() {
        out.push(line(
            th,
            "this-mac-nothing",
            localized!(th, "Kept here", "Guardado aquí"),
            localized!(th, "Nothing", "Nada"),
            None,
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
        .border_sides(glass::TOP, th.line)
        .py(18.)
        .gap(space::X3);
    if let Some(Ok(done)) = &mac.removed {
        body = body
            .children(
                done.iter()
                    .map(|said| text::para(th, said.clone(), text::UI).color(th.ink2)),
            )
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Removal complete. Quit FTLL to finish.",
                        "Se completó la eliminación. Sal de FTLL para terminar."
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
    body.child(
        row()
            .key("this-mac-remove-closed")
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(4.)
                    .child(
                        text::para(
                            th,
                            localized!(th, "Remove FTLL from this Mac", "Quitar FTLL de este Mac"),
                            brand::geist(15., 500., 23.),
                        )
                        .color(th.ink),
                    )
                    .child(
                        text::para(
                            th,
                            localized!(
                                th,
                                "Remove local pairing details, preferences and the login service.",
                                "Quita el enlace local, las preferencias y el servicio de inicio."
                            ),
                            brand::geist(14., 400., 21.),
                        )
                        .color(th.ink2),
                    ),
            )
            .child(
                Button::new(localized!(th, "Remove FTLL…", "Quitar FTLL…"))
                    .tone(Tone::Secondary)
                    .look(if footprint.is_empty() {
                        Look::Disabled
                    } else {
                        Look::Rest
                    })
                    .build(th)
                    .key("this-mac-remove-open")
                    .on_press(State::open_remove_confirm),
            ),
    )
}

// A client may still have a previous local Construct. Never use its remote host as confirmation.
fn confirmation(s: &State, footprint: &Footprint) -> String {
    if footprint.role == Some(Role::Commander)
        && let ftll_client::Connection::Connected { machine } = &s.store.connection
    {
        machine.0.clone()
    } else {
        "DELETE".into()
    }
}

fn actions(th: &Theme, key: &str, busy: bool, primary: El) -> El {
    parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .flex_wrap()
        .child(
            Button::new(th.tr("Cancel"))
                .tone(Tone::Quiet)
                .large()
                .build_paper(th)
                .key(format!("this-mac-{key}-cancel"))
                .disabled(busy)
                .on_press(State::dismiss_mac),
        )
        .child(primary)
}

fn remove_sheet(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let mac = &s.settings.this_mac;
    let label = localized!(
        th,
        "Also remove local construct data",
        "Eliminar también los datos del constructo local"
    );
    let checkbox = row()
        .key("this-mac-erase")
        .w_full()
        .center_y()
        .gap(10.)
        .role("checkbox")
        .checked(mac.erase)
        .label(label.clone())
        .focusable(true)
        .hit()
        .disabled(mac.removing)
        .child(
            row()
                .w(16.)
                .h(16.)
                .radius(4.)
                .border(1., th.line_strong)
                .center_y()
                .justify_center()
                .children(mac.erase.then(|| icon::small(&icon::CHECK, th.ink))),
        )
        .child(
            text::para(th, label, brand::geist(14., 400., 22.))
                .color(th.ink)
                .shrink(),
        )
        .on_press(|s: &mut State| {
            let mac = &mut s.settings.this_mac;
            if mac.confirming && !mac.removing {
                mac.erase = !mac.erase;
                mac.typed = rune::TextEdit::default();
            }
        });
    let fields = col()
        .w_full()
        .gap(13.)
        .child(checkbox)
        .children(mac.erase.then(|| {
            let name = confirmation(s, footprint);
            let warning = localized!(
                th,
                "Local projects, threads and keys will be deleted. Type {name} to confirm.",
                "Se borrarán los proyectos, hilos y claves locales. Escribe {name} para confirmar."
            );
            let input = rune::text_input(&mac.typed, th.text(text::CODE))
                .key("this-mac-typed")
                .label(localized!(
                    th,
                    "Type {name} to confirm.",
                    "Escribe {name} para confirmar."
                ))
                .single_line()
                .placeholder(name, th.ink3)
                .color(th.ink)
                .w_full()
                .px(12.)
                .py(8.)
                .radius(theme::radius::CONTROL)
                .fill(th.well)
                .border(1., th.line_strong)
                .on_edit_opt(|s: &mut State| {
                    let mac = &mut s.settings.this_mac;
                    (mac.confirming && mac.erase && !mac.removing).then_some(&mut mac.typed)
                });
            motion::unfold(
                col()
                    .key("this-mac-erase-fields")
                    .w_full()
                    .gap(8.)
                    .child(text::para(th, warning, text::UI).color(th.ink))
                    .child(input),
            )
        }));
    let enabled = s.removal(footprint).is_some();
    let remove = Button::new(localized!(th, "Remove FTLL", "Quitar FTLL"))
        .tone(Tone::Destructive)
        .look(if mac.removing {
            Look::Busy
        } else if enabled {
            Look::Rest
        } else {
            Look::Disabled
        })
        .large()
        .build_paper(th)
        .key("this-mac-remove-confirm")
        .disabled(!enabled)
        .on_press(State::remove_from_mac);
    let description = localized!(
        th,
        "This removes local pairing details, preferences and the login service. Check your backups before removing construct data.",
        "Se eliminarán los datos de enlace locales, las preferencias y el servicio de inicio. Revisa tus copias de seguridad antes de borrar los datos del constructo."
    );
    super::view::panel(
        th,
        "this-mac-remove-confirming",
        localized!(th, "Remove FTLL from this Mac?", "¿Quitar FTLL de este Mac?"),
        State::dismiss_mac,
    )
    .child(text::para(th, description, brand::geist(15., 400., 23.)).color(th.ink))
    .child(fields)
    .children((footprint.role == Some(Role::Commander)).then(|| backup_line(s, th)))
    .children(
        mac.removed
            .as_ref()
            .and_then(|r| r.as_ref().err())
            .map(|error| super::view::failure(th, "this-mac-error", error)),
    )
    .child(actions(th, "remove", mac.removing, remove))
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

fn role_choice(th: &Theme, run_here: bool, selected: bool) -> El {
    let label = if run_here {
        localized!(
            th,
            "Run my construct on this Mac",
            "Ejecutar mi constructo en este Mac"
        )
    } else {
        localized!(th, "Change construct…", "Cambiar de constructo…")
    };
    let option = row()
        .key(if run_here {
            "this-mac-local"
        } else {
            "this-mac-other"
        })
        .role("radio")
        .label(label.clone())
        .checked(selected)
        .focusable(true)
        .hit()
        .w_full()
        .gap(12.)
        .center_y()
        .px(15.)
        .py(14.)
        .radius(7.)
        .border(1., if selected { th.ink2 } else { th.line })
        .child(
            row()
                .w(16.)
                .h(16.)
                .radius(12.)
                .border(1., th.ink2)
                .center_y()
                .justify_center()
                .children(selected.then(|| el().w(8.).h(8.).radius(9.).fill(th.ink))),
        )
        .child(
            text::para(th, label, brand::geist(15., 500., 23.))
                .color(th.ink)
                .shrink(),
        );
    let option = if selected {
        option.fill(brand::palette(th).card)
    } else {
        motion::hover(option, th.hover)
    };
    option.on_press(move |s: &mut State| s.settings.this_mac.run_here = run_here)
}

fn change_sheet(s: &State, th: &Theme, footprint: &Footprint) -> El {
    let mac = &s.settings.this_mac;
    let commander = footprint.role == Some(Role::Commander);
    let detail = if commander {
        localized!(
            th,
            "This stops the construct and its login service on this Mac. Projects and threads stay here. Other machines will lose their connection.",
            "El constructo y su servicio de inicio se detendrán en este Mac. Los proyectos e hilos seguirán aquí. Los demás equipos perderán la conexión."
        )
    } else {
        let name = connection::commander(s);
        localized!(
            th,
            "Changing roles disconnects this Mac from {name}. Work on {name} keeps running.",
            "Al cambiar de función, este Mac se desconecta de {name}. El trabajo en {name} continúa."
        )
    };
    super::view::panel(
        th,
        "this-mac-change-confirming",
        localized!(th, "Change this Mac’s role?", "¿Cambiar la función de este Mac?"),
        State::dismiss_mac,
    )
    .child(text::para(th, detail, brand::geist(15., 400., 23.)).color(th.ink))
    .child(if commander {
        backup_line(s, th)
    } else {
        col()
            .role("radiogroup")
            .w_full()
            .gap(5.)
            .child(role_choice(th, false, !mac.run_here))
            .child(role_choice(th, true, mac.run_here))
    })
    .children(
        mac.switch_error
            .as_ref()
            .map(|error| super::view::failure(th, "this-mac-change-error", error)),
    )
    .child(actions(
        th,
        "change",
        mac.switching,
        Button::new(th.tr("Continue"))
            .tone(Tone::Primary)
            .large()
            .keys(parts::Keys::Return)
            .look(if mac.switching { Look::Busy } else { Look::Rest })
            .build_paper(th)
            .key("this-mac-change-confirm")
            .on_press(State::change_role),
    ))
}

pub(super) fn visible(s: &State) -> bool {
    let mac = &s.settings.this_mac;
    s.sidebar.settings
        && s.settings.page == ftll_protocol::settings::Page::ThisMac
        && mac.footprint.is_some()
        && (mac.changing || mac.confirming)
}

pub(super) fn sheet(s: &State, th: &Theme) -> Option<El> {
    let mac = &s.settings.this_mac;
    let footprint = mac.footprint.as_ref()?;
    Some(if mac.changing {
        change_sheet(s, th, footprint)
    } else {
        remove_sheet(s, th, footprint)
    })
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
    let can_reveal = !matches!(mac.removed, Some(Ok(_)))
        && cfg!(target_os = "macos")
        && footprint
            .folders
            .iter()
            .any(|f| f.kind == ftll_client::this_mac::FolderKind::Data);
    let stored = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            text::line(
                th,
                localized!(th, "Stored on this Mac", "Guardado en este Mac"),
                brand::geist(18., 520., 27.),
            )
            .color(th.ink),
        )
        .child(el().grow(1.))
        .children(can_reveal.then(|| {
            theme::button(
                th,
                "this-mac-reveal",
                &localized!(th, "Show in Finder ↗", "Mostrar en Finder ↗"),
                Tone::Quiet,
            )
            .on_press(|s: &mut State| {
                if let Some(connector) = s.machines.connector.as_ref() {
                    connector.show_data_folder();
                }
            })
        }));
    let mut page = vec![title(s, th, footprint), identity(s, th, footprint)];
    if mac.details {
        page.push(theme::motion::unfold(
            col()
                .w_full()
                .key("this-mac-details")
                .children(connection::facts_rows(s, th)),
        ));
    }
    page.push(
        col()
            .key("this-mac-storage")
            .w_full()
            .gap(15.)
            .child(stored)
            .child(
                col()
                    .w_full()
                    .children(kept_lines(th, footprint))
                    .child(remove_body(s, th, footprint)),
            ),
    );
    page
}
