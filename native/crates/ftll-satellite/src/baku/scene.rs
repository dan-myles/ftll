//! This machine's 3D scenes (B1, docs/FLEET.md §9.3): one Baku session per thread, named
//! `ftll-<thread>`, driven by `ftll_3d`.
//!
//! - **Each call is one `ba` process**: `ba --session ftll-<thread> <command> --json -`, the
//!   parameters on stdin. The CLI is stateless; Baku keeps the scene (and parks it when idle), so a
//!   satellite restart loses nothing and asking again by name reaches the same scene.
//! - **One call at a time per thread** ([`Scene::lock`]): Baku runs one command per session anyway,
//!   and `open` checks and acts under it.
//! - **Paths** an agent names are relative to its checkout, confined to it after symlinks.
//! - **Takes.** A call that commits an edit (`run` with `changed`, `open`, `restore`) is a take;
//!   watchers of the scene ([`Scene::stage`]) hear of it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ftll_mcp::tools::three_d::Action;
use ftll_protocol::ThreadId;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

use super::Home;

/// The most of `ba`'s output FTLL reads.
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// How long a call may take beyond its own timeout, and a call without one.
const SLACK: Duration = Duration::from_secs(60);
const DEFAULT_WAIT: Duration = Duration::from_secs(10 * 60);
/// Takes a scene keeps, newest last.
pub const MAX_TAKES: usize = 500;
/// Where renders go in a checkout when the agent names no path.
pub const RENDERS: &str = ".ftll/3d";

/// One committed edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Take {
    pub n: u32,
    /// What made it: `run`, `open`, `restore`.
    pub tool: String,
    /// What changed, in a few words.
    pub summary: String,
    /// The image the agent rendered with it, when it did.
    pub preview: Option<PathBuf>,
    pub at: ftll_protocol::Millis,
}

/// What watchers of a scene see.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stage {
    pub takes: Vec<Take>,
    /// The call running now, if any (`run`, `render`).
    pub busy: Option<String>,
    /// Whether the scene is open.
    pub open: bool,
}

/// One thread's scene.
pub struct Scene {
    pub thread: ThreadId,
    pub session: String,
    lock: tokio::sync::Mutex<()>,
    stage: watch::Sender<Stage>,
    used: Mutex<Instant>,
    /// The snapshots saved before each edit, oldest first: `restore` with `steps: -k` goes back
    /// to the k-th from the end.
    undo: Mutex<Vec<String>>,
}

impl Scene {
    fn new(thread: &ThreadId) -> Self {
        Self {
            thread: thread.clone(),
            session: session_name(thread),
            lock: tokio::sync::Mutex::new(()),
            stage: watch::channel(Stage::default()).0,
            used: Mutex::new(Instant::now()),
            undo: Mutex::new(Vec::new()),
        }
    }

    pub fn stage(&self) -> watch::Receiver<Stage> {
        self.stage.subscribe()
    }

    /// How long since a call last used it.
    pub fn idle(&self) -> Duration {
        self.used.lock().unwrap_or_else(PoisonError::into_inner).elapsed()
    }

    fn touch(&self) {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn busy(&self, what: Option<&str>) {
        self.stage.send_modify(|s| s.busy = what.map(str::to_owned));
    }

    fn take(&self, tool: &str, summary: String, preview: Option<PathBuf>) {
        self.stage.send_modify(|s| {
            let n = s.takes.last().map_or(1, |t| t.n + 1);
            s.takes.push(Take {
                n,
                tool: tool.to_owned(),
                summary,
                preview,
                at: ftll_store::now(),
            });
            if s.takes.len() > MAX_TAKES {
                s.takes.remove(0);
            }
            s.open = true;
        });
    }
}

/// Baku's session for `thread`: `ftll-` and the thread id in the characters a session name takes.
pub fn session_name(thread: &ThreadId) -> String {
    let id: String = thread
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("ftll-{id}")
}

/// Every scene this satellite drives, by thread.
#[derive(Default)]
pub struct Scenes {
    by_thread: Mutex<HashMap<ThreadId, Arc<Scene>>>,
    /// Told whenever a scene opens or closes.
    changed: watch::Sender<u64>,
}

static SCENES: OnceLock<Scenes> = OnceLock::new();

pub fn scenes() -> &'static Scenes {
    SCENES.get_or_init(Scenes::default)
}

impl Scenes {
    pub fn get(&self, thread: &ThreadId) -> Option<Arc<Scene>> {
        self.by_thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(thread)
            .cloned()
    }

    fn get_or_add(&self, thread: &ThreadId) -> Arc<Scene> {
        let mut all = self.by_thread.lock().unwrap_or_else(PoisonError::into_inner);
        all.entry(thread.clone())
            .or_insert_with(|| Arc::new(Scene::new(thread)))
            .clone()
    }

    fn remove(&self, thread: &ThreadId) {
        self.by_thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(thread);
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A scene Baku kept across a restart: open, its last use now.
    pub fn adopt(&self, thread: &ThreadId) {
        let scene = self.get_or_add(thread);
        scene.stage.send_modify(|s| s.open = true);
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn all(&self) -> Vec<Arc<Scene>> {
        self.by_thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    /// How many scenes are open, now and as that changes.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
}

/// Runs `ba --session <session> <command> --json -` with `params` on stdin and answers its JSON,
/// or Baku's error in words.
pub async fn ba(
    home: &Home,
    session: &str,
    command: &str,
    params: &Value,
    wait: Duration,
) -> Result<Value, String> {
    let program = super::program().ok_or("Baku isn't installed on this machine.")?;
    let mut child = home.command(&program);
    child
        .args(["--session", session, command, "--json", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = child.spawn().map_err(|e| format!("Couldn't start Baku: {e}"))?;
    let input = serde_json::to_vec(params).map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&input)
            .await
            .map_err(|e| format!("Couldn't talk to Baku: {e}"))?;
    }
    let mut stdout = child.stdout.take().ok_or("Baku has no output")?;
    let mut stderr = child.stderr.take().ok_or("Baku has no output")?;
    let read = async {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut stdout = (&mut stdout).take(MAX_OUTPUT as u64 + 1);
        let mut stderr = (&mut stderr).take(64 * 1024);
        let (a, b) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        a.and(b).map(|_| (out, err))
    };
    let (out, err) = match tokio::time::timeout(wait, read).await {
        Ok(Ok(both)) => both,
        Ok(Err(e)) => return Err(format!("Couldn't read Baku's answer: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            return Err(format!(
                "Baku took longer than {} s; the call was stopped.",
                wait.as_secs()
            ));
        }
    };
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if out.len() > MAX_OUTPUT {
        return Err("Baku's answer was larger than 8 MB; return less.".into());
    }
    // An answer comes on stdout; a refusal (`{"error": …, "ok": false}`) on stderr.
    let answer = if out.iter().all(u8::is_ascii_whitespace) {
        &err
    } else {
        &out
    };
    let value: Value = serde_json::from_slice(answer).map_err(|_| {
        let said = String::from_utf8_lossy(answer).trim().to_owned();
        format!(
            "Baku answered something that isn't JSON: {}",
            said.chars().take(2000).collect::<String>()
        )
    })?;
    if let Some(error) = value
        .get("error")
        .filter(|_| value.get("ok") == Some(&Value::Bool(false)) || !status.success())
    {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Baku refused the call");
        let code = error.get("code").and_then(Value::as_str).unwrap_or("ERROR");
        let hint = error
            .get("fix_hint")
            .and_then(Value::as_str)
            .map(|h| format!(" {h}"))
            .unwrap_or_default();
        let details = error
            .get("details")
            .map(|d| format!(" Details: {d}"))
            .unwrap_or_default();
        return Err(format!("{code}: {message}.{hint}{details}"));
    }
    Ok(value)
}

/// `path` inside `root` for a file to be written: relative, its folder made, and confined to
/// `root` after symlinks.
pub fn out_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    use crate::files::fsops;
    let rel = fsops::relative(path).map_err(|e| e.message)?;
    let name = rel
        .file_name()
        .ok_or_else(|| format!("`{path}` names no file"))?
        .to_owned();
    let parent = rel.parent().unwrap_or(Path::new(""));
    if !parent.as_os_str().is_empty() {
        fsops::open_root(root)
            .map_err(|e| e.message)?
            .create_dir_all(parent)
            .map_err(|e| format!("Couldn't make `{}`: {e}", parent.display()))?;
        let dir = fsops::resolve_inside(root, &parent.to_string_lossy()).map_err(|e| e.message)?;
        Ok(dir.join(name))
    } else {
        Ok(root.join(name))
    }
}

/// An existing file inside `root`.
fn in_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    crate::files::fsops::resolve_inside(root, path).map_err(|e| e.message)
}

fn merge(mut base: Map<String, Value>, options: Option<Value>) -> Value {
    if let Some(Value::Object(extra)) = options {
        for (key, value) in extra {
            base.entry(key).or_insert(value);
        }
    }
    Value::Object(base)
}

/// What a run changed, in a few words: `added Rock, Tower; changed Scene`.
fn summary(changed: &Value) -> String {
    let mut words = Vec::new();
    for (verb, key) in [
        ("added", "added_names"),
        ("changed", "changed_names"),
        ("removed", "removed_names"),
    ] {
        let names: Vec<&str> = changed
            .get("objects")
            .and_then(|o| o.get(key))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).take(4).collect())
            .unwrap_or_default();
        if !names.is_empty() {
            words.push(format!("{verb} {}", names.join(", ")));
        }
    }
    if words.is_empty() {
        "edited the scene".into()
    } else {
        words.join("; ")
    }
}

/// Answers one `ftll_3d` call from `thread`, whose checkout is `root`.
pub async fn call(home: &Home, thread: &ThreadId, root: &Path, action: Action) -> Result<Value, String> {
    let root =
        std::fs::canonicalize(root).map_err(|e| format!("FTLL can't find this thread's checkout: {e}"))?;
    let all = scenes();
    // Close and the actions that need an open scene don't make one.
    let scene = match &action {
        Action::Open { .. } | Action::Describe { .. } => all.get_or_add(thread),
        _ => match all.get(thread) {
            Some(scene) => scene,
            None if adopt(home, thread).await => all.get_or_add(thread),
            None => return Err("This thread has no 3D scene open. Call `open` first.".into()),
        },
    };
    let _one = scene.lock.lock().await;
    scene.touch();
    let session = scene.session.clone();
    let wait = DEFAULT_WAIT;
    match action {
        Action::Open {
            path,
            fresh,
            width,
            height,
            fps,
        } => {
            if !fresh && scene.stage.borrow().open {
                let info = ba(home, &session, "session.info", &json!({}), wait).await?;
                return Ok(
                    json!({ "session": session, "already_open": true, "objects": info.get("object_count"), "file": info.get("filepath") }),
                );
            }
            let opened = match path {
                Some(path) => {
                    let file = in_path(&root, &path)?;
                    ba(home, &session, "session.open", &json!({ "path": file }), wait).await?
                }
                None => {
                    let mut params = Map::new();
                    for (key, value) in [("width", width), ("height", height), ("fps", fps)] {
                        if let Some(value) = value {
                            params.insert(key.into(), value.into());
                        }
                    }
                    ba(home, &session, "session.reset", &Value::Object(params), wait).await?
                }
            };
            scene.take("open", "opened the scene".into(), None);
            all.changed.send_modify(|n| *n = n.wrapping_add(1));
            Ok(json!({ "session": session, "opened": opened }))
        }
        Action::Run {
            code,
            params,
            post,
            timeout_ms,
            options,
        } => {
            let mut base = Map::new();
            base.insert("code".into(), code.into());
            base.insert("root".into(), root.display().to_string().into());
            base.insert("module_paths".into(), json!([root.display().to_string()]));
            if let Some(params) = params {
                base.insert("params".into(), params);
            }
            if let Some(post) = post {
                base.insert("post".into(), post);
            }
            if let Some(ms) = timeout_ms {
                base.insert("timeout_ms".into(), ms.into());
            }
            let wait = timeout_ms.map_or(DEFAULT_WAIT, |ms| Duration::from_millis(ms) + SLACK);
            scene.busy(Some("run"));
            // A snapshot before each edit, so `restore` with `steps: -1` always undoes the last.
            let n = scene.stage.borrow().takes.last().map_or(0, |t| t.n);
            let before = format!("ftll-before-{n}");
            let saved = ba(home, &session, "snapshot.save", &json!({ "name": before }), wait).await;
            if let Err(why) = &saved {
                tracing::debug!(%why, "no snapshot before an edit");
            }
            let ran = ba(home, &session, "script.run", &merge(base, options), wait).await;
            if saved.is_ok() && ran.as_ref().is_ok_and(|r| r.get("changed").is_some()) {
                let mut undo = scene.undo.lock().unwrap_or_else(PoisonError::into_inner);
                undo.push(before);
                if undo.len() > MAX_TAKES {
                    undo.remove(0);
                }
            }
            scene.busy(None);
            let ran = ran?;
            if let Some(changed) = ran.get("changed") {
                let preview = ran
                    .get("previews")
                    .and_then(Value::as_array)
                    .and_then(|p| p.last())
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                scene.take("run", summary(changed), preview);
            }
            Ok(ran)
        }
        Action::Render {
            path,
            preset,
            engine,
            width,
            height,
            samples,
            frame,
            options,
        } => {
            let n = scene.stage.borrow().takes.last().map_or(0, |t| t.n);
            let path = path.unwrap_or_else(|| format!("{RENDERS}/render-{n:03}.png"));
            let mut base = Map::new();
            base.insert(
                "path".into(),
                out_path(&root, &path)?.display().to_string().into(),
            );
            base.insert("attach".into(), "none".into());
            for (key, value) in [
                ("preset", preset.map(Value::from)),
                ("engine", engine.map(Value::from)),
            ] {
                if let Some(value) = value {
                    base.insert(key.into(), value);
                }
            }
            for (key, value) in [("width", width), ("height", height), ("samples", samples)] {
                if let Some(value) = value {
                    base.insert(key.into(), value.into());
                }
            }
            if let Some(frame) = frame {
                base.insert("frame".into(), frame.into());
            }
            scene.busy(Some("render"));
            let rendered = ba(home, &session, "render.frame", &merge(base, options), wait).await;
            scene.busy(None);
            let mut rendered = rendered?;
            rendered["read_it"] = json!(format!("Read {path} to look at it."));
            Ok(rendered)
        }
        Action::Inspect { options } => {
            ba(home, &session, "scene.inspect", &merge(Map::new(), options), wait).await
        }
        Action::Snapshot { name } => {
            ba(home, &session, "snapshot.save", &json!({ "name": name }), wait).await
        }
        Action::Restore { name, steps } => {
            let params = match (name, steps) {
                (Some(name), _) => json!({ "name": name }),
                // Back past the last `k` edits: the snapshot FTLL saved before the k-th from the end.
                (None, Some(steps)) if steps < 0 => {
                    let mut undo = scene.undo.lock().unwrap_or_else(PoisonError::into_inner);
                    let k = steps.unsigned_abs() as usize;
                    if k > undo.len() {
                        return Err(format!("Only {} edits can be undone.", undo.len()));
                    }
                    let keep = undo.len() - k;
                    let name = undo[keep].clone();
                    undo.truncate(keep);
                    json!({ "name": name })
                }
                (None, Some(steps)) => json!({ "steps": steps }),
                (None, None) => return Err("`restore` takes `name` or `steps`.".into()),
            };
            let restored = ba(home, &session, "snapshot.restore", &params, wait).await?;
            scene.take("restore", "restored a snapshot".into(), None);
            Ok(restored)
        }
        Action::Describe { command, topic } => describe(home, command, topic).await,
        Action::Close { path } => {
            let path = path.unwrap_or_else(|| "scene.blend".into());
            let file = out_path(&root, &path)?;
            let saved = ba(home, &session, "session.save", &json!({ "path": file }), wait).await?;
            let _ = ba(home, &session, "session.shutdown", &json!({}), wait).await;
            drop(_one);
            all.remove(thread);
            Ok(json!({ "saved": path, "baku": saved }))
        }
    }
}

/// Saves `thread`'s scene into its checkout `root` and renders it once with the scene's camera.
/// Answers the two paths, relative to the checkout; no render when the scene can't (no camera).
pub async fn finish(home: &Home, thread: &ThreadId, root: &Path) -> Result<(String, Option<String>), String> {
    let root = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let scene = scenes().get_or_add(thread);
    let _one = scene.lock.lock().await;
    let (blend, png) = super::settle::files();
    let file = out_path(&root, &blend)?;
    // A plain save (not `copy`) replaces the file, so settling twice is fine.
    ba(
        home,
        &scene.session,
        "session.save",
        &json!({ "path": file }),
        DEFAULT_WAIT,
    )
    .await?;
    let image = out_path(&root, &png)?;
    let rendered = ba(
        home,
        &scene.session,
        "render.frame",
        &json!({ "path": image, "preset": "eevee_fast", "width": 1280, "height": 720, "attach": "none" }),
        DEFAULT_WAIT,
    )
    .await;
    if let Err(why) = &rendered {
        tracing::debug!(%why, "a settling scene didn't render");
    }
    Ok((blend, rendered.ok().map(|_| png)))
}

/// Shuts `thread`'s Baku session down and forgets the scene.
pub async fn end(home: &Home, thread: &ThreadId) {
    let session = session_name(thread);
    if let Some(scene) = scenes().get(thread) {
        let _one = scene.lock.lock().await;
        let _ = ba(
            home,
            &session,
            "session.shutdown",
            &json!({}),
            Duration::from_secs(60),
        )
        .await;
    } else {
        let _ = ba(
            home,
            &session,
            "session.shutdown",
            &json!({}),
            Duration::from_secs(60),
        )
        .await;
    }
    scenes().remove(thread);
}

/// Whether Baku still holds this thread's session (after a satellite restart, say).
async fn adopt(home: &Home, thread: &ThreadId) -> bool {
    let session = session_name(thread);
    listed(home).await.iter().any(|s| *s == session)
}

/// The FTLL sessions Baku holds, live or parked.
pub async fn listed(home: &Home) -> Vec<String> {
    let Ok(list) = ba(home, "ftll", "session.list", &json!({}), Duration::from_secs(30)).await else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for key in ["sessions", "entries"] {
        for entry in list.get(key).and_then(Value::as_array).into_iter().flatten() {
            let name = entry
                .as_str()
                .or_else(|| entry.get("session").and_then(Value::as_str))
                .or_else(|| entry.get("id").and_then(Value::as_str))
                .or_else(|| entry.get("name").and_then(Value::as_str));
            if let Some(name) = name.filter(|n| n.starts_with("ftll-")) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

async fn describe(home: &Home, command: Option<String>, topic: Option<String>) -> Result<Value, String> {
    let program = super::program().ok_or("Baku isn't installed on this machine.")?;
    let mut child = home.command(&program);
    match (&command, &topic) {
        (Some(command), _) => child.args(["describe", command, "--full"]),
        (None, _) => child.arg("guide"),
    };
    let out = tokio::time::timeout(Duration::from_secs(30), child.output())
        .await
        .map_err(|_| "Baku took too long to answer.".to_owned())?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let text = match topic {
        // A topic is a section of the guide: from its heading to the next one.
        Some(topic) if command.is_none() => section(&text, &topic).unwrap_or(text),
        _ => text,
    };
    Ok(json!({ "text": text }))
}

fn section(guide: &str, topic: &str) -> Option<String> {
    let lower = topic.to_lowercase();
    let lines: Vec<&str> = guide.lines().collect();
    let start = lines
        .iter()
        .position(|l| !l.starts_with(' ') && l.to_lowercase().contains(&lower))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| !l.is_empty() && !l.starts_with(' '))
        .map_or(lines.len(), |i| start + 1 + i);
    Some(lines[start..end].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real Baku: a scene opens, an edit is a take, a render lands in the checkout, an undo is a
    /// take, and close saves the .blend there. Run explicitly with an installed `ba`:
    /// `FTLL_BAKU_BIN=…/ba cargo test -p ftll-satellite --lib baku::scene -- --ignored`
    #[tokio::test]
    #[ignore = "needs a real Baku: FTLL_BAKU_BIN"]
    async fn a_scene_is_built_rendered_undone_and_saved_with_a_real_baku() {
        assert!(std::env::var_os("FTLL_BAKU_BIN").is_some(), "set FTLL_BAKU_BIN");
        let data = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let home = Home::new(data.path());
        let thread = ThreadId(format!("thr_{}", uuid::Uuid::new_v4().simple()));
        let act = |v: Value| ftll_mcp::tools::three_d::action(&v).unwrap();
        call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "open", "width": 320, "height": 180})),
        )
        .await
        .unwrap();
        let stage = scenes().get(&thread).unwrap().stage();
        let ran = call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "run", "code": "bpy.ops.mesh.primitive_cube_add({size: 2}); const cam = D.objects.new('Camera', D.cameras.new('cam')); C.scene.collection.objects.link(cam); cam.location = [6, -6, 4]; cam.rotation_euler = [1.1, 0, 0.785]; C.scene.camera = cam; return D.objects.length"})),
        )
        .await
        .unwrap();
        assert_eq!(ran["result"], json!(2), "{ran}");
        assert_eq!(stage.borrow().takes.len(), 2, "open and the edit");
        let rendered = call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "render", "preset": "workbench"})),
        )
        .await;
        // Workbench needs a GPU session; Cycles stands in without one.
        let rendered = match rendered {
            Ok(r) => r,
            Err(_) => call(
                &home,
                &thread,
                checkout.path(),
                act(json!({"action": "render", "engine": "CYCLES", "samples": 2})),
            )
            .await
            .unwrap(),
        };
        assert!(
            checkout.path().join(".ftll/3d/render-002.png").is_file(),
            "{rendered}"
        );
        call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "restore", "steps": -1})),
        )
        .await
        .unwrap();
        assert_eq!(stage.borrow().takes.last().unwrap().tool, "restore");
        let closed = call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "close", "path": "out/model.blend"})),
        )
        .await
        .unwrap();
        assert!(checkout.path().join("out/model.blend").is_file(), "{closed}");
        assert!(scenes().get(&thread).is_none());
        assert!(
            call(&home, &thread, checkout.path(), act(json!({"action": "inspect"})))
                .await
                .is_err(),
            "closed means closed"
        );
    }

    #[test]
    fn session_names_are_baku_safe_and_one_per_thread() {
        assert_eq!(session_name(&ThreadId("thr_ab12".into())), "ftll-thr_ab12");
        assert_eq!(session_name(&ThreadId("T/1 x".into())), "ftll-t-1-x");
    }

    #[test]
    fn a_runs_summary_names_what_it_touched() {
        let changed = json!({ "objects": { "added_names": ["Rock", "Tower"], "changed_names": [], "removed_names": [] } });
        assert_eq!(summary(&changed), "added Rock, Tower");
        assert_eq!(summary(&json!({})), "edited the scene");
    }

    #[test]
    fn output_paths_stay_in_the_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let out = out_path(&root, ".ftll/3d/a.png").unwrap();
        assert_eq!(out, root.join(".ftll/3d/a.png"));
        assert!(out_path(&root, "../escape.png").is_err());
        assert!(out_path(&root, "/etc/x.png").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp", root.join("out")).unwrap();
            assert!(out_path(&root, "out/x.png").is_err(), "a symlink out is refused");
        }
    }
}
