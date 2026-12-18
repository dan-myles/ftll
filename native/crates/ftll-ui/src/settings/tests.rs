use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::credential;
use ftll_protocol::provider::{self, SignIn};
use ftll_protocol::settings::Page;
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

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

fn fleet(s: &mut State) {
    crate::machines::scenes::fleet_projects(s);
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
