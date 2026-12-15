//! Setting Baku up on this machine (B1, docs/FLEET.md §9.2), when an admin confirmed it on the
//! machine's tile: Baku's own installer from the pinned release, checked against the SHA-256 FTLL
//! carries, run with `--version`. The installer checks the release's signature and every
//! archive's hash itself, and installs to Baku's defaults (`~/.local/share/baku`, linked from
//! `~/.local/bin/ba`) unless `BAKU_PREFIX` and `BAKU_INSTALL` say otherwise, as they do in tests.
//! Running it again with the pinned version current does nothing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::fleet::{BAKU_INSTALLER, BAKU_INSTALLER_SHA256, BAKU_VERSION};
use ftll_protocol::{ErrorCode, RpcError};
use sha2::{Digest, Sha256};
use tokio::process::Command;

/// How long fetching the installer may take.
const FETCH_WAIT: Duration = Duration::from_secs(60);
/// The largest installer FTLL reads (0.6.1's is 15 KB).
const MAX_INSTALLER: usize = 1024 * 1024;
/// How long the installer may take: it downloads about 200 MB (macOS) to 340 MB (Linux).
const INSTALL_WAIT: Duration = Duration::from_secs(30 * 60);
/// How long `ba --version` may take.
const VERSION_WAIT: Duration = Duration::from_secs(30);

/// What setup fetches and runs.
#[derive(Debug, Clone)]
pub struct Tools {
    /// The installer's address.
    pub installer: String,
    /// Its SHA-256, lowercase hex.
    pub sha256: String,
    /// The version to install.
    pub version: String,
    /// The `ba` to ask before and after; [`super::program`] when `None`.
    pub ba: Option<PathBuf>,
}

impl Default for Tools {
    /// The pinned release.
    fn default() -> Self {
        Self {
            installer: BAKU_INSTALLER.into(),
            sha256: BAKU_INSTALLER_SHA256.into(),
            version: BAKU_VERSION.into(),
            ba: None,
        }
    }
}

fn failed(what: &str, detail: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Unreachable, format!("Couldn't {what}: {detail}"))
}

/// The version `ba` says it is, or `None` when there is no `ba` or it doesn't answer.
pub async fn installed(ba: Option<&Path>) -> Option<String> {
    let program = match ba {
        Some(ba) => ba.to_path_buf(),
        None => tokio::task::spawn_blocking(super::program).await.ok()??,
    };
    let mut command = Command::new(program);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(VERSION_WAIT, command.output()).await.ok()?.ok()?;
    out.status
        .success()
        .then(|| super::version(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

/// Sets Baku up and answers what each step did, in order. Notes in `data_dir` that FTLL did.
pub async fn run(tools: &Tools, data_dir: &Path) -> Result<Vec<String>, RpcError> {
    let mut done = Vec::new();
    if installed(tools.ba.as_deref()).await.as_deref() == Some(tools.version.as_str()) {
        done.push(format!("Baku {} is installed", tools.version));
    } else {
        let script = fetch(tools).await?;
        done.push("Fetched Baku's installer and checked its SHA-256".to_owned());
        let dir = tempfile::tempdir().map_err(|e| failed("make a folder for the installer", e))?;
        let path = dir.path().join("install.sh");
        std::fs::write(&path, &script).map_err(|e| failed("keep the installer", e))?;
        let mut command = Command::new("sh");
        command
            .arg(&path)
            .args(["--version", &tools.version])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        let out = tokio::time::timeout(INSTALL_WAIT, command.output())
            .await
            .map_err(|_| failed("install Baku", "it took longer than 30 minutes"))?
            .map_err(|e| failed("run Baku's installer", e))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let said = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("it failed");
            return Err(failed("install Baku", said.trim()));
        }
        match installed(tools.ba.as_deref()).await {
            Some(v) if v == tools.version => {}
            Some(other) => {
                return Err(failed(
                    "find the Baku just installed",
                    format!("`ba` says {other}; another `ba` comes first on the PATH"),
                ));
            }
            None => {
                return Err(failed(
                    "find the Baku just installed",
                    "`ba` isn't on the PATH FTLL runs with, nor in ~/.local/bin",
                ));
            }
        }
        done.push(format!("Installed Baku {}", tools.version));
    }
    std::fs::write(data_dir.join(super::SET_UP_FILE), &tools.version)
        .map_err(|e| failed("note that FTLL set Baku up", e))?;
    Ok(done)
}

/// The installer's bytes, refused unless their SHA-256 is the pinned one.
async fn fetch(tools: &Tools) -> Result<Vec<u8>, RpcError> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_WAIT)
        .build()
        .map_err(|e| failed("fetch Baku's installer", e))?;
    let mut response = client
        .get(&tools.installer)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| failed("fetch Baku's installer", e))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| failed("fetch Baku's installer", e))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_INSTALLER {
            return Err(failed("fetch Baku's installer", "it is larger than 1 MB"));
        }
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != tools.sha256 {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("Baku's installer isn't the one FTLL pins (SHA-256 {digest}); nothing was installed"),
        ));
    }
    Ok(bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Serves `body` once per request on loopback; answers the address.
    async fn serve(body: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let body = body.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0; 4096];
                    let _ = stream.read(&mut buf).await;
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}/install.sh")
    }

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The pinned installer runs once and leaves a `ba` that says the version; a second setup
    /// finds it and runs nothing; an installer with another hash is refused before it runs.
    #[tokio::test]
    async fn setup_runs_only_the_pinned_installer_and_only_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ba = dir.path().join("bin/ba");
        let ran = dir.path().join("ran");
        // A stand-in installer: makes `ba` and counts its runs.
        let script = format!(
            "#!/bin/sh\nset -e\n[ \"$1\" = --version ] && [ \"$2\" = 9.9.9 ]\necho x >> {ran}\nmkdir -p {bin}\nprintf '#!/bin/sh\\necho \"ba 9.9.9 (abc 2026-12-13)\"\\n' > {ba}\nchmod +x {ba}\n",
            ran = ran.display(),
            bin = ba.parent().unwrap().display(),
            ba = ba.display(),
        )
        .into_bytes();
        let url = serve(script.clone()).await;
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let tools = Tools {
            installer: url.clone(),
            sha256: sha(&script),
            version: "9.9.9".into(),
            ba: Some(ba.clone()),
        };
        let done = run(&tools, &data).await.unwrap();
        assert_eq!(done.last().unwrap(), "Installed Baku 9.9.9", "{done:?}");
        assert_eq!(std::fs::read_to_string(data.join(super::super::SET_UP_FILE)).unwrap(), "9.9.9");
        let again = run(&tools, &data).await.unwrap();
        assert_eq!(again, vec!["Baku 9.9.9 is installed".to_owned()]);
        assert_eq!(std::fs::read_to_string(&ran).unwrap().lines().count(), 1);

        // Another installer at the same address: refused, never run.
        std::fs::remove_file(&ba).unwrap();
        let _ = std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755));
        let tampered = Tools {
            sha256: sha(b"something else"),
            ..tools
        };
        let error = run(&tampered, &data).await.unwrap_err();
        assert!(error.message.contains("isn't the one FTLL pins"), "{error:?}");
        assert_eq!(std::fs::read_to_string(&ran).unwrap().lines().count(), 1);
    }
}
