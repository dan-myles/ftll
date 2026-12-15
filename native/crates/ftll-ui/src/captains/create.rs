//! The sheet that makes a named swarm: its name, what it is for, the machine its own chat runs on
//! and its model, and where its threads run. Opened from a project's menu (a new swarm in that
//! project) or a thread's (that thread becomes the swarm, keeping its chat, its machine and its
//! model). Create sends `captain.create` or `captain.promote` under an id made here; the page
//! opens once the commander's stream has the swarm.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::captain::{self as wire, CaptainId, RunsOn};
use ftll_protocol::hub::Settings;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId, ThreadId};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Theme, glass, motion, parts, radius, space, text};
use crate::widgets;

/// The one word for "wherever FTLL places it", for its chat and its agents alike.
const ANY: &str = "Any machine";

/// What the sheet makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Making {
    New(ProjectId),
    Promote { project: ProjectId, thread: ThreadId },
}

#[derive(Debug)]
pub struct Create {
    pub making: Making,
    pub name: TextEdit,
    pub goal: TextEdit,
    pub model: TextEdit,
    /// Its own chat's machine; `None`: wherever FTLL places it.
    pub host: Option<MachineId>,
    /// Its threads' machines; empty: anywhere.
    pub runs_on: Vec<MachineId>,
    pub error: Option<String>,
    /// The create on its way, and the swarm it makes.
    pub sent: Option<(RequestId, CaptainId)>,
    // Swarms on the rail (B1)
    /// Opened from the Swarms screen, where no project is chosen yet: the sheet asks for the repo.
    pub choose: bool,
}

impl Create {
    fn project(&self) -> &ProjectId {
        match &self.making {
            Making::New(project) | Making::Promote { project, .. } => project,
        }
    }
}

/// An id for a new named swarm: its name's letters and a stamp, so two of one name differ.
pub fn new_id(name: &str, now: i64) -> CaptainId {
    let mut slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let stamp = format!("{:x}", now.max(0));
    CaptainId(if slug.is_empty() {
        format!("swarm-{stamp}")
    } else {
        format!("{slug}-{stamp}")
    })
}

impl State {
    /// Opens the sheet for a new named swarm in `project`.
    pub fn new_named_swarm(&mut self, project: ProjectId) {
        self.hub.captains.create = Some(Create {
            making: Making::New(project),
            name: TextEdit::default(),
            goal: TextEdit::default(),
            model: TextEdit::default(),
            host: None,
            runs_on: Vec::new(),
            error: None,
            sent: None,
            choose: false,
        });
    }

    // Swarms on the rail (B1)
    /// Opens the sheet for a new swarm from the Swarms screen: in the first repo, with a choice of
    /// every repo. With no repo yet there is nothing to choose; the screen offers to add one.
    pub fn new_swarm_anywhere(&mut self) {
        let Some(project) = self.store.shell.projects.first().map(|p| p.id.clone()) else {
            return;
        };
        self.new_named_swarm(project);
        if let Some(create) = &mut self.hub.captains.create {
            create.choose = true;
        }
    }

    /// Chooses the repo the new swarm works in; where it ran in the last one no longer applies.
    pub fn create_project(&mut self, project: ProjectId) {
        if let Some(create) = &mut self.hub.captains.create
            && matches!(create.making, Making::New(_))
        {
            create.making = Making::New(project);
            create.host = None;
            create.runs_on.clear();
        }
    }

    /// Opens the sheet that makes `thread` a named swarm, its title as the name.
    pub fn promote_to_swarm(&mut self, thread: ThreadId) {
        let Some(found) = self.store.shell.threads.iter().find(|t| t.id == thread) else {
            return;
        };
        let project = found.project.clone();
        let title = found.title.clone();
        self.hub.captains.create = Some(Create {
            making: Making::Promote { project, thread },
            name: TextEdit::new(title),
            goal: TextEdit::default(),
            model: TextEdit::default(),
            host: None,
            runs_on: Vec::new(),
            error: None,
            sent: None,
            choose: false,
        });
    }

    pub fn close_create(&mut self) {
        self.hub.captains.create = None;
    }

    pub fn create_host(&mut self, host: Option<MachineId>) {
        if let Some(create) = &mut self.hub.captains.create {
            create.host = host;
        }
    }

    /// Toggles `machine` among where its threads run; `None` is anywhere.
    pub fn create_runs_on(&mut self, machine: Option<MachineId>) {
        let Some(create) = &mut self.hub.captains.create else {
            return;
        };
        match machine {
            None => create.runs_on.clear(),
            Some(machine) => match create.runs_on.iter().position(|m| *m == machine) {
                Some(at) => {
                    create.runs_on.remove(at);
                }
                None => create.runs_on.push(machine),
            },
        }
    }

    /// Sends the create (or the promote). Its page opens once the stream has it.
    pub fn create_submit(&mut self) {
        let now = self.sidebar.now();
        let Some(create) = &mut self.hub.captains.create else {
            return;
        };
        if create.sent.is_some() {
            return;
        }
        let name = match wire::check_name(&create.name.text) {
            Ok(name) => name,
            Err(error) => {
                create.error = Some(format!("{}{}.", error[..1].to_uppercase(), &error[1..]));
                return;
            }
        };
        let goal = create.goal.text.trim();
        let model = create.model.text.trim();
        let settings = Settings {
            goal: (!goal.is_empty()).then(|| goal.to_owned()),
            model: (!model.is_empty()).then(|| model.to_owned()),
            machine: create.host.clone(),
            ..Settings::default()
        };
        let runs_on = if create.runs_on.is_empty() {
            RunsOn::Any
        } else {
            RunsOn::Machines {
                machines: create.runs_on.clone(),
            }
        };
        let id = new_id(&name, now);
        let command = match &create.making {
            Making::New(project) => wire::Command::Create {
                captain: id.clone(),
                project: project.clone(),
                name,
                settings: Box::new(settings),
                runs_on,
            },
            Making::Promote { thread, .. } => wire::Command::Promote {
                captain: id.clone(),
                thread: thread.clone(),
                name,
                settings: Box::new(Settings {
                    machine: None,
                    model: None,
                    ..settings
                }),
                runs_on,
            },
        };
        create.error = None;
        if let Some(request) = self.send(Command::Captain(command))
            && let Some(create) = &mut self.hub.captains.create
        {
            create.sent = Some((request, id));
        }
    }

    pub(crate) fn create_update(&mut self, update: &Update) {
        let Some((request, id)) = self.hub.captains.create.as_ref().and_then(|c| c.sent.clone()) else {
            return;
        };
        match update {
            Update::Replied { request: r, reply } if *r == request => {
                if matches!(reply, Reply::Accepted) {
                    self.hub.captains.create = None;
                    self.hub.captains.pending = Some(id);
                    self.captains_open_pending();
                }
            }
            Update::Failed {
                request: r, error, ..
            } if *r == request => {
                if let Some(create) = &mut self.hub.captains.create {
                    create.sent = None;
                    create.error = Some(error.message.clone());
                }
            }
            _ => {}
        }
    }

    /// Opens a swarm just made, once the stream has it.
    pub(crate) fn captains_open_pending(&mut self) {
        let Some(id) = self.hub.captains.pending.clone() else {
            return;
        };
        if self.captain(&id).is_some() {
            self.hub.captains.pending = None;
            self.open_captain(id);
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
        .on_submit(|s: &mut State, _| s.create_submit())
}

/// A choice among machines, as chips: the picked ones lit.
fn choice(th: &Theme, key: &str, label: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let chip = parts::chip(th, label, false, Look::Rest)
        .key(format!("{key}-{label}"))
        .role("checkbox")
        .label(label.to_owned())
        .checked(on)
        .focusable(true)
        .hit();
    let chip = if on {
        glass::lit(th, chip)
    } else {
        motion::hover(chip, th.hover)
    };
    chip.on_press(press)
}

fn body(s: &State, th: &Theme) -> Option<El> {
    let create = s.hub.captains.create.as_ref()?;
    let project = s.store.shell.projects.iter().find(|p| &p.id == create.project());
    let project_name = project.map_or_else(|| create.project().to_string(), |p| p.name.clone());
    let machines: Vec<MachineId> = project
        .map(|p| p.checkouts.iter().map(|c| c.machine.clone()).collect())
        .unwrap_or_default();
    let promote = matches!(create.making, Making::Promote { .. });
    // The model it runs on when none is typed: the default the settings hold, named.
    let default_model = match s.composer.prefs.default_model.as_deref() {
        Some(model) => format!("{} (default)", model.rsplit('/').next().unwrap_or(model)),
        None => th.tr("The machine's default").to_owned(),
    };
    let (title, lead) = if promote {
        (
            th.tr("Make this thread a swarm"),
            localized!(
                th,
                "It keeps its chat, its machine and its model. From its next turn it plans and delegates in {project_name}: \
                 it launches agents, hears when they finish or need you, and can't edit files itself.",
                "Conserva el chat, el equipo y el modelo. A partir del próximo turno, planificará y delegará en {project_name}. Iniciará agentes y recibirá avisos cuando terminen o te necesiten. No podrá editar archivos."
            ),
        )
    } else {
        (
            th.tr("New swarm"),
            localized!(
                th,
                "A standing orchestrator in {project_name} with its own agents and Drive. It plans and delegates, and \
                 can't edit files itself.",
                "Un orquestador permanente en {project_name} con sus propios agentes y archivos. Planifica y delega. No puede editar archivos."
            ),
        )
    };
    let mut form = col()
        .key("named-swarm-form")
        .w(460.0)
        .gap(space::X4)
        .child(text::para(th, title, text::TITLE).color(th.ink))
        .child(text::para(th, lead, text::READ).color(th.ink2))
        // Swarms on the rail (B1): opened from the Swarms screen, it asks which repo.
        .children(create.choose.then(|| {
            let projects: Vec<ProjectId> = s.store.shell.projects.iter().map(|p| p.id.clone()).collect();
            let names: Vec<&str> = s.store.shell.projects.iter().map(|p| p.name.as_str()).collect();
            let on = projects.iter().position(|p| p == create.project()).unwrap_or(0);
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Repo")))
                .child(parts::segmented_with(
                    th,
                    "named-swarm-repo",
                    &names,
                    on,
                    move |s: &mut State, i| {
                        if let Some(project) = projects.get(i) {
                            s.create_project(project.clone());
                        }
                    },
                ))
        }))
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Name")))
                .child(field(
                    th,
                    &create.name,
                    "named-swarm-name",
                    th.tr("Name"),
                    th.tr("Parity"),
                    |s| &mut s.hub.captains.create.as_mut().expect("the sheet is open").name,
                )),
        )
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("What it's for")))
                .child(field(
                    th,
                    &create.goal,
                    "named-swarm-goal",
                    th.tr("What it's for"),
                    th.tr("Close the parity gaps with T3 Code"),
                    |s| &mut s.hub.captains.create.as_mut().expect("the sheet is open").goal,
                )),
        );
    if !promote {
        // One machine or Auto: the app's segmented control, as Settings picks one of a few.
        let mut names: Vec<&str> = vec![th.tr(ANY)];
        names.extend(machines.iter().map(MachineId::as_str));
        let on = create
            .host
            .as_ref()
            .and_then(|h| machines.iter().position(|m| m == h))
            .map_or(0, |i| i + 1);
        let picks = machines.clone();
        let hosts = parts::segmented_with(th, "named-swarm-hosts", &names, on, move |s: &mut State, i| {
            s.create_host(i.checked_sub(1).and_then(|i| picks.get(i).cloned()))
        });
        form = form
            .child(
                col()
                    .w_full()
                    .gap(space::X2)
                    .child(label(th, th.tr("Its chat runs on")))
                    .child(hosts),
            )
            .child(
                col()
                    .w_full()
                    .gap(space::X2)
                    .child(label(th, th.tr("Model")))
                    .child(field(
                        th,
                        &create.model,
                        "named-swarm-model",
                        th.tr("Model"),
                        &default_model,
                        |s| &mut s.hub.captains.create.as_mut().expect("the sheet is open").model,
                    )),
            );
    }
    let mut runs = row().key("named-swarm-runs-on").w_full().gap(space::X2).wrap();
    runs = runs.child(choice(
        th,
        "named-swarm-runs",
        th.tr(ANY),
        create.runs_on.is_empty(),
        |s| s.create_runs_on(None),
    ));
    for machine in &machines {
        let m = machine.clone();
        runs = runs.child(choice(
            th,
            "named-swarm-runs",
            machine.as_str(),
            create.runs_on.contains(machine),
            move |s| s.create_runs_on(Some(m.clone())),
        ));
    }
    form = form.child(
        col()
            .w_full()
            .gap(space::X2)
            .child(label(th, th.tr("Its agents run on")))
            .child(runs),
    );
    if let Some(error) = &create.error {
        form = form.child(
            text::para(th, error.clone(), text::UI)
                .key("named-swarm-error")
                .color(th.ink),
        );
    }
    let go = parts::Button::new(if create.sent.is_some() {
        th.tr("Creating…")
    } else if promote {
        th.tr("Make it a swarm")
    } else {
        th.tr("Create swarm")
    })
    .tone(Tone::Primary)
    .keys(Keys::Return)
    .build(th)
    .key("named-swarm-create")
    .on_press(|s: &mut State| s.create_submit());
    Some(
        form.child(
            parts::sheet_actions(th)
                .child(
                    theme::button_keys(
                        th,
                        "named-swarm-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(State::close_create),
                )
                .child(go),
        ),
    )
}

/// Keep the form opaque as it closes over the new swarm's page.
pub fn overlay(s: &State, th: &Theme) -> El {
    widgets::solid_sheet(
        th,
        "named-swarm-sheet",
        "named-swarm-glass",
        |th| body(s, th),
        State::close_create,
    )
}

/// Escape closes the sheet.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if s.hub.captains.create.is_some() && key.key == Key::Escape {
        s.close_create();
        return true;
    }
    false
}
