//! The Settings screen's scenes: every page, against a fleet of three machines and two projects,
//! with the commander's values set at each level; the providers on this Mac as a scripted
//! machine answers; each step of a sign-in; and the MCP catalog.

use ftll_protocol::catalog::Exposed;
use ftll_protocol::config::{Catalogued, McpServer, Rev, Transport};
use ftll_protocol::credential::{self, AccountId, Applied, Kind, OnMachine};
use ftll_protocol::provider::{
    Account, Catalog, Method, MethodKind, MethodOption, MethodQuestion, Model, Provider, Server, SignIn,
};
use ftll_protocol::settings::{Level, Page, Values};
use rune::TextEdit;
use serde_json::json;

use super::accounts::Path;
use super::providers::{Flow, Step};
use crate::app::State;
use crate::scenes::SCENE_EPOCH;

fn values() -> Values {
    let mut values = Values::default();
    values.put(
        "models.default",
        Level::Global,
        Some("opencode/big-pickle".into()),
    );
    values.put(
        "models.default",
        Level::Project {
            project: "p-site".into(),
        },
        Some("anthropic/claude-sonnet-4-5".into()),
    );
    values.put(
        "git.branch_prefix",
        Level::Machine {
            machine: "studio".into(),
        },
        Some("studio/".into()),
    );
    values.put("providers.disabled", Level::Global, Some(json!(["xai"])));
    values.put(
        "models.custom",
        Level::Global,
        Some(json!([{"provider": "opencode", "id": "big-pickle-long", "name": "Big Pickle, long context"}])),
    );
    values.put("threads.settle_days", Level::Global, Some(json!(14)));
    values.rev = 6;
    values
}

fn model(id: &str, name: &str, context: u64, free: bool) -> Model {
    Model {
        id: id.into(),
        name: name.into(),
        context: Some(context),
        status: None,
        free,
    }
}

fn oauth(label: &str) -> Vec<Method> {
    vec![Method {
        id: Some("device".into()),
        kind: MethodKind::Oauth,
        label: label.into(),
        startable: true,
        env: Vec::new(),
        questions: Vec::new(),
    }]
}

/// GitHub Copilot's sign-in, which asks where the account lives first.
fn copilot() -> Vec<Method> {
    vec![Method {
        questions: vec![
            MethodQuestion {
                key: "deploymentType".into(),
                title: "Account".into(),
                required: true,
                options: vec![
                    MethodOption {
                        value: "github.com".into(),
                        label: "GitHub.com".into(),
                    },
                    MethodOption {
                        value: "enterprise".into(),
                        label: "GitHub Enterprise".into(),
                    },
                ],
                placeholder: String::new(),
                default: Some("github.com".into()),
                when: None,
            },
            MethodQuestion {
                key: "enterpriseUrl".into(),
                title: "Enterprise address".into(),
                required: true,
                options: Vec::new(),
                placeholder: "company.ghe.com".into(),
                default: None,
                when: Some(("deploymentType".into(), "enterprise".into())),
            },
        ],
        ..oauth("Sign in with GitHub")[0].clone()
    }]
}

pub(crate) fn catalog() -> Catalog {
    let plain = |id: &str, name: &str, methods: Vec<Method>| Provider {
        id: id.into(),
        name: name.into(),
        ready: false,
        disabled: false,
        accounts: Vec::new(),
        methods,
        models: Vec::new(),
    };
    Catalog {
        machine: "this-mac".into(),
        harness: "OpenCode 2.4.6".into(),
        server: Server::Managed,
        default_model: Some("opencode/big-pickle".into()),
        providers: vec![
            Provider {
                ready: true,
                accounts: vec![
                    Account {
                        id: "cred_work".into(),
                        label: "Work".into(),
                        kind: MethodKind::Key,
                        active: true,
                        problem: None,
                    },
                    Account {
                        id: "cred_home".into(),
                        label: "Home".into(),
                        kind: MethodKind::Key,
                        active: false,
                        problem: None,
                    },
                ],
                models: vec![
                    model("claude-sonnet-4-5", "Claude Sonnet 4.5", 200_000, false),
                    model("claude-opus-4-1", "Claude Opus 4.1", 200_000, false),
                ],
                ..plain("anthropic", "Anthropic", Vec::new())
            },
            Provider {
                ready: true,
                models: vec![
                    model("big-pickle", "Big Pickle", 200_000, true),
                    model("flint-v1.1-free", "Flint 1.1 Free", 128_000, true),
                ],
                ..plain("opencode", "OpenCode", oauth("Sign in with OpenCode account"))
            },
            Provider {
                disabled: true,
                ..plain("xai", "xAI", oauth("Sign in with SuperGrok subscription"))
            },
            plain("github-copilot", "GitHub Copilot", copilot()),
            plain("openai", "OpenAI", oauth("Sign in with ChatGPT")),
            plain("poe", "Poe", oauth("Sign in with Poe")),
            Provider {
                methods: vec![Method {
                    id: None,
                    kind: MethodKind::Env,
                    label: "Environment".into(),
                    startable: false,
                    env: vec!["MISTRAL_API_KEY".into()],
                    questions: Vec::new(),
                }],
                ..plain("mistral", "Mistral", Vec::new())
            },
        ],
    }
}

/// Settings open on `page`, the commander's values in.
fn on(s: &mut State, page: Page) {
    crate::machines::scenes::fleet_projects(s);
    s.open_settings_page(page);
    s.settings.commander = Some(values());
}

// Hub finish (H11)
/// Settings › Swarms: one project's swarm working, the others not started.
pub fn swarms(s: &mut State) {
    on(s, Page::Swarms);
    s.store.automations.automations = crate::hub::automation::scenes::all();
    let mut hub = crate::hub::scenes::hub();
    hub.project = s.store.shell.projects[0].id.clone();
    crate::hub::scenes::with_hubs(s, vec![hub]);
}

pub fn directory(s: &mut State) {
    general(s);
    s.settings.directory = Some(TextEdit::default());
}

pub fn general(s: &mut State) {
    on(s, Page::General);
}

/// Chat for one project: its own default model, and the way back to everywhere's.
pub fn chat(s: &mut State) {
    on(s, Page::Chat);
    s.settings_context(Level::Project {
        project: "p-site".into(),
    });
}

pub fn threads(s: &mut State) {
    on(s, Page::Threads);
}

pub fn providers(s: &mut State) {
    on(s, Page::Providers);
    s.settings.providers.catalog = Some(catalog());
}

pub fn providers_text(s: &mut State) {
    providers(s);
    s.settings.preference = Some("models.text");
}
pub fn providers_custom(s: &mut State) {
    providers(s);
    s.settings.preference = Some("models.custom");
}
pub fn tools_manage(s: &mut State) {
    tools(s);
    s.settings.tools.managing = Some("github".into());
}

fn signing(s: &mut State, step: Step, paste: bool) {
    accounts(s);
    let sign_in = SignIn {
        machine: "this-mac".into(),
        provider: "openai".into(),
        attempt: "con_25f4e53e5001x6SceWNPMUB179".into(),
        url: "https://example.org/device".into(),
        instructions: if paste {
            "Sign in, then paste the code the page shows.".into()
        } else {
            "Enter code: RSMB-XVJF".into()
        },
        code: (!paste).then(|| "RSMB-XVJF".into()),
        paste,
        expires_at: SCENE_EPOCH + 600_000,
    };
    s.settings.providers.sign_in = Some(Flow {
        provider: "openai".into(),
        name: "OpenAI".into(),
        machine: Some("this-mac".into()),
        step: match step {
            Step::Waiting(_) => Step::Waiting(sign_in),
            other => other,
        },
        request: None,
        code: TextEdit::default().secure(),
        open_failed: false,
        start: Some(ftll_protocol::credential::Command::SignIn {
            integration: "openai".into(),
            method: "device".into(),
            machine: None,
            answers: Default::default(),
            label: Some("Work".into()),
            scope: Default::default(),
            account: None,
        }),
    });
}

fn waiting() -> Step {
    Step::Waiting(SignIn {
        machine: "this-mac".into(),
        provider: String::new(),
        attempt: String::new(),
        url: String::new(),
        instructions: String::new(),
        code: None,
        paste: false,
        expires_at: 0,
    })
}

pub fn sign_in_starting(s: &mut State) {
    signing(s, Step::Starting, false);
}

pub fn sign_in_code(s: &mut State) {
    signing(s, waiting(), false);
}

pub fn sign_in_paste(s: &mut State) {
    signing(s, waiting(), true);
}

pub fn sign_in_done(s: &mut State) {
    signing(s, Step::Done, false);
}

pub fn sign_in_expired(s: &mut State) {
    signing(s, Step::Expired, false);
}

pub fn accounts_choose(s: &mut State) {
    accounts(s);
    s.choose_account_path();
}

pub fn accounts_codex(s: &mut State) {
    account_manager(s);
    s.add_account(Path::SignIn, Some("openai"));
    s.settings.accounts.label = TextEdit::new("Work");
}

pub fn sign_in_failed(s: &mut State) {
    signing(
        s,
        Step::Failed("OpenCode says the device code expired before it was entered.".into()),
        false,
    );
}

fn server(name: &str, transport: Transport) -> Catalogued {
    Catalogued {
        server: McpServer {
            name: name.into(),
            transport,
            disabled: false,
            broker: Vec::new(),
        },
        revision: Rev(3),
        updated_at: SCENE_EPOCH,
        used_by: vec!["settings".into()],
    }
}

pub fn tools(s: &mut State) {
    on(s, Page::Tools);
    let t = &mut s.settings.tools;
    t.servers = Some(vec![
        server(
            "github",
            Transport::Local {
                command: vec![
                    "npx".into(),
                    "-y".into(),
                    "@modelcontextprotocol/server-github".into(),
                ],
                env: Default::default(),
                cwd: None,
            },
        ),
        server(
            "linear",
            Transport::Remote {
                url: "https://mcp.linear.app/mcp".into(),
                headers: Default::default(),
            },
        ),
    ]);
    t.assignments.insert("github".into(), vec![Level::Global]);
    t.exposed.insert(
        "linear".into(),
        Exposed {
            app: "app_linear".into(),
            slug: "linear".into(),
            at: SCENE_EPOCH,
        },
    );
    t.tested.insert("github".into(), Ok(26));
}

pub fn tools_add(s: &mut State) {
    tools(s);
    s.add_tool();
    if let Some(form) = &mut s.settings.tools.form {
        form.name = TextEdit::new("sentry".to_owned());
        form.target = TextEdit::new("https://mcp.sentry.dev/mcp".to_owned());
    }
}

/// Project and machine prefixes alongside the default.
pub fn source_control(s: &mut State) {
    on(s, Page::SourceControl);
    let now = SCENE_EPOCH + 4 * 3_600_000;
    s.settings.github_budget = Some(ftll_protocol::repos::GitHubBudget {
        remaining: Some(3840),
        limit: Some(5000),
        reset: Some(now + 1_800_000),
        waiting_until: Some(now + 120_000),
        authenticated: true,
    });
    s.settings.commander.as_mut().unwrap().put(
        "git.branch_prefix",
        Level::Project {
            project: "p-ftll".into(),
        },
        Some("client/".into()),
    );
}

pub fn diffs(s: &mut State) {
    on(s, Page::Diffs);
}

pub fn diffs_split(s: &mut State) {
    diffs(s);
    s.set_split(true);
}

pub fn repositories(s: &mut State) {
    on(s, Page::Worktrees);
    s.settings_context(Level::Project {
        project: "p-site".into(),
    });
    s.settings.commander.as_mut().unwrap().put(
        ftll_protocol::settings::REPOSITORIES,
        s.settings.context.clone(),
        Some(json!([
            {"project":"p-site","folder":"apps/website"},
            {"project":"p-ftll","folder":"crates/ftll"}
        ])),
    );
}

pub fn repositories_limit(s: &mut State) {
    repositories(s);
    let mut members = super::resolved(s, ftll_protocol::settings::REPOSITORIES)
        .unwrap()
        .value;
    for name in ["store", "inventory", "auth", "billing", "design", "docs"] {
        let mut p = s.store.shell.projects[0].clone();
        p.id = name.into();
        p.name = name.into();
        s.store.shell.projects.push(p);
        members
            .as_array_mut()
            .unwrap()
            .push(json!({"project":name,"folder":format!("packages/{name}")}));
    }
    s.settings.commander.as_mut().unwrap().put(
        ftll_protocol::settings::REPOSITORIES,
        s.settings.context.clone(),
        Some(members),
    );
    super::repositories::edit(s);
}

pub fn repositories_edit(s: &mut State) {
    repositories(s);
    super::repositories::edit(s);
}

pub fn worktrees(s: &mut State) {
    on(s, Page::Worktrees);
    s.settings.commander.as_mut().unwrap().put(
        ftll_protocol::settings::REPOSITORIES,
        Level::Project {
            project: "p-ftll".into(),
        },
        Some(json!([
            {"project":"p-ftll","folder":"crates/ftll"},
            {"project":"p-site","folder":"apps/website"}
        ])),
    );
}

/// The commander as these scenes have it: it takes each command and answers none, so the
/// scene answers what it shows, as the commander would, and no "not connected" notice shows.
#[derive(Default)]
struct Commander(std::sync::Mutex<Vec<ftll_protocol::Command>>);

impl ftll_client::Outbox for Commander {
    fn send(&self, command: ftll_protocol::Command) -> ftll_protocol::RequestId {
        let mut sent = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        sent.push(command);
        ftll_protocol::RequestId(format!("scene-{}", sent.len()))
    }
    fn watch(&self, _: ftll_protocol::ThreadId) {}
    fn unwatch(&self, _: ftll_protocol::ThreadId) {}
}

/// Settings, Machines, with the commander answering who can reach it with `network`.
fn on_machines(s: &mut State, network: ftll_protocol::machine::Network) {
    use ftll_protocol::{Command, machine};
    let commander = std::sync::Arc::new(Commander::default());
    s.outbox = Some(commander.clone());
    on(s, Page::Machines);
    s.store.flows = Some(crate::fleet::map::scenes::flows());
    s.store.fleet.as_mut().unwrap().rent = Some(crate::boat::scenes::rent());
    let sent = commander
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let read = sent
        .iter()
        .position(|c| matches!(c, Command::Machine(machine::Command::Network)))
        .map(|i| ftll_protocol::RequestId(format!("scene-{}", i + 1)));
    drop(sent);
    if let Some(request) = read {
        s.apply(ftll_client::Update::Replied {
            request,
            reply: ftll_protocol::Reply::Network { network },
        });
    }
}

pub fn machine_limits(s: &mut State) {
    machines(s);
    s.settings_context(Level::Machine {
        machine: "studio".into(),
    });
    s.settings.preference = Some("machine");
}

pub fn machines(s: &mut State) {
    // Dogfood follow-ups (F3): who can reach the commander, as it said.
    on_machines(
        s,
        ftll_protocol::machine::Network {
            reach: Some(ftll_protocol::machine::Reach::Lan),
            ..Default::default()
        },
    );
}

/// Dogfood follow-ups (F3): started with `--listen`, so the choice shows why it can't change.
pub fn machines_fixed(s: &mut State) {
    on_machines(
        s,
        ftll_protocol::machine::Network {
            reach: Some(ftll_protocol::machine::Reach::ThisMachine),
            reach_fixed: Some(
                "The command line chose where this construct listens (--listen loopback). Start it without --listen to choose here."
                    .into(),
            ),
            ..Default::default()
        },
    );
}

// Diagnostics (N3/S5)

/// Settings, Diagnostics: this Mac and the studio checked, the pi offline.
pub fn diagnostics(s: &mut State) {
    use ftll_protocol::machine::{Diagnosis, Finding};
    use ftll_protocol::setup::Verdict;
    on(s, Page::Diagnostics);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
        crate::scenes::EXAMPLE_HOST.into(),
    )));
    s.store.link = Some(ftll_client::LinkInfo {
        name: crate::scenes::EXAMPLE_HOST.into(),
        software: None,
        route: Some(ftll_protocol::machine::Route::Lan),
        rtt_ms: Some(4),
    });
    let finding = |verdict, sentence: &str| Finding {
        area: None,
        verdict,
        sentence: sentence.into(),
        fix: None,
    };
    let at = SCENE_EPOCH + 4 * 3_600_000 - 120_000;
    let found = &mut s.settings.diagnostics.found;
    found.insert(
        "this-mac".into(),
        Diagnosis {
            machine: "this-mac".into(),
            at,
            findings: vec![
                Finding {
                    area: Some(ftll_protocol::machine::FindingArea::Store),
                    ..finding(Verdict::Ok, "Store integrity passed.")
                },
                finding(Verdict::Ok, "OpenCode 2.4.6 is on PATH at /opt/homebrew/bin/opencode."),
                finding(
                    Verdict::Ok,
                    "The GitHub CLI at /opt/homebrew/bin/gh is signed in, so pull requests work.",
                ),
                finding(
                    Verdict::Ok,
                    "The service dev.ftll.up is installed and running, and restarts if it stops.",
                ),
                finding(Verdict::Ok, "The data folder /Users/you/.ftll is writable."),
                finding(
                    Verdict::Ok,
                    "Port 7420 is held by the service dev.ftll.up (ftll, pid 812): ftll 0.1.0 on machine this-mac.",
                ),
                finding(
                    Verdict::Note,
                    "deadbolt isn't installed: loadouts' secret: references work; deadbolt:// ones need deadbolt on each machine that uses them",
                ),
            ],
        },
    );
    found.insert(
        "studio".into(),
        Diagnosis {
            machine: "studio".into(),
            at,
            findings: vec![
                Finding {
                    area: Some(ftll_protocol::machine::FindingArea::Store),
                    ..finding(Verdict::Ok, "Store integrity passed.")
                },
                Finding {
                    area: Some(ftll_protocol::machine::FindingArea::DeviceMirror),
                    ..finding(Verdict::Note, "Simlock is missing on studio.")
                },
                Finding {
                    fix: Some(ftll_protocol::machine::Remedy::InstallOpencode {
                        version: "2.4.6".into(),
                    }),
                    ..finding(
                        Verdict::Fail,
                        "OpenCode on PATH at /usr/local/bin/opencode is version 2.3.9, but FTLL needs 2.4.6.",
                    )
                },
                finding(
                    Verdict::Note,
                    "No FTLL service is installed. `ftll service install` keeps it running from login.",
                ),
                finding(Verdict::Ok, "The data folder /home/you/.ftll is writable."),
            ],
        },
    );
}

pub fn diagnostics_report(s: &mut State) {
    diagnostics(s);
    s.settings.preference = Some("diagnostics-report");
}

// Export, import, backup (P3)

pub(crate) fn backups_status(running: bool, error: Option<&str>) -> ftll_protocol::backup::Status {
    use ftll_protocol::backup::{Backup, Reason, Status};
    // The scene clock is SCENE_EPOCH + 4 h: 2025-12-06 09:46:40 UTC. Each name is its time in UTC.
    let now = SCENE_EPOCH + 4 * 3_600_000;
    let backup = |name: &str, seconds_ago: i64, reason: Reason, bytes: u64| Backup {
        name: name.into(),
        at: now - seconds_ago * 1000,
        reason,
        bytes,
    };
    let day = 86_400;
    // 03:00:00 UTC is 6 h 46 min 40 s before the clock.
    let three = 6 * 3600 + 46 * 60 + 40;
    Status {
        folder: "/Users/you/.ftll/commander/backups".into(),
        backups: vec![
            backup("20251206-084640-manual", 3600, Reason::Manual, 48_920_576),
            backup("20251206-030000-nightly", three, Reason::Nightly, 48_234_496),
            backup(
                "20251205-030000-nightly",
                three + day,
                Reason::Nightly,
                46_137_344,
            ),
            // 15:31:12 on the 4th is 1 d 18 h 15 min 28 s before the clock.
            backup(
                "20251204-153112-before-restore",
                day + 18 * 3600 + 15 * 60 + 28,
                Reason::BeforeRestore,
                45_088_768,
            ),
            backup(
                "20251204-030000-nightly",
                three + 2 * day,
                Reason::Nightly,
                44_040_192,
            ),
        ],
        keep: 14,
        nightly: true,
        running,
        progress: running.then_some(ftll_protocol::backup::Progress {
            completed: 5,
            total: 8,
        }),
        error: error.map(str::to_owned),
    }
}

/// Backups: the last one, the schedule, where they live and the list.
pub fn backups(s: &mut State) {
    on(s, Page::Backups);
    if let Some(values) = &mut s.settings.commander {
        values.put("backups.keep", Level::Global, Some(14.into()));
    }
    s.settings.backups.status = Some(backups_status(false, None));
}

/// A backup the commander is taking now.
pub fn backups_running(s: &mut State) {
    backups(s);
    s.settings.backups.status = Some(backups_status(true, None));
}

/// First use, before the first nightly copy.
pub fn backups_first(s: &mut State) {
    backups(s);
    if let Some(status) = &mut s.settings.backups.status {
        status.backups.clear();
    }
}

pub fn backup_exported(s: &mut State) {
    backups(s);
    let blob = ftll_client::blob_id(b"sample archive");
    s.settings.backups.archive = Some(ftll_protocol::backup::Archive {
        name: "20251206-084640-manual".into(),
        path: format!("/Users/you/.ftll/commander/exports/{blob}"),
        bytes: 48_920_576,
        blob,
    });
}

// Auto-updates (U7)

fn updates_status(phase: ftll_protocol::update::Phase, available: bool) -> ftll_protocol::update::Status {
    use ftll_protocol::update::{Available, Checked, MachineVersion, Status};
    let machine = |id: &str, name: &str, version: &str, online: bool| MachineVersion {
        machine: ftll_protocol::MachineId(id.into()),
        name: name.into(),
        version: Some(version.into()),
        online,
        updating: false,
        error: None,
    };
    let clock = SCENE_EPOCH + 4 * 3_600_000;
    Status {
        channel: "stable".into(),
        auto: true,
        window: "idle".into(),
        current: "0.1.0".into(),
        available: available.then(|| Available {
            version: "0.1.1".into(),
            tag: "v0.1.1".into(),
            notes:
                "## Fixes\n\n- Threads resume after the construct restarts.\n- `ftll doctor` names the port \
                    another process holds.\n\n## Known limits\n\n- The macOS app is not notarized."
                    .into(),
            published: Some("2025-12-06T03:00:00Z".into()),
        }),
        checked: Some(Checked {
            at: clock - 2 * 3600 * 1000,
            error: None,
        }),
        phase,
        fleet: None,
        clients: Vec::new(),
        machines: vec![
            machine("this-mac", "This Mac", "0.1.0", true),
            machine("studio", "studio", "0.1.0", true),
            machine("pi", "pi", "0.0.9", false),
        ],
        unsupported: None,
    }
}

/// The signed app, the Construct, and two stages of the same rollout.
fn fleet_release(s: &mut State, older_app: bool) {
    use ftll_protocol::update::{Participant, Progress, Target};
    on(s, Page::Updates);
    let mut status = updates_status(ftll_protocol::update::Phase::Idle, !older_app);
    let fleet = s.store.fleet.as_mut().unwrap();
    fleet.commander = "Iris".into();
    fleet.you = Some("dev_laptop".into());
    fleet.machines[0].machine.name = "stapler".into();
    fleet.machines[0].machine.load = Some(Default::default());
    fleet.machines[1].machine.load = Some(ftll_protocol::machine::Load {
        running_threads: 2,
        running_runs: 2,
    });
    fleet.machines[1].machine.label = Some("forge".into());
    fleet.machines[1].host.as_mut().unwrap().builds_running = 0;
    fleet.machines[2].machine.load = Some(Default::default());
    s.app_update.bundled = Some("local".into());
    let current = if older_app { "0.3.2" } else { "0.3.1" };
    status.current = current.into();
    status.checked.as_mut().unwrap().at = SCENE_EPOCH;
    s.sidebar.clock = Some(SCENE_EPOCH);
    if let Some(next) = &mut status.available {
        next.version = "0.3.2".into();
        next.tag = "v0.3.2".into();
    }
    status.machines[1].name = "forge".into();
    status.machines[2].name = "studio".into();
    let mut boat = status.machines[2].clone();
    boat.name = "boat-1".into();
    boat.machine = "boat-1".into();
    status.machines.push(boat);
    for machine in &mut status.machines {
        machine.online = true;
        machine.version = Some(current.into());
    }
    let client = |id: &str, name: &str, v: &str| Participant {
        target: Target::Client { device: id.into() },
        name: name.into(),
        current: Some(v.into()),
        attempt: 1,
        progress: Progress::Queued,
    };
    status.clients = vec![
        client("dev_laptop", "MacBook", if older_app { "0.3.1" } else { "0.3.2" }),
        client("dev_office", "Office Mac", "0.3.1"),
    ];
    s.settings.updates.status = Some(status);
}

pub fn updates_app(s: &mut State) {
    fleet_release(s, true);
}
pub fn updates_construct(s: &mut State) {
    fleet_release(s, false);
}
pub fn updates_all(s: &mut State) {
    updates_construct(s);
    s.review_updates();
}

pub fn updates_retry(s: &mut State) {
    use ftll_protocol::update::{Participant, Progress, Target};
    updates_app(s);
    let status = s.settings.updates.status.as_mut().unwrap();
    let mut participants = vec![Participant {
        target: Target::Construct,
        name: "Iris".into(),
        current: Some(status.current.clone()),
        attempt: 1,
        progress: Progress::Current,
    }];
    for machine in status.machines.iter().skip(1) {
        let failure = machine.name == "forge";
        participants.push(Participant {
            target: Target::Satellite {
                machine: machine.machine.clone(),
            },
            name: machine.name.clone(),
            attempt: 2,
            current: if failure {
                Some("0.3.1".into())
            } else {
                machine.version.clone()
            },
            progress: if failure {
                Progress::Failed {
                    reason: "Not enough space. Free 1.2 GB on forge, then retry.".into(),
                }
            } else {
                Progress::Current
            },
        });
    }
    for app in &mut status.clients {
        app.current = Some(status.current.clone());
        app.progress = Progress::Current;
        participants.push(app.clone());
    }
    status.fleet = Some(ftll_protocol::update::Fleet {
        version: status.current.clone(),
        participants,
    });
    s.review_updates();
}

pub fn updates_running(s: &mut State) {
    use ftll_protocol::update::Progress;
    updates_retry(s);
    let rows = &mut s
        .settings
        .updates
        .status
        .as_mut()
        .unwrap()
        .fleet
        .as_mut()
        .unwrap()
        .participants;
    for index in [1, 2, 3, 5] {
        rows[index].current = Some("0.3.1".into());
    }
    rows[1].progress = Progress::Waiting {
        threads: 2,
        builds: 0,
    };
    rows[2].progress = Progress::Downloading { percent: Some(64) };
    rows[3].progress = Progress::Restarting;
    rows[5].progress = Progress::Queued;
}

/// Updates: up to date on Stable, the fleet on the commander's version.
pub fn updates(s: &mut State) {
    on(s, Page::Updates);
    s.settings.updates.status = Some(updates_status(ftll_protocol::update::Phase::Idle, false));
}

/// A release downloaded and checked, with its notes, waiting for a running turn.
pub fn updates_ready(s: &mut State) {
    on(s, Page::Updates);
    s.settings.updates.status = Some(updates_status(
        ftll_protocol::update::Phase::Waiting {
            version: "0.1.1".into(),
            running: 2,
            builds: 0,
        },
        true,
    ));
}

/// A build still holds the update after the last turn ends.
pub fn updates_building(s: &mut State) {
    on(s, Page::Updates);
    s.settings.updates.status = Some(updates_status(
        ftll_protocol::update::Phase::Waiting {
            version: "0.1.1".into(),
            running: 0,
            builds: 1,
        },
        true,
    ));
}

/// The commander on the new release, its machines following, one failing.
pub fn updates_following(s: &mut State) {
    on(s, Page::Updates);
    let mut status = updates_status(ftll_protocol::update::Phase::Idle, false);
    status.current = "0.1.1".into();
    status.machines[0].version = Some("0.1.1".into());
    status.machines[1].updating = true;
    status.machines[2].online = true;
    status.machines[2].error = Some("release v0.1.1: couldn't reach github.com".into());
    s.settings.updates.status = Some(status);
}

// Motion (A1): what changes on Updates, each a step, and a scene that plays an update through
// from Check now to the fleet following. The motion tests take the same steps.

fn update_status(s: &mut State) -> Option<&mut ftll_protocol::update::Status> {
    s.settings.updates.status.as_mut()
}

/// Checking, and back to idle.
pub fn updates_checking(s: &mut State) {
    use ftll_protocol::update::Phase;
    if let Some(status) = update_status(s) {
        status.phase = if status.phase == Phase::Checking {
            Phase::Idle
        } else {
            Phase::Checking
        };
    }
}

/// The check finding 0.1.1 out (its notes arriving), and gone again.
pub fn updates_found(s: &mut State) {
    use ftll_protocol::update::Phase;
    if let Some(status) = update_status(s) {
        status.phase = Phase::Idle;
        status.available = match status.available {
            Some(_) => None,
            None => updates_status(Phase::Idle, true).available,
        };
    }
}

/// The release's next step: downloading, ready, waiting for turns, applying.
pub fn updates_progress(s: &mut State) {
    use ftll_protocol::update::Phase;
    let version = "0.1.1".to_owned();
    if let Some(status) = update_status(s) {
        status.phase = match &status.phase {
            Phase::Idle | Phase::Checking | Phase::Failed { .. } => Phase::Downloading { version },
            Phase::Downloading { .. } => Phase::Ready { version },
            Phase::Ready { .. } => Phase::Waiting {
                version,
                running: 2,
                builds: 0,
            },
            Phase::Waiting { .. } => Phase::Applying { version },
            Phase::Applying { .. } => Phase::Idle,
        };
    }
}

/// The commander back up on 0.1.1, its online machines starting to follow; and back on 0.1.0.
pub fn updates_restarted(s: &mut State) {
    use ftll_protocol::update::Phase;
    if let Some(status) = update_status(s) {
        let on_new = status.current == "0.1.1";
        status.phase = Phase::Idle;
        status.current = if on_new { "0.1.0" } else { "0.1.1" }.into();
        status.available = None;
        for machine in &mut status.machines {
            machine.updating = !on_new && machine.online;
        }
    }
}

/// Each machine that was updating on the commander's version, and back to the last.
pub fn updates_followed(s: &mut State) {
    if let Some(status) = update_status(s) {
        let current = status.current.clone();
        let done = status
            .machines
            .iter()
            .any(|m| m.version.as_deref() == Some("0.1.1") && m.online);
        for machine in status.machines.iter_mut().filter(|m| m.online) {
            machine.updating = done;
            machine.version = Some(if done { "0.1.0".into() } else { current.clone() });
        }
    }
}

/// The last update failed, and cleared.
pub fn updates_failed(s: &mut State) {
    use ftll_protocol::update::Phase;
    if let Some(status) = update_status(s) {
        status.phase = match status.phase {
            Phase::Failed { .. } => Phase::Idle,
            _ => Phase::Failed {
                error: "the download's checksum didn't match".into(),
            },
        };
    }
}

/// Following Nightly, and back on Stable.
pub fn updates_channel(s: &mut State) {
    if let Some(status) = update_status(s) {
        status.channel = if status.channel == "nightly" {
            "stable"
        } else {
            "nightly"
        }
        .into();
    }
}

/// Updates while an update goes through: Check now checking and finding 0.1.1, its download,
/// ready, waiting for turns and applying, the commander back on 0.1.1, and its machines
/// following, each in turn.
pub fn updates_motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    updates(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(updates_checking)),
        (0.9, Step::Act(updates_found)),
        (1.5, Step::Act(updates_progress)),
        (2.1, Step::Act(updates_progress)),
        (2.7, Step::Act(updates_progress)),
        (3.3, Step::Act(updates_progress)),
        (3.9, Step::Act(updates_restarted)),
        (4.6, Step::Act(updates_followed)),
    ]));
}

pub fn keybindings(s: &mut State) {
    on(s, Page::Keybindings);
}

pub fn keybindings_empty(s: &mut State) {
    keybindings(s);
    s.keys.filter = TextEdit::new("switch keyboard");
}

pub fn keybindings_restore(s: &mut State) {
    keybindings(s);
    s.load_keybindings(Some(r#"[{"command":"-thread.rename"}]"#));
    s.settings.toggle_preference("keys-defaults");
}

pub fn appearance_pictures(s: &mut State) {
    appearance(s);
    s.settings.toggle_preference("appearance.backdrop");
}

pub fn appearance(s: &mut State) {
    crate::connection::scene_client(s);
    s.open_settings_page(Page::Appearance);
}

/// A search that finds a setting two pages deep.
pub fn search(s: &mut State) {
    on(s, Page::General);
    s.settings.query = Some(TextEdit::new("worktree"));
}

// Accounts (BYOK, K1)

fn on_machine(machine: &str, applied: Applied) -> OnMachine {
    OnMachine {
        machine: machine.into(),
        applied,
        active: false,
    }
}

pub(crate) fn account(id: &str, integration: &str, label: &str, kind: Kind) -> credential::Account {
    credential::Account {
        id: AccountId(id.into()),
        integration: integration.into(),
        method: (kind == Kind::Oauth).then(|| "device".into()),
        label: label.into(),
        kind,
        scope: credential::Scope::All,
        state: credential::State::Ok,
        version: 3,
        created_at: SCENE_EPOCH - 9 * 86_400_000,
        updated_at: SCENE_EPOCH - 3_600_000,
        last_used_at: None,
        expires_at: None,
        active: false,
        machines: vec![
            on_machine("this-mac", Applied::Applied),
            on_machine("studio", Applied::Applied),
            on_machine("pi", Applied::Pending),
        ],
        endpoint: None,
        origin: Some("this-mac".into()),
    }
}

/// Five accounts across four providers: an Anthropic key, two ChatGPT logins (one waits on a
/// sign-in, one a machine couldn't take), Copilot, and a company gateway on two machines.
pub(crate) fn accounts_list() -> Vec<credential::Account> {
    let used = |hours: i64| Some(SCENE_EPOCH + 4 * 3_600_000 - hours * 3_600_000);
    vec![
        credential::Account {
            active: true,
            last_used_at: used(1),
            ..account("acc_work", "anthropic", "Work", Kind::Key)
        },
        credential::Account {
            state: credential::State::NeedsSignIn {
                reason: "OpenAI refused the refresh token on every machine".into(),
            },
            last_used_at: used(30),
            ..account("acc_pro", "openai", "ChatGPT Pro", Kind::Oauth)
        },
        credential::Account {
            active: true,
            last_used_at: used(3),
            machines: vec![
                on_machine("this-mac", Applied::Applied),
                on_machine(
                    "studio",
                    Applied::Failed {
                        reason: "its OpenCode is 2.3.1, and this login needs 2.4".into(),
                    },
                ),
                on_machine("pi", Applied::Pending),
            ],
            ..account("acc_chatgpt", "openai", "ChatGPT Plus", Kind::Oauth)
        },
        credential::Account {
            active: true,
            ..account("acc_copilot", "github-copilot", "Work", Kind::Oauth)
        },
        credential::Account {
            active: true,
            scope: credential::Scope::Machines {
                machines: vec!["this-mac".into(), "studio".into()],
            },
            machines: vec![
                on_machine("this-mac", Applied::Applied),
                on_machine("studio", Applied::Applied),
            ],
            endpoint: Some(credential::Endpoint {
                id: "company-gateway".into(),
                name: "Company gateway".into(),
                base_url: "https://llm.internal.example.com/v1".into(),
                models: Vec::new(),
            }),
            ..account("acc_gateway", "company-gateway", "Gateway key", Kind::Endpoint)
        },
    ]
}

/// The Accounts page with every state: active, waiting on a sign-in, a machine that failed, one
/// on its way to an offline machine, an endpoint limited to two machines.
pub fn accounts(s: &mut State) {
    on(s, Page::Providers);
    s.show_accounts_page();
    s.settings.providers.catalog = Some(catalog());
    s.settings.accounts.list = Some(accounts_list());
}

/// A request window near its limit, a subscription at its limit and other
/// accounts whose providers did not report usage.
pub fn account_usage(s: &mut State) {
    accounts(s);
    show_limits(s, "acc_work", "acc_chatgpt");
}

/// The subscription view keeps the same account identities as the full list.
pub fn subscriptions(s: &mut State) {
    account_manager(s);
    s.settings.accounts.subscriptions = true;
}

pub fn accounts_empty(s: &mut State) {
    crate::connection::scene_client(s);
    s.open_settings_page(Page::Accounts);
    s.settings.providers.catalog = Some(catalog());
    s.settings.accounts.list = Some(Vec::new());
}

pub fn accounts_failed(s: &mut State) {
    accounts_empty(s);
    s.settings.accounts.list = None;
    s.settings.accounts.error = Some("Timed out.".into());
}

pub fn account_manager(s: &mut State) {
    crate::connection::scene_client(s);
    s.open_settings_page(Page::Accounts);
    s.settings.providers.catalog = Some(catalog());
    let mut list = Vec::new();
    for (provider, label, id) in [
        ("anthropic", "Work", "claude"),
        ("openai", "Work", "work"),
        ("openai", "Personal", "personal"),
        ("google-antigravity", "Studio", "studio"),
        ("opencode", "Work", "console"),
    ] {
        let mut login = account(&format!("acc_{id}"), provider, label, Kind::Oauth);
        if id == "studio" {
            login.state = credential::State::NeedsSignIn {
                reason: "Sign-in expired".into(),
            };
        }
        login.active = id != "personal";
        login.machines.truncate(1);
        login.machines[0].active = login.active;
        list.push(login);
    }
    s.settings.accounts.list = Some(list);
    show_limits(s, "acc_personal", "acc_work");
}

pub fn onboarding_usage(s: &mut State) {
    crate::onboarding::scenes::accounts_choose(s);
    show_limits(s, "personal", "work");
}

/// The same allowance report arrives in Settings and during setup. No
/// network connection or refresh timer is needed for the recording.
pub fn limits(s: &mut State) {
    account_usage(s);
    play_limits(s);
}

pub fn setup_limits(s: &mut State) {
    onboarding_usage(s);
    play_limits(s);
}

fn play_limits(s: &mut State) {
    use crate::motion::{Feed, Step};
    let a = &mut s.settings.accounts;
    let reports = std::mem::take(&mut a.usage).into_values().collect();
    a.usage_request = Some("usage".into());
    s.motion.play(Feed::new(vec![(
        0.6,
        Step::update(ftll_client::Update::Replied {
            request: "usage".into(),
            reply: ftll_protocol::Reply::Account(credential::Reply::Usage { reports }),
        }),
    )]));
}

fn show_limits(s: &mut State, near: &str, limited: &str) {
    use credential::{Meter, Usage, Window};
    let at = s.sidebar.now() + 86 * 60_000;
    for (id, window, percent) in [(near, Window::Requests, 86), (limited, Window::Weekly, 100)] {
        let id = AccountId(id.into());
        s.settings.accounts.usage.insert(
            id.clone(),
            Usage {
                id,
                version: 3,
                meters: vec![Meter {
                    window,
                    reading: credential::Reading::Allowance {
                        percent,
                        limited: percent == 100,
                    },
                    resets_at: Some(at),
                }],
            },
        );
    }
}

/// Paste a key, for Anthropic, half filled.
pub fn accounts_add_key(s: &mut State) {
    account_manager(s);
    s.add_account(Path::Key, Some("anthropic"));
    s.settings.accounts.label = TextEdit::new("Work".to_owned());
    s.settings.accounts.key = TextEdit::new("sk-ant-api03-scene-not-a-real-key".to_owned()).secure();
}

/// Sign in to GitHub Copilot, whose method asks where the account lives: Enterprise, with its
/// address to fill.
pub fn accounts_sign_in(s: &mut State) {
    accounts(s);
    s.add_account(Path::SignIn, Some("github-copilot"));
    s.pick_account_provider(Some("github-copilot"));
    s.answer_account_question("deploymentType", "enterprise");
    s.settings
        .accounts
        .answers
        .insert("enterpriseUrl".into(), TextEdit::new("acme.ghe.com".to_owned()));
}

/// The sign-in it started, waiting on the device code.
pub fn accounts_signing_in(s: &mut State) {
    accounts(s);
    s.settings.providers.sign_in = Some(Flow {
        provider: "github-copilot".into(),
        name: "GitHub Copilot".into(),
        machine: Some("this-mac".into()),
        step: Step::Waiting(SignIn {
            machine: "this-mac".into(),
            provider: "github-copilot".into(),
            attempt: "att_scene".into(),
            url: "https://github.com/login/device".into(),
            instructions: "Enter code: 8F3C-21DA".into(),
            code: Some("8F3C-21DA".into()),
            paste: false,
            expires_at: SCENE_EPOCH + 900_000,
        }),
        request: None,
        code: TextEdit::default(),
        open_failed: false,
        start: None,
    });
}

/// A company gateway being added.
pub fn accounts_endpoint(s: &mut State) {
    account_manager(s);
    s.add_account(Path::Endpoint, None);
    let a = &mut s.settings.accounts;
    a.endpoint_name = TextEdit::new("Company gateway".to_owned());
    a.endpoint_url = TextEdit::new("https://router.example.com/v1".to_owned());
    a.endpoint_models = TextEdit::new("qwen3-coder, glm-4.6".to_owned());
    a.key = TextEdit::new("rk-scene-not-a-real-key".to_owned()).secure();
}

/// One account's name, machines and where it is active.
pub fn accounts_manage(s: &mut State) {
    accounts(s);
    s.manage_account(&AccountId("acc_chatgpt".into()));
}

/// Importing the logins this Mac's OpenCode already has.
pub fn accounts_import(s: &mut State) {
    accounts(s);
    s.add_account(Path::Import, None);
    // A scene has no commander: the answer is set here, as it would arrive.
    s.settings.accounts.local_ask = None;
    s.settings.accounts.sheet_error = None;
    s.settings.accounts.local = Some(vec![
        credential::Local {
            id: "cred_01".into(),
            integration: "anthropic".into(),
            label: "Work".into(),
            kind: Kind::Oauth,
            active: true,
            unsupported: None,
        },
        credential::Local {
            id: "cred_02".into(),
            integration: "openai".into(),
            label: "Personal".into(),
            kind: Kind::Oauth,
            active: false,
            unsupported: None,
        },
    ]);
    s.settings.accounts.picked = ["cred_01".to_owned(), "cred_02".to_owned()].into();
}

pub fn usage(s: &mut State) {
    use ftll_protocol::{
        TokenUsage,
        composer::{UsageLimits, UsageMeter},
        usage::Spending,
    };
    on(s, Page::Usage);
    let project = s.store.shell.projects[0].id.clone();
    s.settings.usage.project = Some(project.clone());
    s.composer.limits.insert(
        project,
        crate::composer::limits::Known {
            at: SCENE_EPOCH,
            limits: Some(UsageLimits {
                account: "OpenCode Go".into(),
                url: None,
                meters: vec![UsageMeter {
                    label: "Weekly allowance".into(),
                    percent: 62.0,
                    limited: false,
                    resets_at: Some(s.sidebar.now() + 86_400_000),
                }],
            }),
        },
    );
    let spending = |model: &str, runs, input, output, cache_read, cache_write, cost| Spending {
        model: Some(model.into()),
        runs,
        usage: TokenUsage {
            input,
            output,
            cache_read,
            cache_write,
            cost,
            reasoning: 0,
        },
        cost,
        custom: false,
    };
    s.settings.providers.catalog = Some(catalog());
    s.settings.usage.daily = [
        (226_000, 31_000),
        (470_000, 80_000),
        (389_000, 59_000),
        (623_000, 110_000),
        (375_000, 48_000),
        (296_000, 62_000),
        (733_680, 125_671),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (input, output))| ftll_protocol::usage::Day {
        date: format!("2026-12-{:02}", i + 9),
        input,
        output,
    })
    .collect();
    s.settings.usage.models = Some(vec![
        spending(
            "anthropic/claude-sonnet-4-5",
            32,
            2_142_055,
            312_867,
            5_487_211,
            240_000,
            13.67,
        ),
        spending("openai/gpt-5", 21, 876_000, 194_080, 2_941_410, 0, 3.41),
        spending("opencode/big-pickle", 6, 94_625, 8724, 13_216, 0, 0.0),
    ]);
}

pub fn usage_empty(s: &mut State) {
    usage(s);
    s.settings.usage.models = Some(Vec::new());
    for day in &mut s.settings.usage.daily {
        day.input = 0;
        day.output = 0;
    }
}

pub fn prices(s: &mut State) {
    usage(s);
    s.edit_price("anthropic/claude-sonnet-4-5");
}

pub fn hours(s: &mut State) {
    crate::queue::scenes::settings(s);
    s.settings.preference = Some("attention.quiet_from");
}

pub fn slack(s: &mut State) {
    on(s, Page::Notifications);
    s.settings.preference = Some("slack");
}

pub fn slack_picker(s: &mut State) {
    use ftll_protocol::settings::{SlackChoice, SlackList};
    slack(s);
    s.settings.commander.as_mut().unwrap().put(
        "slack.team",
        Level::Global,
        Some(serde_json::json!("T04ATELIER")),
    );
    s.settings.slack = Some(super::slack::Picker {
        list: SlackList::Channels,
        draft: String::new(),
        pending: None,
        choices: [
            ("C02DESIGN", "design"),
            ("C17LAUNCH", "launch"),
            ("G03STUDIO", "studio"),
        ]
        .into_iter()
        .map(|(id, name)| SlackChoice {
            id: id.into(),
            name: name.into(),
        })
        .collect(),
        next: Some("more".into()),
        error: None,
    });
}

// Roles (O2)
fn footprint(role: ftll_client::role::Role) -> ftll_client::this_mac::Footprint {
    use ftll_client::this_mac::{Folder, FolderKind, Footprint};
    let commander = role == ftll_client::role::Role::Commander;
    Footprint {
        device: "MacBook Pro · Apple M4 Pro · macOS 26.2".into(),
        role: Some(role),
        folders: vec![
            Folder {
                kind: FolderKind::Data,
                path: "/Users/you/.ftll".into(),
                bytes: if commander { 412_800_000 } else { 32_000 },
            },
            Folder {
                kind: FolderKind::Preferences,
                path: "/Users/you/Library/Application Support/FTLL".into(),
                bytes: 148_000,
            },
        ],
        keychain: if commander {
            vec![
                "commander".into(),
                "provider.anthropic".into(),
                "provider.openai".into(),
            ]
        } else {
            vec!["token".into(), "key".into()]
        },
        keychain_store: "the macOS Keychain",
        services: if commander {
            vec![(
                "dev.ftll.up".into(),
                "/Users/you/Library/LaunchAgents/dev.ftll.up.plist".into(),
            )]
        } else {
            Vec::new()
        },
        command: commander.then(|| "/Users/you/.local/bin/ftll".into()),
        listening: commander.then_some(7420),
    }
}

/// Settings › This Mac on a MacBook that is a client.
pub fn this_mac(s: &mut State) {
    crate::connection::scene_client(s);
    s.open_settings_page(Page::ThisMac);
    s.settings.this_mac.footprint = Some(footprint(ftll_client::role::Role::Client));
}

/// The commander's, with Remove's confirm open.
pub fn this_mac_confirm(s: &mut State) {
    on(s, Page::ThisMac);
    s.settings.this_mac.footprint = Some(footprint(ftll_client::role::Role::Commander));
    s.settings.this_mac.confirming = true;
    s.settings.backups.status = Some(backups_status(false, None));
    s.settings.this_mac.typed = rune::TextEdit::new("this-m");
}

// Portable secrets (K2)

pub(crate) fn secrets_overview(authorised: bool) -> ftll_protocol::secret::Overview {
    use ftll_protocol::secret::{Info, Overview, Readable, Status, Store};
    let blocked = Readable::Blocked {
        message: "this construct isn't authorised on the vault: create a service token for this machine"
            .into(),
    };
    let info = |name: &str, label: &str, owner: &str, scheme: &str, version: u64, readable: Readable| Info {
        scheme: scheme.into(),
        revision: None,
        name: name.into(),
        version,
        label: label.into(),
        owner: owner.into(),
        created_ms: 1_765_000_000_000,
        updated_ms: 1_765_700_000_000,
        readable,
    };
    Overview {
        store: Store::Helper {
            argv: vec!["ftll-op-helper".into(), "--vault".into(), "FTLL".into()],
        },
        describe: "your vault (ftll-op-helper)".into(),
        status: if authorised {
            Status::Ok
        } else {
            Status::NotAuthorized {
                hint: "create a service token for this machine".into(),
            }
        },
        portable: true,
        previous_host: (!authorised).then(|| ftll_protocol::secret::PreviousHost {
            name: "studio".into(),
            last_used_at: 1_796_817_600_000,
        }),
        secrets: vec![
            info(
                "local/webhook-signing",
                "Webhook signing key",
                "automations",
                "keychain",
                1,
                Readable::Elsewhere,
            ),
            info(
                "provider/boat/api-key",
                "Boat API key",
                "boat",
                "helper",
                3,
                if authorised { Readable::Ok } else { blocked.clone() },
            ),
            info(
                "provider/slack/bot-token",
                "Slack bot token",
                "slack",
                "helper",
                1,
                if authorised { Readable::Ok } else { blocked },
            ),
        ],
    }
}

/// The Vault holds agent secrets and a private provider key.
pub fn secrets(s: &mut State) {
    use ftll_protocol::secret::{Info, Readable, Store};
    on(s, Page::Secrets);
    let mut overview = secrets_overview(true);
    overview.store = Store::Vault;
    overview.describe = "the FTLL Vault".into();
    let mut boat = overview.secrets.remove(1);
    boat.scheme = "vault".into();
    let deploy = Info {
        name: "DEPLOY_TOKEN".into(),
        owner: "loadout".into(),
        revision: Some(7),
        label: String::new(),
        version: 2,
        readable: Readable::Ok,
        ..boat.clone()
    };
    overview.secrets = vec![deploy, boat];
    s.settings.secrets.overview = Some(overview);
}

pub fn secrets_add(s: &mut State) {
    secrets(s);
    let mut editor = super::secrets::Editor::new();
    editor.name = TextEdit::new("RELEASE_KEY");
    s.settings.secrets.editor = Some(editor);
    s.settings.secrets.value = TextEdit::new("example-release-key").secure();
}

pub fn secrets_access(s: &mut State) {
    use ftll_protocol::secret::{Scope, Use};
    secrets(s);
    let entry = Use {
        at: SCENE_EPOCH,
        machine: "studio".into(),
        thread: Some("t-copy".into()),
        project: Some("p-site".into()),
        kind: "worker".into(),
        action: "build".into(),
    };
    s.settings.secrets.editor = Some(super::secrets::Editor {
        name: TextEdit::new("DEPLOY_TOKEN"),
        adding: false,
        revision: Some(7),
        scope: Some(Scope {
            projects: vec!["p-site".into()],
            machines: vec!["studio".into()],
            kinds: vec!["worker".into()],
        }),
        recent: Some(vec![
            entry.clone(),
            Use {
                at: SCENE_EPOCH - 630_000,
                action: "run".into(),
                ..entry
            },
        ]),
        pending: None,
    });
}

pub fn secrets_revoked(s: &mut State) {
    secrets_access(s);
    s.settings.secrets.editor.as_mut().unwrap().scope = None;
}

/// A moved commander the vault doesn't trust yet.
pub fn secrets_moved(s: &mut State) {
    crate::connection::scene_client(s);
    s.sidebar.clock = Some(1_797_379_200_000);
    s.open_settings_page(Page::Secrets);
    s.settings.commander = Some(values());
    s.settings.secrets.overview = Some(secrets_overview(false));
}

/// The same external vault before and after unlocking it on the Construct.
pub fn secrets_helper(s: &mut State) {
    crate::connection::scene_client(s);
    s.open_settings_page(Page::Secrets);
    s.settings.secrets.overview = Some(secrets_overview(true));
}

pub fn secrets_locked(s: &mut State) {
    use ftll_protocol::secret::{Readable, Status};
    secrets_helper(s);
    let vault = s.settings.secrets.overview.as_mut().unwrap();
    let hint = format!("Sign in to 1Password on {}.", crate::scenes::EXAMPLE_HOST);
    vault.status = Status::Locked { hint: hint.clone() };
    for secret in &mut vault.secrets {
        if secret.readable == Readable::Ok {
            secret.readable = Readable::Blocked {
                message: hint.clone(),
            };
        }
    }
}

/// Replacing the Boat key: the new value as dots.
pub fn secrets_replace(s: &mut State) {
    secrets(s);
    s.replace_secret(Some("provider/boat/api-key".into()));
    s.settings.secrets.value = TextEdit::new("boat-fake-0000".to_owned()).secure();
}

/// Changing role (O2): the commander's confirm, saying what stops and what stays.
pub fn this_mac_change(s: &mut State) {
    on(s, Page::ThisMac);
    s.settings.this_mac.footprint = Some(footprint(ftll_client::role::Role::Commander));
    s.settings.backups.status = Some(backups_status(false, None));
    s.settings.this_mac.changing = true;
}

// Worker tools (B1.6)
/// Settings › Worker tools: three machines' roles and tools in one grid. Builds and simulators
/// are on everywhere by default, studio has 3D switched off for itself, the Pi can't run Baku or
/// simulators, and this Mac's Baku is installed.
pub fn worker_tools(s: &mut State) {
    crate::scenes::projects(s);
    crate::fleet::scenes::with_fleet(s);
    s.open_settings_page(Page::WorkerTools);
    let mut values = values();
    values.put(ftll_protocol::fleet::BUILD, Level::Global, Some(json!(true)));
    values.put(ftll_protocol::fleet::DEVICES, Level::Global, Some(json!(true)));
    values.put(
        ftll_protocol::fleet::THREE_D,
        Level::Machine {
            machine: "studio".into(),
        },
        Some(json!(false)),
    );
    values.put(
        ftll_protocol::fleet::THREAD_SLOTS,
        Level::Machine {
            machine: "this-mac".into(),
        },
        Some(json!(4)),
    );
    s.settings.commander = Some(values);
    if let Some(host) = tool_host(s, "this-mac") {
        host.roles.thread_slots = Some(4);
    }
    if let Some(host) = tool_host(s, "studio") {
        host.roles.threads = true;
        if let Some(cap) = host.capabilities.iter_mut().find(|c| c.key == "threads") {
            cap.state = ftll_protocol::fleet::CapState::Available;
        }
    }
    // The Pi: Linux on arm64, so no simulators and no Baku, each with its reason.
    if let Some(fleet) = s.store.fleet.as_mut()
        && let Some(pi) = fleet.machines.iter_mut().find(|m| m.machine.id.as_str() == "pi")
    {
        use ftll_protocol::fleet::{CapState, Capability};
        let cap = |key: &str, state, reason: Option<&str>| Capability {
            key: key.into(),
            state,
            reason: reason.map(Into::into),
            version: None,
        };
        let mut host = pi.host.clone().unwrap_or_default();
        host.capabilities = vec![
            cap("threads", CapState::Available, None),
            cap("builds", CapState::Available, None),
            cap(
                "devices",
                CapState::Unavailable,
                Some("Simulators need macOS with Xcode or the Android SDK"),
            ),
            cap(
                "3d",
                CapState::Unavailable,
                Some("3D needs macOS (Apple silicon) or Linux x86_64"),
            ),
            cap(
                "baku",
                CapState::Unavailable,
                Some("Baku needs macOS (Apple silicon) or Linux x86_64"),
            ),
        ];
        pi.host = Some(host);
    }
}

// Motion (A1): what changes on Worker tools, each a step that undoes itself when taken again,
// and a scene that plays them in turn. The motion tests take the same steps.

/// A host in the scene's fleet.
fn tool_host<'a>(s: &'a mut State, id: &str) -> Option<&'a mut ftll_protocol::fleet::Host> {
    s.store
        .fleet
        .as_mut()?
        .machines
        .iter_mut()
        .find(|m| m.machine.id.as_str() == id)?
        .host
        .as_mut()
}

/// The Builds default flipped for every machine; each machine that follows it changes with it.
pub fn tools_default_flip(s: &mut State) {
    use ftll_protocol::fleet::BUILD;
    let Some(values) = s.settings.commander.as_mut() else {
        return;
    };
    let on = !values.resolve(BUILD, None, None).value.as_bool().unwrap_or(false);
    values.put(BUILD, Level::Global, Some(json!(on)));
    let following: Vec<String> = s
        .store
        .fleet
        .iter()
        .flat_map(|f| f.machines.iter())
        .map(|m| m.machine.id.to_string())
        .filter(|id| {
            !matches!(
                values.resolve(BUILD, Some(&id.as_str().into()), None).from,
                Some(Level::Machine { .. })
            )
        })
        .collect();
    for id in following {
        if let Some(host) = tool_host(s, &id) {
            host.roles.build = on;
        }
    }
}

/// studio's Devices set here, the other way from the default, and taken back.
pub fn tools_set_here(s: &mut State) {
    use ftll_protocol::fleet::DEVICES;
    let Some(values) = s.settings.commander.as_mut() else {
        return;
    };
    let level = Level::Machine {
        machine: "studio".into(),
    };
    let default = values
        .resolve(DEVICES, None, None)
        .value
        .as_bool()
        .unwrap_or(false);
    let own = matches!(
        values.resolve(DEVICES, Some(&"studio".into()), None).from,
        Some(Level::Machine { .. })
    );
    let on = if own { default } else { !default };
    values.put(DEVICES, level, (!own).then(|| json!(on)));
    if let Some(host) = tool_host(s, "studio") {
        host.roles.devices = on;
    }
}

/// this-mac's Devices becoming something it can't run (its Simlock gone), and back.
pub fn tools_unavailable(s: &mut State) {
    use ftll_protocol::fleet::CapState;
    let Some(host) = tool_host(s, "this-mac") else {
        return;
    };
    let gone = host.roles.devices;
    host.roles.devices = !gone;
    if let Some(cap) = host.capabilities.iter_mut().find(|c| c.key == "devices") {
        (cap.state, cap.reason) = if gone {
            (
                CapState::Unavailable,
                Some("Simulators need macOS with Xcode or the Android SDK".into()),
            )
        } else {
            (CapState::Available, None)
        };
    }
}

/// studio taking another build, and finishing it.
pub fn tools_figure(s: &mut State) {
    if let Some(host) = tool_host(s, "studio") {
        host.builds_running = if host.builds_running > 1 { 1 } else { 2 };
    }
}

/// Worker tools while things change: the Builds default flipping (each machine's switch in turn)
/// and back, studio set its own way and taken back, a figure changing, and this Mac's Devices
/// becoming unavailable and back.
pub fn worker_tools_motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    worker_tools(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Act(tools_default_flip)),
        (1.0, Step::Act(tools_default_flip)),
        (1.7, Step::Act(tools_set_here)),
        (2.4, Step::Act(tools_set_here)),
        (3.0, Step::Act(tools_figure)),
        (3.6, Step::Act(tools_unavailable)),
        (4.3, Step::Act(tools_unavailable)),
    ]));
}
