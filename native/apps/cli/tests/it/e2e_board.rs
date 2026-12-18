#![cfg(unix)]

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use super::e2e_delegate::MODEL;
use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;
use ftll_testkit::fleet::KEYCHAIN;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

/// The user's gateway: its base URL, model and key (from its key command). Nothing of it is
/// printed.
pub(super) fn gateway() -> Option<(String, String, String)> {
    if std::env::var_os("FTLL_E2E_BIG_PICKLE").is_some() {
        return None;
    }
    let file =
        std::path::PathBuf::from(std::env::var_os("HOME")?).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        if let Some((name, value)) = line.trim().trim_start_matches("export ").split_once('=') {
            values.insert(
                name.trim().to_owned(),
                value.trim().trim_matches('"').trim_matches('\'').to_owned(),
            );
        }
    }
    let output = Process::new("sh")
        .args(["-c", values.get("API_KEY_CMD")?])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if !output.status.success() || key.is_empty() {
        return None;
    }
    Some((
        values.get("BASE_URL")?.trim_end_matches('/').to_owned(),
        values.get("MODEL")?.clone(),
        key,
    ))
}

/// The user's gateway as a BYOK endpoint on the commander at `addr` (its key on stdin), once
/// every machine took it: the model to run on, `e2e-gateway/<model>`.
pub(super) async fn add_gateway(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
    endpoint: &(String, String, String),
) -> String {
    add_named_gateway(addr, commander_dir, client, endpoint, "E2E gateway").await
}

pub(super) async fn add_named_gateway(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
    (base_url, model, key): &(String, String, String),
    name: &str,
) -> String {
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(commander_dir)
        .args(["add-endpoint", name, "--base-url", base_url, "--models", model])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        add.stdin.take().unwrap().write_all(key.as_bytes()).unwrap();
    }
    let output = add.wait_with_output().unwrap();
    assert!(output.status.success(), "ftll accounts add-endpoint failed");
    let wanted = format!("{}/{model}", ftll_protocol::credential::provider_id(name));
    // The satellite takes the account before the thread uses it.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let Ok(Reply::Account(ftll_protocol::credential::Reply::Accounts { accounts })) = client
            .command(Command::Account(ftll_protocol::credential::Command::List))
            .await
        else {
            panic!("accounts")
        };
        if accounts.iter().all(|a| {
            a.machines
                .iter()
                .all(|m| m.applied == ftll_protocol::credential::Applied::Applied)
        }) && !accounts.is_empty()
        {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite never took the endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("model: the user's gateway through BYOK ({wanted})");
    wanted
}

/// The model an e2e run on the commander at `addr` uses (S5): `FTLL_E2E_MODEL` when set; else
/// the user's gateway, added there as a BYOK endpoint; else `opencode/big-pickle`.
pub(super) async fn model_for(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
) -> String {
    if let Ok(model) = std::env::var("FTLL_E2E_MODEL") {
        return model;
    }
    match gateway() {
        Some(gateway) => add_gateway(addr, commander_dir, client, &gateway).await,
        None => {
            println!("model: {MODEL} (no gateway file, or FTLL_E2E_BIG_PICKLE)");
            MODEL.to_owned()
        }
    }
}
