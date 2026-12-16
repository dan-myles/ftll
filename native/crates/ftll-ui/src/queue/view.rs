//! How the queue draws: its rows in the Inbox (the sidebar's two-line anatomy, an amber mark for
//! what waits on you), the catch-up brief at the Inbox's top, the line that says notifications
//! are held, the decision page in the main column (the approval card, the question card, or a
//! decision card), the brief's page, and do-not-disturb on the Notifications settings page.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::queue::{Brief, Entry, Kind, Line};
use rune::{El, ScrollSpec, col, memo, row};

use super::{BRIEF, HELD, ask_line, asker, entry, overview, place};
use crate::app::State;
use crate::sidebar::threads::ago;
use crate::theme::{self, Status, Theme, glass, motion, parts, size, space, text};
use parts::{Button, Keys, Tone};

/// "45 min" or "3 h": how long until `until`.
fn left(now: i64, until: i64) -> String {
    let minutes = ((until - now).max(0) + 59_999) / 60_000;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h", (minutes + 30) / 60)
    }
}

// The Inbox

/// Entry `i`'s row in the Inbox: who asks, then what, with how long it has waited.
pub fn row_at(s: &State, th: &Theme, i: usize) -> El {
    let Some(e) = s.store.queue.as_ref().and_then(|q| q.entries.get(i)) else {
        return col();
    };
    let key = format!("queue-{}", e.key);
    let open = s.queue.open.as_deref() == Some(e.key.as_str());
    let now = s.sidebar.now();
    let title = asker(s, e);
    let private = e.secret_name.is_some();
    let source = if private {
        e.machine.as_ref().map_or_else(
            || title.clone(),
            |machine| format!("{title} · {}", crate::machines::name_of(s, machine)),
        )
    } else {
        place(s, e)
    };
    let push = e
        .push_hooks
        .as_ref()
        .and_then(|h| h.preview.as_deref())
        .map(|p| p.count);
    let version = (
        push,
        &source,
        &title,
        s.queue.version,
        s.store.shell.seq,
        open,
        now / 60_000,
        theme::key(th),
    );
    memo(key.clone(), version, || {
        let mut what = if let Some(count) = push {
            crate::git::review_push::push_label(th, count)
        } else if private {
            localized!(th, "Provide a secret", "Proporcionar un secreto")
        } else {
            ask_line(s, e)
        };
        if e.urgent {
            what = localized!(th, "Urgent · {what}", "Urgente · {what}");
        }
        let p = brand::palette(th);
        let meta = if e.key.starts_with("alert:breaker:") && !e.detail.is_empty() {
            &e.detail
        } else if source.is_empty() || e.swarm {
            &title
        } else {
            &source
        };
        let base = row()
            .key(key.clone())
            .w_full()
            .h(size::INBOX_ROW)
            .px(11.)
            .center_y()
            .gap(9.)
            .radius(theme::radius::CONTROL)
            .role("button")
            .focusable(true)
            .hit()
            .label(format!("{what} · {meta}"))
            // Fade the selection behind the text without changing the row’s shape.
            .child(
                parts::selected_row(th, rune::el().key("selection").absolute(0., 0.).w_full().h_full())
                    .motion(motion::HAND)
                    .opacity(if open { 1. } else { 0. }),
            )
            .child(parts::mark(
                th,
                if e.kind == Kind::Alert && !e.urgent {
                    Status::Offline
                } else {
                    Status::Waiting
                },
            ))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .w(0.)
                    .gap(3.)
                    .child(
                        text::clipped(th, &what, brand::geist(14., 410., 21.))
                            .color(p.sidebar_foreground)
                            .help(what.clone()),
                    )
                    .child(text::clipped(th, meta, brand::geist(12., 400., 18.)).color(p.muted_foreground)),
            )
            .child(
                text::line(th, ago(th.language, now, e.at), brand::mono(11., 400., 17.))
                    .color(p.muted_foreground),
            );
        let row = if open { base } else { motion::hover(base, th.hover) };
        let entry = e.key.clone();
        row.on_press(move |s: &mut State| s.open_entry(entry.clone()))
    })
}

pub(crate) fn counts(th: &Theme, brief: &Brief, waiting: u32) -> String {
    [
        (brief.completed.len(), "finished"),
        (waiting as usize, "waiting"),
        (brief.failed.len(), "failed"),
        (brief.decisions.len(), "decided"),
        (brief.merged.len(), "merged"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, word)| format!("{n} {}", th.tr(word)))
    .collect::<Vec<_>>()
    .join(" · ")
}

pub(crate) fn brief_title(brief: &Brief) -> &'static str {
    if brief.dnd {
        "While notifications were paused"
    } else {
        "While you were away"
    }
}

/// The catch-up brief at the Inbox's top: what happened, in figures, to read or put away.
pub fn brief_row(s: &State, th: &Theme) -> El {
    let Some(queue) = &s.store.queue else { return col() };
    let Some(brief) = queue.brief.as_ref() else {
        return col();
    };
    let open = s.queue.open.as_deref() == Some(BRIEF);
    col()
        .key("queue-brief")
        .w_full()
        .pt(space::X1)
        .pb(space::X2)
        // Open in the main pane, the card is the current row: a square selection, and Read
        // goes, since it is already being read.
        .child((if open { parts::selected_row } else { glass::card })(
            th,
            col()
                .w_full()
                .px(space::X3)
                .py(space::X3)
                .gap(space::X1)
                .child(text::line(th, th.tr(brief_title(brief)), text::UI_STRONG).color(th.ink))
                .child(text::para(th, counts(th, brief, queue.total), text::FIGURE).color(th.ink2))
                .child(
                    row()
                        .w_full()
                        .pt(space::X2)
                        .gap(space::X2)
                        .center_y()
                        .children((!open).then(|| {
                            Button::new(th.tr("Read"))
                                .tone(Tone::Secondary)
                                .build(th)
                                .key("queue-brief-read")
                                .on_press(|s: &mut State| s.open_brief())
                        }))
                        .child(
                            Button::new(th.tr("Dismiss"))
                                .tone(Tone::Quiet)
                                .build(th)
                                .key("queue-brief-dismiss")
                                // Alone on its line, its words start on the card's inset.
                                .ml(if open { -space::X3 } else { 0.0 })
                                .on_press(|s: &mut State| s.dismiss_brief()),
                        ),
                ),
        ))
}

/// Above the Inbox while notifications are held: why, for how long, and a way out of
/// do-not-disturb.
pub fn inbox_head(s: &State, th: &Theme) -> Option<El> {
    let mut head = col()
        .w_full()
        .gap(space::X2)
        .px(size::LIST_INSET)
        .pt(space::X3)
        .child(text::line(th, th.tr("Inbox"), brand::geist(12., 540., 18.)).color(th.ink3));
    if let Some(held) = s.store.queue.as_ref().and_then(|q| q.held) {
        let left = left(s.sidebar.now(), held.until());
        let dnd = matches!(held, ftll_protocol::hub::outbox::Held::Dnd { .. });
        let label = if dnd {
            localized!(th, "Paused for {left}", "En pausa durante {left}")
        } else {
            localized!(th, "Quiet hours, {left}", "Horario de silencio, {left}")
        };
        head = head.child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2)
                .child(
                    theme::button(th, "queue-held", &label, Tone::Quiet)
                        .on_press(|s: &mut State| s.open_entry(HELD.into())),
                )
                .children(dnd.then(|| {
                    theme::button(th, "queue-resume", th.tr("Resume"), Tone::Quiet)
                        .on_press(|s: &mut State| s.pause_notifications(None))
                })),
        );
    }
    Some(head)
}

// The main column

/// The bar's title while a decision or the brief is open.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let total = s.store.queue.as_ref().map_or(0, |q| q.total);
    let note = match total {
        0 => th.tr("Nothing waits on you").to_owned(),
        1 => localized!(th, "1 waiting", "1 pendiente"),
        n => localized!(th, "{n} waiting", "{n} pendientes"),
    };
    row()
        .key("queue-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(crate::theme::icon::icon(&crate::theme::icon::INBOX, th.action))
        .child(text::line(th, th.tr("Inbox"), text::READ_STRONG).color(th.ink))
        .child(text::clipped(th, note, text::UI).color(th.ink3).shrink())
}

/// The open decision, or the brief, filling the main column.
pub fn page(s: &State, th: &Theme) -> El {
    let body = match s.queue.open.as_deref() {
        Some(BRIEF) => brief_page(s, th),
        Some(HELD) => overview::held(s, th),
        Some(key) => match entry(s, key) {
            Some(e) => decision(s, th, e),
            None => return overview::clear(th),
        },
        None => return overview::clear(th),
    };
    col()
        .key("queue-page")
        .role("main")
        .label(th.tr("Inbox"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .items_center()
                .px(space::X8)
                .pt(50.)
                .pb(space::X12)
                .child(col().w_full().max_w(size::HOME_WIDTH).gap(space::X4).child(body)),
        )
}

/// Who asks and where, over the card: "ftll swarm asks · ftll · this-mac · 4m".
fn source(s: &State, e: &Entry) -> String {
    let who = if e.swarm && !super::from_chief(s, e) {
        crate::hub::outbox::asks(s, e.project.as_ref())
    } else {
        asker(s, e)
    };
    let mut parts = vec![who];
    let place = place(s, e);
    if !place.is_empty() {
        parts.push(place);
    }
    parts.push(ago(s.language(), s.sidebar.now(), e.at));
    parts.join(" · ")
}

fn head(s: &State, th: &Theme, e: &Entry) -> El {
    let action = if e.push_hooks.is_some() || e.secret_name.is_some() {
        None
    } else if super::from_chief(s, e) {
        Some(
            theme::button(
                th,
                "queue-open-chief",
                &localized!(th, "Open Construct", "Abrir constructo"),
                Tone::Secondary,
            )
            .on_press(State::open_chief),
        )
    } else if e.swarm {
        e.project.clone().map(|project| {
            theme::button(th, "queue-open-swarm", th.tr("Open swarm"), Tone::Secondary).on_press(
                move |s: &mut State| {
                    s.close_entry();
                    s.open_hub(project.clone())
                },
            )
        })
    } else {
        open_thread(s, th, e)
    };
    let title = match e.item.as_ref().map(|item| &item.body) {
        _ if e.secret_name.is_some() => localized!(th, "Provide a secret", "Proporcionar un secreto"),
        Some(ftll_protocol::TurnItemBody::ApprovalRequest {
            kind: ftll_protocol::ApprovalKind::Command,
            ..
        }) => {
            if let Some(machine) = &e.machine {
                let name = crate::machines::name_of(s, machine);
                localized!(
                    th,
                    "Run this command on {name}?",
                    "¿Ejecutar este comando en {name}?"
                )
            } else {
                th.tr("Run this command?").into()
            }
        }
        _ if e.push_hooks.as_ref().is_some_and(|h| h.preview.is_some()) => {
            localized!(th, "Push these commits?", "¿Subir estos commits?")
        }
        _ if e.key.starts_with("alert:breaker:") => ask_line(s, e),
        _ => e
            .decision_card
            .as_ref()
            .filter(|card| !card.question.trim().is_empty())
            .map(|card| card.question.clone())
            .unwrap_or_else(|| ask_line(s, e)),
    };
    overview::heading(th, title, source(s, e), action).key("queue-source")
}

fn decision(s: &State, th: &Theme, e: &Entry) -> El {
    let key = e.key.clone();
    // A request reads as its card does in its thread: the same card, the same buttons and keys.
    let request = e.secret_name.is_none()
        && e.push_hooks.is_none()
        && s.queue.item.as_ref().is_some_and(|item| {
            item.status == ftll_protocol::ItemStatus::Running && item.body.request().is_some()
        });
    let card = if let Some(name) = &e.secret_name {
        super::private::card(s, th, e, name)
    } else if let Some(hooks) = &e.push_hooks {
        let decline = key.clone();
        let answer = key.clone();
        crate::approvals::waiting_request(th, format!("push-{key}"))
            .children(hooks.preview.is_none().then(|| {
                text::para(th, th.tr("Run Git hooks for this push?"), text::READ_STRONG).color(th.ink)
            }))
            .child(crate::git::actions_view::hook_prompt(
                s,
                th,
                hooks,
                s.queue.sent.iter().any(|(k, _)| k == &key),
                (s.queue.remember_hooks, |s| {
                    s.queue.remember_hooks = !s.queue.remember_hooks
                }),
                (open_thread(s, th, e), move |s| s.dismiss_entry(&decline)),
                move |s, choice| {
                    s.answer_entry(
                        &answer,
                        ftll_protocol::queue::Answer::Text {
                            text: choice.label().into(),
                        },
                    )
                },
            ))
    } else {
        match s.queue.item.as_ref() {
            Some(item) => crate::approvals::item(item, s, th).unwrap_or_else(|| notice(s, th, e)),
            None => notice(s, th, e),
        }
    };
    // Autopilot supplies the same explanation in plain text for the audit log.
    let detail = (e.kind == Kind::Notice
        && !e.detail.is_empty()
        && e.decision_card
            .as_ref()
            .is_none_or(|card| !e.key.starts_with("autopilot:") && card.context != e.detail))
    .then(|| {
        motion::screen(
            crate::thread::markdown::view(th, &e.detail, false, None).key(format!("queue-detail-{key}")),
        )
    });
    // Consecutive requests share a frame. The new controls take over at once.
    let column = if request {
        col().key("queue-request").motion(motion::SNAP)
    } else {
        motion::replace(col()).key(format!("queue-decision-{key}"))
    };
    let mut column = column
        .w_full()
        .gap(size::NEW_THREAD_GAP)
        .child(head(s, th, e))
        .children(super::decision::summary(s, th, e))
        .children(detail)
        .child(card);
    if let Some((_, message)) = s.queue.error.as_ref().filter(|(k, _)| *k == e.key) {
        column = column.child(failure(th, message));
    } else if let Some(failed) = &e.failed {
        column = column.child(failure(
            th,
            &localized!(
                th,
                "Your last answer didn't reach it: {failed}",
                "No se recibió tu última respuesta: {failed}"
            ),
        ));
    }
    column
}

pub(super) fn open_thread(s: &State, th: &Theme, e: &Entry) -> Option<El> {
    let thread = e
        .thread
        .clone()
        .filter(|t| !e.swarm && s.store.shell.thread(t).is_some())?;
    Some(
        Button::new(th.tr("Open thread"))
            .tone(Tone::Secondary)
            .build(th)
            .key("queue-open-thread")
            .on_press(move |s: &mut State| {
                s.close_entry();
                s.open_thread(thread.clone());
            }),
    )
}

fn failure(th: &Theme, message: &str) -> El {
    parts::failure(th, message).key("queue-error")
}

fn notice(s: &State, th: &Theme, e: &Entry) -> El {
    let key = e.key.clone();
    let mut actions = Vec::new();
    for (i, option) in e.options.iter().enumerate() {
        let key = key.clone();
        let tone = if e.recommended == Some(i as u32) {
            Tone::Primary
        } else {
            Tone::Secondary
        };
        let id = format!("queue-option-{i}");
        actions.push(if e.kind == Kind::Approval && !s.can_approve() {
            crate::approvals::offline_button(th, id, option, tone)
        } else {
            Button::new(option.clone())
                .tone(tone)
                .build(th)
                .key(id)
                .on_press(move |s: &mut State| s.answer_option(&key, i))
        });
    }
    actions.push(
        Button::new(th.tr("Dismiss"))
            .tone(Tone::Quiet)
            .build(th)
            .key("queue-dismiss")
            .on_press(move |s: &mut State| s.dismiss_entry(&key)),
    );
    let ask = match e.kind {
        // An alert's detail is its own words; a notice's is above the card, in Markdown.
        Kind::Alert if !e.detail.is_empty() => format!("{}. {}", e.title, e.detail),
        _ => e.title.clone(),
    };
    parts::decision_card(th, true, &asker(s, e), &place(s, e), &ask, None, actions)
}

// The brief's page

fn brief_page(s: &State, th: &Theme) -> El {
    let Some((queue, brief)) = s
        .store
        .queue
        .as_ref()
        .and_then(|q| q.brief.as_ref().map(|brief| (q, brief)))
    else {
        return overview::clear(th);
    };
    let from = crate::chief::view::date(brief.from, "%a, %b %-d · %-I:%M %p");
    let read = theme::button(
        th,
        "queue-brief-page-dismiss",
        &localized!(th, "Mark as read", "Marcar como leído"),
        Tone::Secondary,
    )
    .on_press(State::dismiss_brief);
    // Blocked threads and unread notices were sampled when the brief was
    // written. Only the live queue knows which still need an answer.
    let featured = queue.entries.iter().find(|entry| {
        entry.decision_card.as_ref().is_some_and(|card| {
            super::from_chief(s, entry) || card.options.iter().any(|option| option.diagram.is_some())
        })
    });
    let sections: [(&str, Status, &Vec<Line>); 4] = [
        (th.tr("Failed"), Status::Failed, &brief.failed),
        (th.tr("Finished"), Status::Done, &brief.completed),
        (th.tr("Decided"), Status::Done, &brief.decisions),
        (th.tr("Merged"), Status::Done, &brief.merged),
    ];
    col()
        .key("queue-brief-page")
        .w_full()
        .gap(size::NEW_THREAD_GAP)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .children(
                    s.store
                        .hubs
                        .chief
                        .as_ref()
                        .and_then(|chief| chief.project.as_ref())
                        .map(|_| brand::construct(th, 128.).key("brief-construct")),
                )
                .child(
                    overview::heading(
                        th,
                        th.tr(brief_title(brief)).to_owned(),
                        localized!(th, "Since {from}", "Desde {from}"),
                        Some(read),
                    )
                    .grow(1.)
                    .shrink()
                    .w(0.),
                ),
        )
        // Pick from the current queue so a decision answered elsewhere disappears.
        .children(featured.and_then(|entry| {
            let key = entry.key.clone();
            Some(
                col()
                    .w_full()
                    .gap(space::X4)
                    .child(super::decision::summary(s, th, entry)?)
                    .child(
                        row().child(
                            Button::new(th.tr("Review decision"))
                                .tone(Tone::Secondary)
                                .build(th)
                                .key("brief-review-decision")
                                .on_press(move |s: &mut State| s.open_entry(key.clone())),
                        ),
                    ),
            )
        }))
        .children(overview::waiting(s, th, &queue.entries, featured))
        .children(
            sections
                .into_iter()
                .filter(|(_, _, lines)| !lines.is_empty())
                .map(|(name, status, lines)| {
                    overview::section(th, name)
                        .key(format!("queue-brief-{name}"))
                        .child(
                            col()
                                .w_full()
                                .children(lines.iter().map(|line| brief_line(s, th, line, status))),
                        )
                }),
        )
        .child(
            overview::actions(th)
                .child(
                    theme::button(th, "queue-brief-close", th.tr("Dismiss"), Tone::Quiet)
                        .on_press(State::dismiss_brief),
                )
                .children((!queue.entries.is_empty()).then(|| {
                    theme::button_keys(
                        th,
                        "queue-brief-next",
                        &localized!(th, "Review next", "Revisar siguiente"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(State::next_request)
                })),
        )
}

fn brief_line(s: &State, th: &Theme, line: &Line, status: Status) -> El {
    let project = line.project.as_ref().and_then(|id| {
        s.store
            .shell
            .projects
            .iter()
            .find(|p| &p.id == id && !p.sidebar.scratch)
    });
    let r = row()
        .w_full()
        .min_h(size::NEW_THREAD_ROW)
        .border_sides(glass::TOP, brand::palette(th).border)
        .py(space::X1)
        .gap(space::X3)
        .center_y()
        .child(parts::mark(th, status))
        // Its words may name code: the transcript's Markdown draws it.
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.)
                .child(crate::thread::markdown::view(th, &line.text, false, None))
                .children(project.map(|project| {
                    text::clipped(th, &project.name, text::NEW_THREAD_META)
                        .color(brand::palette(th).muted_foreground)
                })),
        );
    match line.thread.clone().filter(|t| s.store.shell.thread(t).is_some()) {
        Some(thread) => motion::hover(r.role("button").hit(), th.hover).on_press(move |s: &mut State| {
            s.close_entry();
            s.open_thread(thread.clone());
        }),
        None => r,
    }
}

// Settings

/// Do-not-disturb on the Notifications page: where it stands, and for how long to pause.
pub fn dnd_row(s: &State, th: &Theme) -> (String, El) {
    let now = s.sidebar.now();
    let until = s
        .store
        .queue
        .as_ref()
        .and_then(|q| q.dnd_until)
        .filter(|u| *u > now);
    let about = match until {
        Some(until) => localized!(
            th,
            "Paused, {} left. The Inbox still keeps everything.",
            "En pausa, quedan {}. La bandeja conserva todo.",
            left(now, until)
        ),
        None => th
            .tr("Hold every notification for a while. The Inbox still keeps everything.")
            .to_owned(),
    };
    let mut buttons = row().flex_wrap().gap(space::X2).center_y();
    for (label, minutes, key) in [
        ("1 hour", 60, "queue-pause-60"),
        ("4 hours", 240, "queue-pause-240"),
        ("1 day", 1_440, "queue-pause-1440"),
    ] {
        buttons = buttons.child(
            Button::new(th.tr(label))
                .build(th)
                .key(key)
                .on_press(move |s: &mut State| s.pause_notifications(Some(minutes))),
        );
    }
    if until.is_some() {
        buttons = buttons.child(
            Button::new(th.tr("Resume"))
                .tone(Tone::Primary)
                .build(th)
                .key("queue-pause-off")
                .on_press(|s: &mut State| s.pause_notifications(None)),
        );
    }
    (about, buttons)
}

/// Whether the main column shows the queue now.
pub fn showing(s: &State) -> bool {
    s.queue.open.is_some()
        && !s.swarms.open
        && !s.feedback.open
        && !s.hub.automations.open
        && !s.sidebar.settings
        && !s.machines.open
        && s.hub.open.is_none()
        // Pull requests (N3)
        && s.pulls.open.is_none()
}

/// The theme `version` part a memo of anything above must include.
pub fn version(s: &State) -> (u64, Option<&str>) {
    (s.queue.version, s.queue.open.as_deref())
}
