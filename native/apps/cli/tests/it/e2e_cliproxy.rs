//! A disposable CLIProxy, two logins for the same model and no hosted account.

use std::num::NonZeroU16;
use std::time::Duration;

use ftll_protocol::credential::{AccountId, Endpoint, EndpointModel, Kind, Secret, Value, Wanted};
use ftll_satellite::credentials::aliases::{Relay, Routes};
use ftll_satellite::credentials::proxy::Binary;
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
    let binary = Binary::File(std::env::var_os("CLIPROXY_BIN").unwrap().into());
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
    let wrong = Supervisor::new(root.clone(), Binary::File(fake), launch.clone(), compile());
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
            Binary::File(std::env::var_os("CLIPROXY_BIN").unwrap().into()),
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

#[tokio::test]
#[ignore = "needs OpenCode and CLIProxyAPI v8.1.31. Run scripts/e2e/cliproxy.sh"]
async fn only_the_owning_alias_can_send_through_both_listeners() {
    use ftll_opencode::{Server, ServerConfig, watchdog::Launch};
    use ftll_satellite::credentials::gateway::Gateway;
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let (base, seen) = stand_in(false).await;
    let a = Wanted {
        kind: Kind::Endpoint,
        ..login("acc_a", STAND_IN_KEY)
    };
    let b = Wanted {
        kind: Kind::Endpoint,
        ..login("acc_b", "second-account-canary")
    };
    let mut endpoint = endpoint();
    endpoint.base_url = base.clone();
    let redirect = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut other = endpoint.clone();
    other.base_url = format!("http://{}/v1", redirect.local_addr().unwrap());
    let launch = Launch(vec![env!("CARGO_BIN_EXE_ftll").into(), "--watchdog".into()]);
    let gateway = Gateway::start(
        root.to_owned(),
        Binary::File(std::env::var_os("CLIPROXY_BIN").unwrap().into()),
        launch.clone(),
        &[(&a, &endpoint), (&b, &other)],
        &Default::default(),
    )
    .await
    .unwrap();
    let routes = gateway.routes();
    let ma = routes.model(&a.id, a.version, MODEL).unwrap();
    let mb = routes.model(&b.id, b.version, MODEL).unwrap();
    let alias = ma.split_once('/').unwrap().0;
    let token = routes.credential(alias).unwrap().expose();
    let providers = gateway.providers();
    let url = providers[alias]["settings"]["baseURL"].as_str().unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap();
    let ask = |model: &str| {
        client
            .post(format!("{url}/chat/completions"))
            .json(&json!({"model":model,"stream":true,"messages":[{"role":"user","content":"ping"}]}))
    };
    for request in [
        ask(&ma),
        ask(&mb).bearer_auth(token),
        ask(&ma).bearer_auth(routes.proxy_key().expose()),
        ask(&ma).bearer_auth(token).bearer_auth(token),
    ] {
        assert_eq!(request.send().await.unwrap().status(), 401);
    }
    assert_eq!(
        client
            .get(format!("{url}/models"))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let proxy_config: serde_json::Value =
        serde_json::from_str(routes.config(NonZeroU16::MIN).expose()).unwrap();
    let group = &proxy_config["api-keys"]["openai-compatibility"][0];
    let exit = group["base-url"].as_str().unwrap();
    for (auth, model) in [
        (token, "stand-in"),
        (group["keys"][0]["api-key"].as_str().unwrap(), "other"),
    ] {
        assert_eq!(
            client
                .post(format!("{exit}/chat/completions"))
                .bearer_auth(auth)
                .json(&json!({"model":model}))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    let bounce = async {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (mut socket, _) = redirect.accept().await.unwrap();
        let mut lines = BufReader::new(&mut socket).lines();
        assert_eq!(
            lines.next_line().await.unwrap().unwrap(),
            "POST /v1/chat/completions HTTP/1.1"
        );
        let mut auth = false;
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.is_empty() {
                break;
            }
            assert!(!line.to_ascii_lowercase().starts_with("x-forwarded-host:"));
            auth |= line.eq_ignore_ascii_case("authorization: Bearer second-account-canary");
        }
        assert!(auth);
        socket.write_all(format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {base}/chat/completions\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    };
    let key_b = routes.credential(mb.split_once('/').unwrap().0).unwrap();
    let request = ask(&mb)
        .header("x-forwarded-host", "example.invalid")
        .bearer_auth(key_b.expose())
        .send();
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(request, bounce) })
        .await
        .unwrap();
    assert!(!reply.unwrap().status().is_success());
    assert!(seen.lock().unwrap().is_empty());

    let config = root.join("config.json");
    std::fs::write(&config, json!({"providers":providers}).to_string()).unwrap();
    let mut env = ftll_opencode::approvals::isolation(root);
    env.push(("OPENCODE_CONFIG".into(), config.into()));
    let (server, oc) = Server::start(&ServerConfig {
        env,
        watchdog: launch,
        ..Default::default()
    })
    .await
    .unwrap();
    ftll_opencode::credentials::run(&oc, gateway.credential(alias).unwrap())
        .await
        .unwrap();
    let session = oc
        .create_session(
            root.to_str().unwrap(),
            &ftll_backend::SessionConfig {
                model: Some(ma),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(60), oc.generate(&session, "Reply with pong"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.text.trim(), "pong");
    assert_eq!(*seen.lock().unwrap(), [format!("Bearer {STAND_IN_KEY}")]);
    server.stop(Duration::from_secs(60)).await;
    fn scan(dir: &std::path::Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                scan(&entry.path());
            } else if entry.file_type().unwrap().is_file() && entry.file_name() != "cli-proxy-api" {
                let data = std::fs::read(entry.path()).unwrap();
                for canary in [STAND_IN_KEY, "second-account-canary"] {
                    assert!(
                        !data.windows(canary.len()).any(|w| w == canary.as_bytes()),
                        "secret in {:?}",
                        entry.path()
                    );
                }
            }
        }
    }
    scan(root);
    gateway.stop().await.unwrap();
}

#[tokio::test]
#[ignore = "needs OpenCode and CLIProxyAPI v8.1.31. Run scripts/e2e/cliproxy.sh"]
async fn vault_changes_replace_live_aliases_and_removal_closes_both_hops() {
    use ftll_backend::{Backend, CredentialAnswer, CredentialOp, SessionConfig, StartSession};
    use ftll_opencode::{OpenCode, ServerConfig, watchdog::Launch};
    use ftll_protocol::{
        MachineId,
        credential::{Push, push_hash},
    };
    use ftll_satellite::{Orchestrator, credentials::Credentials, loadout, server::Blobs, store::Store};
    use std::sync::Arc;
    use tokio::time::timeout;
    let home = tempfile::tempdir().unwrap();
    let data = home.path();
    let dir = data.join("opencode");
    loadout::prepare(&dir, None).unwrap();
    let file = dir.join(ftll_opencode::config::FILE);
    let launch = Launch(vec![env!("CARGO_BIN_EXE_ftll").into(), "--watchdog".into()]);
    let (config, _) = ftll_opencode::config::with_config_file(
        ServerConfig {
            watchdog: launch.clone(),
            env: ftll_opencode::approvals::isolation(&dir),
            ..Default::default()
        },
        &file,
    );
    let (sink, events) = ftll_satellite::backends::channel();
    let (restricted, _) = ftll_opencode::config::with_config_file(
        ServerConfig {
            watchdog: launch.clone(),
            env: ftll_opencode::approvals::without_project_config(&dir),
            ..Default::default()
        },
        &file,
    );
    let backend = Arc::new(
        OpenCode::start_with_restricted(&config, restricted, sink)
            .await
            .unwrap(),
    );
    let oc = backend.client().unwrap();
    let orchestrator = Orchestrator::new(Store::open_in_memory().unwrap(), Some(backend.clone())).unwrap();
    orchestrator
        .settings
        .set_server(ftll_protocol::provider::Server::Managed);
    let follow = tokio::spawn(orchestrator.clone().follow_backend(events));
    let applier = loadout::Applier::open(
        dir,
        Blobs::new(data.join("blobs")),
        None,
        orchestrator.clone(),
        orchestrator.gate.clone(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let credentials = Credentials::new(
        MachineId("home".into()),
        orchestrator.clone(),
        Some(applier),
        Default::default(),
        orchestrator.logins.clone(),
    );
    let (base, seen) = stand_in(false).await;
    let mut endpoint = endpoint();
    endpoint.base_url = base;
    let mut a = login("acc_a", "old-login-canary");
    a.kind = Kind::Endpoint;
    a.active = true;
    let push = async |accounts: Vec<Wanted>, endpoint: &Endpoint| {
        let endpoints = if accounts.is_empty() {
            Vec::new()
        } else {
            vec![endpoint.clone()]
        };
        credentials
            .push(Push::Apply {
                hash: push_hash(&accounts, &endpoints, &[]),
                accounts,
                endpoints,
                release: vec![],
            })
            .await
            .unwrap();
    };
    let apply = async |accounts| push(accounts, &endpoint).await;
    let open = async || {
        credentials
            .open_gateway(launch.clone(), Default::default())
            .await
            .unwrap()
    };
    let wait = Duration::from_secs(60);
    apply(vec![a.clone()]).await;
    let (pid, first) = timeout(wait, open()).await.unwrap();
    let model = first.model(&a.id, a.version, MODEL).unwrap();
    let alias = model.split_once('/').unwrap().0;
    let old = first.credential(alias).unwrap();
    let config: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let url = config["providers"][alias]["settings"]["baseURL"]
        .as_str()
        .unwrap();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(wait)
        .build()
        .unwrap();
    let ask = async |token: &Secret| {
        http.post(format!("{url}/chat/completions"))
            .bearer_auth(token.expose())
            .json(&json!({"model":model,"stream":true,"messages":[{"role":"user","content":"ping"}]}))
            .send()
            .await
            .unwrap()
            .status()
    };
    assert_eq!(ask(old).await, 401);
    assert_eq!(ask(old).await, 401); // The refusal sticks without another upstream attempt.
    a.value = Value::key(STAND_IN_KEY);
    a.version += 1;
    apply(vec![a.clone()]).await;
    let (same, current) = open().await;
    assert_eq!(pid, same);
    let rotated = current.model(&a.id, a.version, MODEL).unwrap();
    assert_eq!(rotated.split_once('/').unwrap().0, alias);
    assert_ne!(rotated, model);
    assert!(
        current
            .authorize(&model, current.credential(alias).unwrap().expose())
            .is_none()
    );
    assert!(current.model(&a.id, a.version - 1, MODEL).is_none());
    assert_eq!(ask(old).await, 401);
    let session = oc
        .create_session(
            data.to_str().unwrap(),
            &ftll_backend::SessionConfig {
                model: Some(rotated),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let answer = timeout(wait, oc.generate(&session, "Reply with pong"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.text.trim(), "pong");
    apply(vec![]).await;
    let (still, empty) = open().await;
    assert_eq!(pid, still);
    assert!(empty.credential(alias).is_none());
    assert_eq!(ask(current.credential(alias).unwrap()).await, 401);
    assert!(!std::fs::read_to_string(file).unwrap().contains(alias));
    let CredentialAnswer::List(copies) = ftll_opencode::credentials::run(&oc, CredentialOp::List)
        .await
        .unwrap()
    else {
        panic!("credentials")
    };
    assert!(copies.is_empty());
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "Bearer old-login-canary".to_owned(),
            format!("Bearer {STAND_IN_KEY}")
        ]
    );
    // Restore the same alias on a server that holds a response open. Revoke
    // it while the real session is generating, then retry on the restored key.
    use ftll_protocol::{
        Command, Event, Reply, RequestId, RunOutcome, ThreadStatus, TurnItemBody, composer::Delivery,
    };
    use tokio::io::AsyncReadExt;
    let held = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut slow = endpoint.clone();
    slow.base_url = format!("http://{}/v1", held.local_addr().unwrap());
    a.version += 1;
    push(vec![a.clone()], &slow).await;
    let project_dir = tempfile::tempdir().unwrap();
    let command = async |id: &str, command| orchestrator.handle(RequestId(id.into()), command).await.unwrap();
    let Reply::Project { project } = command(
        "project",
        Command::ProjectAdd {
            path: project_dir.path().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project")
    };
    let Reply::Thread { thread } = command(
        "thread",
        Command::ThreadCreate {
            project: project.id,
            title: Some("Revocation".into()),
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("thread")
    };
    let select = |revision, version| Command::ThreadLoginSet {
        thread: thread.id.clone(),
        revision,
        selection: ftll_protocol::credential::Selection::Pin(ftll_protocol::credential::Pin {
            account: a.id.clone(),
            version,
        }),
    };
    assert_eq!(command("pin", select(0, a.version)).await, Reply::Accepted);
    let mut settings = orchestrator.settings.get();
    settings.values.insert("models.text".into(), MODEL.into());
    orchestrator.settings.set(settings);
    let blocked = Command::MessageSend {
        thread: thread.id.clone(),
        text: "blocked override".into(),
        attachments: vec![],
        delivery: Delivery::Queue,
    };
    assert!(
        orchestrator
            .handle("override".into(), blocked)
            .await
            .unwrap_err()
            .message
            .contains("text model")
    );
    let Reply::ThreadLogins { current, choices } = command(
        "filtered",
        Command::ThreadLogins {
            thread: thread.id.clone(),
        },
    )
    .await
    else {
        panic!("thread logins")
    };
    assert!(choices.is_empty());
    assert_eq!(current.pin.as_ref().unwrap().account, a.id);
    orchestrator.settings.set(Default::default());
    let catalog = oc.models(data.to_str().unwrap()).await.unwrap();
    assert!(
        catalog
            .models
            .iter()
            .all(|m| !m.provider.starts_with("ftll-pin-"))
    );
    let private = Command::ThreadConfigure {
        thread: thread.id.clone(),
        model: Some(model.clone()),
        variant: None,
    };
    assert_eq!(
        orchestrator
            .handle("private".into(), private)
            .await
            .unwrap_err()
            .code,
        ftll_protocol::ErrorCode::BadRequest
    );
    let send = async |id: &str| {
        let Reply::MessageSent { run, .. } = command(
            id,
            Command::MessageSend {
                thread: thread.id.clone(),
                text: "Reply with pong".into(),
                attachments: vec![],
                delivery: Delivery::Queue,
            },
        )
        .await
        else {
            panic!("send")
        };
        run
    };
    let mut live = orchestrator.live();
    let run = timeout(wait, send("first")).await.unwrap();
    // OpenCode may generate a title alongside the turn. Hold every request
    // open until the thread itself has received a partial reply.
    let mut streams = Vec::new();
    timeout(wait, async {
        loop {
            tokio::select! {
                socket = held.accept() => {
                    let (socket, _) = socket.unwrap();
                    streams.push(partial_reply(socket).await);
                }
                record = live.recv() => match record.unwrap().event {
                    Event::ItemUpserted {item} if item.run.as_ref() == Some(&run) && matches!(&item.body, TurnItemBody::AssistantMessage {text,..} if text.contains("partial")) => break,
                    Event::ItemTextAppended {thread: id, text, ..} if id == thread.id && text.contains("partial") => break,
                    Event::RunFinished {run: id, outcome, ..} if id == run => panic!("early finish: {outcome:?}"),
                    _ => {}
                }
            }
        }
    }).await.unwrap();
    assert!(!streams.is_empty());
    timeout(wait, apply(vec![])).await.unwrap();
    for mut stream in streams {
        assert_eq!(timeout(wait, stream.read(&mut [0])).await.unwrap().unwrap(), 0);
    }
    let id = thread.id.clone();
    let view = orchestrator
        .read(move |s| s.thread_snapshot(&id).unwrap().unwrap())
        .await;
    assert_eq!(view.thread.status, ThreadStatus::Failed);
    assert!(view.items.iter().any(|i| i.run.as_ref() == Some(&run) &&
        matches!(&i.body, TurnItemBody::Error {message} if message.contains("Restore it in Accounts, then retry"))));
    a.version += 1;
    apply(vec![a.clone()]).await;
    let stale = Command::MessageSend {
        thread: thread.id.clone(),
        text: "stale".into(),
        attachments: vec![],
        delivery: Delivery::Queue,
    };
    assert_eq!(
        orchestrator.handle("stale".into(), stale).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    assert_eq!(command("restore", select(1, a.version)).await, Reply::Accepted);
    let retry = timeout(wait, send("retry")).await.unwrap();
    timeout(wait, async {
        loop {
            if let Event::RunFinished { run, outcome, .. } = live.recv().await.unwrap().event
                && run == retry
            {
                assert_eq!(outcome, RunOutcome::Completed);
                break;
            }
        }
    })
    .await
    .unwrap();
    let view = orchestrator
        .read(move |s| s.thread_snapshot(&thread.id).unwrap().unwrap())
        .await;
    assert!(view.items.iter().any(|item| item.run.as_ref() == Some(&retry)
        && matches!(&item.body, TurnItemBody::AssistantMessage {text, ..} if text.trim() == "pong")));
    // The turn and OpenCode's background generation use the restored key.
    assert_eq!(
        &seen.lock().unwrap()[2..],
        &[format!("Bearer {STAND_IN_KEY}"), format!("Bearer {STAND_IN_KEY}")]
    );
    let mut oauth = login("acc_oauth", "");
    oauth.integration = "openai".into();
    oauth.kind = Kind::Oauth;
    oauth.value = Value(Secret::new(
        json!({
            "type":"oauth","methodID":"device","refresh":"refresh-canary","access":"access-canary","expires":1
        })
        .to_string(),
    ));
    let mut unsupported = login("acc_other", "not-a-chat-key");
    unsupported.integration = "anthropic".into();
    let mut api = login("acc_api", "chat-key-canary");
    api.integration = "openai".into();
    apply(vec![a.clone(), oauth.clone(), unsupported.clone(), api.clone()]).await;
    let CredentialAnswer::List(installed) = backend.credentials(CredentialOp::List).await.unwrap() else {
        panic!("primary server did not list credentials")
    };
    for account in [&oauth, &unsupported, &api] {
        assert!(
            installed
                .iter()
                .any(|c| c.id == account.id.local(account.version))
        );
    }
    let (_, routes) = open().await;
    assert_eq!(routes.providers(NonZeroU16::MIN).len(), 2);
    assert!(routes.model(&api.id, api.version, "openai/gpt-4.1").is_some());
    assert!(routes.model(&api.id, api.version, "openai/codex").is_none());
    assert!(routes.model(&oauth.id, oauth.version, "openai/gpt-4.1").is_none());
    assert!(
        routes
            .model(&unsupported.id, unsupported.version, "anthropic/claude")
            .is_none()
    );
    let isolated = timeout(
        wait,
        backend.start_session(StartSession {
            directory: project_dir.path().to_str().unwrap().into(),
            config: SessionConfig {
                model: Some(routes.model(&a.id, a.version, MODEL).unwrap()),
                ..Default::default()
            },
            project_config: false,
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(isolated.0.starts_with(ftll_opencode::RESTRICTED));
    let (restricted, _) = backend.client_for(&isolated).await.unwrap();
    let restricted_keys = async || {
        let CredentialAnswer::List(keys) = ftll_opencode::credentials::run(&restricted, CredentialOp::List)
            .await
            .unwrap()
        else {
            panic!("restricted server did not list credentials")
        };
        keys
    };
    let keys = restricted_keys().await;
    assert!(keys.iter().all(|k| k.value.info().unwrap().kind == Kind::Key));
    assert!(
        keys.iter()
            .any(|k| k.integration == alias
                && k.value == Value::key(routes.credential(alias).unwrap().expose()))
    );
    let answer = timeout(wait, backend.generate_text(&isolated, "Reply with pong", None))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.text.trim(), "pong");
    assert_eq!(&seen.lock().unwrap()[4..], &[format!("Bearer {STAND_IN_KEY}")]);
    follow.abort();
    credentials.forget_all().await.unwrap();
    assert!(restricted_keys().await.is_empty());
    assert!(!ftll_opencode::watchdog::group_alive(pid));
}

async fn partial_reply(socket: tokio::net::TcpStream) -> tokio::net::TcpStream {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let mut stream = BufReader::new(socket);
    let mut size = None;
    let mut auth = false;
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(len) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            size = Some(len.trim().parse::<usize>().unwrap());
        }
        auth |= line
            .trim()
            .eq_ignore_ascii_case(&format!("authorization: Bearer {STAND_IN_KEY}"));
    }
    assert!(auth);
    stream.read_exact(&mut vec![0; size.unwrap()]).await.unwrap();
    let mut socket = stream.into_inner();
    socket
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    for delta in [
        json!({"role":"assistant"}),
        json!({"content":"partial"}),
        json!({"content":" reply"}),
    ] {
        let chunk = json!({"id":"c1","object":"chat.completion.chunk","created":1,"model":"stand-in",
            "choices":[{"index":0,"delta":delta,"finish_reason":null}]});
        socket
            .write_all(format!("data: {chunk}\n\n").as_bytes())
            .await
            .unwrap();
    }
    socket
}
