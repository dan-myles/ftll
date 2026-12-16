//! Batches (COMMANDER's swarm launches, unit H10), as the app shows them: one ask fanned out to
//! many agents. The user's word for the orchestrator is swarm; a fan-out is a **batch**.
//!
//! - **The card** (A1's `parts::batch`, docs/DESIGN.md §20.4) in its swarm's overview: a pixel
//!   mark per agent, the count landing, the last to land; settled, the summary in place. Pressing
//!   it opens the batch.
//! - **The batch view** takes the page's right column: every item with its state, machine and
//!   result, and once it settles its collected report. Opening an item opens its thread.
//! - **The start sheet** ([`start`]) launches one, from a swarm's overview or ⌘K.
//!
//! Batches ride `subscribe_hub` ([`ftll_protocol::hub::Hubs::batches`]); a launch is
//! `swarm.launch`, a cancel `swarm.cancel`, and the report `swarm.report`.

use crate::i18n::Translate;
mod rollup;
pub(super) use rollup::overview;
pub mod scenes;
pub mod start;

#[cfg(test)]
mod tests;

use std::hash::{Hash, Hasher};

use ftll_client::Update;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::swarm::{self as wire, Batch, BatchId, BatchState, ItemState, Owner};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, ScrollSpec, col, el, row};

use crate::app::State;
use crate::hub::overview::quiet;
use crate::theme::parts::{self, BatchAgent, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, size, space, text};

/// Settled batches a swarm's overview keeps as cards under its running ones.
const SETTLED_CARDS: usize = 1;

/// What batches hold between frames.
#[derive(Debug, Default)]
pub struct BatchUi {
    /// The batch whose view takes the swarm page's right column.
    pub open: Option<BatchId>,
    /// The start sheet, while it shows.
    pub start: Option<start::Start>,
    pub admission: crate::theme::glass::Admission,
    /// A batch just launched, whose view opens once the stream has it.
    pub pending: Option<BatchId>,
    /// The report asked for, and the batch it is for.
    pub asked: Option<(RequestId, BatchId)>,
    /// The open batch's report, once read.
    pub report: Option<(BatchId, String)>,
    /// Cancel was pressed once: the next press cancels.
    pub confirm_cancel: bool,
    show_all: bool,
}

/// An item's mark and its state in words.
pub fn status_of(state: ItemState) -> (Status, &'static str) {
    match state {
        ItemState::Queued => (Status::Idle, "queued"),
        ItemState::Starting => (Status::Running, "starting"),
        ItemState::Running => (Status::Running, "working"),
        ItemState::Waiting => (Status::Waiting, "waiting on you"),
        ItemState::Done => (Status::Done, "done"),
        ItemState::Failed => (Status::Failed, "failed"),
        // Ended without finishing: a dotted ring, not a failure's X.
        ItemState::Canceled => (Status::Offline, "canceled"),
    }
}

/// "4m 12s".
pub fn elapsed(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, (s % 3600) / 60),
    }
}

/// How long `batch` has run, or ran.
fn took(batch: &Batch, now: i64) -> String {
    elapsed(batch.ended_at.unwrap_or(now) - batch.created_at)
}

/// An item's name: its key, with its model when the batch fans over several.
fn item_title(batch: &Batch, item: &wire::Item) -> String {
    match &item.model {
        Some(model) if batch.models.len() > 1 => {
            format!("{} · {}", item.key, model.rsplit('/').next().unwrap_or(model))
        }
        _ => item.key.clone(),
    }
}

impl State {
    /// The batch `id`, as the commander last said.
    pub fn batch(&self, id: &BatchId) -> Option<&Batch> {
        self.store.hubs.batches.iter().find(|b| &b.id == id)
    }

    /// `owner`'s batches in `project`, newest first.
    pub fn batches_of<'a>(
        &'a self,
        project: &'a ProjectId,
        owner: &'a Owner,
    ) -> impl Iterator<Item = &'a Batch> {
        self.store
            .hubs
            .batches
            .iter()
            .filter(move |b| b.of(project, owner))
    }

    /// Opens batch `id`'s view on its swarm's page.
    pub fn open_batch(&mut self, id: BatchId) {
        let Some(batch) = self.batch(&id).cloned() else {
            return;
        };
        match &batch.owner {
            Owner::Named { captain } => {
                if self.hub.captains.open.as_ref() != Some(captain) {
                    self.open_captain(captain.clone());
                }
            }
            Owner::Project => {
                if self.hub.open.as_ref() != Some(&batch.project) || self.hub.captains.open.is_some() {
                    self.open_hub(batch.project.clone());
                }
            }
        }
        self.hub.batches.confirm_cancel = false;
        self.hub.batches.show_all = false;
        self.hub.batches.open = Some(id);
        self.batches_sync();
    }

    pub fn close_batch(&mut self) {
        self.hub.batches.open = None;
        self.hub.batches.confirm_cancel = false;
    }

    /// Cancels batch `id`; the first press asks, the second cancels.
    pub fn cancel_batch(&mut self, id: BatchId) {
        if !self.hub.batches.confirm_cancel {
            self.hub.batches.confirm_cancel = true;
            return;
        }
        self.hub.batches.confirm_cancel = false;
        self.send(Command::Swarm(wire::Command::Cancel { batch: id }));
    }

    /// Keeps the batch view on what the stream says: asks for a settled batch's report once, and
    /// opens a batch just launched when it arrives.
    pub(crate) fn batches_sync(&mut self) {
        if let Some(id) = self.hub.batches.pending.clone()
            && self.batch(&id).is_some()
        {
            self.hub.batches.pending = None;
            self.open_batch(id);
            return;
        }
        let Some(open) = self.hub.batches.open.clone() else {
            return;
        };
        let Some(batch) = self.batch(&open) else {
            // Gone from the stream: an old one, or removed.
            self.close_batch();
            return;
        };
        let wanted = batch.report
            && self.outbox.is_some()
            && self.hub.batches.report.as_ref().is_none_or(|(b, _)| b != &open)
            && self.hub.batches.asked.as_ref().is_none_or(|(_, b)| b != &open);
        if wanted
            && let Some(request) = self.send(Command::Swarm(wire::Command::Report { batch: open.clone() }))
        {
            self.hub.batches.asked = Some((request, open));
        }
    }

    /// Replies to what batches asked: the report, and a launch's answer.
    pub(crate) fn batches_update(&mut self, update: &Update) {
        self.start_update(update);
        let Some((request, batch)) = self.hub.batches.asked.clone() else {
            return;
        };
        match update {
            Update::Replied { request: r, reply } if *r == request => {
                self.hub.batches.asked = None;
                if let Reply::Swarm(wire::Reply::Report { batch: b, text }) = reply
                    && *b == batch
                {
                    self.hub.batches.report = Some((batch, text.clone()));
                }
            }
            Update::Failed { request: r, .. } if *r == request => {
                self.hub.batches.asked = None;
            }
            _ => {}
        }
    }

    /// Whether a batch's view covers the open swarm page's chat (its dither then rests).
    pub(crate) fn batch_hides_chat(&self) -> bool {
        if let Some(captain) = self.open_captain_page() {
            let owner = Owner::Named {
                captain: captain.id.clone(),
            };
            return self.batch_shown(&captain.project, &owner).is_some();
        }
        self.hub
            .open
            .as_ref()
            .is_some_and(|project| self.batch_shown(project, &Owner::Project).is_some())
    }

    /// Whether `project`'s page for `owner` shows a batch view, and which batch.
    pub fn batch_shown(&self, project: &ProjectId, owner: &Owner) -> Option<&Batch> {
        let open = self.hub.batches.open.as_ref()?;
        self.batch(open).filter(|b| b.of(project, owner))
    }
}

/// The card of `batch`: A1's part, fed by its items. Pressing it opens the batch.
pub fn card(th: &Theme, batch: &Batch, now: i64) -> El {
    let metas: Vec<String> = batch
        .items
        .iter()
        .map(|item| {
            let place = item.machine.as_ref().map_or("", |m| m.as_str());
            // Canceled says so, as its dotted ring in the grid does.
            if item.state == ItemState::Canceled {
                return if place.is_empty() {
                    th.tr("canceled").to_owned()
                } else {
                    localized!(th, "{place} · canceled", "{place} · cancelado")
                };
            }
            match (item.started_at, item.ended_at) {
                (Some(start), Some(end)) if !place.is_empty() => {
                    format!("{place} · {}", elapsed(end - start))
                }
                _ if !place.is_empty() => place.to_owned(),
                _ => th.tr(status_of(item.state).1).to_owned(),
            }
        })
        .collect();
    let titles: Vec<String> = batch.items.iter().map(|i| item_title(batch, i)).collect();
    let agents: Vec<BatchAgent> = batch
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| BatchAgent {
            key: &item.key,
            status: status_of(item.state).0,
            title: &titles[i],
            meta: &metas[i],
        })
        .collect();
    // The last to land, newest first.
    let mut landed: Vec<usize> = (0..batch.items.len())
        .filter(|i| batch.items[*i].state.settled())
        .collect();
    landed.sort_by_key(|i| std::cmp::Reverse((batch.items[*i].ended_at.unwrap_or(0), *i)));
    let took = took(batch, now);
    let id = batch.id.clone();
    motion::hover(
        parts::batch(
            th,
            parts::Batch {
                title: &batch.title,
                agents: &agents,
                landed: &landed,
                elapsed: &took,
            },
        )
        .key(format!("batch-card-{}", batch.id))
        .role("button")
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.open_batch(id.clone()))
}

/// The Batches section of a swarm's overview: its running batches and its latest settled one as
/// cards, and the way to start another.
pub fn section(s: &State, th: &Theme, project: &ProjectId, owner: &Owner) -> Vec<El> {
    let now = s.sidebar.now();
    let mut running: Vec<&Batch> = s.batches_of(project, owner).filter(|b| !b.settled()).collect();
    running.reverse();
    let settled = s
        .batches_of(project, owner)
        .filter(|b| b.settled())
        .take(SETTLED_CARDS);
    let mut out = vec![parts::pane_heading(
        th,
        "swarm-batches",
        &icon::LIST_TREE,
        th.tr("Batches"),
        None,
    )];
    let mut any = false;
    for batch in running.into_iter().chain(settled) {
        any = true;
        // Inset as the Agents rows' text is: a wrapper, since a full-width card with a margin
        // overflows its column.
        out.push(
            row()
                .w_full()
                .px(space::X2)
                .pb(space::X2)
                .child(card(th, batch, now)),
        );
    }
    // A named swarm can launch a batch from its title bar in every tab.
    if matches!(owner, Owner::Named { .. }) {
        return if any { out } else { Vec::new() };
    }
    let (project, owner) = (project.clone(), owner.clone());
    if !any {
        out.push(quiet(
            th,
            th.tr("None yet. A batch runs one ask across many agents."),
        ));
    }
    out.push(
        row().px(space::X2).pb(space::X2).child(
            theme::button(th, "swarm-batch-start", th.tr("Start a batch"), Tone::Secondary)
                .on_press(move |s: &mut State| s.start_batch(Some((project.clone(), owner.clone())))),
        ),
    );
    out
}

fn waiting(s: &State, th: &Theme, item: &wire::Item) -> Option<El> {
    let thread = item.thread.clone()?;
    let entry = s
        .store
        .queue
        .as_ref()
        .and_then(|q| q.entries.iter().find(|e| e.thread.as_ref() == Some(&thread)));
    let question = entry.map_or_else(|| th.tr("Open the thread").to_owned(), |e| e.title.clone());
    let key = entry.map(|e| e.key.clone());
    let p = palette(th);
    Some(
        row()
            .key("batch-waiting")
            .w_full()
            .center_y()
            .gap(space::X3)
            .pl(space::X4)
            .py(space::X1)
            .border_sides([0., 0., 0., 2.], p.signal)
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .shrink()
                    .gap(6.)
                    .child(
                        text::clipped(
                            th,
                            localized!(th, "{} needs you", "{} te necesita", item.key),
                            brand::geist(14., 500., 21.),
                        )
                        .color(p.signal),
                    )
                    .child(text::clipped(th, question, brand::geist(16., 400., 24.)).color(p.foreground)),
            )
            .child(
                theme::button(th, "batch-review", th.tr("Review"), Tone::Primary).on_press(
                    move |s: &mut State| {
                        if let Some(key) = &key {
                            s.open_entry(key.clone());
                        } else {
                            s.select(thread.clone());
                        }
                    },
                ),
            ),
    )
}

fn results(s: &State, th: &Theme, batch: &Batch, now: i64) -> Vec<El> {
    let mut rows = Vec::new();
    let p = palette(th);
    if let Some(prompt) = batch
        .items
        .iter()
        .find(|i| i.state == ItemState::Waiting)
        .and_then(|item| waiting(s, th, item))
    {
        rows.push(prompt);
    }
    let all = s.hub.batches.show_all;
    let n = batch.items.len();
    let title = if all {
        localized!(th, "All results", "Todos los resultados")
    } else {
        localized!(th, "Latest results", "Últimos resultados")
    };
    rows.push(
        row()
            .key("batch-agents")
            .h(56.)
            .w_full()
            .center_y()
            .child(text::line(th, title, brand::geist(17., 520., 26.)).color(p.foreground))
            .child(el().grow(1.))
            .children((n > 6).then(|| {
                let label = if all {
                    localized!(th, "Show latest", "Mostrar recientes")
                } else {
                    localized!(th, "Show all {n}", "Ver los {n}")
                };
                theme::button(th, "batch-show-all", &label, Tone::Quiet)
                    .on_press(move |s: &mut State| s.hub.batches.show_all = !all)
            })),
    );
    let mut items: Vec<_> = batch.items.iter().enumerate().collect();
    // Pick the six most recent updates, but keep them in launch order. A worker
    // changing state must not jump past another row as someone opens its thread.
    if !all && items.len() > 6 {
        items.sort_by_key(|(_, item)| std::cmp::Reverse(item.ended_at.or(item.started_at)));
        items.truncate(6);
        items.sort_by_key(|(index, _)| *index);
    }
    for (index, item) in items {
        let (mark, word) = status_of(item.state);
        let word = th.tr(word);
        let mut meta = match (&item.answer, &item.note, item.state) {
            (Some(answer), _, ItemState::Done) => answer.clone(),
            (_, Some(note), ItemState::Failed | ItemState::Queued) => note.clone(),
            _ => word.to_owned(),
        };
        if item.attempt > 1 {
            meta.push_str(&localized!(th, " · try {}", " · intento {}", item.attempt));
        }
        let tail = item
            .started_at
            .map(|start| elapsed(item.ended_at.unwrap_or(now) - start));
        let title = item_title(batch, item);
        let key = if batch.models.len() > 1 {
            format!("batch-item-{index}-{}", item.key)
        } else {
            format!("batch-item-{}", item.key)
        };
        let machine = item.machine.as_ref().map_or("", |m| m.as_str());
        let line = row()
            .key(key.clone())
            .h(size::THREAD_TWO)
            .w_full()
            .gap(space::X3)
            .center_y()
            .trace_name(ftll_design::audit::render::BATCH_ROW_TRACE)
            .border_sides(glass::TOP, p.border)
            .child(motion::swap(
                "worker-mark",
                format_args!("{mark:?}"),
                parts::mark(th, mark),
            ))
            .child(
                text::clipped(th, &title, brand::geist(14., 500., 21.))
                    .color(p.foreground)
                    .w(0.)
                    .grow(1.),
            )
            .child(
                text::clipped(th, machine, text::UI)
                    .color(p.muted_foreground)
                    .w(76.),
            )
            .child(motion::screen(
                text::clipped(th, meta, brand::geist(14., 400., 21.))
                    .key(format!("{key}-meta-{word}"))
                    .w(0.)
                    .grow(1.5)
                    .color(p.muted_foreground),
            ))
            .child(
                text::line(th, tail.unwrap_or_default(), text::FIGURE)
                    .w(62.)
                    .color(p.muted_foreground),
            );
        let result = match item.thread.clone() {
            Some(thread) => motion::hover(
                line.role("button")
                    .press_fill(th.select)
                    .label(format!("{title}, {word}"))
                    .focusable(true)
                    .hit(),
                p.accent,
            )
            .on_press(move |s: &mut State| s.select(thread.clone())),
            None => line,
        };
        // Remove a departing result before the remaining threads move up,
        // as in the batch card's feed.
        rows.push(if th.reduced_motion {
            motion::replace(result)
        } else {
            motion::moves(result)
                .transition(rune::Transition::roll(rune::Edge::Bottom))
                .transition_motion(motion::ENTER, rune::Anim::INSTANT)
                .motion_intent(rune::MotionIntent::CUT)
        });
    }
    rows
}

/// The batch's view, in its swarm page's right column.
pub fn view(s: &State, th: &Theme, batch: &Batch) -> El {
    let now = s.sidebar.now();
    let p = palette(th);
    let rollup = batch.rollup();
    let state = match batch.state {
        BatchState::Running => Status::Running,
        BatchState::Done | BatchState::Canceled => Status::Done,
    };
    let mut head = row()
        .key("batch-view-head")
        .w_full()
        .min_h(76.)
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(parts::mark(th, state))
        .child(
            text::clipped(th, batch.title.clone(), brand::PAGE_TITLE)
                .color(th.ink)
                .shrink(),
        )
        .child(el().grow(1.0));
    if !batch.settled() {
        let id = batch.id.clone();
        let confirm = s.hub.batches.confirm_cancel;
        head = head.child(
            // The title can use this space as soon as the batch settles.
            motion::cut(theme::button(
                th,
                "batch-cancel",
                if confirm {
                    th.tr("Cancel the batch")
                } else {
                    th.tr("Cancel…")
                },
                if confirm { Tone::Primary } else { Tone::Quiet },
            ))
            .on_press(move |s: &mut State| s.cancel_batch(id.clone())),
        );
    }
    head = head.child(
        theme::button(th, "batch-close", th.tr("Back to chat"), Tone::Quiet).on_press(State::close_batch),
    );
    // Where it stands, in one line. Motion (A1): while it runs the landed count rolls as agents
    // land; settled, the summary takes the line's place at once (two sentences cross-faded read
    // as neither).
    let standing = if batch.settled() {
        let mut words = match th.language {
            crate::theme::Language::English => rollup.words(),
            crate::theme::Language::Spanish => {
                let mut counts = vec![
                    format!("Agentes: {}", rollup.total()),
                    format!("Completados: {}", rollup.done),
                ];
                if rollup.failed > 0 {
                    counts.push(format!("Con errores: {}", rollup.failed));
                }
                if rollup.canceled > 0 {
                    counts.push(format!("Cancelados: {}", rollup.canceled));
                }
                counts.join(" · ")
            }
        };
        if batch.state == BatchState::Canceled {
            words.push_str(th.tr(" · canceled"));
        }
        motion::replace(
            text::clipped(th, words, brand::BODY)
                .key("batch-standing")
                .color(th.ink2),
        )
    } else {
        let mut parts = vec![localized!(th, "of {} landed", "de {} integrados", rollup.total())];
        if rollup.running > 0 {
            parts.push(localized!(th, "{} at work", "{} en curso", rollup.running));
        }
        if rollup.waiting > 0 {
            parts.push(localized!(
                th,
                "{} waiting on you",
                "Pendientes: {}",
                rollup.waiting
            ));
        }
        if rollup.queued > 0 {
            parts.push(localized!(th, "{} queued", "{} en cola", rollup.queued));
        }

        motion::replace(
            row()
                .key("batch-standing-running")
                .w_full()
                .min_w(0.0)
                .gap(space::X1)
                .center_y()
                .child(motion::tally(
                    th,
                    "batch-view-landed",
                    rollup.landed(),
                    rollup.total(),
                    brand::geist(34., 450., 51.).features("'tnum' 1"),
                    p.foreground,
                ))
                .child(
                    text::clipped(th, parts.join(" · "), text::UI)
                        .key("batch-view-total")
                        .color(th.ink2)
                        .shrink(),
                ),
        )
    };
    let began = crate::sidebar::threads::clock(batch.created_at);
    let mut policy = vec![
        localized!(th, "Started at {began}", "Inicio a las {began}"),
        localized!(th, "{} elapsed", "{} transcurrido", took(batch, now)),
        localized!(th, "{} at a time", "{} a la vez", batch.max_parallel),
    ];
    policy.push(match batch.retry.attempts {
        1 => th.tr("no retries").into(),
        n => localized!(th, "up to {n} tries", "hasta {n} intentos"),
    });
    let lead = col()
        .key("batch-view-lead")
        .w_full()
        .px(space::X5)
        .pt(space::X4)
        .pb(space::X2)
        .gap(space::X1)
        .child(text::clipped(th, policy.join(" · "), brand::geist(14., 400., 21.)).color(p.muted_foreground))
        .child(standing);
    let mut rows = results(s, th, batch, now);
    if batch.settled() && batch.report {
        rows.push(parts::pane_heading(
            th,
            "batch-report",
            &icon::FILE_TEXT,
            th.tr("Report"),
            None,
        ));
        match s.hub.batches.report.as_ref().filter(|(b, _)| b == &batch.id) {
            Some((_, text)) => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (theme::key(th), &batch.id, text).hash(&mut hasher);
                let (theme, src) = (*th, text.clone());
                // Motion (A1): the report rises in under the agents when the commander has it.
                rows.push(
                    motion::enter(col())
                        .key("batch-report-text")
                        .w_full()
                        .px(space::X3)
                        .child(rune::memo("batch-report-md", hasher.finish(), move || {
                            crate::thread::markdown::view(&theme, &src, false, None)
                        })),
                );
            }
            None => rows.push(motion::screen(
                quiet(th, th.tr("Reading the report…")).key("batch-report-loading"),
            )),
        }
    }
    col()
        .key("batch-view")
        .role("region")
        .label(localized!(th, "Batch {}", "Lote {}", batch.title))
        .grow(1.0)
        .w_full()
        .h_full()
        .child(head)
        .child(lead)
        .child(
            col()
                .key("batch-view-items")
                .w_full()
                .grow(1.0)
                .shrink()
                .h(0.0)
                .px(space::X3)
                .pb(space::X5)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(rows),
        )
}
