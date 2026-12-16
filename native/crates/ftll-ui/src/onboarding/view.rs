//! Setup keeps the diagram in view as the right column changes. The form can
//! scroll independently in a short window or at a larger system text size.

use crate::i18n::Translate;
use ftll_design::theme::{brand, onboarding as paper, onboarding::Diagram};
use ftll_protocol::executor::{self, PINNED};
use ftll_protocol::setup::{Check, Fix, Found, Step, Verdict};
use rune::{El, Tx, col, el, row};

use super::{MacRole, Tools, Tour, count, executor_running, machine};
use crate::app::State;
use crate::theme::dither::id;
use crate::theme::parts::{self, Button, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

const SECONDS_W: f32 = 48.0;
const SLOT_PROGRESS: u32 = id::HOST;

fn diagram(s: &State) -> Diagram {
    let ob = &s.onboarding;
    if let Some(tour) = ob.tour {
        return Diagram::Example(tour);
    }
    if ob.paired {
        return Diagram::Joined;
    }
    if ob.linking.is_some() {
        return Diagram::Connecting;
    }
    if let Some(connect) = &s.machines.connect {
        return if connect.busy.is_some() {
            Diagram::Connecting
        } else {
            Diagram::Pair
        };
    }
    if ob.step == Step::Welcome && s.role_pick() == MacRole::Client {
        return Diagram::Welcome;
    }
    if ob
        .fact(Step::Machines)
        .is_some_and(|fact| fact.ends_with(" joined"))
    {
        return Diagram::Fleet;
    }
    Diagram::Local
}

pub fn view(s: &State, th: &Theme, (w, h): (f32, f32)) -> El {
    let th = &paper::theme(th);
    let ob = &s.onboarding;
    let window = col().key("onboarding").w_full().h_full().fill(th.base);
    if let Some(start) = ob
        .launch
        .filter(|_| !th.reduced_motion && s.machines.connect.is_none())
    {
        let progress = ((ob.now - start) / brand::LAUNCH_SECONDS).clamp(0., 1.) as f32;
        let launch = col()
            .key("onboarding-launch")
            .w_full()
            .h_full()
            .child(brand::launch(th, progress, false))
            .child(row().absolute(0., 0.).window_drag().w_full().h(size::BAR))
            .on_press(|s: &mut State| s.onboarding.launch = None)
            .on_mount(|_: &mut State, tx: &mut Tx| tx.request_poll());
        return window
            .child(motion::appear(launch))
            .children(ftll_design::window::stand_ins());
    }

    let ready = ob.paired || ob.step == Step::Done;
    let simple = ready || ob.step == Step::Welcome || s.machines.connect.is_some();
    let width = if simple {
        size::GREETING
    } else if ob.step == Step::Accounts {
        480.
    } else {
        560.
    };
    let margin = (w / 24.).clamp(space::X4, 60.);
    let column = (width * th.text_scale.max(1.)).min(w - 2. * margin);
    let panel_w = if w - column < 320. {
        0.
    } else {
        w - column - margin * 1.5
    };
    let left = if panel_w == 0. {
        (w - column) * 0.5
    } else {
        panel_w + margin * 0.5
    };
    let height = (h - 2. * size::BAR).max(0.);
    let body = if let Some(tour) = ob.tour {
        tour_page(s, th, tour)
    } else if ready {
        ready_page(s, th)
    } else if s.machines.connect.is_some() {
        pair(s, th)
    } else if ob.step == Step::Welcome {
        welcome(s, th)
    } else {
        stepped(s, th, ob.step)
    };
    let scene = diagram(s);
    let mac = localized!(th, "This Mac", "Este Mac");
    let commander = if let Some(asking) = s.machines.connect.as_ref().and_then(|c| c.asking.as_ref()) {
        asking.nearby.name.clone()
    } else if let Some(name) = &ob.linking {
        name.clone()
    } else if ob.paired && matches!(s.store.connection, ftll_client::Connection::Connected { .. }) {
        machine(s)
    } else if s.machines.connect.is_some() || ob.paired {
        th.tr("Construct").into()
    } else {
        mac.clone()
    };
    let panel = (panel_w > 0.).then(|| {
        col()
            .key("onboarding-panel")
            .absolute(0., 0.)
            .size(panel_w, h)
            .child(paper::topology(th, scene, (panel_w, h), &mac, &commander))
            .child(
                row()
                    .key("onboarding-panel-drag")
                    .window_drag()
                    .w_full()
                    .h(size::BAR),
            )
    });
    // Welcome, the link and the receipt share a setup step. Replace the
    // whole form together, without resetting the field as its text changes.
    let form = if let Some(c) = &s.machines.connect {
        if let Some(ask) = &c.asking {
            if ask.failed.is_some() {
                "declined"
            } else if ask.words.is_some() {
                "phrase"
            } else {
                "asking"
            }
        } else if c.busy.is_some() {
            "pairing"
        } else {
            "link"
        }
    } else if ob.linking.is_some() {
        "connecting"
    } else if ready {
        "ready"
    } else if ob.starting.is_some() || (ob.step == Step::Agent && ob.running()) {
        "running"
    } else {
        "form"
    };
    let scroll = col()
        .key(format!("step-scroll-{:?}-{:?}-{form}", ob.step, ob.tour))
        .w_full()
        .h(height)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .min_h(height)
                .py(space::X4)
                .justify_center()
                .child(body),
        );
    window
        .child(paper::world(th))
        .children(panel)
        .child(
            col()
                .key("onboarding-main")
                .absolute(left, size::BAR)
                .size(column, height)
                .child(motion::page(th, scroll)),
        )
        .child(
            row()
                .absolute(0., 0.)
                .window_drag()
                .w_full()
                .h(size::BAR)
                .center_y()
                .px(space::X6)
                .child(paper::title_mark(th))
                .child(el().grow(1.))
                .children((!simple).then(|| {
                    Button::new(th.tr("Set up later"))
                        .tone(Tone::Quiet)
                        .build(th)
                        .key("onboarding-leave")
                        .on_press(State::onboarding_leave)
                })),
        )
        .children(ftll_design::window::stand_ins())
        .child(crate::machines::dialogs::view(s, th))
}

fn header(th: &Theme, title: String, lead: String) -> El {
    col()
        .w_full()
        .gap(14.)
        .child(paper::heading(th, title).key("step-title"))
        .children((!lead.is_empty()).then(|| prose(th, &lead, brand::BODY, th.ink2).wrap()))
}

fn action(th: &Theme, label: String, enabled: bool, hint: bool) -> El {
    let words = format!("onboarding-continue.{label}");
    let button = paper::primary(th, label, enabled, hint).key("onboarding-continue");
    let button = if enabled {
        button.on_press(State::onboarding_continue)
    } else {
        button
    };
    motion::words(th, row().key(words).child(button))
}

fn error(s: &State, th: &Theme) -> Option<El> {
    s.onboarding
        .error
        .as_ref()
        .map(|e| parts::failure(th, e.clone()).key("onboarding-error"))
}

fn role_action(s: &State) -> String {
    if s.onboarding.starting.is_some() {
        return localized!(s, "Starting FTLL", "Iniciando FTLL");
    }
    match s.role_pick() {
        MacRole::Client => localized!(s, "Connect to my construct", "Conectar a mi constructo"),
        MacRole::Commander => localized!(s, "Set up this Mac", "Configurar este Mac"),
    }
}

fn welcome(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    if let Some(name) = &ob.linking {
        return connecting(s, th, name);
    }
    if let Some(since) = ob.starting {
        let trouble = (ob.now - since > 8.).then_some(ob.trouble.as_ref()).flatten();
        return col()
            .key("starting")
            .w_full()
            .gap(size::ROW)
            .child(header(
                th,
                localized!(th, "Starting FTLL…", "Iniciando FTLL…"),
                localized!(
                    th,
                    "This Mac runs your construct. Keep it awake while you work from another device.",
                    "Este Mac ejecuta tu constructo. Mantenlo activo mientras trabajas desde otro dispositivo."
                ),
            ))
            .child(running_track(
                s,
                th,
                &localized!(th, "Starting the construct", "Iniciando el constructo"),
                since,
            ))
            .children(trouble.map(|t| paper::lead(th, t).key("welcome-trouble")));
    }
    let pick = s.role_pick();
    let client = paper::choice(
        th,
        localized!(th, "Connect to my construct", "Conectar a mi constructo"),
        localized!(
            th,
            "Run threads on another machine. They keep running when you close this Mac.",
            "Ejecuta hilos en otro equipo. Seguirán en marcha al cerrar este Mac."
        ),
        Some(localized!(th, "Recommended", "Recomendado")),
        pick == MacRole::Client,
    )
    .key("role-client")
    .help(localized!(
        th,
        "Only the app runs here. It keeps the pairing in your keychain and opens no ports.",
        "Aquí solo se ejecuta la app. Guarda el enlace en el llavero y no abre puertos."
    ))
    .on_press(|s: &mut State| s.pick_role(MacRole::Client));
    let local = paper::choice(
        th,
        localized!(
            th,
            "Run my construct on this Mac",
            "Ejecutar mi constructo en este Mac"
        ),
        localized!(
            th,
            "Run threads here. Other devices can connect while this Mac is awake.",
            "Ejecuta hilos aquí. Otros dispositivos pueden conectarse mientras este Mac esté activo."
        ),
        None,
        pick == MacRole::Commander,
    )
    .key("role-commander")
    .help(localized!(
        th,
        "Starts ftll up and keeps projects in {}. Only this Mac can connect at first.",
        "Inicia ftll up y guarda los proyectos en {}. Al principio solo puede conectarse este Mac.",
        ob.folder()
    ))
    .on_press(|s: &mut State| s.pick_role(MacRole::Commander));
    let lead = localized!(
        th,
        "Your construct is the AI that runs your threads and manages your projects. Choose a machine that stays on.",
        "Tu constructo es la IA que ejecuta tus hilos y gestiona tus proyectos. Elige un equipo que permanezca encendido."
    );
    col()
        .key("welcome")
        .w_full()
        .gap(size::ROW)
        .child(header(
            th,
            localized!(th, "What is this Mac for?", "¿Para qué es este Mac?"),
            lead,
        ))
        .child(
            col()
                .key("welcome-roles")
                .role("radiogroup")
                .w_full()
                .gap(10.)
                .child(client)
                .child(local),
        )
        .children(error(s, th))
        .child(action(th, role_action(s), true, true))
}

/// The join receipt names a machine only after it has proved its identity.
/// The route and RTT arrive later, with the live link.
fn connecting(s: &State, th: &Theme, name: &str) -> El {
    let key = s.machines.connector.as_ref().and_then(|c| c.remote_key());
    let check = |label: String, value: Option<String>| {
        row()
            .w_full()
            .min_h(44.)
            .center_y()
            .gap(12.)
            .border_sides(glass::BOTTOM, th.line)
            .child(parts::glyph(parts::Glyph::Check, th.live))
            .child(
                text::para(th, label, brand::geist(15., 400., 20.))
                    .color(th.ink)
                    .grow(1.)
                    .min_w(0.),
            )
            .children(value.map(|v| text::line(th, v, brand::CODE).color(th.ink2)))
    };
    col()
        .key("connecting")
        .w_full()
        .gap(28.)
        .child(paper::heading(
            th,
            localized!(th, "Connecting to {name}", "Conectando a {name}"),
        ))
        .child(
            col()
                .w_full()
                .border_sides(glass::TOP, th.line)
                .child(check(
                    localized!(th, "Reached {name}", "Conexión con {name}"),
                    None,
                ))
                .children(key.map(|id| {
                    check(
                        localized!(
                            th,
                            "Verified the construct’s key",
                            "Clave del constructo verificada"
                        ),
                        Some(id),
                    )
                }))
                .child(row().min_h(44.).center_y().child(parts::running(
                    th,
                    SLOT_PROGRESS,
                    s.appearance.pacer.tick(),
                    &localized!(th, "Opening your projects", "Abriendo tus proyectos"),
                ))),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "You can remove this Mac in Machines.",
                    "Puedes quitar este Mac en Equipos."
                ),
                brand::geist(13., 400., 18.),
            )
            .color(th.ink2),
        )
}

fn use_link(th: &Theme) -> El {
    theme::button(
        th,
        "connect-use-link",
        &localized!(th, "Use a link", "Usar un enlace"),
        Tone::Quiet,
    )
    .on_press_tx(|s: &mut State, tx: &mut Tx| {
        s.stop_asking();
        tx.focus("connect-link", false);
    })
}

fn declined(th: &Theme, name: &str, failure: &str) -> El {
    let heading = localized!(th, "This Mac wasn’t approved.", "No se ha aprobado este Mac.");
    let detail = localized!(
        th,
        "Ask someone at {name} to approve this Mac, or use a new pairing link.",
        "Pide a alguien en {name} que apruebe este Mac o usa un nuevo enlace de emparejamiento."
    );
    col()
        .key("connect-step")
        .w_full()
        .gap(28.)
        .child(header(th, heading, detail))
        .child(
            col()
                .w_full()
                .gap(6.)
                .py(14.)
                .border_sides(glass::BOTTOM, th.line)
                .child(text::para(th, name, brand::BODY).color(th.ink))
                .child(text::para(th, failure, brand::geist(13., 400., 18.)).color(th.ink2)),
        )
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(
                    theme::button_keys(
                        th,
                        "connect-ask-again",
                        &localized!(th, "Ask again", "Volver a solicitar"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(State::ask_again),
                )
                .child(use_link(th)),
        )
}

fn approve_here(s: &State, th: &Theme, ask: &crate::machines::Asking, words: &str) -> El {
    let name = ask.nearby.name.as_str();
    let heading = localized!(th, "Approve this Mac on {name}.", "Aprueba este Mac en {name}.");
    let detail = localized!(
        th,
        "Open Machines on {name}. If the six words match, approve the request to connect.",
        "Abre Equipos en {name}. Si las seis palabras coinciden, aprueba la solicitud de conexión."
    );
    col()
        .key("connect-step")
        .w_full()
        .gap(28.)
        .child(header(th, heading, detail))
        .child(
            col()
                .w_full()
                .gap(12.)
                .child(parts::phrase(th, words).key("connect-phrase"))
                .child(crate::machines::dialogs::approval_wait(s, th, ask)),
        )
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(
                    theme::button_keys(
                        th,
                        "connect-stop",
                        &localized!(th, "Cancel request", "Cancelar solicitud"),
                        Tone::Secondary,
                        Keys::Text("Esc"),
                    )
                    .on_press(State::stop_asking),
                )
                .child(use_link(th)),
        )
}

/// On first launch the link and the local network are two ways into the same
/// commander. Discovery reports a name, system and key, but no latency.
fn pair(s: &State, th: &Theme) -> El {
    let connect = s.machines.connect.as_ref().expect("connect step");
    if s.onboarding.step == Step::Welcome
        && let Some(ask) = &connect.asking
    {
        if let Some(failure) = &ask.failed {
            return declined(th, &ask.nearby.name, failure);
        }
        if let Some(words) = &ask.words {
            return approve_here(s, th, ask, words);
        }
    }
    if connect.asking.is_some() || s.onboarding.step != Step::Welcome {
        return col()
            .key("connect-step")
            .w_full()
            .children(crate::machines::dialogs::connect_body(s, th).unwrap_or_default());
    }
    let nearby = !connect.nearby.is_empty() && connect.link.text.is_empty();
    let busy = connect.busy.is_some();
    let (title, lead) = if busy {
        (
            localized!(
                th,
                "Connecting to your construct…",
                "Conectando con tu constructo…"
            ),
            localized!(
                th,
                "The link works once. You can remove this Mac later in Machines.",
                "El enlace funciona una sola vez. Puedes quitar este Mac más tarde en Equipos."
            ),
        )
    } else if nearby {
        (
            localized!(th, "Choose a construct.", "Elige un constructo."),
            localized!(
                th,
                "Select a machine on this network. Someone at that machine will need to approve this Mac.",
                "Elige un equipo de esta red. Alguien tendrá que aprobar este Mac en ese equipo."
            ),
        )
    } else {
        (
            localized!(
                th,
                "Paste your pairing link.",
                "Pega tu enlace de emparejamiento."
            ),
            localized!(
                th,
                "On the machine running your construct, copy the link from Machines › Pair › App or run `ftll pair --role client`.",
                "En el equipo que ejecuta tu constructo, copia el enlace de Equipos › Emparejar › App o ejecuta `ftll pair --role client`."
            ),
        )
    };
    let form = col()
        .key("connect-step")
        .motion(motion::SNAP)
        .w_full()
        .gap(size::ROW)
        .child(header(th, title, lead));
    if busy {
        return form.child(parts::running(
            th,
            SLOT_PROGRESS,
            s.appearance.pacer.tick(),
            &localized!(th, "Pairing this Mac", "Emparejando este Mac"),
        ));
    }
    let field = rune::text_input(&connect.link, th.text(brand::CODE))
        .key("connect-link")
        .single_line()
        .secure()
        .label(th.tr("Pairing link"))
        .placeholder(
            if nearby {
                localized!(th, "Paste a pairing link instead", "O pega un enlace")
            } else {
                "ftll://…".to_owned()
            },
            th.ink3,
        )
        .color(th.ink)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .w(0.)
        .py(space::X2)
        .on_edit(|s: &mut State| &mut s.machines.connect.as_mut().expect("connect is open").link)
        .on_submit(|s: &mut State, _| s.connect());
    let button = if connect.link.text.trim().is_empty() {
        Button::new(localized!(th, "Paste", "Pegar"))
            .tone(Tone::Primary)
            .keys(Keys::Text("⌘V"))
            .build(th)
            .key("connect-paste")
            .on_press_tx(|_: &mut State, tx: &mut Tx| {
                tx.read_clipboard(|s: &mut State, content: &rune::ClipboardContent, tx: &mut Tx| {
                    let link = content.text().trim();
                    if let Some(c) = &mut s.machines.connect
                        && c.busy.is_none()
                        && c.asking.is_none()
                        && c.link.text.trim().is_empty()
                        && link.len() <= crate::links::MAX_LINK
                    {
                        c.link = rune::TextEdit::new(link).secure();
                        tx.focus("connect-link", false);
                    }
                });
            })
    } else {
        Button::new(th.tr("Connect"))
            .tone(Tone::Primary)
            .keys(Keys::Return)
            .build(th)
            .key("connect-go")
            .on_press(State::connect)
    };
    let input = row()
        .key("connect-input")
        .w_full()
        .pl(space::X4)
        .pr(space::X2)
        .py(space::X2)
        .gap(space::X2)
        .center_y()
        .radius(brand::RADIUS_CARD)
        .fill(th.well)
        .border(1., th.line_strong)
        .child(field)
        .child(button);
    let found = col()
        .key("connect-nearby")
        .w_full()
        .child(
            text::line(
                th,
                if nearby {
                    localized!(th, "On this network", "En esta red")
                } else {
                    localized!(th, "Constructs on this network", "Constructos en esta red")
                },
                brand::geist(13., 400., 18.),
            )
            .color(th.ink2)
            .pb(space::X2),
        )
        .children(connect.nearby.iter().map(|n| {
            let name = n.name.clone();
            let id = n.id;
            let ask = motion::hover(
                row()
                    .key(format!("nearby-ask-{id}"))
                    .w_full()
                    .focusable(true)
                    .min_h(40.)
                    .gap(space::X3)
                    .center_y()
                    .border_sides(glass::BOTTOM, th.line)
                    .role("button")
                    .press_fill(th.select)
                    .label(localized!(th, "Ask {name} to join", "Solicitar acceso a {name}"))
                    .child(
                        text::clipped(th, name, brand::BODY)
                            .color(th.ink)
                            .grow(1.)
                            .shrink()
                            .min_w(0.),
                    )
                    .child(text::line(th, n.id.fmt_short().to_string(), brand::CODE).color(th.ink2))
                    .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| {
                if let Some(index) = s
                    .machines
                    .connect
                    .as_ref()
                    .and_then(|c| c.nearby.iter().position(|n| n.id == id))
                {
                    s.ask_nearby(index);
                }
            });
            // The index changes when a preceding machine drops off the network.
            motion::unfold(ask.frame_motion(motion::SNAP))
        }));
    let found = motion::unfold_late(found);
    let form = if nearby {
        form.child(found).child(input)
    } else {
        form.child(input)
            .children((!connect.nearby.is_empty()).then_some(found))
    };
    form.children(
        connect
            .error
            .as_ref()
            .map(|e| parts::failure(th, e.clone()).key("connect-error")),
    )
    .child(
        row().key("connect-back").child(
            theme::button_keys(
                th,
                "connect-cancel",
                th.tr("Back"),
                Tone::Quiet,
                Keys::Text("esc"),
            )
            .on_press(State::close_connect),
        ),
    )
}

fn stepped(s: &State, th: &Theme, step: Step) -> El {
    let (_, title, lead, content, primary) = match step {
        Step::Accounts => connect(s, th),
        Step::Commander => commander(s, th),
        Step::Agent => agent(s, th),
        Step::Import => import(s, th),
        Step::Tools => tools(s, th),
        Step::Project => project(s, th),
        Step::Machines => machines(s, th),
        Step::Done | Step::Welcome => unreachable!("separate setup pages"),
    };
    let key = if s.onboarding.connect() {
        "step-Connect".to_owned()
    } else {
        format!("step-{step:?}")
    };
    col()
        .key(key)
        .w_full()
        .gap(space::X6)
        .child(header(th, title, lead))
        .child(content)
        .children(error(s, th))
        .child(foot(s, th, primary))
}

// Setup facts are persisted and shared. Keep their wire representation stable.
fn fact_text(th: &Theme, fact: &str) -> String {
    if let Some(name) = fact.strip_suffix(" is the commander") {
        return localized!(th, "{name} runs your construct", "{name} ejecuta tu constructo");
    }
    if th.language == crate::theme::Language::English {
        return fact.to_owned();
    }
    for (suffix, translated) in [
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

/// The words on the step's filled button, as the view draws them.
pub fn primary_action(s: &State) -> Option<String> {
    if let Some(tour) = s.onboarding.tour {
        return Some(if Some(&tour) == super::TOUR.last() {
            s.tr("Open FTLL").into()
        } else {
            localized!(s, "Next", "Siguiente")
        });
    }
    if s.onboarding.paired || s.onboarding.step == Step::Done {
        return Some(localized!(s, "Take the tour", "Hacer el recorrido"));
    }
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
        Step::Done => return None,
    };
    page.4.map(|(label, _)| label)
}

/// The foot row: the one filled action, Back, and Skip where it is safe.
fn foot(s: &State, th: &Theme, primary: Option<(String, bool)>) -> El {
    let ob = &s.onboarding;
    let busy = ob.running();
    let mut r = row().key("onboarding-foot").w_full().gap(space::X3).center_y();
    if let Some((label, enabled)) = primary {
        r = r.child(action(th, label, enabled && !busy, true));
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
                &localized!(th, "{name} runs your construct", "{name} ejecuta tu constructo"),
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
                th.tr("Connect to a construct you already run"),
                &localized!(
                    th,
                    "Paste an app link from Machines or `ftll pair --role client`. For a nearby construct, compare the six words.",
                    "Pega el enlace de la app desde Equipos o `ftll pair --role client`. Si el constructo está cerca, compara las seis palabras."
                ),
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
        th.tr("The construct"),
        localized!(th, "Run your construct on {name}", "Ejecutar tu constructo en {name}"),
        th.tr("The construct holds your projects, threads and keys. Every other machine you add runs threads for it.").into(),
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
                        th.tr("Stored encrypted on the construct, never shown.")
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
                "{} stored encrypted on the construct.",
                "{} guardados con cifrado en el constructo.",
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

/// The commander supplies both provider names and supported sign-in methods.
/// Picking a provider opens the same questions and account name as Settings.
fn subscriptions(s: &State, th: &Theme) -> El {
    use crate::settings::accounts::{Path, sign_in_methods};
    let rows = s
        .settings
        .providers
        .catalog
        .iter()
        .flat_map(|catalog| &catalog.providers)
        .filter(|p| !p.disabled)
        .filter_map(|p| {
            let method = sign_in_methods(p).next()?;
            let id = p.id.clone();
            let provider = row()
                .key(format!("account-provider-{id}"))
                .role("button")
                .label(format!("{}. {}", p.name, method.label))
                .w_full()
                .py(space::X4)
                .center_y()
                .gap(space::X3)
                .border_sides(glass::BOTTOM, th.line)
                .child(
                    el().size(size::ROW, size::ROW)
                        .children(ftll_design::theme::provider::mark(th, &id, size::ROW)),
                )
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(space::X1)
                        .child(text::line(th, p.name.clone(), text::READ_STRONG).color(th.ink))
                        .child(text::para(th, method.label.clone(), text::UI).color(th.ink2)),
                )
                .child(parts::glyph(parts::Glyph::Chevron, th.ink2));
            Some(
                motion::hover(provider.hit(), th.hover)
                    .on_press(move |s: &mut State| s.pick_account_provider(Some(&id))),
            )
        })
        .collect::<Vec<_>>();
    let empty = rows.is_empty().then(|| {
        let copy = if s.settings.providers.loading.is_some() {
            th.tr("Asking OpenCode for its providers").to_owned()
        } else {
            localized!(
                th,
                "OpenCode has no subscription sign-ins available here.",
                "OpenCode no ofrece inicios de sesión con suscripción aquí."
            )
        };
        paper::lead(th, copy).py(space::X4)
    });
    col()
        .key("account-inline")
        .w_full()
        .gap(space::X4)
        .child(
            col()
                .key("account-providers")
                .w_full()
                .border_sides(glass::TOP, th.line)
                .children(rows)
                .children(empty),
        )
        .child(row().w_full().center_y().gap(space::X2).children(
            [Path::Key, Path::Endpoint, Path::Import].into_iter().map(|path| {
                let label = if path == Path::Key {
                    localized!(th, "Use an API key", "Usar una clave API")
                } else {
                    th.tr(path.label()).to_owned()
                };
                Button::new(label)
                    .tone(Tone::Quiet)
                    .build(th)
                    .key(format!("account-path-{}", path.label()))
                    .on_press(move |s: &mut State| s.account_path(path))
            }),
        ))
}

/// Connect an account: the accounts the commander keeps, then the Accounts add sheet's body, or
/// the sign-in it started.
fn connect(s: &State, th: &Theme) -> Page {
    use crate::settings::accounts as acc;
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    let kept = (!list.is_empty()).then(|| {
        col()
            .key("connect-accounts")
            .w_full()
            .children(list.iter().map(|a| {
                let waits = matches!(a.state, ftll_protocol::credential::State::NeedsSignIn { .. });
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X3)
                    .py(space::X3)
                    .border_sides(glass::BOTTOM, th.line)
                    .children(ftll_design::theme::provider::mark(th, &a.integration, size::ROW))
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(space::X1)
                            .child(
                                text::para(th, acc::provider_name(s, &a.integration), text::READ_STRONG)
                                    .color(th.ink),
                            )
                            .child(value(th, acc::summary(s, a))),
                    )
                    .children(waits.then(|| parts::mark(th, Status::Waiting)))
            }))
    });
    let accounts = &s.settings.accounts;
    let choosing = accounts.path == acc::Path::SignIn && accounts.provider.is_none();
    if let Some(flow) = &s.settings.providers.sign_in {
        let title = match &flow.step {
            crate::settings::providers::Step::Waiting(sign_in)
                if !sign_in.paste && !sign_in.url.is_empty() =>
            {
                localized!(th, "Finish in your browser.", "Termina en el navegador.")
            }
            _ => localized!(th, "Sign in to {}", "Iniciar sesión en {}", flow.name),
        };
        return (
            th.tr("Accounts"),
            title,
            String::new(),
            crate::settings::view::sign_in_body(s, th, flow, true),
            None,
        );
    }
    let body = if choosing {
        subscriptions(s, th)
    } else {
        crate::settings::accounts_view::add_body(s, th, true)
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
    let primary = if choosing && list.is_empty() {
        localized!(th, "Use free models", "Usar modelos gratuitos")
    } else if list.is_empty() && !acc::filled(s) {
        th.tr("Continue without one").into()
    } else {
        th.tr("Continue").into()
    };
    let title = if !choosing {
        th.tr("Connect an account").into()
    } else if list.is_empty() {
        localized!(th, "Add a subscription.", "Añade una suscripción.")
    } else {
        localized!(th, "Your accounts.", "Tus cuentas.")
    };
    (
        th.tr("Accounts"),
        title,
        localized!(
            th,
            "Your construct stores your accounts and shares them with the machines you add. You choose which account to use.",
            "Tu constructo guarda tus cuentas y las comparte con los equipos que añadas. Tú eliges qué cuenta usar."
        ),
        content,
        Some((primary, accounts.saving.is_none())),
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
            "A project is a git repository. {name} clones it from the construct's copy, and its first thread opens when setup ends.",
            "Un proyecto es un repositorio git. {name} lo clona desde la copia del constructo, y su primer hilo se abrirá al terminar la configuración."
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

fn ready_page(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    let title = if ob.paired {
        localized!(th, "You’re in.", "Ya estás dentro.")
    } else {
        localized!(th, "FTLL is ready.", "FTLL está listo.")
    };
    let lead = if ob.paired && matches!(s.store.connection, ftll_client::Connection::Connected { .. }) {
        let name = machine(s);
        localized!(
            th,
            "Connected to your construct on {name}. FTLL is experimental. Take a quick tour to see where agents run and how to follow their work.",
            "Conectado a tu constructo en {name}. FTLL es experimental. Haz un recorrido breve para ver dónde se ejecutan los agentes y cómo seguir su trabajo."
        )
    } else {
        localized!(
            th,
            "FTLL is experimental. We recommend a quick tour to see where your agents run and how to follow their work.",
            "FTLL es experimental. Te recomendamos hacer un recorrido breve para ver dónde se ejecutan tus agentes y cómo seguir su trabajo."
        )
    };
    let open = if !ob.paired
        && let Some(p) = super::chosen_project(s)
    {
        localized!(th, "Open {}", "Abrir {}", p.name)
    } else {
        th.tr("Open FTLL").into()
    };
    let summary = (!ob.paired).then(|| {
        let choices = [
            (Step::Commander, "Construct"),
            (Step::Agent, "Agent"),
            (Step::Accounts, "Accounts"),
            (Step::Import, "Your setup"),
            (Step::Tools, "Tools"),
            (Step::Project, "First project"),
            (Step::Machines, "Other machines"),
        ];
        let lines = choices
            .into_iter()
            .filter_map(|(step, label)| ob.fact(step).map(|f| (th.tr(label), value(th, fact_text(th, f)))))
            .collect();
        facts(th, "done-facts", lines)
    });
    let busy = ob.running();
    col()
        .key("step-Done")
        .w_full()
        .gap(size::ROW)
        .child(if ob.paired {
            col()
                .w_full()
                .gap(14.)
                .child(paper::greeting(th, title).key("step-title"))
                .child(paper::lead(th, lead))
        } else {
            header(th, title, lead)
        })
        .children(summary)
        .children((!ob.paired).then(|| login_option(s, th)).flatten())
        .children(error(s, th))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X3)
                .child(action(
                    th,
                    localized!(th, "Take the tour", "Hacer el recorrido"),
                    !busy,
                    false,
                ))
                .child(
                    Button::new(open)
                        .tone(Tone::Quiet)
                        .look(if busy { Look::Disabled } else { Look::Rest })
                        .build(th)
                        .key("open-ftll")
                        .on_press(State::open_after_tour),
                ),
        )
}

fn tour_page(s: &State, th: &Theme, tour: Tour) -> El {
    let (title, copy) = match tour {
        Tour::Commander => (
            localized!(
                th,
                "One construct keeps your fleet in sync.",
                "Un constructo para tu flota."
            ),
            localized!(
                th,
                "Your construct stores your projects, threads and agent setup. Pair another computer and it can use the same skills, MCP servers and subscriptions.",
                "Tu constructo guarda tus proyectos, hilos y ajustes de agentes. Si emparejas otro equipo, podrá usar las mismas habilidades, servidores MCP y suscripciones."
            ),
        ),
        Tour::Setup => (
            localized!(th, "Set up your agents once.", "Configura tus agentes una vez."),
            localized!(
                th,
                "Add a skill, connect an MCP server or sign in to a subscription. Your construct keeps them in sync on the machines you allow.",
                "Añade una habilidad, conecta un servidor MCP o inicia sesión en un servicio. Tu constructo sincroniza la configuración en los equipos que elijas."
            ),
        ),
        Tour::Direct => (
            localized!(
                th,
                "Your machines talk directly.",
                "Tus equipos se conectan directamente."
            ),
            localized!(
                th,
                "FTLL uses iroh to prioritize direct connections, even when your machines are on different networks. If a direct link isn’t available, traffic goes through your construct’s relay.",
                "FTLL usa iroh para dar prioridad a los enlaces directos, incluso entre redes distintas. Si no hay un enlace directo, el tráfico pasa por el relé de tu constructo."
            ),
        ),
        Tour::Swarm => (
            localized!(th, "One swarm per project.", "Un enjambre por proyecto."),
            localized!(
                th,
                "Each project has a swarm that acts as its chief of staff. Ask your construct for desktop and iOS releases. Each swarm’s orchestrator coordinates its agents.",
                "Cada proyecto tiene un enjambre que lo dirige. Pídele a tu constructo que prepare una versión para escritorio e iOS. El orquestador de cada enjambre coordina a sus agentes."
            ),
        ),
        Tour::Chief => (
            localized!(th, "One place for decisions.", "Decide en un solo lugar."),
            localized!(
                th,
                "Your construct gathers decisions from every swarm in one Inbox. If an agent needs you to sign in to GitHub to open a pull request, you can do it there. The other agents keep working.",
                "Tu constructo reúne las decisiones de todos los enjambres en una bandeja. Si un agente necesita que inicies sesión en GitHub para abrir una solicitud de cambios, puedes hacerlo allí. Los demás agentes siguen trabajando."
            ),
        ),
        Tour::Routing => (
            localized!(
                th,
                "One construct\nfor every project.",
                "Un constructo para todos tus proyectos."
            ),
            localized!(
                th,
                "Tell your construct what you need in chat or through FTLL MCP. It routes your request to the right project’s swarm.",
                "Dile a tu constructo qué necesitas en el chat o a través de FTLL MCP. Enviará la solicitud al enjambre del proyecto adecuado."
            ),
        ),
        Tour::Builds => (
            localized!(th, "Let another machine build it.", "Compila en otro equipo."),
            localized!(
                th,
                "Send a build to a machine with the right tools. Watch the log in your thread and keep working on this Mac.",
                "Envía la compilación a un equipo con las herramientas adecuadas. Consulta el registro en tu hilo y sigue trabajando en este Mac."
            ),
        ),
        Tour::Issues => (
            localized!(
                th,
                "Agents file their own tickets.",
                "Los agentes crean incidencias."
            ),
            localized!(
                th,
                "If a test is slow or a package breaks isolation, an agent can file an issue without leaving its task. A swarm picks up the ticket, fixes the cause and checks the result.",
                "Si una prueba tarda o un paquete afecta a otros, un agente puede abrir una incidencia sin dejar su tarea. Un enjambre se encarga de resolverla y comprueba el resultado."
            ),
        ),
        Tour::Devices => (
            localized!(th, "Watch your app run.", "Mira tu aplicación en marcha."),
            localized!(
                th,
                "An agent can open an iOS simulator or Android emulator on a device host. Follow its live screen in the thread as the agent tests your changes.",
                "Un agente puede abrir un simulador de iOS o un emulador de Android en un equipo. Sigue la pantalla en directo en el hilo mientras el agente prueba tus cambios."
            ),
        ),
        Tour::Scenes => (
            localized!(th, "Turn a prompt into a scene.", "Describe una escena."),
            localized!(
                th,
                "Ask an agent to build a lighthouse. Orbit the model, compare earlier takes, then tell the agent what to change.",
                "Pide a un agente que construya un faro. Gira alrededor del modelo, compara versiones anteriores y dile al agente qué cambiar."
            ),
        ),
        Tour::Review => (
            localized!(th, "Review the work in place.", "Revisa el trabajo aquí."),
            localized!(
                th,
                "Open a pull request beside the conversation. Follow the changes file by file, leave a comment on a line and send it back to the agent.",
                "Abre una solicitud de cambios junto a la conversación. Revisa cada archivo, comenta una línea y envía el comentario al agente."
            ),
        ),
        Tour::Dreams => (
            localized!(
                th,
                "Your construct dreams at night.",
                "Tu constructo sueña de noche."
            ),
            localized!(
                th,
                "Each night, your construct revisits recent threads and updates your swarms’ notes. You can review its suggestions, keep the useful ones or undo the run.",
                "Cada noche, tu constructo revisa los hilos recientes y actualiza las notas de tus enjambres. Puedes revisar sus sugerencias, conservar las útiles o deshacer la ejecución."
            ),
        ),
        Tour::Sharing => (
            localized!(
                th,
                "Talk to Maya’s construct.",
                "Habla con el constructo de Maya."
            ),
            localized!(
                th,
                "Once Maya connects her construct to yours, you can ask it how her project is going, get a build link or plan a release together.",
                "Cuando Maya conecte su constructo con el tuyo, podrás preguntarle cómo va su proyecto, pedirle una compilación o planificar una versión en conjunto."
            ),
        ),
        Tour::Brief => (
            localized!(th, "Pick up where you left off.", "Retoma el trabajo."),
            localized!(
                th,
                "Your construct summarizes overnight changes in your morning brief. For each decision in your Inbox, it explains what needs your input and recommends a next step.",
                "Tu constructo resume los cambios de la noche en el informe matutino. Para cada decisión de tu bandeja, te explica dónde necesita tu opinión y recomienda el siguiente paso."
            ),
        ),
    };
    let next = primary_action(s).expect("every tour page has a next step");
    col()
        .key(format!("tour-{tour:?}"))
        .w_full()
        .gap(space::X6)
        .children((tour == Tour::Sharing).then(|| {
            text::line(th, localized!(th, "Coming soon", "Próximamente"), brand::CODE)
                .key("tour-coming-soon")
                .color(th.live)
        }))
        .child(paper::tour_title(th, title).key("step-title"))
        .child(paper::lead(th, copy))
        .child(
            row()
                .center_y()
                .gap(space::X3)
                .child(
                    paper::primary(th, next, true, false)
                        .key("onboarding-continue")
                        .on_press(State::onboarding_continue),
                )
                .child(
                    Button::new(th.tr("Back"))
                        .tone(Tone::Quiet)
                        .build(th)
                        .key("onboarding-back")
                        .on_press(State::onboarding_back),
                ),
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
