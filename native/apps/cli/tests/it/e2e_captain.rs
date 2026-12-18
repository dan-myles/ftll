use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Reply, placement};
use ftll_testkit::Client;
use ftll_testkit::fleet::KEYCHAIN;

use super::e2e_delegate::command;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

pub(super) async fn online(client: &mut Client) {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            return;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) async fn project(client: &mut Client, folder: &Path) -> ftll_protocol::Project {
    std::fs::create_dir_all(folder).unwrap();
    let Reply::Project { project } = command(
        client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    project
}

/// A wrapper around `opencode` that appends its password and arguments to `record` first.
pub(super) fn wrapper(dir: &Path, record: &Path) -> std::path::PathBuf {
    let path = dir.join("opencode-recorded");
    let script = format!(
        "#!/bin/sh\necho \"$OPENCODE_PASSWORD $*\" >> '{}'\nexec opencode \"$@\"\n",
        record.display()
    );
    std::fs::write(&path, script).unwrap();
    let _ = Process::new("chmod").arg("+x").arg(&path).status();
    path
}

pub(super) async fn add_gateway(
    client: &mut Client,
    addr: std::net::SocketAddr,
    data: &Path,
    gateway: (String, String, String),
) -> String {
    let (base_url, model, key) = gateway;
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(data)
        .args([
            "add-endpoint",
            "E2E gateway",
            "--base-url",
            &base_url,
            "--models",
            &model,
        ])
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
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let Ok(Reply::Account(ftll_protocol::credential::Reply::Accounts { accounts })) = client
            .command(Command::Account(ftll_protocol::credential::Command::List))
            .await
        else {
            panic!("accounts")
        };
        if !accounts.is_empty()
            && accounts.iter().all(|a| {
                a.machines
                    .iter()
                    .all(|m| m.applied == ftll_protocol::credential::Applied::Applied)
            })
        {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite never took the endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    format!("e2e-gateway/{model}")
}
