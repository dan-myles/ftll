//! Onboarding's steps and states for snapshots (`--scene ob-…`). Each builds its state the way the
//! commander's answers would, so the views draw what a real run draws.

use ftll_client::Connection;
use ftll_design::theme::onboarding::EXAMPLE_CONSTRUCT as MACHINE;
use ftll_protocol::executor::{self, Mode};
use ftll_protocol::link::Role;
use ftll_protocol::machine::Pairing;
use ftll_protocol::setup::{
    Check, Fact, Fix, Found, FoundSecret, Imported, Report, Scan, Source, Step, Verdict,
};
use ftll_protocol::{MachineId, Project, ProjectId, RequestId};

use super::{Ask, Tools};
use crate::app::State;

pub const SCENES: &[crate::scenes::Scene] = &[
    ("ob-launch", launch),
    ("ob-connect-link", connect_link),
    ("ob-connect-busy", connect_busy),
    ("ob-connecting", connecting),
    ("ob-paired", paired),
    ("ob-tour-commander", tour_commander),
    ("ob-tour-setup", tour_setup),
    ("ob-tour-direct", tour_direct),
    ("ob-tour-swarm", tour_swarm),
    ("ob-tour-chief", tour_chief),
    ("ob-tour-routing", tour_routing),
    ("ob-tour-builds", tour_builds),
    ("ob-tour-issues", tour_issues),
    ("ob-tour-devices", tour_devices),
    ("ob-tour-scenes", tour_scenes),
    ("ob-tour-review", tour_review),
    ("ob-tour-autopilot", tour_autopilot),
    ("ob-tour-dreams", tour_dreams),
    ("ob-tour-sharing", tour_sharing),
    ("ob-tour-brief", tour_brief),
    ("ob-accounts-browser", accounts_browser),
    ("ob-accounts-chatgpt", accounts_chatgpt),
    ("ob-accounts-choose", accounts_choose),
    ("ob-accounts-more", accounts_more),
    ("ob-done-free", done_free),
    ("ob-done-one", done_one),
    ("ob-done-both", done_both),
    ("ob-machines-joined", machines_joined),
    ("ob-welcome", welcome),
    // Roles (O2)
    ("ob-welcome-commander", welcome_commander),
    ("ob-welcome-starting", welcome_starting),
    ("ob-connect", connect),
    ("ob-connect-asking", connect_asking),
    ("ob-connect-refused", connect_refused),
    ("ob-commander", commander),
    ("ob-commander-join", commander_join),
    ("ob-agent-checking", agent_checking),
    ("ob-agent", agent_ready),
    ("ob-agent-failed", agent_failed),
    ("ob-agent-restart", agent_restart),
    ("ob-agent-missing", agent_missing),
    ("ob-agent-fixing", agent_fixing),
    ("ob-accounts", accounts),
    ("ob-accounts-key", accounts_key),
    ("ob-import", import),
    ("ob-import-copying", import_copying),
    ("ob-import-done", import_done),
    ("ob-import-empty", import_empty),
    ("ob-tools", tools),
    ("ob-tools-installing", tools_installing),
    ("ob-project", project),
    ("ob-project-chosen", project_chosen),
    ("ob-machines", machines),
    ("ob-machines-pairing", machines_pairing),
    ("ob-done", done),
    ("ob-done-login", done_login),
    ("ob-done-installing", done_installing),
];

fn base(s: &mut State, step: Step, settled: &[(Step, &str)]) {
    // Scenes read the time from this clock, never the wall clock (tests/it/design.rs checks).
    s.sidebar.clock = Some(crate::scenes::SCENE_EPOCH);
    s.appearance.look = crate::APP_LOOK;
    s.store.connection = Connection::Connected {
        machine: MachineId(MACHINE.into()),
    };
    let ob = &mut s.onboarding;
    ob.open = true;
    ob.step = step;
    ob.facts = settled
        .iter()
        .map(|(step, text)| Fact {
            step: *step,
            text: (*text).into(),
        })
        .collect();
}

fn busy(id: &str) -> Ask {
    Ask {
        id: Some(RequestId::from(id)),
        since: -7.0,
    }
}

const COMMANDER: (Step, &str) = (Step::Commander, "Iris runs your construct");
const AGENT: (Step, &str) = (Step::Agent, "OpenCode 2.4.6 is ready");
const IMPORT: (Step, &str) = (Step::Import, "Brought 7 items from Iris");
const TOOLS: (Step, &str) = (Step::Tools, "Executor holds your tools");
const PROJECT: (Step, &str) = (Step::Project, "ftll is the first project");

/// Roles (O2): a first launch, linked to nothing, the client highlighted.
pub fn welcome(s: &mut State) {
    base(s, Step::Welcome, &[]);
    s.store.connection = Connection::default();
}

/// The welcome on a Mac already linked to its own commander: setup run again, or resumed.
pub fn welcome_here(s: &mut State) {
    base(s, Step::Welcome, &[]);
}

pub fn welcome_commander(s: &mut State) {
    welcome(s);
    s.onboarding.pick = Some(ftll_client::role::Role::Commander);
}

/// "Connect to my construct": two Constructs on this network.
pub fn connect(s: &mut State) {
    welcome(s);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::Quiet));
    s.open_connect();
    for (seed, name, addr, ms) in [
        (3, MACHINE, "192.168.1.20:7421", 4),
        (9, "orbit", "192.168.1.31:7421", 11),
    ] {
        let mut n = ftll_client::Nearby::sample(seed, name, "macos", addr.parse().unwrap());
        n.discovery_time = Some(std::time::Duration::from_millis(ms));
        s.nearby_seen(ftll_client::Seen::Found(n));
    }
}

/// Asked `Iris`: the words to compare there, and the wait.
pub fn connect_asking(s: &mut State) {
    connect(s);
    s.ask_nearby(0);
    s.asked_phrase(1, "harbor velvet orbit cinder maple quartz".into());
    // Asked 42 s before the snapshot's clock starts.
    if let Some(asking) = s.machines.connect.as_mut().and_then(|c| c.asking.as_mut()) {
        asking.since = -42.0;
    }
}

/// `Iris` refused this Mac: what happened, and Ask again.
pub fn connect_refused(s: &mut State) {
    connect_asking(s);
    s.joined(1, Err("The construct denied this device.".into()));
}

pub fn welcome_starting(s: &mut State) {
    welcome_commander(s);
    s.store.connection = Connection::Connected {
        machine: MachineId(MACHINE.into()),
    };
    s.onboarding.started = true;
    s.onboarding.state = busy("state");
}

pub fn commander(s: &mut State) {
    base(s, Step::Commander, &[]);
}

pub fn commander_join(s: &mut State) {
    base(s, Step::Commander, &[]);
    s.onboarding.join = true;
}

pub fn agent_checking(s: &mut State) {
    base(s, Step::Agent, &[COMMANDER]);
    s.onboarding.doctor = busy("doctor");
}

fn report(ok: bool) -> Report {
    let mut checks = vec![
        Check {
            id: "opencode".into(),
            verdict: Verdict::Ok,
            sentence: "OpenCode 2.4.6 is installed (/opt/homebrew/bin/opencode).".into(),
            next: None,
            fix: None,
        },
        Check {
            id: "server".into(),
            verdict: Verdict::Ok,
            sentence: "OpenCode 2.4.6 answers on Iris, with its own password.".into(),
            next: None,
            fix: None,
        },
        Check {
            id: "models".into(),
            verdict: Verdict::Note,
            sentence: "No provider is signed in, so new threads use the free opencode/big-pickle.".into(),
            next: Some("Sign in to one any time with `opencode auth login`.".into()),
            fix: None,
        },
        Check {
            id: "data".into(),
            verdict: Verdict::Ok,
            sentence: "Threads and their history are kept in ~/.ftll/satellite.".into(),
            next: None,
            fix: None,
        },
    ];
    if !ok {
        // An incompatible server cannot answer the model query.
        checks.remove(2);
        checks[1] = Check {
            id: "server".into(),
            verdict: Verdict::Fail,
            sentence: "OpenCode could not start on Iris.".into(),
            next: Some("It starts once OpenCode is installed.".into()),
            fix: None,
        };
        checks[0] = Check {
            id: "opencode".into(),
            verdict: Verdict::Fail,
            sentence: "OpenCode 2.3.1 is installed (/opt/homebrew/bin/opencode), and FTLL needs 2.4.6."
                .into(),
            next: Some("Install OpenCode 2.4.6.".into()),
            fix: Some(Fix::InstallOpenCode),
        };
    }
    Report {
        machine: MachineId(MACHINE.into()),
        checks,
        harness: ok.then(|| "OpenCode 2.4.6".into()),
    }
}

/// The setup check returns through the same request as a live report.
pub(crate) fn agent_checked() -> ftll_client::Update {
    ftll_client::Update::Replied {
        request: "doctor".into(),
        reply: ftll_protocol::Reply::Setup(ftll_protocol::setup::Reply::Report { report: report(true) }),
    }
}

pub fn agent_ready(s: &mut State) {
    base(s, Step::Agent, &[COMMANDER]);
    s.onboarding.report = Some(report(true));
}

pub fn agent_restart(s: &mut State) {
    base(s, Step::Agent, &[COMMANDER]);
    let mut report = report(true);
    report.harness = None;
    report.checks[1] = Check {
        id: "server".into(),
        verdict: Verdict::Fail,
        sentence: "OpenCode’s server isn’t answering.".into(),
        next: Some("Start it again.".into()),
        fix: Some(Fix::RestartOpenCode),
    };
    s.onboarding.report = Some(report);
}

pub fn agent_failed(s: &mut State) {
    agent_restart(s);
    let check = &mut s.onboarding.report.as_mut().unwrap().checks[1];
    check.sentence = "OpenCode · connection timed out".into();
    check.next = None;
    check.fix = None;
}

/// A Mac with no OpenCode at all: `ftll up` runs without it, and the check says so.
pub fn agent_missing(s: &mut State) {
    base(s, Step::Agent, &[COMMANDER]);
    s.onboarding.report = Some(Report {
        machine: MachineId(MACHINE.into()),
        checks: vec![
            Check {
                id: "opencode".into(),
                verdict: Verdict::Fail,
                sentence: "OpenCode isn't installed: there is no opencode.".into(),
                next: Some("Install OpenCode 2.4.6.".into()),
                fix: Some(Fix::InstallOpenCode),
            },
            Check {
                id: "server".into(),
                verdict: Verdict::Fail,
                sentence: "OpenCode isn't running on Iris: it didn't start (opencode: no such file).".into(),
                next: Some("It starts once OpenCode is installed.".into()),
                fix: None,
            },
            Check {
                id: "data".into(),
                verdict: Verdict::Ok,
                sentence: "Threads and their history are kept in ~/.ftll/satellite.".into(),
                next: None,
                fix: None,
            },
        ],
        harness: None,
    });
}

pub fn agent_fixing(s: &mut State) {
    agent_missing(s);
    s.onboarding.fix = Some(Fix::InstallOpenCode);
    s.onboarding.fixing = busy("fix");
}

fn scan() -> Scan {
    let found = |source, item: &str, from: &str, detail: &str, secrets: Vec<FoundSecret>| Found {
        source,
        item: item.into(),
        from: from.into(),
        detail: detail.into(),
        secrets,
    };
    Scan {
        machine: MACHINE.into(),
        found: vec![
            found(
                Source::Claude,
                "mcp:github",
                "~/.claude.json",
                "local: npx -y @modelcontextprotocol/server-github",
                vec![FoundSecret {
                    name: "GITHUB_TOKEN".into(),
                    what: "env GITHUB_TOKEN of mcp:github".into(),
                    has_value: true,
                }],
            ),
            found(
                Source::Claude,
                "skill:review",
                "~/.claude/skills/review",
                "3 files, 12 KB",
                vec![],
            ),
            found(
                Source::Claude,
                "skill:release-notes",
                "~/.claude/skills/release-notes",
                "1 file, 4 KB",
                vec![],
            ),
            found(
                Source::Claude,
                "rule:claude-md",
                "~/.claude/CLAUDE.md",
                "38 lines of house rules",
                vec![],
            ),
            found(
                Source::OpenCode,
                "mcp:linear",
                "~/.config/opencode/opencode.json",
                "remote: https://mcp.linear.app/sse",
                vec![],
            ),
            found(
                Source::OpenCode,
                "agent:reviewer",
                "~/.config/opencode/agent/reviewer.md",
                "subagent, read-only tools",
                vec![],
            ),
            found(
                Source::Codex,
                "rule:codex-agents-md",
                "~/.codex/AGENTS.md",
                "12 lines",
                vec![],
            ),
        ],
        notes: vec![],
    }
}

pub fn import(s: &mut State) {
    base(s, Step::Import, &[COMMANDER, AGENT]);
    let scan = scan();
    s.onboarding.kept = scan.found.iter().map(|f| f.item.clone()).collect();
    s.onboarding.kept.remove("rule:codex-agents-md");
    s.onboarding.scan = Some(scan);
}

pub fn import_copying(s: &mut State) {
    import(s);
    s.onboarding.applying = busy("apply");
}

pub fn import_done(s: &mut State) {
    import(s);
    s.onboarding.imported = Some(Imported {
        loadout: "imported".into(),
        items: s.onboarding.kept.iter().cloned().collect(),
        stored: vec!["GITHUB_TOKEN".into()],
        unset: vec![],
    });
}

pub fn import_empty(s: &mut State) {
    base(s, Step::Import, &[COMMANDER, AGENT]);
    s.onboarding.scan = Some(Scan {
        machine: MACHINE.into(),
        ..Scan::default()
    });
}

fn status(mode: Mode, state: executor::State) -> executor::Status {
    executor::Status {
        mode,
        state,
        url: None,
        version: None,
        pinned: executor::PINNED.into(),
        detail: None,
        next: None,
    }
}

pub fn tools(s: &mut State) {
    base(s, Step::Tools, &[COMMANDER, AGENT, IMPORT]);
    s.onboarding.executor = Some(status(Mode::Off, executor::State::Off));
    s.onboarding.tools = Tools::Executor;
}

pub fn tools_installing(s: &mut State) {
    tools(s);
    s.onboarding.executor = Some(status(Mode::Managed, executor::State::NotInstalled));
    s.onboarding.installing = busy("install");
}

fn ftll_project() -> Project {
    Project {
        id: ProjectId::from("p-ftll"),
        name: "ftll".into(),
        path: "/Volumes/Development/personal/ftll".into(),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: Some(true),
        remote: Some("https://github.com/dan-myles/ftll.git".into()),
        repo: ftll_protocol::repos::RepoKey::parse("github.com/dan-myles/ftll"),
    }
}

pub fn project(s: &mut State) {
    base(s, Step::Project, &[COMMANDER, AGENT, IMPORT, TOOLS]);
}

pub fn project_chosen(s: &mut State) {
    project(s);
    let p = ftll_project();
    s.git.defaults.insert(
        p.id.clone(),
        ftll_protocol::WorkspaceChoice::NewWorktree { base: None },
    );
    s.onboarding.project = Some(p);
}

/// Dogfood follow-ups (F3): who can reach the commander, as it said.
fn reach(s: &mut State, reach: ftll_protocol::machine::Reach) {
    s.machines.reach.network = Some(ftll_protocol::machine::Network {
        reach: Some(reach),
        ..Default::default()
    });
}

/// "Add another machine" while only this Mac reaches the commander: what to turn on, no link.
pub fn machines(s: &mut State) {
    base(s, Step::Machines, &[COMMANDER, AGENT, IMPORT, TOOLS, PROJECT]);
    s.onboarding.project = Some(ftll_project());
    reach(s, ftll_protocol::machine::Reach::ThisMachine);
}

/// The LAN reaches it: a link can be made.
pub fn machines_lan(s: &mut State) {
    machines(s);
    reach(s, ftll_protocol::machine::Reach::Lan);
}

pub fn machines_pairing(s: &mut State) {
    machines_lan(s);
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
        + 14 * 60_000
        + 32_000;
    s.onboarding.online_machines = Some(1);
    s.onboarding.pairing = Some(Pairing {
        link: "ftll://3mh7q2xbd5cfi6yzkt4wdkq6n4zqvzc2xdpr2sbqjfjcfsxj6tfa?relay=commander&addr=192.168.1.20%3A7421#k2vb7qz5y3xjw4hcm6tdl4a2pe".into(),
        role: Role::Satellite,
        scopes: vec![],
        expires,
        fingerprint: String::new(),
        warning: None,
    });
}

pub fn done(s: &mut State) {
    base(
        s,
        Step::Done,
        &[
            COMMANDER,
            AGENT,
            IMPORT,
            TOOLS,
            PROJECT,
            (Step::Machines, "Only Iris, for now"),
        ],
    );
    s.onboarding.project = Some(ftll_project());
}

/// Connect an account (BYOK, K1): nothing connected yet, signing in offered first.
pub fn accounts(s: &mut State) {
    base(s, Step::Accounts, &[COMMANDER, AGENT]);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    s.add_account(crate::settings::accounts::Path::SignIn, None);
    s.settings.accounts.list = Some(Vec::new());
    s.settings.providers.catalog = Some(crate::settings::scenes::catalog());
}

/// Dogfood follow-ups (F3): the first account, an endpoint, made its first model the default,
/// and the step says so.
pub fn accounts_first_model(s: &mut State) {
    accounts(s);
    let mut gateway = crate::settings::scenes::account(
        "acc_gateway",
        "gateway",
        "gateway",
        ftll_protocol::credential::Kind::Endpoint,
    );
    gateway.endpoint = Some(ftll_protocol::credential::Endpoint {
        id: "gateway".into(),
        name: "Company gateway".into(),
        base_url: "https://gateway.example.com/v1".into(),
        models: vec![ftll_protocol::credential::EndpointModel {
            id: "claude-haiku-5-5".into(),
            name: String::new(),
        }],
    });
    gateway.machines.truncate(1);
    s.settings.accounts.list = Some(vec![gateway]);
    s.settings.first_model = crate::settings::first_model::FirstModel::Set {
        model: "gateway/claude-haiku-5-5".into(),
    };
}

/// One account connected, and a key being pasted for another provider.
pub fn accounts_key(s: &mut State) {
    accounts(s);
    let mut list = crate::settings::scenes::accounts_list();
    list.truncate(1);
    s.settings.accounts.list = Some(list);
    s.account_path(crate::settings::accounts::Path::Key);
    s.pick_account_provider(Some("openai"));
    s.settings.accounts.key = rune::TextEdit::new("sk-proj-scene-not-a-real-key".to_owned()).secure();
}

/// Roles (O2): Done on a commander, with "Start FTLL when you log in".
pub fn done_login(s: &mut State) {
    done(s);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::Quiet));
}

pub fn done_installing(s: &mut State) {
    done_login(s);
    s.onboarding.installing_service = Some(-2.0);
}

pub fn launch(s: &mut State) {
    welcome(s);
    s.first_launch();
}

/// A cold launch, both role choices, then a nearby machine joining. The
/// connection confirms the join separately from the pairing receipt.
pub fn first_run(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_client::{Seen, Update, role::Role};
    launch(s);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::Quiet));
    s.motion.play(Feed::new(vec![
        (2.3, Step::Act(|s| s.pick_role(Role::Commander))),
        (3.0, Step::Act(|s| s.pick_role(Role::Client))),
        (3.7, Step::Act(State::onboarding_continue)),
        (4.4, Step::Act(crate::machines::scenes::found)),
        (
            4.8,
            Step::Act(|s| {
                let mut known = s.machines.connect.as_ref().unwrap().nearby[1].clone();
                known.discovery_time = Some(std::time::Duration::from_millis(18));
                s.nearby_seen(Seen::Found(known));
            }),
        ),
        (
            5.1,
            Step::Act(|s| {
                if let Some(first) = s.machines.connect.as_ref().and_then(|c| c.nearby.first()) {
                    s.nearby_seen(Seen::Gone(first.id));
                }
            }),
        ),
        (5.8, Step::Act(|s| s.ask_nearby(0))),
        (
            6.5,
            Step::Act(|s| s.asked_phrase(1, "copper lantern orbit velvet harbor quiet".into())),
        ),
        (7.3, Step::Act(|s| s.joined(1, Ok("forge".into())))),
        (
            7.9,
            Step::update(Update::Connected {
                machine: "forge".into(),
                log: "log-forge".into(),
            }),
        ),
    ]));
}

/// A refusal retires all six words. A retry gets a new phrase, then
/// the user cancels the request and pastes a link over the nearby list.
pub fn pairing_retry(s: &mut State) {
    use crate::motion::{Feed, Step};
    connect_asking(s);
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::Act(|s| s.joined(1, Err("The construct denied this device.".into()))),
        ),
        (1.1, Step::Act(State::ask_again)),
        (
            1.8,
            Step::Act(|s| s.asked_phrase(2, "copper lantern ocean hazel raven rose".into())),
        ),
        (2.5, Step::Act(State::stop_asking)),
        (
            3.2,
            Step::Act(|s| {
                s.machines.connect.as_mut().unwrap().link =
                    rune::TextEdit::new("ftll://pair/example").secure();
            }),
        ),
        (
            3.9,
            Step::Act(|s| s.machines.connect.as_mut().unwrap().link = rune::TextEdit::default().secure()),
        ),
    ]));
}

/// The same Next and Back actions as the buttons, through every enabled page.
pub fn tour(s: &mut State) {
    use crate::motion::{Feed, Step};
    paired(s);
    let mut pages = vec![(0.3, Step::Act(State::onboarding_continue))];
    pages.push((1.0, Step::Act(State::onboarding_back)));
    for i in 0..super::TOUR.len() {
        pages.push((1.7 + i as f64 * 0.7, Step::Act(State::onboarding_continue)));
    }
    s.motion.play(Feed::new(pages));
}

pub fn connect_link(s: &mut State) {
    connect(s);
    s.machines.connect.as_mut().unwrap().link = rune::TextEdit::new("ftll://pair/example").secure();
}

pub fn connect_busy(s: &mut State) {
    connect_link(s);
    s.machines.connect.as_mut().unwrap().busy = Some(1);
}

pub fn connecting(s: &mut State) {
    welcome(s);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
        MACHINE.into(),
    )));
    s.onboarding.linking = Some(MACHINE.into());
}

pub fn paired(s: &mut State) {
    base(s, Step::Welcome, &[]);
    s.onboarding.paired = true;
}

macro_rules! tour_scene {
    ($scene:ident, $page:ident) => {
        pub fn $scene(s: &mut State) {
            paired(s);
            s.onboarding.tour = Some(super::Tour::$page);
        }
    };
}

tour_scene!(tour_commander, Commander);
tour_scene!(tour_setup, Setup);
tour_scene!(tour_direct, Direct);
tour_scene!(tour_swarm, Swarm);
tour_scene!(tour_chief, Chief);
tour_scene!(tour_routing, Routing);
tour_scene!(tour_builds, Builds);
tour_scene!(tour_issues, Issues);
tour_scene!(tour_devices, Devices);
tour_scene!(tour_scenes, Scenes);
tour_scene!(tour_review, Review);
tour_scene!(tour_autopilot, Autopilot);
tour_scene!(tour_dreams, Dreams);
tour_scene!(tour_sharing, Sharing);
tour_scene!(tour_brief, Brief);

pub fn accounts_browser(s: &mut State) {
    crate::settings::scenes::accounts_signing_in(s);
    base(s, Step::Accounts, &[COMMANDER, AGENT]);
    s.settings.accounts.list = Some(Vec::new());
}

pub fn machines_joined(s: &mut State) {
    // The user has requested a fresh invitation for the next machine.
    machines_pairing(s);
    s.onboarding.online_machines = Some(2);
    s.onboarding.settle(Step::Machines, "forge joined");
}

fn subscription(id: &str, integration: &str, label: &str) -> ftll_protocol::credential::Account {
    let mut a =
        crate::settings::scenes::account(id, integration, label, ftll_protocol::credential::Kind::Oauth);
    a.machines
        .retain(|m| m.applied == ftll_protocol::credential::Applied::Applied);
    a
}

pub fn accounts_choose(s: &mut State) {
    accounts(s);
    s.settings.accounts.list = Some(vec![
        subscription("work", "openai", "Work"),
        subscription("personal", "openai", "Personal"),
    ]);
}

pub fn accounts_more(s: &mut State) {
    accounts_choose(s);
    s.onboarding.more_accounts = true;
}

pub fn accounts_chatgpt(s: &mut State) {
    accounts(s);
    browser_wait(s);
}

fn browser_wait(s: &mut State) {
    use crate::settings::providers::{Flow, Step as Phase};
    s.settings.providers.sign_in = Some(Flow {
        provider: "openai".into(),
        name: "OpenAI".into(),
        machine: None,
        request: None,
        open_failed: false,
        code: Default::default(),
        start: Some(ftll_protocol::credential::Command::SignIn {
            integration: "openai".into(),
            method: "browser".into(),
            machine: None,
            answers: Default::default(),
            label: Some("Work".into()),
            scope: ftll_protocol::credential::Scope::All,
            account: None,
        }),
        step: Phase::Waiting(ftll_protocol::provider::SignIn {
            machine: MACHINE.into(),
            provider: "openai".into(),
            attempt: "fixture".into(),
            url: "https://example.invalid/sign-in".into(),
            instructions: String::new(),
            code: None,
            paste: false,
            expires_at: 0,
        }),
    });
}

pub fn done_free(s: &mut State) {
    accounts(s);
    s.onboarding.step = Step::Done;
}

pub fn done_one(s: &mut State) {
    done_free(s);
    s.settings.accounts.list = Some(vec![subscription("work", "openai", "Work")]);
}

pub fn done_both(s: &mut State) {
    done_free(s);
    s.settings.accounts.list = Some(vec![
        subscription("claude", "anthropic", "Personal"),
        subscription("work", "openai", "Work"),
    ]);
}

/// A browser sign-in returns to the saved list. A second subscription
/// arrives as setup finishes. No login service runs in this scene.
pub fn subscriptions(s: &mut State) {
    use crate::motion::{Feed, Step as Beat};
    accounts(s);
    // The Construct has already answered the initial project list. Its
    // account poll should stop as soon as setup leaves this page.
    s.store.shell.seq = Some(ftll_protocol::Seq(1));
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.motion.play(Feed::new(vec![
        (0.4, Beat::Act(browser_wait)),
        (
            1.1,
            Beat::Act(|s| {
                s.settings.providers.sign_in = None;
                s.settings.accounts.list = Some(vec![subscription("work", "openai", "Work")]);
            }),
        ),
        (1.8, Beat::Act(|s| s.onboarding.more_accounts = true)),
        (2.5, Beat::Act(|s| s.onboarding.more_accounts = false)),
        (
            3.2,
            Beat::Act(|s| {
                s.onboarding.step = Step::Done;
                s.list_accounts();
            }),
        ),
        (
            3.9,
            Beat::Answer(|s| {
                Some(ftll_client::Update::Replied {
                    request: s.settings.accounts.loading.clone()?,
                    reply: ftll_protocol::Reply::Account(ftll_protocol::credential::Reply::Accounts {
                        accounts: vec![
                            subscription("claude", "anthropic", "Personal"),
                            subscription("work", "openai", "Work"),
                        ],
                    }),
                })
            }),
        ),
    ]));
}

/// Running work gives way to its receipt. The network switch moves only
/// after the local Construct confirms the change. No service runs here.
pub fn local_setup(s: &mut State) {
    use crate::motion::{Feed, Step as Beat};
    use ftll_protocol::machine::{Network, Reach};

    fn network(s: &State) -> Option<ftll_client::Update> {
        let (request, choice) = s.machines.reach.setting.as_ref()?;
        Some(ftll_client::Update::Replied {
            request: request.clone(),
            reply: ftll_protocol::Reply::Network {
                network: Network {
                    reach: Some(*choice),
                    ..Default::default()
                },
            },
        })
    }

    welcome_starting(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Beat::update(ftll_client::Update::Replied {
                request: "state".into(),
                reply: ftll_protocol::Reply::Setup(ftll_protocol::setup::Reply::Progress {
                    progress: Default::default(),
                }),
            }),
        ),
        (
            0.7,
            Beat::Answer(|s| {
                Some(ftll_client::Update::Replied {
                    request: s.onboarding.doctor.id.clone()?,
                    reply: ftll_protocol::Reply::Setup(ftll_protocol::setup::Reply::Report {
                        report: report(false),
                    }),
                })
            }),
        ),
        (1.1, Beat::Act(agent_fixing)),
        (
            1.7,
            Beat::update(ftll_client::Update::Replied {
                request: "fix".into(),
                reply: ftll_protocol::Reply::Setup(ftll_protocol::setup::Reply::Report {
                    report: report(true),
                }),
            }),
        ),
        (2.3, Beat::Act(|s| s.onboarding.show_checks = true)),
        (3.55, Beat::Act(|s| s.onboarding.show_checks = false)),
        (4.15, Beat::Act(import)),
        (4.75, Beat::Act(|s| s.keep_all(false))),
        (5.35, Beat::Act(|s| s.keep_all(true))),
        (5.95, Beat::Act(|s| s.toggle_kept("rule:codex-agents-md"))),
        (6.55, Beat::Act(import_copying)),
        (
            7.15,
            Beat::Act(|s| {
                s.onboarding.applying = Ask::default();
                import_done(s);
            }),
        ),
        (7.75, Beat::Act(tools)),
        (8.35, Beat::Act(|s| s.choose_tools(Tools::PerMachine))),
        (9.6, Beat::Act(|s| s.choose_tools(Tools::Executor))),
        (10.2, Beat::Act(tools_installing)),
        (
            10.8,
            Beat::Act(|s| {
                s.onboarding.installing = Ask::default();
                project(s);
            }),
        ),
        (11.4, Beat::Act(project_chosen)),
        (12.0, Beat::Act(machines)),
        (12.6, Beat::Act(|s| s.set_reach(Reach::Lan))),
        (12.9, Beat::Answer(network)),
        (13.5, Beat::Act(|s| s.set_reach(Reach::ThisMachine))),
        (13.8, Beat::Answer(network)),
        (14.4, Beat::Act(|s| s.set_reach(Reach::Lan))),
        (14.7, Beat::Answer(network)),
        (15.3, Beat::Act(machines_pairing)),
        (15.9, Beat::Act(|s| s.onboarding.show_machine_qr = true)),
        (17.15, Beat::Act(|s| s.onboarding.show_machine_qr = false)),
        (
            17.75,
            Beat::Act(|s| {
                s.onboarding.pairing = None;
                s.onboarding.online_machines = Some(2);
                s.onboarding.settle(Step::Machines, "forge joined");
            }),
        ),
        (18.35, Beat::Act(done_login)),
        (18.95, Beat::Act(|s| s.onboarding.login = Some(false))),
        (20.2, Beat::Act(|s| s.onboarding.login = Some(true))),
        (20.8, Beat::Act(done_installing)),
        (21.4, Beat::Act(|s| s.kept_running(Ok(())))),
    ]));
}
