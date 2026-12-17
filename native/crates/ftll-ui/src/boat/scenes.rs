//! Boat's scenes: three rented machines whose two states tell different stories (ready; running
//! at Boat with its satellite offline; stopped with its disk kept), the add form, a delete
//! confirm, and the Settings card connected and not.

use ftll_protocol::provision::{Guard, Provider, Rent, Rented};

use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const NOW: i64 = SCENE_EPOCH + 4 * 3_600_000;

fn guard() -> Guard {
    Guard {
        ttl_default_secs: 3600,
        ttl_max_secs: 8 * 3600,
        auto_extend: false,
        sizes: vec!["small".into(), "default".into()],
        max_running: 2,
        monthly_cap_micro_dollars: 20_000_000,
    }
}

pub fn provider(connected: bool) -> Provider {
    Provider {
        name: "boat".into(),
        connected,
        reference: connected.then(|| "keychain:provider/boat/api-key@1".into()),
        account: None,
        scope: None,
        vault: None,
        guard: guard(),
        spent_micro_dollars: 1_240_000,
        warn: false,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one argument per field of a rented machine in a scene"
)]
fn rented(
    id: &str,
    name: &str,
    size: &str,
    state: &str,
    status: &str,
    health: &str,
    op: Option<&str>,
    cost: u64,
) -> Rented {
    Rented {
        id: id.into(),
        provider: "boat".into(),
        name: name.into(),
        size: size.into(),
        duties: vec!["builds".into()],
        provider_id: Some(format!("bx_{id}")),
        provider_state: state.into(),
        provider_status: status.into(),
        health: health.into(),
        op: op.map(Into::into),
        // Its satellite registered only once past pairing.
        machine: (!matches!(health, "pending" | "pairing")).then(|| name.into()),
        error: None,
        stops_at: (state == "running").then_some(NOW + 42 * 60_000),
        cost_micro_dollars: cost,
        session_micro_dollars: Some(cost),
        created_at: NOW - 3 * 3_600_000,
        ready: state == "running" && health == "healthy",
    }
}

pub fn rent() -> Rent {
    Rent {
        provider: provider(true),
        machines: vec![
            rented(
                "i1",
                "boat-3f9a2c",
                "default",
                "running",
                "ready",
                "healthy",
                None,
                108_000,
            ),
            rented(
                "i2",
                "boat-71be04",
                "small",
                "running",
                "idle",
                "offline",
                None,
                54_000,
            ),
            rented(
                "i3",
                "boat-c02d55",
                "small",
                "stopped",
                "archived",
                "offline",
                None,
                18_000,
            ),
        ],
    }
}

/// The fleet with Boat: each rented machine that joined is a satellite in the fleet too, online
/// as its FTLL health says, so the headline counts it like any other machine.
pub(super) fn with_rent(s: &mut State, rent: Rent) {
    use ftll_protocol::machine::{FleetMachine, Route};
    let mut fleet = crate::machines::scenes::fleet();
    for m in &rent.machines {
        let Some(id) = &m.machine else { continue };
        let online = m.health == "healthy";
        fleet.machines.push(FleetMachine {
            machine: crate::machines::scenes::machine(
                id.as_str(),
                "linux",
                "x86_64",
                online,
                online.then_some(Route::RelayedCommander),
                0,
            ),
            history: if online {
                vec![0, 0, 1, 1, 2, 1, 1, 0]
            } else {
                Vec::new()
            },
            backend: if online {
                crate::machines::scenes::opencode()
            } else {
                None
            },
            config: None,
            // Fleet roles (F1): a Boat VM is a Linux build machine like any other.
            host: Some(crate::machines::scenes::host(
                crate::machines::scenes::HostKind::Boat,
            )),
        });
    }
    fleet.rent = Some(rent);
    crate::machines::scenes::with_fleet(s, fleet);
}

/// The Machines screen with three Boat machines.
pub fn screen(s: &mut State) {
    crate::machines::scenes::screen(s);
    with_rent(s, rent());
}

pub fn machines(s: &mut State) {
    screen(s);
    let mut list = rent();
    list.machines.remove(1);
    list.machines[1].session_micro_dollars = Some(8_000);
    list.machines.push(rented(
        "i4",
        "boat-3",
        "default",
        "running",
        "ready",
        "pairing",
        Some("bootstrap"),
        2_000,
    ));
    with_rent(s, list);
    s.show_boat_machines();
}

/// The add form open.
pub fn add(s: &mut State) {
    screen(s);
    s.open_boat_add();
}

/// A delete confirm on the stopped machine.
pub fn confirm(s: &mut State) {
    screen(s);
    s.confirm_boat("i3".into(), super::Act::Delete);
}

/// A machine still setting up: running at Boat, its satellite joining.
pub fn setting_up(s: &mut State) {
    crate::machines::scenes::screen(s);
    let mut rent = rent();
    rent.machines = vec![rented(
        "i4",
        "boat-3",
        "default",
        "running",
        "ready",
        "pairing",
        Some("bootstrap"),
        2_000,
    )];
    with_rent(s, rent);
}

pub fn setup_sheet(s: &mut State) {
    setting_up(s);
    s.show_boat_setup("i4".into());
}

pub fn cancel_setup(s: &mut State) {
    setup_sheet(s);
    s.confirm_setup_cancel(true);
}

/// Settings › Machines, Boat connected.
pub fn settings(s: &mut State) {
    crate::settings::scenes::machines(s);
    let mut list = rent();
    list.provider.spent_micro_dollars = 14_280_000;
    with_rent(s, list);
    s.settings.preference = Some("boat");
}

pub fn settings_replace(s: &mut State) {
    settings(s);
    s.toggle_boat_replace();
    s.boat.key = rune::TextEdit::new("fixture-000000").secure();
}

/// Settings › Machines, Boat not connected yet.
pub fn settings_unconnected(s: &mut State) {
    crate::settings::scenes::machines(s);
    with_rent(
        s,
        Rent {
            provider: provider(false),
            machines: Vec::new(),
        },
    );
    s.settings.preference = Some("boat");
}

// Motion (A1): what changes on Settings › Machines' Boat card, each a step that undoes itself
// when taken again, and a scene that plays them in turn. The motion tests take the same steps.

/// Replace key: the key's form opening, and closed.
pub fn card_replace(s: &mut State) {
    s.toggle_boat_replace();
}

/// The key being checked (Connect becoming Checking), and done.
pub fn card_checking(s: &mut State) {
    s.boat.connecting = !s.boat.connecting;
}

/// Disconnect's confirm, and cancelled.
pub fn card_disconnect(s: &mut State) {
    if s.boat.disconnecting {
        s.cancel_boat_disconnect();
    } else {
        s.ask_boat_disconnect();
    }
}

/// Something Boat refused, and gone.
pub fn card_refused(s: &mut State) {
    s.boat.error = match s.boat.error {
        Some(_) => None,
        None => Some("Boat said the key can't create sandboxes (sandbox.create is missing)".into()),
    };
}

/// The month's spend going up, and back.
pub fn card_spend(s: &mut State) {
    if let Some(fleet) = s.store.fleet.as_mut() {
        crate::scenes::motion::machines::boat_spend(fleet);
    }
}

/// The Boat card while things change: Replace key opening, the key checked, the form closing,
/// the spend rising, Disconnect asked and cancelled, a refusal and its clearing.
pub fn card_motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    settings(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(card_replace)),
        (0.9, Step::Act(card_checking)),
        (1.5, Step::Act(card_checking)),
        (1.6, Step::Act(card_replace)),
        (2.2, Step::Act(card_spend)),
        (2.8, Step::Act(card_disconnect)),
        (3.5, Step::Act(card_disconnect)),
        (4.1, Step::Act(card_refused)),
        (4.8, Step::Act(card_refused)),
    ]));
}
