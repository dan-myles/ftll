#![cfg(unix)]

use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::{Command, Reply, Request, StreamItem, ThreadId};
use ftll_testkit::Client;

/// `ftll up`, and where it listens.
pub(super) struct Up(Child, pub(super) std::net::SocketAddr, std::path::PathBuf);

impl Drop for Up {
    fn drop(&mut self) {
        let _ = Process::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status();
        let _ = self.0.wait();
    }
}

pub(super) async fn start(data: &std::path::Path) -> (Up, Client) {
    use ftll_testkit::fleet::{UP_LISTENING, spawn};
    let mut command = Process::new(env!("CARGO_BIN_EXE_ftll"));
    command.args(["up", "--port", "0", "--data-dir"]).arg(data);
    let (child, addr) = spawn(command, UP_LISTENING, "ftll up").expect("ftll up starts");
    let up = Up(child, addr, data.to_owned());
    let client = up.connect().await;
    (up, client)
}

impl Up {
    /// A client of the commander in `ftll up`, with the local token it wrote before listening.
    async fn connect(&self) -> Client {
        let path = self.2.join("commander").join(ftll_link::pairing::LOCAL_TOKEN);
        let token = ftll_link::pairing::read_local_token(&path)
            .unwrap()
            .expect("a local token");
        let auth = ftll_protocol::machine::Credential::Local(token).to_auth();
        Client::connect_as(self.1, Some(auth)).await
    }
}

/// Commands can wait on OpenCode starting up; retry the ones it refuses while it boots.
async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline && error.code == ftll_protocol::ErrorCode::Backend => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

/// S4: the coordinator's OpenAI-compatible gateway, added as an endpoint account (K1) on `up`'s
/// commander, its key from `API_KEY_CMD` on stdin, never printed. Returns the model to use, or
/// `None` without the gateway (the test then runs on big-pickle).
fn add_gateway(up: &Up) -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let file = std::path::PathBuf::from(home).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        if let Some((name, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            values.insert(name.trim().to_owned(), value.to_owned());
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
    let (base_url, model) = (
        values.get("BASE_URL")?.trim_end_matches('/'),
        values.get("MODEL")?,
    );
    install_endpoint(up, "E2E gateway", base_url, model, &key)?;
    println!("gateway added as an endpoint account; model e2e-gateway/{model}");
    Some(format!("e2e-gateway/{model}"))
}

pub(super) fn install_endpoint(up: &Up, name: &str, base_url: &str, model: &str, key: &str) -> Option<()> {
    let mut add = Process::new(env!("CARGO_BIN_EXE_ftll"))
        .args(["accounts", "--port", &up.1.port().to_string(), "--data-dir"])
        .arg(up.2.join("commander"))
        .args(["add-endpoint", name, "--base-url", base_url, "--models", model])
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    {
        use std::io::Write;
        add.stdin.take()?.write_all(key.as_bytes()).ok()?;
    }
    let done = add.wait_with_output().ok()?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(!said.contains(key), "the key never shows");
    assert!(done.status.success(), "ftll accounts add-endpoint failed: {said}");
    Some(())
}

/// The thread as the commander shows it now, from a fresh subscription.
pub(super) async fn snapshot(client: &mut Client, thread: &ThreadId) -> ftll_protocol::ThreadSnapshot {
    client
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    loop {
        if let StreamItem::Thread(snapshot) = client.next_item().await
            && snapshot.thread.id == *thread
        {
            return snapshot;
        }
    }
}

/// A 1×1 PNG, for an image the user sends.
pub(super) const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00,
    0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05,
    0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
    0x60, 0x82,
];
/// Read Rune's UI tree at the script's before and after marks.
pub(super) async fn run_desktop(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    run_desktop_at_size(data, addr, script, "1180x760").await
}

pub(super) async fn run_desktop_at_size(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
    size: &str,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let (before, after) = desktop_trees(data, addr, script, size).await.unwrap();
    let elements = |tree: serde_json::Value| tree["elements"].as_array().unwrap().clone();
    (elements(before), elements(after))
}

pub(super) async fn desktop_trees(
    data: &std::path::Path,
    addr: std::net::SocketAddr,
    script: serde_json::Value,
    size: &str,
) -> Result<(serde_json::Value, serde_json::Value), String> {
    let out = tempfile::tempdir_in(data).unwrap();
    let out = out.path();
    std::fs::write(out.join("script.json"), script.to_string()).unwrap();
    let desktop = std::path::Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
    let mut app = tokio::process::Command::new(desktop);
    app.current_dir(out)
        .args([
            "--realtime",
            "--script",
            "script.json",
            "--tree",
            "tree.json",
            "--tree-at",
            "mark:before",
            "--snap",
            "picked.png",
            "--size",
            size,
            "--at",
            "mark:after",
        ])
        .env("FTLL_PORT", addr.port().to_string())
        .env("FTLL_DATA_DIR", data)
        .env("FTLL_CONFIG_DIR", data)
        .env("FTLL_KEYCHAIN", "file")
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(260), app.output())
        .await
        .expect("desktop finished")
        .unwrap();
    if let Some(keep) = std::env::var_os("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&keep).unwrap();
        for name in ["picked.png", "tree.json", "tree.0.json"] {
            let _ = std::fs::copy(out.join(name), std::path::Path::new(&keep).join(name));
        }
    }
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let tree = |name: &str| serde_json::from_slice(&std::fs::read(out.join(name)).unwrap()).unwrap();
    Ok((tree("tree.0.json"), tree("tree.json")))
}

/// A disposable commander and project, ready for a turn on the gateway.
pub(super) async fn gateway_project(
    data: &std::path::Path,
    folder: &std::path::Path,
) -> (Up, Client, ftll_protocol::Project, String) {
    let (up, mut client) = start(data).await;
    let model = add_gateway(&up).expect("the e2e gateway is required");
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project")
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Reply::Models { models, .. } = command(
            &mut client,
            Command::ModelList {
                project: project.id.clone(),
            },
        )
        .await
        else {
            panic!("models")
        };
        if models.iter().any(|m| m.id == model) {
            break;
        }
        assert!(Instant::now() < deadline, "gateway model unavailable");
    }
    (up, client, project, model)
}
