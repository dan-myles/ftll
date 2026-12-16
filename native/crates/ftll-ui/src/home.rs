//! Home: what the content area shows with no thread open (and behind ⌘K). One headline of where
//! things stand, one primary New thread, then what waits on you, what runs across machines and the
//! latest threads, in fixed columns. With no project yet, how to start.

use crate::i18n::Translate;
use ftll_protocol::{Thread, ThreadStatus};
use rune::{El, ScrollSpec, Tx, col, el, row};

use crate::app::State;
use crate::sidebar::Glance;
use crate::sidebar::threads::ago;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, motion, parts, size, space, text};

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
            text::para(th, reason, brand::CODE)
                .key("contact-error")
                .color(th.ink2)
                .selectable(true)
                .wrap_anywhere()
        }))
        .children(actions)
}

/// The home, under a bar to hold the window by.
pub fn view(s: &State, th: &Theme) -> El {
    // The name and the deadline can change without a shell event.
    if s.store.shell.seq.is_none() {
        return build(s, th);
    }
    // Rebuilt when what it lists can change, never per frame: the shell, the swarms, the minute.
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        crate::sidebar::list::index(s).version,
        // The commander can change the headline count without changing any thread.
        crate::queue::total(s),
        // A thread's status or title changes without moving the list's rows.
        s.store.shell.seq,
        crate::theme::key(th),
        s.sidebar.now() / 60_000,
        s.appearance.look.frame == ftll_design::window::Frame::L,
    )
        .hash(&mut h);
    for o in &s.orchestrators {
        (&o.id, &o.name, o.waiting, o.paused, o.running).hash(&mut h);
    }
    rune::memo("home", h.finish(), || build(s, th))
}

fn build(s: &State, th: &Theme) -> El {
    let shell = &s.store.shell;
    let body = if shell.seq.is_none() {
        contact(s, th)
    } else if shell.projects.is_empty() {
        start(th)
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
            None => start(th),
        }
    } else {
        overview(s, th)
    };
    // In the L frame its top bar holds the window; other frames need a bar of the home's own.
    let own_bar = s.appearance.look.frame != ftll_design::window::Frame::L;
    col()
        .key("empty-place")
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

/// No project yet: what a thread is, and the one way to begin.
fn start(th: &Theme) -> El {
    let language = th.language;
    col()
        .key("empty")
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X3)
        .child(text::display(th, language.tr("Start with a project")).color(th.ink))
        .child(
            text::para(
                th,
                language.tr("A project is a git repository. Add one by its address, and threads on any machine you connect can work in it."),
                text::READ,
            )
            .key("detail")
            .color(th.ink2),
        )
        .child(
            row().pt(space::X2).child(
                theme::button(th, "empty-browse", language.tr("Add a repo…"), Tone::Primary)
                    .on_press(|s: &mut State| s.open_clone()),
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
    col()
        .key("first-thread")
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X3)
        .child(text::display(th, th.tr("Start your first thread")).color(th.ink))
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Ask the agent a question or give it a task in {project}.",
                    "Hazle una pregunta al agente o dale una tarea en {project}."
                ),
                text::READ,
            )
            .key("detail")
            .color(th.ink2)
            .wrap_anywhere(),
        )
        .child(row().pt(space::X2).child(new_thread(th)))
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
    // Each machine a thread runs on, at its newest running thread: the order the sorted list of
    // running threads would name them in.
    let mut on: std::collections::HashMap<&ftll_protocol::MachineId, (std::cmp::Reverse<i64>, usize)> =
        std::collections::HashMap::new();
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
                let key = (std::cmp::Reverse(t.updated_at), at);
                on.entry(machine)
                    .and_modify(|k| *k = (*k).min(key))
                    .or_insert(key);
            }
        } else if !failing && !waits_at[at] {
            recent.push(at, t);
        }
    }
    // The other machines the running threads are on, newest first; this one goes without saying.
    let mut on: Vec<_> = on.into_iter().collect();
    on.sort_unstable_by_key(|&(_, key)| key);
    let mut machines: Vec<String> = Vec::new();
    for (machine, _) in on {
        if let Some(name) = machine_name(s, machine)
            && !machines.contains(&name)
        {
            machines.push(name);
        }
    }
    let (waiting_count, running_count) = (waiting.count, running.count);
    let (waiting, running) = (waiting.threads(), running.threads());
    let headline = match (waits, running_count) {
        (0, 0) => th.tr("All quiet").to_owned(),
        (0, n) => localized!(th, "{} working", "{} en curso", plural(th, n, "agent", "agents")),
        (1, _) => localized!(th, "1 waiting on you", "1 pendiente"),
        (n, _) => localized!(th, "{n} waiting on you", "{n} pendientes"),
    };
    let projects = shell.projects.iter().filter(|p| !p.sidebar.archived).count();
    let activity = if machines.is_empty() {
        localized!(th, "Active agents", "Agentes activos")
    } else {
        localized!(
            th,
            "Running on {}",
            "En curso en {}",
            machines.join(th.tr(" and "))
        )
    };
    let reading = |n: usize, label: String, ink: rune::Color| {
        col()
            .gap(space::X2)
            .w(0.)
            .grow(1.)
            .shrink()
            .child(theme::instrument::number(th, n, theme::instrument::DISPLAY, ink))
            .child(
                text::caption(th, label.clone())
                    .help(label)
                    .color(if ink == th.signal { ink } else { th.ink2 }),
            )
    };
    let head = theme::instrument::strip(
        th,
        row()
            .key("home-head")
            .px(space::X4)
            .py(space::X2)
            .w_full()
            .gap(space::X6)
            .center_y()
            .flex_wrap()
            .child(
                row()
                    .key("home-headline")
                    .py(space::X2)
                    .role("status")
                    .label(headline)
                    .grow(1.)
                    .min_w(size::MACHINE)
                    .gap(space::X4)
                    .child(reading(
                        waits,
                        th.tr("Inbox").into(),
                        if waits > 0 { th.signal } else { th.ink2 },
                    ))
                    .child(el().w(1.).fill(th.line_strong))
                    .child(reading(running_count, activity, th.ink))
                    .child(el().w(1.).fill(th.line_strong))
                    .child(reading(
                        listed,
                        localized!(
                            th,
                            "Threads in {}",
                            "Hilos en {}",
                            plural(th, projects, "project", "projects")
                        ),
                        th.ink,
                    )),
            )
            .child(new_thread(th)),
    );
    let now = s.sidebar.now();
    let mut list = col().key("empty").w_full().max_w(size::MEASURE).child(head);
    let (failed_count, recent_count) = (failed.count, recent.count);
    let (failed, recent) = (failed.threads(), recent.threads());
    // Each section: what it shows first, and how many it holds.
    let sections = [
        (
            "home-waiting",
            th.tr("Waiting on you"),
            waiting.as_slice(),
            waiting_count,
        ),
        (
            "home-running",
            th.tr("Running"),
            running.as_slice(),
            running_count,
        ),
        ("home-failed", th.tr("Failed"), failed.as_slice(), failed_count),
        ("home-recent", th.tr("Recent"), recent.as_slice(), recent_count),
    ];
    let mut section = 0;
    for (key, name, threads, count) in sections {
        // Swarms lead the waiting list.
        let swarm_rows = if key == "home-waiting" {
            swarms.as_slice()
        } else {
            &[]
        };
        if count == 0 && swarm_rows.is_empty() {
            continue;
        }
        section += 1;
        list = list.child(
            theme::instrument::heading(th, section, name, key == "home-waiting")
                .key(key)
                .mt(space::X3)
                .children(
                    (key == "home-recent" || key == "home-failed")
                        .then(|| motion::count(th, format!("{key}.count"), count, text::READING, th.ink3)),
                ),
        );
        for swarm in swarm_rows {
            list = list.child(swarm_row(th, swarm));
        }
        for thread in threads.iter().take(LISTED) {
            list = list.child(row_for(s, th, thread, now, key));
        }
        if count > LISTED {
            list = list.child(
                row()
                    .w_full()
                    .min_h(size::ROW)
                    .pl(size::GLYPH + space::X3)
                    .center_y()
                    .child(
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
                        .color(th.ink3),
                    ),
            );
        }
    }
    list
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

/// Reserve the same leading lamp, metadata and clock positions in every bank.
fn channel(th: &Theme, key: String, title: &str, status: Option<Status>, meta: String, time: String) -> El {
    row()
        .key(key)
        .trace_name(ftll_design::audit::render::PANE_ROW_TRACE)
        .w_full()
        .h(size::THREAD)
        .center_y()
        .gap(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .child(
            el().w(size::GLYPH)
                .center()
                .children(status.map(|st| parts::mark(th, st))),
        )
        .child(
            text::clipped(th, title, text::UI)
                .color(th.ink)
                .w(0.)
                .grow(1.)
                .shrink(),
        )
        .child(text::caption(th, meta).color(th.ink3).w(0.).grow(0.6).shrink())
        .child(
            row()
                .w(space::X12)
                .child(el().grow(1.))
                .child(text::caption(th, time).color(th.ink2)),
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
        .label(swarm.name.clone())
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| opens.open(s))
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
    let project =
        crate::sidebar::project_label(s, &thread.project).unwrap_or_else(|| th.tr("Scratch").to_owned());
    let mut meta = vec![project];
    if let Some(words) = glance
        .filter(|g| *g != Glance::Failed)
        .and_then(|g| g.words(th.language))
    {
        meta.push(words.into_owned());
    } else if thread.status == ThreadStatus::Running
        && let Some(machine) = machine_of(s, thread)
    {
        meta.push(machine);
    }
    let id = thread.id.clone();
    // Fade in on the final baseline once the row below has made room.
    // A thread changing sections keeps one identity across the two lists.
    let entry = channel(
        th,
        format!("{section}-thread-{}", thread.id),
        &thread.title,
        status,
        meta.join(" · "),
        ago(th.language, now, thread.updated_at),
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
    motion::hover(
        entry
            .matched(format!("home-thread-{}", thread.id))
            // A cross-section move spans the page, well beyond a hover wash.
            .matched_motion(motion::GLIDE)
            .role("button")
            .label(thread.title.clone())
            .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.open_thread(id.clone()))
}

/// The machine a thread runs on, when it isn't this one.
fn machine_of(s: &State, thread: &Thread) -> Option<String> {
    machine_name(s, thread.machine.as_ref()?)
}

/// A machine's name, unless it is this one.
fn machine_name(s: &State, machine: &ftll_protocol::MachineId) -> Option<String> {
    match crate::machines::home(s) {
        Some(home) if home == machine => None,
        _ => Some(crate::machines::name_of(s, machine)),
    }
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
