//! Setting Simlock up on this machine (F1, docs/FLEET.md §4.2), when an admin turned on Devices
//! for it and confirmed: the pinned Simlock from npm, its screen stream and input turned on, its
//! daemon started at login (`simlock daemon install`: launchd on macOS, a systemd user unit on
//! Linux), and an operator token kept in `<data>/simlock.token` (mode 0600) for FTLL's own calls.
//! Each step is safe to run again; a token that still works is kept.
//!
//! [`Tools`] names the programs, so tests use stand-ins and a throwaway `SIMLOCK_HOME`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::fleet::SIMLOCK_VERSION;
use ftll_protocol::{ErrorCode, RpcError};
use tokio::process::Command;

/// How long `npm install` may take.
const INSTALL_WAIT: Duration = Duration::from_secs(300);
/// How long one `simlock` command may take.
const STEP_WAIT: Duration = Duration::from_secs(60);
/// How long the daemon may take to answer after starting.
const START_WAIT: Duration = Duration::from_secs(30);

/// The programs setup runs and where Simlock keeps its state.
#[derive(Debug, Clone)]
pub struct Tools {
    pub npm: PathBuf,
    pub simlock: PathBuf,
    /// Start the daemon at login (`daemon install`), or just now (`daemon restart`).
    pub service: bool,
    /// `SIMLOCK_HOME` for every `simlock` command; Simlock's own default when `None`.
    pub home: Option<PathBuf>,
}

impl Tools {
    /// This machine's: `FTLL_NPM`, `FTLL_SIMLOCK_BIN`, `FTLL_SIMLOCK_SERVICE=0` and `SIMLOCK_HOME`
    /// name others, for throwaway runs.
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self {
            npm: var("FTLL_NPM").unwrap_or_else(|| "npm".into()),
            simlock: var("FTLL_SIMLOCK_BIN").unwrap_or_else(|| "simlock".into()),
            service: std::env::var("FTLL_SIMLOCK_SERVICE").as_deref() != Ok("0"),
            home: var("SIMLOCK_HOME"),
        }
    }
}

fn failed(what: &str, detail: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Unreachable, format!("Couldn't {what}: {detail}"))
}

async fn output(mut command: Command, wait: Duration, what: &str) -> Result<String, RpcError> {
    command.kill_on_drop(true).stdin(std::process::Stdio::null());
    let out = tokio::time::timeout(wait, command.output())
        .await
        .map_err(|_| failed(what, "it took too long"))?
        .map_err(|error| failed(what, error))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let said = err
            .lines()
            .chain(text.lines())
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("it failed");
        Err(failed(what, said.trim()))
    }
}

impl Tools {
    fn simlock(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.simlock);
        command.args(args);
        if let Some(home) = &self.home {
            command.env("SIMLOCK_HOME", home);
        }
        command
    }

    async fn version(&self) -> Option<String> {
        let text = output(self.simlock(&["--version"]), STEP_WAIT, "ask Simlock its version")
            .await
            .ok()?;
        text.split_whitespace().last().map(str::to_owned)
    }
}

/// Sets Simlock up and answers what each step did, in order.
pub async fn run(tools: &Tools, data_dir: &Path) -> Result<Vec<String>, RpcError> {
    let mut done = Vec::new();
    if tools.version().await.as_deref() == Some(SIMLOCK_VERSION) {
        done.push(format!("Simlock {SIMLOCK_VERSION} is installed"));
    } else {
        let mut npm = Command::new(&tools.npm);
        npm.args(["install", "--global", &format!("simlock@{SIMLOCK_VERSION}")]);
        output(npm, INSTALL_WAIT, "install Simlock with npm").await?;
        if tools.version().await.as_deref() != Some(SIMLOCK_VERSION) {
            return Err(failed(
                "find the Simlock npm installed",
                "`simlock` isn't on the PATH FTLL runs with",
            ));
        }
        done.push(format!("Installed Simlock {SIMLOCK_VERSION}"));
    }
    for key in [
        "capabilities.stream.enabled",
        "capabilities.input.enabled",
        "http.enabled",
    ] {
        output(
            tools.simlock(&["config", "set", key, "true"]),
            STEP_WAIT,
            "configure Simlock",
        )
        .await?;
    }
    done.push("Turned on the screen stream, input and loopback HTTP".into());
    if tools.service {
        output(
            tools.simlock(&["daemon", "install"]),
            STEP_WAIT,
            "start Simlock at login",
        )
        .await?;
        done.push("Simlock starts at login".into());
    }
    // A running daemon takes the configuration only when it starts again.
    output(tools.simlock(&["daemon", "restart"]), STEP_WAIT, "start Simlock").await?;
    let url = url(tools).await;
    wait_healthy(&url).await?;
    done.push(format!("Simlock answers at {url}"));
    let token_file = data_dir.join(super::TOKEN_FILE);
    let kept = std::fs::read_to_string(&token_file)
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    let works = match &kept {
        Some(token) => match super::Simlock::new(&url, Some(token.clone())) {
            Ok(client) => client.held().await.is_ok(),
            Err(_) => false,
        },
        None => false,
    };
    if works {
        done.push("Kept FTLL's Simlock token".into());
    } else {
        let text = output(
            tools.simlock(&["token", "create", "--role", "operator", "--label", "ftll"]),
            STEP_WAIT,
            "make FTLL a Simlock token",
        )
        .await?;
        let secret = serde_json::from_str::<serde_json::Value>(text.trim())
            .ok()
            .and_then(|v| v["secret"].as_str().map(str::to_owned))
            .ok_or_else(|| failed("read Simlock's new token", "it printed no secret"))?;
        write_secret(&token_file, &secret).map_err(|error| failed("keep Simlock's token", error))?;
        done.push("Made FTLL a Simlock operator token".into());
    }
    if url != super::simlock::LOCAL_URL {
        std::fs::write(data_dir.join(super::URL_FILE), &url)
            .map_err(|error| failed("keep Simlock's address", error))?;
    }
    Ok(done)
}

/// Where Simlock answers HTTP, from its own config.
async fn url(tools: &Tools) -> String {
    let text = output(
        tools.simlock(&["config", "get", "http"]),
        STEP_WAIT,
        "read Simlock's address",
    )
    .await
    .unwrap_or_default();
    let http: serde_json::Value = serde_json::from_str(text.trim()).unwrap_or_default();
    let host = http["host"].as_str().unwrap_or("127.0.0.1");
    let port = http["port"].as_u64().unwrap_or(4701);
    format!("http://{host}:{port}")
}

async fn wait_healthy(url: &str) -> Result<(), RpcError> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| failed("reach Simlock", e))?;
    let deadline = tokio::time::Instant::now() + START_WAIT;
    loop {
        let ok = client
            .get(format!("{url}/v1/healthz"))
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success());
        if ok {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(failed(
                "reach Simlock",
                format!("{url} didn't answer within 30 seconds"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Writes `secret` readable by this user only.
fn write_secret(path: &Path, secret: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(secret.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for `program` that appends its arguments to `said` and prints `reply` for the
    /// arguments it names.
    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// The whole setup against stand-ins: npm installs, Simlock is configured and started, and a
    /// token is made once and kept on the second run.
    #[cfg(unix)]
    #[tokio::test]
    async fn setup_installs_configures_starts_and_keeps_one_token() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let said = dir.path().join("said");
        let installed = dir.path().join("installed");
        // A loopback "daemon" for healthz and the token check.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0; 4096];
                    let _ = stream.read(&mut buf).await;
                    let body = b"{\"ok\":true,\"leases\":[]}";
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                });
            }
        });
        let npm = script(
            dir.path(),
            "npm",
            &format!(
                "echo npm \"$@\" >> {}; touch {}",
                said.display(),
                installed.display()
            ),
        );
        let simlock = script(
            dir.path(),
            "simlock",
            &format!(
                "echo simlock \"$@\" >> {said}
case \"$1\" in
  --version) [ -f {installed} ] && echo {SIMLOCK_VERSION} || exit 127 ;;
  config) if [ \"$2\" = get ]; then echo '{{\"enabled\":true,\"host\":\"127.0.0.1\",\"port\":{port}}}'; fi ;;
  token) echo '{{\"secret\":\"slk_new\",\"token\":{{\"id\":\"tok_1\"}}}}' ;;
esac",
                said = said.display(),
                installed = installed.display()
            ),
        );
        let tools = Tools {
            npm,
            simlock,
            service: true,
            home: Some(dir.path().join("home")),
        };
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let done = run(&tools, &data).await.unwrap();
        assert!(
            done.iter().any(|d| d.starts_with("Installed Simlock")),
            "{done:?}"
        );
        let mut token = String::new();
        std::fs::File::open(data.join(super::super::TOKEN_FILE))
            .unwrap()
            .read_to_string(&mut token)
            .unwrap();
        assert_eq!(token, "slk_new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(data.join(super::super::TOKEN_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = run(&tools, &data).await.unwrap();
        assert!(
            again.iter().any(|d| d == "Kept FTLL's Simlock token"),
            "{again:?}"
        );
        let said = std::fs::read_to_string(&said).unwrap();
        assert_eq!(
            said.matches("npm install --global simlock@0.11.0").count(),
            1,
            "{said}"
        );
        assert_eq!(said.matches("token create").count(), 1, "{said}");
        assert!(
            said.contains("config set capabilities.stream.enabled true"),
            "{said}"
        );
        assert!(said.contains("daemon install"), "{said}");
    }
}
