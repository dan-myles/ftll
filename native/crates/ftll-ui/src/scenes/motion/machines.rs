//! The Machines page in motion (A1): what the commander changes on it, each a step that undoes
//! itself when taken again, and three scenes that play them in turn. The motion tests take the
//! same steps.

use ftll_client::{Topic, Update};
use ftll_protocol::StreamItem;
use ftll_protocol::fleet::{CapState, Host};
use ftll_protocol::machine::{DeviceStatus, Fleet};

use crate::app::State;
use crate::motion::{Feed, Step};

fn host<'a>(f: &'a mut Fleet, id: &str) -> &'a mut Host {
    f.machines
        .iter_mut()
        .find(|m| m.machine.id.as_str() == id)
        .and_then(|m| m.host.as_mut())
        .unwrap_or_else(|| panic!("no host {id}"))
}

fn cap<'a>(host: &'a mut Host, key: &str) -> &'a mut ftll_protocol::fleet::Capability {
    host.capabilities
        .iter_mut()
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("no capability {key}"))
}

/// Studio draining, and back.
pub fn drain(f: &mut Fleet) {
    let roles = &mut host(f, "studio").roles;
    roles.cordon = !roles.cordon;
}

/// This Mac's Builds off, and back.
pub fn builds(f: &mut Fleet) {
    let roles = &mut host(f, "this-mac").roles;
    roles.build = !roles.build;
}

/// Studio running threads, and back.
pub fn threads(f: &mut Fleet) {
    let roles = &mut host(f, "studio").roles;
    roles.threads = !roles.threads;
}

/// This Mac's 3D off, and back.
pub fn three_d(f: &mut Fleet) {
    let host = host(f, "this-mac");
    host.roles.three_d = !host.roles.three_d;
    cap(host, "3d").state = if host.roles.three_d {
        CapState::Available
    } else {
        CapState::Off
    };
}

/// Studio's devices: on, then off, then unavailable, then on again.
pub fn capability(f: &mut Fleet) {
    let host = host(f, "studio");
    let on = host.roles.devices;
    let devices = cap(host, "devices");
    let (on, state, reason) = match devices.state {
        CapState::Available if on => (false, CapState::Off, None),
        CapState::Off => (
            false,
            CapState::Unavailable,
            Some("Devices need Simlock and an SDK".to_owned()),
        ),
        _ => (true, CapState::Available, None),
    };
    (devices.state, devices.reason) = (state, reason);
    host.roles.devices = on;
}

/// Studio's Baku: installing becomes ready, and ready installing again.
pub fn baku_ready(f: &mut Fleet) {
    let host = host(f, "studio");
    let baku = cap(host, "baku");
    if baku.state == CapState::Installing {
        (baku.state, baku.reason, baku.version) = (CapState::Available, None, Some("0.6.1".into()));
        cap(host, "3d").state = CapState::Available;
    } else {
        (baku.state, baku.reason, baku.version) =
            (CapState::Installing, Some("Installing Baku".into()), None);
    }
}

/// Studio's failed Baku install retried, and failing again.
pub fn baku_retry(f: &mut Fleet) {
    let baku = cap(host(f, "studio"), "baku");
    (baku.state, baku.reason) = if baku.state == CapState::Failed {
        (CapState::Installing, Some("Installing Baku".into()))
    } else {
        (CapState::Failed, Some("the download failed (HTTP 503)".into()))
    };
}

/// A machine asking to join, and its request cleared.
pub fn join_request(f: &mut Fleet) {
    if f.devices.iter().any(|d| d.status == DeviceStatus::Pending) {
        f.devices.retain(|d| d.status != DeviceStatus::Pending);
    } else if let Some(first) = f.devices.first() {
        let mut d = first.clone();
        (d.id, d.name, d.status) = ("dev_join".into(), "build-box".into(), DeviceStatus::Pending);
        d.phrase = Some("cedar banjo atlas cliff amber cloud".into());
        f.devices.push(d);
    }
}

fn rent(f: &mut Fleet) -> &mut ftll_protocol::provision::Rent {
    f.rent.as_mut().expect("a rent")
}

/// A fourth Boat machine arriving while it sets up, and leaving.
pub fn boat_arrive(f: &mut Fleet) {
    let rent = rent(f);
    if rent.machines.len() > 3 {
        let gone = rent.machines.pop().and_then(|m| m.machine);
        f.machines.retain(|m| Some(&m.machine.id) != gone.as_ref());
    } else {
        // Still pairing, so it shows in Boat's own grid until its satellite joins.
        let mut m = rent.machines[0].clone();
        (m.id, m.name, m.machine) = ("i9".into(), "boat-4c2b90".into(), None);
        (m.health, m.op, m.ready) = ("pairing".into(), Some("bootstrap".into()), false);
        rent.machines.push(m);
    }
}

/// A Boat machine still pairing registering, so it leaves Boat's strip for the Machines grid;
/// taken again, the last joined one goes back to pairing.
pub fn boat_join(f: &mut Fleet) {
    let rent = rent(f);
    if let Some(m) = rent.machines.iter_mut().find(|m| m.machine.is_none()) {
        m.machine = Some(m.name.as_str().into());
        (m.health, m.op, m.ready) = ("healthy".into(), None, true);
        let name = m.name.clone();
        let mut tile = f.machines[0].clone();
        (tile.machine.id, tile.machine.name) = (name.as_str().into(), name);
        tile.machine.os = "linux".into();
        f.machines.push(tile);
    } else if let Some(m) = rent.machines.iter_mut().rev().find(|m| m.machine.is_some()) {
        let gone = m.machine.take();
        (m.health, m.op, m.ready) = ("pairing".into(), Some("bootstrap".into()), false);
        f.machines.retain(|t| Some(&t.machine.id) != gone.as_ref());
    }
}

/// The first Boat machine stopping, and running again.
pub fn boat_readouts(f: &mut Fleet) {
    let m = &mut rent(f).machines[0];
    let running = m.provider_state == "running";
    let (state, health, op) = if running {
        ("stopping", "offline", Some("stop".to_owned()))
    } else {
        ("running", "healthy", None)
    };
    (m.provider_state, m.provider_status, m.health, m.op, m.ready) =
        (state.into(), state.into(), health.into(), op, !running);
}

/// The month's spend crossing 80% of the cap, and back under it.
pub fn boat_spend(f: &mut Fleet) {
    let provider = &mut rent(f).provider;
    provider.warn = !provider.warn;
    let cap = provider.guard.monthly_cap_micro_dollars;
    provider.spent_micro_dollars = if provider.warn { cap * 17 / 20 } else { cap * 3 / 5 };
}

/// A Boat machine's confirm for `act` opening, and cancelled.
pub fn boat_confirm(s: &mut State, act: crate::boat::Act) {
    if s.boat.confirm.is_some() {
        s.cancel_boat_confirm();
    } else {
        let id = s
            .store
            .fleet
            .as_ref()
            .and_then(|f| f.rent.as_ref())
            .and_then(|r| r.machines.iter().find(|m| m.provider_state == "running"))
            .map(|m| m.id.clone());
        if let Some(id) = id {
            s.confirm_boat(id, act);
        }
    }
}

/// The fleet again with `change` made, as the commander streams it.
fn again(s: &State, change: fn(&mut Fleet)) -> Option<Update> {
    let mut fleet = s.store.fleet.clone()?;
    change(&mut fleet);
    Some(Update::Stream {
        topic: Topic::Fleet,
        item: StreamItem::Fleet(Box::new(fleet)),
    })
}

/// A tile's switches flipping with their captions, a capability going off, unavailable and on,
/// a machine asking to join and its request clearing, and a tile's Details opening and closing.
pub fn roles(s: &mut State) {
    crate::fleet::scenes::machines(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Answer(|s| again(s, drain))),
        (0.9, Step::Answer(|s| again(s, drain))),
        (1.4, Step::Answer(|s| again(s, builds))),
        (2.0, Step::Answer(|s| again(s, builds))),
        (2.5, Step::Answer(|s| again(s, capability))),
        (3.1, Step::Answer(|s| again(s, capability))),
        (3.7, Step::Answer(|s| again(s, capability))),
        (4.3, Step::Answer(|s| again(s, join_request))),
        (5.0, Step::Answer(|s| again(s, join_request))),
        (5.6, Step::Act(|s| s.toggle_machine_details(&"studio".into()))),
        (6.3, Step::Act(|s| s.toggle_machine_details(&"studio".into()))),
    ]));
}

/// Baku installing then ready, failing, retried and ready.
pub fn baku(s: &mut State) {
    crate::fleet::scenes::baku_installing(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Answer(|s| again(s, baku_ready))),
        (1.0, Step::Answer(|s| again(s, baku_ready))),
        (
            1.6,
            Step::Answer(|s| {
                again(s, |f| {
                    let baku = cap(host(f, "studio"), "baku");
                    (baku.state, baku.reason) =
                        (CapState::Failed, Some("the download failed (HTTP 503)".into()));
                })
            }),
        ),
        (2.3, Step::Answer(|s| again(s, baku_retry))),
        (2.9, Step::Answer(|s| again(s, baku_ready))),
    ]));
}

/// Boat: a machine arriving, one stopping, the spend crossing 80%, a Stop confirm opened and
/// cancelled, the new machine joining (it leaves Boat's strip for the Machines grid), and
/// leaving.
pub fn boat(s: &mut State) {
    crate::boat::scenes::screen(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Answer(|s| again(s, boat_arrive))),
        (0.9, Step::Answer(|s| again(s, boat_readouts))),
        (1.5, Step::Answer(|s| again(s, boat_spend))),
        (2.0, Step::Act(|s| boat_confirm(s, crate::boat::Act::Stop))),
        (2.7, Step::Act(|s| boat_confirm(s, crate::boat::Act::Stop))),
        (3.2, Step::Answer(|s| again(s, boat_readouts))),
        (3.8, Step::Answer(|s| again(s, boat_join))),
        (4.8, Step::Answer(|s| again(s, boat_arrive))),
        (5.3, Step::Answer(|s| again(s, boat_spend))),
    ]));
}
