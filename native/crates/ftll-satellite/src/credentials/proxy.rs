//! A single lazy CLIProxy for one machine's pinned logins. Only the owner
//! task starts or reaps it. Closing the last handle ends the watchdog's
//! lifeline even if a caller still holds a client for an old generation.

mod home;

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::num::NonZeroU16;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use ftll_link::tls::write_private;
use ftll_opencode::watchdog::{self, Launch, Spec};
use ftll_retry::{Backoff, Retry};
use reqwest::{Certificate, Client, Response, StatusCode};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, timeout};

use super::aliases::Routes;
use home::Home;

const READY: Duration = Duration::from_secs(30);
const STABLE: Duration = Duration::from_secs(60);

// SHA-256 of cli-proxy-api inside the checksummed v8.1.31 release archives.
// https://github.com/router-for-me/CLIProxyAPI/releases/tag/v8.1.31
// Copy and verify the very bytes we execute, even across an FTLL update.
fn digest() -> io::Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("1f438a2394c7eb865d86a6fef9b978f0b8b700f00695f14b07df2818c6fe6d05"),
        ("macos", "x86_64") => Ok("cffd11b6d707d932f4e3426296a7323a8c64393355b9a4657d4c9b804fd73fe1"),
        ("linux", "aarch64") => Ok("450a218307da999de847d7542dcd3ffd7e17ac3fb35a48026d600720c9aaf5d3"),
        ("linux", "x86_64") => Ok("d7eca54b2efe5ffef8af5c76f6d6fe972ea0f0989153fa99de2b8c51baff0d40"),
        _ => Err(io::Error::other("CLIProxy isn't available on this machine")),
    }
}

#[cfg(bundled_cliproxy)]
static BUNDLED: &[u8] = include_bytes!(env!("FTLL_CLIPROXY_PATH"));
#[cfg(not(bundled_cliproxy))]
static BUNDLED: &[u8] = &[];

/// The release check runs against the signed ftll, including the copy that
/// ships by itself to headless machines.
pub fn bundled_license() -> io::Result<&'static str> {
    if BUNDLED.is_empty() {
        return Err(io::Error::other("this build has no bundled CLIProxy"));
    }
    verify(Sha256::digest(BUNDLED))?;
    Ok(include_str!("proxy/CLIProxyAPI-LICENSE.txt"))
}

fn verify(hash: sha2::digest::Output<Sha256>) -> io::Result<()> {
    if format!("{hash:x}") != digest()? {
        return Err(io::Error::other(
            "the CLIProxy executable doesn't match the pinned release",
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub enum Binary {
    Bundled,
    File(PathBuf),
}

fn stage(binary: &Binary, dir: &Path) -> io::Result<PathBuf> {
    use std::io::Write;
    const LIMIT: u64 = 128 * 1024 * 1024;
    let source: Box<dyn Read> = match binary {
        Binary::Bundled if BUNDLED.is_empty() => {
            return Err(io::Error::other("this build has no bundled CLIProxy"));
        }
        Binary::Bundled => Box::new(BUNDLED),
        Binary::File(path) => {
            if !path.is_absolute() || !path.is_file() {
                return Err(io::Error::other("expected an absolute path to CLIProxy"));
            }
            let file = std::fs::File::open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.len() > LIMIT {
                return Err(io::Error::other("invalid CLIProxy executable"));
            }
            Box::new(file)
        }
    };
    let path = dir.join("cli-proxy-api");
    let mut output = std::fs::File::create_new(&path)?;
    let mut input = source.take(LIMIT + 1);
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    verify(hash.finalize())?;
    output.set_permissions(std::fs::Permissions::from_mode(0o700))?;
    Ok(path)
}

/// A client trusts only this child's certificate. A port squatter or a
/// replacement process cannot receive a previous generation's prompts.
fn client(dir: &Path) -> io::Result<Client> {
    let identity = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).map_err(io::Error::other)?;
    write_private(&dir.join("cert.pem"), identity.cert.pem().as_bytes())?;
    write_private(
        &dir.join("key.pem"),
        identity.signing_key.serialize_pem().as_bytes(),
    )?;
    let cert = Certificate::from_der(identity.cert.der()).map_err(io::Error::other)?;
    Client::builder()
        .no_proxy()
        .tls_certs_only([cert])
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(60 * 60))
        .connect_timeout(Duration::from_secs(2))
        .read_timeout(Duration::from_secs(120))
        .build()
        .map_err(io::Error::other)
}

/// A verified child. Requests through stale handles fail closed.
pub struct Running {
    http: Client,
    base: String,
    routes: Routes,
    config: PathBuf,
    port: NonZeroU16,
    pid: u32,
    stopped: watch::Sender<()>,
}

impl Running {
    pub fn routes(&self) -> &Routes {
        &self.routes
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub(super) fn alive(&self) -> bool {
        !self.stopped.is_closed()
    }

    pub async fn stopped(&self) {
        self.stopped.closed().await;
    }

    /// Authorize the actual outgoing body. Never retry a possibly billed request.
    pub async fn complete(&self, token: &str, body: &Value) -> io::Result<Response> {
        self.forward(&self.routes, token, body.clone()).await
    }

    pub(super) async fn forward(
        &self,
        routes: &Routes,
        token: &str,
        mut body: Value,
    ) -> io::Result<Response> {
        let model = body["model"]
            .as_str()
            .and_then(|model| routes.dispatch(model, token))
            .filter(|_| !self.stopped.is_closed())
            .ok_or_else(|| io::Error::other("this model has no matching live login"))?;
        body["model"] = Value::String(model);
        let payload = serde_json::to_vec(&body).map_err(io::Error::other)?;
        if payload.len() > ftll_protocol::composer::MAX_FRAME_BYTES {
            return Err(io::Error::other("the prompt is too large"));
        }
        self.http
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(self.routes.proxy_key().expose())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(payload)
            .send()
            .await
            .map_err(|_| io::Error::other("the local proxy didn't answer"))
    }

    pub(super) async fn reload(
        &self,
        routes: &Routes,
        previous: &BTreeSet<String>,
    ) -> io::Result<BTreeSet<String>> {
        let path = self.config.clone();
        let port = self.port;
        let private = routes.private();
        let expected = private.catalog();
        if &expected == previous {
            return Ok(expected);
        }
        tokio::task::spawn_blocking(move || {
            let config = private.launch_config(port, true);
            write_private(&path, config.expose().as_bytes())
        })
        .await
        .map_err(io::Error::other)??;
        timeout(READY, self.ready(&expected, previous))
            .await
            .map_err(|_| io::Error::other("CLIProxy didn't apply the new login list"))??;
        Ok(expected)
    }

    async fn ready(&self, expected: &BTreeSet<String>, previous: &BTreeSet<String>) -> io::Result<()> {
        let url = format!("{}/models", self.base);

        let mut probes = tokio::time::interval(Duration::from_millis(100));
        probes.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            probes.tick().await;
            let Ok(response) = self.http.get(&url).send().await else {
                continue;
            };
            if response.status() != StatusCode::UNAUTHORIZED {
                return Err(io::Error::other("the local proxy doesn't require a login"));
            }
            let mut response = self
                .http
                .get(&url)
                .bearer_auth(self.routes.proxy_key().expose())
                .send()
                .await
                .map_err(io::Error::other)?
                .error_for_status()
                .map_err(io::Error::other)?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
                if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
                    return Err(io::Error::other("CLIProxy model list is too large"));
                }
                bytes.extend_from_slice(&chunk);
            }
            let listed: Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            let Some(list) = listed["data"].as_array() else {
                return Err(io::Error::other("invalid CLIProxy model list"));
            };
            let names: BTreeSet<_> = list
                .iter()
                .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
                .collect();
            if names.len() != list.len() || names.difference(expected).any(|name| !previous.contains(name)) {
                return Err(io::Error::other("CLIProxy offered unexpected models"));
            }
            if &names == expected {
                return Ok(());
            }
        }
    }
}

struct Prepared {
    spec: Spec,
    port: TcpListener,
    number: NonZeroU16,
    http: Client,
    base: String,
    routes: Routes,
}

fn prepare(data: &Path, binary: &Binary, routes: &Routes) -> io::Result<(Home, Prepared)> {
    let home = Home::open(data)?;
    let program = stage(binary, home.path())?;
    let http = client(home.path())?;
    let routes = routes.reissue();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let number =
        NonZeroU16::new(port.local_addr()?.port()).ok_or_else(|| io::Error::other("no proxy port"))?;
    let config = routes.private().launch_config(number, true);
    write_private(&home.path().join("config.yaml"), config.expose().as_bytes())?;
    Ok((
        home,
        Prepared {
            http,
            port,
            number,
            routes,
            base: format!("https://127.0.0.1:{number}/v1"),
            spec: Spec {
                program,
                args: vec!["-local-model".into(), "-config".into(), "config.yaml".into()],
                grace_ms: u64::try_from(watchdog::GRACE.as_millis()).unwrap_or(u64::MAX),
            },
        },
    ))
}

type Reply = oneshot::Sender<io::Result<Arc<Running>>>;

/// Hold one of these alongside the machine's active credential generation.
pub struct Supervisor {
    requests: mpsc::Sender<Reply>,
    owner: tokio::task::JoinHandle<io::Result<()>>,
}

impl Supervisor {
    /// Use this satellite's private data folder. No directory or process
    /// is created until the first pinned request.
    pub fn new(data: PathBuf, binary: Binary, watchdog: Launch, routes: Routes) -> Self {
        let (requests, mut calls) = mpsc::channel::<Reply>(1);
        let owner = tokio::spawn(async move {
            let routes = Arc::new(routes);
            let mut retry = Retry::new(Backoff::default());
            let mut next = Instant::now();
            while let Some(reply) = calls.recv().await {
                tokio::time::sleep_until(next).await;
                if reply.is_closed() || calls.is_closed() {
                    continue;
                }
                let started = Instant::now();
                let (root, exe, bindings) = (data.clone(), binary.clone(), routes.clone());
                let prepared = tokio::task::spawn_blocking(move || prepare(&root, &exe, &bindings))
                    .await
                    .map_err(io::Error::other)
                    .and_then(|p| p);
                match prepared {
                    Ok((home, prepared)) => {
                        serve(home.path(), prepared, &watchdog, reply, &mut calls).await;
                        tokio::task::spawn_blocking(move || home.close())
                            .await
                            .map_err(io::Error::other)??;
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
                if started.elapsed() >= STABLE {
                    retry.reset();
                }
                next = Instant::now() + retry.next_wait();
            }
            Ok(())
        });
        Self { requests, owner }
    }

    /// Concurrent callers share one launch, including after a crash.
    pub async fn running(&self) -> io::Result<Arc<Running>> {
        let (tx, rx) = oneshot::channel();
        self.requests
            .send(tx)
            .await
            .map_err(|_| io::Error::other("the proxy supervisor stopped"))?;
        rx.await
            .map_err(|_| io::Error::other("the proxy stopped during startup"))?
    }

    pub async fn stop(self) -> io::Result<()> {
        drop(self.requests);
        self.owner.await.map_err(io::Error::other)?
    }
}

async fn serve(
    home: &Path,
    prepared: Prepared,
    watchdog: &Launch,
    reply: Reply,
    calls: &mut mpsc::Receiver<Reply>,
) {
    let Prepared {
        spec,
        port,
        number,
        http,
        base,
        routes,
    } = prepared;
    let spawn = || {
        let mut command = watchdog.isolated_command(&spec)?;
        command
            .current_dir(home)
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .stderr(Stdio::null());
        drop(port);
        command.spawn()
    };
    let mut child = match spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = reply.send(Err(error));
            return;
        }
    };
    // Taking stdin prevents Child::wait from closing the lifeline prematurely.
    let lifeline = child.stdin.take();
    let (stopped, alive) = watch::channel(());
    let stdout = child.stdout.take();
    let ready = async {
        let stdout = stdout.ok_or_else(|| io::Error::other("missing watchdog output"))?;
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await? {
            if let Some(pid) = line
                .strip_prefix(watchdog::PID_LINE)
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|pid| *pid > 1)
            {
                tokio::fs::write(home.join("pid"), pid.to_string()).await?;
                let running = Arc::new(Running {
                    http,
                    base,
                    routes,
                    config: home.join("config.yaml"),
                    port: number,
                    pid,
                    stopped,
                });
                running
                    .ready(&running.routes.private().catalog(), &BTreeSet::new())
                    .await?;
                return Ok(running);
            }
        }
        Err(io::Error::other("CLIProxy failed to start"))
    };
    let started = tokio::select! {
        _ = child.wait() => Err(io::Error::other("CLIProxy exited before it was ready")),
        result = timeout(READY,ready) => result.unwrap_or_else(|_|Err(io::Error::other("CLIProxy didn't start in time"))),
    };
    match started {
        Err(error) => {
            let _ = reply.send(Err(error));
        }
        Ok(running) => {
            let _ = reply.send(Ok(running.clone()));
            loop {
                tokio::select! {
                    biased;
                    _ = child.wait() => break,
                    call = calls.recv() => match call {
                        Some(tx) => {let _ = tx.send(Ok(running.clone()));}
                        None => break,
                    }
                }
            }
        }
    }
    drop(alive);
    drop(lifeline);
    if let Err(error) = child.wait().await {
        tracing::warn!(%error,"waiting for CLIProxy's watchdog failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_listener_that_took_the_port_cannot_read_a_proxy_key() {
        let home = tempfile::tempdir().unwrap();
        let http = client(home.path()).unwrap();
        let other = ftll_link::tls::ServerIdentity::generate()
            .unwrap()
            .acceptor()
            .unwrap();
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let url = format!("https://{}/v1/models", listener.local_addr().unwrap());
        let squatter = async {
            let (socket, _) = listener.accept().await.unwrap();
            other
                .accept(ftll_link::Stream::from_duplex(socket, "squatter"))
                .await
        };
        timeout(Duration::from_secs(60), async {
            let (sent, accepted) = tokio::join!(http.get(url).bearer_auth("canary").send(), squatter);
            assert!(sent.unwrap_err().is_connect());
            assert!(accepted.is_err(), "the other listener completed TLS");
        })
        .await
        .unwrap();
    }
}
