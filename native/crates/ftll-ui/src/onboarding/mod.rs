//! Onboarding (`docs/ONBOARDING.md`, design `docs/DESIGN.md` §6.8): the first thing FTLL shows,
//! and what Settings runs again.
//!
//! Every step drives a real command through the commander: `setup.doctor` and `setup.fix` for the
//! agent check, `setup.import_scan` and `setup.import_apply` for bringing a setup over (nothing is
//! written before the user confirms), `executor.*` and `config.assign` for tools, `project.add`
//! for the first project, `device.pair` for another machine. Where the user is lives on the
//! commander (`setup.state`, `setup.save`), so a crash or a restart opens the step they left.
//!
//! - [`view`]: the machine diagram and the form beside it.
//! - [`scenes`]: every step and state, for snapshots.

use crate::i18n::Translate;
pub(crate) mod view;

pub mod scenes;

use std::collections::BTreeSet;

use ftll_client::Update;
use ftll_client::role::Role as MacRole;
use ftll_design::theme::connection::{Link, Mercury};
use ftll_design::theme::onboarding::Tour;
use ftll_protocol::config::{self, Assignment, Scope};
use ftll_protocol::executor::{self, Mode};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, Pairing};
use ftll_protocol::setup::{self, Fact, Fix, Imported, Progress, Report, Scan, Step};
use ftll_protocol::{Command, Project, Reply, RequestId, RpcError};
use rune::{KeyEvent, Tx};

use crate::app::State;
use ftll_design::theme::text::sentence;

pub use view::{primary_action, view};

/// What the Tools step chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tools {
    /// One MCP server, Executor, run on the commander (recommended, pre-selected).
    #[default]
    Executor,
    /// Each machine runs its own servers from its loadouts.
    PerMachine,
}

/// A request in flight, so a late answer to one the user moved past is dropped.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ask {
    pub id: Option<RequestId>,
    /// The app clock when it was sent, for elapsed time.
    pub since: f64,
}

impl Ask {
    pub fn busy(&self) -> bool {
        self.id.is_some()
    }

    fn is(&self, request: &RequestId) -> bool {
        self.id.as_ref() == Some(request)
    }
}

/// Only the app keeps the position. A paired Mac never saves progress on its commander.
const TOUR: &[Tour] = &[
    Tour::Commander,
    Tour::Setup,
    Tour::Direct,
    Tour::Swarm,
    Tour::Chief,
    Tour::Routing,
    Tour::Builds,
    Tour::Issues,
    Tour::Devices,
    Tour::Scenes,
    Tour::Review,
    Tour::Autopilot,
    Tour::Dreams,
    Tour::Sharing,
    Tour::Brief,
];

#[derive(Default)]
pub struct Onboarding {
    /// Shown instead of the app.
    pub open: bool,
    pub step: Step,
    /// Only the first launch plays the sandstorm. Returning to Welcome skips it.
    launch: Option<f64>,
    // Most diagrams share one texture. The morning brief shows two at once.
    links: std::cell::RefCell<Vec<(Link, Mercury)>>,
    tour: Option<Tour>,
    /// A new client reached the commander and can open it or take the tour.
    paired: bool,
    /// The Commander step's choice: connect to a commander already running elsewhere.
    pub join: bool,
    /// The pairing succeeded. Wait for the new link before offering to open FTLL.
    linking: Option<String>,
    /// The commander the app was on when the connect dialog opened: a connection to any other
    /// is the joined one.
    joining_from: Option<String>,
    /// The facts settled so far, as the commander keeps them.
    pub facts: Vec<Fact>,
    /// `setup.state`, sent once per connection.
    state: Ask,
    /// The step's last failure, in a sentence.
    pub error: Option<String>,
    /// The app clock now, and when the step opened.
    pub now: f64,
    pub opened: f64,
    // Agent
    pub report: Option<Report>,
    show_checks: bool,
    /// Continue was pressed with an account filled in: it is being added, and the step moves on
    /// once the commander keeps it.
    pub then_continue: bool,
    /// Show sign-in choices alongside the accounts already added.
    pub(crate) more_accounts: bool,
    pub doctor: Ask,
    pub fixing: Ask,
    pub fix: Option<Fix>,
    // Import
    pub scan: Option<Scan>,
    pub scanning: Ask,
    /// The items the user keeps: every found item at first.
    pub kept: BTreeSet<String>,
    pub applying: Ask,
    pub imported: Option<Imported>,
    // Tools
    pub tools: Tools,
    pub executor: Option<executor::Status>,
    pub executor_ask: Ask,
    /// Configure, install, assign: the chain the Tools step runs, one request at a time.
    pub installing: Ask,
    // Project
    pub project: Option<Project>,
    /// Repos, not folders (G1): the address typed for the first project.
    pub repo: rune::TextEdit,
    /// Keep the first choice until another repository finishes cloning.
    another_repo: bool,
    pub adding: Ask,
    // Machines
    pub pairing: Option<Pairing>,
    show_machine_qr: bool,
    online_machines: Option<usize>,
    map_after_setup: bool,
    pub pairing_ask: Ask,
    /// The machines the commander knew when the link was made, and whether a list is asked for:
    /// one not known before is the one that joined.
    pub known_machines: Option<Vec<ftll_protocol::MachineId>>,
    pub machines_ask: Ask,
    // Dogfood follow-ups (F3)
    /// The commander's FTLL folder as it names it (`~/.ftll`), once it said.
    pub folder: Option<String>,
    // Roles (O2)
    /// The welcome's highlighted role, once the user moved it ([`State::role_pick`]).
    pub pick: Option<MacRole>,
    /// When "This Mac is the commander" started `ftll up`, until this Mac's FTLL answers.
    pub starting: Option<f64>,
    /// The link came up after the welcome started it: `setup.state`'s answer moves on from there.
    started: bool,
    /// Why this Mac's FTLL hasn't answered yet, while it starts.
    pub trouble: Option<String>,
    /// Done's "Start FTLL when you log in", once the user changed it (on by default).
    pub login: Option<bool>,
    login_decided: bool,
    tour_after_login: bool,
    /// When the login service install started, until it answers.
    pub installing_service: Option<f64>,
    /// The service is installed and runs this Mac's FTLL.
    pub service_kept: bool,
}

impl Onboarding {
    /// Motion (A1): whether `request` is one the step on screen waits on: the doctor's check, a
    /// fix, a scan, an apply, an install, an agent added, a pairing link, the machines that
    /// joined. Not `setup.state`, the first value the steps are built from.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        [
            &self.doctor,
            &self.fixing,
            &self.scanning,
            &self.applying,
            &self.executor_ask,
            &self.installing,
            &self.adding,
            &self.pairing_ask,
            &self.machines_ask,
        ]
        .into_iter()
        .any(|ask| ask.is(request))
    }

    /// Dogfood follow-ups (F3): the commander's FTLL folder, as the commander named it; the
    /// default until it answered.
    pub fn folder(&self) -> &str {
        self.folder.as_deref().unwrap_or("~/.ftll")
    }
}

impl Onboarding {
    pub(crate) fn joining(&self, machine: &ftll_protocol::MachineId) -> bool {
        self.open && self.joining_from.as_ref().is_some_and(|from| *from != machine.0)
    }

    /// BYOK (K1): whether "Connect an account" shows ([`Step::Accounts`], after the agent check).
    pub fn connect(&self) -> bool {
        self.step == Step::Accounts
    }

    pub fn fact(&self, step: Step) -> Option<&str> {
        self.facts
            .iter()
            .find(|f| f.step == step)
            .map(|f| f.text.as_str())
    }

    fn settle(&mut self, step: Step, text: impl Into<String>) {
        let text: String = text.into().chars().take(setup::MAX_FACT / 2).collect();
        self.facts.retain(|f| f.step != step);
        self.facts.push(Fact { step, text });
    }

    /// Whether anything on this step is running: the live dither steps and the button waits.
    pub fn running(&self) -> bool {
        match self.step {
            Step::Welcome => self.starting.is_some() || self.started || self.linking.is_some(),
            Step::Done => self.installing_service.is_some(),
            Step::Agent => self.doctor.busy() || self.fixing.busy(),
            Step::Import => self.scanning.busy() || self.applying.busy(),
            Step::Tools => self.installing.busy() || self.executor_ask.busy(),
            Step::Project => self.adding.busy(),
            Step::Machines => self.pairing_ask.busy(),
            _ => false,
        }
    }

    /// Whether something on screen moves: work running, or a pairing link waiting for a machine.
    pub fn live(&self) -> bool {
        self.running() || self.waiting_for_machine()
    }

    fn joined_machine(&self) -> Option<&str> {
        self.fact(Step::Machines).filter(|f| f.ends_with(" joined"))
    }

    fn active_invitation(&self) -> Option<&Pairing> {
        // A join clears the redeemed link. The next one is usable even
        // while the previous machine's confirmation stays on screen.
        self.pairing.as_ref().filter(|p| p.expires > now_ms())
    }

    /// Poll only while there is an invitation that could still be redeemed.
    pub fn waiting_for_machine(&self) -> bool {
        self.step == Step::Machines && self.active_invitation().is_some()
    }

    /// Whether this step may be skipped: not the agent check, which every thread needs, and not
    /// the account step, whose Continue already moves on without one (one way out per screen).
    pub fn skippable(&self) -> bool {
        // Dogfood follow-ups (F3): the last step has Finish, which finishes whether or not a
        // machine was added, and Back; no skip beside them.
        !self.connect() && matches!(self.step, Step::Import | Step::Tools | Step::Project)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The first project's fact, settled as `"<name> is the first project"`.
fn first_project_fact(name: &str) -> String {
    format!("{name} is the first project")
}

/// The project onboarding added: this session's, else, once the step settled with one (setup
/// resumed after a quit), the commander's project of that name, earliest first. Without it a
/// resumed Done would offer no first thread and tell the user to add the project they just did.
pub fn chosen_project(s: &State) -> Option<Project> {
    if let Some(project) = &s.onboarding.project {
        return Some(project.clone());
    }
    let fact = s.onboarding.fact(Step::Project)?;
    s.store
        .shell
        .projects
        .iter()
        .filter(|p| first_project_fact(&p.name) == fact)
        .min_by_key(|p| p.created_at)
        .cloned()
}

/// The machine this app is connected to, as onboarding names it.
pub fn machine(s: &State) -> String {
    match &s.store.connection {
        ftll_client::Connection::Connected { machine } => machine.0.clone(),
        _ => s.tr("this Mac").into(),
    }
}

impl State {
    /// Only the visible setup form moves when its request finishes.
    pub(crate) fn shows_setup_answer(&self, request: &RequestId) -> bool {
        use crate::settings::first_model::FirstModel;
        let ob = &self.onboarding;
        if !ob.open || ob.tour.is_some() || ob.paired || self.login_page_open() {
            return false;
        }
        if ob.step == Step::Welcome && ob.started {
            return ob.state.is(request);
        }
        if ob.step == Step::Machines {
            return self
                .machines
                .reach
                .setting
                .as_ref()
                .is_some_and(|(id, _)| id == request);
        }
        if !matches!(ob.step, Step::Accounts | Step::Done) {
            return false;
        }
        let settings = &self.settings;
        (ob.connect() && view::shows_saved_accounts(self) && self.shows_usage(request))
            || settings.accounts.loading.as_ref() == Some(request)
            || settings.providers.loading.as_ref() == Some(request)
            || (ob.connect()
                && matches!(
                    &settings.first_model,
                    FirstModel::Setting { request: pending, .. } if pending == request
                ))
    }

    fn ob_ask(&mut self, command: Command) -> Ask {
        let id = self.send(command);
        if id.is_none() {
            self.onboarding.error = Some(
                self.tr("FTLL isn't connected to this Mac's construct yet.")
                    .into(),
            );
        }
        Ask {
            id,
            since: self.onboarding.now,
        }
    }

    /// Keeps where onboarding is on the commander. Best effort: the step shows either way.
    fn save_progress(&mut self, finished: bool) {
        let progress = Progress {
            step: self.onboarding.step,
            finished,
            facts: self.onboarding.facts.clone(),
            saved: None,
            folder: None,
        };
        if let Some(outbox) = &self.outbox {
            outbox.send(Command::Setup(setup::Command::Save { progress }));
        }
    }

    // Roles (O2)

    pub(crate) fn first_launch(&mut self) {
        self.onboarding.open = true;
        self.onboarding.step = Step::Welcome;
        self.onboarding.launch = Some(self.onboarding.now);
    }

    /// An external link can prefill the form, but it cannot replace a request
    /// in flight or interrupt a role change.
    pub(crate) fn show_pairing_link(&mut self, link: &str) {
        if self.machines.connect.as_ref().is_some_and(|c| c.busy.is_some()) {
            return;
        }
        if self.onboarding.open {
            if self.onboarding.running() || self.onboarding.paired || self.onboarding.tour.is_some() {
                return;
            }
            if self.onboarding.step == Step::Welcome {
                self.pick_role(MacRole::Client);
                self.choose_role();
            } else {
                self.onboarding.joining_from = Some(machine(self));
                self.open_connect();
            }
        } else {
            self.open_connect();
        }
        if let Some(connect) = &mut self.machines.connect {
            connect.link = rune::TextEdit::new(link).secure();
            connect.link.focused = true;
        }
    }

    /// A link opened by the system can go straight to pairing, bypassing the
    /// role buttons. Either the pairing receipt or the connection may come first.
    pub(crate) fn onboarding_linked(&mut self, name: &str) -> bool {
        let ob = &mut self.onboarding;
        if ob.open && ob.step == Step::Welcome && !ob.paired {
            ob.joining_from.get_or_insert_with(String::new);
            ob.linking = Some(name.to_owned());
            return true;
        }
        false
    }

    fn open_after_tour(&mut self) {
        if !self.onboarding.open || self.onboarding.running() {
            return;
        }
        self.onboarding.tour = None;
        if self.onboarding.paired {
            self.onboarding.paired = false;
            self.onboarding.open = false;
        } else {
            self.onboarding_finish();
        }
    }

    /// The role the welcome has highlighted: the user's pick, else this Mac's commander when the
    /// app already talks to one, else a client (the case with nothing to start).
    pub fn role_pick(&self) -> MacRole {
        self.onboarding.pick.unwrap_or(match self.store.connection {
            ftll_client::Connection::Connected { .. } => MacRole::Commander,
            _ => MacRole::Client,
        })
    }

    /// Changing role (O2): setup opens on its Connect step for a Mac that just became a client;
    /// whichever commander answers next is the one it joined.
    pub fn onboard_as_client(&mut self) {
        let ob = &mut self.onboarding;
        ob.open = true;
        ob.step = Step::Welcome;
        ob.pick = Some(MacRole::Client);
        ob.paired = false;
        ob.linking = None;
        ob.launch = None;
        ob.tour = None;
        ob.starting = None;
        ob.join = true;
        ob.joining_from = Some(String::new());
        self.open_connect();
    }

    /// Changing role (O2): setup waits for the commander this Mac just started, then goes on as
    /// the welcome's "This Mac is the commander" does.
    pub fn onboard_starting_commander(&mut self) {
        let ob = &mut self.onboarding;
        ob.open = true;
        ob.step = Step::Welcome;
        ob.pick = Some(MacRole::Commander);
        ob.join = false;
        ob.joining_from = None;
        ob.error = None;
        ob.trouble = None;
        ob.starting = Some(ob.now);
    }

    /// Highlights `role` on the welcome.
    pub fn pick_role(&mut self, role: MacRole) {
        if !self.onboarding.running() {
            self.onboarding.launch = None;
            self.onboarding.pick = Some(role);
        }
    }

    /// Acts on the welcome's choice. A client opens the connect dialog and starts nothing on this
    /// Mac; the commander starts `ftll up` (or, already linked to this Mac's, moves on to the
    /// agent check).
    fn choose_role(&mut self) {
        let connected = matches!(self.store.connection, ftll_client::Connection::Connected { .. });
        match self.role_pick() {
            MacRole::Client => {
                self.onboarding.join = true;
                // Whatever answers next is the commander joined; on a fresh Mac nothing else will.
                self.onboarding.joining_from = Some(if connected { machine(self) } else { String::new() });
                self.open_connect();
            }
            MacRole::Commander => {
                self.onboarding.join = false;
                self.onboarding.joining_from = None;
                if connected {
                    let name = machine(self);
                    self.onboarding
                        .settle(Step::Commander, format!("{name} is the commander"));
                    self.onboarding_go(Step::Agent);
                    return;
                }
                let Some(connector) = self.machines.connector.clone() else {
                    self.onboarding.error = Some(localized!(
                        self,
                        "This window can't start FTLL on this Mac.",
                        "Esta ventana no puede iniciar FTLL en este Mac."
                    ));
                    return;
                };
                self.onboarding.error = None;
                self.onboarding.trouble = None;
                self.onboarding.starting = Some(self.onboarding.now);
                connector.commander();
            }
        }
    }

    /// Opens `step` and starts what it runs on arrival.
    pub fn onboarding_go(&mut self, step: Step) {
        let ob = &mut self.onboarding;
        ob.step = step;
        ob.error = None;
        ob.opened = ob.now;
        self.save_progress(false);
        match step {
            Step::Agent if self.onboarding.report.is_none() && !self.onboarding.running() => {
                self.run_doctor()
            }
            Step::Import if self.onboarding.scan.is_none() => self.scan_setups(),
            Step::Tools if self.onboarding.executor.is_none() => {
                self.onboarding.executor_ask = self.ob_ask(Command::Executor(executor::Command::Status));
            }
            // BYOK (K1): the Accounts add sheet's body in the step, and the accounts the
            // commander already keeps.
            Step::Accounts => {
                self.onboarding.more_accounts = false;
                self.add_account(crate::settings::accounts::Path::SignIn, None);
                self.list_accounts();
            }
            // Dogfood follow-ups (F3): who can reach the commander decides whether a link works.
            Step::Machines => self.read_reach(),
            _ => {}
        }
    }

    /// The primary action: settles this step and opens the next.
    pub fn onboarding_continue(&mut self) {
        if self.onboarding.running() {
            return;
        }
        if let Some(page) = self.onboarding.tour {
            let mut pages = TOUR.iter().copied();
            pages.find(|&p| p == page);
            if let Some(next) = pages.next() {
                self.onboarding.tour = Some(next);
            } else {
                self.open_after_tour();
            }
            return;
        }
        if self.onboarding.paired {
            self.onboarding.tour = TOUR.first().copied();
            return;
        }
        let name = machine(self);
        if self.onboarding.connect() {
            // A sign-in under way finishes or is cancelled first.
            if self.settings.providers.sign_in.is_some() || self.settings.accounts.saving.is_some() {
                return;
            }
            // What is filled in is added first, not thrown away; the step moves on once it's kept.
            if crate::settings::accounts::filled(self) {
                self.onboarding.then_continue = true;
                self.submit_account_sheet();
                if self.settings.accounts.saving.is_none() {
                    self.onboarding.then_continue = false;
                }
                return;
            }
            self.leave_connect();
            return;
        }
        let ob = &self.onboarding;
        match ob.step {
            Step::Welcome => self.choose_role(),
            // BYOK (K1): handled above, as the account step.
            Step::Accounts => self.leave_connect(),
            // Connecting happens in the Fleet UI's dialog; once linked, that commander is set up.
            Step::Commander if ob.join => {
                self.onboarding.joining_from = Some(name);
                self.open_connect();
            }
            Step::Commander => {
                self.onboarding
                    .settle(Step::Commander, format!("{name} is the commander"));
                self.onboarding_go(Step::Agent);
            }
            Step::Agent => match &ob.report {
                Some(report) if report.passed() => {
                    let fact = match &report.harness {
                        Some(harness) => format!("{harness} is ready"),
                        None => "The agent check passed".into(),
                    };
                    self.onboarding.settle(Step::Agent, fact);
                    self.onboarding_connect();
                }
                Some(report) => match report.first_failure().and_then(|c| c.fix) {
                    Some(fix) => self.run_fix(fix),
                    None => self.run_doctor(),
                },
                None => self.run_doctor(),
            },
            Step::Import if ob.scan.is_none() => self.scan_setups(),
            Step::Import => {
                let nothing = ob.scan.as_ref().is_some_and(|scan| scan.found.is_empty());
                if ob.imported.is_some() || nothing || ob.kept.is_empty() {
                    let fact = match &ob.imported {
                        Some(imported) => {
                            format!("Brought {} from {name}", count(imported.items.len(), "item"))
                        }
                        None => "Nothing brought over".into(),
                    };
                    self.onboarding.settle(Step::Import, fact);
                    self.onboarding_go(Step::Tools);
                } else {
                    self.apply_import();
                }
            }
            Step::Tools => match ob.tools {
                Tools::PerMachine => {
                    self.onboarding.settle(Step::Tools, "Tools stay per machine");
                    self.onboarding_go(Step::Project);
                }
                Tools::Executor => self.install_executor(),
            },
            Step::Project => {
                let fact = match chosen_project(self) {
                    Some(project) => first_project_fact(&project.name),
                    None => "No project yet".into(),
                };
                self.onboarding.settle(Step::Project, fact);
                self.onboarding_go(Step::Machines);
            }
            Step::Machines => {
                let reach = &self.machines.reach;
                if reach.setting.is_some() {
                    return;
                }
                if ob.joined_machine().is_some() || ob.pairing.is_some() {
                    self.finish_machines(false);
                } else if reach.outside() {
                    self.add_machine();
                } else if reach.now() == Some(machine::Reach::ThisMachine)
                    && reach.network.as_ref().is_some_and(|n| n.reach_fixed.is_none())
                {
                    self.set_reach(machine::Reach::Lan);
                }
            }
            Step::Done if self.login_page_open() => self.choose_login(),
            Step::Done => self.onboarding.tour = TOUR.first().copied(),
        }
    }

    /// Back: the previous step, its choices kept. Going back never undoes a settled fact.
    pub fn onboarding_back(&mut self) {
        if let Some(tour) = self.onboarding.tour {
            self.onboarding.tour = TOUR.iter().copied().take_while(|&p| p != tour).last();
            return;
        }
        if self.onboarding.paired {
            self.open_after_tour();
            return;
        }
        let step = self.onboarding.step;
        if self.onboarding.connect() {
            if self.settings.accounts.saving.is_some() {
                return;
            }
            if self.settings.providers.sign_in.is_none()
                && (self.onboarding.more_accounts
                    || self.settings.accounts.path != crate::settings::accounts::Path::SignIn
                    || self.settings.accounts.provider.is_some())
            {
                self.onboarding.more_accounts = false;
                self.add_account(crate::settings::accounts::Path::SignIn, None);
                return;
            }
            self.close_sign_in();
            self.close_account_sheet();
            self.onboarding_go(Step::Agent);
            return;
        }
        if step == Step::Agent && self.onboarding.doctor.busy() {
            // A read can be abandoned. A repair cannot be withdrawn once sent.
            self.onboarding.doctor = Ask::default();
        }
        if step == Step::Welcome || self.onboarding.running() {
            return;
        }
        if step == Step::Project && self.onboarding.another_repo {
            self.onboarding.another_repo = false;
            self.onboarding.repo.clear();
            self.onboarding.error = None;
            return;
        }
        // Roles (O2): the role is chosen on the welcome, so the agent check goes back there.
        if step == Step::Agent {
            self.onboarding_go(Step::Welcome);
            return;
        }
        // Back from the setup step is the account step.
        if step == Step::Import {
            if self.onboarding.imported.is_some() {
                self.scan_setups();
                return;
            }
            self.onboarding_connect();
            return;
        }
        self.onboarding_go(step.previous());
    }

    /// Skip, where it is safe: the step settles as not done and the next opens.
    pub fn onboarding_skip(&mut self) {
        // Dogfood follow-ups (F3): ⌘. skips the import while its scan is still reading; the
        // scan's answer is dropped. (Copying, once asked, is waited on or stopped by hand.)
        if self.onboarding.step == Step::Import && self.onboarding.scanning.busy() {
            self.onboarding.scanning = Ask::default();
        }
        if !self.onboarding.skippable() || self.onboarding.running() {
            return;
        }
        let step = self.onboarding.step;
        if step == Step::Project {
            if self.onboarding.another_repo {
                self.onboarding_back();
                return;
            }
            self.onboarding.project = None;
            self.onboarding.repo.clear();
        }
        let name = machine(self);
        let fact = match step {
            Step::Import => "Nothing brought over".to_owned(),
            Step::Tools => "Tools: not set up".to_owned(),
            Step::Project => "No project yet".to_owned(),
            _ => format!("Only {name}, for now"),
        };
        self.onboarding.settle(step, fact);
        self.onboarding_go(step.next());
    }

    /// Leaves setup for now: the app opens, and Settings can run it again.
    pub fn onboarding_leave(&mut self) {
        if self.onboarding.connect() {
            self.close_sign_in();
            self.close_account_sheet();
        }
        self.save_progress(true);
        self.onboarding.open = false;
    }

    /// Whether Done offers "Start FTLL when you log in": this Mac is the commander, and its FTLL
    /// isn't a service yet.
    pub fn offers_login(&self) -> bool {
        !self.onboarding.service_kept
            && self
                .machines
                .connector
                .as_ref()
                .is_some_and(|c| c.remote().is_none())
            && !self.machines.fixed_commander
    }

    /// Whether Done will install the login service.
    pub fn login_chosen(&self) -> bool {
        self.offers_login() && self.onboarding.login.unwrap_or(true)
    }

    pub(crate) fn login_page_open(&self) -> bool {
        self.onboarding.step == Step::Done
            && !self.onboarding.paired
            && !self.onboarding.login_decided
            && (self.offers_login() || self.onboarding.installing_service.is_some())
    }

    fn choose_login(&mut self) {
        if self.onboarding.installing_service.is_some() {
            return;
        }
        self.onboarding.error = None;
        if self.login_chosen()
            && let Some(connector) = self.machines.connector.clone()
        {
            self.onboarding.installing_service = Some(self.onboarding.now);
            connector.keep_running();
        } else {
            self.after_login_choice();
        }
    }

    fn after_login_choice(&mut self) {
        self.onboarding.login_decided = true;
        if std::mem::take(&mut self.onboarding.tour_after_login) {
            self.onboarding.tour = TOUR.first().copied();
        } else if self.onboarding.map_after_setup {
            self.onboarding_finish();
        }
    }

    pub fn kept_running(&mut self, outcome: Result<(), String>) {
        if self.onboarding.installing_service.take().is_none() {
            return;
        }
        match outcome {
            Ok(()) => {
                self.onboarding.service_kept = true;
                self.after_login_choice();
            }
            Err(error) => self.onboarding.error = Some(sentence(&error)),
        }
    }

    /// Open the app after the local choices or the tour.
    pub fn onboarding_finish(&mut self) {
        if self.login_page_open() {
            return;
        }
        if let Some(project) = chosen_project(self) {
            // The thread opens when its reply comes, as a new thread from the sidebar does.
            self.new_thread(project.id);
        }
        self.save_progress(true);
        self.onboarding.open = false;
        if std::mem::take(&mut self.onboarding.map_after_setup) {
            self.open_machines();
            self.fleet_tab(crate::fleet::Tab::Map);
        }
    }

    /// Keeps the project step's "New threads" choice as this device's `worktrees.new_threads`,
    /// which outlives the app: the project's own default is the session's alone, so a relaunch
    /// before the first thread would otherwise start it in the checkout setup said it would
    /// never touch.
    pub(crate) fn keep_workspace_choice(&mut self, choice: &ftll_protocol::WorkspaceChoice) {
        let value = match choice {
            ftll_protocol::WorkspaceChoice::Local => "local",
            _ => "worktree",
        };
        self.set_setting("worktrees.new_threads", Some(serde_json::Value::from(value)));
    }

    /// Settings: run onboarding again from the commander step, with what is settled kept.
    pub fn onboarding_again(&mut self) {
        self.onboarding.open = true;
        self.onboarding.login_decided = false;
        self.onboarding.map_after_setup = false;
        self.onboarding.tour_after_login = false;
        self.close_settings();
        self.onboarding_go(Step::Commander);
    }

    // Connect an account (BYOK, K1)

    /// Opens "Connect an account": the Accounts add sheet's body in the step, and the accounts
    /// the commander already keeps.
    pub fn onboarding_connect(&mut self) {
        self.onboarding_go(Step::Accounts);
    }

    /// Leaves the account step for the setup step, settling what it connected.
    pub(crate) fn leave_connect(&mut self) {
        self.onboarding.then_continue = false;
        self.close_sign_in();
        self.close_account_sheet();
        let fact = connected_fact(self);
        self.onboarding.settle(Step::Accounts, fact);
        self.onboarding_go(Step::Import);
    }

    // Agent

    fn background_agent_check(&mut self, tx: &mut Tx) {
        if self.onboarding.fixing.busy() {
            tx.minimize();
        } else if self.onboarding.doctor.busy() {
            self.onboarding_leave();
        }
    }

    pub fn run_doctor(&mut self) {
        self.onboarding.show_checks = false;
        self.onboarding.error = None;
        self.onboarding.report = None;
        self.onboarding.doctor = self.ob_ask(Command::Setup(setup::Command::Doctor { machine: None }));
    }

    pub fn run_fix(&mut self, fix: Fix) {
        if self.onboarding.fixing.busy() {
            return;
        }
        self.onboarding.error = None;
        self.onboarding.show_checks = false;
        self.onboarding.fix = Some(fix);
        self.onboarding.fixing = self.ob_ask(Command::Setup(setup::Command::Fix { fix, machine: None }));
    }

    // Import

    pub fn scan_setups(&mut self) {
        if self.onboarding.scanning.busy() || self.onboarding.applying.busy() {
            return;
        }
        self.onboarding.error = None;
        self.onboarding.scan = None;
        self.onboarding.kept.clear();
        self.onboarding.imported = None;
        self.onboarding.scanning = self.ob_ask(Command::Setup(setup::Command::ImportScan {
            sources: setup::Source::ALL.to_vec(),
        }));
    }

    pub fn toggle_kept(&mut self, item: &str) {
        if self.onboarding.applying.busy() || self.onboarding.imported.is_some() {
            return;
        }
        if !self.onboarding.kept.remove(item) {
            self.onboarding.kept.insert(item.to_owned());
        }
    }

    /// Dogfood follow-ups (F3): keeps every found item, or none.
    pub fn keep_all(&mut self, keep: bool) {
        if self.onboarding.applying.busy() || self.onboarding.imported.is_some() {
            return;
        }
        self.onboarding.kept = match (&self.onboarding.scan, keep) {
            (Some(scan), true) => scan.found.iter().map(|f| f.item.clone()).collect(),
            _ => BTreeSet::new(),
        };
    }

    /// Dogfood follow-ups (F3): keeps every item found in the tool named `source`, or none of
    /// them; the other tools' stay as they are.
    pub fn keep_group(&mut self, source: &str, keep: bool) {
        if self.onboarding.applying.busy() || self.onboarding.imported.is_some() {
            return;
        }
        let Some(scan) = &self.onboarding.scan else { return };
        let items: Vec<String> = scan
            .found
            .iter()
            .filter(|f| f.source.name() == source)
            .map(|f| f.item.clone())
            .collect();
        for item in items {
            if keep {
                self.onboarding.kept.insert(item);
            } else {
                self.onboarding.kept.remove(&item);
            }
        }
    }

    pub fn apply_import(&mut self) {
        if self.onboarding.applying.busy() || self.onboarding.kept.is_empty() {
            return;
        }
        self.onboarding.error = None;
        let items = self.onboarding.kept.iter().cloned().collect();
        self.onboarding.applying = self.ob_ask(Command::Setup(setup::Command::ImportApply {
            sources: setup::Source::ALL.to_vec(),
            items,
        }));
    }

    /// Stops waiting on the import: its answer is dropped and nothing more is sent. Copying the
    /// commander already started finishes there (each step is one request, safe to send again).
    pub fn cancel_import(&mut self) {
        if self.onboarding.applying.busy() {
            self.onboarding.applying = Ask::default();
            self.onboarding.error = Some(
                self.tr("Stopped waiting. Whatever the construct already copied stays in the loadout.")
                    .into(),
            );
        }
    }

    // Tools

    pub fn choose_tools(&mut self, tools: Tools) {
        if !self.onboarding.installing.busy() {
            self.onboarding.tools = tools;
        }
    }

    /// Sends the next command the Tools chain needs: configure a managed Executor, install it,
    /// then assign the `executor` loadout everywhere.
    fn install_executor(&mut self) {
        let command = match self.onboarding.executor.clone() {
            None => Command::Executor(executor::Command::Status),
            Some(status) if executor_running(Some(&status)) => Command::Config(config::Command::Assign {
                assignment: Assignment {
                    loadout: "executor".into(),
                    scope: Scope::Global,
                },
            }),
            Some(status) if status.mode != Mode::Managed => {
                Command::Executor(executor::Command::Configure { mode: Mode::Managed })
            }
            Some(status) if status.state == executor::State::NotInstalled => {
                Command::Executor(executor::Command::Install)
            }
            // Starting: ask again; the commander's answer waits for it to settle.
            Some(_) => Command::Executor(executor::Command::Status),
        };
        let since = if self.onboarding.installing.busy() {
            self.onboarding.installing.since
        } else {
            self.onboarding.now
        };
        self.onboarding.error = None;
        let ask = self.ob_ask(command);
        self.onboarding.installing = Ask { since, ..ask };
    }

    // Project

    /// Repos, not folders (G1): the first project is a repository, added by its address. The
    /// commander clones it on the home machine from its own copy.
    pub fn onboarding_repo(&mut self) {
        if self.onboarding.adding.busy() {
            return;
        }
        let text = self.onboarding.repo.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(url) = ftll_protocol::repo::github_url(&text) else {
            self.onboarding.error = Some(
                self.tr(
                    "Paste a repository's address, such as https://github.com/owner/name, or type owner/name",
                )
                .into(),
            );
            return;
        };
        self.onboarding.error = None;
        self.onboarding.adding =
            self.ob_ask(Command::Placement(ftll_protocol::placement::Command::RepoAdd {
                destination: None,
                url,
                machine: None,
            }));
    }

    // Machines

    pub(crate) fn finish_machines(&mut self, tour: bool) {
        if self.onboarding.running() || self.machines.reach.setting.is_some() {
            return;
        }
        if self.onboarding.fact(Step::Machines).is_none() {
            let name = machine(self);
            self.onboarding
                .settle(Step::Machines, format!("Only {name}, for now"));
        }
        self.onboarding.map_after_setup = !tour && self.onboarding.joined_machine().is_some();
        self.onboarding.show_machine_qr = false;
        self.onboarding.pairing = None;
        self.onboarding.machines_ask = Ask::default();
        self.onboarding_go(Step::Done);
        self.onboarding.tour_after_login = tour;
        if !self.login_page_open() {
            self.after_login_choice();
        }
    }

    fn copy_machine_command(&mut self, tx: &mut Tx) {
        if let Some(link) = self.onboarding.active_invitation() {
            tx.copy(format!("ftll join '{}'", link.link));
        }
    }

    pub fn add_machine(&mut self) {
        if self.onboarding.pairing_ask.busy()
            || self.onboarding.active_invitation().is_some()
            || self.machines.reach.setting.is_some()
            || !self.machines.reach.outside()
        {
            return;
        }
        self.onboarding.show_machine_qr = false;
        self.onboarding.pairing = None;
        self.onboarding.error = None;
        self.onboarding.online_machines = None;
        self.onboarding.known_machines = None;
        self.onboarding.machines_ask = self.ob_ask(Command::Machine(machine::Command::List));
        self.onboarding.pairing_ask = self.ob_ask(Command::Machine(machine::Command::DevicePair {
            role: Role::Satellite,
            scopes: Vec::new(),
            ttl_secs: None,
            host: None,
            transport: None,
            fleet: None,
        }));
    }

    /// Replies and failures for onboarding's requests, and the connection's arrival.
    pub(crate) fn onboarding_update(&mut self, update: &Update) {
        match update {
            // Joined another commander from the Commander step: it is set up already, so the app
            // opens on it. Its own onboarding state is its own.
            Update::Connected { machine, .. } if self.onboarding.joining(machine) => {
                // A first pairing gets the same optional tour as local setup. Switching
                // commanders from Settings still opens the new one directly.
                let first = self.onboarding.step == Step::Welcome;
                self.close_connect();
                self.onboarding.open = first;
                self.onboarding.paired = first;
                self.onboarding.linking = None;
                self.onboarding.joining_from = None;
            }
            // Where onboarding is, asked on every connection; a step open now stays open. Roles
            // (O2): or this Mac's FTLL answered after the welcome started it.
            // Roles (O2): a client never runs its commander's setup; that is the commander's own.
            Update::Connected { .. }
                if !self.onboarding.open
                    && self
                        .machines
                        .connector
                        .as_ref()
                        .and_then(|c| c.remote())
                        .is_some() => {}
            Update::Connected { .. } if !self.onboarding.open || self.onboarding.starting.is_some() => {
                if self.onboarding.starting.take().is_some() {
                    self.onboarding.started = true;
                    self.onboarding.trouble = None;
                }
                // Quietly: the app works without an answer, so a missing one is no banner.
                let id = self
                    .outbox
                    .as_ref()
                    .map(|o| o.send(Command::Setup(setup::Command::State)));
                if id.is_none() {
                    self.onboarding.started = false;
                }
                self.onboarding.state = Ask {
                    id,
                    since: self.onboarding.now,
                };
            }
            // Pairing already persisted the client role. Let the app show the
            // reconnect controls instead of trapping it behind setup.
            Update::Disconnected { .. } if self.onboarding.linking.is_some() => {
                self.onboarding.linking = None;
                self.onboarding.joining_from = None;
                self.onboarding.open = false;
            }
            Update::Disconnected { reason }
                if self.onboarding.starting.is_some() || self.onboarding.started =>
            {
                let ob = &mut self.onboarding;
                if std::mem::take(&mut ob.started) {
                    // The next connection must read setup again. Ignore the first link's late reply.
                    ob.starting = Some(ob.state.since);
                    ob.state = Ask::default();
                }
                ob.trouble = Some(sentence(reason));
            }
            Update::Replied { request, reply } => self.onboarding_replied(request, reply),
            Update::Failed { request, error, .. } => self.onboarding_failed(request, error),
            _ => {}
        }
    }

    /// While a pairing link is up, asks the commander which machines it knows, so the one that
    /// joins settles the step. Once a second at most: the app polls, the commander answers.
    fn watch_machines(&mut self) {
        let ob = &self.onboarding;
        if !ob.machines_ask.busy() && ob.now - ob.machines_ask.since >= 1.0 {
            // Quietly: a missed poll is retried, and is no failure to show.
            let id = self
                .outbox
                .as_ref()
                .map(|o| o.send(Command::Machine(machine::Command::List)));
            self.onboarding.machines_ask = Ask {
                id,
                since: self.onboarding.now,
            };
        }
    }

    fn onboarding_replied(&mut self, request: &RequestId, reply: &Reply) {
        let language = self.keys.remembered.language;
        let ob = &mut self.onboarding;
        if ob.state.is(request) {
            ob.state = Ask::default();
            // Dogfood follow-ups (F3): the commander's folder, for the steps that name it.
            if let Reply::Setup(setup::Reply::Progress { progress }) = reply {
                ob.folder.clone_from(&progress.folder);
            }
            let started = std::mem::take(&mut ob.started);
            if let Reply::Setup(setup::Reply::Progress { progress }) = reply
                && !progress.finished
            {
                ob.open = true;
                ob.facts = progress.facts.clone();
                // Roles (O2): the welcome already chose this Mac as the commander.
                if started && matches!(progress.step, Step::Welcome | Step::Commander) {
                    let name = machine(self);
                    self.onboarding
                        .settle(Step::Commander, format!("{name} is the commander"));
                    self.onboarding_go(Step::Agent);
                } else {
                    self.onboarding_go(progress.step);
                }
            } else if started {
                // A commander already set up: the app opens on it.
                ob.open = false;
            }
        } else if ob.doctor.is(request) || ob.fixing.is(request) {
            ob.doctor = Ask::default();
            ob.fixing = Ask::default();
            if let Reply::Setup(setup::Reply::Report { report }) = reply {
                ob.report = Some(report.clone());
            }
        } else if ob.scanning.is(request) {
            ob.scanning = Ask::default();
            if let Reply::Setup(setup::Reply::Scan { scan }) = reply {
                ob.kept = scan.found.iter().map(|f| f.item.clone()).collect();
                ob.scan = Some(scan.clone());
            }
        } else if ob.applying.is(request) {
            ob.applying = Ask::default();
            if let Reply::Setup(setup::Reply::Imported { imported }) = reply {
                ob.imported = Some(imported.clone());
            }
        } else if ob.executor_ask.is(request) {
            ob.executor_ask = Ask::default();
            if let Reply::Executor(executor::Reply::Status { status }) = reply {
                ob.executor = Some(status.clone());
            }
        } else if ob.installing.is(request) {
            match reply {
                Reply::Executor(executor::Reply::Status { status }) => {
                    ob.executor = Some(status.clone());
                    if status.state == executor::State::Unreachable {
                        ob.installing = Ask::default();
                        ob.error = Some(status.detail.clone().unwrap_or_else(|| {
                            language
                                .tr("Executor is installed, but it isn't answering.")
                                .into()
                        }));
                    } else {
                        self.install_executor();
                    }
                }
                Reply::Config(config::Reply::Changed { .. }) => {
                    ob.installing = Ask::default();
                    ob.settle(Step::Tools, "Executor holds your tools");
                    if ob.step == Step::Tools {
                        self.onboarding_go(Step::Project);
                    }
                }
                _ => ob.installing = Ask::default(),
            }
        } else if ob.adding.is(request) {
            ob.adding = Ask::default();
            if let Reply::Project { project } = reply {
                ob.project = Some(project.clone());
                ob.another_repo = false;
                // Threads work in a worktree beside the checkout unless the user says otherwise.
                ob.repo = rune::TextEdit::default();
                let choice = self
                    .git
                    .defaults
                    .entry(project.id.clone())
                    .or_insert(ftll_protocol::WorkspaceChoice::NewWorktree { base: None })
                    .clone();
                self.keep_workspace_choice(&choice);
            }
        } else if ob.machines_ask.is(request) {
            ob.machines_ask.id = None;
            if let Reply::Machines { machines } = reply {
                ob.online_machines = Some(
                    machines
                        .iter()
                        .filter(|m| m.status == machine::MachineStatus::Online)
                        .count(),
                );
                let ids: Vec<_> = machines.iter().map(|m| m.id.clone()).collect();
                match &ob.known_machines {
                    None => ob.known_machines = Some(ids),
                    Some(known) => {
                        if let Some(joined) = machines
                            .iter()
                            .find(|m| !known.contains(&m.id) && m.status == machine::MachineStatus::Online)
                        {
                            ob.pairing = None;
                            ob.show_machine_qr = false;
                            let text = format!("{} joined", joined.name);
                            ob.settle(Step::Machines, text);
                            ob.known_machines = Some(ids);
                        }
                    }
                }
            }
        } else if ob.pairing_ask.is(request) {
            ob.pairing_ask = Ask::default();
            if let Reply::Pairing { pairing } = reply {
                ob.pairing = Some(pairing.clone());
            }
        }
    }

    fn onboarding_failed(&mut self, request: &RequestId, error: &RpcError) {
        let ob = &mut self.onboarding;
        if ob.state.is(request) {
            ob.started = false;
        }
        let mut ours = false;
        for ask in [
            &mut ob.state,
            &mut ob.doctor,
            &mut ob.fixing,
            &mut ob.scanning,
            &mut ob.applying,
            &mut ob.executor_ask,
            &mut ob.installing,
            &mut ob.adding,
            &mut ob.pairing_ask,
            &mut ob.machines_ask,
        ] {
            if ask.is(request) {
                *ask = Ask::default();
                ours = true;
            }
        }
        if ours {
            ob.error = Some(sentence(&error.message));
        }
    }

    /// Watches for a joining machine while a pairing link is up. The live dither steps on the
    /// app's pacer ([`State::live`]). Idle, it asks for no frames.
    pub(crate) fn onboarding_poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.onboarding.now = now;
        if self.onboarding.open && self.onboarding.waiting_for_machine() {
            self.watch_machines();
        }
        if let Some(start) = self.onboarding.launch {
            let end = start + ftll_design::theme::brand::LAUNCH_SECONDS;
            if self.motion.reduced()
                || now >= end
                || !self.onboarding.open
                || self.machines.connect.is_some()
                || !tx.window_visible()
            {
                self.onboarding.launch = None;
            } else {
                tx.wake_at((now + 1. / 60.).min(end));
            }
            tx.animated();
            return true;
        }
        let visible = if self.onboarding.open {
            view::diagram(self).links()
        } else {
            &[]
        };
        let mut changed = false;
        self.onboarding.links.get_mut().retain_mut(|(link, mercury)| {
            if !visible.contains(link) {
                return false;
            }
            changed |= mercury.poll(true, tx);
            true
        });
        changed
    }
}

/// Keys on every step: ↵ the primary action, esc back, ⌘. skip, ⌘, Settings (later).
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    if !s.onboarding.open {
        return false;
    }
    if s.onboarding.launch.take().is_some()
        && !s.motion.reduced()
        && matches!(key.key, Key::Escape | Key::Enter)
    {
        return true;
    }
    if (s.onboarding.installing_service.is_some()
        || s.onboarding.applying.busy()
        || s.onboarding.installing.busy())
        && key.key == Key::Enter
        && !key.mods.cmd
        && !key.mods.shift
    {
        tx.minimize();
        return true;
    }
    if s.onboarding.linking.is_some() {
        return matches!(key.key, Key::Enter | Key::Escape);
    }
    if s.onboarding.tour.is_some() || s.onboarding.paired {
        match key.key {
            Key::Enter if !key.mods.cmd && !key.mods.shift => s.onboarding_continue(),
            Key::Escape => s.onboarding_back(),
            _ => return false,
        }
        return true;
    }
    // Fleet UI: the connect dialog's keys first while it is open.
    if s.machines_dialog() {
        return crate::machines::dialogs::on_key(s, key, tx);
    }
    if s.onboarding.connect()
        && let Some(crate::settings::accounts::Sheet::Manage { id, removing, .. }) =
            &s.settings.accounts.sheet
        && s.settings.accounts.account(id).is_some()
        && matches!(key.key, Key::Escape | Key::Enter)
    {
        if s.settings.accounts.saving.is_some() {
            return true;
        }
        if *removing {
            // Only the explicit Remove button confirms deletion.
            if key.key == Key::Escape {
                s.ask_remove_account(false);
            }
        } else if key.key == Key::Enter {
            s.submit_account_sheet();
        } else {
            s.close_account_sheet();
        }
        return true;
    }
    // Connect an account: ↵ opens a sign-in's page here, esc leaves the sign-in first.
    if s.onboarding.connect()
        && let Some(flow) = &s.settings.providers.sign_in
    {
        match &key.key {
            Key::Enter if !key.mods.shift && !key.mods.cmd => {
                let page = matches!(&flow.step, crate::settings::providers::Step::Waiting(sign_in) if !sign_in.paste && !sign_in.url.is_empty())
                    && crate::settings::providers::is_local(s, flow);
                if page {
                    s.open_sign_in_page(tx);
                }
                return true;
            }
            Key::Escape => {
                s.close_sign_in();
                return true;
            }
            _ => {}
        }
    }
    // Roles (O2): the connect step, in setup's frame: esc backs out of an ask, then the step;
    // ↵ asks again after a refusal, else connects with the link.
    if let Some(connect) = &s.machines.connect {
        if connect.busy.is_some() && connect.asking.is_none() {
            // A submitted single-use link can't be recalled.
            return matches!(key.key, Key::Escape | Key::Enter);
        }
        let failed = connect.asking.as_ref().map(|a| a.failed.is_some());
        match &key.key {
            Key::Escape => match failed {
                Some(_) => s.stop_asking(),
                None => s.close_connect(),
            },
            Key::Enter if !key.mods.shift && !key.mods.cmd => match failed {
                Some(true) => s.ask_again(),
                Some(false) => {}
                None => s.connect(),
            },
            _ => return false,
        }
        return true;
    }
    if matches!(&key.key, Key::Text(text) if text == "+")
        && !key.mods.cmd
        && !key.mods.ctrl
        && !key.mods.alt
        && view::can_add_account(s)
    {
        s.onboarding.more_accounts = true;
        return true;
    }
    // Roles (O2): the welcome's keys pick what this Mac is for.
    if s.onboarding.step == Step::Welcome && !key.mods.cmd {
        let other = match s.role_pick() {
            MacRole::Client => MacRole::Commander,
            MacRole::Commander => MacRole::Client,
        };
        let role = match &key.key {
            Key::Up | Key::Down => Some(other),
            Key::Text(text) if text == "1" => Some(MacRole::Client),
            Key::Text(text) if text == "2" => Some(MacRole::Commander),
            _ => None,
        };
        if let Some(role) = role {
            s.pick_role(role);
            return true;
        }
    }
    if s.onboarding.step == Step::Agent
        && s.onboarding.running()
        && key.key == Key::Enter
        && !key.mods.shift
        && !key.mods.cmd
    {
        s.background_agent_check(tx);
        return true;
    }
    if s.onboarding.step == Step::Machines
        && key.mods.cmd
        && (key.key == Key::Command('c') || matches!(&key.key, Key::Text(c) if c == "c"))
        && s.onboarding.active_invitation().is_some()
    {
        s.copy_machine_command(tx);
        return true;
    }
    // Repos, not folders (G1): ↵ on the project step adds a typed address before it continues.
    let typed =
        s.onboarding.step == Step::Project && (s.onboarding.another_repo || chosen_project(s).is_none());
    match &key.key {
        Key::Enter if !key.mods.shift && !key.mods.cmd && typed => s.onboarding_repo(),
        Key::Enter if !key.mods.shift && !key.mods.cmd => s.onboarding_continue(),
        Key::Escape => s.onboarding_back(),
        Key::Command('.') if key.mods.cmd => s.onboarding_skip(),
        Key::Text(text) if text == "." && key.mods.cmd => s.onboarding_skip(),
        _ => return false,
    }
    true
}

/// What the account step settled: the providers with an account, or none yet.
fn connected_fact(s: &State) -> String {
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for a in list {
        let name = crate::settings::accounts::provider_name(s, &a.integration);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "No account yet".into(),
        [one] => format!("{one} is connected"),
        [first, second] => format!("{first} and {second} are connected"),
        [first, rest @ ..] => format!("{first} and {} more are connected", rest.len()),
    }
}

/// Whether Executor runs and serves.
pub fn executor_running(status: Option<&executor::Status>) -> bool {
    status.is_some_and(|s| s.mode != Mode::Off && s.state == executor::State::Running)
}

/// `n things`, singular for one.
pub fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

#[cfg(test)]
mod tests;
