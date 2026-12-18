#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_protocol::machine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const STAND_IN_KEY: &str = "sk-e2e-standin-k1-7f3a9c21";

pub(crate) struct Stopping(pub(crate) Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.0.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(crate) fn log_file(root: &Path, name: &str) -> std::fs::File {
    std::fs::File::create(root.join(format!("{name}.log"))).unwrap()
}

pub(crate) fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path).unwrap().unwrap();
    machine::Credential::Local(token).to_auth()
}

/// The endpoint to use: (base URL, model, key, whether it is the stand-in).
pub(crate) struct Endpoint {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) key: String,
}

/// The coordinator's gateway, if its file is there and its key command answers. Nothing of it is
/// printed.
pub(crate) fn gateway() -> Option<Endpoint> {
    let home = std::env::var_os("HOME")?;
    let file = PathBuf::from(home).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        if let Some((name, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            values.insert(name.trim().to_owned(), value.to_owned());
        }
    }
    let command = values.get("API_KEY_CMD")?;
    let output = Process::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if !output.status.success() || key.is_empty() {
        return None;
    }
    Some(Endpoint {
        base_url: values.get("BASE_URL")?.trim_end_matches('/').to_owned(),
        model: values.get("MODEL")?.clone(),
        key,
    })
}

/// A stand-in OpenAI-compatible server: lists one model, and answers every chat completion with
/// "pong", streamed, only when sent `STAND_IN_KEY`. Returns its base URL and the Authorization
/// headers it was sent.
pub(crate) async fn stand_in(reasoning: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let log = log.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 8192];
                // The head, then as much body as Content-Length says.
                let (head, body_start) = loop {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                    if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&buffer[..at]).into_owned(), at + 4);
                    }
                };
                let length: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().to_owned())
                    })
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while buffer.len() - body_start < length {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                }
                let auth = head
                    .lines()
                    .find_map(|l| {
                        l.split_once(':')
                            .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                            .map(|(_, v)| v.trim().to_owned())
                    })
                    .unwrap_or_default();
                log.lock().unwrap().push(auth.clone());
                let response = if auth != format!("Bearer {STAND_IN_KEY}") {
                    let body = "{\"error\":{\"message\":\"no\"}}\n";
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else if head.starts_with("GET") {
                    let body = r#"{"object":"list","data":[{"id":"stand-in","object":"model"}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    let chunk = |delta: &str, finish: &str| {
                        format!(
                            "data: {{\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"stand-in\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}]}}\n\n"
                        )
                    };
                    let thought = if reasoning {
                        chunk(
                            r#"{"role":"assistant","reasoning_content":"Reviewing **Juniper**."}"#,
                            "null",
                        )
                    } else {
                        String::new()
                    };
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{thought}{}{}data: [DONE]\n\n",
                        chunk(r#"{"role":"assistant","content":"pong"}"#, "null"),
                        chunk("{}", "\"stop\"")
                    )
                };
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/v1"), seen)
}
