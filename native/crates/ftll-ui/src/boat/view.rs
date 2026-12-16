//! Boat's card in Settings › Machines, and its section on the Machines screen.
//!
//! A tile reads top to bottom: its mark and name with its size, then two readouts on the well,
//! **Provider** (what Boat says the VM is doing) and **FTLL** (whether its satellite is
//! registered and answering), never merged; then its auto-stop, cost so far, what FTLL is doing
//! to it, a failure if any, and its actions or the confirm that says what happens to running work.

use crate::i18n::Translate;
use ftll_design::theme::brand::MachineIcon;
use ftll_protocol::provision::{Provider, Rented};
use rune::{El, col, el, row, text_input};

use super::{Act, AddForm, TTL_HOURS, rent};
use crate::app::State;
use crate::theme::parts::{self, Look, Tone};
use crate::theme::{self, Status, Theme, glass, radius, size, space, text};

/// `$1.23` from millionths of a dollar, rounded up to the cent.
pub fn dollars(micro: u64) -> String {
    let cents = micro.div_ceil(10_000);
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// `4 vCPU, 8 GB` for a Boat size.
fn shape(size: &str) -> Option<(u32, u32)> {
    Some(match size {
        "small" => (2, 4),
        "default" => (4, 8),
        "large" => (8, 16),
        "xlarge" => (16, 32),
        _ => return None,
    })
}

fn hours_words(th: &Theme, secs: u64) -> String {
    let h = secs / 3600;
    if secs.is_multiple_of(3600) {
        localized!(th, "{h} h", "{h} h")
    } else {
        localized!(th, "{} min", "{} min", secs / 60)
    }
}

fn provider_words(th: &Theme, state: &str) -> String {
    match state {
        "requested" => localized!(th, "Requested", "Solicitada"),
        "starting" => localized!(th, "Starting", "Arrancando"),
        "running" => localized!(th, "Running", "En marcha"),
        "stopping" => localized!(th, "Stopping", "Deteniéndose"),
        "stopped" => localized!(th, "Stopped, disk kept", "Detenida, disco guardado"),
        "errored" => localized!(th, "Error at Boat", "Error en Boat"),
        "deleted" => localized!(th, "Deleted", "Eliminada"),
        other => other.to_owned(),
    }
}

fn provider_mark(state: &str) -> Status {
    match state {
        "running" => Status::Online,
        "requested" | "starting" | "stopping" => Status::Running,
        "errored" => Status::Failed,
        _ => Status::Offline,
    }
}

fn health_words(th: &Theme, health: &str) -> String {
    match health {
        "pending" => localized!(th, "Not set up yet", "Sin configurar"),
        "pairing" => localized!(th, "Joining this construct", "Uniéndose al constructo"),
        "registered" => localized!(th, "Joined, checking OpenCode", "Unida, comprobando OpenCode"),
        "healthy" => localized!(th, "Healthy", "Sana"),
        "degraded" => localized!(th, "Joined, failing its check", "Unida, falla la comprobación"),
        "offline" => localized!(th, "Offline", "Sin conexión"),
        other => other.to_owned(),
    }
}

fn health_mark(health: &str) -> Status {
    match health {
        "healthy" => Status::Online,
        "pairing" | "registered" => Status::Running,
        "degraded" => Status::Failed,
        _ => Status::Offline,
    }
}

fn op_words(th: &Theme, op: &str) -> String {
    match op {
        "create" => localized!(th, "Creating at Boat", "Creando en Boat"),
        "bootstrap" => localized!(th, "Installing FTLL and pairing", "Instalando FTLL y emparejando"),
        "stop" => localized!(th, "Stopping", "Deteniendo"),
        "resume" => localized!(th, "Resuming", "Reanudando"),
        "drain" => localized!(
            th,
            "Draining: no new work, waiting for running work",
            "Vaciando: sin trabajo nuevo, esperando el actual"
        ),
        "delete" => localized!(th, "Deleting", "Eliminando"),
        other => other.to_owned(),
    }
}

/// What a confirm says will happen.
fn consequence(th: &Theme, act: Act) -> String {
    match act {
        Act::Stop => localized!(
            th,
            "Stop it now? Threads and builds running there end. Its disk is kept, and Resume brings it back.",
            "¿Detenerla ahora? Los hilos y compilaciones que corren allí terminan. Su disco se guarda y Reanudar la recupera."
        ),
        Act::Resume => localized!(
            th,
            "Resume it? Boat bills it again while it runs, within your limits.",
            "¿Reanudarla? Boat vuelve a cobrarla mientras corre, dentro de tus límites."
        ),
        Act::Drain => localized!(
            th,
            "Drain it? No new threads or builds go there; running ones finish, then it stops with its disk kept.",
            "¿Vaciarla? No irán hilos ni compilaciones nuevos; los actuales terminan y luego se detiene con su disco guardado."
        ),
        Act::Delete => localized!(
            th,
            "Delete it for good? Work running there ends and its disk is erased at Boat. This can't be undone.",
            "¿Eliminarla para siempre? El trabajo que corre allí termina y su disco se borra en Boat. No se puede deshacer."
        ),
    }
}

/// The act's name in element keys, the same in every language.
fn act_key(act: Act) -> &'static str {
    match act {
        Act::Stop => "stop",
        Act::Resume => "resume",
        Act::Drain => "drain",
        Act::Delete => "delete",
    }
}

fn act_label(th: &Theme, act: Act) -> String {
    match act {
        Act::Stop => localized!(th, "Stop", "Detener"),
        Act::Resume => localized!(th, "Resume", "Reanudar"),
        Act::Drain => localized!(th, "Drain", "Vaciar"),
        Act::Delete => localized!(th, "Delete", "Eliminar"),
    }
}

/// One labelled readout on a tile's well.
fn readout(th: &Theme, key: String, name: String, status: Status, words: String, raw: Option<&str>) -> El {
    row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(text::caption(th, name).color(th.ink3).w(size::CONTROL * 2.0))
        .child(parts::mark(th, status))
        // Motion (A1): the provider's state and FTLL's change as words.
        .child(
            col().key(key.clone()).shrink().child(theme::motion::words(
                th,
                text::clipped(th, words.clone(), text::UI_STRONG)
                    .key(format!("{key}.{words}"))
                    .color(th.ink),
            )),
        )
        .children(raw.filter(|raw| !raw.is_empty()).map(|raw| {
            theme::motion::words(
                th,
                text::caption(th, raw.to_owned())
                    .key(format!("{key}-raw.{raw}"))
                    .color(th.ink3),
            )
        }))
}

/// What FTLL is doing, cost so far, auto-stop and any failure; then the actions, or the confirm
/// in their place. Shared by the full tile and a fleet tile's Boat block.
fn facts_and_foot(s: &State, th: &Theme, m: &Rented, now: i64) -> (El, El) {
    let id = m.id.clone();
    let mut facts = col().w_full().gap(space::X1);
    if let Some(op) = &m.op {
        let words = op_words(th, op);
        facts = facts.child(theme::motion::unfold(
            col()
                .key(format!("boat-op-{id}"))
                .w_full()
                .child(theme::motion::words(
                    th,
                    text::caption(th, words.clone())
                        .key(format!("boat-op-{id}.{words}"))
                        .color(th.ink2),
                )),
        ));
    }
    let stops = match m.stops_at {
        Some(at) if m.provider_state == "running" && at > now => {
            localized!(
                th,
                "Stops in {}",
                "Se detiene en {}",
                hours_words(th, ((at - now) / 1000) as u64)
            )
        }
        _ if m.provider_state == "running" => localized!(th, "No auto-stop", "Sin parada automática"),
        _ => String::new(),
    };
    facts = facts.child(
        text::caption(
            th,
            localized!(th, "{} so far", "{} hasta ahora", dollars(m.cost_micro_dollars)),
        )
        .key(format!("boat-cost-{id}"))
        .color(th.ink2),
    );
    if !stops.is_empty() {
        facts = facts.child(theme::motion::unfold(
            text::caption(th, stops)
                .key(format!("boat-stops-{id}"))
                .color(th.ink2),
        ));
    }
    if let Some(error) = &m.error {
        facts = facts.child(theme::motion::unfold(
            row()
                .key(format!("boat-error-row-{id}"))
                .w_full()
                .gap(space::X2)
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::para(th, error.lines().next().unwrap_or("").to_owned(), text::UI)
                        .key(format!("boat-error-{id}"))
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                ),
        ));
    }

    let foot = match actions(s, th, m) {
        Foot::Confirm(confirm) => confirm,
        Foot::Buttons { lead, delete } => row()
            .w_full()
            .gap(space::X2)
            .children(lead)
            .child(el().grow(1.0))
            .child(delete),
    };
    (facts, foot)
}

/// A rented machine's actions: its confirm while one shows, else the buttons that lead the
/// row and Delete, which ends it.
pub enum Foot {
    Confirm(El),
    Buttons { lead: Vec<El>, delete: El },
}

pub fn actions(s: &State, th: &Theme, m: &Rented) -> Foot {
    let id = m.id.clone();
    let confirm = s
        .boat
        .confirm
        .as_ref()
        .filter(|(cid, _)| *cid == id)
        .map(|(_, act)| *act);
    match confirm {
        // Motion (A1): the confirm unfolds over the tile's foot row and folds back into it, its
        // words gone before the row shows again (`machines::view::tile` folds the row in).
        Some(act) => Foot::Confirm(theme::motion::unfold_over(
            col()
                .key(format!("boat-confirming-{id}"))
                .w_full()
                .gap(space::X2)
                .child(
                    text::para(th, consequence(th, act), text::UI)
                        .key(format!("boat-confirm-{id}"))
                        .color(th.ink),
                )
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .child(el().grow(1.0))
                        .child(
                            theme::button(th, &format!("boat-cancel-{id}"), th.tr("Cancel"), Tone::Quiet)
                                .on_press(State::cancel_boat_confirm),
                        )
                        .child(
                            theme::button(th, &format!("boat-do-{id}"), &act_label(th, act), Tone::Primary)
                                .on_press(State::boat_act),
                        ),
                ),
        )),
        None => {
            let running = m.provider_state == "running";
            let parked = matches!(m.provider_state.as_str(), "stopped" | "errored");
            let mut acts = Vec::new();
            if running && m.op.is_none() {
                acts.extend([Act::Stop, Act::Drain]);
            }
            if parked && m.op.is_none() {
                acts.push(Act::Resume);
            }
            let mut lead = Vec::new();
            // The first act is the one outlined; the rest are text, so the row fits a narrow tile.
            for (i, act) in acts.into_iter().enumerate() {
                let id = id.clone();
                lead.push(
                    theme::button(
                        th,
                        &format!("boat-{}-{}", act_key(act), m.id),
                        &act_label(th, act),
                        if i == 0 { Tone::Secondary } else { Tone::Quiet },
                    )
                    .on_press(move |s: &mut State| s.confirm_boat(id.clone(), act)),
                );
            }
            if running && m.op.is_none() && m.error.is_some() && !m.ready {
                let id = id.clone();
                lead.push(
                    theme::button(
                        th,
                        &format!("boat-retry-{}", m.id),
                        &localized!(th, "Try setup again", "Reintentar"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.retry_boat(id.clone())),
                );
            }
            let delete = id.clone();
            Foot::Buttons {
                lead,
                delete: theme::button(
                    th,
                    &format!("boat-delete-{}", m.id),
                    &act_label(th, Act::Delete),
                    Tone::Quiet,
                )
                .on_press(move |s: &mut State| s.confirm_boat(delete.clone(), Act::Delete)),
            }
        }
    }
}

/// A rented machine's provider side inside its fleet tile: the provider readout beside the FTLL
/// health the tile already shows, then cost and auto-stop. Its actions join the tile's own row
/// ([`actions`]).
pub fn in_fleet_tile(s: &State, th: &Theme, m: &Rented) -> El {
    let (facts, _) = facts_and_foot(s, th, m, s.sidebar.now());
    col()
        .key(format!("boat-block-{}", m.id))
        .w_full()
        .gap(space::X3)
        .child(readout(
            th,
            format!("boat-provider-{}", m.id),
            localized!(th, "Provider", "Proveedor"),
            provider_mark(&m.provider_state),
            provider_words(th, &m.provider_state),
            Some(&m.provider_status),
        ))
        .child(facts)
}

fn tile(s: &State, th: &Theme, m: &Rented, now: i64) -> El {
    let id = m.id.clone();
    let mark = if m.ready {
        Status::Online
    } else if m.error.is_some() && m.op.is_none() {
        Status::Failed
    } else if m.op.is_some() {
        Status::Running
    } else {
        Status::Offline
    };
    let size_words = shape(&m.size).map_or_else(
        || m.size.clone(),
        |(cpu, gb)| localized!(th, "{} · {cpu} vCPU, {gb} GB", "{} · {cpu} vCPU, {gb} GB", m.size),
    );
    let head = row()
        .w_full()
        .h(size::CONTROL)
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, mark))
        .child(
            text::clipped(th, m.name.clone(), text::READ_STRONG)
                .key(format!("boat-name-{id}"))
                .color(th.ink)
                .shrink(),
        )
        .child(el().grow(1.0))
        .child(text::caption(th, size_words).shrink());
    let readouts = col()
        .w_full()
        .gap(space::X1)
        .child(readout(
            th,
            format!("boat-provider-{id}"),
            localized!(th, "Provider", "Proveedor"),
            provider_mark(&m.provider_state),
            provider_words(th, &m.provider_state),
            Some(&m.provider_status),
        ))
        .child(readout(
            th,
            format!("boat-health-{id}"),
            "FTLL".into(),
            health_mark(&m.health),
            health_words(th, &m.health),
            None,
        ))
        .px(space::X4)
        .py(space::X3)
        .fill(th.well)
        .border_sides(glass::HORIZONTAL, th.line);

    let (facts, foot) = facts_and_foot(s, th, m, now);

    col()
        .key(format!("boat-machine-{id}"))
        .role("group")
        .label(m.name.clone())
        .gap(space::X3)
        .child(head.px(space::X4).mt(space::X3))
        .child(readouts)
        .child(facts.px(space::X4))
        .child(foot.px(space::X4).pb(space::X3))
        .border_sides(glass::BOTTOM, th.line_strong)
}

fn add_form(th: &Theme, provider: &Provider, form: &AddForm) -> El {
    let sizes: Vec<&str> = provider.guard.sizes.iter().map(String::as_str).collect();
    let size_on = sizes.iter().position(|s| *s == form.size).unwrap_or(0);
    let hours: Vec<u64> = TTL_HOURS
        .iter()
        .copied()
        .filter(|h| h * 3600 <= provider.guard.ttl_max_secs)
        .collect();
    let hour_names: Vec<String> = hours.iter().map(|h| format!("{h} h")).collect();
    let hour_refs: Vec<&str> = hour_names.iter().map(String::as_str).collect();
    let ttl_on = hours.iter().position(|h| *h == form.ttl_hours).unwrap_or(0);
    let sizes_owned: Vec<String> = provider.guard.sizes.clone();
    let role = |key: &str, name: String, on: bool, about: String| {
        let duty = key.to_owned();
        row()
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .child(text::line(th, name, text::UI).color(th.ink))
                    .child(text::caption(th, about).color(th.ink3)),
            )
            .child(
                parts::switch(th, &format!("boat-role-{key}"), on)
                    .on_press(move |s: &mut State| s.toggle_boat_role(&duty)),
            )
    };
    col()
        .key("boat-add")
        .w_full()
        .gap(space::X3)
        .px(space::X4)
        .py(space::X3)
        .fill(th.well)
        .radius(radius::CONTROL)
        .child(
            text::line(
                th,
                localized!(th, "Add a Boat machine", "Añadir una máquina Boat"),
                text::UI_STRONG,
            )
            .color(th.ink),
        )
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(
                    text::caption(th, localized!(th, "Size", "Tamaño"))
                        .color(th.ink3)
                        .w(size::CONTROL * 3.0),
                )
                .child(parts::segmented_with(
                    th,
                    "boat-size",
                    &sizes,
                    size_on,
                    move |s: &mut State, i| {
                        if let Some(size) = sizes_owned.get(i) {
                            s.pick_boat_size(size.clone());
                        }
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(
                    text::caption(th, localized!(th, "Auto-stop", "Parada"))
                        .color(th.ink3)
                        .w(size::CONTROL * 3.0),
                )
                .child(parts::segmented_with(
                    th,
                    "boat-ttl",
                    &hour_refs,
                    ttl_on,
                    move |s: &mut State, i| {
                        if let Some(h) = hours.get(i) {
                            s.pick_boat_ttl(*h);
                        }
                    },
                )),
        )
        .child(role(
            "builds",
            localized!(th, "Builds", "Compilaciones"),
            form.builds,
            localized!(
                th,
                "Runs ftll_build jobs for any thread",
                "Ejecuta trabajos de ftll_build para cualquier hilo"
            ),
        ))
        .child(role(
            "threads",
            localized!(th, "Threads", "Hilos"),
            form.threads,
            localized!(
                th,
                "New threads may run here",
                "Los hilos nuevos pueden correr aquí"
            ),
        ))
        .child(role(
            "devices",
            localized!(th, "Android devices", "Dispositivos Android"),
            form.devices,
            localized!(
                th,
                "Android emulators through Simlock. Boat is Linux: never iOS or macOS.",
                "Emuladores Android con Simlock. Boat es Linux: nunca iOS ni macOS."
            ),
        ))
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .child(el().grow(1.0))
                .child(
                    theme::button(th, "boat-add-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(State::close_boat_add),
                )
                .child(
                    theme::button(
                        th,
                        "boat-add-go",
                        &localized!(th, "Add machine", "Añadir máquina"),
                        Tone::Primary,
                    )
                    .on_press(State::add_boat_machine),
                ),
        )
}

/// The Boat section of the Machines screen, for an admin whose commander knows Boat.
pub fn section(s: &State, th: &Theme, width: f32) -> Option<El> {
    let rent = rent(s)?;
    if !rent.provider.connected && rent.machines.is_empty() {
        return None;
    }
    let now = s.sidebar.now();
    // The same tracks as the machine tiles above: three across a wide column, fewer when narrow.
    let columns = (width / size::MACHINE).floor().clamp(1.0, 3.0);
    let tile_width = (width / columns).floor().min(size::MACHINE + size::BAND);
    let mut body = col().key("boat-section").w_full().pt(space::X2).gap(space::X3);
    let spend = localized!(
        th,
        "{} of {} this month",
        "{} de {} este mes",
        dollars(rent.provider.spent_micro_dollars),
        dollars(rent.provider.guard.monthly_cap_micro_dollars)
    );
    let mut line = row()
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(MachineIcon::Vm.node(100.).key("boat-fleet-art"))
        // Motion (A1): the spend changes as words; the chip fades in once past 80% and out under.
        .child(
            col().key("boat-spend").child(theme::motion::words(
                th,
                text::caption(th, spend.clone())
                    .key(format!("boat-spend.{spend}"))
                    .color(if rent.provider.warn { th.ink } else { th.ink2 }),
            )),
        )
        .children(rent.provider.warn.then(|| {
            theme::motion::appear(
                parts::chip(
                    th,
                    &localized!(th, "Past 80% of the cap", "Más del 80% del tope"),
                    false,
                    Look::Rest,
                )
                .key("boat-spend-warn"),
            )
        }))
        .child(el().grow(1.0));
    if rent.provider.connected && s.boat.add.is_none() {
        line = line.child(theme::motion::appear(
            theme::button(
                th,
                "boat-add-open",
                &localized!(th, "Add a Boat machine", "Añadir una máquina Boat"),
                Tone::Secondary,
            )
            .on_press(State::open_boat_add),
        ));
    }
    body = body.child(line);
    if !rent.provider.connected {
        body = body.child(
            text::para(th, localized!(th, "Boat is disconnected. These machines are still at Boat; connect again in Settings › Machines to manage them.", "Boat está desconectado. Estas máquinas siguen en Boat; conéctalo de nuevo en Ajustes › Máquinas para gestionarlas."), text::UI)
                .key("boat-disconnected")
                .color(th.ink2),
        );
    }
    if let Some(error) = &s.boat.error {
        body = body.child(theme::motion::unfold(
            row()
                .key("boat-error")
                .w_full()
                .gap(space::X2)
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::para(th, error.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                ),
        ));
    }
    if let Some(form) = &s.boat.add {
        body = body.child(theme::motion::unfold(add_form(th, &rent.provider, form)));
    }
    // Machines whose satellite joined live in Machines above; only those still on their way here.
    let unjoined: Vec<&Rented> = rent.machines.iter().filter(|m| !super::in_fleet(s, m)).collect();
    if rent.machines.is_empty() {
        body = body.child(
            text::para(th, localized!(th, "No Boat machines. Add one to give the fleet a Linux machine for builds, threads or Android devices.", "Sin máquinas Boat. Añade una para dar a la flota una máquina Linux para compilaciones, hilos o dispositivos Android."), text::UI)
                .key("boat-empty")
                .color(th.ink2),
        );
    }
    body = body.child(
        row()
            .key("boat-tiles")
            .w_full()
            .flex_wrap()
            .items_start()
            .children(unjoined.into_iter().enumerate().map(|(i, m)| {
                // Motion (A1): a rented machine unfolds into its place in the grid as the room
                // opens under it, and folds out of it.
                let cell = theme::motion::unfold(tile(s, th, m, now).w(tile_width));
                if i % columns as usize == 0 {
                    cell
                } else {
                    cell.child(el().absolute(0., 0.).w(1.).h_full().fill(th.line))
                }
            })),
    );
    Some(body)
}

/// Boat's card in Settings › Machines: the key, the limits and the spend.
pub fn settings_card(s: &State, th: &Theme) -> Option<El> {
    let rent = rent(s)?;
    let p = &rent.provider;
    let mut rows: Vec<El> = Vec::new();
    let state_line = if p.connected {
        localized!(
            th,
            "Connected with a scoped key in this construct's vault",
            "Conectado con una clave limitada en el almacén del constructo"
        )
    } else {
        localized!(th, "Not connected", "Sin conectar")
    };
    let connection = col()
        .key("boat-connection")
        .grow(1.).shrink().w(0.)
        .px(space::X1)
        .py(space::X3)
        .gap(space::X1)
        // Motion (A1): connecting or disconnecting changes the line as words.
        .child(row().key("boat-connection-line").w_full().child(theme::motion::words(
            th,
            row()
                .key(format!("boat-connection-line.{}", p.connected))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, if p.connected { Status::Online } else { Status::Offline }))
                .child(text::para(th, state_line, text::UI_STRONG).color(th.ink).shrink()),
        )))
        .children(p.reference.clone().map(|r| text::caption(th, r).key("boat-reference").color(th.ink3)))
        .children(p.vault.clone().map(|v| text::para(th, v, text::UI).key("boat-vault").color(th.ink)))
        .child(
            text::caption(
                th,
                p.scope.clone().unwrap_or_else(|| localized!(th, "Scope not reported: Boat shows it only to keys with account.read, which FTLL doesn't ask for", "Alcance no informado: Boat solo lo muestra a claves con account.read, que FTLL no pide")),
            )
            .color(th.ink3),
        );
    rows.push(
        row()
            .w_full()
            .center_y()
            .gap(space::X3)
            .child(MachineIcon::Vm.node(92.).key("boat-account-art"))
            .child(connection),
    );
    // Motion (A1): the key's form unfolds (Replace key) and folds away once a key is in. Late: it
    // is tall, so its words show once the rows it pushes are past, never under them.
    if !p.connected || s.boat.replacing {
        rows.push(theme::motion::unfold_late(
            col()
                .key("boat-key-form")
                .w_full()
                .px(space::X1)
                .py(space::X2)
                .gap(space::X2)
                .child(text::para(th, localized!(th, "Paste a Boat API key made with only these actions: sandbox.create, sandbox.read, sandbox.update, sandbox.stop, sandbox.resume, sandbox.delete-own and exec. It stays in this construct's vault; machines never see it.", "Pega una clave de API de Boat con solo estas acciones: sandbox.create, sandbox.read, sandbox.update, sandbox.stop, sandbox.resume, sandbox.delete-own y exec. Queda en el almacén del constructo; las máquinas nunca la ven."), text::UI).color(th.ink2))
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .child(
                            text_input(&s.boat.key, th.text(text::CODE))
                                .key("boat-key")
                                .label(localized!(th, "Boat API key", "Clave de API de Boat"))
                                .placeholder("boat_…", th.ink3)
                                .color(th.ink)
                                .single_line()
                                .secure()
                                .grow(1.0)
                                .shrink()
                                .px(space::X3)
                                .py(space::X2)
                                .radius(radius::CONTROL)
                                .fill(th.well)
                                .border(1.0, th.line_strong)
                                .on_edit(|s: &mut State| &mut s.boat.key)
                                .on_submit(|s: &mut State, _| s.connect_boat()),
                        )
                        .child({
                            let label = if s.boat.connecting {
                                localized!(th, "Checking", "Comprobando")
                            } else if p.connected {
                                localized!(th, "Replace key", "Cambiar clave")
                            } else {
                                localized!(th, "Connect", "Conectar")
                            };
                            // Motion (A1): Connect becoming Checking changes as words.
                            row().key("boat-connect-holder").child(theme::motion::words(
                                th,
                                row().key(format!("boat-connect-label.{label}")).child(
                                    theme::button(th, "boat-connect", &label, Tone::Primary)
                                        .on_press(State::connect_boat),
                                ),
                            ))
                        }),
                ),
        ));
    }
    // Motion (A1): what Boat refused, and what a disconnect left, unfold in and fold away.
    if let Some(error) = &s.boat.error {
        rows.push(theme::motion::unfold(crate::settings::view::failure(
            th,
            "boat-settings-error",
            error,
        )));
    }
    if let Some(note) = &s.boat.note {
        rows.push(theme::motion::unfold(
            text::para(th, note.clone(), text::UI)
                .key("boat-note")
                .color(th.ink)
                .px(space::X1)
                .py(space::X2),
        ));
    }
    let g = &p.guard;
    let limits = [
        (localized!(th, "Sizes", "Tamaños"), g.sizes.join(", ")),
        (
            localized!(th, "Auto-stop", "Parada automática"),
            localized!(
                th,
                "{} by default, {} at most{}",
                "{} por defecto, {} como máximo{}",
                hours_words(th, g.ttl_default_secs),
                hours_words(th, g.ttl_max_secs),
                if g.auto_extend {
                    localized!(th, ", kept alive while busy", ", se mantiene si está ocupada")
                } else {
                    String::new()
                }
            ),
        ),
        (
            localized!(th, "Running at once", "En marcha a la vez"),
            g.max_running.to_string(),
        ),
        (
            localized!(th, "Monthly cap", "Tope mensual"),
            localized!(
                th,
                "{}, {} spent",
                "{}, {} gastado",
                dollars(g.monthly_cap_micro_dollars),
                dollars(p.spent_micro_dollars)
            ),
        ),
    ];
    for (i, (name, value)) in limits.into_iter().enumerate() {
        rows.push(
            row()
                .key(format!("boat-limit-{i}"))
                .w_full()
                .px(space::X1)
                .py(space::X2)
                .gap(space::X3)
                .child(text::line(th, name, text::UI).color(th.ink2).grow(1.0))
                // Motion (A1): a limit's value (the month's spend) changes as words.
                .child(
                    row()
                        .key(format!("boat-limit-{i}-value"))
                        .child(theme::motion::words(
                            th,
                            text::line(th, value.clone(), text::UI)
                                .key(format!("boat-limit-{i}-value.{value}"))
                                .color(th.ink),
                        )),
                ),
        );
    }
    rows.push(
        text::caption(
            th,
            localized!(
                th,
                "Change limits with ftll providers boat guard",
                "Cambia los límites con ftll providers boat guard"
            ),
        )
        // Keyed, so it moves with the rows around it rather than landing through them.
        .key("boat-limits-how")
        .color(th.ink3)
        .px(space::X1)
        .py(space::X2),
    );
    // Motion (A1): Disconnect's confirm unfolds over the card's foot and folds back into it, its
    // words gone before the buttons show again.
    if p.connected {
        let foot = if s.boat.disconnecting {
            theme::motion::unfold_over(row()
                .key("boat-disconnect-confirm")
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(text::para(th, localized!(th, "Disconnect? The key leaves the vault and automation stops. Machines stay at Boat, running or stopped as they are.", "¿Desconectar? La clave sale del almacén y la automatización se detiene. Las máquinas siguen en Boat como están."), text::UI).color(th.ink).grow(1.0).shrink())
                .child(theme::button(th, "boat-disconnect-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::cancel_boat_disconnect))
                .child(theme::button(th, "boat-disconnect-go", &localized!(th, "Disconnect", "Desconectar"), Tone::Primary).on_press(State::disconnect_boat)))
        } else {
            theme::motion::folded(
                row()
                    .key("boat-card-foot")
                    .w_full()
                    .gap(space::X2)
                    .child(el().grow(1.0))
                    .child(
                        theme::button(
                            th,
                            "boat-replace",
                            &if s.boat.replacing {
                                th.tr("Cancel").to_owned()
                            } else {
                                localized!(th, "Replace key", "Cambiar clave")
                            },
                            Tone::Secondary,
                        )
                        .on_press(State::toggle_boat_replace),
                    )
                    .child(
                        theme::button(
                            th,
                            "boat-disconnect",
                            &localized!(th, "Disconnect", "Desconectar"),
                            Tone::Quiet,
                        )
                        .on_press(State::ask_boat_disconnect),
                    ),
            )
        };
        rows.push(foot.px(space::X1).py(space::X2));
    }
    Some(crate::settings::view::card(th, "Boat", rows).key("settings-boat"))
}
