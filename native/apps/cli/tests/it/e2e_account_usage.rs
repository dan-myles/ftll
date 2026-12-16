//! Two loopback providers and no model calls. A real OpenCode keeps both logins.
//! Build ftll-desktop alongside ftll, then run this test with --ignored.
#![cfg(unix)]

use ftll_protocol::credential::{self, Applied};
use ftll_protocol::{Command, Reply};
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use super::e2e_composer::{install_endpoint, run_desktop_at_size, start};

async fn providers() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut stream = BufReader::new(socket);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let metered = line.starts_with("GET /metered/models ");
                if !metered && !line.starts_with("GET /quiet/models ") {
                    return;
                }
                let mut authorized = false;
                let name = if metered { "metered" } else { "quiet" };
                loop {
                    line.clear();
                    if stream.read_line(&mut line).await.unwrap() == 0 || line.trim().is_empty() {
                        break;
                    }
                    authorized |= line
                        .trim()
                        .eq_ignore_ascii_case(&format!("authorization: Bearer test-{name}"));
                }
                if !authorized {
                    return;
                }
                let headers = if metered {
                    "x-ratelimit-limit-requests: 100\r\nx-ratelimit-remaining-requests: 13\r\n"
                } else {
                    ""
                };
                let body = r#"{"data":[{"id":"demo"}]}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and opencode on PATH"]
async fn settings_shows_the_reported_rate_only_on_its_own_login() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut client) = start(data.path()).await;
    let base = providers().await;
    for name in ["metered", "quiet"] {
        install_endpoint(
            &up,
            name,
            &format!("{base}/{name}"),
            "demo",
            &format!("test-{name}"),
        )
        .unwrap();
    }
    let accounts = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let Reply::Account(credential::Reply::Accounts { accounts }) = client
                .command(Command::Account(credential::Command::List))
                .await
                .unwrap()
            else {
                panic!("account list")
            };
            if accounts.len() == 2
                && accounts
                    .iter()
                    .all(|a| a.machines.iter().any(|m| m.applied == Applied::Applied))
            {
                break accounts;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both logins applied");
    let Reply::Project { project } = client
        .command(Command::ProjectAdd {
            path: folder.path().canonicalize().unwrap().display().to_string(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    let key = |name: &str| {
        format!(
            "account-usage-{}",
            accounts.iter().find(|a| a.integration == name).unwrap().id
        )
    };
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.3,"key":"settings-all","wait_s":60},
        {"t":0.4,"key":"settings-go-accounts","wait_s":60},
        {"t":0.5,"type":"move","key":key("metered"),"wait_s":60},
        {"t":0.7,"type":"mark","name":"before"},
        {"t":0.9,"type":"move","key":key("quiet"),"wait_s":60},
        {"t":1.3,"type":"mark","name":"after"}
    ]);
    let (_, after) = run_desktop_at_size(data.path(), up.1, script, "1350x900").await;
    let reading = |name: &str| {
        after.iter().find(|e| e["key"] == key(name)).unwrap()["text"]
            .as_str()
            .unwrap()
    };
    assert_eq!(reading("metered"), "Request rate · 87% used · Near limit");
    assert_eq!(reading("quiet"), "Usage not reported");
}
