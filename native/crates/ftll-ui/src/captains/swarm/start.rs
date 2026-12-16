//! The sheet that starts a batch: which swarm it belongs to, what it's called, the ask (with
//! `{key}` and `{input}`), the items, how many at once and how many tries, and whether to collect
//! a report. Start sends `swarm.launch` under an id made here; the batch's view opens once the
//! commander's stream has it.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::swarm::{self as wire, BatchId, Collect, ItemSpec, Owner, Placement, Retry};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Theme, glass, motion, parts, radius, space, text};
use crate::widgets;

/// The sheet's glass, as the blur slot knows it.
pub const GLASS: &str = "batch-start-glass";

/// Choices for how many agents work at once.
pub const PARALLEL: [u32; 4] = [1, 2, 4, 8];
/// Choices for how many tries an item gets.
pub const TRIES: [u32; 3] = [1, 2, 3];

#[derive(Debug)]
pub struct Start {
    /// The swarm it belongs to: a project and its own swarm or a named one.
    pub owner: Option<(ProjectId, Owner)>,
    pub title: TextEdit,
    pub brief: TextEdit,
    /// Items as typed: `key` or `key: input`, one per line or comma.
    pub items: TextEdit,
    pub parallel: u32,
    pub tries: u32,
    pub collect: Collect,
    pub error: Option<String>,
    /// The launch on its way, and the batch it makes.
    pub sent: Option<(RequestId, BatchId)>,
}

/// The items typed into the sheet: `key` or `key: input`, split on lines and commas.
pub fn parse_items(text: &str) -> Vec<ItemSpec> {
    text.split(['\n', ','])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match line.split_once(':') {
            Some((key, input)) if !key.trim().is_empty() => ItemSpec {
                project: None,
                key: key.trim().to_owned(),
                input: Some(input.trim().to_owned()).filter(|i| !i.is_empty()),
                brief: None,
            },
            _ => ItemSpec {
                project: None,
                key: line.to_owned(),
                input: None,
                brief: None,
            },
        })
        .collect()
}

/// An id for a new batch: its title's letters and a stamp, so two of one title differ.
pub fn new_id(title: &str, now: i64) -> BatchId {
    let id = crate::captains::create::new_id(title, now).0;
    BatchId(id.replacen("swarm-", "batch-", 1))
}

/// Every swarm a batch may belong to: each project's own when on, then each named one not
/// archived, with what to call it.
pub fn owners(s: &State) -> Vec<(ProjectId, Owner, String)> {
    let mut out: Vec<(ProjectId, Owner, String)> = s
        .store
        .hubs
        .hubs
        .iter()
        .filter(|hub| hub.enabled)
        .map(|hub| {
            let name = s
                .store
                .shell
                .projects
                .iter()
                .find(|p| p.id == hub.project)
                .map_or_else(|| hub.project.to_string(), |p| p.name.clone());
            (hub.project.clone(), Owner::Project, name)
        })
        .collect();
    out.extend(s.store.hubs.captains.iter().filter(|c| !c.archived).map(|c| {
        (
            c.project.clone(),
            Owner::Named {
                captain: c.id.clone(),
            },
            c.name.clone(),
        )
    }));
    out
}

impl State {
    /// Opens the sheet for a batch of `owner`'s; with none, of the swarm whose page shows, else
    /// the first there is.
    pub fn start_batch(&mut self, owner: Option<(ProjectId, Owner)>) {
        let owner = owner.or_else(|| {
            if let Some(captain) = self.open_captain_page() {
                return Some((
                    captain.project.clone(),
                    Owner::Named {
                        captain: captain.id.clone(),
                    },
                ));
            }
            if let Some(project) = self.hub.open.clone()
                && self.hub_of(&project).is_some_and(|h| h.enabled)
            {
                return Some((project, Owner::Project));
            }
            owners(self).into_iter().next().map(|(p, o, _)| (p, o))
        });
        self.hub.batches.start = Some(Start {
            owner,
            title: TextEdit::default(),
            brief: TextEdit::default(),
            items: TextEdit::default(),
            parallel: 4,
            tries: 2,
            collect: Collect::Report,
            error: None,
            sent: None,
        });
    }

    pub fn close_start_batch(&mut self) {
        self.hub.batches.start = None;
    }

    pub(crate) fn admit_start_batch(&mut self) {
        glass::BlurSlot::admit(self, GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.hub.batches.admission)
        });
    }

    fn start_mut(&mut self) -> Option<&mut Start> {
        self.hub.batches.start.as_mut()
    }

    pub fn start_owner(&mut self, owner: (ProjectId, Owner)) {
        if let Some(start) = self.start_mut() {
            start.owner = Some(owner);
        }
    }

    pub fn start_parallel(&mut self, n: u32) {
        if let Some(start) = self.start_mut() {
            start.parallel = n;
        }
    }

    pub fn start_tries(&mut self, n: u32) {
        if let Some(start) = self.start_mut() {
            start.tries = n;
        }
    }

    pub fn start_collect(&mut self, collect: Collect) {
        if let Some(start) = self.start_mut() {
            start.collect = collect;
        }
    }

    /// Sends the launch. Its view opens once the stream has it.
    pub fn start_submit(&mut self) {
        let language = self.keys.remembered.language;
        let now = self.sidebar.now();
        let Some(start) = self.hub.batches.start.as_mut() else {
            return;
        };
        if start.sent.is_some() {
            return;
        }
        let Some((project, owner)) = start.owner.clone() else {
            start.error = Some(language.tr("Start a swarm first: a batch belongs to one.").into());
            return;
        };
        let title = start.title.text.trim().to_owned();
        let launch = wire::Launch {
            batch: new_id(if title.is_empty() { "batch" } else { &title }, now),
            project,
            owner,
            title,
            brief: start.brief.text.trim().to_owned(),
            items: parse_items(&start.items.text),
            models: Vec::new(),
            placement: Placement::Any,
            max_parallel: start.parallel,
            retry: Retry {
                attempts: start.tries,
                failed: true,
                ..Retry::default()
            },
            collect: start.collect,
            stages: Vec::new(),
            worktree: false,
        };
        // The commander checks it again; this catches what the sheet can say at once.
        if let Err(error) = launch.planned() {
            let mut chars = error.chars();
            start.error = Some(match chars.next() {
                Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
                None => error,
            });
            return;
        }
        start.error = None;
        let id = launch.batch.clone();
        if let Some(request) = self.send(Command::Swarm(wire::Command::Launch(Box::new(launch))))
            && let Some(start) = self.hub.batches.start.as_mut()
        {
            start.sent = Some((request, id));
        }
    }

    pub(crate) fn start_update(&mut self, update: &Update) {
        let Some((request, id)) = self.hub.batches.start.as_ref().and_then(|s| s.sent.clone()) else {
            return;
        };
        match update {
            Update::Replied { request: r, reply } if *r == request => {
                if matches!(reply, Reply::Accepted) {
                    self.hub.batches.start = None;
                    self.hub.batches.pending = Some(id);
                    self.batches_sync();
                }
            }
            Update::Failed {
                request: r, error, ..
            } if *r == request => {
                if let Some(start) = self.hub.batches.start.as_mut() {
                    start.sent = None;
                    start.error = Some(error.message.clone());
                }
            }
            _ => {}
        }
    }
}

fn label(th: &Theme, words: &str) -> El {
    text::line(th, words, text::FIGURE).color(th.ink3)
}

fn field(
    th: &Theme,
    edit: &TextEdit,
    key: &str,
    name: &str,
    hint: &str,
    pick: fn(&mut State) -> &mut TextEdit,
) -> El {
    text_input(edit, th.text(text::UI))
        .key(key.to_owned())
        .label(name.to_owned())
        .placeholder(hint.to_owned(), th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .on_edit(pick)
        .on_submit(|s: &mut State, _| s.start_submit())
}

fn body(s: &State, th: &Theme) -> Option<El> {
    let start = s.hub.batches.start.as_ref()?;
    let owners = owners(s);
    let items = parse_items(&start.items.text).len();
    let mut form = col()
        .key("batch-start-form")
        .w(480.0)
        .gap(space::X4)
        .child(text::para(th, th.tr("Start a batch"), text::TITLE).color(th.ink))
        .child(
            text::para(
                th,
                th.tr("One ask, many agents. Each item gets its own thread, placed on a machine with room, and the \
                 swarm hears once when they have all landed."),
                text::READ,
            )
            .color(th.ink2),
        );
    // Which swarm: the app's segmented control, the picked one lit.
    let picks = if owners.is_empty() {
        text::para(
            th,
            th.tr("No swarm yet. Start one from a project's menu."),
            text::UI,
        )
        .color(th.ink3)
    } else {
        let names: Vec<&str> = owners.iter().map(|(_, _, name)| name.as_str()).collect();
        let on = owners
            .iter()
            .position(|(p, o, _)| start.owner.as_ref() == Some(&(p.clone(), o.clone())))
            .unwrap_or(0);
        let choices: Vec<(ProjectId, Owner)> =
            owners.iter().map(|(p, o, _)| (p.clone(), o.clone())).collect();
        parts::segmented_with(th, "batch-start-owners", &names, on, move |s: &mut State, i| {
            if let Some(chosen) = choices.get(i) {
                s.start_owner(chosen.clone());
            }
        })
    };
    form = form
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Swarm")))
                .child(picks),
        )
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Title")))
                .child(field(
                    th,
                    &start.title,
                    "batch-start-title",
                    th.tr("Title"),
                    th.tr("Move crates to edition 2024"),
                    |s| &mut s.hub.batches.start.as_mut().expect("the sheet is open").title,
                )),
        )
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Ask each agent")))
                .child(field(
                    th,
                    &start.brief,
                    "batch-start-brief",
                    th.tr("Ask each agent"),
                    th.tr("Move {key} to edition 2024 and fix what breaks"),
                    |s| &mut s.hub.batches.start.as_mut().expect("the sheet is open").brief,
                ))
                .child(label(
                    th,
                    th.tr("{key} becomes each item's name. Write an item as name: text to fill {input}."),
                )),
        )
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(
                    th,
                    &match items {
                        0 => th.tr("Items").to_owned(),
                        1 if start.collect == Collect::Review => {
                            th.tr("Items · 1 agent and 1 reviewer").to_owned()
                        }
                        n if start.collect == Collect::Review => {
                            localized!(
                                th,
                                "Items · {n} agents and up to {n} reviewers",
                                "Elementos · {n} agentes y hasta {n} revisores"
                            )
                        }
                        1 => th.tr("Items · 1 agent").to_owned(),
                        n => localized!(th, "Items · {n} agents", "Elementos · {n} agentes"),
                    },
                ))
                .child(field(
                    th,
                    &start.items,
                    "batch-start-items",
                    th.tr("Items"),
                    th.tr("ftll-store, ftll-link, ftll-mcp: with its tests"),
                    |s| &mut s.hub.batches.start.as_mut().expect("the sheet is open").items,
                )),
        );
    let names: Vec<String> = PARALLEL.iter().map(u32::to_string).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let on = PARALLEL.iter().position(|n| *n == start.parallel).unwrap_or(2);
    let at_once = parts::segmented_with(th, "batch-start-parallel", &names, on, |s: &mut State, i| {
        s.start_parallel(PARALLEL[i])
    });
    let tries: Vec<String> = TRIES.iter().map(u32::to_string).collect();
    let tries: Vec<&str> = tries.iter().map(String::as_str).collect();
    let on = TRIES.iter().position(|n| *n == start.tries).unwrap_or(1);
    let tried = parts::segmented_with(th, "batch-start-tries", &tries, on, |s: &mut State, i| {
        s.start_tries(TRIES[i])
    });
    form = form.child(
        row()
            .w_full()
            .gap(space::X6)
            .child(
                col()
                    .gap(space::X2)
                    .child(label(th, th.tr("At once")))
                    .child(at_once),
            )
            .child(
                col()
                    .gap(space::X2)
                    .child(label(th, th.tr("Tries each")))
                    .child(tried),
            ),
    );
    let (selected, help) = match start.collect {
        Collect::None => (0, "Show progress and final counts only."),
        Collect::Report => (1, "Collect every agent's final answer in one report."),
        Collect::Review => (
            2,
            "Start one reviewer per successful result and include both answers in the report.",
        ),
    };
    form = form.child(
        col()
            .w_full()
            .gap(space::X2)
            .child(label(th, th.tr("Results")))
            .child(parts::segmented_with(
                th,
                "batch-collect",
                &[th.tr("Counts"), th.tr("Report"), th.tr("Review")],
                selected,
                |s: &mut State, i| s.start_collect([Collect::None, Collect::Report, Collect::Review][i]),
            ))
            .child(motion::screen(
                text::para(th, th.tr(help), text::UI)
                    .key(format!("batch-help-{selected}"))
                    .color(th.ink2),
            )),
    );
    let go = parts::Button::new(th.tr("Start batch"))
        .tone(Tone::Primary)
        .look(if start.sent.is_some() {
            Look::Busy
        } else {
            Look::Rest
        })
        .keys(Keys::Return)
        .build(th)
        .key("batch-start-go")
        .on_press(|s: &mut State| s.start_submit());
    Some(
        form.child(
            parts::sheet_actions(th)
                .children(start.error.as_ref().map(|error| {
                    motion::screen(
                        text::para(th, error.clone(), text::UI)
                            .key("batch-start-error")
                            .color(th.fail)
                            .grow(1.)
                            .shrink(),
                    )
                }))
                .child(
                    theme::button_keys(
                        th,
                        "batch-start-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(State::close_start_batch),
                )
                .child(go),
        ),
    )
}

/// The batch page can open behind the sheet as it leaves.
pub fn overlay(s: &State, th: &Theme) -> El {
    widgets::text_sheet(
        &glass::admitted(th, s.hub.batches.admission),
        "batch-start-sheet",
        GLASS,
        |th| body(s, th),
        State::close_start_batch,
        State::admit_start_batch,
    )
}

/// Escape closes the sheet.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if s.hub.batches.start.is_some() && key.key == Key::Escape {
        s.close_start_batch();
        return true;
    }
    false
}
