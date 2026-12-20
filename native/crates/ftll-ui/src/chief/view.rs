//! The conversation and its trailing inspector, after Paper's Construct page.

use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{ThreadStatus, chief as wire};
use rune::{El, ScrollSpec, col, el, row, text_input};

use super::Tab;
use crate::app::State;
use crate::hub::overview::tokens;
use crate::i18n::Translate;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, radius, size, space, text};

const WIDTH: f32 = 374.0;
/// The overview's width, where it floats over the canvas.
pub(crate) const INSPECTOR: f32 = WIDTH;

fn status(s: &State) -> wire::State {
    s.chief
        .snapshot
        .as_ref()
        .map(|c| c.state)
        .or_else(|| s.store.hubs.chief.as_ref().map(|p| p.state))
        .unwrap_or(wire::State::Off)
}

/// Only the summary and the current state affect the pinned row. In particular,
/// don't scan the thread list when the sidebar checks its memo key.
pub fn nav_version(s: &State) -> (bool, u8, u32, usize) {
    let state = s.store.hubs.chief.as_ref().map_or(status(s), |p| p.state);
    let running = s
        .chief
        .snapshot
        .as_ref()
        .map_or(0, |snapshot| snapshot.today.running.iter().map(|(_, n)| *n).sum());
    let waiting = s.store.queue.as_ref().map_or(0, |queue| {
        queue
            .entries
            .iter()
            .filter(|e| crate::queue::from_chief(s, e))
            .count()
    });
    (s.chief_visible(), state as u8, running, waiting)
}

pub fn nav(s: &State, th: &Theme) -> El {
    let (selected, _, running, waiting) = nav_version(s);
    let state = s.store.hubs.chief.as_ref().map_or(status(s), |p| p.state);
    use crate::connection::Phase;
    let link = match crate::connection::phase(s) {
        Phase::Here | Phase::Connected | Phase::Back => None,
        Phase::Reconnecting { .. } => Some(th.tr("Reconnecting…").to_owned()),
        Phase::Connecting => Some(localized!(th, "Connecting…", "Conectando…")),
        Phase::Paused | Phase::Offline | Phase::UpdateRequired { .. } => Some(th.tr("Offline").to_owned()),
    };
    let waiting = if link.is_some() { 0 } else { waiting };
    let mut line = link.unwrap_or_else(|| match state {
        wire::State::NoHost => localized!(th, "No host online", "Sin servidor en línea"),
        wire::State::Paused => th.tr("Paused").into(),
        wire::State::Starting => th.tr("Starting…").into(),
        _ if running > 0 => localized!(th, "{running} running", "{running} en curso"),
        wire::State::Working => th.tr("Working").into(),
        _ if waiting > 0 => String::new(),
        _ => th.tr("Ready").into(),
    });
    if waiting > 0 && line.is_empty() {
        line = localized!(th, "{waiting} waiting on you", "{waiting} pendientes");
    } else if waiting > 0 {
        line.push_str(&localized!(
            th,
            " · {waiting} waiting on you",
            " · {waiting} pendientes"
        ));
    }
    let name = th.tr("Construct");
    let entry = row()
        .key("chief-open")
        .role("button")
        .label(format!("{name}, {line}"))
        .help(line.clone())
        .focusable(true)
        .hit()
        .w_full()
        .padding(space::X3)
        .radius(brand::RADIUS_CARD)
        .border(1., if selected { th.line_strong } else { th.line })
        .gap(space::X3)
        .center_y()
        .child(brand::construct(th, 22.).key("chief-mark"))
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(1.)
                .child(text::line(th, name, text::LIST_STRONG).color(th.ink))
                .child(motion::words(
                    th,
                    text::clipped(th, &line, text::FIGURE)
                        .key(format!("chief-summary.{line}"))
                        .color(if waiting > 0 { th.signal } else { th.ink3 }),
                )),
        )
        .children(
            s.keys
                .label("chief.open")
                .map(|keys| text::line(th, keys, text::READING).color(th.ink3)),
        )
        .on_press(State::open_chief);
    let entry = if selected {
        entry.current(rune::Current::Page).fill(th.select)
    } else {
        motion::hover(entry.fill(th.base), th.hover)
    };
    col()
        .w_full()
        .px(size::LIST_MARGIN)
        .pt(space::X1)
        .pb(space::X2)
        .child(motion::press_only(entry))
}

fn compact(s: &State, width: f32) -> bool {
    width - s.side_width() - WIDTH < size::MAIN_MIN || s.git.open
}

pub fn header(s: &State, th: &Theme, _window: (f32, f32)) -> El {
    let paused = s.chief_paused();
    // The generative canvas (G1): the overview floats over the canvas, only when asked for.
    let panel = s.chief.compact_panel;
    row()
        .key("chief-title")
        .h(size::BAR)
        .w_full()
        .px(space::X5)
        .center_y()
        .gap(12.)
        .child(
            text::line(th, th.tr("Construct"), brand::geist(14., 540., 21.))
                .color(palette(th).foreground)
                .grow(1.),
        )
        .children((!s.chief.opening).then(|| {
            if paused {
                theme::button(th, "chief-resume", th.tr("Resume"), Tone::Primary)
                    .on_press(|s: &mut State| s.control_chief(wire::Command::Resume))
            } else {
                theme::button(th, "chief-pause", th.tr("Pause"), Tone::Quiet).on_press(State::pause_chief)
            }
        }))
        .child(
            parts::icon_button_at(
                th,
                &icon::PANEL_RIGHT,
                if panel {
                    th.tr("Hide overview")
                } else {
                    th.tr("Show overview")
                },
                18.,
            )
            .key("chief-panel")
            .expanded(panel)
            .on_press(|s: &mut State| s.chief.compact_panel = !s.chief.compact_panel),
        )
}

pub fn pause(s: &State, th: &Theme) -> El {
    super::pause::sheet(s, th)
}

pub fn escape(s: &mut State, key: &rune::KeyEvent) -> bool {
    if s.chief.pause && key.key == rune::Key::Escape {
        s.chief.pause = false;
        return true;
    }
    false
}

pub fn conversation(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let narrow = compact(s, window.0);
    // The generative canvas (G1): the overview floats over the canvas, only when asked for.
    let panel = s.chief.compact_panel;
    let mut page = col().key("chief").w_full().grow(1.).shrink().h(0.);
    if let Some(error) = &s.chief.error {
        page = page.child(
            text::para(th, error.clone(), text::UI)
                .color(th.fail)
                .padding(space::X3),
        );
    }
    if s.chief.opening {
        let msg = if status(s) == wire::State::NoHost {
            th.tr("No captain host is online.")
        } else if s.chief.error.is_some() {
            th.tr("Construct couldn’t open.")
        } else {
            th.tr("Opening Construct…")
        };
        return page.child(
            col()
                .grow(1.)
                .w_full()
                .center()
                .gap(space::X4)
                .child(text::line(th, msg, text::READ).color(palette(th).muted_foreground))
                .children(s.chief.control.is_none().then(|| {
                    theme::button(th, "chief-retry", th.tr("Try again"), Tone::Secondary)
                        .on_press(State::open_chief)
                })),
        );
    }
    // The generative canvas (G1): the conversation beside what Iris draws, the whole window
    // (`shell`). Memory and Activity open over it from the floating control.
    page.child(
        el().w_full()
            .grow(1.)
            .shrink()
            .h(0.)
            .child(super::canvas::view(s, th, window))
            .children(panel.then(|| {
                let pane = inspector(s, th, narrow).h_full();
                el().key("chief-inspector-float")
                    .pin(None, Some(0.0), Some(0.0), Some(0.0))
                    .paint_order(30)
                    .child(pane)
            })),
    )
}

fn inspector(s: &State, th: &Theme, narrow: bool) -> El {
    let tabs = [Tab::Today, Tab::Memory, Tab::Activity];
    let labels = [th.tr("Today"), th.tr("Memory"), th.tr("Activity")];
    let p = palette(th);
    let strip = row()
        .key("chief-tabs")
        .role("tablist")
        .h(54.)
        .w_full()
        .gap(24.)
        .border_sides(glass::BOTTOM, p.border)
        .children(tabs.into_iter().enumerate().map(|(i, tab)| {
            let selected = s.chief.tab == tab;
            let label = labels[i];
            let button = row()
                .key(format!("chief-tab-{i}"))
                .role("tab")
                .label(label.to_owned())
                .h_full()
                .center_y()
                .focusable(true)
                .hit()
                .child(
                    text::line(
                        th,
                        label,
                        brand::geist(14., if selected { 550. } else { 400. }, 21.),
                    )
                    .color(if selected {
                        p.foreground
                    } else {
                        p.muted_foreground
                    }),
                );
            let button = if selected {
                button.current(rune::Current::Page).child(
                    el().key("chief-rule")
                        .absolute(0., 52.)
                        .w_full()
                        .h(2.)
                        .fill(p.foreground)
                        .motion(motion::SNAP),
                )
            } else {
                motion::hover(button, p.accent)
            };
            button.on_press(move |s: &mut State| s.switch_chief_tab(tab))
        }));
    let body = match s.chief.tab {
        Tab::Today => today(s, th),
        Tab::Memory => memory(s, th),
        Tab::Activity => activity(s, th),
    };
    let pane = col()
        .key("chief-inspector")
        .h_full()
        .fill(palette(th).sidebar)
        .border_sides(glass::LEFT, palette(th).border)
        .child(row().w_full().px(space::X6).child(strip))
        .child(
            col()
                .key(format!("chief-scroll-{:?}", s.chief.tab))
                .w_full()
                .grow(1.)
                .shrink()
                .h(0.)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(body),
        );
    if narrow { pane.w_full() } else { pane.w(WIDTH) }
}

fn stack() -> El {
    col().w_full().px(24.).pt(22.).pb(24.).gap(23.)
}

fn heading(th: &Theme, label: &str) -> El {
    row().w_full().center_y().gap(12.).child(
        text::line(th, label, brand::geist(26., 480., 39.))
            .color(palette(th).foreground)
            .grow(1.)
            .shrink(),
    )
}

fn data(th: &Theme, value: impl Into<String>) -> El {
    text::line(th, value, font::META).color(palette(th).muted_foreground)
}

fn title(th: &Theme, label: &str, tail: impl Into<String>) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            text::line(th, label, brand::geist(16., 550., 24.))
                .color(palette(th).foreground)
                .grow(1.),
        )
        .child(data(th, tail))
}

fn link(th: &Theme, key: String, label: &str, tail: &str, mark: Option<Status>) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label.to_owned())
            .help(label.to_owned())
            .focusable(true)
            .hit()
            .w_full()
            .min_h(36.)
            .gap(10.)
            .center_y(),
        palette(th).accent,
    )
    .children(mark.map(|m| {
        el().size(7., 7.)
            .radius(radius::pill(7.))
            .fill(match m {
                Status::Waiting => palette(th).signal,
                Status::Running | Status::Online => palette(th).live,
                _ => palette(th).muted_foreground,
            })
            .label(th.tr(m.name()))
    }))
    .child(
        text::clipped(th, label, brand::geist(14., 400., 21.))
            .color(palette(th).foreground)
            .grow(1.)
            .shrink(),
    )
    .child(data(th, tail))
}

fn section(th: &Theme) -> El {
    col()
        .w_full()
        .gap(5.)
        .pt(16.)
        .border_sides(glass::TOP, palette(th).border)
}

// The generative canvas (G1): the conversation on the canvas, after Paper's Construct studies:
// who speaks in a gutter (Iris's mark, or "You"), the words beside it in large calm type.
/// The speaker's gutter.
pub(crate) const GUTTER: f32 = 56.0;
/// Iris's words, and yours.
pub(crate) const VOICE: rune::TextStyle = brand::geist(21., 450., 29.);
pub(crate) const ASKED: rune::TextStyle = brand::geist(18., 450., 25.);
const YOU: rune::TextStyle = brand::geist(15., 525., 22.);

/// Only Construct’s own replies carry its mark. A nested agent speaks for itself. The time is
/// its tooltip.
pub(crate) fn byline(th: &Theme, item: &ftll_protocol::TurnItem) -> El {
    let mark = brand::construct(th, 40.).key(format!("chief-byline-{}", item.id));
    match item.started_at {
        Some(at) => mark.help(date(at, "%-I:%M %p")),
        None => mark,
    }
}

/// "You" in the gutter beside your message, its time as the tooltip.
pub(crate) fn you(th: &Theme, item: &ftll_protocol::TurnItem) -> El {
    let you = text::line(th, localized!(th, "You", "Tú"), YOU)
        .key(format!("chief-you-{}", item.id))
        .color(th.ink2)
        .pl(5.)
        .pt(1.5);
    match item.started_at {
        Some(at) => you.help(date(at, "%-I:%M %p")),
        None => you,
    }
}

pub(super) fn signature(th: &Theme, at: Option<i64>) -> El {
    row()
        .center_y()
        .gap(10.)
        .pb(space::X2)
        .child(brand::construct(th, 34.))
        .child(text::line(th, th.tr("Construct"), brand::SECTION).color(palette(th).foreground))
        .children(at.map(|at| {
            text::line(th, date(at, "%-I:%M %p"), brand::geist(12., 400., 18.))
                .color(palette(th).muted_foreground)
        }))
}

pub(crate) fn date(at: i64, format: &str) -> String {
    static ZONE: std::sync::LazyLock<jiff::tz::TimeZone> =
        std::sync::LazyLock::new(ftll_client::device::local_zone);
    let zone = &*ZONE;
    jiff::Timestamp::from_millisecond(at)
        .map(|t| t.to_zoned(zone.clone()).strftime(format).to_string())
        .unwrap_or_default()
}

fn today(s: &State, th: &Theme) -> El {
    let mut body =
        stack().child(heading(th, th.tr("Today")).child(data(th, date(s.sidebar.now(), "%a, %b %-d"))));
    let Some(snapshot) = &s.chief.snapshot else {
        return body;
    };
    let t = &snapshot.today;
    if let Some(why) = &t.paused {
        body = body.child(
            text::para(th, localized!(th, "Paused · {why}", "En pausa · {why}"), text::UI)
                .color(palette(th).muted_foreground),
        );
    }
    let q = s.store.queue.as_ref();
    let mut needs = section(th).child(title(
        th,
        th.tr("Needs you"),
        q.map_or(t.waiting_on_you, |q| q.total).to_string(),
    ));
    for entry in q.into_iter().flat_map(|q| &q.entries).take(5) {
        let key = entry.key.clone();
        needs = needs.child(
            link(
                th,
                format!("chief-decision-{key}"),
                &entry.title,
                &crate::hub::overview::ago(s.sidebar.now(), entry.at),
                Some(Status::Waiting),
            )
            .on_press(move |s: &mut State| s.open_entry(key.clone())),
        );
    }
    let running = s
        .store
        .shell
        .threads
        .iter()
        .filter(|t| t.status == ThreadStatus::Running && Some(&t.project) != snapshot.project.as_ref());
    let mut jobs = section(th).child(title(th, th.tr("Running"), running.clone().count().to_string()));
    for thread in running.take(8) {
        let id = thread.id.clone();
        let machine = thread
            .machine
            .as_ref()
            .map(|id| crate::machines::name_of(s, id))
            .unwrap_or_default();
        jobs = jobs.child(
            link(
                th,
                format!("chief-job-{id}"),
                &thread.title,
                &machine,
                Some(Status::Running),
            )
            .on_press(move |s: &mut State| s.select(id.clone())),
        );
    }
    let counts = &t.cleanup;
    let mut issues = section(th).child(title(
        th,
        th.tr("Issues"),
        localized!(
            th,
            "{} open · {} fixed",
            "{} abiertos · {} resueltos",
            t.open_issues,
            counts.fixed
        ),
    ));
    // Some open issues have no cleanup route. Fixed issues are closed.
    let routed = counts.activation + counts.queued + counts.fixing + counts.needs_you;
    let mut routes = Vec::new();
    for (n, label) in [
        (
            counts.activation,
            localized!(th, "waiting for activation", "pendientes de activación"),
        ),
        (counts.queued, localized!(th, "queued", "en cola")),
        (counts.fixing, localized!(th, "being fixed", "en reparación")),
        (
            counts.needs_you,
            localized!(th, "awaiting a decision", "pendientes de una decisión"),
        ),
        (
            t.open_issues.saturating_sub(routed),
            localized!(th, "other open", "sin asignar"),
        ),
    ] {
        if n > 0 {
            routes.push(format!("{n} {label}"));
        }
    }
    if !routes.is_empty() {
        issues = issues.child(
            text::para(th, routes.join(" · "), text::UI)
                .key("chief-cleanup")
                .color(palette(th).muted_foreground),
        );
    }
    for (seq, _, name) in &t.issues {
        let seq = *seq;
        issues = issues.child(
            link(th, format!("chief-issue-{seq}"), name, &format!("#{seq}"), None).on_press(
                move |s: &mut State| {
                    s.open_feedback();
                    s.open_feedback_issue(seq);
                },
            ),
        );
    }
    let fleet = section(th)
        .child(title(
            th,
            th.tr("Fleet health"),
            localized!(th, "{} online", "{} en línea", t.online),
        ))
        .child(
            link(
                th,
                "chief-fleet".into(),
                if t.offline == 0 && t.online > 0 {
                    th.tr("All machines reachable")
                } else {
                    th.tr("Machines")
                },
                &if t.offline > 0 {
                    localized!(th, "{} offline", "{} sin conexión", t.offline)
                } else {
                    s.store
                        .link
                        .as_ref()
                        .and_then(|link| link.rtt_ms)
                        .map_or_else(String::new, |ms| format!("{ms} ms"))
                },
                Some(if t.offline > 0 || t.online == 0 {
                    Status::Offline
                } else {
                    Status::Online
                }),
            )
            .on_press(State::open_machines),
        );
    let held = t.tokens.saturating_add(t.reserved);
    let budget = section(th)
        .child(title(
            th,
            th.tr("Daily budget"),
            localized!(th, "{} of {}", "{} de {}", tokens(t.tokens), tokens(t.budget)),
        ))
        .child({
            let filled = (held.min(t.budget) as f64 * 40. / t.budget.max(1) as f64).round() as usize;
            row()
                .key("chief-budget")
                .role("progressbar")
                .label(th.tr("Daily budget"))
                .w_full()
                .pt(8.)
                .gap(3.)
                .children((0..40).map(|i| {
                    el().w(0.).grow(1.).h(12.).fill(if i < filled {
                        palette(th).live
                    } else {
                        palette(th).input
                    })
                }))
        })
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "{} left · {} reserved",
                    "Quedan {} · {} reservados",
                    tokens(t.budget.saturating_sub(held)),
                    tokens(t.reserved)
                ),
                text::UI,
            )
            .color(palette(th).muted_foreground),
        );
    body.child(
        needs.child(
            link(
                th,
                "chief-ideas".into(),
                th.tr("Ideas routed"),
                &t.ideas_today.to_string(),
                None,
            )
            .on_press(|s: &mut State| {
                s.chief.filter = None;
                s.switch_chief_tab(Tab::Activity)
            }),
        ),
    )
    .child(jobs)
    .child(issues)
    .child(fleet)
    .child(budget)
}

/// Keep the Drive text intact for edits. A Markdown heading starts a named
/// memory, and unstructured notes still display in full.
fn notes(th: &Theme, file: &str, saved: Option<i64>) -> El {
    let mut list = col().w_full().gap(18.);
    if file.is_empty() {
        return list.child(
            text::para(th, th.tr("Nothing saved yet."), text::UI).color(palette(th).muted_foreground),
        );
    }
    for paragraph in file.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let mut note = col()
            .w_full()
            .gap(6.)
            .pb(17.)
            .border_sides(glass::BOTTOM, palette(th).border);
        let (title, body) = match paragraph.split_once('\n') {
            Some((line, body)) if line.starts_with('#') => (Some(line.trim_start_matches('#').trim()), body),
            _ => (None, paragraph),
        };
        if let Some(title) = title {
            note =
                note.child(text::para(th, title, brand::geist(15., 500., 23.)).color(palette(th).foreground));
        }
        list =
            list.child(note.child(
                text::para(th, body, brand::geist(14., 400., 22.)).color(palette(th).muted_foreground),
            ));
    }
    // Drive timestamps belong to the whole file. Do not invent a date per note.
    list.children(saved.map(|at| {
        data(
            th,
            localized!(th, "Saved {}", "Guardado el {}", date(at, "%b %-d")),
        )
    }))
}

fn memory(s: &State, th: &Theme) -> El {
    let mut body = stack().gap(18.).child(heading(th, th.tr("Memory")).children(
        (s.chief.edit.is_none() && s.chief.files[0].is_some()).then(|| {
            theme::button(th, "chief-add-memory", th.tr("Add memory"), Tone::Secondary)
                .on_press(State::add_memory)
        }),
    ));
    for (i, label) in [th.tr("About you"), th.tr("Standing orders")]
        .into_iter()
        .enumerate()
    {
        let mut group = col().w_full().gap(12.).child(
            row()
                .w_full()
                .center_y()
                .child(
                    text::line(th, label, brand::geist(18., 540., 27.))
                        .color(palette(th).foreground)
                        .grow(1.),
                )
                .children((s.chief.edit.is_none() && s.chief.files[i].is_some()).then(|| {
                    theme::button(th, &format!("chief-edit-{i}"), th.tr("Edit"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.edit_memory(i))
                })),
        );
        if let Some(edit) = s.chief.edit.as_ref().filter(|e| e.file == i) {
            if edit.saving.is_some() {
                group = group
                    .child(text::para(th, th.tr("Saving…"), text::UI).color(palette(th).muted_foreground));
            } else {
                group = group
                    .child(
                        text_input(&edit.draft, th.text(text::UI))
                            .key("chief-editor")
                            .label(label)
                            .return_inserts_newline(true)
                            .w_full()
                            .min_h(size::BAR * 4.)
                            .color(palette(th).foreground)
                            .padding(space::X3)
                            .radius(radius::CONTROL)
                            .fill(palette(th).well)
                            .border(1., palette(th).input)
                            .on_edit(|s: &mut State| &mut s.chief.edit.as_mut().expect("editor open").draft),
                    )
                    .child(
                        row()
                            .gap(space::X2)
                            .child(
                                theme::button(th, "chief-save", th.tr("Save"), Tone::Primary)
                                    .disabled(edit.append && edit.draft.text.trim().is_empty())
                                    .on_press(State::save_memory),
                            )
                            .child(
                                theme::button(th, "chief-discard", th.tr("Cancel"), Tone::Quiet).on_press(
                                    |s: &mut State| {
                                        s.chief.edit = None;
                                        s.chief.error = None;
                                        s.refresh_tab();
                                    },
                                ),
                            ),
                    );
            }
        } else if let Some((revision, file)) = &s.chief.files[i] {
            let saved = s.chief.saved[i].filter(|(r, _)| r == revision).map(|(_, at)| at);
            group = group.child(notes(th, file, saved));
        }
        if let Some((revision, _)) = &s.chief.files[i]
            && let Some(snapshot) = &s.chief.snapshot
        {
            let revision = *revision;
            for proposal in snapshot.proposals.iter().filter(|p| p.path == super::FILES[i]) {
                let id = proposal.id;
                group = group.child(
                    section(th)
                        .pt(space::X2)
                        .child({
                            let source = text::line(th, localized!(th, "Dream {} · revision {revision}", "Sueño {} · revisión {revision}", proposal.run), text::UI);
                            if let Some(thread) = proposal.thread.clone() {
                                source.key(format!("chief-source-{id}")).color(palette(th).primary).role("link").hit()
                                    .on_press(move |s: &mut State| s.open_thread(thread.clone()))
                            } else {
                                source.color(palette(th).muted_foreground)
                            }
                        })
                        .child(text::para(th, &proposal.text, text::UI).color(palette(th).foreground))
                        .child(text::para(th, th.tr("Only you can change these instructions. Promote adds this text. Dismiss leaves them as they are."), text::UI).color(palette(th).muted_foreground))
                        .children((s.chief.edit.is_none() && s.chief.control.is_none()).then(|| {
                            row()
                                .gap(space::X2)
                                .child(
                                    theme::button(
                                        th,
                                        &format!("chief-promote-{id}"),
                                        th.tr("Promote"),
                                        Tone::Secondary,
                                    )
                                    .on_press(move |s: &mut State| {
                                        s.control_chief(wire::Command::Review {
                                            proposal: id,
                                            revision: Some(revision),
                                        })
                                    }),
                                )
                                .child(
                                    theme::button(
                                        th,
                                        &format!("chief-dismiss-{id}"),
                                        th.tr("Dismiss"),
                                        Tone::Quiet,
                                    )
                                    .on_press(move |s: &mut State| {
                                        s.control_chief(wire::Command::Review {
                                            proposal: id,
                                            revision: None,
                                        })
                                    }),
                                )
                        })),
                );
            }
        }
        body = body.child(group);
    }
    body
}

fn activity(s: &State, th: &Theme) -> El {
    let colors = palette(th);
    let mut body = stack().gap(16.).child(
        heading(th, th.tr("Activity")).child(
            theme::button(
                th,
                "chief-filter",
                if s.chief.filter.is_some() {
                    th.tr("Clear")
                } else {
                    th.tr("Filter")
                },
                Tone::Secondary,
            )
            .on_press(|s: &mut State| {
                if s.chief.filter.take().is_none() {
                    let mut field = rune::TextEdit::new("");
                    field.focused = true;
                    s.chief.filter = Some(field);
                    s.composer.draft.focused = false;
                }
            }),
        ),
    );
    let query = if let Some(input) = &s.chief.filter {
        body = body.child(
            text_input(input, th.text(text::UI))
                .key("chief-activity-query")
                .w_full()
                .padding(10.)
                .radius(brand::RADIUS_CARD)
                .border(1., colors.input)
                .fill(colors.well)
                .color(colors.foreground)
                .label(th.tr("Filter activity"))
                .on_edit(|s: &mut State| s.chief.filter.as_mut().expect("filter open")),
        );
        input.text.trim().to_lowercase()
    } else {
        String::new()
    };
    let today = date(s.sidebar.now(), "%F");
    let mut last_day = None;
    for (i, entry) in s.chief.activity.iter().enumerate() {
        let name = activity_title(th, entry);
        let target = entry.target.as_deref().unwrap_or_default();
        if !query.is_empty()
            && ![&name, target, &entry.reason, &entry.outcome]
                .iter()
                .any(|v| v.to_lowercase().contains(&query))
        {
            continue;
        }
        let day = date(entry.at, "%F");
        if last_day.as_ref() != Some(&day) {
            let day_name = if day == today {
                th.tr("Today").to_owned()
            } else {
                date(entry.at, "%A")
            };
            body = body.child(title(th, &day_name, date(entry.at, "%b %-d")));
            last_day = Some(day);
        }
        let mut detail = col()
            .w(0.)
            .grow(1.)
            .shrink()
            .gap(4.)
            .child(text::para(th, name, brand::geist(14., 500., 21.)).color(colors.foreground));
        if let Some(context) = activity_context(th, entry) {
            detail = detail
                .child(text::para(th, context, brand::geist(13., 400., 20.)).color(colors.muted_foreground));
        }
        body = body.child(
            row()
                .key(format!("chief-event-{i}"))
                .w_full()
                .gap(12.)
                .pb(14.)
                .border_sides(glass::BOTTOM, colors.border)
                .child(data(th, date(entry.at, "%H:%M")).w(48.))
                .child(detail.children(entry.idea.map(|idea| {
                    row().child(
                        theme::button(th, &format!("chief-undo-{idea}"), th.tr("Undo"), Tone::Secondary)
                            .disabled(s.chief.control.is_some())
                            .on_press(move |s: &mut State| s.control_chief(wire::Command::UndoIdea { idea })),
                    )
                }))),
        );
    }
    if last_day.is_none() && s.chief.audit.is_none() {
        body = body.child(
            text::para(
                th,
                if query.is_empty() {
                    th.tr("No activity yet.")
                } else {
                    th.tr("No matches")
                },
                text::UI,
            )
            .color(colors.muted_foreground),
        );
    }
    body
}

fn activity_title(th: &Theme, entry: &wire::Activity) -> String {
    if entry.summary != entry.action {
        return entry.summary.clone();
    }
    match entry.action.as_str() {
        "idea.ask" => th.tr("Asked where to send an idea"),
        "idea.answer" => th.tr("Recorded your choice"),
        "idea.withdraw" => th.tr("Withdrew an idea"),
        "notify_user" if entry.outcome == "urgent" => {
            return localized!(th, "Sent an urgent notice", "Envió un aviso urgente");
        }
        "notify_user" => th.tr("Sent a notice"),
        "thread.launch" => th.tr("Started a thread"),
        "chief.errand" if entry.outcome == "finished" => {
            return localized!(th, "Finished an errand", "Terminó un encargo");
        }
        "chief.errand" if entry.outcome == "failed" => {
            return localized!(th, "An errand failed", "Falló un encargo");
        }
        "chief.errand" if entry.outcome.starts_with("refused") => {
            return localized!(th, "Couldn’t start an errand", "No se pudo iniciar un encargo");
        }
        "chief.errand" => th.tr("Started an errand"),
        "chief.pause" => th.tr("Paused Construct"),
        "chief.resume" => th.tr("Resumed Construct"),
        _ => return sentence(&entry.action.replace(['.', '_'], " ")),
    }
    .to_owned()
}

fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The audit records both the action and its result. Show a result only
/// when it tells the reader something the title has not already said.
fn activity_context(th: &Theme, entry: &wire::Activity) -> Option<String> {
    let mut detail = Vec::new();
    if entry.action != "idea.route"
        && let Some(target) = entry.target.as_deref().filter(|t| !t.is_empty())
    {
        detail.push(target);
    }
    if !entry.reason.is_empty() && entry.reason != "(no reason given)" {
        detail.push(&entry.reason);
    }
    let result = match (entry.action.as_str(), entry.outcome.trim()) {
        (_, "" | "done")
        | ("thread.launch", "started" | "launched")
        | ("chief.errand", "accepted" | "finished" | "failed")
        | ("notify_user", "attention" | "urgent")
        | ("idea.route", "Sent to the lead") => None,
        ("notify_user", "silent") => Some(localized!(
            th,
            "Saved without a notification",
            "Guardado sin aviso"
        )),
        ("notify_user", "digest") => Some(localized!(th, "Included in the digest", "Incluido en el resumen")),
        ("chief.pause", "paused, its running work stopped") => Some(localized!(
            th,
            "Stopped running work",
            "Se detuvo el trabajo en curso"
        )),
        (_, "declined by the user") => Some(localized!(th, "You declined", "Lo rechazaste")),
        (_, "it ran") => Some(localized!(th, "Completed", "Completado")),
        (_, outcome) => Some(sentence(outcome)),
    };
    if let Some(result) = &result {
        detail.push(result);
    }
    (!detail.is_empty()).then(|| detail.join(" · "))
}
