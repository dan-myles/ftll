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
    pub name: Option<String>,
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

    fn take(&self, tool: &str, summary: String, preview: Option<PathBuf>, source: Option<&str>) {
        self.stage.send_modify(|s| {
            if tool == "open" {
                s.name = source.and_then(|path| Path::new(path).file_name()?.to_str().map(str::to_owned));
            }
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
            let opened = match path.as_deref() {
                Some(path) => match in_path(&root, path) {
                    Ok(file) => ba(home, &session, "session.open", &json!({ "path": file }), wait).await,
                    Err(why) => Err(why),
                },
                None => {
                    let mut params = Map::new();
                    for (key, value) in [("width", width), ("height", height), ("fps", fps)] {
                        if let Some(value) = value {
                            params.insert(key.into(), value.into());
                        }
                    }
                    ba(home, &session, "session.reset", &Value::Object(params), wait).await
                }
            };
            let opened = match opened {
                Ok(opened) => opened,
                // A scene that never opened is no scene: nothing watches it, nothing settles it.
                Err(why) => {
                    if !scene.stage.borrow().open {
                        drop(_one);
                        all.remove(thread);
                    }
                    return Err(why);
                }
            };
            scene.take("open", "opened the scene".into(), None, path.as_deref());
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
                scene.take("run", summary(changed), preview, None);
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
            scene.take("restore", "restored a snapshot".into(), None, None);
            Ok(restored)
        }
        Action::Describe { command, topic } => describe(home, command, topic).await,
        Action::Close { path } => {
            let path = path.unwrap_or_else(|| "scene.blend".into());
            let file = out_path(&root, &path)?;
            let saved = ba(home, &session, "session.save", &json!({ "path": file }), wait).await?;
            // The finished model, rendered once beside the .blend: through its own camera, else
            // FTLL's viewport camera.
            let png = Path::new(&path)
                .with_extension("png")
                .to_string_lossy()
                .into_owned();
            let image = out_path(&root, &png)?;
            let rendered = match ba(
                home,
                &session,
                "render.frame",
                &json!({ "path": image, "preset": "eevee_fast", "width": 1280, "height": 720, "attach": "none" }),
                wait,
            )
            .await
            {
                Ok(_) => true,
                Err(_) => render_view(home, &session, &image, (1024, 1024), -0.9, 0.42, false, None).await.is_ok(),
            };
            let _ = ba(home, &session, "session.shutdown", &json!({}), wait).await;
            drop(_one);
            all.remove(thread);
            Ok(json!({ "saved": path, "render": rendered.then_some(png), "baku": saved }))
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

// The 3D tab (B1, docs/FLEET.md §9.4)
/// FTLL's viewport camera: it frames every visible mesh from `params.yaw` and `params.pitch`,
/// lights a scene that has no light, renders to `params.path`, then throws, so Baku's atomic
/// rollback takes the camera and light away again and the agent's scene is as it was. The
/// thrown message carries the render's time.
const VIEWPORT: &str = r#"
const yaw = params.yaw, pitch = params.pitch;
// Each visible mesh's world bounds; flat ones (a sea, a ground plane: far wider than tall) are
// framed only when nothing stands up, so the subject fills the frame.
let lights = 0;
const boxes = [];
for (const o of D.objects) {
  if (o.type === 'LIGHT') lights += 1;
  if (o.type !== 'MESH' || o.hide_render) continue;
  const a = [Infinity, Infinity, Infinity], b = [-Infinity, -Infinity, -Infinity];
  for (const corner of o.bound_box) {
    const w = o.matrix_world.matmul(new Vector([corner[0], corner[1], corner[2]]));
    for (let i = 0; i < 3; i++) { a[i] = Math.min(a[i], w[i]); b[i] = Math.max(b[i], w[i]); }
  }
  const flat = (b[2] - a[2]) < 0.05 * Math.max(b[0] - a[0], b[1] - a[1]);
  boxes.push({ a, b, flat });
}
const standing = boxes.filter(x => !x.flat);
const framed = standing.length ? standing : boxes;
const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
for (const x of framed) for (let i = 0; i < 3; i++) { lo[i] = Math.min(lo[i], x.a[i]); hi[i] = Math.max(hi[i], x.b[i]); }
const meshes = framed.length;
// The framing a viewer already has (`params.keep`) stays while everything framed fits inside it,
// so takes line up and cross-fade in place. Otherwise frame anew, with headroom so a growing
// model doesn't reframe every take, and say so.
const keep = params.keep;
let fits = !!keep;
if (keep) {
  for (const x of framed) for (const cx of [x.a[0], x.b[0]]) for (const cy of [x.a[1], x.b[1]]) for (const cz of [x.a[2], x.b[2]]) {
    if (Math.hypot(cx - keep.mid[0], cy - keep.mid[1], cz - keep.mid[2]) > keep.radius) fits = false;
  }
}
const mid = fits ? keep.mid : meshes ? [0, 1, 2].map(i => (lo[i] + hi[i]) / 2) : [0, 0, 0];
const radius = fits ? keep.radius : (meshes ? Math.max(0.5, Math.hypot(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]) / 2) : 2) * 1.15;
const reframed = !!keep && !fits;
const data = D.cameras.new('ftll-view');
data.lens = 50;
const cam = D.objects.new('ftll-view', data);
C.scene.collection.objects.link(cam);
// The narrower of the two angles, so the whole scene fits either way.
const fov = 2 * Math.atan(18 / data.lens * Math.min(1, params.aspect));
// The bounding sphere is generous for boxy scenes: a little inside it still leaves a margin.
const far = radius / Math.sin(fov / 2) * 0.9;
cam.location = [
  mid[0] + far * Math.cos(pitch) * Math.cos(yaw),
  mid[1] + far * Math.cos(pitch) * Math.sin(yaw),
  mid[2] + far * Math.sin(pitch),
];
cam.rotation_euler = new Vector(mid).sub(cam.location).to_track_quat('-Z', 'Y').to_euler();
data.clip_end = far * 4 + radius * 4;
C.scene.camera = cam;
if (!lights) {
  const sun = D.objects.new('ftll-sun', D.lights.new('ftll-sun', 'SUN'));
  sun.data.energy = 3;
  sun.rotation_euler = [0.7, 0.2, yaw + 0.6];
  C.scene.collection.objects.link(sun);
}
const out = await ba.render.frame(params.render);
throw new Error('ftll-view:' + JSON.stringify({ ms: Math.round(out.render_ms ?? 0), mid, radius, reframed }) + ':ftll-end');
"#;

/// Where FTLL's viewport camera looks: the sphere it frames.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Framing {
    pub mid: [f32; 3],
    pub radius: f32,
}

/// A frame the viewport rendered: how long it took, the framing it used, and whether it had to
/// frame anew because the model outgrew the framing it was given.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct Viewed {
    pub ms: u32,
    #[serde(flatten)]
    pub framing: Framing,
    pub reframed: bool,
}

/// Renders `thread`'s scene from FTLL's viewport camera at `size`, `yaw` and `pitch` into `path`,
/// keeping `keep`'s framing while the model fits it, with Workbench (`draft`) or EEVEE, falling
/// back to Cycles where Baku has no GPU. Waits behind the agent's own call, if one runs.
#[expect(
    clippy::too_many_arguments,
    reason = "a render's camera (size, yaw, pitch, framing) and quality, set per call"
)]
pub async fn view(
    home: &Home,
    scene: &Scene,
    path: &Path,
    size: (u32, u32),
    yaw: f32,
    pitch: f32,
    draft: bool,
    keep: Option<Framing>,
) -> Result<Viewed, String> {
    let _one = scene.lock.lock().await;
    render_view(home, &scene.session, path, size, yaw, pitch, draft, keep).await
}

/// [`view`], for a caller that already holds the scene's lock.
#[expect(
    clippy::too_many_arguments,
    reason = "a render's camera (size, yaw, pitch, framing) and quality, set per call"
)]
async fn render_view(
    home: &Home,
    session: &str,
    path: &Path,
    size: (u32, u32),
    yaw: f32,
    pitch: f32,
    draft: bool,
    keep: Option<Framing>,
) -> Result<Viewed, String> {
    let preset = if draft { "workbench" } else { "eevee_fast" };
    let attempts = [
        // Transparent film: draft and final frames sit on the panel's own colour, so a drag
        // doesn't flash between Workbench's white and EEVEE's black.
        json!({ "preset": preset, "width": size.0, "height": size.1, "attach": "none", "path": path, "film_transparent": true }),
        json!({ "engine": "CYCLES", "samples": 4, "width": size.0, "height": size.1, "attach": "none", "path": path, "film_transparent": true }),
    ];
    let mut last = String::new();
    for render in attempts {
        let aspect = size.1 as f32 / size.0.max(1) as f32;
        let params = json!({ "yaw": yaw, "pitch": pitch, "aspect": aspect, "render": render, "keep": keep });
        let ran = ba(
            home,
            session,
            "script.run",
            &json!({ "code": VIEWPORT, "params": params, "timeout_ms": 120_000 }),
            Duration::from_secs(180),
        )
        .await;
        match ran {
            // The script always throws once it rendered: that is its way back to the scene as it
            // was. The message carries what it did, as JSON between its two markers.
            Err(why) if why.contains("ftll-view:") => {
                let said = why
                    .split("ftll-view:")
                    .nth(1)
                    .and_then(|rest| rest.split(":ftll-end").next())
                    .unwrap_or_default();
                return serde_json::from_str(said).map_err(|e| format!("the viewport said {said:?}: {e}"));
            }
            Err(why) => last = why,
            Ok(_) => last = "the viewport script didn't render".into(),
        }
    }
    Err(last)
}

/// Whether Baku still holds this thread's session (after a satellite restart, say).
async fn adopt(home: &Home, thread: &ThreadId) -> bool {
    let session = session_name(thread);
    listed(home).await.contains(&session)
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
        assert_eq!(
            closed["render"],
            json!("out/model.png"),
            "close renders the model once: {closed}"
        );
        assert!(checkout.path().join("out/model.png").is_file());
        assert!(scenes().get(&thread).is_none());
        assert!(
            call(&home, &thread, checkout.path(), act(json!({"action": "inspect"})))
                .await
                .is_err(),
            "closed means closed"
        );
        let _ = std::fs::remove_dir_all(home.runtime());
    }

    /// The viewport camera renders a scene that has no camera or light of its own, from two
    /// sides, and leaves nothing behind: the agent's scene is as it was. Run explicitly with a
    /// real `ba` (as above).
    #[tokio::test]
    #[ignore = "needs a real Baku: FTLL_BAKU_BIN"]
    async fn the_viewport_renders_any_scene_and_leaves_it_as_it_was() {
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
        call(
            &home,
            &thread,
            checkout.path(),
            act(json!({"action": "run", "code": "bpy.ops.mesh.primitive_ico_sphere_add({subdivisions: 2, radius: 1}); bpy.ops.mesh.primitive_cube_add({size: 1, location: [2, 0, 0]})"})),
        )
        .await
        .unwrap();
        let scene = scenes().get(&thread).unwrap();
        let mut times = Vec::new();
        for (i, (yaw, draft)) in [(0.0, false), (1.5, true), (1.5, false)].into_iter().enumerate() {
            let path = data.path().join(format!("v{i}.png"));
            let started = std::time::Instant::now();
            view(&home, &scene, &path, (480, 270), yaw, 0.4, draft, None)
                .await
                .unwrap();
            times.push(started.elapsed().as_millis());
            let png = std::fs::read(&path).unwrap();
            assert_eq!(&png[1..4], b"PNG");
        }
        assert_ne!(
            std::fs::read(data.path().join("v0.png")).unwrap(),
            std::fs::read(data.path().join("v2.png")).unwrap(),
            "another side"
        );
        println!("viewport frames end to end, ms: {times:?}");
        if let Some(keep) = std::env::var_os("FTLL_BAKU_KEEP") {
            for i in 0..3 {
                let _ = std::fs::copy(
                    data.path().join(format!("v{i}.png")),
                    std::path::Path::new(&keep).join(format!("v{i}.png")),
                );
            }
        }
        let inspected = call(&home, &thread, checkout.path(), act(json!({"action": "inspect"})))
            .await
            .unwrap();
        let text = inspected.to_string();
        assert!(
            !text.contains("ftll-view") && !text.contains("ftll-sun"),
            "nothing left behind: {text}"
        );
        end(&home, &thread).await;
        let _ = std::fs::remove_dir_all(home.runtime());
    }

    /// A low-poly lighthouse on a rock, one edit a take, with a viewport frame of each: the 3D
    /// tab's stand-in frames come from here (`FTLL_BAKU_KEEP` names where to keep them).
    #[tokio::test]
    #[ignore = "needs a real Baku: FTLL_BAKU_BIN"]
    async fn a_lighthouse_takes_shape_one_frame_a_take() {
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
            act(json!({"action": "open", "width": 1280, "height": 720})),
        )
        .await
        .unwrap();
        let paint = "function paint(o, name, rgb, glow) { const m = D.materials.new(name); m.use_nodes = true;             const b = m.node_tree.nodes.get('Principled BSDF'); b.inputs.get('Base Color').default_value = [rgb[0], rgb[1], rgb[2], 1];             b.inputs.get('Roughness').default_value = 0.8;             if (glow) { b.inputs.get('Emission Color').default_value = [rgb[0], rgb[1], rgb[2], 1]; b.inputs.get('Emission Strength').default_value = glow; }             m.diffuse_color = [rgb[0], rgb[1], rgb[2], 1]; o.data.materials.append(m); return o; }";
        let steps = [
            "bpy.ops.mesh.primitive_ico_sphere_add({subdivisions: 1, radius: 1.7, location: [0, 0, -0.2]}); const r = C.active_object; r.name = 'Rock'; r.scale = [1.2, 1, 0.5]; paint(r, 'rock', [0.32, 0.29, 0.26]);",
            "bpy.ops.mesh.primitive_cone_add({vertices: 8, radius1: 0.62, radius2: 0.42, depth: 2.6, location: [0, 0, 1.75]}); const t = C.active_object; t.name = 'Tower'; paint(t, 'white', [0.92, 0.9, 0.86]);",
            "for (const [i, z] of [[0, 1.1], [1, 2.2]]) { bpy.ops.mesh.primitive_cylinder_add({vertices: 8, radius: 0.66 - (z - 0.45) / 2.6 * 0.2, depth: 0.3, location: [0, 0, z]}); const b = C.active_object; b.name = 'Band' + i; paint(b, 'red' + i, [0.72, 0.1, 0.08]); }",
            "bpy.ops.mesh.primitive_cylinder_add({vertices: 8, radius: 0.36, depth: 0.5, location: [0, 0, 3.3]}); const l = C.active_object; l.name = 'Lamp'; paint(l, 'lamp', [1.0, 0.82, 0.35], 6); bpy.ops.mesh.primitive_cylinder_add({vertices: 8, radius: 0.56, depth: 0.08, location: [0, 0, 3.07]}); const g = C.active_object; g.name = 'Gallery'; paint(g, 'iron', [0.12, 0.12, 0.13]);",
            "bpy.ops.mesh.primitive_cone_add({vertices: 8, radius1: 0.48, radius2: 0.0, depth: 0.6, location: [0, 0, 3.85]}); const c = C.active_object; c.name = 'Roof'; paint(c, 'roof', [0.62, 0.08, 0.06]);",
            "bpy.ops.mesh.primitive_plane_add({size: 5.5, location: [0, 0, -0.35]}); const s = C.active_object; s.name = 'Sea'; paint(s, 'sea', [0.08, 0.22, 0.36]); const sun = D.objects.new('Sun', D.lights.new('Sun', 'SUN')); sun.data.energy = 3.5; sun.rotation_euler = [0.8, 0.15, -0.6]; C.scene.collection.objects.link(sun);",
        ];
        let keep = std::env::var_os("FTLL_BAKU_KEEP").map(std::path::PathBuf::from);
        let scene = scenes().get(&thread).unwrap();
        // The framing carries from take to take, as a watching viewer's does.
        let mut framing: Option<Framing> = None;
        let mut reframes = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let code = format!("{paint}\n{step}");
            let ran = call(
                &home,
                &thread,
                checkout.path(),
                act(json!({"action": "run", "code": code})),
            )
            .await;
            assert!(ran.is_ok(), "step {i}: {ran:?}");
            let path = data.path().join(format!("take-{i}.png"));
            let started = std::time::Instant::now();
            let viewed = view(&home, &scene, &path, (720, 720), -0.9, 0.42, false, framing)
                .await
                .unwrap();
            if viewed.reframed {
                reframes.push(i + 2);
            }
            framing = Some(viewed.framing);
            println!(
                "take {} framed in {} ms{}",
                i + 2,
                started.elapsed().as_millis(),
                if viewed.reframed { ", reframed" } else { "" }
            );
            if let Some(keep) = &keep {
                std::fs::copy(&path, keep.join(format!("take-{}.png", i + 1))).unwrap();
            }
        }
        assert_eq!(
            scene.stage().borrow().takes.len(),
            steps.len() + 1,
            "open and each step"
        );
        // A growing lighthouse keeps its framing for most takes: each new part appears in place.
        assert!(reframes.len() <= 2, "reframed at takes {reframes:?}");
        end(&home, &thread).await;
        let _ = std::fs::remove_dir_all(home.runtime());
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
