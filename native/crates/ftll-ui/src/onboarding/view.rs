//! The welcome and last step show a phase plot at full height. The steps between
//! them share a narrow column of completed and remaining work.
//! A mark resolves once, the panel glides to its new width and the sweep
//! runs only during a command. Reduce Motion keeps those cues still.

use crate::i18n::Translate;
use ftll_design::theme::{mark as ftll_mark, station};
use ftll_protocol::executor::{self, PINNED};
use ftll_protocol::setup::{Check, Fix, Found, Step, Verdict};
use rune::{El, Tx, col, el, row};

use super::{MacRole, Tools, count, executor_running, machine};
use crate::app::State;
use crate::theme::dither::{self, id};
use crate::theme::parts::{self, Button, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

/// The ledger panel's width on every step but the first and last.
pub const PANEL: f32 = size::SIDEBAR;
/// The welcome's and the last step's panel: about half the window.
fn wide(w: f32) -> f32 {
    (w * 0.46).clamp(420.0, 700.0)
}
/// The step's column: it never runs wider than this.
const COLUMN: f32 = 600.0;
/// The foot hint's centre line, from the window's foot.
const FOOT_CENTRE: f32 = space::X10 + space::X2;
/// The seconds counter's box.
const SECONDS_W: f32 = 48.0;
/// Where the slots this view draws live in the dither registry: past the app's own.
const SLOT_MARK: u32 = id::HERO_MARK;
const SLOT_PROGRESS: u32 = id::HOST;

/// The ledger's lines, in order, with what each says while it is the step.
const LINES: [(Step, &str, &str); 6] = [
    (Step::Commander, "Commander", "Choosing the commander"),
    (Step::Agent, "Agent", "Checking OpenCode"),
    (Step::Import, "Your setup", "Choosing what to bring"),
    (Step::Tools, "Tools", "Choosing how tools run"),
    (Step::Project, "First project", "Adding a repo"),
    (Step::Machines, "Other machines", "Adding one, if you want"),
];

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let (w, h) = window;
    let ob = &s.onboarding;
    let opened = matches!(ob.step, Step::Welcome | Step::Done);
    let panel_w = if opened { wide(w) } else { PANEL };
    let body = match ob.step {
        // Roles (O2): connecting to a commander is step 02, in the welcome's frame.
        Step::Welcome if s.machines.connect.is_some() => connect_step(s, th, w - panel_w),
        Step::Welcome => welcome(s, th, w - panel_w),
        step => stepped(s, th, step, w - panel_w),
    };
    row()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(th.base)
        .child(panel(s, th, panel_w, (w, h)))
        .child(
            col()
                .key("onboarding-main")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .child(row().window_drag().w_full().h(size::BAR))
                .child(body),
        )
        .children(ftll_design::window::stand_ins())
        // Fleet UI: "Connect to a commander" opens over the Commander step.
        .child(crate::machines::dialogs::view(s, th))
}

/// The illustration is cached at its source size and clipped by the moving panel.
fn panel(s: &State, th: &Theme, panel_w: f32, (w, h): (f32, f32)) -> El {
    let ob = &s.onboarding;
    let cover = matches!(ob.step, Step::Welcome | Step::Done);
    let inner = if cover {
        mark_over(th, h, ob.step == Step::Done)
    } else {
        ledger(s, th)
    };
    col()
        .key("onboarding-panel")
        .w(panel_w)
        .h_full()
        .clip_rounded(0.0)
        .fill(th.panel)
        .border_sides(glass::RIGHT, th.line)
        .motion(motion::GLIDE)
        .children(cover.then(|| {
            let approach = ob.step == Step::Welcome && ob.plot != super::Plot::Tracking && !th.reduced_motion;
            let plate = station::cover(th, wide(w), h, approach);
            if approach {
                plate.on_mount(|s: &mut State, tx: &mut Tx| {
                    s.onboarding.plot = super::Plot::Mounted;
                    tx.live_only();
                    tx.request_poll();
                })
            } else {
                plate
            }
        }))
        // The cover and the step list have different children ahead of the
        // drag strip. Keep its identity while the panel changes width.
        .child(
            row()
                .key("onboarding-panel-drag")
                .window_drag()
                .w_full()
                .h(size::BAR)
                .motion(motion::GLIDE),
        )
        .child(inner)
}

/// The mark resolves once. The last step shows it settled.
fn mark_over(th: &Theme, h: f32, settled: bool) -> El {
    let px = ftll_mark::BAND;
    let (mw, mh) = ftll_mark::size(px);
    let reveal = if settled { 0.0 } else { motion::MARK_REVEAL };
    // Keep the mark level with the foot hint across the window.
    let top = h - FOOT_CENTRE - mh / 2.0 - size::BAR;
    col().key("onboarding-signature").w_full().grow(1.0).child(
        dither::slot(th, SLOT_MARK, dither::Spec::mark(th, px, reveal))
            .key("onboarding-mark")
            .role("img")
            .label("FTLL")
            // Room around the mark keeps its loose dither and its wake whole; the shader sets the
            // mark at the slot's left.
            .absolute(space::X10, top - space::X5)
            .size(mw + 2.0 * space::X5, mh + 2.0 * space::X5),
    )
}

// Setup facts are persisted and shared. Keep their wire representation stable.
fn fact_text(th: &Theme, fact: &str) -> String {
    if th.language == crate::theme::Language::English {
        return fact.to_owned();
    }
    for (suffix, translated) in [
        (" is the commander", " es el coordinador"),
        (" is ready", " está listo"),
        (" is the first project", " es el primer proyecto"),
        (" joined", " se ha unido"),
        (" is connected", " está conectado"),
        (" are connected", " están conectados"),
    ] {
        if let Some(name) = fact.strip_suffix(suffix) {
            return format!("{name}{translated}");
        }
    }
    if let Some(name) = fact
        .strip_prefix("Only ")
        .and_then(|v| v.strip_suffix(", for now"))
    {
        return format!("Solo {name} por ahora");
    }
    if let Some((count, name)) = fact.strip_prefix("Brought ").and_then(|s| s.split_once(" from "))
        && let Some((n, _)) = count.split_once(' ')
    {
        return format!("Importación de {n} elementos de {name}");
    }
    match fact {
        "No project yet"
        | "No account yet"
        | "The agent check passed"
        | "Nothing brought over"
        | "Tools: not set up"
        | "Tools stay per machine"
        | "Executor holds your tools" => crate::i18n::spanish(fact).unwrap_or(fact).to_owned(),
        _ => fact.to_owned(),
    }
}

fn counted(th: &Theme, n: usize, noun: &'static str) -> String {
    if th.language == crate::theme::Language::English {
        return count(n, noun);
    }
    count(n, th.tr(noun))
}

/// The ledger: the wordmark, then one row per step: settled ones with their fact, the current one
/// lit, the rest their name alone. At the foot, how to leave and come back.
fn ledger(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    let lines = ledger_lines();
    let at = lines.iter().position(|(step, _)| match step {
        None => false,
        Some(step) => *step == ob.step,
    });
    let rows = lines.into_iter().enumerate().map(|(i, (step, name))| {
        let fact = match step {
            Some(step) => ob.fact(step),
            None => None,
        };
        let current = Some(i) == at;
        // Setup reports what it found under the step name. Only an outcome
        // earns a mark. The moving highlight already locates the current step.
        let (outcome, second) = if current {
            let problem = !ob.running() && (ob.error.is_some() || failed(s));
            (problem.then_some(Status::Failed), Some(lit_line(s)))
        } else {
            (fact.map(|_| Status::Done), fact.map(|value| fact_text(th, value)))
        };
        let name_ink = if current || fact.is_some() {
            th.ink
        } else {
            th.ink3
        };
        let r = row()
            .key(format!("ledger-{}", i + 1))
            .w_full()
            .min_h(size::THREAD_TWO)
            .px(space::X3)
            .py(space::X1 + 2.0)
            .gap(space::X3)
            .center_y()
            .radius(radius::CONTROL)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(
                        text::line(th, th.tr(name), if current { text::UI_STRONG } else { text::UI })
                            .color(name_ink),
                    )
                    // Retire the progress label before showing the outcome.
                    .children(second.map(|t| {
                        let key = format!("ledger-{}-second.{t}", i + 1);
                        let line =
                            text::clipped(th, t, text::UI).color(if current { th.ink2 } else { th.ink3 });
                        motion::words(th, line.key(key))
                    })),
            )
            .children(outcome.map(|status| parts::mark(th, status)));
        // Motion (A1): the lit row is one shape that moves down the ledger as the steps go.
        if current {
            r.child(
                el().key("ledger-lit")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(radius::CONTROL)
                    .fill(th.select)
                    .paint_order(-1)
                    .matched("ledger-lit")
                    .matched_in_place()
                    .matched_motion(motion::GLIDE),
            )
        } else {
            r
        }
    });
    theme::sheet(
        th,
        col()
            .key("onboarding-steps")
            .w_full()
            .grow(1.0)
            .px(space::X3)
            .child(
                station::masthead(th, true)
                    .clip_rounded(radius::CONTROL)
                    .mb(space::X3),
            )
            .child(
                col()
                    .key("ledger")
                    .w_full()
                    .padding(space::X1)
                    .gap(space::X1)
                    .children(rows),
            )
            .child(el().grow(1.0))
            .child(
                row()
                    .w_full()
                    .px(space::X3)
                    .pb(space::X5)
                    .gap(space::X2)
                    .center_y()
                    .child(
                        Button::new(th.tr("Set up later"))
                            .tone(Tone::Quiet)
                            .build(th)
                            .key("onboarding-leave")
                            .on_press(|s: &mut State| s.onboarding_leave()),
                    )
                    .child(el().grow(1.0))
                    .child(
                        text::line(th, format!("FTLL {}", env!("CARGO_PKG_VERSION")), text::FIGURE)
                            .color(th.ink3),
                    ),
            ),
    )
}

/// The ledger's account line, between the agent and the setup (BYOK, K1): the protocol's steps
/// have no account step, so its line has none.
const ACCOUNT_LINE: &str = "Accounts";

/// The ledger's lines, the account line after the agent's: each line's step, if it has one.
fn ledger_lines() -> Vec<(Option<Step>, &'static str)> {
    let mut out = Vec::new();
    for (step, name, _) in LINES {
        out.push((Some(step), name));
        if step == Step::Agent {
            out.push((Some(Step::Accounts), ACCOUNT_LINE));
        }
    }
    out
}

/// What the current ledger line says while its step runs.
fn running_words(ob: &super::Onboarding) -> &'static str {
    match ob.step {
        Step::Agent if ob.fixing.busy() => "Fixing OpenCode",
        Step::Agent => "Checking OpenCode",
        Step::Import if ob.applying.busy() => "Copying into a loadout",
        Step::Import => "Reading this Mac's setups",
        Step::Tools => "Installing Executor",
        Step::Project => "Cloning the repo",
        Step::Machines => "Making a pairing link",
        _ => "Working",
    }
}

/// What the ledger's lit line says: the step's state now, as its page shows it. "Checking
/// OpenCode" while the check runs, then "OpenCode 2.4.6 is ready" or what failed.
pub fn lit_line(s: &State) -> String {
    let ob = &s.onboarding;
    if ob.running() {
        return s.tr(running_words(ob)).into();
    }
    if let Some(error) = &ob.error {
        return error.clone();
    }
    let mut th = Theme::new(true);
    th.language = s.language();
    if ob.connect() {
        return connect_line(s);
    }
    match ob.step {
        Step::Commander if ob.join => s.tr("Connecting to another commander").into(),
        Step::Commander => s.tr("Choosing the commander").into(),
        // The page's title says the check's outcome: ready, or what needs fixing.
        Step::Agent => agent(s, &th).1,
        Step::Import => match (&ob.scan, &ob.imported) {
            (_, Some(imported)) => localized!(
                s,
                "Brought {}",
                "Se importó {}",
                counted(&th, imported.items.len(), "item")
            ),
            (Some(scan), None) if scan.found.is_empty() => s.tr("Nothing to bring over").into(),
            (Some(scan), None) => {
                localized!(
                    s,
                    "Found {}",
                    "Se encontró {}",
                    counted(&th, scan.found.len(), "thing")
                )
            }
            (None, None) => s.tr("Choosing what to bring").into(),
        },
        Step::Tools if executor_running(ob.executor.as_ref()) => s.tr("Executor is running").into(),
        Step::Tools => s.tr("Choosing how tools run").into(),
        Step::Project => match super::chosen_project(s) {
            Some(project) => localized!(s, "{} is chosen", "Selección: {}", project.name),
            None => s.tr("Adding a repo").into(),
        },
        Step::Machines if ob.waiting_for_machine() => s.tr("Waiting for a machine to join").into(),
        Step::Machines => ob
            .fact(Step::Machines)
            .unwrap_or(s.tr("Adding one, if you want"))
            .into(),
        _ => String::new(),
    }
}

/// Whether the step shows a failure the user has to act on.
fn failed(s: &State) -> bool {
    let ob = &s.onboarding;
    ob.step == Step::Agent && ob.report.as_ref().is_some_and(|r| !r.passed())
}

/// Roles (O2): what the highlighted role runs and keeps on this Mac, row by row, so the choice
/// says what it changes before anything does.
fn specification(s: &State, th: &Theme) -> El {
    let entry = |label: String, value: El| {
        row()
            .w_full()
            .center_y()
            .gap(space::X3)
            .min_h(size::CONTROL)
            .border_sides(glass::BOTTOM, th.line)
            .child(text::caption(th, label))
            .child(el().grow(1.))
            .child(value.shrink())
    };
    let plain = |v: String| text::clipped(th, v, text::UI).color(th.ink);
    let code = |v: String| text::clipped(th, v, text::CODE).color(th.ink);
    let rows: Vec<(String, El)> = match s.role_pick() {
        MacRole::Client => vec![
            (
                localized!(th, "Runs", "Ejecuta"),
                plain(localized!(th, "This app only", "Solo esta app")),
            ),
            (
                th.tr("Keeps").into(),
                plain(localized!(
                    th,
                    "A pairing in the keychain",
                    "Un emparejamiento en el llavero"
                )),
            ),
            (
                th.tr("Listens on").into(),
                plain(localized!(th, "Nothing", "Nada")),
            ),
            (
                localized!(th, "Threads run on", "Los hilos se ejecutan en"),
                plain(localized!(
                    th,
                    "Your commander's machines",
                    "Los equipos de tu coordinador"
                )),
            ),
        ],
        MacRole::Commander => vec![
            (localized!(th, "Runs", "Ejecuta"), code("ftll up".into())),
            (th.tr("Keeps").into(), code(s.onboarding.folder().to_owned())),
            (
                th.tr("Listens on").into(),
                plain(localized!(
                    th,
                    "This Mac only, until you add a machine",
                    "Solo este Mac, hasta que añadas un equipo"
                )),
            ),
            (
                localized!(th, "Threads run on", "Los hilos se ejecutan en"),
                plain(localized!(
                    th,
                    "This Mac, with OpenCode",
                    "Este Mac, con OpenCode"
                )),
            ),
        ],
    };
    col()
        .key("welcome-spec")
        .w_full()
        .border_sides(glass::TOP, th.line_strong)
        .children(rows.into_iter().map(|(label, value)| entry(label, value)))
}

/// Roles (O2): one role as an engineered key: its number cap, what it is, and the check on the
/// one highlighted.
fn role_key(th: &Theme, role: MacRole, chosen: bool, title: String, detail: String) -> El {
    let (key, cap) = match role {
        MacRole::Client => ("role-client", "1"),
        MacRole::Commander => ("role-commander", "2"),
    };
    let r = row()
        .key(key)
        .role("radio")
        .label(title.clone())
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .gap(space::X4)
        .center_y()
        .radius(radius::CARD)
        .border(1.0, if chosen { th.line_strong } else { th.line })
        .motion(motion::SNAP)
        .child(parts::key_cap(th, Keys::Text(cap)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text::line(th, title, text::READ_STRONG).color(th.ink))
                .child(prose(th, &detail, text::UI, th.ink2)),
        );
    let r = if chosen {
        glass::lit(th, r).child(parts::glyph(parts::Glyph::Check, th.ink))
    } else {
        motion::hover(r.hit(), th.hover).child(el().size(size::GLYPH, size::GLYPH))
    };
    r.on_press(move |s: &mut State| s.pick_role(role))
}

/// The welcome's action for the highlighted role.
fn role_action(s: &State) -> String {
    if s.onboarding.starting.is_some() {
        return localized!(s, "Starting FTLL", "Iniciando FTLL");
    }
    match s.role_pick() {
        MacRole::Client => localized!(s, "Connect to my commander", "Conectar a mi coordinador"),
        MacRole::Commander => localized!(s, "Start the commander", "Iniciar el coordinador"),
    }
}

/// The first screen asks what this Mac is for, and nothing runs on it until that is answered.
fn welcome(s: &State, th: &Theme, room: f32) -> El {
    let pad = ((room - size::GREETING) * 0.5).max(space::X8);
    let ob = &s.onboarding;
    let pick = s.role_pick();
    let keys = col()
        .key("welcome-roles")
        .role("radiogroup")
        .w_full()
        .gap(space::X3)
        .child(role_key(
            th,
            MacRole::Client,
            pick == MacRole::Client,
            localized!(th, "Connect to my commander", "Conectar a mi coordinador"),
            localized!(
                th,
                "Use the commander you run on another machine.",
                "Usa el coordinador que tienes en otro equipo."
            ),
        ))
        .child(role_key(
            th,
            MacRole::Commander,
            pick == MacRole::Commander,
            localized!(th, "This Mac is the commander", "Este Mac es el coordinador"),
            localized!(
                th,
                "It keeps your projects and threads, and runs them.",
                "Guarda tus proyectos e hilos, y los ejecuta."
            ),
        ));
    let busy = ob.starting.is_some();
    let label = role_action(s);
    let words = format!("onboarding-continue.{label}");
    let action = Button::new(label)
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .large()
        .look(if busy { Look::Disabled } else { Look::Rest })
        .build(th)
        .key("onboarding-continue")
        .on_press(|s: &mut State| s.onboarding_continue());
    // Motion (A1): the role picked names the action ("Connect", "Start the commander"): it
    // changes as words.
    let action = motion::words(th, row().key(words).child(action));
    // Roles (O2): a start that takes long says why, once the first tries are past.
    let trouble = ob
        .starting
        .filter(|since| ob.now - since > START_PATIENCE)
        .and(ob.trouble.clone());
    let copy = col()
        .key("welcome")
        .w_full()
        .max_w(size::GREETING)
        .gap(space::X5)
        .child(
            text::para(
                th,
                localized!(th, "Your agents,\none console.", "Tus agentes,\nuna consola."),
                text::HERO,
            )
            .color(th.ink),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "What is this Mac for? Nothing starts on it until you choose.",
                    "¿Para qué es este Mac? Nada se inicia en él hasta que elijas."
                ),
                text::READ,
            )
            .color(th.ink2),
        )
        .child(keys)
        .child(specification(s, th))
        .children(ob.starting.map(|since| {
            running_track(
                s,
                th,
                &localized!(th, "Starting FTLL on this Mac", "Iniciando FTLL en este Mac"),
                since,
            )
        }))
        .children(trouble.map(|t| text::para(th, t, text::UI).color(th.ink2).key("welcome-trouble")))
        .children(ob.error.clone().map(|e| {
            row()
                .key("onboarding-error")
                .w_full()
                .gap(space::X3)
                .child(el().pt(space::X1).child(parts::mark(th, Status::Failed)))
                .child(text::para(th, e, text::READ).color(th.ink).grow(1.0).shrink())
        }))
        .child(row().pt(space::X2).gap(space::X3).center_y().child(action));
    col()
        .w_full()
        .grow(1.0)
        .px(pad)
        .child(
            row()
                .key("welcome-index")
                .w_full()
                .h(size::BAR)
                .center_y()
                .border_sides(glass::BOTTOM, th.line_strong)
                .gap(space::X3)
                .child(text::caption(th, "01").color(th.ink))
                .child(text::caption(th, localized!(th, "Setup", "Configuración")))
                .child(el().grow(1.))
                .child(text::caption(th, format!("FTLL  v{}", env!("CARGO_PKG_VERSION")))),
        )
        .child(el().grow(1.0).min_h(space::X6))
        .child(motion::stage_in(copy, 0.0))
        .child(el().grow(1.0))
        .child(foot_hint(th).pt(space::X6))
}

/// Roles (O2): "Connect to my commander": the commanders on this network, the link, or an ask
/// under way, beside the cover, as the welcome's next page.
fn connect_step(s: &State, th: &Theme, room: f32) -> El {
    let pad = ((room - size::GREETING) * 0.5).max(space::X8);
    let body = crate::machines::dialogs::connect_body(s, th).unwrap_or_default();
    col()
        .w_full()
        .grow(1.0)
        .px(pad)
        .child(
            row()
                .key("connect-index")
                .w_full()
                .h(size::BAR)
                .center_y()
                .border_sides(glass::BOTTOM, th.line_strong)
                .gap(space::X3)
                .child(text::caption(th, "02").color(th.ink))
                .child(text::caption(th, localized!(th, "Connect", "Conectar")))
                .child(el().grow(1.))
                .child(text::caption(th, format!("FTLL  v{}", env!("CARGO_PKG_VERSION")))),
        )
        .child(el().grow(1.0).min_h(space::X6))
        .child(motion::stage_in(
            col()
                .key("connect-step")
                .w_full()
                .max_w(size::GREETING)
                .gap(space::X5)
                .children(body),
            0.0,
        ))
        .child(el().grow(1.0))
        .child(foot_hint(th).pt(space::X6))
}

/// Seconds a start may take before the welcome says what the link last heard.
const START_PATIENCE: f64 = 8.0;

/// The welcome's foot: how to come back here later.
fn foot_hint(th: &Theme) -> El {
    row()
        .pb(FOOT_CENTRE - size::KEY_CAP / 2.)
        .gap(space::X2)
        .center_y()
        .child(parts::key_cap(th, Keys::Text("⌘,")))
        .child(text::line(th, th.tr("You can repeat setup in Settings."), text::UI).color(th.ink3))
}

/// The step's side padding: generous, and less in a narrow window.
fn side_pad(room: f32) -> f32 {
    ((room - COLUMN) / 2.0).clamp(space::X8, space::X12 + space::X4)
}

/// A step: its words, what it shows, its foot.
fn stepped(s: &State, th: &Theme, step: Step, room: f32) -> El {
    // The ledger's lit line names the step, so the page starts at its title.
    let (_label, title, lead, content, primary) = match step {
        Step::Accounts => connect(s, th),
        Step::Commander => commander(s, th),
        Step::Agent => agent(s, th),
        Step::Import => import(s, th),
        Step::Tools => tools(s, th),
        Step::Project => project(s, th),
        Step::Machines => machines(s, th),
        _ => done(s, th),
    };
    let ob = &s.onboarding;
    let error = ob.error.as_ref().map(|e| {
        row()
            .key("onboarding-error")
            .w_full()
            .gap(space::X3)
            .child(el().pt(space::X1).child(parts::mark(th, Status::Failed)))
            .child(
                text::para(th, e.clone(), text::READ)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
    });
    let page = col()
        .key(if s.onboarding.connect() {
            "step-Connect".to_owned()
        } else {
            format!("step-{step:?}")
        })
        .w_full()
        .max_w(COLUMN)
        .gap(space::X6)
        .child(
            col()
                .w_full()
                .gap(space::X3)
                .child(
                    text::para(th, title, text::DISPLAY)
                        .color(th.ink)
                        .key("step-title"),
                )
                .children((!lead.is_empty()).then(|| text::para(th, lead, text::READ).color(th.ink2))),
        )
        .child(content)
        .children(error);
    let pad = side_pad(room);
    col()
        .w_full()
        .grow(1.0)
        .h(0.0)
        .child(
            col()
                .key("step-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .px(pad)
                        .pt(space::X12 + space::X4)
                        .pb(space::X10)
                        .child(motion::stage_in(page, 0.0)),
                ),
        )
        // The foot stays where it is on every step, whatever scrolls above it.
        .child(
            col()
                .w_full()
                .px(pad)
                .py(space::X5)
                .border_sides(glass::TOP, th.line)
                .child(row().w_full().max_w(COLUMN).child(foot(s, th, primary))),
        )
}

/// The words on the step's filled button, as the view draws them.
pub fn primary_action(s: &State) -> Option<String> {
    let mut th = Theme::new(true);
    th.language = s.language();
    let page = match s.onboarding.step {
        Step::Accounts => connect(s, &th),
        Step::Welcome => return Some(role_action(s)),
        Step::Commander => commander(s, &th),
        Step::Agent => agent(s, &th),
        Step::Import => import(s, &th),
        Step::Tools => tools(s, &th),
        Step::Project => project(s, &th),
        Step::Machines => machines(s, &th),
        Step::Done => done(s, &th),
    };
    page.4.map(|(label, _)| label)
}

/// The foot row: the one filled action, Back, and Skip where it is safe.
fn foot(s: &State, th: &Theme, primary: Option<(String, bool)>) -> El {
    let ob = &s.onboarding;
    let busy = ob.running();
    let mut r = row().key("onboarding-foot").w_full().gap(space::X3).center_y();
    if let Some((label, enabled)) = primary {
        // While something runs the action waits, its words still saying what it will do.
        let look = if busy {
            Look::Disabled
        } else if enabled {
            Look::Rest
        } else {
            Look::Disabled
        };
        // Motion (A1): the action says what the step does next ("Continue", "Paste a link",
        // "Open ftll"); when that changes, its words change: the old clear, the new land readable.
        let words = format!("onboarding-continue.{label}");
        r = r.child(motion::words(
            th,
            row().key(words).child(
                Button::new(label)
                    .tone(Tone::Primary)
                    .keys(Keys::Return)
                    .large()
                    .look(look)
                    .build(th)
                    .key("onboarding-continue")
                    .on_press(|s: &mut State| s.onboarding_continue()),
            ),
        ));
    }
    r = r.child(
        Button::new(th.tr("Back"))
            .tone(Tone::Quiet)
            .keys(Keys::Text("esc"))
            .large()
            .look(if busy { Look::Disabled } else { Look::Rest })
            .build(th)
            .key("onboarding-back")
            .on_press(|s: &mut State| s.onboarding_back()),
    );
    r = r.child(el().grow(1.0));
    if ob.skippable() {
        r = r.child(
            Button::new(th.tr("Skip for now"))
                .tone(Tone::Quiet)
                .keys(Keys::Text("⌘."))
                .look(if busy { Look::Disabled } else { Look::Rest })
                .build(th)
                .key("onboarding-skip")
                .on_press(|s: &mut State| s.onboarding_skip()),
        );
    }
    r
}

type Page = (&'static str, String, String, El, Option<(String, bool)>);

/// Facts as a table: a hairline above it and under every row, the name in `ink3`, the value in
/// `ink`.
fn facts<N: AsRef<str>>(th: &Theme, key: &str, rows: Vec<(N, El)>) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .border_sides(glass::TOP, th.line)
        .children(rows.into_iter().map(|(name, value)| {
            row()
                .w_full()
                .min_h(size::THREAD)
                .py(space::X2)
                .gap(space::X4)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(text::line(th, name.as_ref(), text::UI).color(th.ink3).w(132.0))
                .child(value.grow(1.0).shrink().min_w(0.0))
        }))
}

/// Running text in which `` `code` `` is set in mono: commands and paths the user may type.
pub(crate) fn prose(th: &Theme, s: &str, style: rune::TextStyle, c: rune::Color) -> El {
    let mut content = String::with_capacity(s.len());
    let mut spans = Vec::new();
    for (i, part) in s.split('`').enumerate() {
        let start = content.len();
        content.push_str(part);
        if i % 2 == 1 && !part.is_empty() {
            spans.push(rune::Span::new(start, content.len()).mono().color(th.ink));
        }
    }
    rune::rich(content, spans).font(th.text(style)).color(c)
}

fn value(th: &Theme, s: impl Into<String>) -> El {
    text::para(th, s, text::UI).color(th.ink)
}

fn mono(th: &Theme, s: impl Into<String>) -> El {
    text::para(th, s, text::CODE).color(th.ink)
}

fn commander(s: &State, th: &Theme) -> Page {
    let name = machine(s);
    let join = s.onboarding.join;
    let options = col()
        .key("commander-options")
        .role("radiogroup")
        .w_full()
        .gap(space::X3)
        .child(
            option(
                th,
                "commander-this",
                !join,
                &localized!(th, "{name} is the commander", "{name} es el coordinador"),
                &localized!(
                    th,
                    "Everything stays in {} on this Mac. Other machines you add run threads for it.",
                    "Todo se guarda en {} en este Mac. Los equipos que añadas ejecutarán hilos para él.",
                    s.onboarding.folder()
                ),
            )
            .on_press(|s: &mut State| s.onboarding.join = false),
        )
        .child(
            option(
                th,
                "commander-join",
                join,
                th.tr("Connect to a commander you already run"),
                th.tr("Paste the link its Machines screen or `ftll pair` gives, and compare the six words."),
            )
            .on_press(|s: &mut State| s.onboarding.join = true),
        );
    let content = if join {
        options
    } else {
        col().w_full().gap(space::X6).child(options).child(facts(
            th,
            "commander-facts",
            vec![
                (
                    th.tr("Keeps"),
                    value(
                        th,
                        th.tr("Projects, threads, loadouts and the keys to your tools"),
                    ),
                ),
                (th.tr("Stored in"), mono(th, s.onboarding.folder())),
                (
                    th.tr("Listens on"),
                    value(th, th.tr("This Mac only, until you add a machine")),
                ),
            ],
        ))
    };
    let action = if join {
        th.tr("Paste a link")
    } else {
        th.tr("Continue")
    };
    (
        th.tr("The commander"),
        localized!(th, "Make {name} the commander", "Usar {name} como coordinador"),
        th.tr("The commander holds your projects, threads and keys. Every other machine you add runs threads for it.").into(),
        content,
        Some((action.into(), true)),
    )
}

/// A row of a check: its mark, its sentence, and under a failure the one next step.
fn check_row(th: &Theme, check: &Check) -> El {
    let mark = match check.verdict {
        Verdict::Ok => parts::mark(th, Status::Done),
        Verdict::Note => theme::icon::info(th.ink2).label(th.tr("Information")),
        Verdict::Fail => parts::mark(th, Status::Failed),
    };
    row()
        .key(format!("check-{}", check.id))
        .w_full()
        .py(space::X3)
        .gap(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .child(el().w(size::MARK).pt(space::X1).child(mark))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(prose(th, &check.sentence, text::READ, th.ink))
                .children(check.next.as_ref().map(|next| prose(th, next, text::UI, th.ink3))),
        )
}

/// Work whose length nobody knows: the thinking strip walking at 12 fps, a line on what runs,
/// and the seconds it has taken. A bar would have to make up how far along it is.
fn running_track(s: &State, th: &Theme, what: &str, since: f64) -> El {
    row()
        .key("onboarding-progress")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(parts::running(th, SLOT_PROGRESS, s.appearance.pacer.tick(), what))
        .child(el().grow(1.0))
        .child(seconds(s, th, since))
}

/// The seconds a command has taken, in a box as wide as three digits, so a new digit never moves
/// anything. It changes only on the live dither's steps, when the view is drawn anyway.
fn seconds(s: &State, th: &Theme, since: f64) -> El {
    let secs = (s.onboarding.now - since).max(0.0) as u64;
    row()
        .w(SECONDS_W)
        .justify_end()
        .child(text::line(th, format!("{} s", figures(secs.min(999), 3)), text::FIGURE).color(th.ink3))
}

/// `n` right-aligned in `width` digits with figure spaces, which tabular figures set as wide as a
/// digit: a count that grows a digit keeps its width.
fn figures(n: u64, width: usize) -> String {
    let digits = n.to_string();
    let pad = width.saturating_sub(digits.len());
    format!("{}{digits}", "\u{2007}".repeat(pad))
}

/// Work with known stages: the dithered progress track at the stage reached, its leading edge
/// live, then what runs and the seconds it has taken.
fn staged_track(s: &State, th: &Theme, what: &str, since: f64, value: f32) -> El {
    col()
        .key("onboarding-progress")
        .w_full()
        .gap(space::X2)
        .child(parts::progress(
            th,
            SLOT_PROGRESS,
            value,
            !th.reduced_motion,
            s.appearance.pacer.tick(),
        ))
        .child(
            row()
                .w_full()
                .center_y()
                .child(text::line(th, what, text::FIGURE).color(th.ink2))
                .child(el().grow(1.0))
                .child(seconds(s, th, since)),
        )
}

/// What a fix is called on its button: the check's next step, which names the version.
fn fix_name(th: &Theme, fix: Fix, check: Option<&Check>) -> String {
    match (fix, check.and_then(|c| c.next.as_deref())) {
        (Fix::InstallOpenCode, Some(next)) => next.trim_end_matches('.').to_owned(),
        (Fix::InstallOpenCode, None) => th.tr("Install OpenCode").into(),
        (Fix::RestartOpenCode, _) => th.tr("Start OpenCode again").into(),
    }
}

fn agent(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let lead = localized!(
        th,
        "FTLL runs OpenCode, a coding agent, on {name}. This checks it is there, the right version, and answering.",
        "FTLL ejecuta el agente de programación OpenCode en {name}. Se comprobará que esté instalado, que tenga la versión adecuada y que responda."
    );
    let (title, content, primary) = if ob.fixing.busy() {
        let failure = ob.report.as_ref().and_then(|r| r.first_failure());
        let what = ob.fix.map(|f| fix_name(th, f, failure)).unwrap_or_default();
        (
            localized!(th, "{what} on {name}", "{what} en {name}"),
            running_track(s, th, &what, ob.fixing.since),
            Some((th.tr("Continue when it finishes").to_owned(), false)),
        )
    } else if ob.doctor.busy() || ob.report.is_none() {
        (
            localized!(
                th,
                "Checking OpenCode on {name}",
                "Verificando OpenCode en {name}"
            ),
            running_track(s, th, th.tr("Running the agent check"), ob.doctor.since),
            Some((th.tr("Continue").to_owned(), false)),
        )
    } else {
        let report = ob.report.as_ref().expect("checked above");
        // Keyed by outcome, so a script can wait for the check to pass.
        let rows = col()
            .key(if report.passed() { "checks-ok" } else { "checks" })
            .w_full()
            .border_sides(glass::TOP, th.line)
            .children(report.checks.iter().map(|c| check_row(th, c)));
        match report.first_failure() {
            None => (
                localized!(
                    th,
                    "{} is ready",
                    "{} está listo",
                    report.harness.clone().unwrap_or_else(|| "OpenCode".into())
                ),
                rows,
                Some((th.tr("Continue").to_owned(), true)),
            ),
            Some(failure) => {
                let action = match failure.fix {
                    Some(fix) => fix_name(th, fix, Some(failure)),
                    None => th.tr("Check again").to_owned(),
                };
                let title = match failure.id.as_str() {
                    "opencode" => th.tr("OpenCode needs installing").to_owned(),
                    "server" => th.tr("OpenCode isn't answering").to_owned(),
                    "data" => localized!(
                        th,
                        "FTLL can't write on {name}",
                        "FTLL no puede escribir en {name}"
                    ),
                    _ => th.tr("The agent check failed").to_owned(),
                };
                (title, rows, Some((action, true)))
            }
        }
    };
    (
        th.tr("The agent"),
        title,
        lead,
        motion::words(th, content),
        primary,
    )
}

/// One found item: kept or not, what it is, where from, and any secret it names.
fn found_row(s: &State, th: &Theme, found: &Found) -> El {
    let ob = &s.onboarding;
    let kept = ob.kept.contains(&found.item);
    let locked = ob.applying.busy() || ob.imported.is_some();
    let item = found.item.clone();
    let check = el()
        .size(16.0, 16.0)
        .radius(radius::CHIP)
        .center()
        .border(1.0, if kept { th.ink } else { th.line_strong })
        .fill(if kept { th.ink } else { rune::Color::TRANSPARENT })
        .children(kept.then(|| parts::glyph(parts::Glyph::Check, th.base)));
    let secrets = (!found.secrets.is_empty()).then(|| {
        let names: Vec<&str> = found.secrets.iter().map(|x| x.name.as_str()).collect();
        let missing = found.secrets.iter().any(|x| !x.has_value);
        row().gap(space::X2).center_y().child(
            text::para(
                th,
                localized!(
                    th,
                    "Looks like a secret: {}. {}",
                    "Parece un secreto: {}. {}",
                    names.join(", "),
                    if missing {
                        th.tr("Some have no value here; set them later in Settings.")
                    } else {
                        th.tr("Stored encrypted on the commander, never shown.")
                    }
                ),
                text::UI,
            )
            .color(th.ink3)
            .grow(1.0)
            .shrink(),
        )
    });
    let r = row()
        .key(format!("found-{}", found.item))
        .role("checkbox")
        .label(found.item.clone())
        .w_full()
        .py(space::X2 + 2.0)
        .px(space::X2)
        .gap(space::X3)
        .radius(radius::CONTROL)
        .child(el().pt(2.0).child(check))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(space::X3)
                        .center_y()
                        .child(text::line(th, found.item.clone(), text::CODE).color(th.ink))
                        .child(el().grow(1.0))
                        .child(
                            text::clipped(th, found.from.clone(), text::FIGURE)
                                .color(th.ink3)
                                .shrink(),
                        ),
                )
                .child(text::para(th, found.detail.clone(), text::UI).color(th.ink2))
                .children(secrets),
        );
    if locked {
        r
    } else {
        motion::hover(r.hit(), th.hover).on_press(move |s: &mut State| s.toggle_kept(&item))
    }
}

fn import(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let label = th.tr("Your setup");
    let lead = localized!(
        th,
        "FTLL can copy the skills, MCP servers and rules from Claude Code, OpenCode, Codex and Cursor on {name} into a loadout every machine gets. Nothing is copied until you say so.",
        "FTLL puede copiar las habilidades, los servidores MCP y las reglas de Claude Code, OpenCode, Codex y Cursor de {name} a un perfil común para todos tus equipos. Tú decides qué copiar."
    );
    let Some(scan) = &ob.scan else {
        let content = if ob.scanning.busy() {
            running_track(
                s,
                th,
                th.tr("Reading Claude Code, OpenCode, Codex and Cursor"),
                ob.scanning.since,
            )
        } else {
            col()
        };
        return (
            label,
            th.tr("Bring your setup").into(),
            lead,
            content,
            Some((th.tr("Continue").into(), false)),
        );
    };
    if scan.found.is_empty() {
        let content = text::para(
            th,
            localized!(
                th,
                "There is no Claude Code, OpenCode, Codex or Cursor setup on {name} to copy.",
                "No hay ajustes de Claude Code, OpenCode, Codex ni Cursor para copiar en {name}."
            ),
            text::READ,
        )
        .color(th.ink);
        return (
            label,
            th.tr("Nothing to bring over").into(),
            String::new(),
            content,
            Some((th.tr("Continue").into(), true)),
        );
    }
    if let Some(imported) = &ob.imported {
        let mut lines = vec![localized!(
            th,
            "Copied {} into the loadout {}, which every machine now gets.",
            "Se copió {} al perfil {} que recibirán todos los equipos.",
            counted(th, imported.items.len(), "item"),
            imported.loadout
        )];
        if !imported.stored.is_empty() {
            lines.push(localized!(
                th,
                "{} stored encrypted on the commander.",
                "{} guardados con cifrado en el coordinador.",
                counted(th, imported.stored.len(), "secret")
            ));
        }
        if !imported.unset.is_empty() {
            lines.push(localized!(
                th,
                "{} {} no value here yet: set them in Settings.",
                "{} {} valor todavía. Asígnalo en Ajustes.",
                imported.unset.join(", "),
                if imported.unset.len() == 1 { "has" } else { "have" }
            ));
        }
        let content = col()
            .key("imported")
            .w_full()
            .gap(space::X2)
            .children(lines.into_iter().map(|l| {
                row()
                    .gap(space::X3)
                    .child(el().pt(space::X1).child(parts::mark(th, Status::Done)))
                    .child(text::para(th, l, text::READ).color(th.ink).grow(1.0).shrink())
            }));
        return (
            label,
            th.tr("Your setup is here").into(),
            String::new(),
            content,
            Some((th.tr("Continue").into(), true)),
        );
    }
    let sources: Vec<&str> = {
        let mut seen = Vec::new();
        for f in &scan.found {
            if !seen.contains(&f.source.name()) {
                seen.push(f.source.name());
            }
        }
        seen
    };
    let locked = ob.applying.busy() || ob.imported.is_some();
    // Dogfood follow-ups (F3): all or none at once, and each tool's group on its own.
    let everything = (!locked).then(|| {
        row()
            .key("found-all")
            .w_full()
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .child(
                text::line(
                    th,
                    localized!(
                        th,
                        "{} of {} chosen",
                        "{} de {} seleccionados",
                        ob.kept.len(),
                        scan.found.len()
                    ),
                    text::UI,
                )
                .color(th.ink3),
            )
            .child(el().grow(1.0))
            .child(
                theme::button(th, "found-select-all", th.tr("Select all"), Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(true)),
            )
            .child(
                theme::button(th, "found-select-none", th.tr("Select none"), Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(false)),
            )
    });
    let mut list = col().key("found").w_full().gap(space::X1).children(everything);
    for source in &sources {
        let group: Vec<&Found> = scan.found.iter().filter(|f| f.source.name() == *source).collect();
        let kept = group.iter().filter(|f| ob.kept.contains(&f.item)).count();
        let toggle = (!locked).then(|| {
            let (words, on) = if kept == group.len() {
                (th.tr("Select none"), false)
            } else {
                (th.tr("Select all"), true)
            };
            let name = source.to_string();
            theme::button(th, &format!("found-group-{}", slug(source)), words, Tone::Quiet)
                .label(localized!(th, "{words} from {source}", "{words} de {source}"))
                .on_press(move |s: &mut State| s.keep_group(&name, on))
        });
        list = list.child(
            row()
                .px(space::X2)
                .pt(space::X3)
                .pb(space::X1)
                .gap(space::X2)
                .center_y()
                .child(text::line(th, *source, text::UI_STRONG).color(th.ink))
                .child(
                    text::line(
                        th,
                        localized!(th, "{kept} of {}", "{kept} de {}", group.len()),
                        text::FIGURE,
                    )
                    .color(th.ink3),
                )
                .child(el().grow(1.0))
                .children(toggle),
        );
        for f in group {
            list = list.child(found_row(s, th, f));
        }
    }
    let content = if ob.applying.busy() {
        col()
            .w_full()
            .gap(space::X5)
            .child(running_track(
                s,
                th,
                &localized!(
                    th,
                    "Copying {}",
                    "Copiando {}",
                    counted(th, ob.kept.len(), "item")
                ),
                ob.applying.since,
            ))
            .child(
                Button::new(th.tr("Stop waiting"))
                    .tone(Tone::Secondary)
                    .build(th)
                    .key("import-cancel")
                    .on_press(|s: &mut State| s.cancel_import()),
            )
            .child(list)
    } else {
        list
    };
    let title = localized!(
        th,
        "Found {} on {name}",
        "Se encontró {} en {name}",
        counted(th, scan.found.len(), "thing")
    );
    let action = if ob.kept.is_empty() {
        th.tr("Continue without copying").to_owned()
    } else {
        localized!(th, "Copy {}", "Copiar {}", counted(th, ob.kept.len(), "item"))
    };
    (label, title, lead, content, Some((action, true)))
}

/// A tool's name as a key: "Claude Code" is `claude-code`.
fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// An option row: a title, a line under it, and the check on the chosen one.
fn option(th: &Theme, key: &str, chosen: bool, title: &str, detail: &str) -> El {
    let r = row()
        .key(key.to_owned())
        .role("radio")
        .label(title.to_owned())
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .gap(space::X4)
        .center_y()
        .radius(radius::CARD)
        .border(1.0, if chosen { th.line_strong } else { th.line })
        .motion(motion::SNAP)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text::line(th, title, text::READ_STRONG).color(th.ink))
                .child(prose(th, detail, text::UI, th.ink2)),
        );
    if chosen {
        glass::lit(th, r).child(parts::glyph(parts::Glyph::Check, th.ink))
    } else {
        motion::hover(r.hit(), th.hover).child(el().size(size::GLYPH, size::GLYPH))
    }
}

fn tools(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let use_executor = ob.tools == Tools::Executor;
    let options = col()
        .key("tools-options")
        .role("radiogroup")
        .w_full()
        .gap(space::X3)
        .child(
            option(
                th,
                "tools-executor",
                use_executor,
                th.tr("Use Executor (recommended)"),
                &localized!(th, "One MCP server everywhere. Keys stay on {name}; agents load tools on demand.", "Un servidor MCP para todos los equipos. Las claves se quedan en {name}. Los agentes cargan las herramientas cuando las necesitan."),
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::Executor)),
        )
        .child(
            option(
                th,
                "tools-per-machine",
                !use_executor,
                th.tr("Keep MCP servers per machine"),
                th.tr("Each machine runs its own servers from your loadouts."),
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::PerMachine)),
        );
    let running = executor_running(ob.executor.as_ref());
    let mut content = col().w_full().gap(space::X5).child(options);
    if use_executor {
        if ob.installing.busy() {
            let status = ob.executor.as_ref();
            let step = |done: bool, now: bool, what: String| {
                row()
                    .w_full()
                    .h(size::TOOL_LINE)
                    .gap(space::X3)
                    .center_y()
                    .child(parts::mark(
                        th,
                        if done {
                            Status::Done
                        } else if now {
                            Status::Running
                        } else {
                            Status::Idle
                        },
                    ))
                    .child(text::line(th, what, text::UI).color(if done || now { th.ink } else { th.ink3 }))
            };
            let managed = status.is_some_and(|x| x.mode == executor::Mode::Managed);
            let installed = status.is_some_and(|x| x.state != executor::State::NotInstalled) && managed;
            let stage = [managed, installed, running].iter().filter(|d| **d).count();
            // How many of the four steps are done: no more precise than that is known.
            let value = stage as f32 / 4.0;
            content = content
                .child(staged_track(
                    s,
                    th,
                    &localized!(th, "Installing Executor {PINNED}", "Instalando Executor {PINNED}"),
                    ob.installing.since,
                    value,
                ))
                .child(
                    col()
                        .key("tools-steps")
                        .w_full()
                        .child(step(
                            managed,
                            !managed,
                            localized!(th, "Run Executor on {name}", "Ejecutar Executor en {name}"),
                        ))
                        .child(step(
                            installed,
                            managed && !installed,
                            localized!(th, "Install {PINNED} with npm", "Instalar {PINNED} con npm"),
                        ))
                        .child(step(
                            running,
                            installed && !running,
                            th.tr("Start it and check it answers").into(),
                        ))
                        .child(step(
                            false,
                            running,
                            th.tr("Give every machine the executor server").into(),
                        )),
                );
        } else if running {
            content = content.child(
                row()
                    .key("tools-running")
                    .gap(space::X3)
                    .center_y()
                    .child(parts::mark(th, Status::Done))
                    .child(
                        text::line(
                            th,
                            localized!(
                                th,
                                "Executor is running on {name}",
                                "Executor está en marcha en {name}"
                            ),
                            text::READ,
                        )
                        .color(th.ink),
                    ),
            );
        } else {
            content = content.child(glass::well(
                th,
                col()
                    .key("tools-command")
                    .w_full()
                    .px(space::X4)
                    .py(space::X3)
                    .gap(space::X1)
                    .child(mono(th, format!("npm i executor@{PINNED}")))
                    .child(
                        text::para(
                            th,
                            format!(
                                "Into {}/commander/executor: about 480 MB on disk, nothing outside FTLL's folder.",
                                s.onboarding.folder()
                            ),
                            text::UI,
                        )
                        .color(th.ink3),
                    ),
                radius::CONTROL,
            ));
        }
    }
    let action = match (use_executor, running) {
        (false, _) => th.tr("Continue"),
        (true, true) => th.tr("Continue"),
        (true, false) => th.tr("Install and continue"),
    };
    (
        th.tr("Tools"),
        th.tr("One server for every tool").into(),
        localized!(
            th,
            "Executor keeps your MCP servers and their keys on {name}, and every machine gets one executor server that finds tools when an agent needs them.",
            "Executor guarda los servidores MCP y sus claves en {name}. Cada equipo recibe un servidor de Executor que busca herramientas cuando un agente las necesita."
        ),
        content,
        Some((action.into(), true)),
    )
}

/// What the lit account line says: a sign-in under way, or what is connected so far.
fn connect_line(s: &State) -> String {
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    if let Some(flow) = &s.settings.providers.sign_in {
        return localized!(s, "Signing in to {}", "Iniciando sesión en {}", flow.name);
    }
    match list.len() {
        0 => s.tr("Connecting one, if you want").into(),
        n => localized!(s, "{} connected", "{} conectado", count(n, s.tr("account"))),
    }
}

/// Connect an account: the accounts the commander keeps, then the Accounts add sheet's body, or
/// the sign-in it started.
fn connect(s: &State, th: &Theme) -> Page {
    use crate::settings::accounts as acc;
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    let kept = (!list.is_empty()).then(|| {
        facts(
            th,
            "connect-accounts",
            list.iter()
                .map(|a| {
                    let waits = matches!(a.state, ftll_protocol::credential::State::NeedsSignIn { .. });
                    let line = row()
                        .gap(space::X2)
                        .center_y()
                        .children(waits.then(|| parts::mark(th, Status::Waiting)))
                        // Dogfood follow-ups (F3): label, kind, state and the model it gives.
                        .child(value(th, acc::summary(s, a)));
                    (acc::provider_name(s, &a.integration), line)
                })
                .collect(),
        )
    });
    let body = match &s.settings.providers.sign_in {
        Some(flow) => crate::settings::view::sign_in_body(s, th, flow, true),
        None => crate::settings::accounts_view::add_body(s, th, true),
    };
    // Dogfood follow-ups (F3): the first account made the default model its own.
    let first_model = crate::settings::first_model::line(s)
        .map(|line| crate::settings::accounts_view::first_model_line(th, line));
    let content = col()
        .w_full()
        .gap(space::X6)
        .children(kept)
        .children(first_model)
        .child(body);
    let primary = if list.is_empty() {
        th.tr("Continue without one")
    } else {
        th.tr("Continue")
    };
    (
        th.tr("Accounts"),
        th.tr("Connect an account").into(),
        th.tr("Sign in with a subscription, paste an API key or connect your own endpoint. The commander keeps it, and every machine you add gets it. OpenCode's free models work without one.").into(),
        content,
        Some((primary.into(), s.settings.providers.sign_in.is_none())),
    )
}

/// Where the first project's new threads work: the segmented control's choice.
fn pick_workspace(s: &mut State, i: usize) {
    let Some(project) = super::chosen_project(s).map(|p| p.id) else {
        return;
    };
    let choice = if i == 0 {
        ftll_protocol::WorkspaceChoice::NewWorktree { base: None }
    } else {
        ftll_protocol::WorkspaceChoice::Local
    };
    s.keep_workspace_choice(&choice);
    s.git.defaults.insert(project, choice);
}

fn project(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = s
        .store
        .fleet
        .as_ref()
        .and_then(|f| f.machine(f.home.as_ref()?))
        .map_or_else(|| machine(s), |m| m.machine.name.clone());
    let chosen = super::chosen_project(s);
    // Repos, not folders (G1): an address, added through the commander.
    let field = crate::scripts::view::repo_field(th, &ob.repo)
        .key("project-repo")
        .on_edit(|s: &mut State| &mut s.onboarding.repo)
        .on_submit(|s: &mut State, _| s.onboarding_repo());
    let choose = Button::new(if chosen.is_some() {
        th.tr("Add another")
    } else {
        th.tr("Add repo")
    })
    .tone(Tone::Secondary)
    .look(if ob.adding.busy() {
        Look::Busy
    } else if ob.repo.text.trim().is_empty() {
        Look::Disabled
    } else {
        Look::Rest
    })
    .build(th)
    .key("project-choose")
    .on_press(|s: &mut State| s.onboarding_repo());
    let add = row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(el().grow(1.0).child(field))
        .child(choose);
    let content = match &chosen {
        Some(p) => {
            let worktree = matches!(
                s.new_thread_workspace(&p.id),
                ftll_protocol::WorkspaceChoice::NewWorktree { .. }
            );
            col()
                .w_full()
                .gap(space::X5)
                .child(facts(
                    th,
                    "project-facts",
                    vec![
                        (
                            th.tr("Repository"),
                            value(th, p.repo.as_ref().map_or(p.name.clone(), |k| k.short().to_owned())),
                        ),
                        (th.tr("Checkout"), mono(th, p.path.clone())),
                        (
                            th.tr("New threads"),
                            row().child(parts::segmented_on(
                                th,
                                "project-workspace",
                                &[th.tr("In a worktree"), th.tr("In the checkout")],
                                if worktree { 0 } else { 1 },
                                pick_workspace,
                            )),
                        ),
                    ],
                ))
                .child(
                    text::para(
                        th,
                        if worktree {
                            th.tr("Each thread works in its own worktree beside the checkout, so the checkout is never touched.")
                        } else {
                            th.tr("Threads work in the checkout itself, on whatever is checked out.")
                        },
                        text::UI,
                    )
                    .color(th.ink3),
                )
                .child(add)
        }
        None => col().w_full().gap(space::X4).child(add),
    };
    let primary = match &chosen {
        Some(p) => localized!(th, "Use {}", "Usar {}", p.name),
        None => th.tr("Continue without one").into(),
    };
    (
        th.tr("First project"),
        th.tr("Where is the code?").into(),
        localized!(
            th,
            "A project is a git repository. {name} clones it from the commander's copy, and its first thread opens when setup ends.",
            "Un proyecto es un repositorio git. {name} lo clona desde la copia del coordinador, y su primer hilo se abrirá al terminar la configuración."
        ),
        content,
        Some((primary, true)),
    )
}

fn machines(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let joined = ob
        .fact(Step::Machines)
        .filter(|f| f.ends_with(" joined"))
        .map(|f| fact_text(th, f));
    let joined = joined.as_deref();
    // Dogfood follow-ups (F3): a link works only where other machines can reach the commander,
    // so who can reach it comes first, and the link only once they can.
    let outside = s.machines.reach.outside();
    let content = match (&ob.pairing, joined) {
        (_, Some(joined)) => row()
            .key("machine-joined")
            .gap(space::X3)
            .center_y()
            .child(parts::mark(th, Status::Done))
            .child(text::line(th, joined.to_owned(), text::READ).color(th.ink)),
        (_, None) if !outside => col()
            .key("machine-reach")
            .w_full()
            .gap(space::X4)
            .child(crate::machines::reach::control(s, th))
            .children(
                // Where the command line chose, the control already says how to change it.
                s.machines
                    .reach
                    .network
                    .as_ref()
                    .is_some_and(|n| n.reach_fixed.is_none())
                    .then(|| {
                        text::para(
                            th,
                            localized!(
                                th,
                                "To add a machine, let other machines reach {name} above.",
                                "Para añadir un equipo, permite arriba que otros equipos accedan a {name}."
                            ),
                            text::READ,
                        )
                        .key("machine-reach-needed")
                        .color(th.ink)
                    }),
            )
            // SSH bootstrap (P2): over SSH, the commander dials out, so who can reach it doesn't matter.
            .child(row().child(ssh_button(th))),
        (Some(pairing), None) => {
            let left = ((pairing.expires as f64 / 1000.0) - wall_now()).max(0.0) as u64;
            let link = pairing.link.clone();
            let under = col()
                .gap(space::X4)
                .child(
                    row().child(
                        Button::new(th.tr("Copy the line"))
                            .tone(Tone::Secondary)
                            .build(th)
                            .key("pairing-copy")
                            .on_press_tx(move |_: &mut State, tx: &mut Tx| {
                                tx.copy(format!("ftll join '{link}'"))
                            }),
                    ),
                )
                // The wait is live: the strip steps at 12 fps until a machine joins.
                .child(parts::running(
                    th,
                    SLOT_PROGRESS,
                    s.appearance.pacer.tick(),
                    &localized!(
                        th,
                        "Waiting for a machine to join, {}:{:02} left",
                        "Esperando a que se conecte un equipo. Quedan {}:{:02}",
                        figures(left / 60, 2),
                        left % 60
                    ),
                ))
                .children(
                    pairing
                        .warning
                        .as_ref()
                        .map(|w| text::para(th, w.clone(), text::UI).color(th.ink3)),
                );
            col()
                .w_full()
                .gap(space::X6)
                .child(crate::machines::reach::control(s, th))
                .child(
                    row()
                        .key("pairing")
                        .w_full()
                        .gap(space::X6)
                        .children(parts::qr(th, &pairing.link, parts::QR_MODULE))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(space::X4)
                                .child(join_command(th, &pairing.link))
                                .child(under),
                        ),
                )
        }
        (None, None) => col()
            .w_full()
            .gap(space::X6)
            .child(crate::machines::reach::control(s, th))
            .child(
                row()
                    .gap(space::X2)
                    .child(
                        Button::new(th.tr("Add a machine"))
                            .tone(Tone::Secondary)
                            .look(if ob.pairing_ask.busy() {
                                Look::Busy
                            } else {
                                Look::Rest
                            })
                            .build(th)
                            .key("machine-add")
                            .on_press(|s: &mut State| s.add_machine()),
                    )
                    // SSH bootstrap (P2)
                    .child(ssh_button(th)),
            ),
    };
    (
        th.tr("Other machines"),
        th.tr("Add another machine").into(),
        localized!(
            th,
            "Run one line on it and it joins {name}. The link works once, for 15 minutes. You can add machines any time from Machines.",
            "Ejecuta esta línea en el otro equipo para unirlo a {name}. El enlace sirve una vez durante 15 minutos. Puedes añadir más equipos cuando quieras desde Equipos."
        ),
        content,
        Some((th.tr("Finish").into(), true)),
    )
}

// SSH bootstrap (P2)
/// "Add over SSH": the Machines screen's sheet, over onboarding.
fn ssh_button(th: &Theme) -> El {
    Button::new(th.tr("Add over SSH"))
        .tone(Tone::Quiet)
        .build(th)
        .key("machine-add-ssh")
        .on_press(State::open_ssh)
}

/// The line another machine runs to join, in a well, wrapping inside it.
fn join_command(th: &Theme, link: &str) -> El {
    glass::well(
        th,
        col()
            .key("pairing-command")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .child(text::para(th, breakable(&format!("ftll join '{link}'")), text::CODE).color(th.ink)),
        radius::CONTROL,
    )
}

/// `s` with zero-width breaks after a link's separators and inside long runs, so a long link
/// wraps in its well instead of running out of it. Display only: Copy copies the real text.
fn breakable(s: &str) -> String {
    const RUN: usize = 20;
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    let mut run = 0;
    for c in s.chars() {
        out.push(c);
        run = if c == ' ' { 0 } else { run + 1 };
        if matches!(c, '/' | '?' | '&' | '#' | '=' | '.') || run >= RUN {
            out.push('\u{200B}');
            run = 0;
        }
    }
    out
}

/// Seconds since the Unix epoch, for a pairing link's time left. Display only.
fn wall_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn done(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let lines = ledger_lines()
        .into_iter()
        .filter_map(|(step, label)| {
            let fact = match step {
                Some(step) => ob.fact(step),
                None => None,
            };
            fact.map(|f| (th.tr(label).to_owned(), value(th, fact_text(th, f))))
        })
        .collect();
    let chosen = super::chosen_project(s);
    let primary = match &chosen {
        Some(p) => localized!(th, "Open {}", "Abrir {}", p.name),
        None => th.tr("Open FTLL").into(),
    };
    (
        th.tr("Ready"),
        localized!(th, "{name} is set up", "{name} está configurado"),
        match &chosen {
            Some(p) => localized!(
                th,
                "A first thread in {} is waiting for its first message.",
                "Ya puedes enviar el primer mensaje en el hilo de {}.",
                p.name
            ),
            None => th
                .tr("Add a project from the sidebar whenever you're ready.")
                .into(),
        },
        col()
            .w_full()
            .gap(space::X6)
            .child(facts(th, "done-facts", lines))
            .children(login_option(s, th)),
        Some((primary, true)),
    )
}

/// O2: "Start FTLL when you log in", on by default for a commander, saying exactly what it adds.
fn login_option(s: &State, th: &Theme) -> Option<El> {
    if !s.offers_login() {
        return None;
    }
    let on = s.login_chosen();
    let adds = if cfg!(target_os = "macos") {
        localized!(
            th,
            "Adds the launch agent `~/Library/LaunchAgents/dev.ftll.up.plist`, which runs `ftll up` when you log in and restarts it if it stops. `ftll service uninstall` removes it.",
            "Añade el agente `~/Library/LaunchAgents/dev.ftll.up.plist`, que ejecuta `ftll up` al iniciar sesión y lo reinicia si se detiene. `ftll service uninstall` lo quita."
        )
    } else {
        localized!(
            th,
            "Adds the systemd user unit `~/.config/systemd/user/dev.ftll.up.service`, which runs `ftll up` when you log in and restarts it if it stops. `ftll service uninstall` removes it.",
            "Añade la unidad de usuario `~/.config/systemd/user/dev.ftll.up.service`, que ejecuta `ftll up` al iniciar sesión y lo reinicia si se detiene. `ftll service uninstall` la quita."
        )
    };
    let detail = if on {
        adds
    } else {
        localized!(
            th,
            "Off: FTLL starts when you open this app, and stops when you log out.",
            "Desactivado: FTLL se inicia al abrir esta app y se detiene al cerrar sesión."
        )
    };
    let row = option(
        th,
        "done-login",
        on,
        &localized!(th, "Start FTLL when you log in", "Iniciar FTLL al iniciar sesión"),
        &detail,
    )
    .role("checkbox")
    .on_press(|s: &mut State| {
        if s.onboarding.installing_service.is_none() {
            s.onboarding.login = Some(!s.login_chosen());
        }
    });
    Some(
        col()
            .w_full()
            .gap(space::X4)
            .child(row)
            .children(s.onboarding.installing_service.map(|since| {
                running_track(
                    s,
                    th,
                    &localized!(
                        th,
                        "Installing the login service",
                        "Instalando el servicio de inicio"
                    ),
                    since,
                )
            })),
    )
}
