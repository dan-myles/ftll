//! The sheet that makes a named swarm: its name, what it is for, the machine its own chat runs on
//! and its model, and where its threads run. Opened from a project's menu (a new swarm in that
//! project) or a thread's (that thread becomes the swarm, keeping its chat, its machine and its
//! model). Create sends `captain.create` or `captain.promote` under an id made here; the page
//! opens once the commander's stream has the swarm.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_client::Update;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::captain::{self as wire, CaptainId, RunsOn};
use ftll_protocol::hub::Settings;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId, ThreadId};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row};

use super::form::{field, label};
use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Theme, glass, icon, motion, parts, space, text};
use crate::widgets;

/// The one word for "wherever FTLL places it", for its chat and its agents alike.
const ANY: &str = "Any machine";

/// What the sheet makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Making {
    New(ProjectId),
    Promote { project: ProjectId, thread: ThreadId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picker {
    Repo,
    Model,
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
    /// The dedicated named-swarm sheet shows every available repo. First selected is home.
    pub(super) repositories: Option<Vec<ProjectId>>,
    picker: Option<Picker>,
    placement: bool,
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
            repositories: None,
            picker: None,
            placement: true,
        });
    }

    // Swarms on the rail (B1)
    /// New swarm needs a repo. If none is available, open Add a repo first.
    pub fn new_swarm_anywhere(&mut self) {
        let Some(project) = self
            .store
            .shell
            .projects
            .iter()
            .find(|p| !p.sidebar.scratch && !p.sidebar.archived)
            .map(|p| p.id.clone())
        else {
            self.open_clone();
            return;
        };
        self.new_named_swarm(project);
        if let Some(create) = &mut self.hub.captains.create {
            create.choose = true;
            create.placement = false;
        }
    }

    pub(crate) fn new_named_across_projects(&mut self) {
        let Some(home) = self
            .store
            .shell
            .projects
            .iter()
            .find(|p| eligible(p))
            .map(|p| p.id.clone())
        else {
            self.open_clone();
            return;
        };
        self.new_named_swarm(home);
        if let Some(create) = &mut self.hub.captains.create {
            create.repositories = Some(Vec::new());
            create.placement = false;
        }
    }

    pub(super) fn toggle_create_repository(&mut self, id: ProjectId) {
        let Some(create) = &mut self.hub.captains.create else {
            return;
        };
        if create.sent.is_some() {
            return;
        }
        let home = create.project().clone();
        let Some(extra) = &mut create.repositories else {
            return;
        };
        if id == home {
            if !extra.is_empty() {
                let next = extra.remove(0);
                self.create_project(next);
            }
        } else if extra.contains(&id) {
            extra.retain(|p| *p != id);
        } else {
            extra.push(id);
        }
    }

    fn create_picker(&mut self, picker: Picker) {
        if let Some(create) = &mut self.hub.captains.create {
            create.picker = (create.picker != Some(picker)).then_some(picker);
            if create.picker == Some(Picker::Model) {
                let project = create.project().clone();
                self.load_project_models(&project);
            }
        }
    }

    /// Chooses the repo the new swarm works in; where it ran in the last one no longer applies.
    pub fn create_project(&mut self, project: ProjectId) {
        if let Some(create) = &mut self.hub.captains.create
            && matches!(create.making, Making::New(_))
        {
            create.picker = None;
            if create.project() == &project {
                return;
            }
            create.making = Making::New(project);
            create.model = TextEdit::default();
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
            repositories: None,
            picker: None,
            placement: true,
        });
    }

    pub(crate) fn toggle_swarm_placement(&mut self) {
        if let Some(create) = &mut self.hub.captains.create {
            create.placement = !create.placement;
        }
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
        let language = self.language();
        let Some(create) = &mut self.hub.captains.create else {
            return;
        };
        if create.sent.is_some() {
            return;
        }
        if let Some(extra) = &create.repositories
            && !std::iter::once(create.project()).chain(extra).all(|id| {
                self.store
                    .shell
                    .projects
                    .iter()
                    .any(|repo| &repo.id == id && eligible(repo))
            })
        {
            create.error = Some(localized!(
                language,
                "A selected repo is no longer available. Reopen the form to choose again.",
                "Un repositorio seleccionado ya no está disponible. Vuelve a abrir el formulario."
            ));
            return;
        }
        let name = match wire::check_name(&create.name.text) {
            Ok(name) => name,
            Err(error) => {
                create.error = Some(text::sentence(&error));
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
                repositories: create.repositories.clone().unwrap_or_default(),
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

/// A choice among machines, as chips: the picked ones lit.
fn choice(th: &Theme, key: &str, label: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let chip = parts::chip(th, label, false, Look::Rest)
        .key(format!("{key}-{label}"))
        .press_fill(th.select)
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

fn picker(th: &Theme, create: &Create, kind: Picker, current: &str, choices: impl FnOnce() -> Vec<El>) -> El {
    let open = create.picker == Some(kind);
    let key = match kind {
        Picker::Repo => "named-swarm-repo",
        Picker::Model => "named-swarm-lead",
    };
    super::form::select(th, key, current, open, move |s| s.create_picker(kind), choices)
}

fn lead(s: &State, th: &Theme, create: &Create, default: &str) -> El {
    let models = s.composer.models.get(create.project());
    let selected = create.model.text.as_str();
    let current = models
        .and_then(|m| m.models.iter().find(|model| model.id == selected))
        .map_or(if selected.is_empty() { default } else { selected }, |m| {
            m.name.as_str()
        });
    let choice = |id: &str, name: &str| {
        let id = id.to_owned();
        parts::menu_row(th, name, selected == id, false, None)
            .key(format!("named-swarm-model-{id}"))
            .on_press(move |s: &mut State| {
                if let Some(create) = &mut s.hub.captains.create {
                    create.model = TextEdit::new(id.clone());
                    create.picker = None;
                }
            })
    };
    col()
        .gap(space::X2)
        .w_full()
        .child(label(th, &localized!(th, "Lead agent", "Agente principal")))
        .child(picker(th, create, Picker::Model, current, || {
            std::iter::once(choice("", default))
                .chain(
                    models
                        .into_iter()
                        .flat_map(|m| m.models.iter())
                        .map(|m| choice(&m.id, &m.name)),
                )
                .collect()
        }))
}

fn eligible(p: &ftll_protocol::Project) -> bool {
    !p.sidebar.scratch && !p.sidebar.archived && p.git != Some(false)
}

fn repositories(s: &State, th: &Theme, create: &Create, extra: &[ProjectId]) -> El {
    let p = palette(th);
    let rows = s
        .store
        .shell
        .projects
        .iter()
        .filter(|repo| eligible(repo))
        .map(|repo| {
            let id = repo.id.clone();
            let home = create.project() == &id;
            let on = home || extra.contains(&id);
            let key = format!("named-create-repo-{id}");
            let check = el()
                .size(16., 16.)
                .center()
                .radius(brand::RADIUS_KEY)
                .border(1., if on { p.foreground } else { p.input })
                .fill(if on { p.foreground } else { p.background })
                .motion(motion::HAND)
                .children(
                    on.then(|| motion::screen(icon::small(&icon::CHECK, p.background).key("repo-check"))),
                );
            let line = row()
                .key(key)
                .w_full()
                .center_y()
                .gap(10.)
                .min_h(32.)
                .role("checkbox")
                .checked(on)
                .hit()
                .focusable(true)
                .label(repo.name.clone())
                .child(check)
                .child(
                    text::clipped(th, &repo.name, brand::geist(14., 400., 22.))
                        .color(p.foreground)
                        .grow(1.)
                        .shrink()
                        .min_w(0.),
                )
                .children(home.then(|| {
                    text::line(
                        th,
                        localized!(th, "Home repo", "Repositorio principal"),
                        font::CAPTION,
                    )
                    .color(p.muted_foreground)
                }));
            motion::hover(line.press_fill(th.select), p.accent)
                .disabled(
                    create.sent.is_some()
                        || (home && extra.is_empty())
                        || (!on && extra.len() + 1 >= ftll_protocol::swarm::MAX_ITEMS),
                )
                .on_press(move |s: &mut State| s.toggle_create_repository(id.clone()))
        });
    col()
        .key("named-create-repos")
        .w_full()
        .gap(3.)
        .max_h(144.)
        .scroll(ScrollSpec { stick_bottom: false })
        .children(rows)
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
    let across = create.repositories.is_some();
    let title = if across {
        th.tr("New named swarm")
    } else if promote {
        th.tr("Make it a swarm")
    } else {
        th.tr("New swarm")
    };
    let heading = row()
        .w_full()
        .center_y()
        .child(
            text::line(
                th,
                title,
                if across {
                    brand::geist(24., 480., 36.)
                } else {
                    brand::geist(25., 510., 37.)
                },
            )
            .color(palette(th).foreground),
        )
        .child(el().grow(1.))
        .child(
            parts::icon_button(th, &icon::X, th.tr("Cancel"))
                .key("named-swarm-close")
                .on_press(State::close_create),
        );
    let mut form = col()
        .key("named-swarm-form")
        .w(if across { 530. } else { 508. })
        .max_h(572.)
        .scroll(ScrollSpec { stick_bottom: false })
        .gap(if create.placement { space::X3 } else { 22. })
        .child(heading);
    if promote {
        let help = localized!(
            th,
            "Keep this thread’s history, machine and model. The lead will plan and delegate work in {project_name}.",
            "Conserva el historial, el equipo y el modelo del hilo. El agente principal planificará y delegará el trabajo en {project_name}."
        );
        form = form.child(text::para(th, help, brand::BODY).color(th.ink2));
    }
    let group = |title: &str| col().w_full().gap(space::X2).child(label(th, title));
    form = form.child(group(th.tr("Name")).child(field(
        th,
        &create.name,
        "named-swarm-name",
        th.tr("Name"),
        th.tr("Name"),
        |s| &mut s.hub.captains.create.as_mut().expect("open sheet").name,
        State::create_submit,
    )));
    if create.choose {
        let repo = picker(th, create, Picker::Repo, &project_name, || {
            s.store
                .shell
                .projects
                .iter()
                .filter(|p| !p.sidebar.scratch && !p.sidebar.archived)
                .map(|p| {
                    let id = p.id.clone();
                    parts::menu_row(th, &p.name, create.project() == &id, false, None)
                        .key(format!("named-swarm-repo-{id}"))
                        .on_press(move |s: &mut State| s.create_project(id.clone()))
                })
                .collect()
        });
        form = form.child(group(&localized!(th, "Home repo", "Repositorio principal")).child(repo));
    }
    form = form.child(group(th.tr("Goal")).child(field(
        th,
        &create.goal,
        "named-swarm-goal",
        th.tr("Goal"),
        th.tr("What it's for"),
        |s| &mut s.hub.captains.create.as_mut().expect("open sheet").goal,
        State::create_submit,
    )));
    if let Some(extra) = &create.repositories {
        form = form.child(repositories(s, th, create, extra));
    } else if !promote && create.choose {
        form = form.child(lead(s, th, create, &default_model));
    }
    if create.choose {
        form = form.child(
            row().child(
                theme::button(th, "named-swarm-placement", th.tr("Machines"), Tone::Quiet)
                    .expanded(create.placement)
                    .on_press(State::toggle_swarm_placement),
            ),
        );
    }
    if create.placement {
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
            let hosts =
                parts::segmented_with(th, "named-swarm-hosts", &names, on, move |s: &mut State, i| {
                    s.create_host(i.checked_sub(1).and_then(|i| picks.get(i).cloned()))
                });
            form = form
                .child(
                    motion::above_controls(th, col().key("placement-host"))
                        .w_full()
                        .gap(space::X2)
                        .child(label(th, th.tr("Its chat runs on")))
                        .child(hosts),
                )
                .child(
                    motion::above_controls(th, col().key("placement-model"))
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
                            State::create_submit,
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
            motion::above_controls(th, col().key("placement-workers"))
                .w_full()
                .gap(space::X2)
                .child(label(th, th.tr("Its agents run on")))
                .child(runs),
        );
    }
    if let Some(error) = &create.error {
        form = form.child(motion::screen(
            text::para(th, error.clone(), text::UI)
                .key("named-swarm-error")
                .color(th.ink),
        ));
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
        col()
            .w(if across { 530. } else { 508. })
            .gap(space::X4)
            .child(form)
            .child(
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
    if key.key == Key::Escape
        && let Some(c) = &mut s.hub.captains.create
    {
        if c.picker.take().is_some() {
            return true;
        }
        s.close_create();
        return true;
    }
    false
}
