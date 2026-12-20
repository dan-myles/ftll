//! The sheet that starts a batch: which swarm it belongs to, what it's called, the ask (with
//! `{key}` and `{input}`), the items, how many at once and how many tries, and whether to collect
//! a report. Start sends `swarm.launch` under an id made here; the batch's view opens once the
//! commander's stream has it.

use crate::captains::form::{field, label, select};
use crate::i18n::Translate;
use crate::theme::font;
use ftll_client::Update;
use ftll_design::theme::brand::palette;
use ftll_protocol::MachineId;
use ftll_protocol::captain::{Captain, RunsOn};
use ftll_protocol::swarm::{self as wire, BatchId, Collect, ItemSpec, Owner, Placement, Retry};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row};

use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Theme, glass, icon, motion, parts, space, text};
use crate::widgets;

/// The sheet's glass, as the blur slot knows it.
pub const GLASS: &str = "batch-start-glass";

/// Choices for how many agents work at once.
pub const PARALLEL: [u32; 5] = [1, 2, 4, 6, 8];
/// Choices for how many tries an item gets.
pub const TRIES: [u32; 3] = [1, 2, 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picker {
    Swarm,
    Repos,
    Routing,
    Parallel,
    Collect,
}

#[derive(Debug)]
pub struct Start {
    /// The swarm it belongs to: a project and its own swarm or a named one.
    pub owner: Option<(ProjectId, Owner)>,
    pub advanced: bool,
    pub title: TextEdit,
    pub repositories: Vec<ProjectId>,
    machine: Option<MachineId>,
    picker: Option<Picker>,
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
        let repositories = owner.iter().map(|(id, _)| id.clone()).collect();
        self.hub.batches.start = Some(Start {
            repositories,
            machine: None,
            picker: None,
            owner,
            advanced: false,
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
            if start.owner.as_ref() != Some(&owner) {
                start.machine = None;
                start.repositories = vec![owner.0.clone()];
                start.owner = Some(owner);
            }
            start.picker = None;
        }
    }

    fn toggle_batch_advanced(&mut self) {
        if let Some(start) = self.start_mut() {
            start.advanced = !start.advanced;
            start.picker = None;
        }
    }

    fn toggle_batch_picker(&mut self, kind: Picker) {
        if let Some(start) = self.start_mut() {
            start.picker = (start.picker != Some(kind)).then_some(kind);
        }
    }

    pub fn start_parallel(&mut self, n: u32) {
        if let Some(start) = self.start_mut() {
            start.picker = None;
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
            start.picker = None;
            start.collect = collect;
        }
    }

    fn toggle_batch_repo(&mut self, id: &ProjectId) {
        if let Some(start) = self.start_mut() {
            start.machine = None;
            if start.repositories.contains(id) {
                start.repositories.retain(|p| p != id);
            } else {
                start.repositories.push(id.clone());
            }
        }
    }

    /// Sends the launch. Its view opens once the stream has it.
    pub fn start_submit(&mut self) {
        let language = self.keys.remembered.language;
        let now = self.sidebar.now();
        let Some(draft) = self.hub.batches.start.as_ref() else {
            return;
        };
        let tasks = tasks(self, draft);
        let Some(start) = self.hub.batches.start.as_mut() else {
            return;
        };
        if start.sent.is_some() {
            return;
        }
        let Some((project, owner)) = start.owner.clone() else {
            start.error = Some(localized!(
                language,
                "Start a swarm first.",
                "Inicia un enjambre primero."
            ));
            return;
        };
        let items = match tasks {
            Ok(items) => items,
            Err(error) => {
                start.error = Some(error);
                return;
            }
        };
        let title = if start.title.text.trim().is_empty() {
            start
                .brief
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(wire::MAX_TITLE)
                .collect()
        } else {
            start.title.text.trim().to_owned()
        };
        let launch = wire::Launch {
            batch: new_id(if title.is_empty() { "batch" } else { &title }, now),
            project,
            owner,
            title,
            brief: start.brief.text.trim().to_owned(),
            items,
            models: Vec::new(),
            placement: start
                .machine
                .clone()
                .map_or(Placement::Any, |machine| Placement::Machines {
                    machines: vec![machine],
                }),
            max_parallel: start.parallel,
            retry: Retry {
                attempts: start.tries,
                failed: true,
                ..Retry::default()
            },
            collect: start.collect,
            stages: Vec::new(),
            worktree: true,
        };
        // The commander checks it again; this catches what the sheet can say at once.
        if let Err(error) = launch.planned() {
            start.error = Some(text::sentence(&error));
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

fn named<'a>(s: &'a State, start: &Start) -> Option<&'a Captain> {
    let (_, Owner::Named { captain }) = start.owner.as_ref()? else {
        return None;
    };
    s.captain(captain)
}

fn attached(s: &State, start: &Start) -> Vec<ProjectId> {
    let mut repos: Vec<_> = start.owner.iter().map(|(p, _)| p.clone()).collect();
    if let Some(swarm) = named(s, start) {
        repos.extend(swarm.repositories.iter().cloned());
    }
    repos
}

fn repo_name(s: &State, project: &ProjectId) -> String {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| p.id == *project)
        .map_or_else(|| project.to_string(), |p| p.name.clone())
}

/// With no task list, the shared instructions run once in each selected repository.
fn tasks(s: &State, start: &Start) -> Result<Vec<ItemSpec>, String> {
    let lang = s.keys.remembered.language;
    let allowed = attached(s, start);
    let repos = &start.repositories;
    if repos.is_empty() || repos.iter().any(|p| !allowed.contains(p)) {
        return Err(localized!(
            lang,
            "Choose a repo attached to this swarm.",
            "Elige un repositorio de este enjambre."
        ));
    }
    let input = parse_items(&start.items.text);
    if repos.len().saturating_mul(input.len().max(1)) > wire::MAX_ITEMS {
        return Err(localized!(
            lang,
            "A batch can have up to {} tasks.",
            "Un lote admite hasta {} tareas.",
            wire::MAX_ITEMS
        ));
    }
    let mut tasks = Vec::new();
    for project in repos {
        let mut name = repo_name(s, project);
        if repos.iter().any(|id| id != project && repo_name(s, id) == name) {
            name = project.to_string();
        }
        if input.is_empty() {
            tasks.push(ItemSpec {
                key: name,
                project: Some(project.clone()),
                input: None,
                brief: None,
            });
        } else {
            for item in &input {
                let mut task = item.clone();
                task.project = Some(project.clone());
                if repos.len() > 1 {
                    task.key = format!("{name} · {}", item.key);
                }
                tasks.push(task);
            }
        }
    }
    Ok(tasks)
}

fn machines(s: &State, start: &Start) -> Vec<MachineId> {
    let project = |id: &ProjectId| s.store.shell.projects.iter().find(|p| &p.id == id);
    let Some(first) = start.repositories.first().and_then(project) else {
        return Vec::new();
    };
    let runs_on = named(s, start).map(|c| &c.runs_on);
    first
        .checkouts
        .iter()
        .map(|c| &c.machine)
        .filter(|m| !matches!(runs_on, Some(RunsOn::Machines { machines }) if !machines.contains(m)))
        .filter(|m| {
            start
                .repositories
                .iter()
                .skip(1)
                .all(|id| project(id).is_some_and(|p| p.checkouts.iter().any(|c| c.machine == **m)))
        })
        .cloned()
        .collect()
}

fn picker(th: &Theme, start: &Start, kind: Picker, current: &str, choices: impl FnOnce() -> Vec<El>) -> El {
    let key = match kind {
        Picker::Swarm => "batch-start-owners",
        Picker::Repos => "batch-repos",
        Picker::Routing => "batch-routing",
        Picker::Parallel => "batch-start-parallel",
        Picker::Collect => "batch-collect",
    };
    select(
        th,
        key,
        current,
        start.picker == Some(kind),
        move |s| s.toggle_batch_picker(kind),
        choices,
    )
}

fn group(th: &Theme, title: &str, body: El) -> El {
    col().gap(space::X2).child(label(th, title)).child(body)
}

fn owner_picker(s: &State, th: &Theme, start: &Start) -> El {
    let options = owners(s);
    let chosen = |p: &ProjectId, o: &Owner| {
        start
            .owner
            .as_ref()
            .is_some_and(|(id, owner)| id == p && owner == o)
    };
    let current = options
        .iter()
        .find(|(p, o, _)| chosen(p, o))
        .map_or(th.tr("Swarm"), |(_, _, name)| name.as_str());
    picker(th, start, Picker::Swarm, current, || {
        options
            .iter()
            .enumerate()
            .map(|(index, (p, o, name))| {
                let owner = (p.clone(), o.clone());
                let label = if matches!(o, Owner::Named { .. }) {
                    format!("{name} · {}", repo_name(s, p))
                } else {
                    name.clone()
                };
                parts::menu_row(th, &label, chosen(p, o), false, None)
                    .key(format!("batch-owner-{index}"))
                    .on_press(move |s: &mut State| s.start_owner(owner.clone()))
            })
            .collect()
    })
}

fn repo_picker(s: &State, th: &Theme, start: &Start) -> El {
    let mut names = start
        .repositories
        .iter()
        .take(4)
        .map(|id| repo_name(s, id))
        .collect::<Vec<_>>()
        .join(", ");
    if start.repositories.len() > 4 {
        names.push_str(&localized!(
            th,
            " and {} more",
            " y {} más",
            start.repositories.len() - 4
        ));
    } else if names.is_empty() {
        names = localized!(th, "Choose repos", "Elegir repositorios");
    }
    picker(th, start, Picker::Repos, &names, || {
        attached(s, start)
            .into_iter()
            .map(|id| {
                parts::menu_row(
                    th,
                    &repo_name(s, &id),
                    start.repositories.contains(&id),
                    false,
                    None,
                )
                .key(format!("batch-repo-{id}"))
                .on_press(move |s: &mut State| s.toggle_batch_repo(&id))
            })
            .collect()
    })
}

fn routing(s: &State, th: &Theme, start: &Start) -> El {
    let auto = localized!(th, "Automatic across the fleet", "Automático en toda la flota");
    let current = start.machine.as_ref().map_or(auto.as_str(), MachineId::as_str);
    picker(th, start, Picker::Routing, current, || {
        std::iter::once(None)
            .chain(machines(s, start).into_iter().map(Some))
            .map(|machine| {
                let name = machine.as_ref().map_or(auto.as_str(), MachineId::as_str);
                parts::menu_row(th, name, machine == start.machine, false, None)
                    .key(format!(
                        "batch-route-{}",
                        machine.as_ref().map_or("auto", MachineId::as_str)
                    ))
                    .on_press(move |s: &mut State| {
                        if let Some(start) = s.start_mut() {
                            start.machine = machine.clone();
                            start.picker = None;
                        }
                    })
            })
            .collect()
    })
}

pub(super) fn threads(th: &Theme, n: u32) -> String {
    if n == 1 {
        localized!(th, "1 thread", "1 hilo")
    } else {
        localized!(th, "{n} threads", "{n} hilos")
    }
}

fn options(s: &State, th: &Theme, start: &Start) -> El {
    let parallel = picker(th, start, Picker::Parallel, &threads(th, start.parallel), || {
        PARALLEL
            .into_iter()
            .map(|n| {
                parts::menu_row(th, &threads(th, n), n == start.parallel, false, None)
                    .key(format!("batch-start-parallel-{n}"))
                    .on_press(move |s: &mut State| s.start_parallel(n))
            })
            .collect()
    });
    row()
        .w_full()
        .gap(space::X3)
        .child(
            group(
                th,
                &localized!(th, "Routing", "Asignación"),
                routing(s, th, start),
            )
            .grow(1.)
            .min_w(0.),
        )
        .child(group(th, &localized!(th, "Run at once", "En paralelo"), parallel).w(182.))
}

fn collect(th: &Theme, start: &Start) -> El {
    let per_repo = localized!(th, "One report per repo", "Un informe por repositorio");
    let label = |kind| match kind {
        Collect::None => th.tr("Counts"),
        Collect::Report if start.items.text.trim().is_empty() => per_repo.as_str(),
        Collect::Report => th.tr("Report"),
        Collect::Review => th.tr("Review"),
    };
    picker(th, start, Picker::Collect, label(start.collect), || {
        [Collect::None, Collect::Report, Collect::Review]
            .into_iter()
            .map(|kind| {
                parts::menu_row(th, label(kind), kind == start.collect, false, None)
                    .key(format!("batch-collect-{kind:?}"))
                    .on_press(move |s: &mut State| s.start_collect(kind))
            })
            .collect()
    })
}

fn body(s: &State, th: &Theme) -> Option<El> {
    let start = s.hub.batches.start.as_ref()?;
    let p = palette(th);
    let n = start.repositories.len().saturating_mul(
        start
            .items
            .text
            .split(['\n', ','])
            .filter(|task| !task.trim().is_empty())
            .count()
            .max(1),
    );
    let help = match start.collect {
        Collect::None => localized!(th, "Show counts only.", "Mostrar solo los totales."),
        Collect::Report => String::new(),
        Collect::Review => localized!(
            th,
            "Up to {n} more threads will review successful results.",
            "Hasta {n} hilos más revisarán los resultados correctos."
        ),
    };
    let heading = row()
        .w_full()
        .center_y()
        .child(text::line(th, th.tr("Start a batch"), font::HEADING).color(p.foreground))
        .child(el().grow(1.))
        .child(
            parts::icon_button(th, &icon::X, th.tr("Cancel"))
                .key("batch-start-close")
                .on_press(State::close_start_batch),
        );
    let title = field(
        th,
        &start.title,
        "batch-start-title",
        th.tr("Title"),
        th.tr("Move crates to edition 2024"),
        |s| &mut s.hub.batches.start.as_mut().expect("open sheet").title,
        State::start_submit,
    );
    let items = field(
        th,
        &start.items,
        "batch-start-items",
        th.tr("Items"),
        th.tr("ftll-store, ftll-link, ftll-mcp: with its tests"),
        |s| &mut s.hub.batches.start.as_mut().expect("open sheet").items,
        State::start_submit,
    );
    let brief = field(
        th,
        &start.brief,
        "batch-start-brief",
        th.tr("Ask each agent"),
        th.tr("Move {key} to edition 2024 and fix what breaks"),
        |s| &mut s.hub.batches.start.as_mut().expect("open sheet").brief,
        State::start_submit,
    );
    let tries = parts::segmented_with(
        th,
        "batch-start-tries",
        &["1", "2", "3"],
        (start.tries - 1) as usize,
        |s: &mut State, i| s.start_tries(TRIES[i]),
    );
    let more = if start.advanced {
        localized!(th, "Fewer options", "Menos opciones")
    } else {
        localized!(th, "More options", "Más opciones")
    };
    let repos = attached(s, start);
    let runs_on = named(s, start).map(|c| &c.runs_on);
    let hosts = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| repos.contains(&p.id))
        .flat_map(|p| &p.checkouts)
        .map(|checkout| &checkout.machine)
        .filter(
            |machine| !matches!(runs_on, Some(RunsOn::Machines { machines }) if !machines.contains(machine)),
        )
        .collect::<std::collections::HashSet<_>>()
        .len();
    let summary = match repos.len() {
        1 => localized!(th, "1 repo", "1 repositorio"),
        n => localized!(th, "{n} repos", "{n} repositorios"),
    };
    let machines = match hosts {
        1 => localized!(th, "1 machine", "1 equipo"),
        n => localized!(th, "{n} machines", "{n} equipos"),
    };
    let form = col()
        .key("batch-start-form")
        .w(602.)
        .max_h(572.)
        .gap(20.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(heading)
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(owner_picker(s, th, start).w(0.).grow(1.).min_w(0.))
                .child(
                    text::line(th, format!("{summary} · {machines}"), text::CAPTION)
                        .color(p.muted_foreground),
                ),
        )
        .children(start.advanced.then(|| {
            motion::unfold_late(col().key("batch-advanced"))
                .w_full()
                .gap(space::X3)
                .child(
                    row()
                        .w_full()
                        .gap(space::X3)
                        .child(group(th, th.tr("Title"), title).grow(1.).min_w(0.))
                        .child(group(th, th.tr("Tries each"), tries).w(152.)),
                )
                .child(label(
                    th,
                    &localized!(
                        th,
                        "Tasks per repo (optional)",
                        "Tareas por repositorio (opcional)"
                    ),
                ))
                .child(items)
                .child(
                    text::para(
                        th,
                        th.tr("{key} becomes each item's name. Write an item as name: text to fill {input}."),
                        text::UI,
                    )
                    .color(p.muted_foreground),
                )
        }))
        .child(
            col()
                .key("batch-fields-repos")
                .w_full()
                .gap(space::X2)
                .child(label(th, &localized!(th, "Repos", "Repositorios")))
                .child(repo_picker(s, th, start)),
        )
        .child(
            col()
                .key("batch-fields-brief")
                .w_full()
                .gap(space::X2)
                .child(label(
                    th,
                    &localized!(
                        th,
                        "Instructions for each repo",
                        "Instrucciones para cada repositorio"
                    ),
                ))
                .child(brief),
        )
        .child(options(s, th, start).key("batch-options"))
        .child(
            col()
                .key("batch-fields-results")
                .w_full()
                .gap(space::X2)
                .child(label(
                    th,
                    &localized!(th, "Collect results", "Recopilar resultados"),
                ))
                .child(collect(th, start))
                .child(motion::words(
                    th,
                    text::para(
                        th,
                        localized!(
                            th,
                            "Each thread gets its own worktree. {help}",
                            "Cada hilo usa su propio árbol de trabajo. {help}"
                        ),
                        text::UI,
                    )
                    .key(format!("collection-help-{:?}", start.collect))
                    .color(p.muted_foreground),
                )),
        );
    let caption = match n {
        0 => th.tr("Start batch").to_owned(),
        1 => localized!(th, "Start 1 thread", "Iniciar 1 hilo"),
        _ => localized!(th, "Start {n} threads", "Iniciar {n} hilos"),
    };
    let go = parts::Button::new(&caption)
        .tone(Tone::Primary)
        .look(if start.sent.is_some() {
            Look::Busy
        } else {
            Look::Rest
        })
        .keys(Keys::Return)
        .build(th)
        .key("batch-start-go")
        .on_press(State::start_submit);
    Some(
        col().w(602.).gap(space::X4).child(form).child(
            parts::sheet_actions(th)
                .child(motion::words(
                    th,
                    row().key(format!("batch-toggle-{}", start.advanced)).child(
                        theme::button(th, "batch-advanced-toggle", &more, Tone::Quiet)
                            .expanded(start.advanced)
                            .on_press(State::toggle_batch_advanced),
                    ),
                ))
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
                    theme::button(th, "batch-start-cancel", th.tr("Cancel"), Tone::Quiet)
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
    if let Some(start) = s.start_mut()
        && key.key == Key::Escape
    {
        if start.picker.take().is_none() {
            s.close_start_batch();
        }
        return true;
    }
    false
}

/// Exercise the optional fields and two menus without launching work.
pub fn options_scene(s: &mut State) {
    use crate::motion::{Feed, Step};
    super::scenes::repositories(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(State::toggle_batch_advanced)),
        (1.1, Step::Act(State::toggle_batch_advanced)),
        (1.8, Step::Act(|s| s.toggle_batch_picker(Picker::Parallel))),
        (2.5, Step::Act(|s| s.start_parallel(4))),
        (3.2, Step::Act(|s| s.toggle_batch_picker(Picker::Collect))),
        (3.9, Step::Act(|s| s.start_collect(Collect::Review))),
        (4.6, Step::Act(State::close_start_batch)),
    ]));
}
