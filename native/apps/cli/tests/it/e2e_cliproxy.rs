//! A disposable CLIProxy, two logins for the same model and no hosted account.

use std::num::NonZeroU16;
use std::time::Duration;

use ftll_protocol::credential::{AccountId, Endpoint, EndpointModel, Kind, Secret, Value, Wanted};
use ftll_satellite::credentials::aliases::{Relay, Routes};
use serde_json::json;

use crate::e2e_two_satellites::accounts::{STAND_IN_KEY, stand_in};

const MODEL: &str = "gateway/stand-in";

fn login(id: &str, key: &str) -> Wanted {
    Wanted {
        id: AccountId(id.into()),
        integration: "gateway".into(),
        label: "Work".into(),
        kind: Kind::Key,
        version: 7,
        value: Value::key(key),
        active: id == "acc_b",
    }
}

fn endpoint() -> Endpoint {
    Endpoint {
        id: "gateway".into(),
        name: "Gateway".into(),
        base_url: "https://fixture.invalid/v1".into(),
        models: vec![EndpointModel {
            id: "stand-in".into(),
            name: String::new(),
        }],
    }
}

#[test]
fn pins_require_the_right_login_version_and_model_even_after_a_restart() {
    let a = login("acc_a", "account-a-canary");
    let b = login("acc_b", "account-b-canary");
    let endpoint = endpoint();
    let port = NonZeroU16::MIN;
    let relay = |login: &Wanted| Relay {
        account: login.id.clone(),
        version: login.version,
        port,
        token: Secret::new(ftll_link::pairing::new_token()),
    };
    let pair = || [(&a, &endpoint, relay(&a)), (&b, &endpoint, relay(&b))];
    let routes = Routes::compile(pair(), &Default::default()).unwrap();
    let ma = routes.model(&a.id, a.version, MODEL).unwrap();
    let mb = routes.model(&b.id, b.version, MODEL).unwrap();
    let alias = ma.split_once('/').unwrap().0;
    let token = routes.credential(alias).unwrap();
    assert_eq!(routes.authorize(&ma, token.expose()), Some((&a.id, 7)));
    assert!(routes.authorize(&mb, token.expose()).is_none());
    assert!(
        routes
            .authorize(&format!("{alias}/other"), token.expose())
            .is_none()
    );
    assert!(routes.model(&a.id, 6, MODEL).is_none());
    assert!(routes.model(&a.id, 7, "other/stand-in").is_none());
    assert!(routes.model(&a.id, 7, "gateway/missing").is_none());
    let restarted = Routes::compile(pair(), &Default::default()).unwrap();
    assert_eq!(restarted.model(&a.id, 7, MODEL).as_ref(), Some(&ma));
    assert!(restarted.authorize(&ma, token.expose()).is_none());
    assert!(Routes::compile(pair(), &[alias.to_owned()].into()).is_err());
    assert!(
        Routes::compile(
            [(&a, &endpoint, relay(&a)), (&a, &endpoint, relay(&a))],
            &Default::default()
        )
        .is_err()
    );
    assert!(Routes::compile([(&a, &endpoint, relay(&b))], &Default::default()).is_err());
    let providers = routes.providers(port);
    let public = serde_json::to_string(&providers).unwrap();
    let proxy = routes.config(port);
    for secret in ["account-a-canary", "account-b-canary", token.expose()] {
        assert!(!public.contains(secret) && !proxy.expose().contains(secret));
    }
    assert!(!public.contains(routes.proxy_key().expose()));
    let (name, id) = ma.split_once('/').unwrap();
    assert_eq!(providers[name]["models"][id]["modelID"], ma);
}

async fn relay(login: &Wanted, base: String, key: &str) -> Relay {
    let (url, token) = ftll_testkit::gateway::start(base, Secret::new(key), |_| {}).await;
    let port = reqwest::Url::parse(&url).unwrap().port().unwrap();
    Relay {
        account: login.id.clone(),
        version: login.version,
        port: NonZeroU16::new(port).unwrap(),
        token,
    }
}

#[tokio::test]
#[ignore = "needs CLIProxyAPI v8.1.31. Run scripts/e2e/cliproxy.sh"]
async fn a_refused_pin_does_not_retry_on_the_other_login() {
    let home = tempfile::tempdir().unwrap();
    let (base, seen) = stand_in(false).await;
    let a = login("acc_a", "expired");
    let b = login("acc_b", STAND_IN_KEY);
    let endpoint = endpoint();
    let routes = Routes::compile(
        [
            (&a, &endpoint, relay(&a, base.clone(), "expired").await),
            (&b, &endpoint, relay(&b, base, STAND_IN_KEY).await),
        ],
        &Default::default(),
    )
    .unwrap();
    let ma = routes.model(&a.id, a.version, MODEL).unwrap();
    let mb = routes.model(&b.id, b.version, MODEL).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = NonZeroU16::new(listener.local_addr().unwrap().port()).unwrap();
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let config = home.path().join("config.yaml");
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&config)
        .unwrap()
        .write_all(routes.config(port).expose().as_bytes())
        .unwrap();
    let mut command = tokio::process::Command::new(std::env::var_os("CLIPROXY_BIN").unwrap());
    command
        .env_clear()
        .env("HOME", home.path())
        .current_dir(home.path())
        .arg("-local-model")
        .arg("-config")
        .arg(config)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    drop(listener);
    let mut proxy = command.spawn().unwrap();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}/v1");
    let models = format!("{url}/models");
    let key = routes.proxy_key().expose();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            assert!(proxy.try_wait().unwrap().is_none(), "proxy exited");
            if let Ok(response) = http.get(&models).bearer_auth(key).send().await
                && let Ok(listed) = response.json::<serde_json::Value>().await
                && let Some(list) = listed["data"].as_array()
                && list.len() == 2
                && [&ma, &mb]
                    .iter()
                    .all(|m| list.iter().any(|entry| entry["id"] == m.as_str()))
            {
                break;
            }
        }
    })
    .await
    .expect("both prefixed models registered");
    assert_eq!(http.get(models).send().await.unwrap().status(), 401);
    let ask = async |model: &str| {
        http.post(format!("{url}/chat/completions"))
            .bearer_auth(key)
            .json(&json!({
                "model":model, "stream":true,"messages":[{"role":"user","content":"pong"}]
            }))
            .send()
            .await
            .unwrap()
    };
    assert!(!ask(ma.split_once('/').unwrap().1).await.status().is_success());
    assert!(seen.lock().unwrap().is_empty());
    let (refused, accepted) = tokio::join!(ask(&ma), ask(&mb));
    assert_eq!(refused.status(), 401);
    assert!(accepted.status().is_success());
    assert!(accepted.text().await.unwrap().contains("pong"));
    proxy.kill().await.unwrap();
    let mut charges = std::mem::take(&mut *seen.lock().unwrap());
    charges.sort();
    assert_eq!(
        charges,
        ["Bearer expired".to_owned(), format!("Bearer {STAND_IN_KEY}")]
    );
}

#[tokio::test]
#[ignore = "needs CLIProxyAPI v8.1.31. Run scripts/e2e/cliproxy.sh"]
async fn concurrent_pins_share_one_proxy_and_recover_with_fresh_credentials() {
    use ftll_opencode::watchdog::{self, Launch};
    use ftll_satellite::credentials::proxy::Supervisor;
    use std::sync::Arc;
    use tokio::time::timeout;
    let limit = Duration::from_secs(60);
    let binary = std::path::PathBuf::from(std::env::var_os("CLIPROXY_BIN").unwrap());
    let launch = Launch(vec![env!("CARGO_BIN_EXE_ftll").into(), "--watchdog".into()]);
    let (base, seen) = stand_in(false).await;
    let a = login("acc_a", STAND_IN_KEY);
    let endpoint = endpoint();
    let link = relay(&a, base, STAND_IN_KEY).await;
    let compile = || Routes::compile([(&a, &endpoint, link.clone())], &Default::default()).unwrap();
    let data = tempfile::tempdir().unwrap();
    let root = data.path().to_owned();
    let fake = root.join("wrong-binary");
    std::fs::write(&fake, b"not a release").unwrap();
    let wrong = Supervisor::new(root.clone(), fake, launch.clone(), compile());
    let err = timeout(limit, wrong.running()).await.unwrap().err().unwrap();
    assert!(err.to_string().contains("pinned release"), "{err}");
    wrong.stop().await.unwrap();
    let early = Supervisor::new(
        root.clone(),
        binary.clone(),
        Launch(vec!["/usr/bin/false".into()]),
        compile(),
    );
    assert!(timeout(limit, early.running()).await.unwrap().is_err());
    early.stop().await.unwrap();

    let supervisor = Supervisor::new(root.clone(), binary.clone(), launch.clone(), compile());
    let race = async || {
        let (a, b) = tokio::try_join!(supervisor.running(), supervisor.running()).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        a
    };
    let first = timeout(limit, race()).await.unwrap();
    let rival = Supervisor::new(root.clone(), binary, launch, compile());
    let err = timeout(limit, rival.running()).await.unwrap().err().unwrap();
    assert!(err.to_string().contains("another proxy"), "{err}");
    rival.stop().await.unwrap();
    let model = first.routes().model(&a.id, a.version, MODEL).unwrap();
    let alias = model.split_once('/').unwrap().0;
    let key = first.routes().credential(alias).unwrap().expose();
    let body = json!({"model":model,"stream":true,"messages":[{"role":"user","content":"pong"}]});
    let ask = async |running: &ftll_satellite::credentials::proxy::Running, token: &str| {
        let reply = running.complete(token, &body).await.unwrap();
        assert!(reply.status().is_success());
        assert!(reply.text().await.unwrap().contains("pong"));
    };
    timeout(limit, ask(&first, key)).await.unwrap();
    assert!(watchdog::signal_group(first.pid(), "-KILL"));
    timeout(limit, first.stopped()).await.unwrap();
    let second = timeout(limit, race()).await.unwrap();
    assert_ne!(first.pid(), second.pid());
    assert!(first.complete(key, &body).await.is_err());
    assert!(second.complete(key, &body).await.is_err());
    timeout(
        limit,
        ask(&second, second.routes().credential(alias).unwrap().expose()),
    )
    .await
    .unwrap();
    timeout(limit, supervisor.stop()).await.unwrap().unwrap();
    timeout(limit, second.stopped()).await.unwrap();
    assert!(!watchdog::group_alive(second.pid()));
    assert_eq!(std::fs::read_dir(root.join("cliproxy")).unwrap().count(), 0);
    assert_eq!(*seen.lock().unwrap(), vec![format!("Bearer {STAND_IN_KEY}"); 2]);
}

/// The subprocess owns the watchdog just as a satellite does. Kill it
/// without running destructors, then reuse that machine's data directory.
#[tokio::test]
#[ignore = "needs CLIProxyAPI v8.1.31. Run scripts/e2e/cliproxy.sh"]
async fn the_proxy_dies_with_its_owner_and_the_next_launch_cleans_up() {
    use ftll_opencode::watchdog::{self, Launch};
    use ftll_satellite::credentials::proxy::Supervisor;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::time::timeout;

    let limit = Duration::from_secs(60);
    let start = |data| {
        let a = login("acc_a", STAND_IN_KEY);
        let relay = Relay {
            account: a.id.clone(),
            version: a.version,
            port: NonZeroU16::MIN,
            token: Secret::new(ftll_link::pairing::new_token()),
        };
        let routes = Routes::compile([(&a, &endpoint(), relay)], &Default::default()).unwrap();
        Supervisor::new(
            data,
            std::env::var_os("CLIPROXY_BIN").unwrap().into(),
            Launch(vec![env!("CARGO_BIN_EXE_ftll").into(), "--watchdog".into()]),
            routes,
        )
    };
    if let Some(data) = std::env::var_os("FTLL_TEST_PROXY_OWNER") {
        let proxy = start(data.into());
        let running = proxy.running().await.unwrap();
        println!("ready={}", running.pid());
        timeout(limit, running.stopped())
            .await
            .expect("parent did not terminate the owner");
        panic!("proxy exited before its owner");
    }

    let data = tempfile::tempdir().unwrap();
    let mut owner = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "e2e_cliproxy::the_proxy_dies_with_its_owner_and_the_next_launch_cleans_up",
            "--ignored",
            "--nocapture",
        ])
        .env("FTLL_TEST_PROXY_OWNER", data.path())
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(owner.stdout.take().unwrap()).lines();
    let pid = timeout(limit, async {
        loop {
            let line = lines
                .next_line()
                .await
                .unwrap()
                .expect("owner quit before readiness");
            if let Some((_, pid)) = line.split_once("ready=") {
                break pid.parse::<u32>().unwrap();
            }
        }
    })
    .await
    .unwrap();
    let root = data.path().join("cliproxy");
    let old = std::fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    assert!(old.join("config.yaml").is_file());
    assert!(watchdog::group_alive(pid));
    owner.kill().await.unwrap();
    timeout(limit, async {
        let mut check = tokio::time::interval(Duration::from_millis(50));
        while watchdog::group_alive(pid) {
            check.tick().await;
        }
    })
    .await
    .expect("proxy survived its owner");
    let fresh = start(data.path().to_owned());
    let running = timeout(limit, fresh.running()).await.unwrap().unwrap();
    assert!(!old.exists());
    assert!(watchdog::group_alive(running.pid()));
    timeout(limit, fresh.stop()).await.unwrap().unwrap();
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}
