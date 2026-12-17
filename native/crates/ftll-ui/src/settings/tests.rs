//! The Settings screen driven as a person would: the section list and search, a value set for
//! one project shown with where it comes from and reset back, providers and accounts from a
//! scripted machine, a sign-in from its code to done, and MCP servers added, assigned and
//! removed. The commander is a recorder: what the screen sends is checked, and answers are fed
//! back as the commander would give them, so nothing shows before it confirms.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::config::{self, Catalogued, McpServer, Rev, Transport};
use ftll_protocol::credential;
use ftll_protocol::provider::{self, SignIn, SignInState};
use ftll_protocol::settings::{self, Level, Page, Values};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::app::{self, State};
use crate::keys::Files;
use crate::view;

#[derive(Default)]
struct Recorder(
    Mutex<Vec<Command>>,
    Mutex<Vec<(ftll_protocol::backup::Archive, std::path::PathBuf)>>,
);

impl Outbox for Recorder {
    fn save_backup(
        &self,
        archive: ftll_protocol::backup::Archive,
        destination: std::path::PathBuf,
    ) -> Option<ftll_client::BlobResult<()>> {
        self.1.lock().unwrap().push((archive, destination));
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(Ok(())).unwrap();
        Some(rx)
    }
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

    /// How many commands matching `pick` were sent.
    fn count_of(&self, pick: impl Fn(&Command) -> bool) -> usize {
        self.0.lock().unwrap().iter().filter(|c| pick(c)).count()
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

#[test]
fn source_control_shows_the_commanders_last_github_limit_and_wait() {
    use ftll_protocol::{placement, repos};
    let (mut rt, sent, _) = runtime(super::scenes::general);
    let open = |s: &mut State, _: &mut rune::Tx| s.settings_page(Page::SourceControl);
    rt.update(open);
    let (first, command) = sent.last();
    assert_eq!(command, Command::Placement(placement::Command::GitHubBudget));
    rt.update(open);
    let (second, _) = sent.last();
    let now = rt.state.sidebar.now();
    let reply = |remaining| {
        Ok(Reply::Repos(repos::Reply::Budget {
            budget: repos::GitHubBudget {
                remaining: Some(remaining),
                limit: Some(5000),
                reset: Some(now + 600_000),
                waiting_until: Some(now + 120_000),
                authenticated: true,
            },
        }))
    };
    answer(&mut rt, second, reply(120));
    answer(&mut rt, first, reply(300));
    let words = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("120 of 5000 left"));
    assert!(words.contains("All machines share the construct's limit"));
    assert!(words.contains("GitHub asked FTLL to slow down. Waiting until") && words.contains("Resets at"));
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
    press(&mut rt, "settings-find");
    rt.click("settings-search");
    rt.paste("branch");
    step(&mut rt);
    assert!(
        rt.find("result-git.branch_prefix").is_some(),
        "Source control's prefix is found"
    );
    assert!(rt.find("result-appearance.theme").is_none());
    press(&mut rt, "settings-search-clear");
    rt.paste("shell theme");
    step(&mut rt);
    assert!(rt.find("settings-no-results").is_some());
    press(&mut rt, "settings-clear-results");
    assert!(rt.find("settings-no-results").is_none());
    rt.paste("dither");
    step(&mut rt);
    press(&mut rt, "open-setting-appearance.texture");
    assert_eq!(rt.state.settings.page, Page::Appearance);
    // A device setting changes now, and is kept in the app's settings file.
    press(&mut rt, "choose-appearance.texture");
    press(&mut rt, "choice-appearance.texture-Quiet");
    assert_eq!(rt.state.appearance.texture, crate::theme::Texture::Quiet);
    let kept = saved.0.lock().unwrap().last().cloned().expect("saved");
    assert_eq!(kept.0, ftll_client::userdata::SETTINGS);
    let kept = Values::device(&kept.1);
    assert_eq!(
        kept.get("appearance.texture", &Level::Global),
        Some(&json!("quiet"))
    );
    press(&mut rt, "toggle-connection-activity");
    let window = saved.0.lock().unwrap().last().cloned().expect("window saved");
    assert_eq!(window.0, ftll_client::userdata::WINDOW);
    assert!(crate::keys::Remembered::parse(&window.1).hide_connection_activity);
    let preview = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("appearance-preview-link"))
            .and_then(|e| e.text)
            .unwrap()
    };
    rt.update(|s, _| {
        s.apply(ftll_client::Update::Link(ftll_client::LinkInfo {
            name: "Studio".into(),
            software: None,
            route: None,
            rtt_ms: Some(28),
        }))
    });
    step(&mut rt);
    assert!(preview(&rt).ends_with(" · 28 ms"));
    rt.update(|s, _| {
        s.apply(ftll_client::Update::Disconnected {
            reason: "lost".into(),
        })
    });
    step(&mut rt);
    assert!(!preview(&rt).contains("28 ms"));
    // Light or dark goes through the window's scheme, as the palette's actions do.
    press(&mut rt, "choose-appearance.theme");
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
        "nothing changes before the construct says so"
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
    use ftll_protocol::provider::{
        Account, Catalog, Method, MethodKind, MethodOption, MethodQuestion, Model, Provider, Server,
    };
    let question = |key: &str, options: &[(&str, &str)], when: Option<(&str, &str)>| MethodQuestion {
        key: key.into(),
        title: key.into(),
        required: true,
        options: options
            .iter()
            .map(|(value, label)| MethodOption {
                value: (*value).into(),
                label: (*label).into(),
            })
            .collect(),
        placeholder: String::new(),
        default: None,
        when: when.map(|(k, v)| (k.into(), v.into())),
    };
    let oauth = vec![Method {
        id: Some("device".into()),
        kind: MethodKind::Oauth,
        label: "Account".into(),
        startable: false,
        env: Vec::new(),
        questions: vec![
            question(
                "deploymentType",
                &[("github.com", "Public"), ("enterprise", "Enterprise")],
                None,
            ),
            question("enterpriseUrl", &[], Some(("deploymentType", "enterprise"))),
        ],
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
fn providers_turn_off_and_send_their_accounts_to_the_accounts_page() {
    let (mut rt, recorder, _) = runtime(fleet);
    providers_page(&mut rt, &recorder);
    assert!(rt.find("provider-anthropic").is_some());
    assert!(rt.find("add-acme").is_some(), "not set up yet: offered to add");
    rt.click("providers-filter");
    rt.paste("zzz");
    step(&mut rt);
    assert!(rt.find("providers-empty").is_some());
    press(&mut rt, "providers-filter-clear");
    assert!(rt.find("add-acme").is_some());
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
    // An account for a provider is added on the Accounts page, for every machine.
    press(&mut rt, "add-account-acme");
    assert!(rt.state.settings.accounts_page() && rt.find("account-sheet").is_some());
    assert_eq!(rt.state.settings.accounts.provider.as_deref(), Some("acme"));
    recorder.find(|c| matches!(c, Command::Account(credential::Command::List)));
}

/// The Accounts page, its list answered with `accounts` and the providers with [`catalog`].
fn accounts_page(rt: &mut Runtime<State>, recorder: &Recorder, accounts: Vec<credential::Account>) {
    rt.update(|s: &mut State, _| s.open_accounts_page());
    step(rt);
    assert!(rt.find("settings-nav-accounts").is_some());
    let (list, _) = recorder.find(|c| matches!(c, Command::Account(credential::Command::List)));
    answer(
        rt,
        list,
        Ok(Reply::Account(credential::Reply::Accounts { accounts })),
    );
    let (providers, _) = recorder.find(|c| matches!(c, Command::Provider(provider::Command::List { .. })));
    answer(
        rt,
        providers,
        Ok(Reply::Provider(provider::Reply::Catalog { catalog: catalog() })),
    );
}

fn account(id: &str, label: &str, kind: credential::Kind) -> credential::Account {
    credential::Account {
        active: false,
        ..crate::settings::scenes::account(id, "anthropic", label, kind)
    }
}

#[test]
fn only_a_confirmed_empty_account_list_offers_the_first_account() {
    let (mut rt, recorder, _) = runtime(fleet);
    rt.update(|s, _| s.open_accounts_page());
    step(&mut rt);
    let list = |c: &Command| matches!(c, Command::Account(credential::Command::List));
    assert!(rt.find("accounts-loading").is_some() && rt.find("accounts-empty").is_none());
    let request = recorder.find(list).0;
    rt.update(move |s, tx| {
        crate::motion::apply(
            s,
            Update::Failed {
                request,
                command: None,
                error: RpcError::new(ErrorCode::Unreachable, "Timed out."),
            },
            tx,
        );
    });
    step(&mut rt);
    step(&mut rt);
    let fade = rt.presented("accounts-failed").unwrap().1;
    assert!(fade > 0. && fade < 1., "accounts error opacity {fade}");
    assert!(rt.find("accounts-empty").is_none() && rt.find("banner").is_none());
    press(&mut rt, "accounts-retry");
    assert_eq!(recorder.count_of(list), 2);
    answer(
        &mut rt,
        recorder.find(list).0,
        Ok(Reply::Account(credential::Reply::Accounts { accounts: vec![] })),
    );
    assert!(rt.find("accounts-empty").is_some() && rt.find("accounts-retry").is_none());
}

#[test]
fn a_pasted_key_is_masked_sent_once_and_wiped() {
    let (mut rt, recorder, _) = runtime(fleet);
    accounts_page(&mut rt, &recorder, Vec::new());
    press(&mut rt, "account-add");
    press(&mut rt, "account-path-Paste a key");
    assert!(rt.find("account-providers").is_none());
    press(&mut rt, "account-continue");
    press(&mut rt, "account-provider-anthropic");
    rt.click("account-key");
    rt.paste("sk-ant-NEVERSHOWN");
    step(&mut rt);
    // The field holds it, but draws dots, reads nothing out and prints nothing.
    let key = &rt.state.settings.accounts.key;
    assert_eq!(key.text, "sk-ant-NEVERSHOWN");
    assert!(key.is_secure() && !key.is_revealed());
    assert!(!format!("{key:?}").contains("NEVERSHOWN"));
    let field = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("account-key"))
        .expect("the key field");
    assert!(field.text.as_deref().is_none_or(|t| !t.contains("NEVERSHOWN")));
    // Return in the field sends it; the field is wiped at once, before any answer.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    step(&mut rt);
    let (added, command) = recorder.last();
    let Command::Account(credential::Command::AddKey {
        integration,
        label,
        key,
        scope,
    }) = command
    else {
        panic!("expected account.add_key");
    };
    assert_eq!(
        (integration.as_str(), label.as_str(), key.expose(), scope),
        (
            "anthropic",
            "Anthropic key",
            "sk-ant-NEVERSHOWN",
            credential::Scope::All
        )
    );
    assert!(rt.state.settings.accounts.key.text.is_empty());
    assert!(
        rt.state.settings.accounts.key.is_secure(),
        "still secure for the next one"
    );
    // A refusal stays on the sheet, said as a sentence; the key is pasted again.
    answer(
        &mut rt,
        added.clone(),
        Err(RpcError::new(
            ErrorCode::BadRequest,
            "the provider refused the key",
        )),
    );
    assert_eq!(
        rt.state.settings.accounts.sheet_error.as_deref(),
        Some("The provider refused the key.")
    );
    rt.click("account-key");
    rt.paste("sk-ant-SECOND");
    step(&mut rt);
    press(&mut rt, "account-submit");
    let (again, _) = recorder.last();
    // The answer to the first attempt is stale; the second closes the sheet and lists again.
    answer(&mut rt, added, Ok(Reply::Accepted));
    assert!(rt.state.settings.accounts.sheet.is_some());
    let account = account("acc_new", "Anthropic key", credential::Kind::Key);
    answer(
        &mut rt,
        again,
        Ok(Reply::Account(credential::Reply::Account {
            account: Box::new(account),
        })),
    );
    assert!(rt.state.settings.accounts.sheet.is_none());
    assert!(matches!(
        recorder.last().1,
        Command::Account(credential::Command::List)
    ));
}

#[test]
fn a_sign_in_asks_its_questions_then_waits_on_the_machine_that_runs_it() {
    let (mut rt, recorder, _) = runtime(fleet);
    accounts_page(&mut rt, &recorder, Vec::new());
    press(&mut rt, "account-add");
    press(&mut rt, "account-continue");
    press(&mut rt, "account-provider-acme");
    // Acme asks where the account lives; the address is asked only for Enterprise.
    assert!(rt.find("account-answer-deploymentType").is_some());
    assert!(rt.find("account-answer-enterpriseUrl").is_none());
    press(&mut rt, "account-answer-deploymentType-Enterprise");
    rt.click("account-answer-enterpriseUrl");
    rt.paste("acme.ghe.com");
    step(&mut rt);
    press(&mut rt, "account-submit");
    let (started, command) = recorder.last();
    assert_eq!(
        command,
        Command::Account(credential::Command::SignIn {
            integration: "acme".into(),
            method: "device".into(),
            machine: None,
            answers: [
                ("deploymentType".to_owned(), "enterprise".to_owned()),
                ("enterpriseUrl".to_owned(), "acme.ghe.com".to_owned()),
            ]
            .into(),
            label: None,
            scope: credential::Scope::All,
            account: None,
        })
    );
    assert!(rt.find("sign-in").is_some() && rt.state.settings.accounts.sheet.is_none());
    // The commander picked studio: the code shows, and the wait goes there.
    answer(
        &mut rt,
        started,
        Ok(Reply::Provider(provider::Reply::SignIn {
            sign_in: SignIn {
                machine: "studio".into(),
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
    assert!(rt.find("sign-in-open").is_none(), "studio isn't this Mac");
    assert!(rt.take_url_requests().is_empty());
    press(&mut rt, "sign-in-copy");
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "ABCD-1234");
    let (first, command) = recorder.last();
    assert_eq!(
        command,
        Command::Provider(provider::Command::SignInWait {
            machine: Some("studio".into()),
            provider: "acme".into(),
            attempt: "att-1".into(),
        })
    );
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
        Command::Account(credential::Command::List)
    ));
    press(&mut rt, "sign-in-close");
    assert!(rt.state.settings.providers.sign_in.is_none());
}

#[test]
fn make_active_sign_in_again_and_remove_go_through_the_commander() {
    let (mut rt, recorder, _) = runtime(fleet);
    let waiting = credential::Account {
        state: credential::State::NeedsSignIn {
            reason: "the refresh was refused".into(),
        },
        ..account("acc_max", "ChatGPT Pro", credential::Kind::Oauth)
    };
    let work = credential::Account {
        active: true,
        ..account("acc_work", "Work", credential::Kind::Key)
    };
    accounts_page(&mut rt, &recorder, vec![work, waiting]);
    assert!(rt.find("account-active-acc_work").is_some());
    assert!(rt.find("account-activate-acc_work").is_none(), "already active");
    // Make active: everywhere, and the list is read again after.
    press(&mut rt, "account-activate-acc_max");
    let (activated, command) = recorder.last();
    assert_eq!(
        command,
        Command::Account(credential::Command::Activate {
            id: credential::AccountId("acc_max".into()),
            on: credential::Where::Everywhere,
        })
    );
    answer(&mut rt, activated, Ok(Reply::Accepted));
    assert!(matches!(
        recorder.last().1,
        Command::Account(credential::Command::List)
    ));
    // A login that died signs in again into the same account.
    press(&mut rt, "account-again-acc_max");
    assert!(matches!(
        recorder.last().1,
        Command::Account(credential::Command::SignIn {
            account: Some(ref id),
            ref method,
            ..
        }) if id.as_str() == "acc_max" && method == "device"
    ));
    press(&mut rt, "sign-in-close");
    // Remove asks first, and says to revoke a key at the provider too.
    press(&mut rt, "account-manage-acc_work");
    press(&mut rt, "account-remove-ask");
    assert!(rt.find("account-remove").is_some());
    press(&mut rt, "account-remove-yes");
    let (removed, command) = recorder.last();
    assert_eq!(
        command,
        Command::Account(credential::Command::Remove {
            id: credential::AccountId("acc_work".into()),
        })
    );
    answer(&mut rt, removed, Ok(Reply::Accepted));
    assert!(rt.state.settings.accounts.sheet.is_none());
    assert!(matches!(
        recorder.last().1,
        Command::Account(credential::Command::List)
    ));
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
    press(&mut rt, "tool-transport-Local");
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
        "closes once the construct has it"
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
        "not until the construct says so"
    );
    answer(
        &mut rt,
        assigned,
        Ok(Reply::Settings(settings::Reply::Assignments {
            assignments: [("github".to_owned(), vec![Level::Global])].into(),
        })),
    );
    assert!(rt.state.tool_assigned_here("github"));
    press(&mut rt, "tool-manage-github");
    press(&mut rt, "tool-remove-github");
    assert_eq!(
        recorder.last().1,
        Command::Config(config::Command::McpDelete {
            name: "github".into()
        })
    );
}

/// Dogfood follow-ups (F3): the first account connected while new threads still use the free
/// fallback makes its first model the default, and the page says so. A model someone picked
/// first stays, including one picked while the change was on its way.
#[test]
fn the_first_account_makes_its_first_model_the_default_but_never_replaces_a_pick() {
    let is_set = |c: &Command| matches!(c, Command::Settings(settings::Command::Set { key, .. }) if key == "models.default");
    // The first account arrives where there was none: anthropic's first model becomes the default.
    let first = |rt: &mut Runtime<State>, recorder: &Recorder| {
        accounts_page(rt, recorder, Vec::new());
        rt.update(|s: &mut State, _| s.list_accounts());
        step(rt);
        let (list, _) = recorder.find(|c| matches!(c, Command::Account(credential::Command::List)));
        answer(
            rt,
            list,
            Ok(Reply::Account(credential::Reply::Accounts {
                accounts: vec![account("acc_work", "Work", credential::Kind::Key)],
            })),
        );
        // The machine's catalog again, now the account is there.
        let (providers, _) = recorder.last();
        assert!(matches!(
            recorder.last().1,
            Command::Provider(provider::Command::List { .. })
        ));
        answer(
            rt,
            providers,
            Ok(Reply::Provider(provider::Reply::Catalog { catalog: catalog() })),
        );
        recorder.find(|c| matches!(c, Command::Settings(settings::Command::Get)))
    };
    let (mut rt, recorder, _) = runtime(fleet);
    let (get, _) = first(&mut rt, &recorder);
    values(
        &mut rt,
        get,
        Values {
            rev: 4,
            ..Values::default()
        },
    );
    let (set, command) = recorder.find(is_set);
    assert_eq!(
        command,
        Command::Settings(settings::Command::Set {
            key: "models.default".into(),
            level: Level::Global,
            value: Some(json!("anthropic/claude")),
            expect: Some(4),
        })
    );
    let mut now = Values::default();
    now.put("models.default", Level::Global, Some(json!("anthropic/claude")));
    now.rev = 5;
    values(&mut rt, set, now);
    let line = rt.find("first-model").expect("the line shows");
    assert!(
        rt.elements().iter().any(|e| e.text.as_deref()
            == Some("New threads use claude. Change it in Settings, Providers and models.")),
        "{line:?}"
    );

    // A default already picked on the commander stays.
    let (mut rt, recorder, _) = runtime(fleet);
    let (get, _) = first(&mut rt, &recorder);
    let mut picked = Values::default();
    picked.put("models.default", Level::Global, Some(json!("anthropic/opus")));
    picked.rev = 4;
    values(&mut rt, get, picked);
    assert!(!recorder.0.lock().unwrap().iter().any(is_set));
    assert!(rt.find("first-model").is_none());

    // A pick made while the set was on its way refuses it; read again, the pick stays.
    let (mut rt, recorder, _) = runtime(fleet);
    let (get, _) = first(&mut rt, &recorder);
    values(
        &mut rt,
        get,
        Values {
            rev: 4,
            ..Values::default()
        },
    );
    let (set, _) = recorder.find(is_set);
    answer(
        &mut rt,
        set,
        Err(RpcError::new(ErrorCode::Conflict, "the settings changed")),
    );
    let (again, _) = recorder.find(|c| matches!(c, Command::Settings(settings::Command::Get)));
    let mut picked = Values::default();
    picked.put("models.default", Level::Global, Some(json!("anthropic/opus")));
    picked.rev = 5;
    values(&mut rt, again, picked);
    assert_eq!(recorder.0.lock().unwrap().iter().filter(|c| is_set(c)).count(), 1);
    assert!(rt.find("first-model").is_none());
}

// Export, import, backup (P3)

fn backups(names: &[&str], running: bool) -> ftll_protocol::backup::Status {
    use ftll_protocol::backup::{Backup, Reason, Status};
    Status {
        folder: "/data/commander/backups".into(),
        backups: names
            .iter()
            .enumerate()
            .map(|(i, name)| Backup {
                name: (*name).into(),
                at: 1_000_000 - i as i64,
                reason: Reason::Nightly,
                bytes: 4096,
            })
            .collect(),
        keep: 7,
        nightly: true,
        running,
        progress: None,
        error: None,
    }
}

fn status_reply(status: ftll_protocol::backup::Status) -> Result<Reply, RpcError> {
    Ok(Reply::Backup(ftll_protocol::backup::Reply::Status { status }))
}

#[test]
fn back_up_now_waits_on_the_commander_once_and_a_late_list_never_hides_it() {
    use ftll_protocol::backup::Command as Backup;
    let (mut rt, recorder, _) = runtime_sized(fleet, (1180.0, 1400.0));
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Backups));
    step(&mut rt);
    let (listed, _) = recorder.find(|c| matches!(c, Command::Backup(Backup::List)));
    // Until the commander answers, the page says it asks and offers the button.
    assert!(rt.find("backup-now").is_some());

    press(&mut rt, "backup-now");
    let (taking, command) = recorder.last();
    assert_eq!(command, Command::Backup(Backup::Now));
    // While ours is unanswered the button gives way to "Backing up", and asking again sends
    // nothing: the commander would only wait for the same backup.
    assert!(rt.find("backup-now").is_none(), "the button gave way");
    let sent = recorder.count();
    rt.update(|s: &mut State, _| s.back_up_now());
    step(&mut rt);
    assert_eq!(recorder.count(), sent);

    // The backup's answer lists it; the list asked before it, answered late, doesn't hide it.
    answer(&mut rt, taking, status_reply(backups(&["new", "old"], false)));
    assert!(rt.find("backup-new").is_some());
    // The copies share a minute and size. Their names distinguish the two Export actions.
    for name in ["new", "old"] {
        assert!(rt.elements().iter().any(|e| {
            e.text
                .as_deref()
                .is_some_and(|line| line.ends_with(&format!(" · {name}")))
        }));
    }
    assert!(rt.find("backup-now").is_some(), "the button is back");
    answer(&mut rt, listed, status_reply(backups(&["old"], false)));
    assert!(
        rt.find("backup-new").is_some(),
        "a late, older answer never replaces a newer one"
    );

    // A failed backup says why and reads the list again.
    press(&mut rt, "backup-now");
    let (failed, _) = recorder.last();
    let before = recorder.count();
    answer(
        &mut rt,
        failed,
        Err(RpcError::new(
            ErrorCode::Internal,
            "the disk is full. Free some space, then back up again",
        )),
    );
    assert!(rt.find("backups-error").is_some());
    assert_eq!(recorder.count(), before + 1);
    assert_eq!(recorder.last().1, Command::Backup(Backup::List));
}

#[test]
fn a_visible_backup_polls_once_per_answer_and_a_late_poll_never_restarts_it() {
    use ftll_protocol::backup::{Command as Backup, Progress};
    let (mut rt, recorder, _) = runtime(super::scenes::backups);
    press(&mut rt, "backup-now");
    let (taking, _) = recorder.find(|c| matches!(c, Command::Backup(Backup::Now)));
    let lists = || recorder.count_of(|c| matches!(c, Command::Backup(Backup::List)));
    rt.update(|s, tx| {
        super::poll(s, 1.0, tx);
        super::poll(s, 2.0, tx);
        super::poll(s, 2.6, tx);
        super::poll(s, 3.2, tx);
    });
    let (first, command) = recorder.last();
    assert_eq!(command, Command::Backup(Backup::List));
    assert_eq!(lists(), 1);
    let mut busy = backups(&["old"], true);
    busy.progress = Some(Progress {
        completed: 1,
        total: 3,
    });
    answer(&mut rt, first, status_reply(busy.clone()));
    assert_eq!(
        rt.state.settings.backups.status.as_ref().unwrap().progress,
        busy.progress
    );
    rt.update(|s, tx| {
        s.settings.query = Some(rune::TextEdit::new("search"));
        super::poll(s, 3.4, tx);
        s.settings.query = None;
        s.close_settings();
        super::poll(s, 4.0, tx);
        super::poll(s, 5.0, tx);
    });
    assert_eq!(lists(), 1);
    rt.update(|s, _| s.open_settings_page(Page::Backups));
    let (late, _) = recorder.find(|c| matches!(c, Command::Backup(Backup::List)));
    assert_eq!(lists(), 2);
    answer(&mut rt, taking, status_reply(backups(&["new"], false)));
    answer(&mut rt, late, status_reply(busy));
    assert!(!rt.state.settings.backups.running());
    assert!(rt.find("backup-new").is_some());
}

// Auto-updates (U7)
#[test]
fn settings_has_a_time_before_its_first_tick_and_stops_ticking_when_closed() {
    let (mut rt, _, _) = runtime(|s| {
        super::scenes::updates(s);
        s.sidebar.clock = None;
        s.settings.updates.status.as_mut().unwrap().channel = "nightly".into();
    });
    let texts = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let line = texts(&rt);
    assert!(line.contains("Up to date on Nightly. Checked at "), "{line}");
    assert!(!line.contains("Checked ."));
    rt.update(|s, _| {
        let status = s.settings.updates.status.as_mut().unwrap();
        status.checked.as_mut().unwrap().error = Some("offline".into());
    });
    step(&mut rt);
    rt.settle_all();
    let line = texts(&rt);
    assert!(line.contains("Couldn’t check Nightly at "), "{line}");
    assert!(!line.contains("Up to date on Nightly"));
    assert!(rt.state.settings.next_minute.is_some());
    rt.update(|s, tx| {
        assert!(super::poll(s, 61.0, tx));
        assert!(s.settings.clock.is_some());
        s.close_settings();
        super::poll(s, 62.0, tx);
        assert!(s.settings.next_minute.is_none());
        assert!(s.settings.clock.is_none());
    });
}

#[test]
fn settings_opens_the_selected_machine_in_the_map() {
    let (mut rt, _, _) = runtime(super::scenes::machines);
    rt.settle_all();
    press(&mut rt, "settings-machine-studio");
    rt.settle_all();
    assert!(rt.find("machine-art-studio").is_some());
    assert!(rt.find("map-side-close").is_some());
    assert!(!rt.state.sidebar.settings);
    rt.update(|s, _| s.open_settings_page(Page::Machines));
    step(&mut rt);
    rt.settle_all();
    press(&mut rt, "settings-machine-this-mac");
    rt.settle_all();
    assert_eq!(
        rt.state.fleet.map.selected,
        Some(crate::fleet::map::Node::Commander)
    );
    assert!(rt.find("machine-art-this-mac").is_some());
}

#[test]
fn update_preferences_change_the_construct_only_after_its_reply() {
    let (mut rt, sent, _) = runtime(super::scenes::updates);
    let mut state = rt.state.settings.commander.clone().unwrap();
    for (action, key, wanted) in [
        (
            "choice-updates.channel-Nightly",
            "updates.channel",
            json!("nightly"),
        ),
        ("choice-updates.window-At 3 AM", "updates.window", json!("night")),
        ("toggle-updates.auto", "updates.auto", json!(false)),
    ] {
        let before = state.resolve(key, None, None).value;
        press(&mut rt, action);
        let (request, command) = sent.last();
        assert_eq!(
            command,
            Command::Settings(settings::Command::Set {
                key: key.into(),
                level: Level::Global,
                value: Some(wanted.clone()),
                expect: Some(state.rev),
            })
        );
        assert_eq!(super::resolved(&rt.state, key).unwrap().value, before);
        assert!(super::saving(&rt.state, key, &Level::Global));
        state.put(key, Level::Global, Some(wanted.clone()));
        state.rev += 1;
        values(&mut rt, request, state.clone());
        assert_eq!(super::resolved(&rt.state, key).unwrap().value, wanted);
        assert!(rt.find(&format!("reset-{key}")).is_some());
    }
}

#[test]
fn fleet_review_pins_the_release_and_retries_only_the_failed_attempt() {
    use ftll_protocol::update::{self as wire, Progress, Target};
    let (mut rt, sent, _) = runtime_sized(super::scenes::updates_construct, (1440., 900.));
    rt.set_system_reduced_motion(true);
    rt.settle_all();
    let before_review = sent.count();
    press(&mut rt, "update-review");
    assert!(rt.find("review-construct").is_some());
    assert!(rt.find("review-app-dev_laptop").is_some());
    assert!(rt.find("review-satellite-this-mac").is_none());
    rt.update(|s, _| {
        s.settings
            .updates
            .status
            .as_mut()
            .unwrap()
            .available
            .as_mut()
            .unwrap()
            .version = "0.3.3".into()
    });
    step(&mut rt);
    assert!(
        rt.find("update-start").is_none(),
        "a new release needs a new review"
    );
    press(&mut rt, "update-close");
    assert_eq!(
        sent.count(),
        before_review,
        "reviewing and closing sends no command"
    );
    rt.update(|s, _| {
        s.settings
            .updates
            .status
            .as_mut()
            .unwrap()
            .available
            .as_mut()
            .unwrap()
            .version = "0.3.2".into()
    });
    step(&mut rt);
    press(&mut rt, "update-all-machines");
    press(&mut rt, "update-start");
    assert_eq!(
        sent.last().1,
        Command::Update(wire::Command::Fleet {
            version: "0.3.2".into()
        })
    );
    assert!(rt.find("update-start").is_none());

    let (mut rt, sent, _) = runtime_sized(super::scenes::updates_retry, (1440., 900.));
    rt.settle_all();
    let target = Target::Satellite {
        machine: "studio".into(),
    };
    press(&mut rt, "update-logs-satellite-studio");
    let (request, command) = sent.last();
    assert_eq!(
        command,
        Command::Update(wire::Command::Logs {
            version: "0.3.2".into(),
            target: target.clone()
        })
    );
    answer(
        &mut rt,
        request,
        Ok(Reply::Release(wire::Reply::Logs {
            entries: vec![wire::Transition {
                at: 1000,
                attempt: 2,
                progress: Progress::Failed {
                    reason: "No space left on device".into(),
                },
            }],
        })),
    );
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("No space left on device"))
    }));
    press(&mut rt, "update-retry-satellite-studio");
    let (request, command) = sent.last();
    assert_eq!(
        command,
        Command::Update(wire::Command::Retry {
            version: "0.3.2".into(),
            target,
            attempt: 2
        })
    );
    assert!(rt.find("update-retry-satellite-studio").is_none());
    let mut status = rt.state.settings.updates.status.clone().unwrap();
    let row = &mut status.fleet.as_mut().unwrap().participants[1];
    row.attempt += 1;
    row.progress = Progress::Waiting {
        threads: 2,
        builds: 0,
    };
    answer(
        &mut rt,
        request,
        Ok(Reply::Release(wire::Reply::Status {
            status: Box::new(status),
        })),
    );
    rt.settle_all();
    assert!(rt.find("update-retry-satellite-studio").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("2 threads")))
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(rt.state.settings.updates.review.is_none());
    assert!(rt.state.sidebar.settings);
}

#[test]
fn updates_check_then_update_now_waits_on_the_commander_and_a_late_status_never_wins() {
    use ftll_protocol::update::{self as wire, Available, Phase, Status};
    let reply = |status: Status| {
        Ok(Reply::Release(wire::Reply::Status {
            status: Box::new(status),
        }))
    };
    let status = |available: bool, phase: Phase| Status {
        channel: "stable".into(),
        auto: true,
        window: "idle".into(),
        current: "0.1.0".into(),
        available: available.then(|| Available {
            version: "0.1.1".into(),
            tag: "v0.1.1".into(),
            notes: "Fixes.".into(),
            published: None,
        }),
        phase,
        ..Status::default()
    };
    let (mut rt, recorder, _) = runtime_sized(fleet, (1180.0, 1400.0));
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Updates));
    step(&mut rt);
    let (read, _) = recorder.find(|c| matches!(c, Command::Update(wire::Command::Status)));

    // Nothing out yet: "Check now" asks once, and gives way while the look runs.
    press(&mut rt, "update-check");
    let (checked, command) = recorder.last();
    assert_eq!(command, Command::Update(wire::Command::Check));
    assert!(rt.find("update-check").is_none());
    let sent = recorder.count();
    rt.update(|s: &mut State, _| s.check_updates());
    step(&mut rt);
    assert_eq!(
        recorder.count(),
        sent,
        "a second press while one runs sends nothing"
    );

    // The look found 0.1.1: its notes show and "Update now" is offered. The first status,
    // answered late, doesn't take that away.
    answer(
        &mut rt,
        checked,
        reply(status(
            true,
            Phase::Ready {
                version: "0.1.1".into(),
            },
        )),
    );
    assert!(rt.find("update-notes-v0.1.1").is_some());
    assert!(rt.find("update-now").is_some());
    answer(&mut rt, read, reply(status(false, Phase::Idle)));
    assert!(
        rt.find("update-now").is_some(),
        "a late, older answer never replaces a newer one"
    );

    // "Update now" goes to the commander once; refused, the page says why.
    press(&mut rt, "update-now");
    let (now, command) = recorder.last();
    assert_eq!(command, Command::Update(wire::Command::Now));
    assert!(rt.find("update-now").is_none());
    answer(
        &mut rt,
        now,
        Err(RpcError::new(
            ErrorCode::Unsupported,
            "this construct runs a build from a checkout",
        )),
    );
    assert!(rt.find("updates-error").is_some());
    assert!(rt.find("update-now").is_some(), "the button is back");

    press(&mut rt, "update-now");
    let (again, _) = recorder.last();
    answer(
        &mut rt,
        again,
        reply(status(
            true,
            Phase::Waiting {
                version: "0.1.1".into(),
                running: 0,
                builds: 1,
            },
        )),
    );
    assert!(
        rt.find("update-control.state.Waiting for work to finish")
            .is_some()
    );
    assert!(rt.find("updates-error").is_none());
}

// Diagnostics (N3/S5)
#[test]
fn diagnostics_checks_each_online_machine_once_and_shows_what_doctor_found() {
    use ftll_protocol::machine::{self, Diagnosis, Finding};
    use ftll_protocol::setup::Verdict;
    let (mut rt, recorder, _) = runtime_sized(fleet, (1180.0, 1400.0));
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Diagnostics));
    step(&mut rt);
    let asked = |recorder: &Recorder, name: &str| {
        let sent = recorder.0.lock().unwrap();
        sent.iter()
            .filter(|c| {
                matches!(c, Command::Machine(machine::Command::Diagnose { machine: Some(m) }) if m.as_str() == name)
            })
            .count()
    };
    assert!(rt.find("diagnostics-store-checking").is_some());
    assert!(rt.find("diagnose-head-this-mac").is_none());
    press(&mut rt, "diagnostics-report");
    assert!(rt.find("diagnose-head-this-mac").is_some());
    assert_eq!(asked(&recorder, "this-mac"), 1);
    assert_eq!(asked(&recorder, "studio"), 1);
    assert_eq!(asked(&recorder, "pi"), 0, "an offline machine isn't asked");
    assert!(
        rt.find("diagnose-this-mac").is_none(),
        "Checking stands in for the button"
    );

    let (mac, _) = recorder.find(|c| {
        matches!(c, Command::Machine(machine::Command::Diagnose { machine: Some(m) }) if m.as_str() == "this-mac")
    });
    let finding = |verdict, sentence: &str| Finding {
        area: None,
        verdict,
        sentence: sentence.into(),
        fix: None,
    };
    answer(
        &mut rt,
        mac,
        Ok(Reply::Diagnosis {
            diagnosis: Diagnosis {
                machine: "this-mac".into(),
                at: 0,
                findings: vec![
                    finding(Verdict::Ok, "The data folder /Users/you/.ftll is writable."),
                    finding(Verdict::Fail, "OpenCode isn't on PATH."),
                ],
            },
        }),
    );
    assert!(rt.find("finding-this-mac-0").is_some() && rt.find("finding-this-mac-1").is_some());
    let failed = rt.find("finding-this-mac-1").unwrap().1;
    let fine = rt.find("finding-this-mac-0").unwrap().1;
    assert!(failed < fine, "the failure is listed first");

    let (studio, _) = recorder.find(|c| {
        matches!(c, Command::Machine(machine::Command::Diagnose { machine: Some(m) }) if m.as_str() == "studio")
    });
    let failed = Update::Failed {
        request: studio,
        command: None,
        error: RpcError::new(ErrorCode::Unreachable, "studio went offline"),
    };
    assert!(crate::motion::ui_beat(&rt.state, &failed));
    rt.update(move |s, tx| crate::motion::apply(s, failed, tx));
    step(&mut rt);
    assert_eq!(
        rt.state
            .settings
            .diagnostics
            .errors
            .get(&"studio".into())
            .map(String::as_str),
        Some("studio went offline")
    );
    assert!(rt.find("banner").is_none(), "the card already shows the error");

    // A fix FTLL can run sits beside its finding; once it is done, the machine is checked again.
    let (install, _) = {
        let fixable = Finding {
            fix: Some(machine::Remedy::InstallOpencode {
                version: "2.4.6".into(),
            }),
            ..finding(Verdict::Fail, "OpenCode is not on PATH.")
        };
        press(&mut rt, "diagnose-this-mac");
        let (id, _) = recorder.find(|c| {
            matches!(c, Command::Machine(machine::Command::Diagnose { machine: Some(m) }) if m.as_str() == "this-mac")
        });
        answer(
            &mut rt,
            id,
            Ok(Reply::Diagnosis {
                diagnosis: Diagnosis {
                    machine: "this-mac".into(),
                    at: 0,
                    findings: vec![fixable],
                },
            }),
        );
        assert_eq!(asked(&recorder, "this-mac"), 2);
        press(&mut rt, "fix-this-mac-0");
        recorder.find(|c| {
            matches!(c, Command::Update(ftll_protocol::update::Command::Opencode { machine, version })
                if machine.as_str() == "this-mac" && version == "2.4.6")
        })
    };
    press(&mut rt, "fix-this-mac-0");
    assert_eq!(
        recorder.count_of(|c| matches!(c, Command::Update(_))),
        1,
        "Installing… takes no second press"
    );
    // A check started during installation could return stale findings after it finishes.
    rt.update(|s: &mut State, _| s.diagnose_fleet());
    assert_eq!(asked(&recorder, "this-mac"), 2);
    answer(&mut rt, install, Ok(Reply::Accepted));
    assert_eq!(
        asked(&recorder, "this-mac"),
        3,
        "checked again once OpenCode is in"
    );

    // Check again: one more ask, and none while it is out.
    let id = recorder.find(|c| {
        matches!(c, Command::Machine(machine::Command::Diagnose { machine: Some(m) }) if m.as_str() == "this-mac")
    }).0;
    answer(
        &mut rt,
        id,
        Ok(Reply::Diagnosis {
            diagnosis: Diagnosis {
                machine: "this-mac".into(),
                at: 0,
                findings: vec![],
            },
        }),
    );
    press(&mut rt, "diagnose-this-mac");
    assert_eq!(asked(&recorder, "this-mac"), 4);
    rt.update(|s: &mut State, _| s.diagnose("this-mac".into()));
    assert_eq!(asked(&recorder, "this-mac"), 4, "one check at a time");
}

#[test]
fn diagnostics_saves_a_local_receiver_and_reset_stops_export() {
    let (mut rt, recorder, _) = runtime_sized(fleet, (1280.0, 1600.0));
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Diagnostics));
    step(&mut rt);
    let (get, _) = recorder.find(|c| matches!(c, Command::Settings(settings::Command::Get)));
    values(&mut rt, get, Values::default());
    press(&mut rt, "diagnostics-report");
    let key = "diagnostics.otlp_endpoint";
    let endpoint = "http://127.0.0.1:4318";
    rt.click("field-diagnostics.otlp_endpoint");
    rt.paste(endpoint);
    step(&mut rt);
    press(&mut rt, "save-diagnostics.otlp_endpoint");
    let (request, command) = recorder.last();
    assert!(matches!(command, Command::Settings(settings::Command::Set {
        key: name, level: Level::Global, value: Some(value), ..
    }) if name == key && value == endpoint));
    let mut saved = Values::default();
    saved.put(key, Level::Global, Some(endpoint.into()));
    saved.rev = 1;
    values(&mut rt, request, saved);
    press(&mut rt, "reset-diagnostics.otlp_endpoint");
    assert!(
        matches!(recorder.last().1, Command::Settings(settings::Command::Set {
        key: name, level: Level::Global, value: None, expect: Some(1)
    }) if name == key)
    );
}

#[test]
fn usage_drops_a_late_period_and_checks_the_revision_before_saving_prices() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::usage, (1280.0, 1000.0));
    let models = rt.state.settings.usage.models.clone().unwrap();
    let daily = rt.state.settings.usage.daily.clone();
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("2026-12-15 · 733680 in · 125671 out"))
    );
    press(&mut rt, "usage-prices");
    press(&mut rt, "price-model");
    press(&mut rt, "price-model-1");
    assert!(rt.find("price-editor").is_some());
    let before = sent.count();
    rt.update(|s, _| s.settings.commander.as_mut().unwrap().rev += 1);
    press(&mut rt, "price-save");
    assert_eq!(sent.count(), before);
    assert!(
        rt.state
            .settings
            .error
            .as_deref()
            .unwrap()
            .contains("Settings changed")
    );
    rt.update(|s, _| s.settings.commander.as_mut().unwrap().rev -= 1);
    press(&mut rt, "price-cancel");
    assert!(rt.state.settings.usage.edit.is_none());
    let next = rt.state.store.shell.projects[1].id.clone();
    let scroll = |rt: &mut Runtime<State>, key: &str| {
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_into_view(key);
        });
        step(rt);
    };
    scroll(&mut rt, "usage-next");
    press(&mut rt, "usage-next");
    assert_eq!(sent.last().1, Command::UsageLimits { project: next });
    scroll(&mut rt, "usage-period-Today");
    press(&mut rt, "usage-period-Today");
    let (first, cmd) = sent.last();
    assert_eq!(cmd, Command::Settings(settings::Command::Usage { days: 1 }));
    press(&mut rt, "usage-period-30 days");
    let (last, _) = sent.last();
    let result = |days| {
        Ok(Reply::Settings(settings::Reply::Usage {
            days,
            models: models.clone(),
            daily: daily.clone(),
        }))
    };
    answer(&mut rt, first, result(1));
    assert!(rt.state.settings.usage.models.is_none());
    assert!(rt.find("usage-chart").is_none());
    answer(&mut rt, last, result(30));
    assert!(rt.find("usage-day-2026-12-15").is_some());
    scroll(&mut rt, "price-edit-0");
    press(&mut rt, "price-edit-0");
    press(&mut rt, "price-save");
    assert!(rt.state.settings.error.is_some());
    for (i, rate) in ["3", "15", "0.3", "3.75"].into_iter().enumerate() {
        press(&mut rt, &format!("price-{i}"));
        rt.paste(rate);
        step(&mut rt);
    }
    press(&mut rt, "price-save");
    let (id, cmd) = sent.last();
    let Command::Settings(settings::Command::Set {
        key,
        level: Level::Global,
        value: Some(value),
        expect: Some(6),
    }) = cmd
    else {
        panic!("expected revision checked price")
    };
    assert_eq!(key, ftll_protocol::usage::PRICES);
    assert_eq!(value[0]["cache_read"], 0.3);
    rt.update(|s, _| s.load_usage(30));
    let prior = sent.last().0;
    let mut values = rt.state.settings.commander.clone().unwrap();
    values.put(&key, Level::Global, Some(value));
    values.rev += 1;
    answer(
        &mut rt,
        id,
        Ok(Reply::Settings(settings::Reply::Values { values })),
    );
    assert!(rt.state.settings.usage.edit.is_none());
    assert_ne!(sent.last().0, prior);
    answer(&mut rt, prior, result(30));
    assert!(rt.state.settings.usage.models.is_none());
    assert_eq!(
        sent.last().1,
        Command::Settings(settings::Command::Usage { days: 30 })
    );
    answer(
        &mut rt,
        sent.last().0,
        Ok(Reply::Settings(settings::Reply::Usage {
            days: 30,
            models: Vec::new(),
            daily: Vec::new(),
        })),
    );
    assert!(rt.find("usage-empty").is_some());
    assert!(rt.find("usage-day-2026-12-15").is_none());
    press(&mut rt, "price-inactive-0");
    press(&mut rt, "price-reset");
    assert!(matches!(
        sent.last().1,
        Command::Settings(settings::Command::Set {
            expect: Some(7),
            value: None,
            ..
        })
    ));
}

#[test]
fn idle_compaction_delay_reaches_the_satellite_and_zero_turns_it_off() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::threads, (1280.0, 1200.0));
    let key = "threads.idle_compact_minutes";
    press(&mut rt, "choose-threads.idle_compact_minutes");
    for minutes in (0..5).rev() {
        press(&mut rt, "less-threads.idle_compact_minutes");
        let (id, command) = sent.last();
        let mut next = rt.state.settings.commander.clone().unwrap();
        assert_eq!(
            command,
            Command::Settings(settings::Command::Set {
                key: key.into(),
                level: Level::Global,
                value: Some(json!(minutes)),
                expect: Some(next.rev),
            })
        );
        next.put(key, Level::Global, Some(json!(minutes)));
        next.rev += 1;
        assert_eq!(
            next.for_machine(&"home".into(), &[]).get(key, None),
            json!(minutes)
        );
        values(&mut rt, id, next);
    }
}

#[test]
fn slack_is_off_until_an_admin_turns_it_on() {
    let (mut rt, recorder, _) = runtime(super::scenes::slack);
    assert_eq!(super::resolved(&rt.state, "slack.enabled").unwrap().value, false);
    press(&mut rt, "toggle-slack.enabled");
    let (_, command) = recorder.last();
    assert!(matches!(
        &command,
        Command::Settings(settings::Command::Set { key, level: Level::Global, value: Some(v), .. })
            if key == "slack.enabled" && *v == true
    ));
}

#[test]
fn slack_names_page_and_save_ids_without_overwriting_manual_edits() {
    use settings::{SlackChoice, SlackList};
    let (mut rt, sent, _) = runtime(super::scenes::slack);
    assert!(rt.find("source-slack.team").is_none());
    press(&mut rt, "choose-slack.team");
    let old = sent.last().0;
    press(&mut rt, "choose-slack.channel");
    let (id, query) = sent.last();
    assert!(
        matches!(query, Command::Settings(settings::Command::SlackList { list: SlackList::Channels, cursor }) if cursor.is_empty())
    );
    let page = |id: &str, next: Option<String>| {
        Ok(Reply::Settings(settings::Reply::SlackList {
            choices: vec![SlackChoice {
                id: id.into(),
                name: "design".into(),
            }],
            next,
        }))
    };
    answer(&mut rt, old, page("T1", None));
    assert!(rt.find("slack-choice-T1").is_none());
    answer(&mut rt, id, page("C1", Some("more".into())));
    press(&mut rt, "slack-next");
    let (id, query) = sent.last();
    assert!(
        matches!(query, Command::Settings(settings::Command::SlackList { list: SlackList::Channels, cursor }) if cursor=="more")
    );
    answer(&mut rt, id, page("C2", None));
    press(&mut rt, "slack-choice-C2");
    let (id, set) = sent.last();
    assert!(
        matches!(set, Command::Settings(settings::Command::Set { key, value: Some(v), expect: Some(_), .. }) if key=="slack.channel" && v=="C2")
    );
    let mut changed = rt.state.settings.commander.clone().unwrap();
    changed.rev += 1;
    changed.put("slack.channel", Level::Global, Some(json!("C2")));
    values(&mut rt, id, changed);
    assert!(rt.find("source-text-slack.channel").is_none());
    press(&mut rt, "reset-slack.channel");
    assert!(
        matches!(sent.last().1, Command::Settings(settings::Command::Set { key, value: None, .. }) if key=="slack.channel")
    );
    press(&mut rt, "choose-slack.team");
    let old = sent.last().0;
    rt.click("field-slack.team");
    rt.paste("T123");
    step(&mut rt);
    answer(&mut rt, old, page("T1", None));
    assert!(rt.find("slack-choices").is_none());
    press(&mut rt, "save-slack.team");
    assert!(
        matches!(sent.last().1, Command::Settings(settings::Command::Set { key, value: Some(v), .. }) if key=="slack.team" && v=="T123")
    );
}

#[test]
fn language_changes_live_searches_spanish_and_keeps_the_command_ids() {
    use crate::keys::{Remembered, menu};
    use crate::theme::Language;
    let (mut rt, recorder, saved) = runtime(super::scenes::general);
    let before = menu::shown(&rt.state);
    rt.state.palette_refresh();
    let settings = |s: &State| {
        s.palette
            .items
            .iter()
            .find(|i| i.pick.is("action:settings.open"))
            .unwrap()
            .label
            .clone()
    };
    assert_eq!(settings(&rt.state), "Settings");
    let count = recorder.count();
    press(&mut rt, "choose-language");
    press(&mut rt, "interface-language-Español");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Buscar ajustes"))
    );
    rt.state.palette_refresh();
    assert_eq!(settings(&rt.state), "Ajustes");
    let after = menu::shown(&rt.state);
    assert!(after.iter().any(|i| i.title == "Nuevo hilo"));
    assert!(
        before
            .iter()
            .zip(&after)
            .all(|(a, b)| a.action == b.action && a.keys == b.keys)
    );
    assert_eq!(recorder.count(), count);
    let (name, saved) = saved.0.lock().unwrap().last().unwrap().clone();
    assert_eq!(name, ftll_client::userdata::WINDOW);
    assert_eq!(Remembered::parse(&saved).language, Language::Spanish);
    assert_eq!(
        Remembered::parse(r#"{"language":"unknown"}"#).language,
        Language::English
    );
    press(&mut rt, "settings-find");
    rt.click("settings-search");
    rt.paste("prefijo de rama");
    step(&mut rt);
    assert!(rt.find("result-git.branch_prefix").is_some());
    press(&mut rt, "settings-nav-general");
    press(&mut rt, "settings-find");
    rt.click("settings-search");
    rt.paste("idioma");
    step(&mut rt);
    press(&mut rt, "open-setting-interface-language");
    press(&mut rt, "choose-language");
    press(&mut rt, "interface-language-English");
    rt.state.palette_refresh();
    assert_eq!(settings(&rt.state), "Settings");
    assert_eq!(menu::shown(&rt.state), before);
}

#[test]
fn switching_a_cached_thread_preserves_authored_text_and_commands() {
    use crate::theme::Language;
    use ftll_protocol::TurnItemBody;
    let (mut rt, _, _) = runtime(|s| {
        crate::scenes::streaming(s);
        s.store.shell.projects[0].name = "Settings".into();
        let items = &mut s
            .store
            .threads
            .get_mut(s.selected.as_ref().unwrap())
            .unwrap()
            .items;
        if let TurnItemBody::UserMessage { text, .. } = &mut items[0].body {
            *text = "Send".into();
        }
        if let TurnItemBody::CommandExecution { command, .. } = &mut items[2].body {
            *command = "Open".into();
        }
    });
    for (lang, verb, action) in [
        (Language::English, "Ran", "Stop"),
        (Language::Spanish, "Ejecutó", "Detener"),
        (Language::English, "Ran", "Stop"),
    ] {
        rt.update(move |s: &mut State, _| s.set_language(lang));
        step(&mut rt);
        let els = rt.elements();
        for (key, en, es) in [
            ("rail-inbox", "Inbox", "Bandeja"),
            ("rail-threads", "Threads", "Hilos"),
            ("rail-search", "Search", "Buscar"),
            ("rail-machines", "Machines", "Equipos"),
            ("rail-settings", "Settings", "Ajustes"),
        ] {
            let button = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
            let caption = if lang == Language::Spanish { es } else { en };
            assert_eq!(button.label.as_deref(), Some(caption), "{key}");
            assert_eq!(button.help.as_deref(), Some(caption), "{key}");
        }
        for text in [verb, "Settings", "Send", "Open"] {
            assert!(
                els.iter().any(|e| e.text.as_deref() == Some(text)),
                "missing {text} in {lang:?}"
            );
        }
        assert!(
            els.iter().any(|e| e.label.as_deref() == Some(action)),
            "missing {action}"
        );
    }
}

#[test]
fn repository_layout_edits_stay_with_the_project_until_confirmed() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::worktrees, (1340.0, 1200.0));
    assert!(rt.find("source-text-worktrees.cleanup_archived_days").is_none());
    press(&mut rt, "choose-worktrees.new_threads");
    press(&mut rt, "choice-worktrees.new_threads-In a worktree");
    press(&mut rt, "reset-worktrees.new_threads");
    assert!(rt.find("reset-worktrees.new_threads").is_none());
    assert!(rt.find("repo-edit").is_none());
    press(&mut rt, "context-project-p-site");
    press(&mut rt, "repo-edit");
    rt.update(|s, _| {
        for name in ["store", "inventory", "auth", "billing", "design", "docs"] {
            let mut p = s.store.shell.projects[0].clone();
            p.id = name.into();
            p.name = name.into();
            s.store.shell.projects.push(p);
        }
    });
    press(&mut rt, "repo-add");
    press(&mut rt, "repo-search");
    rt.paste("not a project");
    step(&mut rt);
    assert!(rt.find("repo-add-p-ftll").is_none());
    press(&mut rt, "repo-search-clear");
    assert!(rt.find("repo-add-p-ftll").is_some());
    rt.paste("ftll");
    step(&mut rt);
    assert!(rt.find("repo-add-store").is_none());
    press(&mut rt, "repo-add-p-ftll");
    press(&mut rt, "repo-folder-p-ftll");
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.paste("website/nested");
    step(&mut rt);
    assert!(rt.find("repo-error").is_some());
    press(&mut rt, "repo-remove-p-ftll");
    press(&mut rt, "repo-add");
    press(&mut rt, "repo-add-p-ftll");
    press(&mut rt, "repo-folder-p-ftll");
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.paste("tools/client");
    step(&mut rt);
    press(&mut rt, "repo-save");
    let (id, cmd) = sent.last();
    let Command::Settings(settings::Command::Set {
        key,
        level,
        value: Some(value),
        expect: Some(6),
    }) = cmd
    else {
        panic!("layout not sent")
    };
    assert_eq!(key, settings::REPOSITORIES);
    assert_eq!(
        level,
        Level::Project {
            project: "p-site".into()
        }
    );
    assert_eq!(
        value,
        json!([{"project":"p-site","folder":"website"},{"project":"p-ftll","folder":"tools/client"}])
    );
    assert!(rt.find("repo-reset").is_none());
    let mut next = rt.state.settings.commander.clone().unwrap();
    next.put(&key, level.clone(), Some(value));
    next.rev += 1;
    values(&mut rt, id, next);
    assert!(rt.find("choose-worktrees.new_threads").is_none());
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.text.as_deref() == Some("2 repositories · Separate worktrees"))
            .count(),
        2,
        "both projects now have confirmed layouts"
    );
    press(&mut rt, "repo-edit");
    press(&mut rt, "repo-cancel");
    press(&mut rt, "repo-reset");
    assert!(
        matches!(sent.last().1,Command::Settings(settings::Command::Set {level:l, value:None, expect:Some(7),..}) if l==level)
    );

    // Zero overrides a global cleanup period. Reset must restore that period.
    rt.update(move |s: &mut State, _| {
        let values = s.settings.commander.as_mut().unwrap();
        let key = "worktrees.cleanup_archived_days";
        values.put(key, Level::Global, Some(json!(30)));
        values.put(key, level.clone(), Some(json!(0)));
    });
    step(&mut rt);
    press(&mut rt, "reset-worktrees.cleanup_archived_days");
    assert!(matches!(sent.last().1, Command::Settings(settings::Command::Set {
        key, level: Level::Project { .. }, value: None, ..
    }) if key == "worktrees.cleanup_archived_days"));

    let (mut full, _, _) = runtime_sized(super::scenes::repositories_limit, (1340.0, 1350.0));
    press(&mut full, "repo-add");
    assert!(full.find("repo-search").is_none());
    assert!(full.find("repo-limit").is_some());
}

// Portable secrets (K2)

#[test]
fn secrets_replace_with_a_wiped_secure_value_remove_on_the_second_press_and_drop_stale_answers() {
    use ftll_protocol::secret;
    let overview = |authorised| {
        Ok(Reply::Secret(secret::Reply::Overview(
            super::scenes::secrets_overview(authorised),
        )))
    };
    let (mut rt, recorder, _) = runtime_sized(fleet, (1180.0, 1400.0));
    rt.update(|s: &mut State, _| s.open_settings_page(Page::Secrets));
    step(&mut rt);
    let (first, _) = recorder.find(|c| matches!(c, Command::Secret(secret::Command::Overview)));
    // A moved commander the vault doesn't trust: the page says how to authorise it.
    answer(&mut rt, first, overview(false));
    assert!(rt.find("secrets-authorise").is_some());
    assert!(rt.find("secrets-previous-host").is_some());
    press(&mut rt, "secrets-check");
    let (check, command) = recorder.last();
    assert_eq!(command, Command::Secret(secret::Command::Overview));
    assert!(rt.find("secrets-previous-host").is_some());

    // Replace: a secure field, sent once, wiped before any answer.
    press(&mut rt, "secret-replace-provider/boat/api-key");
    assert!(rt.state.modal_sheet());
    assert!(rt.elements().iter().any(
        |e| e.key.as_deref() == Some("secret-replace-name") && e.text.as_deref() == Some("Boat API key")
    ));
    rt.click("secret-value");
    rt.paste("boat-fake-NEVERSHOWN");
    step(&mut rt);
    let value = &rt.state.settings.secrets.value;
    assert!(value.is_secure() && !format!("{value:?}").contains("NEVERSHOWN"));
    press(&mut rt, "secret-save");
    let (set, command) = recorder.last();
    let Command::Secret(secret::Command::Set {
        name,
        value,
        expect: None,
    }) = command
    else {
        panic!("expected secret.set");
    };
    assert_eq!(name, "provider/boat/api-key");
    assert!(value.expose() == "boat-fake-NEVERSHOWN");
    assert!(!rt.state.modal_sheet());
    assert!(rt.state.settings.secrets.value.text.is_empty() && rt.state.settings.secrets.replacing.is_none());

    // The set's answer is newer than the check's: a late check answer doesn't replace it.
    answer(&mut rt, set, overview(true));
    answer(&mut rt, check, overview(false));
    assert!(rt.find("secrets-authorise").is_none(), "the newer answer stays");
    assert!(rt.find("secrets-previous-host").is_none());

    // Remove asks once, then removes.
    let sent = recorder.count();
    press(&mut rt, "secret-remove-provider/slack/bot-token");
    assert_eq!(recorder.count(), sent, "the first press only asks");
    press(&mut rt, "secret-remove-provider/slack/bot-token");
    let (_, command) = recorder.last();
    assert!(
        matches!(command, Command::Secret(secret::Command::Remove { name, expect: None }) if name == "provider/slack/bot-token")
    );
}

#[test]
fn secrets_moved_needs_a_previous_helper_host_and_a_refusal() {
    use ftll_protocol::secret::{Reply as Answer, Status};
    let (mut rt, sent, _) = runtime(super::scenes::secrets_moved);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Verify your construct on Iris"))
    );
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("secrets-last-use")
            && e.text
                .as_deref()
                .is_some_and(|line| line.starts_with("studio · Last used "))
    }));
    let mut unknown = super::scenes::secrets_overview(false);
    unknown.previous_host = None;
    let mut locked = super::scenes::secrets_overview(false);
    locked.status = Status::Locked {
        hint: "Unlock the vault".into(),
    };
    let mut authorised = super::scenes::secrets_overview(true);
    authorised.previous_host = locked.previous_host.clone();
    for page in [unknown, locked, authorised] {
        let refused = page.status != Status::Ok;
        rt.update(|s, _| s.read_secrets());
        answer(&mut rt, sent.last().0, Ok(Reply::Secret(Answer::Overview(page))));
        assert!(rt.find("secrets-previous-host").is_none());
        assert_eq!(rt.find("secrets-authorise").is_some(), refused);
    }
}

#[test]
fn secrets_replacement_dismissals_wipe_the_field_and_return_keeps_the_agent_revision() {
    use ftll_protocol::secret;
    let (mut rt, sent, _) = runtime(super::scenes::secrets);
    let key = |rt: &mut Runtime<State>, key| {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        step(rt);
    };
    for close in ["secret-cancel", "secret-replace-dismiss", "escape"] {
        press(&mut rt, "secret-replace-DEPLOY_TOKEN");
        rt.click("secret-value");
        rt.paste("discard-fixture");
        step(&mut rt);
        assert!(!rt.state.settings.secrets.value.text.is_empty());
        if close == "escape" {
            key(&mut rt, Key::Escape);
        } else {
            press(&mut rt, close);
        }
        assert!(rt.state.settings.secrets.value.text.is_empty());
        assert!(rt.state.sidebar.settings && !rt.state.modal_sheet());
    }
    press(&mut rt, "secret-replace-DEPLOY_TOKEN");
    press(&mut rt, "secret-save");
    assert!(rt.find("secret-value-error").is_some());
    assert_eq!(sent.count_of(|c| matches!(c, Command::Secret(_))), 0);
    rt.click("secret-value");
    rt.paste("replace-fixture");
    step(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(
        matches!(sent.last().1,Command::Secret(secret::Command::Set {name,expect:Some(7),..}) if name=="DEPLOY_TOKEN")
    );
    assert_eq!(sent.count_of(|c| matches!(c, Command::Secret(_))), 1);
    assert!(rt.state.settings.secrets.value.text.is_empty() && !rt.state.modal_sheet());
}

#[test]
fn secrets_add_with_initial_access_wipes_on_save_cancel_and_navigation() {
    use ftll_protocol::secret::{self, Scope, Store};
    let (mut rt, sent, _) = runtime_sized(super::scenes::secrets, (1180.0, 1340.0));
    assert!(rt.find("secret-access-provider/boat/api-key").is_none());
    let fill = |rt: &mut Runtime<State>, name: &str| {
        press(rt, "secret-add");
        rt.click("secret-name");
        rt.paste(name);
        rt.click("secret-value");
        rt.paste("fake-canary-NEVERSHOWN");
        step(rt);
        assert!(rt.state.settings.secrets.value.is_secure());
    };
    fill(&mut rt, "DEPLOY_TOKEN");
    press(&mut rt, "secret-save");
    assert!(rt.find("secrets-error").is_some());
    assert_eq!(sent.count_of(|c| matches!(c, Command::Secret(_))), 0);
    press(&mut rt, "secret-cancel");
    assert!(rt.state.settings.secrets.value.text.is_empty());

    fill(&mut rt, "RELEASE");
    press(&mut rt, "secret-project-p-site");
    press(&mut rt, "secret-machine-studio");
    press(&mut rt, "secret-kind-worker");
    press(&mut rt, "secret-kind-worker");
    press(&mut rt, "secret-kind-pm");
    press(&mut rt, "secret-kind-pm");
    rt.click("secret-value");
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    step(&mut rt);
    let (id, command) = sent.last();
    assert!(
        matches!(command, Command::Secret(secret::Command::Create { name, value, scope })
        if name == "RELEASE" && value.expose() == "fake-canary-NEVERSHOWN" && scope == Scope {
            projects: vec!["p-site".into()], machines: vec!["studio".into()], kinds: vec!["worker".into()]
        })
    );
    assert!(rt.state.settings.secrets.value.text.is_empty());
    assert!(rt.find("secret-RELEASE").is_none());
    answer(&mut rt, id, Err(RpcError::new(ErrorCode::Conflict, "Name taken")));
    assert!(rt.find("secrets-error").is_some());
    fill(&mut rt, "RELEASE");
    press(&mut rt, "settings-all");
    press(&mut rt, "settings-go-general");
    assert!(rt.state.settings.secrets.value.text.is_empty());

    let (mut rt, sent, _) = runtime_sized(super::scenes::secrets_moved, (1180.0, 1400.0));
    press(&mut rt, "secrets-check");
    press(&mut rt, "secrets-use-vault");
    assert!(matches!(
        sent.last().1,
        Command::Secret(secret::Command::UseStore { store: Store::Vault })
    ));
    assert!(rt.find("secret-add").is_none(), "wait for the construct");
    rt.click("secrets-helper-command");
    rt.paste("example-helper --vault shared");
    step(&mut rt);
    press(&mut rt, "secrets-use-helper");
    assert!(
        matches!(sent.last().1, Command::Secret(secret::Command::UseStore {store: Store::Helper {argv}})
        if argv == ["example-helper", "--vault", "shared"])
    );
}

#[test]
fn secrets_access_binds_replies_to_the_open_editor_and_keeps_revoked_history() {
    use ftll_protocol::secret::{self, Scope, Use};
    let (mut rt, sent, _) = runtime_sized(super::scenes::secrets, (1180.0, 1280.0));
    let policy = |name: &str, scope| {
        Ok(Reply::Secret(secret::Reply::Policy {
            name: name.into(),
            revision: Some(7),
            scope,
            recent: vec![Use {
                at: crate::scenes::SCENE_EPOCH,
                machine: "studio".into(),
                thread: Some("t-copy".into()),
                project: Some("p-site".into()),
                kind: "worker".into(),
                action: "build".into(),
            }],
        }))
    };
    press(&mut rt, "secret-access-DEPLOY_TOKEN");
    let (first, _) = sent.last();
    press(&mut rt, "secret-cancel");
    press(&mut rt, "secret-access-DEPLOY_TOKEN");
    let (second, _) = sent.last();
    let mut scope = Scope {
        machines: vec!["retired".into()],
        ..Scope::default()
    };
    answer(&mut rt, second, policy("DEPLOY_TOKEN", Some(scope.clone())));
    assert!(rt.find("secret-machine-retired").is_some());
    assert!(rt.find("secret-use-0").is_some());
    press(&mut rt, "secret-machine-*");
    press(&mut rt, "secret-kind-captain");
    answer(&mut rt, first, policy("DEPLOY_TOKEN", Some(Scope::default())));
    press(&mut rt, "secret-save");
    let (save, command) = sent.last();
    scope.machines.clear();
    scope.kinds.push("captain".into());
    assert!(
        matches!(command, Command::Secret(secret::Command::SetScope { name, scope: asked, expect: 7 })
        if name == "DEPLOY_TOKEN" && asked == scope)
    );
    assert!(rt.find("secret-save").is_none());
    answer(&mut rt, save, policy("DEPLOY_TOKEN", Some(scope)));
    assert!(matches!(
        sent.last().1,
        Command::Secret(secret::Command::Overview)
    ));
    rt.click("secret-history-name");
    rt.paste("REVOKED");
    step(&mut rt);
    press(&mut rt, "secret-history");
    let (id, command) = sent.last();
    assert!(matches!(command, Command::Secret(secret::Command::Policy { name }) if name == "REVOKED"));
    answer(&mut rt, id, policy("REVOKED", None));
    assert!(rt.find("secret-use-0").is_some() && rt.find("secret-save").is_none());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(rt.find("secret-add").is_some());
}

// Worker tools (B1.6)
/// The grid writes the same machine settings the Machines tile does: a column's switch sets the
/// default everywhere, a cell sets one machine, "Use default" takes that back, and a machine that
/// can't have a tool says why and has no switch.
#[test]
fn worker_tools_set_defaults_and_overrides_and_rule_out_what_cant_run() {
    let (mut rt, sent, _) = runtime(super::scenes::worker_tools);
    let set = |sent: &Recorder| match sent.last().1 {
        Command::Settings(settings::Command::Set {
            key, level, value, ..
        }) => (key, level, value),
        other => panic!("{other:?}"),
    };
    press(&mut rt, "tools-default-3d");
    assert_eq!(
        set(&sent),
        ("fleet.3d".to_owned(), Level::Global, Some(json!(false))),
        "the column's switch is the default for every machine"
    );
    press(&mut rt, "tools-builds-studio-switch");
    assert_eq!(
        set(&sent),
        (
            "fleet.build".to_owned(),
            Level::Machine {
                machine: "studio".into()
            },
            Some(json!(false))
        ),
        "a cell is that machine alone"
    );
    press(&mut rt, "tools-3d-studio-reset");
    assert_eq!(
        set(&sent),
        (
            "fleet.3d".to_owned(),
            Level::Machine {
                machine: "studio".into()
            },
            None
        ),
        "Use default takes the machine's own value away"
    );
    assert!(
        rt.find("tools-3d-pi-why").is_some(),
        "the Pi says why it has no 3D"
    );
    assert!(
        rt.find("tools-3d-pi-switch").is_none(),
        "and has nothing to switch"
    );
    assert!(
        rt.find("tools-3d-this-mac-reset").is_none(),
        "this Mac follows the default"
    );
    // A count says what it counts, and its whole sentence is the tooltip and the label.
    let figure = |rt: &Runtime<State>, key: &str| -> Option<String> {
        let prefix = format!("{key}.");
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .find(|e| e.text.is_some() && e.key.as_deref().is_some_and(|k| k.starts_with(&prefix)))
            .and_then(|e| e.text)
    };
    assert_eq!(
        figure(&rt, "tools-builds-this-mac-figure").as_deref(),
        Some("1/2 busy")
    );
    assert_eq!(
        figure(&rt, "tools-devices-studio-figure").as_deref(),
        Some("1/6 leased")
    );
    assert_eq!(
        figure(&rt, "tools-3d-this-mac-figure").as_deref(),
        Some("1/2 open")
    );
    assert_eq!(
        figure(&rt, "tools-threads-this-mac-figure").as_deref(),
        Some("1 of 4 busy")
    );
    assert_eq!(
        figure(&rt, "tools-threads-studio-figure").as_deref(),
        Some("3 running")
    );
    press(&mut rt, "tools-threads-this-mac-switch");
    assert_eq!(
        set(&sent),
        (
            ftll_protocol::fleet::THREADS.into(),
            Level::Machine {
                machine: "this-mac".into()
            },
            Some(json!(false))
        )
    );
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("tools-builds-this-mac-figure"))
        .and_then(|e| e.label);
    assert_eq!(label.as_deref(), Some("Builds, 1 of 2 slots busy"));
    press(&mut rt, "tools-threads-this-mac-figure");
    press(&mut rt, "less-threads.slots");
    assert_eq!(
        set(&sent),
        (
            ftll_protocol::fleet::THREAD_SLOTS.into(),
            Level::Machine {
                machine: "this-mac".into()
            },
            Some(json!(3))
        )
    );
}

#[test]
fn each_login_only_shows_its_own_current_usage_and_never_switches_at_a_limit() {
    use credential::{Kind, Meter, Usage, Window};
    let (mut rt, recorder, _) = runtime(fleet);
    let mut work = account("acc_work", "Work", Kind::Oauth);
    work.active = true;
    let other = account("acc_other", "Personal", Kind::Oauth);
    accounts_page(&mut rt, &recorder, vec![work.clone(), other.clone()]);
    let usage = |c: &Command| matches!(c, Command::Account(credential::Command::Usage));
    let (request, _) = recorder.find(usage);
    let report = |account: &credential::Account, version, percent| Usage {
        id: account.id.clone(),
        version,
        meters: vec![Meter {
            window: Window::Weekly,
            reading: credential::Reading::Allowance {
                percent,
                limited: percent == 100,
            },
            resets_at: None,
        }],
    };
    let reply = |reports| Ok(Reply::Account(credential::Reply::Usage { reports }));
    answer(
        &mut rt,
        request,
        reply(vec![
            report(&work, work.version, 100),
            report(&other, other.version - 1, 92),
        ]),
    );
    let row = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .text
            .unwrap()
    };
    assert!(row(&rt, "account-usage-acc_work").contains("Limit reached"));
    assert_eq!(row(&rt, "account-usage-acc_other"), "Usage not reported");
    assert!(rt.find("account-active-acc_work").is_some());
    assert!(rt.find("account-active-acc_other").is_none());
    assert_eq!(
        recorder.count_of(|c| matches!(c, Command::Account(credential::Command::Activate { .. }))),
        0
    );
    rt.update(|s, _| s.list_accounts());
    let (list, _) = recorder.find(|c| matches!(c, Command::Account(credential::Command::List)));
    work.version += 1;
    answer(
        &mut rt,
        list,
        Ok(Reply::Account(credential::Reply::Accounts {
            accounts: vec![work.clone(), other.clone()],
        })),
    );
    let (request, _) = recorder.find(usage);
    answer(&mut rt, request, reply(vec![report(&other, other.version, 92)]));
    assert_eq!(row(&rt, "account-usage-acc_work"), "Usage not reported");
    assert!(row(&rt, "account-usage-acc_other").contains("Near limit"));
    rt.update(move |s, _| {
        s.sidebar.settings = false;
        crate::onboarding::scenes::accounts(s);
        s.settings.accounts.list = Some(vec![work, other]);
    });
    step(&mut rt);
    assert!(rt.find("ob-manage-acc_other").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("92% used")))
    );
}

#[test]
fn subscriptions_filter_the_same_accounts_without_changing_the_active_login() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::account_usage, (1440., 1100.));
    assert!(rt.find("account-acc_gateway").is_some());
    press(&mut rt, "account-subscriptions");
    assert!(rt.find("subscriptions-list").is_some());
    assert!(rt.find("account-acc_gateway").is_none() && rt.find("account-acc_work").is_none());
    assert!(rt.find("account-active-acc_chatgpt").is_some());
    assert!(rt.find("account-again-acc_pro").is_some());
    press(&mut rt, "account-manage-acc_chatgpt");
    assert!(rt.find("account-machines-acc_chatgpt").is_some());
    press(&mut rt, "account-done");
    press(&mut rt, "account-subscriptions");
    assert!(rt.find("account-acc_gateway").is_some());
    assert_eq!(
        sent.count_of(|c| matches!(c, Command::Account(credential::Command::Activate { .. }))),
        0
    );
}

#[test]
fn retry_an_expired_login_and_submit_a_masked_response_once() {
    let (mut rt, sent, _) = runtime(super::scenes::sign_in_expired);
    press(&mut rt, "sign-in-again");
    let (id, command) = sent.find(|c| matches!(c, Command::Account(credential::Command::SignIn { .. })));
    assert!(
        matches!(command,Command::Account(credential::Command::SignIn{integration,label:Some(label),..}) if integration=="openai" && label=="Work")
    );
    answer(
        &mut rt,
        id,
        Ok(Reply::Provider(provider::Reply::SignIn {
            sign_in: SignIn {
                machine: "this-mac".into(),
                provider: "openai".into(),
                attempt: "retry".into(),
                url: "https://example.org/device".into(),
                instructions: String::new(),
                code: None,
                paste: true,
                expires_at: 0,
            },
        })),
    );
    assert_eq!(rt.take_url_requests(), ["https://example.org/device"]);
    rt.click("sign-in-paste");
    rt.paste("single-use-response");
    step(&mut rt);
    assert!(
        rt.state
            .settings
            .providers
            .sign_in
            .as_ref()
            .unwrap()
            .code
            .is_secure()
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_ref().is_some_and(|t| t.contains("single-use-response")))
    );
    press(&mut rt, "sign-in-finish");
    rt.update(|s, _| s.submit_sign_in_code());
    assert!(
        rt.state
            .settings
            .providers
            .sign_in
            .as_ref()
            .unwrap()
            .code
            .text
            .is_empty()
    );
    assert_eq!(sent.count_of(|c|matches!(c,Command::Provider(provider::Command::SignInCode{code,attempt,..}) if code=="single-use-response" && attempt=="retry")),1);
    press(&mut rt, "sign-in-close");
    assert_eq!(
        sent.count_of(
            |c| matches!(c,Command::Provider(provider::Command::SignInCancel{attempt,..}) if attempt=="retry")
        ),
        1
    );
}

#[test]
fn choose_import_before_asking_for_local_accounts_and_only_send_the_checked_logins() {
    let (mut rt, sent, _) = runtime(super::scenes::accounts_choose);
    press(&mut rt, "account-path-Import");
    let local = |c: &Command| matches!(c, Command::Account(credential::Command::Local { .. }));
    assert_eq!(sent.count_of(local), 0);
    press(&mut rt, "account-continue");
    let (request, _) = sent.find(local);
    let entry = |id: &str| credential::Local {
        id: id.into(),
        integration: "openai".into(),
        label: id.into(),
        kind: credential::Kind::Oauth,
        active: false,
        unsupported: None,
    };
    answer(
        &mut rt,
        request,
        Ok(Reply::Account(credential::Reply::Local {
            machine: "this-mac".into(),
            credentials: vec![entry("personal"), entry("work")],
        })),
    );
    press(&mut rt, "import-personal");
    press(&mut rt, "account-submit");
    assert!(
        matches!(sent.last().1,Command::Account(credential::Command::Import{credentials,..}) if credentials==["work"])
    );
}

#[test]
fn manage_saves_the_name_then_the_selected_machines_and_retries_only_the_failed_edit() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::accounts_manage, (1440., 990.));
    rt.click("account-rename");
    rt.paste(" Team");
    step(&mut rt);
    press(&mut rt, "account-scope-studio");
    press(&mut rt, "account-scope-studio");
    press(&mut rt, "account-done");
    let rename = |c: &Command| matches!(c, Command::Account(credential::Command::Rename { .. }));
    let scope = |c: &Command| matches!(c, Command::Account(credential::Command::SetMachines { .. }));
    let (request, change) = sent.find(rename);
    assert!(
        matches!(change, Command::Account(credential::Command::Rename{id,label}) if id.as_str()=="acc_chatgpt" && label.contains("Team"))
    );
    assert_eq!(sent.count_of(scope), 0);
    rt.update(|s, _| s.submit_account_sheet());
    assert_eq!(sent.count_of(rename), 1);
    answer(&mut rt, request, Ok(Reply::Accepted));
    let (request, change) = sent.find(scope);
    assert!(
        matches!(change,Command::Account(credential::Command::SetMachines{id,scope:credential::Scope::Machines{machines}}) if id.as_str()=="acc_chatgpt" && machines==[ftll_protocol::MachineId::from("studio")])
    );
    answer(
        &mut rt,
        request,
        Err(RpcError::new(ErrorCode::Unreachable, "Try again.")),
    );
    assert!(rt.find("account-sheet-error").is_some());
    press(&mut rt, "account-done");
    assert_eq!(sent.count_of(rename), 1);
    assert_eq!(sent.count_of(scope), 2);
    answer(&mut rt, sent.find(scope).0, Ok(Reply::Accepted));
    assert!(rt.state.settings.accounts.sheet.is_none());
    assert_eq!(
        sent.count_of(|c| matches!(c, Command::Account(credential::Command::Activate { .. }))),
        0
    );
}

#[test]
fn new_server_waits_for_the_catalog_before_assigning_selected_machines() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::tools_add, (1440., 1100.));
    press(&mut rt, "tool-machine-studio");
    press(&mut rt, "tool-form-save");
    let (saved, command) = sent.last();
    assert!(
        matches!(command,Command::Config(config::Command::McpPut{server,..}) if matches!(server.transport,Transport::Remote{..}))
    );
    let assigned = |c: &Command| matches!(c, Command::Settings(settings::Command::McpAssign { .. }));
    assert_eq!(sent.count_of(assigned), 0);
    answer(
        &mut rt,
        saved,
        Err(RpcError::new(ErrorCode::Unreachable, "No reply.")),
    );
    assert!(rt.find("tool-form-error").is_some());
    assert_eq!(sent.count_of(assigned), 0);
    press(&mut rt, "tool-machine-this-mac");
    press(&mut rt, "tool-form-save");
    answer(
        &mut rt,
        sent.last().0,
        Ok(Reply::Config(config::Reply::Changed {
            rev: Rev(2),
            changed: true,
        })),
    );
    assert_eq!(sent.count_of(assigned), 1);
    let (id, command) = sent.find(assigned);
    assert!(
        matches!(command,Command::Settings(settings::Command::McpAssign{level:Level::Machine{machine},..}) if machine.as_str()=="this-mac")
    );
    let levels = vec![Level::Machine {
        machine: "this-mac".into(),
    }];
    answer(
        &mut rt,
        id,
        Ok(Reply::Settings(settings::Reply::Assignments {
            assignments: [("sentry".into(), levels.clone())].into_iter().collect(),
        })),
    );
    assert_eq!(sent.count_of(assigned), 2);
    let (id, command) = sent.find(assigned);
    assert!(
        matches!(command,Command::Settings(settings::Command::McpAssign{server,level:Level::Machine{machine},on:true}) if server=="sentry" && machine.as_str()=="studio")
    );
    answer(
        &mut rt,
        id,
        Err(RpcError::new(ErrorCode::Unreachable, "Offline.")),
    );
    assert!(rt.find("tools-error").is_some());
    assert!(!rt.state.settings.tools.busy.contains("sentry"));
    assert_eq!(rt.state.settings.tools.assignments["sentry"], levels);
}

#[test]
fn editing_a_server_cannot_replace_a_newer_revision() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::tools, (1350., 900.));

    press(&mut rt, "tool-manage-linear");
    press(&mut rt, "tool-edit-linear");
    assert!(rt.find("tool-form-name").is_none());
    rt.update(|s: &mut State, _| {
        let entry = s
            .settings
            .tools
            .servers
            .as_mut()
            .unwrap()
            .iter_mut()
            .find(|e| e.server.name == "linear")
            .unwrap();
        entry.revision = Rev(4);
    });
    press(&mut rt, "tool-form-save");
    assert!(matches!(
        sent.last().1,
        Command::Config(config::Command::McpPut {
            expect: config::Expect::At { revision: Rev(3) },
            ..
        })
    ));
}

#[test]
fn exporting_a_specific_backup_and_saving_it_requires_admin_and_a_local_choice() {
    use ftll_protocol::backup as wire;
    let (mut rt, recorder, _) = runtime_sized(super::scenes::backups, (1300., 1200.));
    let name = "20251206-030000-nightly".to_owned();
    let key = format!("backup-export-{name}");
    press(&mut rt, &key);
    let (request, command) = recorder.last();
    assert_eq!(
        command,
        Command::Backup(wire::Command::Export { name: name.clone() })
    );
    assert!(rt.find("backup-save-mac").is_none());
    let archive = wire::Archive {
        name: name.clone(),
        blob: ftll_client::blob_id(b"backup"),
        path: "/construct/exports/remote".into(),
        bytes: 6,
    };
    answer(
        &mut rt,
        request,
        Ok(Reply::Backup(wire::Reply::Exported {
            archive: archive.clone(),
        })),
    );
    press(&mut rt, "backup-save-mac");
    let suggested = format!("{name}.ftll-backup");
    assert_eq!(rt.file_dialog().unwrap().1.file_name.as_ref(), Some(&suggested));
    rt.resolve_file_dialog_handle(None).unwrap();
    step(&mut rt);
    assert!(recorder.1.lock().unwrap().is_empty());
    press(&mut rt, "backup-save-mac");
    let path = std::path::PathBuf::from("/chosen/backup.ftll-backup");
    rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_path(path.clone())))
        .unwrap();
    step(&mut rt);
    assert_eq!(*recorder.1.lock().unwrap(), vec![(archive, path)]);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Saved to this Mac"))
    );
    rt.update(|s, _| s.store.fleet.as_mut().unwrap().admin = false);
    step(&mut rt);
    assert!(rt.find(&key).is_none());
    assert!(rt.find("backup-save-mac").is_none());
}

#[test]
fn on_first_use_backups_exposes_retention_and_then_real_copy_progress() {
    let (mut rt, recorder, _) = runtime_sized(super::scenes::backups_first, (1300., 1000.));
    assert!(rt.find("backup-first").is_some());
    press(&mut rt, "backup-retention");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(rt.state.sidebar.settings);
    assert!(rt.find("backup-keep-options").is_none());
    press(&mut rt, "backup-retention");
    press(&mut rt, "backup-keep-30");
    assert!(matches!(
        recorder.last().1,
        Command::Settings(settings::Command::Set {
            key, value: Some(value), level: Level::Global, ..
        }) if key == "backups.keep" && value == 30
    ));
    press(&mut rt, "backup-now");
    assert!(rt.find("backup-running").is_some());
    assert!(rt.find("backup-first").is_none());
    rt.update(|s, _| s.settings.backups.status = Some(super::scenes::backups_status(true, None)));
    step(&mut rt);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("62%")));
}

#[test]
fn the_directory_switches_groups_and_search_returns_to_the_current_tab() {
    let (mut rt, _, _) = runtime(super::scenes::general);
    rt.set_system_reduced_motion(true);
    press(&mut rt, "settings-all");
    rt.key(KeyEvent {
        key: Key::Command('k'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    step(&mut rt);
    assert!(rt.find("palette-query").is_none());
    press(&mut rt, "settings-go-this-mac");
    press(&mut rt, "settings-nav-updates");
    press(&mut rt, "settings-all");
    rt.click("settings-filter");
    rt.paste("editor");
    step(&mut rt);
    step(&mut rt);
    assert!(rt.find("result-editor.default").is_some());
    let escape = || KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    };
    press(&mut rt, "settings-all");
    rt.key(escape());
    step(&mut rt);
    assert!(rt.find("settings-directory").is_none());
    assert!(rt.find("result-editor.default").is_some());
    rt.key(escape());
    step(&mut rt);
    assert!(rt.find("settings-page-updates").is_some());
}

#[test]
fn local_editor_and_thread_controls_stay_on_the_device() {
    let (mut rt, sent, saved) = runtime(super::scenes::general);
    rt.set_system_reduced_motion(true);
    let count = sent.count();
    press(&mut rt, "choose-editor.default");
    press(&mut rt, "choice-editor.default-Zed");
    assert!(rt.find("choice-editor.default-Zed").is_none());
    press(&mut rt, "settings-nav-threads");
    press(&mut rt, "toggle-threads.working");
    let kept = Values::device(&saved.0.lock().unwrap().last().unwrap().1);
    assert_eq!(kept.get("editor.default", &Level::Global), Some(&json!("zed")));
    assert_eq!(kept.get("threads.working", &Level::Global), Some(&json!(true)));
    assert_eq!(sent.count(), count);
    press(&mut rt, "choose-threads.settle_days");
    press(&mut rt, "more-threads.settle_days");
    assert!(matches!(
        sent.last().1,
        Command::Settings(settings::Command::Set {
            key, value: Some(value), level: Level::Global, ..
        }) if key == "threads.settle_days" && value == 15
    ));
}

#[test]
fn picking_a_project_keeps_its_own_model_draft() {
    let (mut rt, sent, _) = runtime(super::scenes::chat);
    let replace = |rt: &mut Runtime<State>, model: &str| {
        rt.click("field-models.default");
        rt.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        });
        rt.paste(model);
        step(rt);
    };
    let displayed = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("field-models.default"))
            .and_then(|e| e.text.clone())
            .expect("visible model field")
    };
    let draft = "anthropic/claude-opus";
    press(&mut rt, "context-project-p-site");
    replace(&mut rt, "incomplete");
    press(&mut rt, "save-models.default");
    assert_eq!(displayed(&rt), "incomplete");
    replace(&mut rt, draft);
    press(&mut rt, "settings-nav-threads");
    assert!(rt.find("context-project-p-site").is_none());
    press(&mut rt, "settings-nav-chat");
    press(&mut rt, "context-everywhere");
    assert_eq!(displayed(&rt), "opencode/big-pickle");
    let other = "opencode/flint";
    replace(&mut rt, other);
    press(&mut rt, "context-project-p-site");
    assert_eq!(displayed(&rt), draft);
    assert_eq!(
        sent.count_of(|c| matches!(c, Command::Settings(settings::Command::Set { .. }))),
        0
    );

    // A late answer for this project must leave the draft for all new threads alone.
    press(&mut rt, "save-models.default");
    let (id, command) = sent.last();
    assert!(matches!(command, Command::Settings(settings::Command::Set {
        key, level: Level::Project { project }, value: Some(value), ..
    }) if key == "models.default" && project.as_str() == "p-site" && value == draft));
    let mut next = rt.state.settings.commander.clone().unwrap();
    next.put(
        "models.default",
        rt.state.settings.context.clone(),
        Some(draft.into()),
    );
    next.rev += 1;
    press(&mut rt, "context-everywhere");
    values(&mut rt, id, next);
    assert_eq!(displayed(&rt), other);

    press(&mut rt, "context-machine-studio");
    let (list, command) = sent.last();
    assert_eq!(
        command,
        Command::Provider(provider::Command::List {
            machine: Some("studio".into())
        })
    );
    let mut studio = catalog();
    studio.machine = "studio".into();
    answer(
        &mut rt,
        list,
        Ok(Reply::Provider(provider::Reply::Catalog { catalog: studio })),
    );
    press(&mut rt, "suggest-models.default-anthropic/claude");
    assert!(matches!(sent.last().1, Command::Settings(settings::Command::Set {
        key, level: Level::Machine { machine }, value: Some(value), ..
    }) if key == "models.default" && machine.as_str() == "studio" && value == "anthropic/claude"));
}

#[test]
fn editing_a_prefix_across_scopes_keeps_drafts_and_late_replies_separate() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::source_control, (1440., 1250.));
    rt.set_system_reduced_motion(true);
    let replace = |rt: &mut Runtime<State>, text: &str| {
        press(rt, "field-git.branch_prefix");
        rt.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        });
        rt.paste(text);
        step(rt);
    };
    press(&mut rt, "context-project-p-site");
    replace(&mut rt, "review/");
    press(&mut rt, "context-machine-studio");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Example branch studio/diff-view"))
    );
    replace(&mut rt, "machine/");
    press(&mut rt, "context-project-p-site");
    press(&mut rt, "save-git.branch_prefix");
    let (id, command) = sent.last();
    let project = Level::Project {
        project: "p-site".into(),
    };
    assert_eq!(
        command,
        Command::Settings(settings::Command::Set {
            key: "git.branch_prefix".into(),
            level: project.clone(),
            value: Some(json!("review/")),
            expect: Some(6)
        })
    );
    let mut next = rt.state.settings.commander.clone().unwrap();
    next.put("git.branch_prefix", project, Some(json!("review/")));
    next.rev += 1;
    press(&mut rt, "context-machine-studio");
    values(&mut rt, id, next);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Example branch machine/diff-view"))
    );
    press(&mut rt, "context-everywhere");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Uses review/"))
    );
    press(&mut rt, "toggle-git.auto_pull");
    assert!(matches!(sent.last().1, Command::Settings(settings::Command::Set {
            key, level: Level::Global, value:Some(v), expect:Some(7)
        }) if key=="git.auto_pull" && v==true));
}

#[test]
fn changing_the_diff_layout_updates_the_sample_and_the_device_default() {
    let (mut rt, _, saved) = runtime(super::scenes::diffs);
    assert!(rt.find("diff-preview-unified").is_some());
    press(&mut rt, "choice-diffs.layout-Split");
    assert!(rt.state.git.split() && rt.find("diff-preview-split").is_some());
    let data = saved.0.lock().unwrap().last().unwrap().1.clone();
    assert_eq!(
        Values::device(&data).get("diffs.layout", &Level::Global),
        Some(&json!("split"))
    );
    rt.set_system_reduced_motion(true);
    press(&mut rt, "choice-diffs.layout-Unified");
    assert!(!rt.state.git.split());
    assert!(rt.find("diff-preview-unified").is_some());
    press(&mut rt, "settings-nav-worktrees");
    press(&mut rt, "choose-worktrees.cleanup_archived_days");
    press(&mut rt, "more-worktrees.cleanup_archived_days");
    assert!(super::saving(
        &rt.state,
        "worktrees.cleanup_archived_days",
        &Level::Global
    ));
}

#[test]
fn locked_vault_counts_only_blocked_references_and_recovers_on_check() {
    use ftll_protocol::secret;
    let (mut rt, sent, _) = runtime_sized(super::scenes::secrets_locked, (1440., 1100.));
    let words = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        words.contains(&format!("Unlock 1Password on {}", crate::scenes::EXAMPLE_HOST)),
        "{words}"
    );
    assert!(words.contains("can’t use 2 secrets"), "{words}");
    assert_eq!(words.matches("Vault locked").count(), 2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("secret-owner-provider/boat/api-key")
                && e.text.as_deref() == Some("boat"))
    );
    assert!(rt.find("secret-add-choose-vault").is_none());
    press(&mut rt, "secret-replace-provider/boat/api-key");
    press(&mut rt, "secret-remove-provider/slack/bot-token");
    assert!(!rt.state.settings.secrets.editing());
    press(&mut rt, "secrets-check");
    let (id, command) = sent.last();
    assert!(matches!(command, Command::Secret(secret::Command::Overview)));
    answer(
        &mut rt,
        id,
        Ok(Reply::Secret(secret::Reply::Overview(
            super::scenes::secrets_overview(true),
        ))),
    );
    rt.settle_all();
    assert!(rt.find("secrets-authorise").is_none());
    assert!(
        rt.find("secrets-left").is_some(),
        "Keychain still needs replacement"
    );
    let count = sent.count();
    press(&mut rt, "secret-add-choose-vault");
    assert!(rt.find("secrets-use-vault").is_some());
    press(&mut rt, "secrets-change");
    rt.settle_all();
    assert!(rt.find("secrets-options").is_none());
    assert_eq!(
        sent.count(),
        count,
        "opening the store options never changes the vault"
    );
}

#[test]
fn swarm_settings_open_every_projects_automations() {
    let (mut rt, sent, _) = runtime(super::scenes::swarms);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("3 scheduled across the fleet."))
    );
    press(&mut rt, "settings-automations");
    assert!(!rt.state.sidebar.settings);
    assert!(rt.state.hub.automations.open && rt.state.hub.automations.project.is_none());
    assert_eq!(sent.count_of(|command| matches!(command, Command::Hub(_))), 0);
}

#[test]
fn managing_a_machine_keeps_its_limits_separate_and_pairing_opens_the_real_sheet() {
    let (mut rt, sent, _) = runtime_sized(super::scenes::machines, (1440., 1450.));
    press(&mut rt, "context-machine-studio");
    press(&mut rt, "more-fleet.build_slots");
    assert_eq!(
        sent.last().1,
        Command::Settings(settings::Command::Set {
            key: ftll_protocol::fleet::BUILD_SLOTS.into(),
            level: Level::Machine {
                machine: "studio".into()
            },
            value: Some(json!(2)),
            expect: Some(6)
        })
    );
    press(&mut rt, "field-fleet.labels");
    rt.paste("fast");
    step(&mut rt);
    press(&mut rt, "context-machine-this-mac");
    assert!(rt.find("save-fleet.labels").is_none());
    press(&mut rt, "context-machine-studio");
    press(&mut rt, "save-fleet.labels");
    assert_eq!(
        sent.last().1,
        Command::Settings(settings::Command::Set {
            key: ftll_protocol::fleet::LABELS.into(),
            level: Level::Machine {
                machine: "studio".into()
            },
            value: Some(json!("fast")),
            expect: Some(6)
        })
    );
    press(&mut rt, "context-machine-studio");
    assert!(rt.find("more-fleet.build_slots").is_none());
    press(&mut rt, "settings-boat-manage");
    assert!(rt.find("settings-boat").is_some());
    press(&mut rt, "settings-boat-manage");
    press(&mut rt, "settings-fleet-defaults");
    press(&mut rt, "more-fleet.build_slots");
    assert!(matches!(
        sent.last().1,
        Command::Settings(settings::Command::Set {
            level: Level::Global,
            ..
        })
    ));
    press(&mut rt, "settings-pair");
    assert!(!rt.state.sidebar.settings && rt.state.machines.open && rt.state.machines.pair.is_some());
}

#[test]
fn notification_changes_wait_for_the_construct_and_quiet_hours_keep_the_saved_zone() {
    let (mut rt, sent, _) = runtime_sized(crate::queue::scenes::settings, (1440., 1280.));
    for (key, action, value) in [
        ("attention.mode", "choice-attention.mode-Quiet", json!("quiet")),
        (
            "attention.digest_minutes",
            "minutes-attention.digest_minutes-15",
            json!(15),
        ),
        (
            "attention.dedupe_minutes",
            "less-attention.dedupe_minutes",
            json!(9),
        ),
        (
            "attention.away_minutes",
            "minutes-attention.away_minutes-60",
            json!(60),
        ),
        ("attention.quiet_to", "save-attention.quiet_to", json!("08:30")),
    ] {
        let mut next = rt.state.settings.commander.clone().unwrap();
        press(&mut rt, &format!("choose-{key}"));
        if key == "attention.quiet_to" {
            press(&mut rt, "field-attention.quiet_to");
            rt.key(KeyEvent {
                key: Key::Command('a'),
                mods: Mods {
                    cmd: true,
                    ..Mods::default()
                },
            });
            rt.paste("08:30");
            step(&mut rt);
        }
        press(&mut rt, action);
        let (id, command) = sent.last();
        assert_eq!(
            command,
            Command::Settings(settings::Command::Set {
                key: key.into(),
                level: Level::Global,
                value: Some(value.clone()),
                expect: Some(next.rev)
            })
        );
        assert_ne!(super::resolved(&rt.state, key).unwrap().value, value);
        next.put(key, Level::Global, Some(value.clone()));
        next.rev += 1;
        values(&mut rt, id, next);
        assert_eq!(super::resolved(&rt.state, key).unwrap().value, value);
    }
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("8:30 AM")));
    assert_eq!(
        super::resolved(&rt.state, "attention.timezone").unwrap().value,
        "Europe/Berlin"
    );
    press(&mut rt, "settings-slack-manage");
    assert!(rt.find("choose-slack.team").is_some());
    press(&mut rt, "settings-slack-manage");
    assert!(rt.find("toggle-attention.quiet_hours").is_some());
}

#[test]
fn a_machine_keeps_its_own_text_and_custom_model_drafts() {
    let (mut rt, recorder, _) = runtime_sized(fleet, (1440., 1400.));
    providers_page(&mut rt, &recorder);
    press(&mut rt, "providers-text");
    rt.click("field-models.text");
    rt.paste("anthropic/test");
    step(&mut rt);
    press(&mut rt, "custom-open");
    rt.click("custom-model");
    rt.paste("anthropic/private");
    step(&mut rt);
    press(&mut rt, "catalog-scope");
    press(&mut rt, "context-machine-studio");
    assert_eq!(
        recorder.last().1,
        Command::Provider(provider::Command::List {
            machine: Some("studio".into())
        })
    );
    assert!(rt.state.settings.providers.catalog.is_none());
    assert!(!rt.state.settings.fields.contains_key("custom-model"));
    assert!(!rt.state.settings.fields.contains_key("models.text"));
    press(&mut rt, "catalog-scope");
    press(&mut rt, "context-everywhere");
    assert_eq!(rt.state.settings.fields["custom-model"].text, "anthropic/private");
    assert_eq!(rt.state.settings.fields["models.text"].text, "anthropic/test");
    press(&mut rt, "custom-open");
    press(&mut rt, "custom-add-go");
    assert!(
        matches!(recorder.last().1, Command::Settings(settings::Command::Set {
            key, level: Level::Global, value: Some(v), ..
        }) if key == "models.custom" && v[0]["id"] == "private")
    );
}

#[test]
fn diagnostics_needs_a_completed_store_check_for_every_online_machine() {
    use ftll_protocol::machine::FindingArea;
    use ftll_protocol::setup::Verdict;
    let (mut rt, recorder, _) = runtime_sized(super::scenes::diagnostics, (1400., 1200.));
    let visible =
        |rt: &Runtime<State>, word: &str| rt.elements().iter().any(|e| e.text.as_deref() == Some(word));
    assert!(visible(&rt, "LAN · 4 ms"));
    assert!(visible(&rt, "Passed"));
    assert!(visible(&rt, "Check Simlock on studio"));
    for (verdict, expected) in [
        (Some(Verdict::Fail), "Failed on studio"),
        (Some(Verdict::Note), "Not verified"),
        (None, "Not verified"),
    ] {
        rt.update(move |s, _| {
            let studio = s.settings.diagnostics.found.get_mut(&"studio".into()).unwrap();
            let store = studio
                .findings
                .iter_mut()
                .find(|f| f.area == Some(FindingArea::Store))
                .unwrap();
            if let Some(verdict) = verdict {
                store.verdict = verdict;
            } else {
                store.area = None;
            }
        });
        step(&mut rt);
        assert!(visible(&rt, expected), "{expected}");
    }
    press(&mut rt, "diagnostics-run");
    assert_eq!(
        recorder.count_of(|c| matches!(
            c,
            Command::Machine(ftll_protocol::machine::Command::Diagnose { .. })
        )),
        2
    );
    rt.update(|s, _| {
        s.apply(Update::Disconnected {
            reason: "offline".into(),
        })
    });
    step(&mut rt);
    assert!(visible(&rt, "Disconnected"));
    assert!(rt.find("diagnostics-connection-passed").is_none());
    assert!(rt.find("diagnostics-store-unverified").is_some());
    // Rune includes outgoing text in elements() until its exit completes.
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.text.as_deref() != Some("LAN · 4 ms") || e.exiting)
    );
    rt.settle_all();
    step(&mut rt);
    assert!(!visible(&rt, "LAN · 4 ms"));
}
