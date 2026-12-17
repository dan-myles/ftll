//! Home: what the content area shows with no thread open (and behind ⌘K). One headline of where
//! things stand, one primary New thread, then what waits on you, what runs across machines and the
//! latest threads, in fixed columns. With no project yet, how to start.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::queue::{Entry, Kind};
use ftll_protocol::{Thread, ThreadStatus};
use rune::{El, ScrollSpec, Tx, col, el, row};

use crate::app::State;
use crate::sidebar::Glance;
use crate::sidebar::threads::ago;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

/// Threads listed in each section before the rest are left to the sidebar.
const LISTED: usize = 5;

/// One deadline covers all automatic reconnects until the first project list.
#[derive(Default, PartialEq)]
pub(crate) enum FirstContact {
    #[default]
    New,
    Waiting(f64),
    Paused,
    Unreachable,
}

const CONTACT_WAKE: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"ftllhome"));
const CONTACT_WAIT: f64 = 5.0;

/// Whether the main column shows Home, including behind the palette.
pub(crate) fn visible(s: &State) -> bool {
    s.selected.is_none() && conversation_visible(s)
}

/// Home or a conversation occupies the main column.
pub(crate) fn conversation_visible(s: &State) -> bool {
    main_visible(s) && s.organize.index.is_none()
}

pub(crate) fn main_visible(s: &State) -> bool {
    !s.onboarding.open
        && !s.sidebar.settings
        && !s.feedback.open
        && !s.swarms.open
        && !s.machines.open
        && s.pulls.open.is_none()
        && !s.hub.automations.open
        && s.hub.open.is_none()
        && s.queue.open.is_none()
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if s.store.shell.seq.is_some() {
        if let FirstContact::Waiting(_) = s.first_contact {
            tx.cancel_wake(CONTACT_WAKE);
        }
        s.first_contact = FirstContact::New;
        return false;
    }
    match s.first_contact {
        FirstContact::New if s.outbox.is_some() => {
            let due = now + CONTACT_WAIT;
            tx.wake_at_key(CONTACT_WAKE, due);
            s.first_contact = FirstContact::Waiting(due);
        }
        FirstContact::Waiting(due) if now >= due => {
            s.first_contact = FirstContact::Unreachable;
            tx.animated();
            return true;
        }
        _ => {}
    }
    false
}

/// A configured target doesn't tell us which network carried a packet. Name the
/// transport we actually dial.
pub(crate) fn route(config: &ftll_client::ClientConfig) -> String {
    if let Some(remote) = &config.remote {
        let endpoint = &remote.commander;
        let via = if endpoint.contains(':') { "TLS" } else { "iroh" };
        return format!("{via} · {endpoint}");
    }
    let via = if config.addr.ip().is_loopback() {
        "This machine"
    } else {
        "TCP"
    };
    format!("{via} · {}", config.addr)
}

fn contact(s: &State, th: &Theme) -> El {
    use ftll_design::theme::brand;
    if let Some(offer) = crate::app_update::offer(s, th) {
        return offer.max_w(size::MEASURE);
    }
    let target = match &s.store.connection {
        ftll_client::Connection::Connected { machine } => machine.to_string(),
        _ => crate::connection::commander(s),
    };
    let paused = s.first_contact == FirstContact::Paused;
    let failed = s.first_contact == FirstContact::Unreachable;
    let route = s.machines.commander_route.as_deref();
    let direct = route.is_some_and(|r| r.starts_with("iroh · "));
    let address = !failed && !paused && route.is_some() && !direct && !s.machines.fixed_commander;
    let connected = matches!(s.store.connection, ftll_client::Connection::Connected { .. });
    let title = if paused {
        localized!(th, "Connection paused", "Conexión en pausa")
    } else if failed {
        localized!(th, "Can’t reach {target}", "No se puede conectar con {target}")
    } else {
        localized!(th, "Connecting to {target}…", "Conectando con {target}…")
    };
    let explanation = if paused {
        Some(localized!(
            th,
            "Try again to connect to {target}.",
            "Vuelve a intentarlo para conectarte a {target}."
        ))
    } else if failed {
        if s.machines.fixed_commander {
            Some(localized!(
                th,
                "Check that your construct is online.",
                "Comprueba que tu constructo esté en línea."
            ))
        } else {
            Some(localized!(
                th,
                "Check that your construct is online or choose another connection.",
                "Comprueba que tu constructo esté en línea o elige otra conexión."
            ))
        }
    } else if connected {
        Some(localized!(
            th,
            "Loading your projects…",
            "Cargando tus proyectos…"
        ))
    } else if direct {
        Some(localized!(
            th,
            "Looking for a direct connection.",
            "Buscando una conexión directa."
        ))
    } else {
        None
    };
    let actions = row().key("contact-actions").center_y().gap(12.).flex_wrap();
    let actions = if failed || paused || address {
        let retry = theme::button(th, "retry-commander", th.tr("Try again"), Tone::Primary).on_press(
            |s: &mut State| {
                if s.store.shell.seq.is_none() && s.outbox.as_ref().is_some_and(|outbox| outbox.reconnect()) {
                    s.first_contact = FirstContact::New;
                }
            },
        );
        let switch = (!s.machines.fixed_commander).then(|| {
            let (label, tone) = if failed {
                (
                    localized!(th, "Connection settings", "Ajustes de conexión"),
                    Tone::Secondary,
                )
            } else {
                (
                    localized!(th, "Change construct…", "Cambiar de constructo…"),
                    Tone::Quiet,
                )
            };
            theme::button(th, "switch-commander", &label, tone).on_press(State::open_connect)
        });
        if failed {
            Some(actions.children(switch).child(retry))
        } else {
            Some(actions.child(retry).children(switch))
        }
    } else if !connected && s.outbox.is_some() {
        Some(actions.child(
            theme::button(th, "cancel-connection", th.tr("Cancel"), Tone::Secondary).on_press_tx(
                |s: &mut State, tx: &mut Tx| {
                    if s.store.shell.seq.is_none()
                        && s.outbox.as_ref().is_some_and(|outbox| outbox.pause_connecting())
                    {
                        tx.cancel_wake(CONTACT_WAKE);
                        s.first_contact = FirstContact::Paused;
                    }
                },
            ),
        ))
    } else {
        None
    };
    let detail = if failed {
        match &s.store.connection {
            ftll_client::Connection::Disconnected { reason } => Some(reason.clone()),
            _ => s.offline.reason.clone(),
        }
    } else {
        None
    };
    col()
        .key("first-contact")
        .role("status")
        .label(title.clone())
        .w_full()
        .max_w(size::MEASURE)
        .items_center()
        .pb(40.)
        .gap(if address { 20. } else { 16. })
        .child(brand::construct(th, if address { 126. } else { 112. }))
        .child(motion::screen(
            text::para(th, title, if address { text::DIAL } else { text::CONTACT })
                .key(if failed {
                    "contact-unavailable"
                } else if paused {
                    "contact-paused"
                } else {
                    "contact-connecting"
                })
                .color(th.ink)
                .wrap_anywhere(),
        ))
        .children(explanation.map(|words| {
            text::para(th, words, brand::BODY)
                .key("contact-explanation")
                .color(th.ink2)
                .wrap_anywhere()
        }))
        .children(route.filter(|_| address || failed).map(|route| {
            let route = route.strip_prefix("This machine · ").map_or_else(
                || route.to_owned(),
                |addr| format!("{} · {addr}", th.tr("This machine")),
            );
            text::para(th, route, brand::CODE)
                .key("commander-route")
                .color(th.ink2)
                .wrap_anywhere()
        }))
        .children(detail.map(|reason| {
            motion::above_controls(
                th,
                text::para(th, reason, brand::CODE)
                    .key("contact-error")
                    .color(th.ink2)
                    .selectable(true)
                    .wrap_anywhere(),
            )
        }))
        .children(actions)
}

/// The home, under a bar to hold the window by.
pub fn view(s: &State, th: &Theme) -> El {
    // The name and the deadline can change without a shell event.
    if s.store.shell.seq.is_none() {
        return build(s, th).key("empty-place");
    }
    // Rebuilt when what it lists can change, never per frame: the shell, the swarms, the minute.
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        crate::sidebar::list::index(s).version,
        // The commander can change the headline count without changing any thread.
        crate::queue::total(s),
        s.queue.version,
        s.store.hubs.chief.as_ref().and_then(|p| p.project.as_ref()),
        // A thread's status or title changes without moving the list's rows.
        s.store.shell.seq,
        crate::theme::key(th),
        s.sidebar.now() / 60_000,
        s.appearance.look.frame == ftll_design::window::Frame::L,
    )
        .hash(&mut h);
    hash_row_details(s, &mut h);
    for o in &s.orchestrators {
        (&o.id, &o.name, o.waiting, o.paused, o.running).hash(&mut h);
    }
    rune::memo("home", h.finish(), || build(s, th))
}

fn hash_row_details(s: &State, h: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    if let Some(fleet) = &s.store.fleet {
        fleet.home.hash(h);
        for m in &fleet.machines {
            (&m.machine.id, m.machine.display_name()).hash(h);
        }
    }
    for pair in &s.sidebar.limited {
        pair.hash(h);
    }
}

fn build(s: &State, th: &Theme) -> El {
    let shell = &s.store.shell;
    let body = if shell.seq.is_none() {
        contact(s, th)
    } else if shell
        .projects
        .iter()
        .all(|project| project.sidebar.scratch || project.sidebar.archived)
        && s.orchestrators.is_empty()
        && crate::queue::total(s).unwrap_or_default() == 0
    {
        start(s, th)
    } else if shell.threads.is_empty()
        && s.orchestrators.is_empty()
        && crate::queue::total(s).unwrap_or_default() == 0
    {
        // Match the destination of ⌘N, including a pinned project.
        match crate::sidebar::Layout::new(shell, &s.sidebar).projects.first() {
            Some(project) if project.git == Some(false) && !project.sidebar.scratch => {
                let id = project.id.clone();
                let name = &project.name;
                col()
                    .key("first-repo")
                    .w_full()
                    .max_w(size::MEASURE)
                    .gap(space::X3)
                    .child(
                        text::display(th, localized!(th, "Not a git repo", "No es un repositorio Git"))
                            .color(th.ink),
                    )
                    .child(
                        text::para(
                            th,
                            localized!(
                                th,
                                "Initialize Git in {name} to start a thread.",
                                "Inicializa Git en {name} para iniciar un hilo."
                            ),
                            text::READ,
                        )
                        .color(th.ink2),
                    )
                    .child(
                        row().child(
                            theme::button(
                                th,
                                "make-repo",
                                &localized!(th, "Make it a repo", "Crear repositorio"),
                                Tone::Primary,
                            )
                            .on_press(move |s: &mut State| s.new_thread(id.clone())),
                        ),
                    )
            }
            Some(project) => first_thread(th, &project.name),
            None => start(s, th),
        }
    } else {
        overview(s, th)
    };
    // In the L frame its top bar holds the window; other frames need a bar of the home's own.
    let own_bar = s.appearance.look.frame != ftll_design::window::Frame::L;
    col()
        .grow(1.0)
        .w_full()
        .children(own_bar.then(|| glass::bar(th, row().key("empty-bar").window_drag().w_full().h(size::BAR))))
        .child(
            col()
                .key("home-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .px(space::X8)
                .pt(space::X8)
                .pb(space::X8)
                .items_center()
                .child(if shell.seq.is_none() {
                    col().w_full().grow(1.).center().child(body)
                } else {
                    body
                }),
        )
}

/// The first thread can start in an existing repo or a new project.
fn start(s: &State, th: &Theme) -> El {
    let detail = if let Some(home) = crate::machines::home(s) {
        let machine = crate::machines::name_of(s, home);
        localized!(
            th,
            "Add a repository to start a thread, or create a new project on {machine}.",
            "Añade un repositorio para iniciar un hilo o crea un proyecto en {machine}."
        )
    } else {
        localized!(
            th,
            "Add a repository or create a project to start your first thread.",
            "Añade un repositorio o crea un proyecto para iniciar tu primer hilo."
        )
    };
    col()
        .key("empty")
        .w_full()
        .grow(1.)
        .center()
        .pb(space::X10)
        .gap(space::X4)
        .child(brand::construct(th, size::EMPTY_SYMBOL))
        .child(
            text::para(
                th,
                localized!(th, "Start with a repo", "Empieza con un repositorio"),
                text::EMPTY_HEAD,
            )
            .color(th.ink),
        )
        .child(
            text::para(th, detail, brand::BODY.lh(23.))
                .key("detail")
                .max_w(size::EMPTY_COPY)
                .align(rune::Align::Center)
                .color(th.ink3),
        )
        .child(
            row()
                .mt(space::X2 + 2.)
                .gap(space::X3)
                .flex_wrap()
                .child(
                    theme::button(th, "empty-browse", th.tr("Add a repo"), Tone::Primary)
                        .on_press(State::open_clone),
                )
                .child(
                    theme::button(th, "empty-create", th.tr("New project"), Tone::Secondary)
                        .on_press(State::open_new_project),
                ),
        )
}

fn plural(th: &Theme, n: usize, one: &'static str, many: &'static str) -> String {
    format!("{n} {}", th.tr(if n == 1 { one } else { many }))
}

fn new_thread(th: &Theme) -> El {
    theme::button_keys(
        th,
        "home-new-thread",
        th.tr("New thread"),
        Tone::Primary,
        Keys::Text("⌘N"),
    )
    .on_press(|s: &mut State| s.new_thread_here())
}

fn first_thread(th: &Theme, project: &str) -> El {
    crate::thread::thread_placeholder(
        th,
        localized!(th, "Start a thread in {project}", "Inicia un hilo en {project}"),
        localized!(
            th,
            "Ask an agent a question or describe a change.",
            "Haz una pregunta a un agente o describe un cambio."
        ),
        new_thread(th),
    )
    .key("first-thread")
}

/// Where things stand, the one action, and the three lists.
fn overview(s: &State, th: &Theme) -> El {
    let shell = &s.store.shell;
    // One pass over the threads. Every list keeps only its newest few and a count, as that is all
    // it shows. A thread's place in the shell breaks ties in time, as the stable sort that came
    // before did, and tells in O(1) whether a thread waits; waiting's ties keep the Inbox's order.
    let index = crate::sidebar::list::index(s);
    let mut waits_at = vec![false; shell.threads.len()];
    for &at in &index.waiting {
        if let Some(w) = waits_at.get_mut(at) {
            *w = true;
        }
    }
    let mut waiting = Newest::default();
    for (i, t) in index
        .waiting
        .iter()
        .filter_map(|&at| shell.threads.get(at))
        .enumerate()
    {
        waiting.push(i, t);
    }
    let swarms: Vec<&crate::sidebar::orchestrators::Orchestrator> =
        s.orchestrators.iter().filter(|o| o.waits()).collect();
    let waits = crate::sidebar::list::waiting_on_you(s);
    let (mut listed, mut running) = (0, Newest::default());
    let mut on = std::collections::HashSet::new();
    let mut unknown = false;
    let (mut failed, mut recent) = (Newest::default(), Newest::default());
    for (at, t) in shell.threads.iter().enumerate() {
        if t.sidebar.shelf == ftll_protocol::Shelf::Archived || s.sidebar.hidden.contains(&t.id) {
            continue;
        }
        listed += 1;
        // A failed thread isn't waiting on you: its own group, outside the headline's count.
        let failing = s.sidebar.glance(t) == Some(Glance::Failed);
        if failing {
            failed.push(at, t);
        }
        if t.status == ThreadStatus::Running {
            running.push(at, t);
            if let Some(machine) = &t.machine {
                on.insert(machine);
            } else {
                unknown = true;
            }
        } else if !failing
            && !waits_at[at]
            && !matches!(t.sidebar.shelf, ftll_protocol::Shelf::Snoozed { .. })
        {
            recent.push(at, t);
        }
    }
    let (waiting_count, running_count) = (waiting.count, running.count);
    let waiting = waiting.threads();
    let headline = match (waits, running_count) {
        (0, 0) => th.tr("All quiet").to_owned(),
        (0, n) => localized!(th, "{} working", "{} en curso", plural(th, n, "agent", "agents")),
        (1, _) => localized!(th, "1 waiting on you", "1 pendiente"),
        (n, _) => localized!(th, "{n} waiting on you", "{n} pendientes"),
    };
    let projects = shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
        .count();
    let summary = match (waits, running_count) {
        (0, _) | (_, 0) => localized!(
            th,
            "{} in {}",
            "{} en {}",
            plural(th, listed, "thread", "threads"),
            plural(th, projects, "project", "projects")
        ),
        (_, 1) => localized!(th, "One thread is running.", "Hay un hilo en curso."),
        (_, n) if on.len() < 2 || unknown => {
            localized!(th, "{n} threads are running.", "Hay {n} hilos en curso.")
        }
        (_, n) => localized!(
            th,
            "{n} threads are running across {} machines.",
            "Hay {n} hilos en curso en {} equipos.",
            on.len()
        ),
    };
    // A swarm can pause and an alert can arrive without asking for a decision.
    let decisions = match s.store.queue.as_ref() {
        Some(q) => {
            q.entries.len() == waits
                && q.entries.iter().all(|e| {
                    matches!(e.kind, Kind::Approval | Kind::Question) || !e.options.is_empty() || e.other
                })
        }
        None => swarms.is_empty(),
    };
    let title = match (decisions, waits) {
        (_, 0) => headline.clone(),
        (true, 1) => localized!(th, "One decision needs you.", "Hay una decisión pendiente."),
        (true, n) => localized!(th, "{n} decisions need you.", "Hay {n} decisiones pendientes."),
        (false, 1) => localized!(th, "One item in your Inbox.", "Hay un elemento en tu bandeja."),
        (false, n) => localized!(th, "{n} items in your Inbox.", "Hay {n} elementos en tu bandeja."),
    };
    let head = row()
        .key("home-head")
        .w_full()
        .center_y()
        .gap(space::X6)
        .flex_wrap()
        .child(
            row()
                .center_y()
                .gap(space::X6)
                .grow(1.)
                .shrink()
                .min_w(size::MACHINE)
                .child(brand::construct(th, size::HOME_SYMBOL))
                .child(
                    col()
                        .key("home-headline")
                        .role("status")
                        .label(headline)
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(space::X1)
                        .child(motion::words(
                            th,
                            text::para(th, title.clone(), text::HOME_HEAD)
                                .key(format!("headline-{title}"))
                                .color(th.ink),
                        ))
                        .child(motion::words(
                            th,
                            text::para(th, summary.clone(), brand::BODY)
                                .key(format!("summary-{summary}"))
                                .color(th.ink3)
                                .wrap_anywhere(),
                        )),
                ),
        )
        .child(new_thread(th));
    let now = s.sidebar.now();
    let mut list = col()
        .key("empty")
        .w_full()
        .max_w(size::HOME_WIDTH)
        .pt(space::X4 + 2.)
        .child(head);
    // The queue and the badge describe the same requests. Until it arrives, the
    // sidebar has the local threads and swarms that can already be opened.
    if waits > 0 {
        let mut review = col()
            .key("home-waiting")
            .w_full()
            .border_sides(glass::BOTTOM, th.line);
        if let Some(q) = &s.store.queue {
            for entry in q.entries.iter().take(LISTED) {
                review = review.child(request(s, th, entry));
            }
            if waits > q.entries.len().min(LISTED) {
                review = review.child(
                    row().py(space::X2).child(
                        theme::button(
                            th,
                            "home-inbox",
                            &localized!(th, "Open Inbox", "Abrir bandeja"),
                            Tone::Quiet,
                        )
                        .on_press_tx(|s: &mut State, tx: &mut Tx| {
                            s.sidebar.closed = false;
                            s.show_view(crate::sidebar::View::Inbox, tx);
                        }),
                    ),
                );
            }
        } else {
            for swarm in swarms {
                review = review.child(swarm_row(th, swarm));
            }
            for thread in waiting {
                review = review.child(row_for(s, th, thread, now, "home-waiting"));
            }
            if waiting_count > LISTED {
                review = review.child(more(th, waiting_count));
            }
        }
        list = list.child(motion::above_controls(th, review.mt(space::X8)));
    }
    for (key, name, threads) in [
        ("home-running", th.tr("Running").to_owned(), running),
        ("home-failed", th.tr("Failed").to_owned(), failed),
        (
            "home-recent",
            localized!(th, "Recent threads", "Hilos recientes"),
            recent,
        ),
    ] {
        if threads.count == 0 {
            continue;
        }
        let heading = motion::moves(row())
            .key(key)
            .w_full()
            .center_y()
            .child(text::line(th, name, text::HOME_SECTION).color(th.ink))
            .child(el().grow(1.))
            .child(motion::count(
                th,
                format!("{key}.count"),
                plural(th, threads.count, "thread", "threads"),
                text::NEW_THREAD_TIME,
                th.ink3,
            ));
        // Keep each row in the page's coordinates. A section moving up
        // while a new thread pushes its rows down must not move them twice.
        list = list
            .child(motion::above_controls(th, heading.mt(space::X8)))
            .children(
                threads
                    .shown
                    .iter()
                    .map(|(_, _, thread)| row_for(s, th, thread, now, key)),
            )
            .children(
                (threads.count > LISTED)
                    .then(|| motion::moves(more(th, threads.count)).key(format!("{key}-more"))),
            );
    }
    list
}

fn more(th: &Theme, count: usize) -> El {
    text::line(
        th,
        localized!(
            th,
            "{} more in the sidebar",
            "{} más en la barra lateral",
            count - LISTED
        ),
        text::UI,
    )
    .color(th.ink3)
    .pl(icon::SIZE + space::X3)
}

fn request(s: &State, th: &Theme, entry: &Entry) -> El {
    let asker = crate::queue::asker(s, entry);
    let ask = crate::queue::ask_line(s, entry);
    let place = crate::queue::place(s, entry);
    let detail = if place.is_empty() {
        ask
    } else {
        format!("{ask} · {place}")
    };
    let key = entry.key.clone();
    motion::unfold_late(
        row()
            .key(format!("home-request-{}", entry.key))
            .w_full()
            .py(space::X4 + 2.)
            .gap(space::X3)
            .center_y()
            .border_sides(glass::TOP, th.line)
            .child(
                el().w(icon::SIZE)
                    .center()
                    .child(parts::mark(th, Status::Waiting)),
            )
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .shrink()
                    .child(text::clipped(th, &asker, text::HOME_ROW).color(th.ink))
                    .child(
                        text::clipped(th, &detail, text::LIST_TITLE)
                            .color(th.ink3)
                            .help(detail.clone()),
                    ),
            )
            .child(
                theme::button(
                    th,
                    &format!("home-review-{}", entry.key),
                    th.tr("Review"),
                    Tone::Secondary,
                )
                .label(format!("{} · {asker} · {detail}", th.tr("Review")))
                .on_press(move |s: &mut State| s.review_inbox_request(&key)),
            ),
    )
}

/// The newest [`LISTED`] threads of a list, newest first (a tie goes to the earlier place in the
/// shell), and how many the list holds.
#[derive(Default)]
struct Newest<'a> {
    shown: Vec<(std::cmp::Reverse<i64>, usize, &'a Thread)>,
    count: usize,
}

impl<'a> Newest<'a> {
    fn push(&mut self, at: usize, thread: &'a Thread) {
        self.count += 1;
        let key = (std::cmp::Reverse(thread.updated_at), at);
        if self.shown.len() == LISTED
            && self
                .shown
                .last()
                .is_some_and(|&(time, place, _)| key >= (time, place))
        {
            return;
        }
        let i = self
            .shown
            .partition_point(|&(time, place, _)| (time, place) < key);
        self.shown.insert(i, (key.0, key.1, thread));
        self.shown.truncate(LISTED);
    }

    fn threads(&self) -> Vec<&'a Thread> {
        self.shown.iter().map(|&(.., t)| t).collect()
    }
}

/// The mark and the time keep their columns when a recent thread starts working.
fn channel(th: &Theme, key: String, title: &str, status: Option<Status>, meta: String, time: String) -> El {
    let detail = status.is_some();
    row()
        .key(key)
        .trace_name(ftll_design::audit::render::HOME_ROW_TRACE)
        .w_full()
        .h(if detail {
            size::HOME_DETAIL
        } else {
            size::HOME_RECENT
        })
        .center_y()
        .gap(space::X3 + 1.)
        .border_sides(glass::TOP, th.line)
        .child(el().w(icon::SIZE).center().child(match status {
            Some(st) => parts::mark(th, st),
            None => icon::icon(&icon::GIT_BRANCH, th.ink3),
        }))
        .child(
            col()
                .w(0.)
                .grow(1.)
                .shrink()
                .gap(space::X1 - 1.)
                .child(
                    text::clipped(th, title, text::HOME_ROW)
                        .color(th.ink)
                        .help(title.to_owned()),
                )
                .children(detail.then(|| {
                    motion::words(
                        th,
                        text::clipped(th, &meta, text::NEW_THREAD_META)
                            .key(format!("home-detail-{}", rune::memo::digest(&meta).0))
                            .color(th.ink3)
                            .help(meta.clone()),
                    )
                })),
        )
        .children((!detail).then(|| {
            text::clipped(th, meta, text::NEW_THREAD_TIME)
                .color(th.ink3)
                .max_w(size::MACHINE)
                .shrink()
        }))
        .child(
            text::clipped(th, &time, text::NEW_THREAD_TIME)
                .color(th.ink3)
                .max_w(size::MACHINE)
                .shrink()
                .help(time.clone()),
        )
}
/// A swarm that waits on you: its name with the waiting mark, then why. Opens its page.
fn swarm_row(th: &Theme, swarm: &crate::sidebar::orchestrators::Orchestrator) -> El {
    // Named swarms (H7): a named one opens its own page.
    let opens = swarm.clone();
    let why = if swarm.paused {
        th.tr("Swarm · paused").to_owned()
    } else if swarm.waiting == 1 {
        localized!(th, "Swarm · 1 waiting on you", "Enjambre · 1 pendiente")
    } else {
        localized!(
            th,
            "Swarm · {} waiting on you",
            "Enjambre · {} pendientes",
            swarm.waiting
        )
    };
    // Motion (A1): a swarm that starts waiting on you rises into the list.
    motion::hover(
        motion::enter(channel(
            th,
            format!("home-swarm-{}", swarm.id),
            &swarm.name,
            Some(Status::Waiting),
            why,
            String::new(),
        ))
        .role("button")
        .focusable(true)
        .label(swarm.name.clone())
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| opens.open(s))
}

/// Translate only the satellite's verbs. Keep the file or command as sent.
fn activity(th: &Theme, line: &str) -> String {
    if th.language == theme::Language::Spanish {
        if let Some((verb, detail)) = line.split_once(' ') {
            match verb {
                "Reading" => return format!("Leyendo {detail}"),
                "Writing" => return format!("Escribiendo {detail}"),
                "Running" if line != "Running code" => return format!("Ejecutando {detail}"),
                _ => {}
            }
        }
        return crate::i18n::spanish(line).unwrap_or(line).to_owned();
    }
    line.to_owned()
}

/// A thread's row: its title with its state mark at the left, then its project, what it needs or
/// where it runs, and how long ago at the right end. Opens it.
/// `section` keys the row (`home-running-thread-t-1`): one key per place, so a thread that moves
/// between sections never shares one with the row it leaves behind.
fn row_for(s: &State, th: &Theme, thread: &Thread, now: i64, section: &str) -> El {
    let glance = s.sidebar.glance(thread);
    let status = match glance {
        Some(g) if g.waits() => Some(Status::Waiting),
        Some(Glance::Failed) => Some(Status::Failed),
        _ if thread.status == ThreadStatus::Running => Some(Status::Running),
        _ => None,
    };
    let meta = if thread.status == ThreadStatus::Running
        && let Some(line) = &thread.activity
    {
        activity(th, line)
    } else {
        let project =
            crate::sidebar::project_label(s, &thread.project).unwrap_or_else(|| th.tr("Scratch").to_owned());
        match glance
            .filter(|g| *g != Glance::Failed)
            .and_then(|g| g.words(th.language))
        {
            Some(words) => format!("{project} · {words}"),
            None => project,
        }
    };
    let age = ago(th.language, now, thread.updated_at);
    let time = match (&thread.status, &thread.machine) {
        (ThreadStatus::Running, Some(id)) => format!("{}  {age}", crate::machines::name_of(s, id)),
        _ => age,
    };
    let id = thread.id.clone();
    // Fade in on the final baseline once the row below has made room.
    // A thread changing sections keeps one identity across the two lists.
    let entry = channel(
        th,
        format!("{section}-thread-{}", thread.id),
        &thread.title,
        status,
        meta,
        time,
    );
    let entry = if th.reduced_motion {
        motion::replace(entry)
    } else {
        let mut reveal = rune::Transition::opacity();
        reveal.insertion.opacity_window = (0.5, 1.0);
        entry
            .transition(reveal)
            .transition_motion(motion::ENTER, rune::Anim::INSTANT)
            .motion_intent(rune::MotionIntent::CUT)
    };
    // When the Inbox grows, move the headings and rows on the same spring.
    // A faster hover spring on the row would carry it through the next heading.
    motion::moves(entry)
        .hover_motion(motion::HAND, motion::HAND)
        .hover_fill(th.hover)
        .fill(th.base)
        .matched(format!("home-thread-{}", thread.id))
        // A cross-section move spans the page, well beyond a hover wash.
        .matched_motion(motion::GLIDE)
        .press_fill(th.select)
        .role("button")
        .focusable(true)
        .label(thread.title.clone())
        .hit()
        .on_press(move |s: &mut State| s.open_thread(id.clone()))
}

/// Keep the search out of the draft's edit loop. A Git status can arrive after the shell.
pub(crate) fn recent(s: &State, th: &Theme, current: &Thread, project: &str) -> El {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let now = s.sidebar.now();
    (
        &current.id,
        &current.project,
        project,
        crate::sidebar::list::index(s).version,
        s.store.shell.seq,
        theme::key(th),
        now / 60_000,
    )
        .hash(&mut h);
    hash_row_details(s, &mut h);
    for (id, git) in &s.store.git {
        (id, &git.branch, &git.head).hash(&mut h);
    }
    rune::memo("project-recents", h.finish(), || {
        let mut newest = Newest::default();
        for (at, thread) in s.store.shell.threads_in(&current.project).enumerate() {
            if thread.id != current.id
                && !s.sidebar.hidden.contains(&thread.id)
                && !matches!(
                    thread.sidebar.shelf,
                    ftll_protocol::Shelf::Archived | ftll_protocol::Shelf::Snoozed { .. }
                )
            {
                newest.push(at, thread);
            }
        }
        if newest.count == 0 {
            return el();
        }
        let title = localized!(th, "Recent in {project}", "Recientes en {project}");
        col()
            .key("project-recents")
            .w_full()
            .child(
                text::clipped(th, title, text::HOME_SECTION)
                    .color(th.ink)
                    .mb(space::X3 + 1.),
            )
            .children(
                newest
                    .shown
                    .iter()
                    .take(3)
                    .map(|&(_, _, t)| recent_row(s, th, t, now)),
            )
    })
}

fn recent_row(s: &State, th: &Theme, thread: &Thread, now: i64) -> El {
    let glance = s.sidebar.glance(thread);
    let mark = glance
        .filter(|g| g.shows_mark())
        .map_or_else(|| icon::icon(&icon::GIT_BRANCH, th.ink3), |g| g.mark(th));
    let detail = glance
        .and_then(|g| g.words(th.language))
        .map(|w| w.into_owned())
        .unwrap_or_else(|| {
            let machine = thread.machine.as_ref().map(|id| crate::machines::name_of(s, id));
            let branch = s
                .store
                .git
                .get(&thread.id)
                .and_then(|g| g.branch.as_ref().or(g.head.as_ref()));
            match (machine, branch) {
                (Some(m), Some(b)) => format!("{m} · {b}"),
                (Some(m), None) => m,
                (None, Some(b)) => b.clone(),
                (None, None) => thread.backend.clone(),
            }
        });
    let id = thread.id.clone();
    motion::hover(
        row()
            .key(format!("recent-thread-{id}"))
            .press_fill(th.select)
            .role("button")
            .label(format!("{} · {detail}", thread.title))
            .focusable(true)
            .hit()
            .w_full()
            .h(size::NEW_THREAD_ROW)
            .center_y()
            .gap(space::X3 + 1.)
            .border_sides(glass::TOP, th.line)
            .child(el().w(icon::SIZE).center().child(mark))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .shrink()
                    .gap(space::X1 - 1.)
                    .child(
                        text::clipped(th, &thread.title, text::NEW_THREAD_TITLE)
                            .color(th.ink)
                            .help(thread.title.clone()),
                    )
                    .child(text::clipped(th, detail, text::NEW_THREAD_META).color(th.ink3)),
            )
            .child(
                text::line(
                    th,
                    ago(th.language, now, thread.updated_at),
                    text::NEW_THREAD_TIME,
                )
                .color(th.ink3),
            ),
        th.hover,
    )
    .on_press(move |s: &mut State| {
        if !s.has_unsent_draft() {
            s.open_thread(id.clone());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{LISTED, Newest};
    use ftll_protocol::Thread;

    /// The few a list shows are the newest a stable sort by time would show first, ties to the
    /// earlier place, for lists shorter and longer than what it shows, with many ties.
    #[test]
    fn newest_keeps_what_a_sort_shows() {
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        for len in [0, 1, LISTED - 1, LISTED, LISTED + 1, 40, 300] {
            let threads: Vec<Thread> = (0..len)
                .map(|n| {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    let mut t: Thread = serde_json::from_value(serde_json::json!({
                        "id": format!("t{n}"), "project": "p", "title": "", "backend": "opencode",
                        "created_at": 0, "updated_at": (rng % 7) as i64, "status": "idle",
                    }))
                    .unwrap();
                    t.title = format!("{n}");
                    t
                })
                .collect();
            let mut newest = Newest::default();
            for (at, t) in threads.iter().enumerate() {
                newest.push(at, t);
            }
            let mut sorted: Vec<&Thread> = threads.iter().collect();
            sorted.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
            sorted.truncate(LISTED);
            let ids = |l: &[&Thread]| l.iter().map(|t| t.id.to_string()).collect::<Vec<_>>();
            assert_eq!(ids(&newest.threads()), ids(&sorted), "{len} threads");
            assert_eq!(newest.count, len);
        }
    }
}
