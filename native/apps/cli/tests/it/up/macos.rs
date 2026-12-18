use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStderr};
use tokio::time::timeout;

use super::{Up, WAIT};

pub(super) struct Desktop {
    child: Child,
    log: Lines<BufReader<ChildStderr>>,
    inspector: Inspector,
    _dir: tempfile::TempDir,
}

pub(crate) struct Inspector(pub(crate) BufReader<UnixStream>);
impl Inspector {
    pub(crate) async fn call(&mut self, method: &str, mut params: Value) -> Value {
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
        let bin = Path::new(env!("CARGO_BIN_EXE_ftll")).with_file_name("ftll-desktop");
        Self::open_binary(data, addr, args, &bin, |_| {}).await
    }

    pub(super) async fn open_binary(
        data: &Path,
        addr: std::net::SocketAddr,
        args: &[&str],
        bin: &Path,
        configure: impl FnOnce(&mut tokio::process::Command),
    ) -> Self {
        let out = tempfile::tempdir_in("/tmp").unwrap();
        // H1: a shell outside the login session starts the window through a launcher.
        let mut child = match std::env::var_os("FTLL_DESKTOP_LAUNCHER") {
            Some(launcher) => {
                let mut command = tokio::process::Command::new(launcher);
                command.arg(bin);
                command
            }
            None => tokio::process::Command::new(bin),
        };
        configure(&mut child);
        let mut child = child
            .args(args)
            .current_dir(out.path())
            .args(["--inspect-socket", "app.sock"])
            .env("FTLL_INSPECT_NATIVE", "1")
            .env("FTLL_DATA_DIR", data)
            .env("FTLL_CONFIG_DIR", data)
            .env("FTLL_KEYCHAIN", "file")
            .env("FTLL_PORT", addr.port().to_string())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let (menu, frame) = timeout(WAIT, async {
            let mut menu = String::new();
            let mut last = String::new();
            let mut frame = vec![];
            while let Some(line) = log.next_line().await.unwrap() {
                last.clone_from(&line);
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
            panic!("desktop exited during startup ({:?}): {last}", child.try_wait())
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
}
