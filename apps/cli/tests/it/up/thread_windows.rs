//! Real macOS windows. Only the disposable child's Rune inspector receives input.
use super::{WAIT, gateway_thread, gateway_turn, git::git};
use crate::e2e_composer::snapshot;
use ftll_protocol::{Command, Reply, TurnItemBody};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command as Process, Stdio},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    time::timeout,
};

struct Inspector(BufReader<UnixStream>);
impl Inspector {
    async fn call(&mut self, method: &str, mut params: Value) -> Value {
        params["timeout"] = json!(60);
        if method == "input" {
            params["awaitFrame"] = json!(false);
        }
        let request = json!({"jsonrpc":"2.0","method":method,"params":params,"id":1});
        timeout(WAIT, async {
            self.0
                .get_mut()
                .write_all(format!("{request}\n").as_bytes())
                .await
                .unwrap();
            let mut line = String::new();
            self.0.read_line(&mut line).await.unwrap();
            let mut reply: Value = serde_json::from_str(&line).unwrap();
            assert!(reply.get("error").is_none(), "{method} {params}: {reply}");
            reply["result"].take()
        })
        .await
        .unwrap_or_else(|_| panic!("desktop timeout on {method} {params}"))
    }
    async fn wait(&mut self, window: &str, key: &str) {
        // Covered windows don't present a frame. An unbound key wakes Rune's
        // input queue so the tree catches up even when the Mac is locked.
        timeout(WAIT, async {
            loop {
                self.call("input", json!({"window":window,"type":"key","name":"F15"}))
                    .await;
                let tree = self.call("tree", json!({"window":window})).await;
                if tree["tree"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["exiting"] != true && e["key"] == key)
                {
                    break;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("waiting for {key} in {window}"));
    }
    async fn click(&mut self, window: &str, key: &str) {
        self.wait(window, key).await;
        self.call("input", json!({"window":window,"type":"click","key":key}))
            .await;
    }
    async fn draft(&mut self, window: &str, text: &str) {
        self.click(window, "composer-input").await;
        self.call("input", json!({"window":window,"type":"type","text":text}))
            .await;
    }
    async fn check_draft(&mut self, window: &str, expected: &str) {
        self.wait(window, "composer-input").await;
        let tree = self.call("tree", json!({"window":window})).await;
        let composer = tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["key"] == "composer-input" && e["exiting"] != true)
            .unwrap();
        assert_eq!(composer["text"], expected, "draft in {window}");
    }
}

// Keep all formats of the original pasteboard in the helper's memory. On
// failure, dropping its stdin also asks the helper to restore the original.
async fn copy_items(ui: &mut Inspector, main: &str, menu: &str, items: [(&str, &str); 4]) {
    let mut helper = tokio::process::Command::new("/usr/bin/swift")
        .args(["-e", include_str!("../../../../../scripts/e2e/pasteboard.swift")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(helper.stdout.take().unwrap()).lines();
    let mut input = helper.stdin.take().unwrap();
    for (which, expected) in items {
        ui.click(main, menu).await;
        ui.click(main, "menu-copy").await;
        let key = format!("menu-copy-{which}");
        ui.wait(main, &key).await;
        input.write_all(format!("{expected}\n").as_bytes()).await.unwrap();
        for step in ["ready", "copied"] {
            assert_eq!(
                timeout(WAIT, output.next_line())
                    .await
                    .unwrap()
                    .unwrap()
                    .as_deref(),
                Some(step),
                "{which}"
            );
            if step == "ready" {
                ui.call("input", json!({"window":main,"type":"click","key":key}))
                    .await;
            }
        }
    }
    drop(input);
    assert!(timeout(WAIT, helper.wait()).await.unwrap().unwrap().success());
    println!("The macOS pasteboard matched the thread link, ID, path and branch.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS window server, Git, OpenCode and the gateway. Run scripts/e2e/thread-windows.sh"]
async fn route_copy_and_pop_out_a_live_thread() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let repo = root.join("garden");
    git(&root, &["init", "-q", "-b", "herbs", "garden"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "Initial",
        ],
    );
    let (up, mut app, thread) = gateway_thread(&data, &repo).await;
    let id = &thread.id;
    let Reply::Thread { thread: other } = app
        .command(Command::ThreadCreate {
            project: thread.project.clone(),
            title: Some("Other thread".into()),
            model: thread.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("other thread")
    };
    // No CFBundleURLTypes. Address only this unique app in Launch Services.
    let bundle = root.join("Garden.app");
    let macos = bundle.join("Contents/MacOS");
    fs::create_dir_all(&macos).unwrap();
    let bin = macos.join("Garden");
    fs::copy(Path::new(super::FTLL).with_file_name("ftll-desktop"), &bin).unwrap();
    fs::write(
        bundle.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>Garden</string>
<key>CFBundleName</key><string>Garden</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIdentifier</key><string>dev.ftll.test.{}</string></dict></plist>"#,
            std::process::id()
        ),
    )
    .unwrap();
    let mut child = tokio::process::Command::new(&bin)
        .current_dir(&root)
        .args(["--inspect-socket", "app.sock", "--size", "1280x760"])
        .env("FTLL_DATA_DIR", &data)
        .env("FTLL_CONFIG_DIR", &data)
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_PORT", up.addr.port().to_string())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let socket = timeout(WAIT, async {
        loop {
            assert!(child.try_wait().unwrap().is_none(), "desktop exited");
            if let Ok(s) = UnixStream::connect(root.join("app.sock")).await {
                break s;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("inspector socket");
    let mut ui = Inspector(BufReader::new(socket));
    let main = timeout(WAIT, async {
        loop {
            let windows = ui.call("windows", json!({})).await;
            if let Some(key) = windows["defaultWindow"].as_str() {
                break key.to_owned();
            }
        }
    })
    .await
    .expect("main window");
    ui.click(&main, &format!("thread-{}", other.id)).await;
    ui.wait(&main, &format!("title-of-{}", other.id)).await;
    let url = format!("ftll://thread/{id}");
    let opened = Process::new("/usr/bin/open")
        .args(["-g", "-a"])
        .arg(&bundle)
        .arg("-u")
        .arg(&url)
        .arg("--env")
        .arg(format!("FTLL_DATA_DIR={}", data.display()))
        .arg("--env")
        .arg(format!("FTLL_CONFIG_DIR={}", data.display()))
        .arg("--env")
        .arg("FTLL_KEYCHAIN=file")
        .arg("--env")
        .arg(format!("FTLL_PORT={}", up.addr.port()))
        .status()
        .unwrap();
    assert!(opened.success());
    ui.wait(&main, &format!("title-of-{id}")).await;
    println!("open routed the thread link into the existing isolated app.");
    ui.wait(&main, "git-branch").await;
    let menu = format!("thread-menu-{id}");
    copy_items(
        &mut ui,
        &main,
        &menu,
        [
            ("link", &url),
            ("id", id.as_str()),
            ("path", repo.to_str().unwrap()),
            ("branch", "herbs"),
        ],
    )
    .await;
    ui.click(&main, &menu).await;
    ui.click(&main, "menu-popout").await;
    let pop = timeout(WAIT, async {
        loop {
            let windows = ui.call("windows", json!({})).await;
            let shown: Vec<_> = windows["windows"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|w| w["shown"] == true)
                .collect();
            if shown.len() == 2
                && shown.iter().any(|w| w["key"] == main)
                && let Some(key) = shown.iter().find(|w| w["key"] != main)
            {
                break key["key"].as_str().unwrap().to_owned();
            }
        }
    })
    .await
    .expect("second shown window");
    ui.wait(&pop, "composer-input").await;
    ui.draft(&main, "Basil").await;
    ui.draft(&pop, "Rosemary").await;
    ui.check_draft(&main, "Basil").await;
    ui.check_draft(&pop, "Rosemary").await;
    gateway_turn(&mut app, id, "Reply only with Juniper. Do not use tools.").await;
    let log = snapshot(&mut app, id).await;
    let reply = log
        .items
        .iter()
        .find(|i| matches!(&i.body,TurnItemBody::AssistantMessage{text,..} if text.contains("Juniper")))
        .expect("gateway reply");
    for (window, draft) in [(&main, "Basil"), (&pop, "Rosemary")] {
        ui.wait(window, &format!("row-{}", reply.id)).await;
        ui.check_draft(window, draft).await;
    }
    println!("Both shown windows received the same gateway reply and kept independent drafts.");
    child.kill().await.unwrap();
    up.stop();
}
