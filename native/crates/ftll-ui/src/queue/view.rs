//! How the queue draws: its rows in the Inbox (the sidebar's two-line anatomy, an amber mark for
//! what waits on you), the catch-up brief at the Inbox's top, the line that says notifications
//! are held, the decision page in the main column (the approval card, the question card, or a
//! decision card), the brief's page, and do-not-disturb on the Notifications settings page.

use crate::i18n::Translate;
use ftll_protocol::queue::{Brief, Entry, Kind, Line};
use rune::{El, ScrollSpec, col, el, memo, row};

use super::{BRIEF, ask_line, asker, entry, place};
use crate::app::State;
use crate::sidebar::threads::ago;
use crate::theme::{self, Status, Theme, glass, motion, parts, size, space, text};
use parts::{Button, Tone};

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
    let version = (
        s.queue.version,
        s.store.shell.seq,
        open,
        now / 60_000,
        theme::key(th),
    );
    memo(key.clone(), version, || {
        let what = if e.urgent {
            localized!(th, "Urgent · {}", "Urgente · {}", ask_line(th.language, e))
        } else {
            ask_line(th.language, e)
        };
        let meta = text::clipped(th, what, text::FIGURE).color(th.ink2);
        let row = parts::two_line_row(
            th,
            &key,
            &asker(s, e),
            Some(Status::Waiting),
            meta,
            Some(ago(th.language, now, e.at)),
        )
        .role("button")
        .focusable(true)
        .hit()
        // Fade the wash without interpolating its ink through transparent black.
        .child(
            el().key("queue-selection")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .paint_order(-1)
                .fill(th.select)
                .opacity(if open { 1.0 } else { 0.0 })
                .motion(motion::SNAP),
        );
        let row = if open { row } else { motion::hover(row, th.hover) };
        let entry = e.key.clone();
        row.on_press(move |s: &mut State| s.open_entry(entry.clone()))
    })
}

pub(crate) fn counts(th: &Theme, brief: &Brief) -> String {
    [
        (brief.completed.len(), "finished"),
        (brief.blocked.len(), "waiting"),
        (brief.failed.len(), "failed"),
        (brief.unread.len(), "unread"),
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
    let Some(brief) = s.store.queue.as_ref().and_then(|q| q.brief.as_ref()) else {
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
                .child(text::para(th, counts(th, brief), text::FIGURE).color(th.ink2))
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
    let held = s.store.queue.as_ref()?.held?;
    let now = s.sidebar.now();
    let (words, dnd) = match held {
        ftll_protocol::hub::outbox::Held::Quiet { until } => (
            localized!(th, "Quiet hours, {}", "Horario de silencio, {}", left(now, until)),
            false,
        ),
        ftll_protocol::hub::outbox::Held::Dnd { until } => (
            localized!(th, "Paused for {}", "En pausa durante {}", left(now, until)),
            true,
        ),
    };
    Some(
        row()
            .key("queue-held")
            .w_full()
            .h(size::ROW)
            .pl(space::X2)
            .gap(space::X2)
            .center_y()
            .child(text::clipped(th, words, text::UI).color(th.ink3).shrink())
            .child(el().grow(1.0))
            .children(dnd.then(|| {
                Button::new(th.tr("Resume"))
                    .tone(Tone::Quiet)
                    .build(th)
                    .key("queue-resume")
                    .on_press(|s: &mut State| s.pause_notifications(None))
            })),
    )
}

// The main column

/// The bar's title while a decision or the brief is open.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let total = s.store.queue.as_ref().map_or(0, |q| q.total);
    let note = match total {
        0 => th.tr("Nothing waits on you").to_owned(),
        1 => "1 waiting".to_owned(),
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
        Some(key) => match entry(s, key) {
            Some(e) => decision(s, th, e),
            None => done(th),
        },
        None => done(th),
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
                .pt(space::X8)
                .pb(space::X12)
                .child(col().w_full().max_w(MEASURE).gap(space::X4).child(body)),
        )
}

/// The decision page's measure.
const MEASURE: f32 = 640.0;

fn done(th: &Theme) -> El {
    col()
        .key("queue-done")
        .w_full()
        .gap(space::X2)
        .child(text::display(th, th.tr("Nothing waits on you")).color(th.ink))
        .child(
            text::para(
                th,
                th.tr("Answers reach the thread or swarm that asked."),
                text::UI,
            )
            .color(th.ink3),
        )
}

/// Who asks and where, over the card: "ftll swarm asks · ftll · this-mac · 4m".
fn source(s: &State, e: &Entry) -> String {
    let who = if e.swarm {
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

/// The decision's head, on a rule: where it stands in the queue as a small matrix readout, then
/// who asks, where and when in the caption face.
fn head(s: &State, th: &Theme, e: &Entry) -> El {
    let entries = s.store.queue.as_ref().map_or(&[][..], |q| &q.entries[..]);
    let at = entries.iter().position(|x| x.key == e.key).map_or(1, |i| i + 1);
    let of = super::total(s).unwrap_or(0).max(entries.len()).max(at);
    row()
        .key("queue-source")
        .w_full()
        .gap(space::X3)
        .center_y()
        .pb(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .child(crate::theme::instrument::number(
            th,
            at,
            crate::theme::instrument::INDEX,
            th.ink,
        ))
        .child(text::figure(th, localized!(th, "of {of}", "de {of}")))
        .child(parts::separator(th))
        .child(text::caption(th, source(s, e)).shrink())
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
            .child(text::para(th, th.tr("Run Git hooks for this push?"), text::READ_STRONG).color(th.ink))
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
        && !(e.key.starts_with("autopilot:") && e.decision_card.is_some()))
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
        .gap(space::X3)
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
    if e.secret_name.is_none()
        && e.push_hooks.is_none()
        && let Some(button) = open_thread(s, th, e)
    {
        column = column.child(motion::screen(
            row().key("queue-thread-link").w_full().child(button),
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
            .tone(Tone::Quiet)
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
    let Some(brief) = s.store.queue.as_ref().and_then(|q| q.brief.as_ref()) else {
        return done(th);
    };
    let relative = |at| {
        let age = ago(th.language, s.sidebar.now(), at);
        if age == th.tr("now") {
            age
        } else {
            localized!(th, "{age} ago", "hace {age}")
        }
    };
    let span = localized!(
        th,
        "{} to {}",
        "{} a {}",
        relative(brief.from),
        relative(brief.to)
    );
    let sections: [(&str, Status, &Vec<Line>); 6] = [
        (th.tr("Waiting on you"), Status::Waiting, &brief.blocked),
        (th.tr("Failed"), Status::Failed, &brief.failed),
        (th.tr("Unread from your swarms"), Status::Idle, &brief.unread),
        (th.tr("Finished"), Status::Done, &brief.completed),
        (th.tr("Decided"), Status::Done, &brief.decisions),
        (th.tr("Merged"), Status::Done, &brief.merged),
    ];
    col()
        .key("queue-brief-page")
        .w_full()
        .gap(space::X6)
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
                        .map(|_| ftll_design::theme::brand::construct(th, 128.).key("brief-construct")),
                )
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(space::X1)
                        .child(text::para(th, th.tr(brief_title(brief)), text::TITLE).color(th.ink))
                        .child(
                            text::para(th, format!("{span} · {}", counts(th, brief)), text::UI)
                                .color(th.ink3),
                        ),
                ),
        )
        // Pick from the current queue so a decision answered elsewhere disappears.
        .children(s.store.queue.as_ref().and_then(|queue| {
            let entry = queue.entries.iter().find(|entry| entry.decision_card.is_some())?;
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
        // A ledger, as Home's: numbered divisions on a rule, their lines on hairlines, no boxes.
        .children(
            sections
                .into_iter()
                .filter(|(_, _, lines)| !lines.is_empty())
                .enumerate()
                .map(|(at, (name, status, lines))| {
                    col()
                        .w_full()
                        .key(format!("queue-brief-{name}"))
                        .child(
                            theme::instrument::heading(th, at + 1, name, status == Status::Waiting)
                                .child(text::figure(th, lines.len().to_string())),
                        )
                        .children(lines.iter().map(|line| brief_line(s, th, line, status, true)))
                }),
        )
        .child(
            row().w_full().child(
                Button::new(th.tr("Dismiss"))
                    .build(th)
                    .key("queue-brief-page-dismiss")
                    .on_press(|s: &mut State| s.dismiss_brief()),
            ),
        )
}

fn brief_line(s: &State, th: &Theme, line: &Line, status: Status, rule: bool) -> El {
    let r = row()
        .w_full()
        .min_h(size::ROW + 4.0)
        .px(space::X2)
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
                .child(crate::thread::markdown::view(th, &line.text, false, None)),
        );
    let r = if rule {
        r.border_sides(glass::BOTTOM, th.line)
    } else {
        r
    };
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
