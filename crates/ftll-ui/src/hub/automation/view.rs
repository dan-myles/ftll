//! The Automations screen: a head with the one way in (New automation), the editor when it is
//! open, then a row per automation, grouped by project when every project shows. A row says what
//! it is, when it fires, what it does and how it last went, with pause or resume at its end.
//! Amber never shows here: nothing in this screen waits on you.

use crate::i18n::Translate;
use ftll_protocol::ProjectId;
use ftll_protocol::automation::{Action, Automation, Ending, FireState, Schedule, Trigger, Weekday};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text_input};

use super::{Editor, Repeat, Then, Unit, When, action_words};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, icon, motion, parts, radius, size, space, text};

/// The screen's measure.
const WIDTH: f32 = 720.0;
/// Rows the swarm page lists before "Show all".
const ON_SWARM: usize = 3;

/// When `at` comes, compactly: "in 5m", "in 3h", "in 2d", "now".
pub fn until(th: &Theme, now: i64, at: i64) -> String {
    let minutes = ((at - now).max(0) + 59_999) / 60_000;
    match minutes {
        0 => th.tr("now").into(),
        1..60 => localized!(th, "in {minutes}m", "en {minutes} min"),
        60..1_440 => localized!(th, "in {}h", "en {} h", minutes / 60),
        _ => localized!(th, "in {}d", "en {} d", minutes / 1_440),
    }
}

fn project_name(s: &State, project: &ProjectId) -> String {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .map_or_else(|| project.to_string(), |p| p.name.clone())
}

/// An automation's state in one mark: paused is quiet; a fire on its way runs; else how it last
/// went.
fn status_of(a: &Automation) -> (Status, &'static str) {
    if a.paused {
        return (Status::Offline, "paused");
    }
    match a.last().map(|f| f.state) {
        Some(FireState::Pending) => (Status::Running, "firing"),
        Some(FireState::Failed) => (Status::Failed, "last run failed"),
        Some(FireState::Done) => (Status::Done, "last run went"),
        None => (Status::Idle, "not fired yet"),
    }
}

/// How an automation last went, in words: "Last ran 2h ago", "Last run failed 7h ago: why".
fn last_words(th: &Theme, a: &Automation, now: i64) -> String {
    let ago = |at: i64| crate::hub::overview::ago(now, at);
    match a.last() {
        None => th.tr("Not fired yet").into(),
        Some(fire) => match fire.state {
            FireState::Pending => th.tr("Firing now").into(),
            FireState::Done => match ago(fire.at).as_str() {
                "now" => th.tr("Last ran just now").into(),
                when => localized!(th, "Last ran {when} ago", "Última ejecución hace {when}"),
            },
            FireState::Failed if fire.message.is_empty() => localized!(
                th,
                "Last run failed {} ago",
                "La última ejecución falló hace {}",
                ago(fire.at)
            ),
            FireState::Failed => localized!(
                th,
                "Last run failed {} ago: {}",
                "La última ejecución falló hace {}: {}",
                ago(fire.at),
                fire.message
            ),
        },
    }
}

/// Render the structured trigger, leaving thread names, schedule values and zones intact.
fn trigger_words(s: &State, a: &Automation) -> String {
    if s.language() == theme::Language::English {
        return a.words.clone();
    }
    let who = |id: &Option<ftll_protocol::ThreadId>| match id {
        Some(id) => s
            .store
            .shell
            .thread(id)
            .map_or_else(|| "el hilo".into(), |t| format!("«{}»", t.title)),
        None => "un hilo".into(),
    };
    match &a.trigger {
        Trigger::Schedule { schedule } => schedule_words(schedule),
        Trigger::ThreadFinished { ending, thread } => {
            let verb = match ending {
                Ending::Any => "termine o falle",
                Ending::Completed => "termine",
                Ending::Failed => "falle",
            };
            format!("Cuando {} {verb}", who(thread))
        }
        Trigger::PrChanged { thread: None } => "Cuando cambie una solicitud de cambio".into(),
        Trigger::PrChanged { thread } => format!("Cuando cambie la solicitud de cambio de {}", who(thread)),
        Trigger::Webhook => "Al recibir una llamada al webhook".into(),
        Trigger::TaskChanged { state } => match state.as_deref() {
            None => "Cuando cambie una tarea del tablero".into(),
            Some("unblocked") => "Cuando se desbloquee una tarea del tablero".into(),
            Some("lease_expired") => "Cuando venza la reserva de una tarea del tablero".into(),
            Some(state) => {
                let status = ftll_protocol::hub::board::TaskStatus::parse(state)
                    .map_or(state, |status| s.tr(status.words()));
                format!("Cuando una tarea del tablero pase a «{status}»")
            }
        },
    }
}

fn schedule_words(schedule: &Schedule) -> String {
    match schedule {
        Schedule::Once { date, time, timezone } => format!("Una vez, el {date} a las {time}, {timezone}"),
        Schedule::FixedTime {
            time,
            weekdays,
            timezone,
        } => {
            let days = if weekdays.is_empty() || weekdays.len() == 7 {
                "Todos los días".into()
            } else {
                weekdays
                    .iter()
                    .map(|d| theme::Language::Spanish.tr(d.short()))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!("{days} a las {time}, {timezone}")
        }
        Schedule::Interval { every_ms } => {
            let (unit, scale) = [("d", 86_400_000), ("h", 3_600_000), ("min", 60_000), ("s", 1000)]
                .into_iter()
                .find(|(_, scale)| every_ms.is_multiple_of(*scale))
                .unwrap_or(("ms", 1));
            format!("Cada {} {unit}", every_ms / scale)
        }
    }
}

/// The room pause or resume takes at a row's end, kept whether it shows or not, so nothing
/// moves under the pointer.
const TOGGLE: f32 = 96.0;

/// One automation's row: its press opens the editor (where pause and resume are too, for the
/// keyboard); pause or resume shows at its end under the pointer. Line two says how it last went,
/// then when it fires and what it does.
fn automation_row(s: &State, th: &Theme, a: &Automation, now: i64) -> El {
    let (status, word) = status_of(a);
    let word = th.tr(word);
    let meta = localized!(
        th,
        "{}. {}, then {}",
        "{}. {}, luego {}",
        last_words(th, a, now),
        trigger_words(s, a),
        action_words(s, &a.action)
    );
    let tail = if a.paused {
        Some(th.tr("paused").to_owned())
    } else {
        a.next_at.map(|at| until(th, now, at))
    };
    let id = a.id.clone();
    let label = match &a.next {
        Some(next) if !a.paused => localized!(
            th,
            "{}, {word}, next {next}",
            "{}, {word}, siguiente {next}",
            a.name
        ),
        _ => format!("{}, {word}", a.name),
    };
    let line = motion::hover(
        parts::two_line_row(
            th,
            &format!("automation-{}", a.id),
            &a.name,
            Some(status),
            text::clipped(th, meta, text::FIGURE).color(if status == Status::Failed {
                th.ink2
            } else {
                th.ink3
            }),
            tail,
        )
        .role("button")
        .label(label)
        .hit(),
        th.hover,
    )
    .grow(1.0)
    .shrink()
    .w(0.0)
    .on_press(move |s: &mut State| s.edit_automation(&id));
    let shown = s.hub.automations.hovered.as_ref() == Some(&a.id);
    let toggle = shown.then(|| toggle(th, a));
    let id = a.id.clone();
    row()
        .key(format!("automation-line-{}", a.id))
        .w_full()
        .gap(space::X2)
        .center_y()
        .on_hover_change(move |s: &mut State, on, _| {
            let hovered = &mut s.hub.automations.hovered;
            if on {
                *hovered = Some(id.clone());
            } else if hovered.as_ref() == Some(&id) {
                *hovered = None;
            }
        })
        .child(line)
        .child(row().w(TOGGLE).justify_end().children(toggle))
}

/// Pause, or Resume for a paused one.
fn toggle(th: &Theme, a: &Automation) -> El {
    let (key, words, act): (String, &str, fn(&mut State, _)) = if a.paused {
        (
            format!("automation-resume-{}", a.id),
            th.tr("Resume"),
            State::resume_automation,
        )
    } else {
        (
            format!("automation-pause-{}", a.id),
            th.tr("Pause"),
            State::pause_automation,
        )
    };
    let id = a.id.clone();
    theme::button(th, &key, words, Tone::Quiet).on_press(move |s: &mut State| act(s, id.clone()))
}

/// The screen's title row in the L frame's top bar.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let project = s.hub.automations.project.as_ref().map(|p| project_name(s, p));
    row()
        .key("automations-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(text::line(th, th.tr("Automations"), text::UI_STRONG).color(th.ink))
        .children(project.map(|name| {
            text::clipped(th, name, text::UI)
                .key("automations-project")
                .color(th.ink3)
                .shrink()
        }))
}

fn head(s: &State, th: &Theme) -> El {
    let shown = s.automations_shown();
    let fact = match shown.len() {
        0 => th.tr("No automations yet").to_owned(),
        1 => "1 automation".to_owned(),
        n => localized!(th, "{n} automations", "{n} automatizaciones"),
    };
    let paused = shown.iter().filter(|a| a.paused).count();
    let fact = if paused > 0 {
        localized!(th, "{fact}, {paused} paused", "{fact}, {paused} en pausa")
    } else {
        fact
    };
    let back = if s.hub.open.is_some() {
        th.tr("Back to the swarm")
    } else {
        th.tr("Close")
    };
    row()
        .key("automations-head")
        .w_full()
        .gap(space::X6)
        .flex_wrap()
        .items_end()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(280.0)
                .gap(space::X2)
                .child(text::line(th, fact, text::TITLE).key("automations-fact").color(th.ink))
                .child(
                    text::para(
                        th,
                        th.tr("Schedules, webhooks and finished threads that start work on your machines. The commander \
                         keeps the time, so they fire while this app is closed."),
                        text::READ,
                    )
                    .color(th.ink2),
                ),
        )
        .child(
            row()
                .gap(space::X2)
                .center_y()
                .child(theme::button(th, "automations-close", back, Tone::Quiet).on_press(State::close_automations))
                .child(theme::button(th, "automation-new", th.tr("New automation"), Tone::Primary).on_press(State::new_automation)),
        )
}

/// A labelled field.
fn labelled(th: &Theme, label: &str, field: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, text::UI_STRONG).color(th.ink))
        .child(field)
}

/// A line of text in the editor, bound to `field` of the open editor.
fn input(
    th: &Theme,
    edit: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    field: fn(&mut Editor) -> &mut TextEdit,
) -> El {
    text_input(edit, th.text(text::UI))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .px(space::X3)
        .py(space::X1)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit_opt(move |s: &mut State| s.hub.automations.editor.as_mut().map(field))
        .on_submit(|s: &mut State, _| s.save_automation())
}

/// Segments that set one of the editor's choices.
fn choice<T: Copy + PartialEq + 'static>(
    th: &Theme,
    key: &str,
    all: &[T],
    on: T,
    name: fn(T) -> &'static str,
    set: fn(&mut Editor, T),
) -> El {
    let names: Vec<&str> = all.iter().map(|t| th.tr(name(*t))).collect();
    let at = all.iter().position(|t| *t == on).unwrap_or(0);
    let all = all.to_vec();
    fit(parts::segmented_with(
        th,
        key,
        &names,
        at,
        move |s: &mut State, i| {
            if let Some(editor) = &mut s.hub.automations.editor {
                set(editor, all[i]);
            }
        },
    ))
}

/// `e` at its own width, not stretched across the column.
fn fit(e: El) -> El {
    row().child(e)
}

/// The days a fixed time fires on: a pill each, filled when on.
fn days(th: &Theme, e: &Editor) -> El {
    row()
        .key("automation-days")
        .role("group")
        .label(th.tr("Days"))
        .gap(space::X1)
        .children(Weekday::ALL.iter().enumerate().map(|(i, day)| {
            let on = e.days[i];
            let pill = row()
                .key(format!("automation-day-{}", day.short()))
                .role("checkbox")
                .label(th.tr(day.short()))
                .checked(on)
                .focusable(true)
                .hit()
                .h(size::CONTROL)
                .px(space::X2)
                .center()
                .radius(radius::pill(size::CONTROL))
                .border(1.0, th.line);
            let pill = if on {
                pill.fill(th.select)
            } else {
                motion::hover(pill, th.hover)
            };
            pill.child(
                text::line(
                    th,
                    th.tr(day.short()),
                    if on { text::UI_STRONG } else { text::UI },
                )
                .color(if on { th.ink } else { th.ink2 }),
            )
            .on_press(move |s: &mut State| {
                if let Some(editor) = &mut s.hub.automations.editor {
                    editor.days[i] = !editor.days[i];
                }
            })
        }))
}

/// The schedule in the commander's words, with its next three fire times.
fn preview(th: &Theme, e: &Editor) -> El {
    let body = match &e.preview {
        None => vec![text::line(th, th.tr("Asking the commander when it fires."), text::UI).color(th.ink3)],
        Some(Err(error)) => vec![text::para(th, error.clone(), text::UI).color(th.fail)],
        Some(Ok(preview)) => {
            let mut lines = vec![
                text::para(
                    th,
                    match (th.language, e.schedule()) {
                        (theme::Language::Spanish, Some(schedule)) => schedule_words(&schedule),
                        _ => preview.words.clone(),
                    },
                    text::UI_STRONG,
                )
                .key("automation-words")
                .color(th.ink),
            ];
            if preview.next.is_empty() {
                lines.push(text::line(th, th.tr("It doesn't fire again."), text::UI).color(th.ink3));
            }
            for (i, next) in preview.next.iter().enumerate() {
                lines.push(
                    row()
                        .key(format!("automation-next-{i}"))
                        .gap(space::X2)
                        .center_y()
                        .child(
                            text::line(
                                th,
                                if i == 0 { th.tr("Next") } else { th.tr("Then") },
                                text::FIGURE,
                            )
                            .color(th.ink3)
                            .w(40.0),
                        )
                        .child(text::line(th, next.clone(), text::UI).color(th.ink2)),
                );
            }
            lines
        }
    };
    col()
        .key("automation-preview")
        .w_full()
        .gap(space::X1)
        .child(text::line(th, th.tr("When it fires"), text::FIGURE).color(th.ink3))
        .children(body)
}

fn when_fields(s: &State, th: &Theme, e: &Editor) -> Vec<El> {
    let mut out = vec![labelled(
        th,
        th.tr("When"),
        choice(th, "automation-when", &When::ALL, e.when, When::name, |e, w| {
            e.when = w
        }),
    )];
    match e.when {
        When::Schedule => {
            out.push(choice(
                th,
                "automation-repeat",
                &Repeat::ALL,
                e.repeat,
                Repeat::name,
                |e, r| e.repeat = r,
            ));
            let zone = || {
                input(
                    th,
                    &e.timezone,
                    "automation-zone",
                    th.tr("Time zone"),
                    "Europe/London",
                    |e| &mut e.timezone,
                )
                .w(240.0)
            };
            match e.repeat {
                Repeat::Every => out.push(
                    row()
                        .gap(space::X2)
                        .center_y()
                        .child(
                            input(th, &e.every, "automation-every", th.tr("How many"), "1", |e| {
                                &mut e.every
                            })
                            .w(72.0),
                        )
                        .child(choice(
                            th,
                            "automation-unit",
                            &Unit::ALL,
                            e.unit,
                            Unit::name,
                            |e, u| e.unit = u,
                        )),
                ),
                Repeat::Daily => {
                    out.push(
                        row()
                            .gap(space::X3)
                            .flex_wrap()
                            .center_y()
                            .child(
                                input(th, &e.time, "automation-time", th.tr("Time"), "09:00", |e| {
                                    &mut e.time
                                })
                                .w(84.0),
                            )
                            .child(days(th, e)),
                    );
                    out.push(zone());
                }
                Repeat::Once => out.push(
                    row()
                        .gap(space::X2)
                        .flex_wrap()
                        .center_y()
                        .child(
                            input(th, &e.date, "automation-date", th.tr("Date"), "2026-12-24", |e| {
                                &mut e.date
                            })
                            .w(128.0),
                        )
                        .child(
                            input(th, &e.time, "automation-time", th.tr("Time"), "09:00", |e| {
                                &mut e.time
                            })
                            .w(84.0),
                        )
                        .child(zone()),
                ),
            }
            out.push(preview(th, e));
        }
        When::ThreadFinished => {
            let names = [th.tr("Finishes or fails"), th.tr("Finishes"), th.tr("Fails")];
            let all = [Ending::Any, Ending::Completed, Ending::Failed];
            let at = all.iter().position(|x| *x == e.ending).unwrap_or(0);
            out.push(fit(parts::segmented_with(
                th,
                "automation-ending",
                &names,
                at,
                move |s: &mut State, i| {
                    if let Some(editor) = &mut s.hub.automations.editor {
                        editor.ending = all[i];
                    }
                },
            )));
            out.push(note(
                th,
                th.tr("Any thread of this project, on any machine. Threads this automation starts never fire it again."),
            ));
        }
        When::PrChanged => out.push(note(
            th,
            th.tr("A thread's pull request opening, merging, closing, or its checks or review changing."),
        )),
        When::Webhook => {
            let base = s
                .store
                .automations
                .hook_base
                .as_deref()
                .unwrap_or(th.tr("the commander"));
            out.push(note(
                th,
                &localized!(th, "A POST to {base}/hooks/… from this machine, the LAN or the tailnet. The commander makes a \
                     secret when you save and shows it once.", "Una solicitud POST a {base}/hooks/… desde este equipo, la red local o la red de Tailscale. Al guardar, el coordinador crea un secreto y lo muestra una sola vez."),
            ));
        }
    }
    out
}

fn note(th: &Theme, words: &str) -> El {
    text::para(th, words, text::UI).color(th.ink3)
}

fn then_fields(s: &State, th: &Theme, e: &Editor, keep: Option<&Automation>) -> Vec<El> {
    if let Some(Action::ContinueThread { thread, .. }) = keep.map(|a| &a.action) {
        let title = s
            .store
            .shell
            .thread(thread)
            .map(|t| t.title.clone())
            .unwrap_or_else(|| thread.to_string());
        return vec![labelled(
            th,
            &localized!(th, "Then send {title}", "Después enviar {title}"),
            input(
                th,
                &e.brief,
                "automation-brief",
                th.tr("Message"),
                th.tr("What to say"),
                |e| &mut e.brief,
            )
            .w_full()
            .min_h(72.0),
        )];
    }
    let mut out = vec![labelled(
        th,
        th.tr("Then"),
        choice(th, "automation-then", &Then::ALL, e.then, Then::name, |e, t| {
            e.then = t
        }),
    )];
    match e.then {
        Then::StartThread => {
            out.push(labelled(
                th,
                th.tr("Brief"),
                input(
                    th,
                    &e.brief,
                    "automation-brief",
                    th.tr("Brief"),
                    th.tr("What the new thread should do. What fired it follows."),
                    |e| &mut e.brief,
                )
                .w_full()
                .min_h(72.0),
            ));
            let machines: Vec<String> = s
                .store
                .shell
                .projects
                .iter()
                .find(|p| p.id == e.project)
                .map(|p| p.checkouts.iter().map(|c| c.machine.to_string()).collect())
                .unwrap_or_default();
            let mut names = vec![th.tr("Any machine").to_owned()];
            names.extend(machines.iter().cloned());
            let at = e
                .machine
                .as_ref()
                .and_then(|m| machines.iter().position(|x| x == m.as_str()))
                .map_or(0, |i| i + 1);
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            out.push(
                row()
                    .w_full()
                    .gap(space::X3)
                    .flex_wrap()
                    .items_end()
                    .child(
                        labelled(
                            th,
                            th.tr("Model"),
                            input(
                                th,
                                &e.model,
                                "automation-model",
                                th.tr("Model"),
                                th.tr("The project's default"),
                                |e| &mut e.model,
                            )
                            .w(240.0),
                        )
                        .w(240.0),
                    )
                    .child(
                        labelled(
                            th,
                            th.tr("Runs on"),
                            fit(parts::segmented_with(
                                th,
                                "automation-machine",
                                &refs,
                                at,
                                move |s: &mut State, i| {
                                    if let Some(editor) = &mut s.hub.automations.editor {
                                        editor.machine =
                                            i.checked_sub(1).map(|i| machines[i].as_str().into());
                                    }
                                },
                            )),
                        )
                        .w_fit(),
                    ),
            );
        }
        Then::WakeSwarm => out.push(labelled(
            th,
            th.tr("Hint"),
            input(
                th,
                &e.hint,
                "automation-hint",
                th.tr("Hint"),
                th.tr("What the swarm should look at"),
                |e| &mut e.hint,
            )
            .w_full(),
        )),
    }
    out
}

/// The editor: name, when, then, the commander's words for the schedule, and Save.
fn editor(s: &State, th: &Theme, e: &Editor) -> El {
    let keep = e.editing.as_ref().and_then(|id| s.store.automations.get(id));
    let title = if e.editing.is_some() {
        th.tr("Edit automation")
    } else {
        th.tr("New automation")
    };
    let mut actions = row()
        .key("automation-actions")
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(
            theme::button_keys(
                th,
                "automation-save",
                if e.saving.is_some() {
                    th.tr("Saving")
                } else {
                    th.tr("Save")
                },
                Tone::Primary,
                Keys::Return,
            )
            .on_press(State::save_automation),
        )
        .child(
            theme::button(th, "automation-cancel", th.tr("Cancel"), Tone::Quiet)
                .on_press(State::cancel_automation_edit),
        );
    if let Some(a) = keep {
        let (run, delete, rotate) = (a.id.clone(), a.id.clone(), a.id.clone());
        actions = actions
            .child(el().grow(1.0))
            .child(
                theme::button(th, "automation-run", th.tr("Run now"), Tone::Secondary)
                    .on_press(move |s: &mut State| s.run_automation(run.clone())),
            )
            .child(toggle(th, a))
            .children((e.when == When::Webhook).then(|| {
                theme::button(th, "automation-rotate", th.tr("New secret"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.rotate_automation_secret(rotate.clone()))
            }))
            .child(
                theme::button(th, "automation-delete", th.tr("Delete"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.delete_automation(delete.clone())),
            );
    }
    col()
        .key("automation-editor")
        .role("form")
        .label(title)
        .w_full()
        .padding(space::X5)
        .gap(space::X4)
        .radius(radius::CARD)
        .border(1.0, th.line)
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(text::line(th, title, text::UI_STRONG).color(th.ink))
                .child(
                    text::clipped(th, project_name(s, &e.project), text::UI)
                        .color(th.ink3)
                        .shrink(),
                ),
        )
        .child(labelled(
            th,
            th.tr("Name"),
            input(
                th,
                &e.name,
                "automation-name",
                th.tr("Name"),
                th.tr("Morning standup"),
                |e| &mut e.name,
            )
            .w_full(),
        ))
        .children(when_fields(s, th, e))
        .children(then_fields(s, th, e, keep))
        .children(e.error.as_ref().map(|error| {
            text::para(th, error.clone(), text::UI)
                .key("automation-error")
                .color(th.fail)
        }))
        .child(actions)
}

/// A webhook's secret, shown once after it is made.
fn secret(s: &State, th: &Theme, id: &ftll_protocol::automation::AutomationId, secret: &str) -> El {
    let base = s
        .store
        .automations
        .hook_base
        .as_deref()
        .unwrap_or("http://<commander>");
    let url = format!("{base}/hooks/{id}");
    col()
        .key("automation-secret")
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .radius(radius::CARD)
        .border(1.0, th.line_strong)
        .child(text::line(th, th.tr("Its webhook is ready"), text::UI_STRONG).color(th.ink))
        .child(
            text::para(
                th,
                th.tr("POST to this address with the secret as a bearer token. The secret shows this once; make a new \
                 one from the automation if it is lost."),
                text::UI,
            )
            .color(th.ink2),
        )
        .child(text::para(th, url, text::CODE).key("automation-secret-url").color(th.ink))
        .child(
            text::para(th, format!("Authorization: Bearer {secret}"), text::CODE)
                .key("automation-secret-value")
                .color(th.ink),
        )
        .child(
            row().pt(space::X1).child(
                theme::button(th, "automation-secret-done", th.tr("Done"), Tone::Secondary)
                    .on_press(State::dismiss_automation_secret),
            ),
        )
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    let ui = &s.hub.automations;
    let now = s.sidebar.now();
    let shown = s.automations_shown();
    let mut list: Vec<El> = Vec::new();
    let mut project: Option<&ProjectId> = None;
    for a in &shown {
        if ui.project.is_none() && project != Some(&a.project) {
            project = Some(&a.project);
            list.push(parts::list_group(th, &project_name(s, &a.project)).mt(space::X2));
        }
        list.push(automation_row(s, th, a, now));
    }
    if shown.is_empty() && ui.editor.is_none() {
        list.push(
            text::para(
                th,
                th.tr("None yet. Start a thread every morning, wake the swarm when a pull request changes, or let \
                 another service call a webhook."),
                text::UI,
            )
            .key("automations-empty")
            .color(th.ink3),
        );
    }
    let body = col()
        .key("automations-body")
        .w_full()
        .max_w(WIDTH)
        .gap(space::X6)
        .child(head(s, th))
        .children(ui.error.as_ref().map(|error| {
            row()
                .key("automations-error")
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::para(th, error.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
        }))
        .children(ui.secret.as_ref().map(|(id, value)| secret(s, th, id, value)))
        .children(ui.editor.as_ref().map(|e| editor(s, th, e)))
        .child(
            col()
                .key("automations-list")
                .w_full()
                .gap(space::X1)
                .children(list),
        );
    col()
        .key("automations")
        .role("main")
        .label(th.tr("Automations"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .px(space::X8)
                .pt(space::X8)
                .pb(space::X12)
                .items_center()
                .child(body),
        )
}

/// The swarm page's Automations section: its count, a few rows, and the ways in.
pub fn section(s: &State, th: &Theme, project: &ProjectId) -> Vec<El> {
    let mine: Vec<&Automation> = s
        .store
        .automations
        .automations
        .iter()
        .filter(|a| &a.project == project)
        .collect();
    let now = s.sidebar.now();
    let mut out = vec![crate::hub::overview::heading(
        th,
        "hub-automations",
        &icon::CLOCK,
        th.tr("Automations"),
        Some(mine.len()),
    )];
    for a in mine.iter().take(ON_SWARM) {
        let (status, _) = status_of(a);
        let id = a.id.clone();
        let place = project.clone();
        let meta = if a.paused {
            localized!(th, "Paused. {}", "En pausa. {}", trigger_words(s, a))
        } else {
            trigger_words(s, a)
        };
        out.push(
            motion::hover(
                parts::two_line_row(
                    th,
                    &format!("hub-automation-{}", a.id),
                    &a.name,
                    Some(status),
                    text::clipped(th, meta, text::FIGURE).color(th.ink3),
                    a.next_at.filter(|_| !a.paused).map(|at| until(th, now, at)),
                )
                .role("button")
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| {
                s.open_automations(Some(place.clone()));
                s.edit_automation(&id);
            }),
        );
    }
    if mine.is_empty() {
        out.push(crate::hub::overview::quiet(
            th,
            th.tr("None yet. A schedule or a webhook can wake it."),
        ));
    }
    let (all, new) = (project.clone(), project.clone());
    out.push(
        row()
            .key("hub-automation-actions")
            .w_full()
            .px(space::X2)
            .pt(space::X1)
            .gap(space::X2)
            .child(
                theme::button(
                    th,
                    "hub-automations-all",
                    if mine.len() > ON_SWARM {
                        th.tr("Show all")
                    } else {
                        th.tr("Open")
                    },
                    Tone::Quiet,
                )
                .on_press(move |s: &mut State| s.open_automations(Some(all.clone()))),
            )
            .child(
                theme::button(th, "hub-automation-new", th.tr("New automation"), Tone::Quiet).on_press(
                    move |s: &mut State| {
                        s.open_automations(Some(new.clone()));
                        s.new_automation();
                    },
                ),
            ),
    );
    out
}
