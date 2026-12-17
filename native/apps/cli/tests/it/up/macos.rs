//! Drive a real macOS window through Rune's debug inspector, scoped to this child process.

use std::fs;
use std::path::Path;
use std::process::Stdio;

use ftll_protocol::{Command, Reply, Request, Shelf, StreamItem, queue};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStderr};
use tokio::time::timeout;

use super::{Up, WAIT, gateway_thread};

pub(super) struct Desktop {
    child: Child,
    log: Lines<BufReader<ChildStderr>>,
    inspector: Inspector,
    frame: Vec<i64>,
    _dir: tempfile::TempDir,
}

pub(super) struct Inspector(pub(super) BufReader<UnixStream>);
impl Inspector {
    pub(super) async fn call(&mut self, method: &str, mut params: Value) -> Value {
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
    pub(super) async fn wait(&mut self, window: &str, key: &str) {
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
    pub(super) async fn click(&mut self, window: &str, key: &str) {
        self.wait(window, key).await;
        self.call("input", json!({"window":window,"type":"click","key":key}))
            .await;
    }
}

impl std::ops::Deref for Desktop {
    type Target = Inspector;

    fn deref(&self) -> &Inspector {
        &self.inspector
    }
}

impl std::ops::DerefMut for Desktop {
    fn deref_mut(&mut self) -> &mut Inspector {
        &mut self.inspector
    }
}

impl Desktop {
    pub(super) async fn open(data: &Path, up: &Up, args: &[&str]) -> Self {
        Self::open_at(data, up.addr, args).await
    }

    pub(super) async fn open_at(data: &Path, addr: std::net::SocketAddr, args: &[&str]) -> Self {
        let out = tempfile::tempdir_in("/tmp").unwrap();
        let bin = Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
        // H1: a shell outside the login session starts the window through a launcher.
        let child = match std::env::var_os("FTLL_DESKTOP_LAUNCHER") {
            Some(launcher) => {
                let mut command = tokio::process::Command::new(launcher);
                command.arg(&bin);
                command
            }
            None => tokio::process::Command::new(&bin),
        };
        Self::launch(child, out, data, data, addr, args).await
    }

    pub(super) async fn confined(home: &Path, addr: std::net::SocketAddr) -> Self {
        let bin = Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
        assert!(bin.is_file() && addr.ip().is_loopback() && addr.port() != 7420);
        let profile = r#"(version 1)
            (allow default)
            (deny file-write*)
            (allow file-write* (subpath (param "HOME")) (literal "/dev/null"))
            (deny process-exec (literal "/bin/launchctl") (literal "/bin/kill")
                (subpath "/Applications/FTLL.app"))
            (deny network-outbound (remote tcp "localhost:7420"))"#;
        let sandbox = || {
            let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
            cmd.arg("-D")
                .arg(format!("HOME={}", home.display()))
                .args(["-p", profile]);
            cmd
        };
        let outside = home.parent().unwrap().join("outside-home");
        let probe = sandbox()
            .arg("/usr/bin/touch")
            .arg(&outside)
            .output()
            .await
            .unwrap();
        assert!(
            !probe.status.success() && !outside.exists(),
            "outside writes must be denied"
        );
        let mut child = sandbox();
        child
            .arg(bin)
            .env("HOME", home)
            .env("CFFIXED_USER_HOME", home)
            .env("TMPDIR", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"));
        Self::launch(
            child,
            tempfile::tempdir_in(home).unwrap(),
            &home.join("data"),
            &home.join("config"),
            addr,
            &["--size", "1440x1050", "--theme", "dark"],
        )
        .await
    }

    async fn launch(
        mut child: tokio::process::Command,
        out: tempfile::TempDir,
        data: &Path,
        config: &Path,
        addr: std::net::SocketAddr,
        args: &[&str],
    ) -> Self {
        let mut child = child
            .args(args)
            .current_dir(out.path())
            .args(["--inspect-socket", "app.sock"])
            .env("FTLL_INSPECT_NATIVE", "1")
            .env("FTLL_DATA_DIR", data)
            .env("FTLL_CONFIG_DIR", config)
            .env("FTLL_KEYCHAIN", "file")
            .env("FTLL_PORT", addr.port().to_string())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let (menu, frame) = timeout(WAIT, async {
            let mut menu = String::new();
            let mut frame = vec![];
            while let Some(line) = log.next_line().await.unwrap() {
                if let Some(names) = line.strip_prefix("ftll-desktop: menu ") {
                    menu = names.to_owned();
                }
                if let Some(values) = line.strip_prefix("ftll-desktop: frame ") {
                    frame = values
                        .split_whitespace()
                        .map(|n| n.parse::<i64>().unwrap())
                        .collect();
                }
                if line.starts_with("ftll-desktop: visible ") {
                    println!("Initial {line}");
                }
                if line == "ftll-desktop: Dock clear" {
                    return (menu, frame);
                }
            }
            panic!("desktop exited during startup")
        })
        .await
        .expect("initial Dock readback");
        println!("Native menus {menu}, frame {frame:?}, Dock clear");
        assert_eq!(frame.len(), 4);
        assert!(
            menu.contains("Settings") && menu.contains("|File|Edit|View|Window|Help"),
            "{menu}"
        );
        let socket = UnixStream::connect(out.path().join("app.sock")).await.unwrap();
        Self {
            child,
            _dir: out,
            log,
            inspector: Inspector(BufReader::new(socket)),
            frame,
        }
    }

    pub(super) async fn quit(mut self) {
        let key = json!({"type":"key","name":"q","cmd":true});
        self.call("input", key.clone()).await;
        self.wait("main", "quit-hint").await;
        println!("Cmd+Q hint on the native window");
        self.call("input", key).await;
        let status = timeout(WAIT, self.child.wait())
            .await
            .expect("inspector quit")
            .unwrap();
        assert!(status.success(), "{status}");
    }

    // H1: waits for a line the desktop prints, reading its log meanwhile.
    pub(super) async fn log_until(&mut self, wanted: &str) {
        timeout(WAIT, async {
            while let Some(line) = self.log.next_line().await.unwrap() {
                if line == wanted {
                    return;
                }
            }
            panic!("desktop exited before {wanted}")
        })
        .await
        .unwrap_or_else(|_| panic!("desktop never printed {wanted}"));
    }

    pub(super) async fn dock(&mut self, expected: &str) {
        timeout(WAIT, async {
            while let Some(line) = self.log.next_line().await.unwrap() {
                if line.starts_with("ftll-desktop: visible ") {
                    println!("Desktop pid {:?}, {line}", self.child.id());
                }
                if let Some(label) = line.strip_prefix("ftll-desktop: Dock ") {
                    assert_eq!(label, expected);
                    println!("AppKit Dock label {label}");
                    return;
                }
            }
            panic!("desktop exited before Dock readback")
        })
        .await
        .expect("Dock changed");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a macOS desktop, OpenCode and the gateway. Run scripts/e2e/macos.sh"]
async fn dock_and_window_on_a_live_thread() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().canonicalize().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(&data, folder.path()).await;
    let id = thread.id;
    app.request(Request::SubscribeQueue).await.unwrap();
    let mut desktop = Desktop::open(&data, &up, &["--size", "1280x760"]).await;
    app.command(Command::MessageSend {
        thread: id.clone(),
        text: concat!(
            "Use only ftll_ask_user. Ask exactly \"Which label?\" with options Red and Blue. Include a decision_card with context, why_human, a source link and consequences for both labels. ",
            "Wait for the answer, then reply with that word alone."
        )
        .into(),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let key = timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(queue) = app.next_item().await
                && let Some(entry) = queue
                    .entries
                    .into_iter()
                    .find(|e| e.thread.as_ref() == Some(&id) && e.key.starts_with("ask:"))
            {
                assert_eq!(entry.title, "Which label?");
                break entry.key;
            }
        }
    })
    .await
    .expect("gateway question in Inbox");
    println!("Gateway question in queue {key}");
    desktop.dock("1").await;
    let answer = Command::Queue(queue::Command::Answer {
        entry: key,
        answer: queue::Answer::Text { text: "Blue".into() },
    });
    assert_eq!(app.command(answer).await.unwrap(), Reply::Accepted);
    desktop.dock("clear").await;
    let row = format!("thread-{id}");
    desktop.click("main", &row).await;
    desktop.wait("main", "composer-input").await;
    desktop
        .call("input", json!({"type":"secondary-click","key":row}))
        .await;
    desktop.click("main", "menu-pin").await;
    desktop.wait("main", "toast-undo").await;
    println!("Pinned thread in the native context menu");
    assert_eq!(
        crate::e2e_composer::snapshot(&mut app, &id)
            .await
            .thread
            .sidebar
            .shelf,
        Shelf::Pinned
    );
    let frame = desktop.frame.clone();
    desktop.quit().await;
    let saved: Value = serde_json::from_slice(&fs::read(data.join("client/window.json")).unwrap()).unwrap();
    let placement = &saved["placement"];
    assert_eq!(
        ["x", "y", "w", "h"]
            .map(|k| placement[k].as_i64().unwrap())
            .as_slice(),
        frame
    );
    let again = Desktop::open(&data, &up, &[]).await;
    assert_eq!(again.frame, frame);
    again.quit().await;

    offscreen(&data, &up, &id, false).await;
    offscreen(&data, &up, &id, true).await;
    up.stop();
}

async fn offscreen(data: &Path, up: &Up, id: &ftll_protocol::ThreadId, repeat: bool) {
    let dir = tempfile::tempdir_in(data).unwrap();
    let out = dir.path();
    let row = format!("thread-{id}");
    let word = if repeat { "hello " } else { "zzqplxwrrd " };
    let steps = [
        json!({"t":0.1,"key":row,"wait_s":60}),
        json!({"t":0.6,"focus_key":"composer-input","wait_s":60}),
        json!({"t":0.7,"type":"key","name":"a","cmd":true}),
        json!({"t":0.8,"type":"type","text":word,"every":0.005}),
        json!({"t":1.1,"type":"key","name":"q","cmd":true}),
        json!({"t":1.2,"type":"move","key":"quit-hint","wait_s":60}),
        json!({"t":1.3,"type":"mark","name":"armed"}),
        json!({"t":1.5,"type":"key","name":"q","cmd":true,"repeat":repeat}),
        json!({"t":2.0,"type":"mark","name":"still-running"}),
    ];
    fs::write(out.join("script.json"), serde_json::to_vec(&steps).unwrap()).unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
    let mut cmd = tokio::process::Command::new(bin);
    cmd.current_dir(out)
        .args([
            "--realtime",
            "--script",
            "script.json",
            "--tree",
            "tree.json",
            "--tree-at",
            "mark:still-running",
            "--snap",
            "draft.png",
            "--crop",
            "composer-input",
            "--at",
            "mark:armed",
        ])
        .env("FTLL_DATA_DIR", data)
        .env("FTLL_CONFIG_DIR", data)
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_PORT", up.addr.port().to_string())
        .kill_on_drop(true);
    let result = timeout(3 * WAIT, cmd.output()).await.unwrap().unwrap();
    let log = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        log.contains("rune-mark armed ") && !log.contains("rune-mark still-running "),
        "{log}"
    );
    let tree: Value = serde_json::from_slice(&fs::read(out.join("tree.json")).unwrap()).unwrap();
    let elements = tree["elements"].as_array().unwrap();
    assert!(elements.iter().any(|e| e["key"] == "quit-hint"));
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == word)
    );
    assert_eq!(dots(&out.join("draft.png")), !repeat);
    println!(
        "Draft {word:?}, spelling dots {}. Cmd+Q showed the hint and quit on repeat={repeat}.",
        !repeat
    );
}

// Look for a run of separate red dots on one scan line inside the composer crop.
fn dots(path: &Path) -> bool {
    let mut reader = png::Decoder::new(std::io::Cursor::new(fs::read(path).unwrap()))
        .read_info()
        .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    let channels = info.color_type.samples();
    assert!(channels >= 3);
    bytes[..info.buffer_size()]
        .chunks_exact(info.line_size)
        .any(|row| {
            let mut last = false;
            let mut dots = 0;
            for rgb in row.chunks_exact(channels) {
                let red = rgb[0] > 200 && rgb[1] < 110 && rgb[2] < 110;
                if red && !last {
                    dots += 1;
                }
                last = red;
            }
            dots >= 5
        })
}
