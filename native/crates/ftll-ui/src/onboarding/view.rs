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

mod accounts;
mod agent;
mod imports;
mod machine_step;
mod project_step;

const SECONDS_W: f32 = 48.0;
const SLOT_PROGRESS: u32 = id::HOST;

pub(super) fn diagram(s: &State) -> Diagram {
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
    let width = if simple || matches!(ob.step, Step::Agent | Step::Machines) {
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
    } else if s.login_page_open() {
        login_page(s, th)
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
            .child(paper::topology(
                th,
                scene,
                (panel_w, h),
                &mac,
                &commander,
                |link| {
                    let mut links = ob.links.borrow_mut();
                    let index = links.iter().position(|(id, _)| *id == link).unwrap_or_else(|| {
                        links.push((link, link.load()));
                        links.len() - 1
                    });
                    links[index].1.strand(th, s.motion.waker.as_ref())
                },
            ))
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
    } else if s.login_page_open() {
        if ob.installing_service.is_some() {
            "registering"
        } else {
            "login"
        }
    } else if ready {
        "ready"
    } else if ob.starting.is_some() || ob.started || ob.running() {
        "running"
    } else {
        match ob.step {
            Step::Accounts => accounts::form(s),
            Step::Project if !ob.another_repo && super::chosen_project(s).is_some() => "chosen",
            Step::Import if ob.imported.is_some() => "imported",
            Step::Machines if ob.joined_machine().is_some() => "joined",
            Step::Machines if ob.pairing.is_some() => "invitation",
            _ => "form",
        }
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
    if s.onboarding.starting.is_some() || s.onboarding.started {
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
    if let Some(since) = ob.starting.or_else(|| ob.started.then_some(ob.state.since)) {
        return agent::starting(s, th, since);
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
/// construct. A discovery reply time is separate from a connected link’s RTT.
fn pair(s: &State, th: &Theme) -> El {
    let connect = s.machines.connect.as_ref().expect("connect step");
    if let Some((title, body)) = crate::app_update::pairing(s, th) {
        return motion::screen(
            col()
                .key("connect-step")
                .w_full()
                .gap(28.)
                .child(paper::heading(th, title))
                .child(body),
        );
    }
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
        .child(motion::words(
            th,
            header(th, title, lead).key(format!("connect-heading-{nearby}")),
        ));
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
        .child(motion::words(th, button));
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
            let key = id.fmt_short().to_string();
            let duplicate = connect
                .nearby
                .iter()
                .any(|other| other.id != id && other.name == name);
            let mut label = localized!(th, "Ask {name} to join", "Solicitar acceso a {name}");
            label.push_str(&format!(", {key}"));
            let time = n.discovery_time.map(|delay| {
                let ms = if delay.as_millis() == 0 {
                    "<1".to_owned()
                } else {
                    delay.as_millis().to_string()
                };
                let hint = localized!(
                    th,
                    "Discovery reply in {ms} ms",
                    "Respuesta de detección en {ms} ms"
                );
                label.push_str(&format!(", {hint}"));
                row()
                    .key(format!("discovery-time-{id}"))
                    .gap(5.)
                    .center_y()
                    .help(hint)
                    .child(text::line(th, ms, brand::pixel(16., 400., 16.)).color(th.ink2))
                    .child(text::line(th, "ms", brand::geist(12.5, 400., 16.)).color(th.ink2))
            });
            let show_key = duplicate || time.is_none();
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
                    .label(label)
                    .px(10.)
                    .radius(brand::RADIUS_CARD)
                    .child(
                        text::clipped(th, name, brand::BODY)
                            .color(th.ink)
                            .grow(1.)
                            .shrink()
                            .min_w(0.),
                    )
                    .children(show_key.then(|| {
                        motion::words(
                            th,
                            text::line(th, key, brand::CODE)
                                .key(format!("nearby-key-{id}"))
                                .color(th.ink2),
                        )
                    }))
                    .children(time.map(|line| motion::words(th, line)))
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
    // A paste trades the list and field's positions. Keep the secure
    // field mounted and retire the old list before the field crosses it.
    let found = motion::after_room(col().key(format!("nearby-place-{nearby}")).w_full().child(found));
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
    if step == Step::Accounts {
        if let Some(body) = accounts::browser(s, th) {
            return body;
        }
        if accounts::managing(s)
            && let Some(body) = crate::settings::accounts_view::sheet(s, th)
        {
            return col().key("step-Connect").w_full().child(body.w_full());
        }
    }
    let (_, title, lead, content, primary) = match step {
        Step::Accounts => connect(s, th),
        Step::Commander => commander(s, th),
        Step::Agent => agent::page(s, th),
        Step::Import => imports::page(s, th),
        Step::Tools => tools(s, th),
        Step::Project => project_step::page(s, th),
        Step::Machines => machine_step::page(s, th),
        Step::Done | Step::Welcome => unreachable!("separate setup pages"),
    };
    let key = if s.onboarding.connect() {
        "step-Connect".to_owned()
    } else {
        format!("step-{step:?}")
    };
    let heading = if matches!(step, Step::Accounts | Step::Machines) {
        let key = format!("{step:?}-title.{title}");
        motion::words(th, header(th, title, lead).key(key))
    } else {
        header(th, title, lead)
    };
    col()
        .key(key)
        .w_full()
        .gap(space::X6)
        .child(heading)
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
    if s.login_page_open() {
        return Some(if s.onboarding.installing_service.is_some() {
            localized!(s, "Hide", "Ocultar")
        } else {
            s.tr("Continue").to_owned()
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
        Step::Agent => agent::page(s, &th),
        Step::Import => imports::page(s, &th),
        Step::Tools => tools(s, &th),
        Step::Project => project_step::page(s, &th),
        Step::Machines => machine_step::page(s, &th),
        Step::Done => return None,
    };
    page.4.map(|(label, _)| label)
}

/// The foot row: the one filled action, Back, and Skip where it is safe.
fn foot(s: &State, th: &Theme, primary: Option<(String, bool)>) -> El {
    let ob = &s.onboarding;
    let busy = ob.running();
    if let Some((label, enabled)) = &primary {
        match ob.step {
            Step::Import | Step::Tools => return imports::foot(s, th, label.clone(), *enabled),
            Step::Project => return project_step::foot(s, th, label.clone(), *enabled),
            Step::Machines => return machine_step::foot(s, th, label.clone()),
            Step::Agent => return agent::foot(s, th, label.clone()),
            Step::Accounts if accounts::choosing(s) => {
                return accounts::foot(s, th, label.clone(), *enabled && !busy);
            }
            _ => {}
        }
    }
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

/// An option row: a title, a line under it, and the check on the chosen one.
fn option(th: &Theme, key: &str, chosen: bool, title: &str, detail: &str) -> El {
    let r = row()
        .key(key.to_owned())
        .role("radio")
        .checked(chosen)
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
        glass::lit(th, r).child(motion::appear(
            parts::glyph(parts::Glyph::Check, th.ink).key("chosen"),
        ))
    } else {
        motion::hover(r.hit(), th.hover)
            .press_fill(th.select)
            .child(el().size(size::GLYPH, size::GLYPH))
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
                &localized!(th, "Let FTLL manage it", "Dejar que FTLL lo gestione"),
                &localized!(
                    th,
                    "Install and start Executor here.",
                    "Instalar e iniciar Executor aquí."
                ),
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::Executor)),
        )
        .child(
            option(
                th,
                "tools-per-machine",
                !use_executor,
                &localized!(th, "Leave it off", "Dejarlo desactivado"),
                &localized!(
                    th,
                    "Keep MCP servers per machine. You can enable Executor later.",
                    "Mantén los servidores MCP en cada equipo. Puedes activar Executor más tarde."
                ),
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::PerMachine)),
        );
    let running = executor_running(ob.executor.as_ref());
    let mut content = col().w_full().gap(space::X5).child(options);
    if use_executor {
        if ob.installing.busy() {
            let status = ob.executor.as_ref();
            let managed = status.is_some_and(|x| x.mode == executor::Mode::Managed);
            let installed = status.is_some_and(|x| x.state != executor::State::NotInstalled) && managed;
            let (stage, description) = if running {
                (
                    3,
                    localized!(
                        th,
                        "Sharing the tools with your fleet",
                        "Compartiendo las herramientas con tu flota"
                    ),
                )
            } else if installed {
                (2, localized!(th, "Starting Executor", "Iniciando Executor"))
            } else if managed {
                (
                    1,
                    localized!(th, "Installing dependencies", "Instalando dependencias"),
                )
            } else {
                (0, localized!(th, "Configuring Executor", "Configurando Executor"))
            };
            return (
                th.tr("Tools"),
                localized!(th, "Installing Executor…", "Instalando Executor…"),
                localized!(
                    th,
                    "Your construct will start the service when the installation finishes.",
                    "Tu constructo iniciará el servicio al terminar la instalación."
                ),
                staged_track(s, th, &description, ob.installing.since, stage as f32 / 4.),
                Some((localized!(th, "Hide", "Ocultar"), true)),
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
            content = content.child(motion::above_controls(th, glass::well(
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
            )));
        }
    }
    if ob.executor_ask.busy() {
        content = content.child(running_track(
            s,
            th,
            &localized!(th, "Checking Executor", "Comprobando Executor"),
            ob.executor_ask.since,
        ));
    }
    let action = match (use_executor, running) {
        (false, _) => th.tr("Continue"),
        (true, true) => th.tr("Continue"),
        (true, false) => th.tr("Install and continue"),
    };
    (
        th.tr("Tools"),
        localized!(th, "Set up Executor.", "Configura Executor."),
        localized!(
            th,
            "Executor makes connected tools available to agents. Keys stay on {name}.",
            "Executor permite que los agentes usen las herramientas conectadas. Las claves se quedan en {name}."
        ),
        content,
        Some((action.into(), true)),
    )
}

pub(super) fn can_add_account(s: &State) -> bool {
    s.onboarding.connect()
        && !s.onboarding.more_accounts
        && shows_saved_accounts(s)
        && s.settings
            .accounts
            .list
            .as_ref()
            .is_some_and(|list| !list.is_empty())
}

pub(super) fn shows_saved_accounts(s: &State) -> bool {
    accounts::choosing(s) && !accounts::managing(s)
}

fn connect(s: &State, th: &Theme) -> Page {
    use crate::settings::accounts as acc;
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    let accounts = &s.settings.accounts;
    let choosing = accounts::choosing(s);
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
            crate::settings::view::sign_in_body(s, th, flow),
            None,
        );
    }
    let body = if choosing {
        accounts::picker(s, th)
    } else {
        crate::settings::accounts_view::add_body(s, th, true)
    };
    // Dogfood follow-ups (F3): the first account made the default model its own.
    let endpoint = accounts::first_endpoint(s).is_some();
    let first_model = crate::settings::first_model::line(s)
        .filter(|_| !endpoint && !list.is_empty())
        .map(|line| motion::unfold_late(crate::settings::accounts_view::first_model_line(th, line)));
    let content = col().w_full().gap(space::X6).children(first_model).child(body);
    let primary = if choosing && list.is_empty() {
        if accounts::free_models(s) {
            localized!(th, "Use free models", "Usar modelos gratuitos")
        } else {
            localized!(th, "Continue without an account", "Continuar sin cuenta")
        }
    } else if list.is_empty() && !acc::filled(s) {
        th.tr("Continue without one").into()
    } else {
        th.tr("Continue").into()
    };
    let (title, lead) = if endpoint {
        (
            localized!(th, "Your model is ready.", "Tu modelo está listo."),
            crate::settings::first_model::line(s).unwrap_or_default(),
        )
    } else if !choosing {
        (th.tr("Connect an account").into(), String::new())
    } else if list.is_empty() {
        (
            localized!(th, "Add a subscription.", "Añade una suscripción."),
            localized!(
                th,
                "Add the accounts you want to use. You choose which account each thread uses.",
                "Añade las cuentas que quieras usar. Tú eliges qué cuenta usa cada hilo."
            ),
        )
    } else if s.onboarding.more_accounts {
        (
            localized!(th, "Add another account.", "Añade otra cuenta."),
            localized!(
                th,
                "Add another account to your construct. You can switch accounts when you choose.",
                "Añade otra cuenta a tu constructo. Puedes cambiar de cuenta cuando quieras."
            ),
        )
    } else {
        (
            localized!(th, "Your subscriptions.", "Tus suscripciones."),
            localized!(
                th,
                "You choose which account to use. If you reach a limit, switch accounts or wait for it to reset.",
                "Tú eliges qué cuenta usar. Si llegas a un límite, cambia de cuenta o espera a que se restablezca."
            ),
        )
    };
    (
        th.tr("Accounts"),
        title,
        lead,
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

fn ssh_button(th: &Theme) -> El {
    Button::new(th.tr("Add over SSH"))
        .tone(Tone::Quiet)
        .build(th)
        .key("machine-add-ssh")
        .on_press(State::open_ssh)
}

fn ready_page(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    let title = if ob.paired {
        localized!(th, "You’re in.", "Ya estás dentro.")
    } else {
        localized!(th, "FTLL is ready.", "FTLL está listo.")
    };
    let (lead, summary) = if ob.paired {
        let connected = matches!(s.store.connection, ftll_client::Connection::Connected { .. });
        let lead = if connected {
            let name = machine(s);
            localized!(
                th,
                "Connected to your construct on {name}. FTLL is experimental. Take a quick tour to see where agents run and how to follow their work.",
                "Conectado a tu constructo en {name}. FTLL es experimental. Haz un recorrido breve para ver dónde se ejecutan los agentes y cómo seguir su trabajo."
            )
        } else {
            localized!(
                th,
                "This Mac is paired. Waiting for your construct to reconnect.",
                "Este Mac está emparejado. Esperando a que tu constructo vuelva a conectarse."
            )
        };
        (
            paper::lead(th, lead).key(format!("paired-lead.{connected}")),
            None,
        )
    } else {
        let (lead, rows) = accounts::ready(s, th);
        (lead, Some(rows))
    };
    let open = if !ob.paired && ob.map_after_setup {
        localized!(th, "Open fleet map", "Abrir mapa de la flota")
    } else if !ob.paired
        && let Some(p) = super::chosen_project(s)
    {
        localized!(th, "Open {}", "Abrir {}", p.name)
    } else {
        th.tr("Open FTLL").into()
    };
    let busy = ob.running();
    col()
        .key("step-Done")
        .w_full()
        .gap(size::ROW)
        .child(
            col()
                .w_full()
                .gap(14.)
                .child(
                    if ob.paired {
                        paper::greeting(th, title)
                    } else {
                        paper::heading(th, title)
                    }
                    .key("step-title"),
                )
                .child(motion::words(th, lead)),
        )
        .children(summary)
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
        Tour::Autopilot => (
            localized!(
                th,
                "Autopilot for pull requests.",
                "Autopilot para solicitudes de cambios."
            ),
            localized!(
                th,
                "Turn it on for a pull request. The thread’s agent fixes failed checks, handles review feedback and rebases. Your construct brings risky decisions to your Inbox. Autopilot stops at review by default.",
                "Actívalo en una solicitud de cambios. El agente del hilo corrige las comprobaciones fallidas, atiende los comentarios y hace rebase. Tu constructo envía las decisiones de riesgo a tu bandeja. Por defecto, Autopilot espera a que revises los cambios."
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
fn hide_setup(th: &Theme) -> El {
    paper::primary(th, localized!(th, "Hide", "Ocultar"), true, true)
        .key("setup-hide")
        .label(localized!(
            th,
            "Minimize FTLL while setup continues",
            "Minimizar FTLL mientras continúa la configuración"
        ))
        .on_press_tx(|_: &mut State, tx: &mut Tx| tx.minimize())
}

fn login_page(s: &State, th: &Theme) -> El {
    let form = col().key("step-Done").w_full().gap(28.);
    if let Some(since) = s.onboarding.installing_service {
        return form
            .child(header(
                th,
                localized!(
                    th,
                    "Setting up automatic start…",
                    "Configurando el inicio automático…"
                ),
                localized!(
                    th,
                    "FTLL is registering the login service on this Mac.",
                    "FTLL está registrando el servicio de inicio de sesión en este Mac."
                ),
            ))
            .child(running_track(
                s,
                th,
                &localized!(th, "Registering service…", "Registrando el servicio…"),
                since,
            ))
            .child(row().child(hide_setup(th)));
    }
    let on = s.login_chosen();
    let name = machine(s);
    let title = localized!(th, "Start at login", "Iniciar al iniciar sesión");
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
            "FTLL starts when you open this app and stops when you log out.",
            "FTLL se inicia al abrir esta app y se detiene al cerrar sesión."
        )
    };
    form.child(header(
        th,
        localized!(th, "Start FTLL at login?", "¿Iniciar FTLL al iniciar sesión?"),
        localized!(
            th,
            "Start your construct when you sign in to this Mac.",
            "Inicia tu constructo cuando accedas a este Mac."
        ),
    ))
    .child(
        col()
            .w_full()
            .gap(14.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .py(16.)
                    .gap(12.)
                    .border_sides([1., 0., 1., 0.], th.line)
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(4.)
                            .child(text::para(th, title.clone(), brand::BODY).color(th.ink))
                            .child(
                                text::para(
                                    th,
                                    localized!(
                                        th,
                                        "Keep {name} available after a restart.",
                                        "Mantén {name} disponible tras reiniciar."
                                    ),
                                    brand::geist(13., 400., 18.),
                                )
                                .color(th.ink2),
                            ),
                    )
                    .child(
                        parts::switch(th, "done-login", on)
                            .checked(on)
                            .label(title)
                            .on_press(|s: &mut State| {
                                s.onboarding.login = Some(!s.login_chosen());
                            }),
                    ),
            )
            .child(motion::above_controls(
                th,
                prose(th, &detail, brand::geist(13., 400., 18.), th.ink2)
                    .wrap()
                    .key(format!("login-detail-{on}")),
            )),
    )
    .children(error(s, th))
    .child(
        row()
            .gap(12.)
            .center_y()
            .child(action(th, th.tr("Continue").into(), true, true))
            .child(
                theme::button(
                    th,
                    "login-later",
                    &localized!(th, "Later", "Más tarde"),
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| {
                    s.onboarding.login = Some(false);
                    s.onboarding_continue();
                }),
            ),
    )
}
