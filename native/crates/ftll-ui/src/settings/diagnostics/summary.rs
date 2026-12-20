//! Live readings come from the link and fleet. Only a completed doctor check can
//! say whether a database passed. A missing result never counts as a pass.
use crate::theme::font;
use ftll_client::Connection;
use ftll_design::theme::brand;
use ftll_protocol::fleet::CapState;
use ftll_protocol::machine::{FindingArea, FleetMachine, MachineStatus};
use ftll_protocol::setup::Verdict;
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, parts, text};

type Reading = (Lamp, String);

fn connection(s: &State, th: &Theme) -> Reading {
    match &s.store.connection {
        Connection::Connecting => return (Lamp::Offline, th.tr("Connecting…").into()),
        Connection::Disconnected { .. } => return (Lamp::Fault, th.tr("Disconnected").into()),
        Connection::Connected { .. } => {}
    }
    let link = s.store.link.as_ref();
    let words = crate::connection::route_chip(th, link.and_then(|l| l.route), link.and_then(|l| l.rtt_ms));
    (Lamp::Live, words)
}

fn current<'a>(s: &'a State, machine: &FleetMachine) -> Option<&'a ftll_protocol::machine::Diagnosis> {
    let checks = &s.settings.diagnostics;
    let id = &machine.machine.id;
    if checks.errors.contains_key(id) || checks.checking(id) {
        return None;
    }
    checks.found.get(id)
}

fn store(s: &State, th: &Theme, online: &[&FleetMachine]) -> Reading {
    let checks = &s.settings.diagnostics;
    let mut missing = online.is_empty();
    for m in online {
        let mut known = false;
        if let Some(report) = current(s, m) {
            for finding in report
                .findings
                .iter()
                .filter(|f| f.area == Some(FindingArea::Store))
            {
                match finding.verdict {
                    Verdict::Fail => {
                        return (
                            Lamp::Fault,
                            localized!(th, "Failed on {}", "Falló en {}", m.machine.display_name()),
                        );
                    }
                    Verdict::Note => missing = true,
                    Verdict::Ok => known = true,
                }
            }
        }
        missing |= !known;
    }
    if online.iter().any(|m| checks.checking(&m.machine.id)) {
        (Lamp::On, th.tr("Checking…").into())
    } else if missing {
        (Lamp::Offline, th.tr("Not verified").into())
    } else {
        (Lamp::Live, th.tr("Passed").into())
    }
}

fn sessions(th: &Theme, online: &[&FleetMachine]) -> Reading {
    let mut running = 0_u64;
    for m in online {
        let Some(load) = &m.machine.load else {
            return (Lamp::Offline, th.tr("Waiting for load").into());
        };
        running += u64::from(load.running_runs);
    }
    if online.is_empty() {
        (Lamp::Offline, th.tr("No machines online").into())
    } else {
        (
            Lamp::Live,
            localized!(th, "{running} active", "{running} activas"),
        )
    }
}

fn host(s: &State, th: &Theme, online: &[&FleetMachine], devices: bool) -> Reading {
    let mut ready = None;
    for m in online {
        let name = m.machine.display_name();
        if devices
            && let Some(report) = current(s, m)
            && report
                .findings
                .iter()
                .any(|f| f.area == Some(FindingArea::DeviceMirror) && f.verdict != Verdict::Ok)
        {
            return (
                Lamp::Signal,
                localized!(th, "Check Simlock on {name}", "Revisa Simlock en {name}"),
            );
        }
        let Some(host) = &m.host else { continue };
        let key = if devices { "devices" } else { "builds" };
        let enabled = if devices {
            host.roles.devices
        } else {
            host.roles.build
        };
        if !enabled {
            continue;
        }
        if host.roles.cordon {
            return (Lamp::Signal, format!("{name} · {}", th.tr("Draining")));
        }
        match host
            .capabilities
            .iter()
            .find(|cap| cap.key == key)
            .map(|cap| cap.state)
        {
            Some(CapState::Available) => {
                ready.get_or_insert(name);
            }
            Some(CapState::Installing) => {
                return (Lamp::Signal, format!("{name} · {}", th.tr("Installing…")));
            }
            _ => return (Lamp::Signal, format!("{name} · {}", th.tr("Unavailable"))),
        }
    }
    match ready {
        Some(name) => (Lamp::Live, format!("{name} · {}", th.tr("Ready"))),
        None => (Lamp::Offline, th.tr("No host online").into()),
    }
}

fn reading(th: &Theme, key: &str, title: &'static str, (lamp, words): Reading) -> El {
    let state = match lamp {
        Lamp::Live => "passed",
        Lamp::Fault => "failed",
        Lamp::On => "checking",
        _ => "unverified",
    };
    row()
        .key(format!("diagnostics-{key}"))
        .w_full()
        .min_h(47.)
        .gap(10.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            text::line(th, th.tr(title), brand::geist(14., 400., 21.))
                .grow(1.)
                .color(th.ink),
        )
        .child(
            text::para(th, words, font::META)
                .key(format!("diagnostics-{key}-{state}"))
                .shrink()
                .wrap_anywhere()
                .color(th.ink2),
        )
}

pub(super) fn page(s: &State, th: &Theme) -> Vec<El> {
    let checks = &s.settings.diagnostics;
    let online: Vec<_> = crate::machines::fleet(s)
        .filter(|_| matches!(s.store.connection, Connection::Connected { .. }))
        .into_iter()
        .flat_map(|fleet| &fleet.machines)
        .filter(|m| m.machine.status == MachineStatus::Online)
        .collect();
    let checking = online.iter().any(|m| checks.checking(&m.machine.id));
    let button = if checking {
        th.tr("Checking…")
    } else {
        th.tr("Run checks")
    };
    let header = row()
        .w_full()
        .center_y()
        .gap(12.)
        .flex_wrap()
        .child(
            col()
                .min_w(200.)
                .grow(1.)
                .gap(6.)
                .child(text::line(th, th.tr("Diagnostics"), brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(
                        th,
                        th.tr("Health checks on each machine."),
                        brand::geist(15., 400., 23.),
                    )
                    .color(th.ink2),
                ),
        )
        .child(
            theme::button(th, "diagnostics-run", button, Tone::Primary)
                .on_press(State::diagnose_fleet)
                .disabled(checking || online.is_empty()),
        );
    let rows = col()
        .w_full()
        .child(reading(
            th,
            "connection",
            "Construct connection",
            connection(s, th),
        ))
        .child(reading(th, "store", "Store integrity", store(s, th, &online)))
        .child(reading(th, "sessions", "Agent sessions", sessions(th, &online)))
        .child(reading(th, "build", "Build host", host(s, th, &online, false)))
        .child(reading(
            th,
            "devices",
            "Device mirror",
            host(s, th, &online, true),
        ));
    let result = totals(s, th, &online, checking);
    let toggle = if s.settings.preference == Some("diagnostics-report") {
        th.tr("Hide report")
    } else {
        th.tr("View report")
    };
    let report = crate::settings::view::preference(
        th,
        th.tr("Diagnostic report"),
        th.tr("Review the report before sharing it."),
        theme::button(th, "diagnostics-report", toggle, Tone::Secondary)
            .on_press(|s: &mut State| s.settings.toggle_preference("diagnostics-report")),
    );
    vec![header, rows, result, report]
}

fn totals(s: &State, th: &Theme, online: &[&FleetMachine], checking: bool) -> El {
    let checks = &s.settings.diagnostics;
    let mut latest = None;
    let mut passed = 0;
    let mut warnings = 0;
    let mut failed = 0;
    for m in online {
        let id = &m.machine.id;
        if checks.errors.contains_key(id) {
            failed += 1;
        } else if let Some(report) = current(s, m) {
            latest = Some(report.at.max(latest.unwrap_or(report.at)));
            for finding in &report.findings {
                match finding.verdict {
                    Verdict::Ok => passed += 1,
                    Verdict::Note => warnings += 1,
                    Verdict::Fail => failed += 1,
                }
            }
        }
    }
    let when = latest.map_or_else(
        || th.tr("No completed checks").to_owned(),
        |at| super::super::backups::when(th.language, s.sidebar.clock.or(s.settings.clock), at),
    );
    let mut counts = vec![localized!(th, "{passed} passed", "{passed} correctas")];
    if warnings > 0 {
        counts.push(if warnings == 1 {
            th.tr("1 warning").into()
        } else {
            localized!(th, "{warnings} warnings", "{warnings} advertencias")
        });
    }
    if failed > 0 {
        counts.push(localized!(th, "{failed} failed", "{failed} fallidas"));
    }
    let words = if checking {
        th.tr("Checking…").into()
    } else if online.is_empty() {
        th.tr("No machines online").into()
    } else {
        counts.join("   ")
    };
    col()
        .key("diagnostics-summary")
        .w_full()
        .gap(3.)
        .py(14.)
        .px(16.)
        .fill(brand::palette(th).well)
        .border(1., th.line)
        .radius(brand::RADIUS_FIELD)
        .child(text::line(th, format!("ftll doctor   ·   {when}"), brand::CODE).color(th.ink))
        .child(text::para(th, words, brand::CODE).color(if failed > 0 {
            th.fail
        } else if warnings > 0 {
            th.signal
        } else {
            th.ink2
        }))
}
