//! The Machines screen's Builds and Devices tabs, the switch between the three, and what a
//! machine's tile says about its roles.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::MachineId;
use ftll_protocol::fleet::{self, Build, BuildState, Host, Lease, Tool};
use ftll_protocol::machine::FleetMachine;
use rune::{El, col, el, row};

use super::Tab;
use super::mirror;
use crate::app::State;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Status, Theme, glass, parts, size, space, text};

/// Recent builds shown at most.
const RECENT: usize = 8;
/// Lines an open build log shows.
const LOG_SHOWN: usize = 40;

/// The tabs a fleet has: Map and Machines, and Builds and Devices once a machine offers them.
pub fn tabs(s: &State) -> Vec<Tab> {
    let mut tabs = vec![Tab::Map, Tab::Machines];
    if super::any_role(s) {
        tabs.extend([Tab::Builds, Tab::Devices]);
    }
    tabs
}

pub(crate) fn running_threads(fleet: &ftll_protocol::machine::Fleet) -> Option<u64> {
    fleet
        .machines
        .iter()
        .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
        .map(|m| m.machine.load.map(|load| u64::from(load.running_runs)))
        .sum::<Option<u64>>()
}

/// The fleet stays visible in the count even when a tab hides the map.
pub fn switch(s: &State, th: &Theme) -> Option<El> {
    let fleet = s.store.fleet.as_ref()?;
    let shown = tabs(s);
    let active = shown_tab(s);
    let ink = brand::palette(th);
    let count = fleet.machines.len();
    let running = running_threads(fleet);
    let machines = if count == 1 {
        localized!(th, "1 machine", "1 equipo")
    } else {
        localized!(th, "{count} machines", "{count} equipos")
    };
    let summary = match running {
        Some(1) => localized!(th, "{machines} · 1 thread", "{machines} · 1 hilo"),
        Some(n) => localized!(th, "{machines} · {n} threads", "{machines} · {n} hilos"),
        None => machines,
    };
    let mut x = 0.;
    let mut rule = el()
        .key("fleet-tabs-rule")
        .h(2.)
        .fill(ink.foreground)
        .motion(theme::motion::SNAP);
    let mut choices = Vec::new();
    let selected = brand::geist(14., 550., 21.);
    for tab in shown {
        let name = th.tr(tab.name());
        let on = tab == active;
        let width = rune::text::measure(name, &[], th.text(selected), None).0.ceil();
        if on {
            rule = rule.absolute(x, 52.).w(width);
        }
        x += width + 24.;
        let style = if on {
            selected
        } else {
            brand::geist(14., 400., 21.)
        };
        let button = row()
            .w(width)
            .h_full()
            .center()
            .role("tab")
            .label(name)
            .checked(on)
            .key(format!("fleet-tabs-{name}"))
            .focusable(true)
            .press_on_return()
            .hit()
            .child(text::line(th, name, style).color(if on { ink.foreground } else { ink.muted_foreground }))
            .on_press(move |s: &mut State| s.fleet_tab(tab));
        choices.push(theme::motion::hover(button, th.hover));
    }
    Some(
        row()
            .w_full()
            .h(54.)
            .px(34.)
            .center_y()
            .gap(12.)
            .border_sides(glass::BOTTOM, ink.border)
            .child(
                row()
                    .key("fleet-tabs")
                    .role("tablist")
                    .h_full()
                    .gap(24.)
                    .child(rule)
                    .children(choices),
            )
            .child(el().grow(1.))
            .child(
                text::clipped(th, summary.clone(), brand::mono(12., 400., 18.))
                    .key("fleet-summary")
                    .help(summary)
                    .shrink()
                    .color(ink.muted_foreground),
            ),
    )
}

/// The tab the screen shows: the one picked, while this fleet has it.
pub fn shown_tab(s: &State) -> Tab {
    if tabs(s).contains(&s.fleet.tab) {
        s.fleet.tab
    } else {
        Tab::Machines
    }
}

/// How busy the Builds tab is.
pub fn tab_line(s: &State, th: &Theme) -> Option<String> {
    match shown_tab(s) {
        Tab::Map | Tab::Machines | Tab::Devices => None,
        Tab::Builds => {
            let builds = super::builds(s);
            let running = builds
                .iter()
                .filter(|b| matches!(b.state, BuildState::Running | BuildState::Syncing))
                .count();
            let queued = builds.iter().filter(|b| b.state == BuildState::Queued).count();
            let hosts = super::hosts(s).iter().filter(|(_, h)| h.roles.build).count();
            Some(match (running, queued) {
                (0, 0) => localized!(
                    th,
                    "Nothing building. {hosts} build hosts take builds from agents on any machine.",
                    "Nada en compilación. {hosts} equipos compilan para agentes de cualquier equipo."
                ),
                (running, 0) => localized!(th, "{running} running", "{running} en curso"),
                (running, queued) => localized!(
                    th,
                    "{running} running, {queued} queued",
                    "{running} en curso, {queued} en cola"
                ),
            })
        }
    }
}

/// A machine's roles on its tile: the channel strip, what needs a person (problems, setting a
/// tool up, a failed 3D install), and the lines Details keeps.
pub struct Roles {
    /// Threads, Builds, Devices, 3D and Draining, always all five, so tiles in a row match.
    pub strip: El,
    /// The tile is also the setup view for this host.
    pub setting_up: bool,
    /// Only while it holds: host problems, a tool to set up, 3D installing or failed.
    pub exceptions: Vec<El>,
    /// What this machine can't do and why, then its labels.
    pub details: Vec<El>,
}

/// One role on one machine, as a channel shows it: the one model the Machines tile and Settings ›
/// Worker tools both draw, so they never disagree. `kind` is `threads`, `build`, `devices`, `3d`
/// or `cordon`; `setting` is the machine-level setting a press flips.
pub struct Channel {
    pub kind: &'static str,
    pub setting: &'static str,
    pub name: String,
    pub on: bool,
    pub busy: bool,
    /// Its lamp when it isn't simply on or off: installing, failed or unavailable.
    pub mark: Option<Status>,
    /// The figure under the lamp: "1/4", "on", "off", "n/a".
    pub figure: String,
    /// Its whole state in words, the tooltip.
    pub words: String,
    /// Whether a person may switch it here.
    pub switchable: bool,
}

fn leased(th: &Theme, host: &Host) -> String {
    let n = host.devices_leased;
    match host.device_capacity {
        0 if n == 1 => localized!(th, "1 leased", "1 asignado"),
        0 => localized!(th, "{n} leased", "{n} asignados"),
        total => localized!(th, "{n} of {total} leased", "{n} de {total} asignados"),
    }
}

/// The roles on a machine's tile as channels, like a mixer's: name, lamp, figure. Pressing one
/// switches its role on that machine (an admin's). One that can't run here has a dotted lamp,
/// muted words and no switch, and says why in its tooltip and in Details.
/// The five channels for `machine`, from its host's roles and capabilities: on, off, busy,
/// installing, failed, or unavailable with why. `admin` decides whether a person may switch them.
pub fn channels(s: &State, th: &Theme, machine: &MachineId, host: &Host, admin: bool) -> Vec<Channel> {
    use fleet::CapState;
    let r = &host.roles;
    let cap = |key: &str| host.capabilities.iter().find(|c| c.key == key);
    let why = |key: &str| {
        cap(key)
            .filter(|c| c.state == CapState::Unavailable)
            .and_then(|c| c.reason.clone())
    };
    let on_off = |on: bool| if on { th.tr("on") } else { th.tr("off") }.to_owned();
    // 3D (B1): from the `3d` and `baku` capabilities. Baku installs by itself where 3D is on.
    let baku = cap("baku");
    let retrying = s.fleet.setup.running(machine, Tool::Baku);
    let installing = retrying || baku.is_some_and(|b| b.state == CapState::Installing);
    let failed = !retrying && baku.is_some_and(|b| b.state == CapState::Failed);
    let three_d_why = match cap("3d") {
        None => Some(th.tr("This machine's FTLL doesn't offer 3D").to_owned()),
        Some(c) if c.state == CapState::Unavailable && !installing && !failed => c.reason.clone(),
        _ => None,
    };
    // Where Baku has no build, there is nothing to switch.
    let baku_buildable = baku.is_none_or(|b| {
        !(b.state == CapState::Unavailable
            && b.reason.as_deref().is_some_and(|r| r.starts_with("Baku needs")))
    });
    let mut channels = vec![
        Channel {
            kind: "threads",
            setting: fleet::THREADS,
            name: th.tr("Threads").to_owned(),
            on: r.threads,
            busy: false,
            mark: None,
            figure: on_off(r.threads),
            words: if !r.threads && r.dedicated() {
                th.tr("Off: a build machine").to_owned()
            } else if r.threads {
                th.tr("Runs threads").to_owned()
            } else {
                th.tr("Runs no threads").to_owned()
            },
            switchable: admin,
        },
        Channel {
            kind: "build",
            setting: fleet::BUILD,
            name: th.tr("Builds").to_owned(),
            on: r.build,
            busy: host.builds_running > 0,
            mark: None,
            figure: if r.build {
                format!("{}/{}", host.builds_running, r.build_slots)
            } else {
                on_off(false)
            },
            words: localized!(
                th,
                "Builds, {} of {} slots busy",
                "Compilaciones, {} de {} ranuras ocupadas",
                host.builds_running,
                r.build_slots
            ),
            switchable: admin,
        },
        Channel {
            kind: "devices",
            setting: fleet::DEVICES,
            name: th.tr("Devices").to_owned(),
            on: r.devices,
            busy: host.devices_leased > 0,
            mark: None,
            figure: if !r.devices {
                on_off(false)
            } else if host.device_capacity == 0 {
                host.devices_leased.to_string()
            } else {
                format!("{}/{}", host.devices_leased, host.device_capacity)
            },
            words: format!("{}, {}", th.tr("Devices"), leased(th, host)),
            switchable: admin,
        },
        Channel {
            kind: "3d",
            setting: fleet::THREE_D,
            name: th.tr("3D").to_owned(),
            on: r.three_d,
            busy: host.scenes_open > 0,
            mark: if installing {
                Some(Status::Running)
            } else if failed {
                Some(Status::Failed)
            } else {
                None
            },
            figure: if installing {
                th.tr("wait").to_owned()
            } else if r.three_d && !failed {
                format!("{}/{}", host.scenes_open, r.three_d_slots)
            } else {
                on_off(r.three_d)
            },
            words: if installing {
                th.tr("Installing Baku…").to_owned()
            } else {
                localized!(
                    th,
                    "3D with Baku {}, {} of {} open",
                    "3D con Baku {}, {} de {} abiertas",
                    baku.and_then(|b| b.version.clone()).unwrap_or_default(),
                    host.scenes_open,
                    r.three_d_slots
                )
            },
            switchable: admin && baku_buildable,
        },
        Channel {
            kind: "cordon",
            setting: fleet::CORDON,
            // A channel is narrow: Draining reads as its verb.
            name: th.tr("Drain").to_owned(),
            on: r.cordon,
            busy: false,
            mark: None,
            figure: on_off(r.cordon),
            words: if r.cordon {
                th.tr("Draining: takes nothing new while its work finishes")
                    .to_owned()
            } else {
                th.tr("Not draining").to_owned()
            },
            switchable: admin,
        },
    ];
    // A role this machine can't have: dotted lamp, muted, no switch, and why.
    for c in &mut channels {
        let ruled_out = match c.kind {
            "build" | "devices" => why(c.kind).filter(|_| !c.on),
            "3d" => three_d_why.clone().filter(|_| !c.on),
            _ => None,
        };
        if let Some(reason) = ruled_out {
            c.mark = Some(Status::Offline);
            c.figure = th.tr("n/a").to_owned();
            c.words = reason;
            c.switchable = false;
        }
    }
    channels
}

/// A channel's lamp, `size::MARK` square: filled when on (live while busy), an open square when
/// off, and the status mark when it is installing, failed or unavailable. Shared with Settings ›
/// Worker tools, so a cell there reads as the tile's channel.
pub fn channel_lamp(th: &Theme, c: &Channel) -> El {
    match c.mark {
        Some(status) => parts::mark(th, status),
        None if c.on => el()
            .size(size::MARK, size::MARK)
            .fill(if c.busy { th.live } else { th.ink }),
        None => el().size(size::MARK, size::MARK).border(1.0, th.ink3),
    }
}

/// Cross-fade changes to a lamp in place. The label and figure stay on their baselines.
fn channel_lamp_moving(th: &Theme, c: &Channel, key: &str) -> El {
    let state = match c.mark {
        Some(Status::Offline) => parts::Lamp::Unavailable,
        Some(Status::Failed) => parts::Lamp::Fault,
        Some(_) => parts::Lamp::Live,
        None if c.busy => parts::Lamp::Live,
        None if c.on => parts::Lamp::On,
        None => parts::Lamp::Off,
    };
    row()
        .key(key.to_owned())
        .size(11., 11.)
        .child(theme::motion::appear(
            parts::lamp(th, state, 7.).key(format!("{key}.{state:?}")),
        ))
}

pub fn roles(s: &State, th: &Theme, m: &FleetMachine, admin: bool) -> Option<Roles> {
    use fleet::CapState;
    let host = m.host.as_ref()?;
    let machine = &m.machine.id;
    let r = &host.roles;
    let channels = channels(s, th, machine, host, admin);
    // What a person must act on: a failed 3D install, and whether Retry can help.
    let baku = host.capabilities.iter().find(|c| c.key == "baku");
    let retrying = s.fleet.setup.running(machine, Tool::Baku);
    let failed = !retrying && baku.is_some_and(|b| b.state == CapState::Failed);
    let baku_buildable = baku.is_none_or(|b| {
        !(b.state == CapState::Unavailable
            && b.reason.as_deref().is_some_and(|r| r.starts_with("Baku needs")))
    });
    let n = channels.len();
    let strip = row()
        .key(format!("roles-{machine}"))
        .w_full()
        .fill(th.well)
        .border(1., th.line)
        .radius(brand::RADIUS_KEY)
        .children(
            channels
                .iter()
                .enumerate()
                .map(|(i, c)| channel(th, machine, c, i + 1 < n)),
        );

    let mut exceptions = Vec::new();
    for problem in &host.problems {
        exceptions.push(theme::motion::unfold(
            row()
                .key(format!("roles-problem-{machine}-{problem}"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(text::caption(th, problem.clone()).color(th.ink).shrink()),
        ));
    }
    let simlock = (admin && r.devices)
        .then(|| setup(s, th, machine, host, Tool::Simlock))
        .flatten();
    let setting_up =
        simlock.is_some() || failed || retrying || baku.is_some_and(|b| b.state == CapState::Installing);
    exceptions.extend(simlock);
    if failed {
        let cause = baku.and_then(|b| b.reason.clone()).unwrap_or_default();
        let id = machine.clone();
        exceptions.push(
            row()
                .key(format!("roles-3d-failed-{machine}"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::caption(
                        th,
                        localized!(
                            th,
                            "Baku didn't install: {cause}.",
                            "Baku no se instaló: {cause}."
                        ),
                    )
                    .wrap()
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
                )
                .children((admin && baku_buildable).then(|| {
                    theme::motion::appear(
                        theme::button(
                            th,
                            &format!("baku-retry-{machine}"),
                            th.tr("Retry"),
                            Tone::Secondary,
                        )
                        .on_press(move |s: &mut State| s.setup_tool(id.clone(), Tool::Baku)),
                    )
                })),
        );
    }

    // Details: what a kind of machine can't do, one line each, then its labels.
    let no_devices = host
        .capabilities
        .iter()
        .any(|c| c.key == "devices" && c.state == CapState::Unavailable);
    let mut details: Vec<El> = host
        .capabilities
        .iter()
        .filter(|c| c.key == "xcode" || (!no_devices && (c.key == "ios" || c.key == "android")))
        .filter(|c| c.state == CapState::Unavailable)
        .filter_map(|c| c.reason.clone())
        .map(|why| unavailable_line(th, &format!("roles-cannot-{machine}-{why}"), why))
        .collect();
    if !host.labels.is_empty() {
        let labels = host
            .labels
            .iter()
            .map(fleet::Label::to_string)
            .collect::<Vec<_>>()
            .join("  ");
        details.push(
            text::caption(th, labels)
                .wrap()
                .key(format!("roles-labels-{machine}"))
                .color(th.ink3),
        );
    }
    Some(Roles {
        setting_up,
        strip,
        exceptions,
        details,
    })
}

/// One channel: `role-<machine>-<kind>`, holding `…-name`, `…-lamp` and `…-figure`.
fn channel(th: &Theme, machine: &MachineId, c: &Channel, rule: bool) -> El {
    let key = format!("role-{machine}-{}", c.kind);
    let unavailable = c.mark == Some(Status::Offline);
    let ink = if unavailable {
        th.ink3
    } else if c.on {
        th.ink
    } else {
        th.ink2
    };
    let lamp = channel_lamp_moving(th, c, &format!("{key}-lamp"));
    let mut e = col()
        .key(key.clone())
        // Its whole state, for a screen reader as for the pointer: "Threads: Off: a build machine".
        .label(if c.words.starts_with(&c.name) {
            c.words.clone()
        } else {
            format!("{}: {}", c.name, c.words)
        })
        .help(c.words.clone())
        .grow(1.0)
        .w(0.0)
        .px(6.)
        .pt(9.)
        .pb(10.)
        .gap(8.)
        .child(
            text::clipped(th, c.name.clone(), brand::geist(13., 400., 16.))
                .key(format!("{key}-name"))
                .color(th.ink2),
        )
        .child(
            row()
                .key(format!("{key}-figure"))
                .gap(4.)
                .center_y()
                .child(lamp)
                .child(theme::motion::words(
                    th,
                    text::clipped(th, c.figure.clone(), brand::mono(11., 500., 17.))
                        .key(format!("{key}-figure.{}", c.figure))
                        .shrink()
                        .color(ink),
                )),
        );
    if rule {
        e = e.border_sides(glass::RIGHT, th.line);
    }
    if c.switchable {
        let (id, setting, on) = (machine.clone(), c.setting, c.on);
        e = theme::motion::press(theme::motion::hover(
            e.role("switch").checked(c.on).focusable(true).hit(),
            th.hover,
        ))
        .on_press(move |s: &mut State| s.set_role(id.clone(), setting, !on));
    } else {
        e = e.role("group");
    }
    e
}

/// Setting Simlock up from a device host's tile: an offer while it is missing, a confirmation
/// that says what happens, then what it did. (Baku installs by itself: [`three_d`].)
fn setup(s: &State, th: &Theme, machine: &MachineId, host: &Host, tool: Tool) -> Option<El> {
    let setup = &s.fleet.setup;
    let (key, missing_words, running, go, offer) = match tool {
        Tool::Simlock => (
            "simlock",
            "Simlock isn't installed",
            th.tr("Setting Simlock up…"),
            th.tr("Set up Simlock"),
            th.tr("Set up Simlock…"),
        ),
        Tool::Baku => return None,
    };
    let missing = host.problems.iter().any(|p| p == missing_words);
    if setup.running(machine, tool) {
        return Some(
            row()
                .key(format!("{key}-running-{machine}"))
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Running))
                .child(text::caption(th, running).color(th.live)),
        );
    }
    if let Some(said) = setup.said.get(&(machine.clone(), tool)) {
        let (status, words) = match said {
            Ok(steps) => (Status::Done, steps.last().cloned().unwrap_or_default()),
            Err(why) => (Status::Failed, why.clone()),
        };
        return Some(
            row()
                .key(format!("{key}-said-{machine}"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::caption(th, words).wrap().color(th.ink2).shrink()),
        );
    }
    if setup.confirm.as_ref() == Some(&(machine.clone(), tool)) {
        let id = machine.clone();
        let what = match tool {
            Tool::Simlock => localized!(
                th,
                "Install Simlock {} on {machine} with npm and start it at login. It needs Node 22 or later.",
                "Instalar Simlock {} en {machine} con npm e iniciarlo al arrancar. Necesita Node 22 o posterior.",
                ftll_protocol::fleet::SIMLOCK_VERSION
            ),
            Tool::Baku => return None,
        };
        return Some(
            col()
                .key(format!("{key}-confirm-{machine}"))
                .w_full()
                .gap(space::X2)
                .padding(space::X3)
                .fill(th.well)
                .child(text::para(th, what, text::UI).color(th.ink))
                .child(
                    row()
                        .gap(space::X2)
                        .child(
                            theme::button(
                                th,
                                &format!("{key}-cancel-{machine}"),
                                th.tr("Cancel"),
                                Tone::Quiet,
                            )
                            .on_press(|s: &mut State| s.confirm_setup(None)),
                        )
                        .child(
                            theme::button(th, &format!("{key}-go-{machine}"), go, Tone::Primary)
                                .on_press(move |s: &mut State| s.setup_tool(id.clone(), tool)),
                        ),
                ),
        );
    }
    missing.then(|| {
        let id = machine.clone();
        theme::button(th, &format!("{key}-setup-{machine}"), offer, Tone::Secondary)
            .on_press(move |s: &mut State| s.confirm_setup(Some((id.clone(), tool))))
    })
}

/// Something this machine can't do, as every tile row shows it: the offline machine's dotted
/// mark and muted ink, so unavailable never reads like off or on. `key` names the words.
pub(crate) fn unavailable_line(th: &Theme, key: &str, words: String) -> El {
    row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Offline))
        .child(
            text::caption(th, words)
                .wrap()
                .key(key.to_owned())
                .color(th.ink3)
                .grow(1.0)
                .shrink(),
        )
}

/// A section: its number and name over its body.
fn section(th: &Theme, key: &str, index: usize, name: &str, body: El) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .child(theme::instrument::heading(th, index, name, false))
        .child(body)
}

fn thread_title(s: &State, thread: &ftll_protocol::ThreadId) -> String {
    s.store
        .shell
        .threads
        .iter()
        .find(|t| &t.id == thread)
        .map_or_else(|| thread.to_string(), |t| t.title.clone())
}

fn duration(ms: i64) -> String {
    let secs = (ms / 1000).max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn build_status(state: BuildState) -> Status {
    match state {
        BuildState::Queued => Status::Idle,
        BuildState::Syncing | BuildState::Running => Status::Running,
        BuildState::Succeeded => Status::Done,
        BuildState::Failed | BuildState::Lost => Status::Failed,
        BuildState::Cancelled => Status::Offline,
    }
}

fn state_words(th: &Theme, build: &Build) -> String {
    match build.state {
        BuildState::Queued => th.tr("Queued").to_owned(),
        BuildState::Syncing => th.tr("Sending the code").to_owned(),
        BuildState::Running => th.tr("Running").to_owned(),
        BuildState::Succeeded => th.tr("Succeeded").to_owned(),
        BuildState::Failed => match build.exit_code {
            Some(code) => localized!(th, "Failed with exit code {code}", "Falló con el código {code}"),
            None => th.tr("Failed").to_owned(),
        },
        BuildState::Cancelled => th.tr("Cancelled").to_owned(),
        BuildState::Lost => th.tr("Lost with its host").to_owned(),
    }
}

/// One build: its command on the first line, which truncates; state, thread, host, commit and
/// artifacts on the second, which wraps; its time and actions at the right.
fn build_row(s: &State, th: &Theme, build: &Build, log: Option<&[String]>, compact: bool) -> El {
    let now = s.sidebar.now();
    let time = match (build.started_at, build.ended_at) {
        (Some(start), Some(end)) => duration(end - start),
        (Some(start), None) => duration(now - start),
        _ => duration(now - build.queued_at),
    };
    let mut second = vec![state_words(th, build)];
    // In a thread's own panel its title would only repeat the thread.
    if !compact {
        second.push(thread_title(s, &build.thread));
    }
    if let Some(host) = &build.host {
        let on = super::ran_on(s, &build.thread, host, ftll_protocol::fleet::Work::Build);
        second.push(localized!(th, "on {on}", "en {on}"));
    }
    let commit = &build.commit[..7.min(build.commit.len())];
    second.push(if build.dirty {
        localized!(th, "{commit} with changes", "{commit} con cambios")
    } else {
        commit.to_owned()
    });
    match build.artifacts.len() {
        0 => {}
        1 => second.push(th.tr("1 artifact").to_owned()),
        n => second.push(localized!(th, "{n} artifacts", "{n} artefactos")),
    }
    let command = text::clipped(th, build.command.clone(), text::CODE)
        .key(format!("build-command-{}", build.id))
        .help(build.command.clone())
        .color(th.ink);
    // Motion (A1): its words change with its state (Running to Cancelled): the old clear first.
    let meta = theme::motion::words(
        th,
        text::caption(th, second.join(" · "))
            .wrap()
            .key(format!("build-meta-{}.{:?}", build.id, build.state))
            .color(if build.state == BuildState::Failed {
                th.ink
            } else {
                th.ink2
            }),
    );
    let time = row()
        .h(20.0)
        .center_y()
        .child(text::caption(th, time).color(th.ink2));
    let cancel = (!build.state.is_done() && !build.cancelling).then(|| {
        let id = build.id.clone();
        theme::button(
            th,
            &format!("build-cancel-{}", build.id),
            th.tr("Cancel"),
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| s.cancel_build(id.clone()))
    });
    let toggle = {
        let id = build.id.clone();
        // One label either way, so the row's buttons don't move; open reads as pressed.
        let tone = if log.is_some() {
            Tone::Secondary
        } else {
            Tone::Quiet
        };
        theme::button(th, &format!("build-log-toggle-{}", build.id), th.tr("Log"), tone)
            .on_press(move |s: &mut State| s.toggle_build_log(id.clone()))
    };
    let mark = row()
        .h(20.0)
        .center_y()
        .child(parts::mark(th, build_status(build.state)));
    let text_col = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(space::X1)
        .child(command)
        .child(meta);
    let head = if compact {
        // Narrow: the command has the whole width; time and actions go under it.
        let under = row()
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(time)
            .child(el().grow(1.0))
            .children(cancel)
            .child(toggle);
        row()
            .w_full()
            .gap(space::X3)
            .items_start()
            .child(mark)
            .child(text_col.gap(space::X2).child(under))
    } else {
        row()
            .w_full()
            .gap(space::X3)
            .items_start()
            .child(mark)
            .child(text_col)
            .child(time)
            .children(cancel)
            .child(toggle)
    };
    col()
        .key(format!("build-{}", build.id))
        .w_full()
        .px(space::X4)
        .py(space::X3)
        .gap(space::X3)
        .border_sides(theme::glass::BOTTOM, th.line)
        .child(head)
        .children(log.map(|lines| {
            // The last lines, without the empty one a finished line leaves.
            let shown = lines.strip_suffix(&[String::new()]).unwrap_or(lines);
            let start = shown.len().saturating_sub(LOG_SHOWN);
            let artifacts = build
                .artifacts
                .iter()
                .map(|a| format!("{}  {}", a.path, size_words(a.size)));
            col()
                .key(format!("build-log-{}", build.id))
                .w_full()
                .padding(space::X3)
                .gap(space::X1)
                .fill(th.well)
                .children(artifacts.enumerate().map(|(n, line)| {
                    text::clipped(th, line, text::CODE)
                        .key(format!("build-artifact-{}-{n}", build.id))
                        .color(th.ink)
                }))
                // Motion (A1): a log is a stream. Its lines land at once, each its own, and the
                // placeholder steps out as the first arrives: a cut, never two words through
                // each other.
                .children(shown.is_empty().then(|| {
                    theme::motion::replace(
                        text::caption(th, th.tr("Nothing printed yet"))
                            .key(format!("build-log-empty-{}", build.id))
                            .color(th.ink3),
                    )
                }))
                .children(shown[start..].iter().enumerate().map(|(n, l)| {
                    theme::motion::replace(
                        text::clipped(th, l.clone(), text::CODE)
                            .key(format!("build-log-line-{}-{}", build.id, start + n))
                            .color(th.ink2),
                    )
                }))
        }))
}

/// A file's size in words a person reads: 18.4 MB, 312 KB.
pub(crate) fn size_words(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

// Builds (F2)
/// The thread panel's Builds tab: the open thread's builds, newest first, each with its log.
pub fn thread_builds(s: &State, th: &Theme) -> El {
    let Some(thread) = s.selected.as_ref() else {
        return col();
    };
    let mine: Vec<&Build> = super::builds(s).iter().filter(|b| &b.thread == thread).collect();
    if mine.is_empty() {
        return col()
            .key("thread-builds")
            .w_full()
            .padding(space::X5)
            .child(empty(
                th,
                "thread-builds-empty",
                th.tr("No builds yet"),
                th.tr("Builds this thread's agent runs with ftll_build show here, with their logs."),
            ));
    }
    col()
        .key("thread-builds")
        .w_full()
        .children(s.fleet.error.as_ref().map(|error| {
            text::caption(th, error.clone())
                .wrap()
                .color(th.ink)
                .px(space::X4)
                .py(space::X3)
        }))
        .children(mine.into_iter().map(|b| {
            let open = s.fleet.open_log.as_ref() == Some(&b.id);
            let log = open.then(|| s.fleet.logs.get(&b.id).map_or(&[][..], Vec::as_slice));
            build_row(s, th, b, log, true)
        }))
}

/// The Builds tab: what runs, what waits, what finished.
pub fn builds(s: &State, th: &Theme) -> El {
    let all = super::builds(s);
    if all.is_empty() {
        return empty(
            th,
            "builds-empty",
            th.tr("No builds yet"),
            th.tr(
                "Agents run builds on build hosts with ftll_build. Turn on Builds for a machine on its tile.",
            ),
        );
    }
    let running: Vec<&Build> = all
        .iter()
        .filter(|b| matches!(b.state, BuildState::Running | BuildState::Syncing))
        .collect();
    let queued: Vec<&Build> = all.iter().filter(|b| b.state == BuildState::Queued).collect();
    let recent: Vec<&Build> = all.iter().filter(|b| b.state.is_done()).take(RECENT).collect();
    let sections = [
        ("builds-running", th.tr("Running"), running),
        ("builds-queued", th.tr("Queued"), queued),
        ("builds-recent", th.tr("Recent"), recent),
    ];
    col()
        .key("builds")
        .w_full()
        .gap(space::X6)
        .children(
            s.fleet
                .error
                .as_ref()
                .map(|error| text::caption(th, error.clone()).wrap().color(th.ink)),
        )
        .children(
            sections
                .into_iter()
                .filter(|(_, _, list)| !list.is_empty())
                .enumerate()
                .map(|(i, (key, name, list))| {
                    let body = col().w_full().children(list.into_iter().map(|b| {
                        let open = s.fleet.open_log.as_ref() == Some(&b.id);
                        let log = open.then(|| s.fleet.logs.get(&b.id).map_or(&[][..], Vec::as_slice));
                        build_row(s, th, b, log, false)
                    }));
                    section(th, key, i + 1, name, body)
                }),
        )
}

fn empty(th: &Theme, key: &str, fact: &str, sentence: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X2)
        .child(text::line(th, fact, text::READ_STRONG).color(th.ink))
        .child(text::para(th, sentence, text::READ).color(th.ink2))
}

/// How long a lease has before Simlock frees it, unless renewed.
pub fn remaining(s: &State, th: &Theme, lease: &Lease) -> String {
    let minutes = ((lease.expires - s.sidebar.now()) / 60_000).max(0);
    localized!(th, "{minutes} min left", "quedan {minutes} min")
}

fn signal(th: &Theme, picture: &mirror::Picture) -> (Lamp, &'static str) {
    match picture {
        mirror::Picture::Waiting => (Lamp::Signal, th.tr("Connecting")),
        mirror::Picture::Live {
            interrupted: true, ..
        } => (Lamp::Offline, th.tr("Interrupted")),
        mirror::Picture::Failed(_) => (Lamp::Fault, th.tr("Failed")),
        mirror::Picture::Live { .. } | mirror::Picture::StandIn(_) => (Lamp::Live, th.tr("Live")),
    }
}

fn release(th: &Theme, key: &str, lease: &Lease, tone: Tone) -> El {
    let id = lease.id.clone();
    theme::button(th, key, th.tr("Release"), tone).on_press(move |s: &mut State| s.release_device(id.clone()))
}

fn device_card(s: &State, th: &Theme, lease: &Lease, height: f32) -> El {
    let p = brand::palette(th);
    let picture = mirror::picture(s, &lease.id);
    let (lamp, status) = signal(th, &picture);
    let id = &lease.id;
    let focus = {
        let id = id.clone();
        move |s: &mut State| s.focus_device(Some(id.clone()))
    };
    let thread = thread_title(s, &lease.thread);
    col()
        .key(format!("device-{id}"))
        .w(0.)
        .grow(1.)
        .items_center()
        .gap(13.)
        .child(
            row()
                .w_full()
                .center()
                .gap(10.)
                .child(parts::lamp(th, lamp, 7.))
                .child(
                    text::clipped(th, lease.model.clone(), brand::BODY.lh(23.))
                        .shrink()
                        .color(p.foreground),
                )
                .child(
                    el().border(1., p.border)
                        .radius(theme::radius::EXCERPT)
                        .py(3.)
                        .px(8.)
                        .child(theme::motion::words(
                            th,
                            text::line(th, status, text::TURN_META)
                                .key(format!("device-status-{id}.{status}"))
                                .color(p.muted_foreground),
                        )),
                ),
        )
        .child(
            mirror::screen(
                th,
                &format!("device-screen-{id}"),
                lease,
                picture,
                mirror::Size::Height(height),
            )
            .hit()
            .role("button")
            .on_press(focus.clone()),
        )
        .child(
            row()
                .w_full()
                .center()
                .gap(10.)
                .child(
                    text::clipped(th, thread.clone(), brand::geist(14., 400., 21.))
                        .help(thread)
                        .shrink()
                        .color(p.muted_foreground),
                )
                .child(
                    theme::button(
                        th,
                        &format!("device-open-{id}"),
                        &localized!(th, "Focus", "Ampliar"),
                        Tone::Secondary,
                    )
                    .on_press(focus),
                ),
        )
        .child(
            row()
                .w_full()
                .center()
                .gap(8.)
                .child(
                    text::clipped(
                        th,
                        format!("{} · {}", mirror::system(s, lease), remaining(s, th, lease)),
                        text::LIST_META,
                    )
                    .key(format!("device-left-{id}"))
                    .shrink()
                    .color(p.muted_foreground),
                )
                .child(release(th, &format!("device-release-{id}"), lease, Tone::Quiet)),
        )
}

fn focused(s: &State, th: &Theme, lease: &Lease, height: f32) -> El {
    let p = brand::palette(th);
    let picture = mirror::picture(s, &lease.id);
    let (lamp, status) = signal(th, &picture);
    let caption = format!("{} · {status}", lease.model);
    theme::motion::page(
        th,
        col()
            .key("device-focus")
            .w_full()
            .items_center()
            .gap(21.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .child(
                        theme::button(th, "device-focus-back", th.tr("All devices"), Tone::Secondary)
                            .on_press(|s: &mut State| s.focus_device(None)),
                    )
                    .child(
                        row()
                            .grow(1.)
                            .w(0.)
                            .gap(8.)
                            .center()
                            .child(parts::lamp(th, lamp, 7.))
                            .child(theme::motion::words(
                                th,
                                text::clipped(th, caption.clone(), brand::geist(13., 400., 20.))
                                    .key(format!("device-focus-status.{status}"))
                                    .help(caption)
                                    .shrink()
                                    .color(p.muted_foreground),
                            )),
                    )
                    .child(release(th, "device-focus-release", lease, Tone::Secondary)),
            )
            .child(mirror::screen(
                th,
                "device-focus-screen",
                lease,
                picture,
                mirror::Size::Height(height),
            ))
            .child(mirror::keys(th, "device-focus-keys", lease))
            .child(
                text::para(
                    th,
                    format!(
                        "{} · {} · {}",
                        thread_title(s, &lease.thread),
                        mirror::system(s, lease),
                        remaining(s, th, lease)
                    ),
                    text::LIST_META,
                )
                .color(p.muted_foreground),
            ),
    )
}

fn manage(s: &State, th: &Theme, id: &MachineId) -> El {
    let can_manage =
        crate::machines::fleet(s).is_some_and(|f| f.admin) && !crate::machines::is_offline(s, id);
    let label = if can_manage {
        localized!(th, "Manage host", "Gestionar equipo")
    } else {
        th.tr("Details").to_owned()
    };
    let id = id.clone();
    theme::button(th, &format!("device-manage-{id}"), &label, Tone::Secondary)
        .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| s.manage_host(&id, tx))
}

pub fn devices(s: &State, th: &Theme, width: f32, window_height: f32) -> El {
    let leases = super::leases(s);
    // Paper sizes the mirrors at a 900 pt window. Keep controls in view as the window shrinks.
    let height = |full: f32| (full + window_height - 900.).clamp(260., full);
    if let Some(lease) = s
        .fleet
        .focus
        .as_ref()
        .and_then(|id| leases.iter().find(|l| &l.id == id))
    {
        return focused(s, th, lease, height(627.));
    }
    let mut hosts: Vec<_> = super::hosts(s)
        .into_iter()
        .filter(|(_, h)| h.roles.devices)
        .collect();
    hosts.sort_by(|a, b| a.0.cmp(b.0));
    if hosts.is_empty() && leases.is_empty() {
        return empty(th, "devices-empty", th.tr("No device hosts"),
            th.tr("A Mac with Xcode or a machine with the Android SDK can host simulators through Simlock. Turn on Devices on its tile."));
    }
    let single = leases
        .first()
        .map(|l| &l.host)
        .filter(|id| leases.iter().all(|l| &l.host == *id));
    let count = leases.len();
    let summary = match (count, single) {
        (0, _) => th
            .tr("No devices leased. Agents lease one with ftll_device.")
            .to_owned(),
        (n, Some(id)) => {
            let host = crate::machines::name_of(s, id);
            if n == 1 {
                localized!(th, "1 active lease on {host}", "1 dispositivo asignado en {host}")
            } else {
                localized!(
                    th,
                    "{n} active leases on {host}",
                    "{n} dispositivos asignados en {host}"
                )
            }
        }
        (n, None) => localized!(th, "{n} active leases", "{n} dispositivos asignados"),
    };
    let p = brand::palette(th);
    let header = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            col()
                .w(0.)
                .grow(1.)
                .gap(6.)
                .child(text::line(th, th.tr("Devices"), brand::PAGE_TITLE).color(p.foreground))
                .child(theme::motion::words(
                    th,
                    text::para(th, summary.clone(), brand::BODY.lh(23.))
                        .key(format!("device-summary.{summary}"))
                        .color(p.muted_foreground),
                )),
        )
        .children(
            single
                .filter(|id| crate::machines::machine(s, id).is_some())
                .map(|id| manage(s, th, id)),
        );
    let columns = if width >= 580. { 2 } else { 1 };
    let height = height(488.);
    let cards = col()
        .key("device-cards")
        .w_full()
        .gap(21.)
        .children(leases.chunks(columns).map(|pair| {
            row()
                .w_full()
                .gap(18.)
                .children(pair.iter().map(|lease| device_card(s, th, lease, height)))
        }));
    let host_rows = col().w_full().children(hosts.into_iter().map(|(id, host)| {
        let labels: Vec<String> = host
            .labels
            .iter()
            .filter(|l| matches!(l.key.as_str(), "xcode" | "android-sdk" | "simlock"))
            .map(fleet::Label::to_string)
            .collect();
        row()
            .key(format!("device-host-{id}"))
            .w_full()
            .min_h(size::THREAD)
            .px(space::X4)
            .gap(space::X3)
            .center_y()
            .border_sides(theme::glass::BOTTOM, th.line)
            .child(parts::lamp(
                th,
                if crate::machines::is_offline(s, id) {
                    Lamp::Offline
                } else {
                    Lamp::Live
                },
                7.,
            ))
            .child(
                text::clipped(th, crate::machines::name_of(s, id), text::UI_STRONG)
                    .color(th.ink)
                    .shrink(),
            )
            .child(text::caption(th, leased(th, host)).color(th.ink2))
            .child(el().grow(1.0))
            .child(text::caption(th, labels.join("  ")).color(th.ink3).shrink())
            .children((single != Some(id)).then(|| manage(s, th, id)))
    }));
    theme::motion::page(
        th,
        col()
            .key("devices")
            .w_full()
            .gap(21.)
            .child(header)
            .children((!leases.is_empty()).then_some(cards))
            .child(section(th, "devices-hosts", 1, th.tr("Hosts"), host_rows)),
    )
}
