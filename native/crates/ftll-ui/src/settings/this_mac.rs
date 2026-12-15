//! Settings › This Mac (O2): what this Mac is for, whether it runs agents, everything FTLL has put
//! on it, and "Remove FTLL from this Mac". The survey and the removal run in `ftll-client`
//! (`this_mac`), through the window's connector, never on the UI thread.

use ftll_client::role::Role;
use ftll_client::this_mac::Footprint;
use rune::{El, col, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Button, Look, Tone};
use crate::theme::{Status, Theme, glass, space, text};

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
}

impl State {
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
        let mac = &mut self.settings.this_mac;
        mac.surveying = false;
        mac.footprint = Some(footprint);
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
                Some(commander) => localized!(th, "A client of {commander}", "Cliente de {commander}"),
                None => localized!(th, "A client", "Un cliente"),
            },
            localized!(
                th,
                "No. Threads run on your commander's machines.",
                "No. Los hilos se ejecutan en los equipos de tu coordinador."
            ),
        ),
        Some(Role::Commander) => (
            localized!(th, "The commander", "El coordinador"),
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
            localized!(th, "Folder", "Carpeta"),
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
    let what = match footprint.role {
        Some(Role::Commander) => localized!(
            th,
            "This deletes this Mac's projects, threads, settings and keys, and the machines that joined it lose their commander. Back up first in Settings › Backups if you may want them.",
            "Esto borra los proyectos, hilos, ajustes y claves de este Mac, y los equipos que se unieron pierden su coordinador. Haz una copia en Ajustes › Copias si puedes necesitarlos."
        ),
        _ => localized!(
            th,
            "Your commander keeps your projects and threads. This Mac forgets how to reach it.",
            "Tu coordinador conserva tus proyectos e hilos. Este Mac olvida cómo llegar a él."
        ),
    };
    if !mac.confirming {
        return body.child(text::para(th, what, text::UI).color(th.ink2)).child(
            row().child(
                Button::new(localized!(
                    th,
                    "Remove FTLL from this Mac…",
                    "Quitar FTLL de este Mac…"
                ))
                .tone(Tone::Secondary)
                .look(if footprint.is_empty() {
                    Look::Disabled
                } else {
                    Look::Rest
                })
                .build(th)
                .key("this-mac-remove-open")
                .on_press(|s: &mut State| s.settings.this_mac.confirming = true),
            ),
        );
    }
    body = body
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
                        .look(if mac.removing { Look::Disabled } else { Look::Rest })
                        .build(th)
                        .key("this-mac-remove-cancel")
                        .on_press(|s: &mut State| s.settings.this_mac.confirming = false),
                )
                .child(
                    Button::new(localized!(th, "Remove everything", "Quitarlo todo"))
                        .tone(Tone::Primary)
                        .look(if mac.removing { Look::Busy } else { Look::Rest })
                        .build(th)
                        .key("this-mac-remove-confirm")
                        .on_press(State::remove_from_mac),
                ),
        );
    body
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
    vec![
        super::view::card(th, th.tr("This Mac"), role_lines(s, th, footprint)),
        super::view::card(
            th,
            &localized!(th, "What FTLL keeps here", "Lo que FTLL guarda aquí"),
            kept_lines(th, footprint),
        ),
        super::view::card(
            th,
            &localized!(th, "Remove FTLL from this Mac", "Quitar FTLL de este Mac"),
            vec![remove_body(s, th, footprint)],
        ),
    ]
}
