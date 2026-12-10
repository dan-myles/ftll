//! The Settings screen's scenes: every page, against a fleet of three machines and two projects,
//! with the commander's values set at each level; the providers on this Mac as a scripted
//! machine answers; each step of a sign-in; and the MCP catalog.

use ftll_protocol::catalog::Exposed;
use ftll_protocol::config::{Catalogued, McpServer, Rev, Transport};
use ftll_protocol::provider::{Account, Catalog, Method, MethodKind, Model, Provider, Server, SignIn};
use ftll_protocol::settings::{Level, Page, Values};
use rune::TextEdit;
use serde_json::json;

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
    }]
}

fn catalog() -> Catalog {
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
            plain(
                "github-copilot",
                "GitHub Copilot",
                oauth("Sign in with GitHub Copilot"),
            ),
            plain("openai", "OpenAI", oauth("Sign in with ChatGPT")),
            plain("poe", "Poe", oauth("Sign in with Poe")),
            Provider {
                methods: vec![Method {
                    id: None,
                    kind: MethodKind::Env,
                    label: "Environment".into(),
                    startable: false,
                    env: vec!["MISTRAL_API_KEY".into()],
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
    s.settings.providers.open = Some("anthropic".into());
}

fn signing(s: &mut State, step: Step, paste: bool) {
    providers(s);
    let sign_in = SignIn {
        machine: "this-mac".into(),
        provider: "opencode".into(),
        attempt: "con_25f4e53e5001x6SceWNPMUB179".into(),
        url: "https://opencode.ai/console/device?user_code=RSMB-XVJF".into(),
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
        provider: "opencode".into(),
        name: "OpenCode".into(),
        machine: Some("this-mac".into()),
        step: match step {
            Step::Waiting(_) => Step::Waiting(sign_in),
            other => other,
        },
        request: None,
        code: TextEdit::default(),
        open_failed: false,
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

/// Source control for one machine: the prefix it overrides.
pub fn source_control(s: &mut State) {
    on(s, Page::SourceControl);
    s.settings_context(Level::Machine {
        machine: "studio".into(),
    });
}

pub fn diffs(s: &mut State) {
    on(s, Page::Diffs);
}

pub fn worktrees(s: &mut State) {
    on(s, Page::Worktrees);
}

pub fn machines(s: &mut State) {
    on(s, Page::Machines);
}

pub fn keybindings(s: &mut State) {
    on(s, Page::Keybindings);
}

pub fn appearance(s: &mut State) {
    on(s, Page::Appearance);
}

/// A search that finds a setting two pages deep.
pub fn search(s: &mut State) {
    on(s, Page::General);
    s.settings.query = TextEdit::new("branch".to_owned());
}
