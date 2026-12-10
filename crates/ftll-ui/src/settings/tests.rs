//! The Settings screen driven as a person would: the section list and search, a value set for
//! one project shown with where it comes from and reset back, providers and accounts from a
//! scripted machine, a sign-in from its code to done, and MCP servers added, assigned and
//! removed. The commander is a recorder: what the screen sends is checked, and answers are fed
//! back as the commander would give them, so nothing shows before it confirms.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::config::{self, Catalogued, McpServer, Rev, Transport};
use ftll_protocol::provider::{self, AccountAction, SignIn, SignInState};
use ftll_protocol::settings::{self, Level, Page, Values};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::app::{self, State};
use crate::keys::Files;
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    /// The last command sent, and the id it went under.
    fn last(&self) -> (RequestId, Command) {
        let sent = self.0.lock().unwrap();
        (
            RequestId(format!("r{}", sent.len())),
            sent.last().cloned().expect("something was sent"),
        )
    }

    /// The id the newest command matching `pick` went under, and the command.
    fn find(&self, pick: impl Fn(&Command) -> bool) -> (RequestId, Command) {
        let sent = self.0.lock().unwrap();
        let (i, command) = sent
            .iter()
            .enumerate()
            .rev()
            .find(|(_, c)| pick(c))
            .expect("such a command was sent");
        (RequestId(format!("r{}", i + 1)), command.clone())
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

#[derive(Default)]
struct Saved(Mutex<Vec<(&'static str, String)>>);

impl Files for Saved {
    fn save(&self, name: &'static str, contents: String) {
        self.0.lock().unwrap().push((name, contents));
    }
    fn save_now(&self, name: &'static str, contents: String) {
        self.save(name, contents);
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>, Arc<Saved>) {
    runtime_sized(scene, (1180.0, 760.0))
}

/// [`runtime`] in a window `size` points big: a tall one shows a long page without scrolling.
fn runtime_sized(scene: fn(&mut State), size: (f32, f32)) -> (Runtime<State>, Arc<Recorder>, Arc<Saved>) {
    let recorder = Arc::new(Recorder::default());
    let saved = Arc::new(Saved::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    state.keys.files = Some(saved.clone());
    let mut rt = Runtime::new(
        state,
        view,
        size,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder, saved)
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    step(rt);
}

fn answer(rt: &mut Runtime<State>, request: RequestId, reply: Result<Reply, RpcError>) {
    rt.update(move |s: &mut State, _| {
        s.apply(match reply {
            Ok(reply) => Update::Replied { request, reply },
            Err(error) => Update::Failed {
                request,
                command: None,
                error,
            },
        });
    });
    step(rt);
}

fn values(rt: &mut Runtime<State>, request: RequestId, values: Values) {
    answer(
        rt,
        request,
        Ok(Reply::Settings(settings::Reply::Values { values })),
    );
}

fn fleet(s: &mut State) {
    crate::machines::scenes::fleet_projects(s);
}

#[test]
fn search_finds_a_nested_setting_and_device_settings_change_at_once_and_are_kept() {
    let (mut rt, recorder, saved) = runtime(fleet);
    // ⌘, opens Settings (the keys module's action), which asks the commander for its values.
    rt.key(KeyEvent {
        key: Key::Command(','),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    step(&mut rt);
    assert!(rt.state.sidebar.settings && rt.find("settings").is_some());
    assert!(matches!(
        recorder.last().1,
        Command::Settings(settings::Command::Get)
    ));
    // Search reaches a setting two pages away, by a word only its page and card hold.
    rt.click("settings-search");
    rt.paste("branch");
    step(&mut rt);
    assert!(
        rt.find("setting-git.branch_prefix").is_some(),
        "Source control's prefix is found"
    );
    assert!(rt.find("setting-appearance.theme").is_none());
    rt.state.settings.query = rune::TextEdit::default();
    rt.click("settings-search");
    rt.paste("dither");
    step(&mut rt);
    // A device setting changes now, and is kept in the app's settings file.
    press(&mut rt, "choice-appearance.texture-Quiet");
    assert_eq!(rt.state.appearance.texture, crate::theme::Texture::Quiet);
    let kept = saved.0.lock().unwrap().last().cloned().expect("saved");
    assert_eq!(kept.0, ftll_client::userdata::SETTINGS);
    let kept = Values::device(&kept.1);
    assert_eq!(
        kept.get("appearance.texture", &Level::Global),
        Some(&json!("quiet"))
    );
    // Light or dark goes through the window's scheme, as the palette's actions do.
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(
        rt.state.settings.query.text.is_empty(),
        "Escape leaves the search first"
    );
    press(&mut rt, "settings-nav-appearance");
    press(&mut rt, "choice-appearance.theme-Light");
    assert_eq!(rt.state.keys.remembered.scheme, crate::keys::Scheme::Light);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(!rt.state.sidebar.settings, "then the screen");
}

#[test]
fn an_override_shows_where_it_comes_from_and_resetting_it_falls_back() {
    let (mut rt, recorder, _) = runtime(fleet);
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Chat));
    step(&mut rt);
    let (get, _) = recorder.find(|c| matches!(c, Command::Settings(settings::Command::Get)));
    let project = Level::Project {
        project: "p-site".into(),
    };
    let mut known = Values::default();
    known.put(
        "models.default",
        Level::Global,
        Some("opencode/big-pickle".into()),
    );
    known.put("models.default", project.clone(), Some("anthropic/claude".into()));
    known.rev = 4;
    values(&mut rt, get, known.clone());
    press(&mut rt, "context-project-p-site");
    let from = |rt: &Runtime<State>| super::resolved(&rt.state, "models.default").unwrap();
    assert_eq!(from(&rt).from, Some(project.clone()), "set for this project");
    assert_eq!(from(&rt).value, "anthropic/claude");
    assert!(rt.find("source-text-models.default").is_some());

    // Reset sends the change against the revision it saw, and shows "Saving", not the result.
    press(&mut rt, "reset-models.default");
    let (reset, command) = recorder.last();
    assert_eq!(
        command,
        Command::Settings(settings::Command::Set {
            key: "models.default".into(),
            level: project.clone(),
            value: None,
            expect: Some(4),
        })
    );
    assert!(super::saving(&rt.state, "models.default", &project));
    assert_eq!(
        from(&rt).value,
        "anthropic/claude",
        "nothing changes before the commander says so"
    );
    assert!(rt.find("reset-models.default").is_none(), "while it saves");

    // The commander's answer: it falls back to everywhere's value.
    let mut after = known.clone();
    after.put("models.default", project.clone(), None);
    after.rev = 5;
    values(&mut rt, reset, after.clone());
    assert_eq!(from(&rt).from, Some(Level::Global));
    assert_eq!(from(&rt).value, "opencode/big-pickle");
    assert!(
        rt.find("reset-models.default").is_none(),
        "nothing set here to reset"
    );

    // A change refused because someone else changed settings first reads them again.
    rt.update(|s: &mut State, _| s.set_setting("models.default", Some("opencode/flint".into())));
    step(&mut rt);
    let (conflicted, _) = recorder.last();
    let before = recorder.count();
    answer(
        &mut rt,
        conflicted,
        Err(RpcError::new(ErrorCode::Conflict, "settings changed")),
    );
    assert!(rt.state.settings.error.is_some());
    assert_eq!(recorder.count(), before + 1);
    assert!(matches!(
        recorder.last().1,
        Command::Settings(settings::Command::Get)
    ));
    // An older answer arriving late never replaces a newer one.
    values(&mut rt, RequestId("r-late".into()), known);
    assert_eq!(rt.state.settings.commander.as_ref().unwrap().rev, 5);
}

fn catalog() -> provider::Catalog {
    use ftll_protocol::provider::{Account, Catalog, Method, MethodKind, Model, Provider, Server};
    let oauth = vec![Method {
        id: Some("device".into()),
        kind: MethodKind::Oauth,
        label: "Account".into(),
        startable: true,
        env: Vec::new(),
    }];
    Catalog {
        machine: "this-mac".into(),
        harness: "scripted 1".into(),
        server: Server::Managed,
        default_model: Some("opencode/big-pickle".into()),
        providers: vec![
            Provider {
                id: "anthropic".into(),
                name: "Anthropic".into(),
                ready: true,
                disabled: false,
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
                methods: Vec::new(),
                models: vec![Model {
                    id: "claude".into(),
                    name: "Claude".into(),
                    context: None,
                    status: None,
                    free: false,
                }],
            },
            Provider {
                id: "acme".into(),
                name: "Acme".into(),
                ready: false,
                disabled: false,
                accounts: Vec::new(),
                methods: oauth,
                models: Vec::new(),
            },
        ],
    }
}

fn providers_page(rt: &mut Runtime<State>, recorder: &Recorder) {
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Providers));
    step(rt);
    let (get, _) = recorder.find(|c| matches!(c, Command::Settings(settings::Command::Get)));
    let mut known = Values::default();
    known.put("providers.disabled", Level::Global, Some(json!(["xai"])));
    known.rev = 2;
    values(rt, get, known);
    let (list, command) = recorder.find(|c| matches!(c, Command::Provider(provider::Command::List { .. })));
    assert_eq!(
        command,
        Command::Provider(provider::Command::List {
            machine: Some("this-mac".into())
        }),
        "the home machine's providers"
    );
    answer(
        rt,
        list,
        Ok(Reply::Provider(provider::Reply::Catalog { catalog: catalog() })),
    );
}

#[test]
fn providers_and_accounts_render_from_a_scripted_machine_and_change_only_on_request() {
    let (mut rt, recorder, _) = runtime(fleet);
    providers_page(&mut rt, &recorder);
    assert!(rt.find("provider-anthropic").is_some());
    assert!(rt.find("account-cred_work").is_some() && rt.find("account-cred_home").is_some());
    assert!(rt.find("account-use-cred_work").is_none(), "the account in use");
    assert!(rt.find("add-acme").is_some(), "not set up yet: offered to add");
    // Switching accounts is the user's choice, and the list is read again after.
    press(&mut rt, "account-use-cred_home");
    let (switched, command) = recorder.last();
    assert_eq!(
        command,
        Command::Provider(provider::Command::Account {
            machine: Some("this-mac".into()),
            provider: "anthropic".into(),
            account: "cred_home".into(),
            action: AccountAction::Activate,
        })
    );
    answer(&mut rt, switched, Ok(Reply::Accepted));
    assert!(matches!(
        recorder.last().1,
        Command::Provider(provider::Command::List { .. })
    ));
    // Turning a provider off adds it to what's off where the screen shows settings.
    press(&mut rt, "provider-on-anthropic");
    assert_eq!(
        recorder.last().1,
        Command::Settings(settings::Command::Set {
            key: "providers.disabled".into(),
            level: Level::Global,
            value: Some(json!(["anthropic", "xai"])),
            expect: Some(2),
        })
    );
}

#[test]
fn a_sign_in_shows_its_code_opens_the_page_here_and_completes() {
    // Tall enough that "Add a provider" is in view without scrolling.
    let (mut rt, recorder, _) = runtime_sized(fleet, (1180.0, 1400.0));
    providers_page(&mut rt, &recorder);
    press(&mut rt, "sign-in-acme");
    let (started, command) = recorder.last();
    assert_eq!(
        command,
        Command::Provider(provider::Command::SignIn {
            machine: Some("this-mac".into()),
            provider: "acme".into(),
            method: "device".into(),
        })
    );
    assert!(rt.find("sign-in").is_some());
    answer(
        &mut rt,
        started,
        Ok(Reply::Provider(provider::Reply::SignIn {
            sign_in: SignIn {
                machine: "this-mac".into(),
                provider: "acme".into(),
                attempt: "att-1".into(),
                url: "https://acme.test/device".into(),
                instructions: "Enter code: ABCD-1234".into(),
                code: Some("ABCD-1234".into()),
                paste: false,
                expires_at: 0,
            },
        })),
    );
    assert!(rt.find("sign-in-code").is_some(), "the code shows");
    // The machine is this one: the app opens the page itself.
    press(&mut rt, "sign-in-open");
    assert_eq!(rt.take_url_requests(), ["https://acme.test/device"]);
    // It waits on the machine, again while pending; a late answer to an old wait changes nothing.
    let (first, command) = recorder.last();
    assert!(matches!(
        command,
        Command::Provider(provider::Command::SignInWait { .. })
    ));
    let pending = Ok(Reply::Provider(provider::Reply::SignInState {
        state: SignInState::Pending,
    }));
    answer(&mut rt, first.clone(), pending.clone());
    let (second, _) = recorder.last();
    assert_ne!(first, second, "waits again");
    answer(&mut rt, first, pending);
    assert_eq!(recorder.last().0, second, "a stale answer asks nothing");
    answer(
        &mut rt,
        second,
        Ok(Reply::Provider(provider::Reply::SignInState {
            state: SignInState::Complete,
        })),
    );
    assert!(rt.find("sign-in-done").is_some());
    assert!(matches!(
        recorder.last().1,
        Command::Provider(provider::Command::List { .. })
    ));
    press(&mut rt, "sign-in-close");
    assert!(rt.state.settings.providers.sign_in.is_none());
}

#[test]
fn mcp_servers_are_added_assigned_and_removed_through_the_commander() {
    let (mut rt, recorder, _) = runtime(fleet);
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Tools));
    step(&mut rt);
    let (listed, _) = recorder.find(|c| matches!(c, Command::Config(config::Command::McpList)));
    answer(
        &mut rt,
        listed,
        Ok(Reply::Config(config::Reply::McpServers { servers: Vec::new() })),
    );
    press(&mut rt, "tool-add");
    rt.click("tool-form-name");
    rt.paste("github");
    rt.click("tool-form-target");
    rt.paste("npx -y server-github");
    step(&mut rt);
    press(&mut rt, "tool-form-save");
    let (saved, command) = recorder.last();
    let Command::Config(config::Command::McpPut { server, .. }) = command else {
        panic!("expected a put, got {command:?}");
    };
    assert_eq!(server.name, "github");
    assert_eq!(
        server.transport,
        Transport::Local {
            command: vec!["npx".into(), "-y".into(), "server-github".into()],
            env: Default::default(),
            cwd: None
        }
    );
    answer(
        &mut rt,
        saved,
        Ok(Reply::Config(config::Reply::Changed {
            rev: Rev(1),
            changed: true,
        })),
    );
    assert!(
        rt.state.settings.tools.form.is_none(),
        "closes once the commander has it"
    );
    let (listed, _) = recorder.last();
    answer(
        &mut rt,
        listed,
        Ok(Reply::Config(config::Reply::McpServers {
            servers: vec![Catalogued {
                server: McpServer { ..server },
                revision: Rev(1),
                updated_at: 0,
                used_by: Vec::new(),
            }],
        })),
    );
    press(&mut rt, "tool-assign-github");
    let (assigned, command) = recorder.last();
    assert_eq!(
        command,
        Command::Settings(settings::Command::McpAssign {
            server: "github".into(),
            level: Level::Global,
            on: true,
        })
    );
    assert!(
        !rt.state.tool_assigned_here("github"),
        "not until the commander says so"
    );
    answer(
        &mut rt,
        assigned,
        Ok(Reply::Settings(settings::Reply::Assignments {
            assignments: [("github".to_owned(), vec![Level::Global])].into(),
        })),
    );
    assert!(rt.state.tool_assigned_here("github"));
    press(&mut rt, "tool-remove-github");
    assert_eq!(
        recorder.last().1,
        Command::Config(config::Command::McpDelete {
            name: "github".into()
        })
    );
}
