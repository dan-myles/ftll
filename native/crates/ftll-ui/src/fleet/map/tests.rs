//! The fleet map driven like a user: it opens on the fleet and follows its traffic while it
//! shows; pressing a node opens it, a filter hides a kind, zoom and Fit move the camera; under
//! Reduce Motion nothing travels, and with nothing flowing it rests.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::flows::FlowKind;
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Runtime};

use super::{Node, scenes};
use crate::app::{self, State};
use crate::view;

/// What the map asked of the connection: each `watch_flows`.
#[derive(Default)]
struct Recorder(Mutex<Vec<bool>>);

impl Outbox for Recorder {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }
    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
    fn watch_flows(&self, on: bool) {
        self.0.lock().unwrap().push(on);
    }
}

fn runtime(scene: fn(&mut State), reduced: bool) -> (Runtime<State>, Arc<Recorder>) {
    runtime_at(scene, reduced, (1440., 1000.))
}

fn runtime_at(scene: fn(&mut State), reduced: bool, size: (f32, f32)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        size,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.poll = Some(app::poll);
    rt.on_key = Some(app::on_key);
    rt.set_system_reduced_motion(reduced);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn text(rt: &Runtime<State>, key: &str) -> Option<String> {
    let els = rt.elements();
    let at = els.iter().position(|e| e.key.as_deref() == Some(key))?;
    els.iter()
        .skip(at)
        .find_map(|e| e.text.clone().filter(|t| !t.is_empty()))
}

#[test]
fn the_map_opens_on_the_fleet_follows_its_traffic_and_opens_what_is_pressed() {
    let (mut rt, watched) = runtime(scenes::map, false);
    let image = rt.state.motion.routes.map.image().unwrap();
    image.wait().unwrap();
    assert_eq!(image.frame_count(), 60);
    rt.frame(0.);
    assert!(rt.state.motion.routes.map.playing());
    // Every node: the commander, its machines, and this MacBook; and the traffic drawn.
    for key in [
        "map-node-commander",
        "map-node-m-studio",
        "map-node-m-pi",
        "map-art-m-pi-Terminal",
        "map-art-m-studio-Server",
        "map-node-you",
        "map-link-m-studio",
        "map-route-m-studio",
        "map-traffic",
    ] {
        assert!(rt.find(key).is_some(), "{key} draws");
    }
    assert_eq!(
        watched.0.lock().unwrap().as_slice(),
        [true],
        "it follows fleet.flows while it shows"
    );
    let you = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("map-node-you"))
        .and_then(|e| e.label)
        .unwrap_or_default();
    assert_eq!(you, "MacBook, You are here");
    // studio's build offload, mirror and logs, in one readout.
    assert_eq!(text(&rt, "map-link-m-studio").as_deref(), Some("4.2 MB/s"));

    // Let the opening transition settle before resting the pointer over the chip.
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    let (x, y) = rt.find("map-link-m-studio").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..75 {
        rt.frame(1.0 / 60.0);
    }
    let (tip, _) = rt
        .help_tooltip()
        .expect("a hovered link shows its route and round trip");
    assert!(tip.contains("38 ms"), "{tip}");

    // Pressing a node opens its tile in the side card; Close puts it away.
    let pi = rt.find("map-node-m-pi").unwrap().0;
    press(&mut rt, "map-node-m-studio");
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.fleet.map.selected, Some(Node::Machine("studio".into())));
    assert!(
        rt.find("machine-studio").is_some(),
        "studio's tile, in the side card"
    );
    press(&mut rt, "map-side-close");
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("map-side").is_none());
    assert!((rt.find("map-node-m-pi").unwrap().0 - pi).abs() < 0.5);

    // Close again while the ring is still making room. The return starts where it is.
    press(&mut rt, "map-link-m-studio");
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    let fitting = rt.state.fleet.map.fit.fraction;
    assert!(fitting > 0.0 && fitting < 1.0);
    rt.update(|s, _| s.map_select(None));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.fleet.map.fit.fraction, fitting);
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    assert!((rt.find("map-node-m-pi").unwrap().0 - pi).abs() < 0.5);

    // A link's readout opens its lanes.
    press(&mut rt, "map-link-m-studio");
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
        let elements = rt.elements();
        let rect = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let pi = rect("map-node-m-pi");
        assert!(pi[0] + pi[2] <= rect("map-side")[0], "pi stays clear of the card");
    }
    assert!(rt.find("map-link-card-m-studio").is_some());
    let elements = rt.elements();
    let route = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("map-link-route"))
        .unwrap();
    assert!(
        route.rect[3] > crate::theme::text::CAPTION.line_height,
        "the round trip wraps"
    );
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("0 B/s")));

    // A filter hides a kind from the dots and the readouts.
    press(&mut rt, "map-filter-Devices");
    assert!(rt.state.fleet.map.hidden.contains(&FlowKind::Devices));
    assert_eq!(text(&rt, "map-link-m-studio").as_deref(), Some("2.6 MB/s"));

    // Zoom in, then Fit: back on the whole fleet.
    press(&mut rt, "map-zoom-in");
    assert!(rt.state.fleet.map.view().1 > 1.2);
    press(&mut rt, "map-fit");
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.fleet.map.view(), ([0.0, 0.0], 1.0));

    rt.update(|_, tx| tx.focus("fleet-map", true));
    rt.frame(1.0 / 60.0);
    let key = |rt: &mut Runtime<State>, key| {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    };
    key(&mut rt, rune::Key::Right);
    key(&mut rt, rune::Key::Right);
    assert_eq!(rt.presented_focus_key(), Some("map-node-m-pi"));
    assert!(rt.state.fleet.map.selected.is_none());
    key(&mut rt, rune::Key::Enter);
    assert_eq!(rt.state.fleet.map.selected, Some(Node::Machine("pi".into())));

    // A covered window unsubscribes too. Bringing it back starts one fresh watch.
    rt.set_live_visible(false);
    rt.frame(1.0 / 60.0);
    let clock = rt.state.fleet.map.clock;
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.fleet.map.clock, clock);
    assert_eq!(watched.0.lock().unwrap().as_slice(), [true, false]);
    rt.set_live_visible(true);
    rt.frame(1.0 / 60.0);

    // The previous sample expired while the window was covered. The list
    // receives fresh round trips on the same subscription, without a dot clock.
    rt.update(|s: &mut State, _| s.fleet_tab(crate::fleet::Tab::Machines));
    rt.update(|s, _| {
        s.apply(ftll_client::Update::Stream {
            topic: ftll_client::Topic::Flows,
            item: ftll_protocol::rpc::StreamItem::Flows(Box::new(scenes::flows())),
        });
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        text(&rt, "machine-route-studio").as_deref(),
        Some("Relay · 38 ms")
    );
    assert_eq!(watched.0.lock().unwrap().as_slice(), [true, false, true]);
    rt.update(|s, _| s.close_machines());
    rt.frame(1.0 / 60.0);
    assert_eq!(watched.0.lock().unwrap().as_slice(), [true, false, true, false]);
}

#[test]
fn under_reduce_motion_nothing_travels_and_rates_stay_as_figures() {
    let (mut rt, _) = runtime_at(scenes::node, true, (1180., 760.));
    assert!(rt.find("map-traffic").is_none(), "no dots");
    assert!(rt.state.motion.routes.map.image().is_none());
    assert!(rt.find("map-route-m-studio").is_some());
    let studio = super::link_of(rt.state.store.flows.as_ref(), &Node::Machine("studio".into())).unwrap();
    assert_eq!(super::view::stroke_of(studio.route), super::view::Stroke::Dashed);
    assert_eq!(text(&rt, "map-link-m-studio").as_deref(), Some("4.2 MB/s"));
    let elements = rt.elements();
    let rect = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect
    };
    for (peer, icon) in [("you", "Mac"), ("m-boat-3f9a2c", "Vm")] {
        let [x, y, w, h] = rect(&format!("map-link-{peer}"));
        let [a, b, c, d] = rect(&format!("map-art-{peer}-{icon}"));
        assert!(
            x + w <= a || a + c <= x || y + h <= b || b + d <= y,
            "{peer} covers its rate"
        );
    }
    // With the inspector open, only the dots fit. Each has a name on hover.
    for kind in FlowKind::ALL {
        let (x, y) = rt.find(&format!("map-filter-{kind:?}")).unwrap();
        rt.pointer_move(x, y);
        for _ in 0..75 {
            rt.frame(1. / 60.);
        }
        assert_eq!(rt.help_tooltip().expect("named traffic filter").0, kind.label());
    }
    press(&mut rt, "map-filter-Devices");
    assert_eq!(text(&rt, "map-link-m-studio").as_deref(), Some("2.6 MB/s"));
}

#[test]
fn with_nothing_flowing_the_map_rests_and_a_fleet_of_one_offers_a_pair() {
    let (mut rt, _) = runtime(scenes::quiet, false);
    assert!(rt.state.motion.routes.map.image().is_none());
    assert!(rt.find("map-traffic").is_none());
    let moving = std::cell::Cell::new(true);
    rt.update(|s: &mut State, tx| moving.set(super::poll(s, 10.0, tx)));
    assert!(!moving.get(), "nothing to run the clock for");
    let one_machine = |scene| {
        let (rt, _) = runtime(scene, false);
        assert!(rt.find("map-construct").is_some());
        rt
    };
    let rt = one_machine(scenes::one);
    assert!(
        rt.find("map-node-ghost").is_some(),
        "a place for the next machine"
    );
    assert_eq!(
        text(&rt, "fleet-summary").as_deref(),
        Some("1 machine · 1 thread")
    );
    assert!(rt.find("map-node-you").is_some());
    assert!(rt.find("map-link-you").is_some());
    assert!(rt.find("map-you-commander").is_none());

    let mut rt = one_machine(scenes::local);
    assert_eq!(
        text(&rt, "map-you-commander").as_deref(),
        Some("Construct · You are here")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("No other machines yet"))
    );
    assert_eq!(text(&rt, "map-node-ghost").as_deref(), Some("Pair a machine"));
    assert!(rt.find("map-you-commander").is_some());
    assert!(rt.find("map-node-you").is_none());
    assert!(rt.find("map-link-you").is_none());
    assert!(rt.find("map-traffic").is_none());
    let clock = rt.state.fleet.map.clock;
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.fleet.map.clock, clock,
        "local traffic has no visible link"
    );
    rt.update(|s, _| crate::scenes::states::home_machine(s));
    rt.frame(0.);
    assert_eq!(
        text(&rt, "fleet-summary").as_deref(),
        Some("1 machine · 0 threads")
    );
    press(&mut rt, "map-node-ghost");
    assert!(rt.state.machines.pair.is_some());
}

#[test]
fn devices_keep_their_art_across_routes_and_open_the_matching_inspector() {
    use ftll_protocol::machine::Route;
    let (mut rt, _) = runtime(scenes::four, true);
    let check = |rt: &Runtime<State>, key: &str, size: f32| {
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect;
        assert!(
            (rect[2] - size).abs() < 0.6 && (rect[3] - size).abs() < 0.6,
            "{key} {rect:?}"
        );
    };
    check(&rt, "map-art-m-forge-Server", 72.6);
    check(&rt, "map-art-m-studio-Studio", 72.6);
    check(&rt, "map-art-m-boat-3f9a2c-Vm", 72.6);
    check(&rt, "map-art-you-Mac", 76.56);
    rt.update(|s, _| {
        let mut fleet = s.store.fleet.clone().unwrap();
        let studio = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
            .unwrap();
        // Two runs on the same thread still occupy just one slot.
        let load = studio.machine.load.as_mut().unwrap();
        load.running_runs = 2;
        load.running_threads = 1;
        studio.machine.label = Some("boat-7".into());
        studio.machine.route = Some(Route::Relayed);
        let flow = s
            .store
            .flows
            .as_mut()
            .unwrap()
            .links
            .iter_mut()
            .find(|l| l.peer == ftll_protocol::flows::Peer::Machine(studio.machine.id.clone()))
            .unwrap();
        flow.route = studio.machine.route;
        crate::machines::scenes::with_fleet(s, fleet);
    });
    rt.frame(0.);
    check(&rt, "map-art-m-studio-Studio", 72.6);
    press(&mut rt, "map-node-m-studio");
    check(&rt, "machine-art-studio", 59.95);
    assert_eq!(
        text(&rt, "fleet-summary").as_deref(),
        Some("4 machines · 4 threads")
    );
    assert_eq!(text(&rt, "machine-load-studio").as_deref(), Some("1 of 6 busy"));
    assert!(rt.find("role-studio-threads-figure.1/6").is_some());
    assert!(rt.find("role-studio-threads-lamp.Live").is_some());
    press(&mut rt, "map-side-close");
    press(&mut rt, "map-node-you");
    check(&rt, "map-viewer-art", 63.22);
    press(&mut rt, "fleet-tabs-Machines");
    press(&mut rt, "fleet-overview");
    rt.update(|s, _| {
        let mut fleet = s.store.fleet.clone().unwrap();
        fleet.admin = false;
        crate::machines::scenes::with_fleet(s, fleet);
    });
    rt.frame(0.);
    press(&mut rt, "fleet-controls");
    assert!(rt.find("role-boat-3f9a2c-threads-figure.0/2").is_some());
    assert!(rt.find("role-boat-3f9a2c-threads-lamp.On").is_some());
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("role-this-mac-threads")
            && !e.exiting
            && e.role == "group"
            && e.label.as_deref() == Some("Threads: 1 of 4 busy")
    }));
    rt.update(|s, _| {
        let mut fleet = s.store.fleet.clone().unwrap();
        fleet.machines[0].host.as_mut().unwrap().roles.thread_slots = None;
        crate::machines::scenes::with_fleet(s, fleet);
    });
    rt.frame(0.);
    assert_eq!(text(&rt, "machine-load-this-mac").as_deref(), Some("1 running"));
    assert!(rt.find("role-this-mac-threads-figure.on").is_some());
}

#[test]
fn the_inspector_leaves_the_hub_label_and_zoom_controls_clear() {
    fn two(s: &mut State) {
        scenes::local(s);
        let mut fleet = s.store.fleet.clone().unwrap();
        fleet
            .machines
            .push(crate::machines::scenes::fleet().machines.remove(1));
        crate::machines::scenes::with_fleet(s, fleet);
    }
    let (mut rt, _) = runtime_at(two, false, (1180., 760.));
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "map-node-m-studio");
    for _ in 0..45 {
        rt.frame(1. / 60.);
        let elements = rt.elements();
        let rect = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key}"))
                .rect
        };
        let [x, y, w, h] = rect("map-you-commander");
        let [a, b, c, d] = rect("map-node-m-studio");
        assert!(
            x + w <= a || a + c <= x || y + h <= b || b + d <= y,
            "the peer covers the local label"
        );
        for key in ["map-fit", "map-zoom-out", "map-zoom-in"] {
            let [left, _, width, _] = rect(key);
            assert!(
                left + width <= rect("map-side")[0] + 0.5,
                "{key} sits behind the inspector"
            );
        }
    }
    press(&mut rt, "map-zoom-out");
    assert!(rt.state.fleet.map.view().1 < 1.);
    press(&mut rt, "map-fit");
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.fleet.map.view().1, 1.);
}

/// New samples change speed without moving a dot across its link. A machine
/// leaving mid-glide redirects the same curve the card is sitting on.
#[test]
fn the_ring_and_traffic_retarget_from_their_drawn_positions() {
    use super::motion::Travel;
    let slow = Travel::sample(None, 2048, 0.0);
    let fast = Travel::sample(Some(&slow), 24_000_000, 0.25);
    assert_eq!(slow.distance(0.25), fast.distance(0.25));
    assert!(fast.distance(0.5) > slow.distance(0.5) && fast.count > slow.count);

    let (mut rt, _) = runtime(scenes::map, false);
    let studio = |s: &State| {
        super::placed(s, [500.0, 400.0])
            .into_iter()
            .find(|p| p.node == Node::Machine("studio".into()))
            .unwrap()
            .at
    };
    let original = studio(&rt.state);
    let full = rt.state.store.fleet.clone().unwrap();
    let mut smaller = full.clone();
    smaller.machines.retain(|m| m.machine.id.as_str() != "pi");
    rt.update(|s, _| crate::machines::scenes::with_fleet(s, smaller));
    rt.frame(1.0 / 60.0);
    let start = studio(&rt.state);
    assert!((start[0] - original[0]).hypot(start[1] - original[1]) < 0.5);
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    let turning = studio(&rt.state);
    assert!((turning[0] - original[0]).hypot(turning[1] - original[1]) > 5.0);
    rt.update(|s, _| crate::machines::scenes::with_fleet(s, full));
    rt.frame(1.0 / 60.0);
    let back = studio(&rt.state);
    assert!((turning[0] - back[0]).hypot(turning[1] - back[1]) < 0.5);
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(studio(&rt.state), original);

    // The old sample may outlive the last remote machine.
    rt.update(|s, _| {
        let mut local = s.store.fleet.clone().unwrap();
        local
            .machines
            .retain(|m| Some(&m.machine.id) == local.home.as_ref());
        s.store.flows.as_mut().unwrap().links.truncate(1);
        crate::machines::scenes::with_fleet(s, local);
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("map-traffic").is_none());
    let clock = rt.state.fleet.map.clock;
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.fleet.map.clock, clock);
}

#[test]
fn machine_settings_follow_round_trips_without_starting_map_motion() {
    let (mut rt, watched) = runtime(crate::settings::scenes::machines, false);
    assert_eq!(
        text(&rt, "settings-link-studio").as_deref(),
        Some("Relay · 38 ms")
    );
    assert_eq!(watched.0.lock().unwrap().as_slice(), [true]);
    assert!(!rt.state.fleet.map.traffic);
    press(&mut rt, "settings-nav-updates");
    rt.frame(1. / 60.);
    assert_eq!(watched.0.lock().unwrap().as_slice(), [true, false]);
    assert!(rt.state.store.flows.is_none());
}
