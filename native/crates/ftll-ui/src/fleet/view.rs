//! The Machines screen's Builds and Devices tabs, the switch between the three, and what a
//! machine's tile says about its roles.

use crate::i18n::Translate;
use ftll_protocol::MachineId;
use ftll_protocol::fleet::{self, Build, BuildState, Host, Lease, Tool};
use ftll_protocol::machine::FleetMachine;
use rune::{El, col, el, row};

use super::Tab;
use super::mirror;
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, parts, size, space, text};

/// A device card's screen width.
const CARD_SCREEN: f32 = 168.0;
/// A device card's width: its screen and the room around it.
const CARD: f32 = CARD_SCREEN + 2.0 * space::X5;
/// A focused device's screen width.
const FOCUS_SCREEN: f32 = 240.0;
/// Recent builds shown at most.
const RECENT: usize = 8;
/// Lines an open build log shows.
const LOG_SHOWN: usize = 40;

/// Machines, Builds, Devices: shown once any machine offers builds or devices.
pub fn switch(s: &State, th: &Theme) -> Option<El> {
    if !super::any_role(s) {
        return None;
    }
    let names: Vec<&str> = Tab::ALL.iter().map(|t| th.tr(t.name())).collect();
    let on = Tab::ALL.iter().position(|t| *t == s.fleet.tab).unwrap_or(0);
    Some(row().w_full().child(parts::segmented_on(
        th,
        "fleet-tabs",
        &names,
        on,
        |s: &mut State, i| s.fleet_tab(Tab::ALL[i]),
    )))
}

/// The tab the screen shows: Machines while no machine has a role.
pub fn shown_tab(s: &State) -> Tab {
    if super::any_role(s) {
        s.fleet.tab
    } else {
        Tab::Machines
    }
}

/// The header's line on the Builds and Devices tabs: how busy they are.
pub fn tab_line(s: &State, th: &Theme) -> Option<String> {
    match shown_tab(s) {
        Tab::Machines => None,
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
        Tab::Devices => {
            let leased = super::leases(s).len();
            let capacity: u32 = super::hosts(s)
                .iter()
                .filter(|(_, h)| h.roles.devices)
                .map(|(_, h)| h.device_capacity)
                .sum();
            Some(match leased {
                0 => th
                    .tr("No devices leased. Agents lease one with ftll_device.")
                    .to_owned(),
                1 => localized!(
                    th,
                    "1 device leased of {capacity}",
                    "1 dispositivo asignado de {capacity}"
                ),
                n => localized!(
                    th,
                    "{n} devices leased of {capacity}",
                    "{n} dispositivos asignados de {capacity}"
                ),
            })
        }
    }
}

/// The roles block on a machine's tile: whether it runs threads, builds and devices with how full
/// each is, problems, labels, and for an admin a switch for each role.
pub fn roles(s: &State, th: &Theme, m: &FleetMachine, admin: bool) -> Option<El> {
    let host = m.host.as_ref()?;
    let machine = &m.machine.id;
    if !admin
        && host.roles.threads
        && !host.roles.build
        && !host.roles.devices
        && !host.roles.three_d
        && !host.roles.cordon
        && host.labels.is_empty()
    {
        return None;
    }
    let mut block = col().key(format!("roles-{machine}")).w_full().gap(space::X1);
    // Each role: a fixed name with its switch, and what it means now in a caption under it. A
    // role this machine can't have is muted, marked like an offline machine, says why, and has
    // no switch: on, off and unavailable read apart at a glance.
    let build_words = localized!(
        th,
        "{} of {} slots busy",
        "{} de {} ranuras ocupadas",
        host.builds_running,
        host.roles.build_slots
    );
    let device_words = localized!(
        th,
        "{} of {} leased",
        "{} de {} asignados",
        host.devices_leased,
        host.device_capacity
    );
    let rows = [
        (
            "threads",
            fleet::THREADS,
            th.tr("Runs threads"),
            host.roles.threads,
            false,
            (!host.roles.threads && host.roles.dedicated()).then(|| th.tr("Off: a build machine").to_owned()),
        ),
        (
            "cordon",
            fleet::CORDON,
            th.tr("Draining"),
            host.roles.cordon,
            false,
            host.roles
                .cordon
                .then(|| th.tr("Takes nothing new while its work finishes").to_owned()),
        ),
        (
            "build",
            fleet::BUILD,
            th.tr("Builds"),
            host.roles.build,
            host.builds_running > 0,
            host.roles.build.then_some(build_words),
        ),
        (
            "devices",
            fleet::DEVICES,
            th.tr("Devices"),
            host.roles.devices,
            host.devices_leased > 0,
            host.roles.devices.then_some(device_words),
        ),
    ];
    for (kind, key, name, on, busy, context) in rows {
        let ruled_out = host
            .capabilities
            .iter()
            .find(|c| c.key == kind && c.state == fleet::CapState::Unavailable)
            .and_then(|c| c.reason.clone());
        if !on && !admin && ruled_out.is_none() {
            continue;
        }
        let unavailable = ruled_out.is_some() && !on;
        let mut head = row().w_full().gap(space::X2).center_y();
        if unavailable {
            head = head.child(lead(th, Status::Offline, &format!("roles-{kind}-mark-{machine}")));
        }
        head = head.child(
            text::caption(th, name)
                .key(format!("roles-{kind}-{machine}"))
                .color(if unavailable {
                    th.ink3
                } else if busy {
                    th.live
                } else {
                    th.ink
                })
                .grow(1.0)
                .shrink(),
        );
        if admin && !unavailable {
            let id = machine.clone();
            head = head.child(theme::motion::appear(
                parts::switch(th, &format!("role-{kind}-{machine}"), on)
                    .label(name)
                    .on_press(move |s: &mut State| s.set_role(id.clone(), key, !on)),
            ));
        }
        let under = if unavailable { ruled_out } else { context };
        let color = if busy && !unavailable { th.ink2 } else { th.ink3 };
        block = block.child(col().w_full().gap(space::X1).child(head).children(
            under.map(|words| caption_under(th, &format!("roles-{kind}-why-{machine}"), words, color)),
        ));
    }
    // What this kind of machine can't do, and why: one greyed line, so an agent's iOS build is
    // never a surprise on a Linux box.
    // Where devices are ruled out altogether their row says why, so iOS and Android don't repeat it.
    let no_devices = host
        .capabilities
        .iter()
        .any(|c| c.key == "devices" && c.state == fleet::CapState::Unavailable);
    let cannot: Vec<String> = host
        .capabilities
        .iter()
        .filter(|c| c.key == "xcode" || (!no_devices && (c.key == "ios" || c.key == "android")))
        .filter(|c| c.state == fleet::CapState::Unavailable)
        .filter_map(|c| c.reason.clone())
        .collect();
    // One line each, so none is cut off in a narrow tile.
    if !cannot.is_empty() {
        block = block.child(
            col()
                .key(format!("roles-cannot-{machine}"))
                .w_full()
                .gap(space::X1)
                .children(cannot.iter().map(|why| {
                    // Keyed by its words, so a line that goes folds away rather than the next
                    // taking its words.
                    theme::motion::unfold(
                        unavailable_line(th, &format!("roles-cannot-{machine}-{why}"), why.clone())
                            .key(format!("roles-cannot-line-{machine}-{why}")),
                    )
                })),
        );
    }
    for problem in &host.problems {
        block = block.child(theme::motion::unfold(
            row()
                .key(format!("roles-problem-{machine}-{problem}"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(text::caption(th, problem.clone()).color(th.ink).shrink()),
        ));
    }
    if admin && host.roles.devices {
        block = block.children(setup(s, th, machine, host, Tool::Simlock));
    }
    // Baku (B1)
    block = block.children(three_d(s, th, machine, host, admin));
    if !host.labels.is_empty() {
        let labels = host
            .labels
            .iter()
            .map(fleet::Label::to_string)
            .collect::<Vec<_>>()
            .join("  ");
        block = block.child(
            text::caption(th, labels)
                .wrap()
                .key(format!("roles-labels-{machine}"))
                .color(th.ink3),
        );
    }
    Some(block)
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

// Baku (B1)
/// The 3D row on a tile, as the other roles read (F1): a fixed name with its switch, and what it
/// means now in a caption under it, from the machine's `3d` and `baku` capabilities. Installing,
/// a failed install (with Retry) and why 3D can't run here (muted, marked, never hidden). Baku
/// installs by itself where 3D is on; the setting is the consent.
fn three_d(s: &State, th: &Theme, machine: &MachineId, host: &Host, admin: bool) -> Option<El> {
    use fleet::CapState;
    let cap = |key: &str| host.capabilities.iter().find(|c| c.key == key);
    let role = cap("3d")?;
    let baku = cap("baku");
    let retrying = s.fleet.setup.running(machine, Tool::Baku);
    let installing = retrying || baku.is_some_and(|b| b.state == CapState::Installing);
    let failed = !retrying && baku.is_some_and(|b| b.state == CapState::Failed);
    let unavailable = role.state == CapState::Unavailable && !installing && !failed;
    // Where Baku has no build, there is nothing to switch.
    let possible = baku.is_none_or(|b| {
        !(b.state == CapState::Unavailable
            && b.reason.as_deref().is_some_and(|r| r.starts_with("Baku needs")))
    });
    let (mark, under, under_color) = if installing {
        (
            Some(Status::Running),
            Some(th.tr("Installing Baku…").to_owned()),
            th.live,
        )
    } else if failed {
        let cause = baku.and_then(|b| b.reason.clone()).unwrap_or_default();
        (
            Some(Status::Failed),
            Some(localized!(
                th,
                "Baku didn't install: {cause}.",
                "Baku no se instaló: {cause}."
            )),
            th.ink,
        )
    } else if unavailable {
        (Some(Status::Offline), role.reason.clone(), th.ink3)
    } else if role.state == CapState::Available {
        let words = localized!(
            th,
            "Baku {}, {} of {} open",
            "Baku {}, {} de {} abiertas",
            baku.and_then(|b| b.version.clone()).unwrap_or_default(),
            host.scenes_open,
            host.roles.three_d_slots
        );
        (
            None,
            Some(words),
            if host.scenes_open > 0 { th.ink2 } else { th.ink3 },
        )
    } else {
        (None, None, th.ink3)
    };
    let mut head = row().w_full().gap(space::X2).center_y();
    if let Some(mark) = mark {
        // One key whatever the status, so Installing turning Failed changes the mark in place.
        head = head.child(lead(th, mark, &format!("roles-3d-mark-{machine}")));
    }
    head = head.child(
        text::caption(th, th.tr("3D"))
            .key(format!("roles-3d-{machine}"))
            .color(if unavailable {
                th.ink3
            } else if host.scenes_open > 0 {
                th.live
            } else {
                th.ink
            })
            .grow(1.0)
            .shrink(),
    );
    if admin && possible {
        if failed {
            let id = machine.clone();
            head = head.child(theme::motion::appear(
                theme::button(
                    th,
                    &format!("baku-retry-{machine}"),
                    th.tr("Retry"),
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| s.setup_tool(id.clone(), Tool::Baku)),
            ));
        }
        let (id, on) = (machine.clone(), host.roles.three_d);
        head = head.child(
            parts::switch(th, &format!("role-3d-{machine}"), on)
                .label(th.tr("3D"))
                .on_press(move |s: &mut State| s.set_role(id.clone(), fleet::THREE_D, !on)),
        );
    }
    Some(col().w_full().gap(space::X1).child(head).children(
        under.map(|words| caption_under(th, &format!("roles-3d-why-{machine}"), words, under_color)),
    ))
}

/// The mark leading a role's name when it is unavailable, installing or failed: it shows once
/// the name has moved over for it.
fn lead(th: &Theme, status: Status, key: &str) -> El {
    theme::motion::lead_mark(row().key(key.to_owned()).child(parts::mark(th, status)))
}

/// What a role means now, under its name. It unfolds into its room as it comes and folds as it
/// goes, so it never draws over the rows still moving; when only its words change (1 of 2 slots
/// busy to 2 of 2, Installing to ready) they change as words: the old clear, the new land
/// readable. `key` names the caption; its words are the key of what it says.
fn caption_under(th: &Theme, key: &str, words: String, color: rune::Color) -> El {
    // Late: its words show once the lines it pushes (or the lines folding away under it) have
    // given their room back.
    theme::motion::unfold_late(
        col().key(key.to_owned()).w_full().child(theme::motion::words(
            th,
            text::caption(th, words.clone())
                .wrap()
                .key(format!("{key}.{words}"))
                .color(color),
        )),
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

/// One leased device: its live screen, which opens it large, what it is, who holds it.
fn device_card(s: &State, th: &Theme, lease: &Lease) -> El {
    let picture = mirror::picture(s, &lease.id);
    let id = lease.id.clone();
    col()
        .key(format!("device-{}", lease.id))
        .w(CARD)
        .padding(space::X5)
        .gap(space::X3)
        .child(
            mirror::screen(
                th,
                &format!("device-screen-{}", lease.id),
                lease,
                picture,
                mirror::Size::Width(CARD_SCREEN),
            )
            .hit()
            .role("button")
            .on_press(move |s: &mut State| s.focus_device(Some(id.clone()))),
        )
        .child(
            col()
                .w_full()
                .gap(space::X1)
                .child(text::clipped(th, lease.model.clone(), text::UI_STRONG).color(th.ink))
                .child(text::caption(th, mirror::system(lease)).color(th.ink2))
                .child(text::clipped(th, thread_title(s, &lease.thread), text::UI).color(th.ink2)),
        )
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::caption(th, remaining(s, th, lease))
                        .key(format!("device-left-{}", lease.id))
                        .color(th.ink3)
                        .grow(1.0),
                )
                .child({
                    let id = lease.id.clone();
                    theme::button(
                        th,
                        &format!("device-release-{}", lease.id),
                        th.tr("Release"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.release_device(id.clone()))
                }),
        )
}

/// One device filling the tab: its screen at size, the keys, the lease, and the way back.
fn focused(s: &State, th: &Theme, lease: &Lease) -> El {
    let picture = mirror::picture(s, &lease.id);
    row()
        .key("device-focus")
        .w_full()
        .gap(space::X8)
        .items_start()
        .child(mirror::screen(
            th,
            "device-focus-screen",
            lease,
            picture,
            mirror::Size::Width(FOCUS_SCREEN),
        ))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(space::X4)
                .child(
                    col()
                        .gap(space::X1)
                        .child(text::line(th, lease.model.clone(), text::TITLE).color(th.ink))
                        .child(text::caption(th, mirror::system(lease)).color(th.ink2))
                        .child(text::para(th, thread_title(s, &lease.thread), text::UI).color(th.ink2))
                        .child(text::caption(th, remaining(s, th, lease)).color(th.ink3)),
                )
                .child(mirror::keys(th, "device-focus-keys", lease))
                .child(
                    row()
                        .gap(space::X2)
                        .child(
                            theme::button(th, "device-focus-back", th.tr("All devices"), Tone::Secondary)
                                .on_press(|s: &mut State| s.focus_device(None)),
                        )
                        .child(theme::button(
                            th,
                            "device-focus-release",
                            th.tr("Release"),
                            Tone::Quiet,
                        )),
                ),
        )
}

/// The Devices tab: every leased device as a live card, then each device host and its room.
pub fn devices(s: &State, th: &Theme, width: f32) -> El {
    let leases = super::leases(s);
    if let Some(lease) = s
        .fleet
        .focus
        .as_ref()
        .and_then(|id| leases.iter().find(|l| &l.id == id))
    {
        return focused(s, th, lease);
    }
    let mut hosts: Vec<(&MachineId, &Host)> = super::hosts(s)
        .into_iter()
        .filter(|(_, h)| h.roles.devices)
        .collect();
    hosts.sort_by(|a, b| a.0.cmp(b.0));
    if hosts.is_empty() {
        return empty(
            th,
            "devices-empty",
            th.tr("No device hosts"),
            th.tr("A Mac with Xcode or a machine with the Android SDK can host simulators through Simlock. Turn on Devices on its tile."),
        );
    }
    let columns = ((width / CARD).floor() as usize).max(1);
    let cards = row()
        .key("device-cards")
        .w_full()
        .flex_wrap()
        .items_start()
        .children(leases.iter().enumerate().map(|(i, lease)| {
            let card = device_card(s, th, lease);
            if i % columns == 0 {
                card
            } else {
                card.child(el().absolute(0., 0.).w(1.).h_full().fill(th.line))
            }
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
            .child(parts::mark(th, Status::Online))
            .child(text::line(th, id.to_string(), text::UI_STRONG).color(th.ink))
            .child(
                text::caption(
                    th,
                    localized!(
                        th,
                        "{} of {} leased",
                        "{} de {} asignados",
                        host.devices_leased,
                        host.device_capacity
                    ),
                )
                .color(th.ink2),
            )
            .child(el().grow(1.0))
            .child(text::caption(th, labels.join("  ")).color(th.ink3).shrink())
    }));
    let mut sections = Vec::new();
    if !leases.is_empty() {
        sections.push(("devices-leased", th.tr("Leased"), cards));
    }
    sections.push(("devices-hosts", th.tr("Hosts"), host_rows));
    col().key("devices").w_full().gap(space::X6).children(
        sections
            .into_iter()
            .enumerate()
            .map(|(i, (key, name, body))| section(th, key, i + 1, name, body)),
    )
}
