//! Setting Baku up on this machine (B1, docs/FLEET.md §9.2): Baku's own installer from the pinned
//! release, checked against the SHA-256 FTLL carries, run with `--version`, into FTLL's own
//! [`super::Home`] (`BAKU_PREFIX` and `BAKU_INSTALL` under the data folder). The installer checks
//! the release's signature and every archive's hash itself. Running it again with the pinned
//! version current does nothing.

use std::path::Path;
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
    /// Where it goes.
    pub home: super::Home,
}

impl Tools {
    /// The pinned release, into `data`'s Baku home.
    pub fn pinned(data: &Path) -> Self {
        Self {
            installer: BAKU_INSTALLER.into(),
            sha256: BAKU_INSTALLER_SHA256.into(),
            version: BAKU_VERSION.into(),
            home: super::Home::new(data),
        }
    }
}

/// A failed step, as one cause the tile and `ftll doctor` put after "Baku didn't install:".
fn failed(cause: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Unreachable, cause.into())
}

/// A download that failed, by its HTTP status when it has one.
fn download(error: &reqwest::Error) -> RpcError {
    match error.status() {
        Some(status) => failed(format!("the download failed (HTTP {})", status.as_u16())),
        None => failed(format!("the download failed ({error})")),
    }
}

/// The version FTLL's own `ba` in `home` says it is, or `None` when there is none or it doesn't
/// answer.
pub async fn installed(home: &super::Home) -> Option<String> {
    let ba = home.ba();
    if !ba.is_file() {
        return None;
    }
    // `--version` touches no runtime, so it runs without Baku's environment and makes no runtime
    // folder (a deep data folder's is in /tmp, and a check shouldn't leave one behind).
    let mut command = Command::new(&ba);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(VERSION_WAIT, command.output())
        .await
        .ok()?
        .ok()?;
    out.status
        .success()
        .then(|| super::version(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

/// Sets Baku up and answers what each step did, in order. Notes in `data_dir` that FTLL did.
pub async fn run(tools: &Tools, data_dir: &Path) -> Result<Vec<String>, RpcError> {
    let mut done = Vec::new();
    if installed(&tools.home).await.as_deref() == Some(tools.version.as_str()) {
        done.push(format!("Baku {} is installed", tools.version));
    } else {
        let script = fetch(tools).await?;
        done.push("Fetched Baku's installer and checked its SHA-256".to_owned());
        let dir = tempfile::tempdir()
            .map_err(|e| failed(format!("there was no folder for the installer ({e})")))?;
        let path = dir.path().join("install.sh");
        std::fs::write(&path, &script)
            .map_err(|e| failed(format!("the installer couldn't be saved ({e})")))?;
        let mut command = Command::new("sh");
        command
            .arg(&path)
            .args(["--version", &tools.version])
            .env("BAKU_PREFIX", tools.home.prefix())
            .env("BAKU_INSTALL", tools.home.bin())
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        let out = tokio::time::timeout(INSTALL_WAIT, command.output())
            .await
            .map_err(|_| failed("the install took longer than 30 minutes"))?
            .map_err(|e| failed(format!("the installer didn't start ({e})")))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let said = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("it failed");
            return Err(failed(format!("the installer stopped: {}", said.trim())));
        }
        match installed(&tools.home).await {
            Some(v) if v == tools.version => {}
            Some(other) => {
                return Err(failed(format!("the installer left Baku {other}")));
            }
            None => return Err(failed("the installer left no `ba` that answers")),
        }
        done.push(format!("Installed Baku {}", tools.version));
    }
    std::fs::write(data_dir.join(super::SET_UP_FILE), &tools.version)
        .map_err(|e| failed(format!("the install couldn't be noted ({e})")))?;
    Ok(done)
}

/// The installer's bytes, refused unless their SHA-256 is the pinned one.
async fn fetch(tools: &Tools) -> Result<Vec<u8>, RpcError> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_WAIT)
        .build()
        .map_err(|e| download(&e))?;
    let mut response = client
        .get(&tools.installer)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| download(&e))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| download(&e))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_INSTALLER {
            return Err(failed("the installer is larger than 1 MB"));
        }
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != tools.sha256 {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("the installer isn't the one FTLL pins (SHA-256 {digest}), so nothing was installed"),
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
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        // A stand-in installer: links `ba` where BAKU_INSTALL says and counts its runs.
        let script = format!(
            "#!/bin/sh\nset -e\n[ \"$1\" = --version ] && [ \"$2\" = 9.9.9 ]\necho x >> {ran}\nmkdir -p \"$BAKU_INSTALL\" \"$BAKU_PREFIX\"\nprintf '#!/bin/sh\\necho \"ba 9.9.9 (abc 2026-12-13)\"\\n' > \"$BAKU_INSTALL/ba\"\nchmod +x \"$BAKU_INSTALL/ba\"\n",
            ran = ran.display(),
        )
        .into_bytes();
        let url = serve(script.clone()).await;
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let tools = Tools {
            installer: url.clone(),
            sha256: sha(&script),
            version: "9.9.9".into(),
            home: super::super::Home::new(&data),
        };
        let ba = tools.home.ba();
        let done = run(&tools, &data).await.unwrap();
        assert_eq!(done.last().unwrap(), "Installed Baku 9.9.9", "{done:?}");
        assert_eq!(
            std::fs::read_to_string(data.join(super::super::SET_UP_FILE)).unwrap(),
            "9.9.9"
        );
        let again = run(&tools, &data).await.unwrap();
        assert_eq!(again, vec!["Baku 9.9.9 is installed".to_owned()]);
        assert_eq!(std::fs::read_to_string(&ran).unwrap().lines().count(), 1);

        // Another installer at the same address: refused, never run.
        std::fs::remove_file(&ba).unwrap();
        let tampered = Tools {
            sha256: sha(b"something else"),
            ..tools
        };
        let error = run(&tampered, &data).await.unwrap_err();
        assert!(
            error.message.starts_with("the installer isn't the one FTLL pins"),
            "{error:?}"
        );
        assert_eq!(std::fs::read_to_string(&ran).unwrap().lines().count(), 1);
    }
}
