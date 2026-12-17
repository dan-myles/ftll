//! Only the login the Construct sent may pay for a turn, even on a satellite
//! whose parent shell has a key for that provider.

use ftll_protocol::{Command, Reply, RunOutcome, credential, provider};
use ftll_testkit::Client;
use serde_json::json;

use super::{Up, WAIT, home_online, local_auth};
use crate::e2e_delegate::{command, finished};
use crate::e2e_two_satellites::accounts::{STAND_IN_KEY, stand_in};

const VARIABLE: &str = "BILLING_FIXTURE_LOGIN";
const CANARY: &str = "sk-fixture-inherited";

#[tokio::test]
#[ignore = "needs OpenCode 2.x on PATH. Run scripts/e2e/opencode-env.sh"]
async fn a_turn_uses_the_stored_login_and_never_the_satellites_environment() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let folder = root.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let (url, seen) = stand_in(false).await;
    let config = data.join("satellite/opencode/config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    // Even a name normally inherited for locale settings becomes a credential here.
    let contents = json!({"providers":{"billing":{
        "name":"Billing", "package":"@ai-sdk/openai-compatible",
        "env":[VARIABLE,"LC_MESSAGES"], "settings":{"baseURL":url}, "models":{"stand-in":{"name":"Stand-in"}}
    }}});
    std::fs::write(&config, contents.to_string()).unwrap();
    let up = Up::start_with(&data, |cmd| {
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", root.path())
            .env("FTLL_DATA_DIR", &data)
            .env("FTLL_CONFIG_DIR", root.path().join("config"))
            .env("FTLL_KEYCHAIN", "file")
            .env("FTLL_UPDATE_SOURCE", "http://127.0.0.1:9")
            .env("OPENCODE_CONFIG", config)
            .env("LC_MESSAGES", CANARY)
            .env(VARIABLE, CANARY);
    })
    .unwrap();
    let auth = local_auth(&data.join("commander"));
    let mut app = Client::connect_as(up.addr, Some(auth.clone())).await;
    home_online(&mut app).await;
    let Reply::Provider(provider::Reply::Catalog { catalog }) = command(
        &mut app,
        Command::Provider(provider::Command::List { machine: None }),
    )
    .await
    else {
        panic!("catalog")
    };
    let billing = catalog
        .providers
        .iter()
        .find(|p| p.id == "billing")
        .expect("fixture provider");
    assert!(billing.accounts.is_empty());
    assert!(
        billing
            .methods
            .iter()
            .flat_map(|m| &m.env)
            .any(|name| name == VARIABLE)
    );
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    for stored in [false, true] {
        if stored {
            app.command(Command::Account(credential::Command::AddKey {
                integration: "billing".into(),
                label: "Work".into(),
                key: credential::Secret::new(STAND_IN_KEY),
                scope: Default::default(),
            }))
            .await
            .unwrap();
            tokio::time::timeout(WAIT, async {
                loop {
                    let Reply::Account(credential::Reply::Accounts { accounts }) = app
                        .command(Command::Account(credential::Command::List))
                        .await
                        .unwrap()
                    else {
                        panic!("accounts")
                    };
                    if accounts.iter().any(|a| {
                        a.machines
                            .iter()
                            .any(|m| m.applied == credential::Applied::Applied)
                    }) {
                        break;
                    }
                }
            })
            .await
            .expect("the satellite installed the login");
        }
        let Reply::Thread { thread } = app
            .command(Command::ThreadCreate {
                project: project.id.clone(),
                title: Some("Check billing".into()),
                model: Some("billing/stand-in".into()),
                workspace: Default::default(),
            })
            .await
            .unwrap()
        else {
            panic!("thread")
        };
        app.command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "Reply with pong".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
        let answer = tokio::time::timeout(WAIT, finished(up.addr, &auth, &thread.id))
            .await
            .unwrap();
        let headers = std::mem::take(&mut *seen.lock().unwrap());
        assert!(
            headers.iter().all(|h| !h.contains(CANARY)),
            "the provider received the shell key"
        );
        if stored {
            assert_eq!(answer.outcome, RunOutcome::Completed);
            assert_eq!(answer.said.trim(), "pong");
            assert!(headers.iter().any(|h| h == &format!("Bearer {STAND_IN_KEY}")));
        } else {
            assert!(matches!(answer.outcome, RunOutcome::Failed { .. }));
        }
    }
    up.stop();
}
