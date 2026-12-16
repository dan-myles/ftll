//! The conversation and its trailing inspector, after Paper's Construct page.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{ThreadStatus, chief as wire};
use rune::{El, ScrollSpec, col, row, text_input};

use super::Tab;
use crate::app::State;
use crate::hub::overview::tokens;
use crate::i18n::Translate;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

const WIDTH: f32 = 374.0;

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
    let offline = s.store.app_upgrade.is_some();
    let waiting = if offline { 0 } else { waiting };
    let mut line = match state {
        _ if offline => localized!(th, "Offline", "Sin conexión"),
        wire::State::NoHost => localized!(th, "No host online", "Sin servidor en línea"),
        wire::State::Paused => th.tr("Paused").into(),
        wire::State::Starting => th.tr("Starting…").into(),
        _ if running > 0 => localized!(th, "{running} running", "{running} en curso"),
        wire::State::Working => th.tr("Working").into(),
        _ => th.tr("Ready").into(),
    };
    if waiting > 0 {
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

pub fn header(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let paused = s.chief_paused();
    row()
        .key("chief-title")
        .h(size::BAR)
        .w_full()
        .px(space::X5)
        .center_y()
        .gap(space::X3)
        .child(text::line(th, th.tr("Construct"), text::READ_STRONG).color(palette(th).foreground))
        .child(
            text::clipped(th, crate::connection::commander(s), text::UI)
                .color(palette(th).muted_foreground)
                .grow(1.)
                .shrink(),
        )
        .children(compact(s, window.0).then(|| {
            theme::button(
                th,
                "chief-panel",
                if s.chief.compact_panel {
                    th.tr("Chat")
                } else {
                    th.tr("Overview")
                },
                Tone::Quiet,
            )
            .on_press(|s: &mut State| s.chief.compact_panel = !s.chief.compact_panel)
        }))
        .children((!s.chief.opening).then(|| {
            if paused {
                theme::button(th, "chief-resume", th.tr("Resume"), Tone::Primary)
                    .on_press(|s: &mut State| s.control_chief(wire::Command::Resume))
            } else {
                theme::button(th, "chief-pause", th.tr("Pause"), Tone::Secondary).on_press(State::pause_chief)
            }
        }))
}

pub fn pause(s: &State, th: &Theme) -> El {
    crate::widgets::solid_sheet(
        th,
        "chief-pause-sheet",
        "chief-pause-glass",
        |th| {
            (s.chief.pause && s.chief_visible()).then(|| {
            col().key("chief-pause-options").role("dialog").label(th.tr("Pause Construct"))
                .w(size::DIALOG).gap(space::X4)
                .child(text::line(th, th.tr("Pause Construct"), text::TITLE).color(palette(th).foreground))
                .child(text::para(th, th.tr("Construct won’t start new work until you resume. What should happen to its running threads?"), text::READ).color(palette(th).muted_foreground))
                .child(theme::button(th, "chief-keep", th.tr("Keep them running"), Tone::Primary)
                    .on_press(|s: &mut State| s.control_chief(wire::Command::Pause { stop_work: false })))
                .child(theme::button(th, "chief-stop", th.tr("Stop running work"), Tone::Secondary)
                    .on_press(|s: &mut State| s.control_chief(wire::Command::Pause { stop_work: true })))
                .child(theme::button(th, "chief-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(|s: &mut State| s.chief.pause = false))
        })
        },
        |s: &mut State| s.chief.pause = false,
    )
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
    let panel = !narrow || s.chief.compact_panel;
    let mut page = col()
        .key("chief")
        .w_full()
        .grow(1.)
        .shrink()
        .h(0.)
        .children((!crate::thread::header_in_bar(s)).then(|| header(s, th, window)));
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
    page.child(
        row()
            .w_full()
            .grow(1.)
            .shrink()
            .h(0.)
            .children((!narrow || !panel).then(|| {
                col()
                    .h_full()
                    .grow(1.)
                    .w(0.)
                    .shrink()
                    .children(catch_up(s, th))
                    .child(crate::thread::view(s, th, window))
            }))
            .children(panel.then(|| inspector(s, th, narrow))),
    )
}

fn catch_up(s: &State, th: &Theme) -> Option<El> {
    let brief = s.store.queue.as_ref()?.brief.as_ref()?;
    let summary = col()
        .w(0.)
        .grow(1.)
        .shrink()
        .gap(space::X1)
        .child(
            text::line(
                th,
                th.tr(crate::queue::view::brief_title(brief)),
                text::READ_STRONG,
            )
            .color(palette(th).foreground),
        )
        .child(
            text::para(th, crate::queue::view::counts(th, brief), text::UI)
                .color(palette(th).muted_foreground),
        );
    Some(
        row()
            .w_full()
            .padding(space::X4)
            .gap(space::X2)
            .center_y()
            .border_sides(glass::BOTTOM, palette(th).border)
            .child(summary)
            .child(
                theme::button(th, "chief-brief-read", th.tr("Read"), Tone::Secondary)
                    .on_press(State::open_brief),
            )
            .child(
                theme::button(th, "chief-brief-dismiss", th.tr("Dismiss"), Tone::Quiet)
                    .on_press(State::dismiss_brief),
            ),
    )
}

fn inspector(s: &State, th: &Theme, narrow: bool) -> El {
    let tabs = [Tab::Today, Tab::Memory, Tab::Activity];
    let labels = [th.tr("Today"), th.tr("Memory"), th.tr("Activity")];
    let strip = parts::tabs_within(
        th,
        "chief-tabs",
        &labels,
        s.chief.tab as usize,
        f32::INFINITY,
        |i, button| {
            button
                .key(format!("chief-tab-{i}"))
                .on_press(move |s: &mut State| s.switch_chief_tab(tabs[i]))
        },
        |more, _| more,
    );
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
        .child(
            row()
                .w_full()
                .px(space::X6)
                .child(strip)
                .border_sides(glass::BOTTOM, palette(th).border),
        )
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
    col().w_full().padding(space::X6).gap(space::X6)
}

fn title(th: &Theme, label: &str, tail: impl Into<String>) -> El {
    row()
        .w_full()
        .center_y()
        .gap(space::X2)
        .child(
            text::line(th, label, text::SECTION)
                .color(palette(th).foreground)
                .grow(1.),
        )
        .child(text::figure(th, tail).color(palette(th).muted_foreground))
}

fn link(th: &Theme, key: String, label: &str, tail: &str, mark: Option<Status>) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label.to_owned())
            .focusable(true)
            .hit()
            .w_full()
            .min_h(size::ROW)
            .gap(space::X2)
            .center_y(),
        palette(th).accent,
    )
    .children(mark.map(|m| parts::mark(th, m)))
    .child(
        text::clipped(th, label, text::UI)
            .color(palette(th).muted_foreground)
            .grow(1.)
            .shrink(),
    )
    .child(text::figure(th, tail).color(palette(th).muted_foreground))
}

fn section() -> El {
    col().w_full().gap(space::X2)
}

/// Only Construct’s own replies carry its name. A nested agent speaks for itself.
pub(crate) fn byline(th: &Theme, item: &ftll_protocol::TurnItem) -> El {
    row()
        .key(format!("chief-byline-{}", item.id))
        .center_y()
        .gap(10.)
        .pb(space::X2)
        .child(brand::construct(th, 34.))
        .child(text::line(th, th.tr("Construct"), brand::SECTION).color(palette(th).foreground))
        .children(item.started_at.map(|at| {
            text::line(th, date(at, "%-I:%M %p"), brand::geist(12., 400., 18.))
                .color(palette(th).muted_foreground)
        }))
}

fn date(at: i64, format: &str) -> String {
    jiff::Timestamp::from_millisecond(at)
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime(format)
                .to_string()
        })
        .unwrap_or_default()
}

fn today(s: &State, th: &Theme) -> El {
    let mut body = stack().child(title(th, th.tr("Today"), date(s.sidebar.now(), "%a, %b %-d")));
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
    let mut needs = section().child(title(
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
    let mut jobs = section().child(title(th, th.tr("Running"), running.clone().count().to_string()));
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
    let mut issues = section().child(title(th, th.tr("Open issues"), t.open_issues.to_string()));
    let counts = &t.cleanup;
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
        (counts.fixed, localized!(th, "fixed", "resueltos")),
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
    let fleet = section()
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
                    String::new()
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
    let budget = section()
        .child(title(
            th,
            th.tr("Daily budget"),
            localized!(th, "{} of {}", "{} de {}", tokens(t.tokens), tokens(t.budget)),
        ))
        .child(parts::progress(
            th,
            0xc101,
            held as f32 / t.budget.max(1) as f32,
            false,
            0,
        ))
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
    body.child(needs)
        .child(
            section().child(
                link(
                    th,
                    "chief-ideas".into(),
                    th.tr("Ideas routed"),
                    &t.ideas_today.to_string(),
                    None,
                )
                .on_press(|s: &mut State| s.switch_chief_tab(Tab::Activity)),
            ),
        )
        .child(jobs)
        .child(issues)
        .child(fleet)
        .child(budget)
}

fn memory(s: &State, th: &Theme) -> El {
    let mut body = stack();
    for (i, label) in [th.tr("About you"), th.tr("Standing orders")]
        .into_iter()
        .enumerate()
    {
        let mut group = section().child(
            row()
                .w_full()
                .center_y()
                .child(
                    text::line(th, label, text::SECTION)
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
        } else if let Some((_, file)) = &s.chief.files[i] {
            let words = if file.is_empty() {
                th.tr("Nothing saved yet.")
            } else {
                file
            };
            group = group.child(text::para(th, words, text::UI).color(palette(th).muted_foreground));
        }
        if let Some((revision, _)) = &s.chief.files[i]
            && let Some(snapshot) = &s.chief.snapshot
        {
            let revision = *revision;
            for proposal in snapshot.proposals.iter().filter(|p| p.path == super::FILES[i]) {
                let id = proposal.id;
                group = group.child(
                    section()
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
    let mut body = stack().child(title(th, th.tr("Activity"), ""));
    if s.chief.activity.is_empty() && s.chief.audit.is_none() {
        body = body
            .child(text::para(th, th.tr("No activity yet."), text::UI).color(palette(th).muted_foreground));
    }
    for entry in &s.chief.activity {
        let mut detail = col().w(0.).grow(1.).shrink().gap(space::X1).child(
            text::para(th, activity_title(th, entry), brand::geist(14., 500., 21.))
                .color(palette(th).foreground),
        );
        if let Some(context) = activity_context(th, entry) {
            detail = detail.child(
                text::para(th, context, brand::geist(13., 400., 20.)).color(palette(th).muted_foreground),
            );
        }
        body = body.child(
            row()
                .w_full()
                .gap(12.)
                .pb(14.)
                .border_sides(glass::BOTTOM, palette(th).border)
                .child(
                    text::figure(
                        th,
                        date(
                            entry.at,
                            if date(entry.at, "%F") == date(s.sidebar.now(), "%F") {
                                "%H:%M"
                            } else {
                                "%b %-d"
                            },
                        ),
                    )
                    .color(palette(th).muted_foreground),
                )
                .child(detail.children(entry.idea.map(|idea| {
                    row().child(
                        theme::button(th, &format!("chief-undo-{idea}"), th.tr("Undo"), Tone::Secondary)
                            .disabled(s.chief.control.is_some())
                            .on_press(move |s: &mut State| s.control_chief(wire::Command::UndoIdea { idea })),
                    )
                }))),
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
