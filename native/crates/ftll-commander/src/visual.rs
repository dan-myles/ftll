//! Agents' visuals (V1): the `ftll_visual` tool, rendering visuals for the app, and the pages a
//! browser opens. See `docs/VISUALS.md`.
//!
//! - **The tool.** An agent calls `ftll_visual`; the call is the transcript item that shows the
//!   visual, so it lands in the caller's own thread (the caller comes from the link, never from
//!   arguments). The handler checks the source and renders it once in the dark theme at the
//!   transcript's width, so a visual that can't render fails the call with the reason and the
//!   agent can fix it; the light render follows in the background.
//! - **`visual.render`.** HTML (and a chart, for saving it) becomes a PNG with Blitz on the
//!   [`ftll_visual::Renderer`]'s threads, never a Tokio worker. Each render is keyed by the
//!   SHA-256 of what it depends on (the source, the theme, the width, the stylesheet's version):
//!   the same key renders once, also when two clients ask at the same moment, and is then served
//!   from memory as the blob it was stored as. Failures are kept too, so a document that is too
//!   slow is tried again only on request. A busy renderer leaves no cached failure.
//! - **`visual.open`.** The page as a browser shows it, kept for [`LINK_TTL`] under an
//!   unguessable token and served read-only at `GET /visual/<token>` on the commander's own port
//!   (beside the webhooks), under a policy that runs and loads nothing.
//! - **Collecting renders (S5).** A transcript names a visual by its source, never by a render,
//!   so a render is a cache: each one is recorded (`visual_renders`) with when it was last
//!   rendered or served, and [`collect`] removes those unused for [`RETAIN`], every
//!   [`COLLECT_EVERY`] and when the commander opens. A render an artifact version or a loadout
//!   names (the same bytes, so the same blob) stays, as does one the memory still hands out.
//!   Stores and collection take one lock, so a blob just handed to a caller is never removed
//!   under it; a render asked for again after it went is rendered again.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_mcp::tools::visual::{NAME, chart, parse};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::visual::{Command, Reply, Source, WIDTH};
use ftll_protocol::{ErrorCode, Millis, RpcError};
use ftll_visual::{RenderError, Renderer, Theme};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::Commander;
use crate::blobs::Blobs;
use crate::tools::{BoxFuture, Ctx, Done, Handler};

/// The width the tool renders at first: the transcript's measure.
pub const DEFAULT_WIDTH: u32 = 680;
/// How long a browser link works.
pub const LINK_TTL: Duration = Duration::from_secs(10 * 60);
/// Where pages are served, on the commander's port.
pub const PAGE_PREFIX: &str = "/visual/";
/// Renders and failures remembered.
const KEEP: usize = 512;
/// Pages kept for links at once; the oldest goes first.
const LINKS: usize = 64;
/// Threads rendering at once.
const THREADS: usize = 2;
// S5: collecting renders
/// How long an unused render is kept.
pub const RETAIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How often renders are collected.
pub const COLLECT_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// The most renders one collection removes.
const COLLECT_AT_MOST: usize = 1024;

/// The renders' table. A step on main never changes.
pub const VISUAL: ftll_store::Subject = ftll_store::Subject {
    name: "visual",
    steps: &[
        // 1: each render's blob, and when it was last rendered or served.
        "CREATE TABLE visual_renders (blob TEXT PRIMARY KEY, used_at INTEGER NOT NULL);",
    ],
    legacy: &[],
};

/// What one render came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub blob: ftll_protocol::lane::BlobId,
    pub width: u32,
    pub height: u32,
    pub cut: bool,
}

type Outcome = Result<Rendered, String>;

struct Page {
    html: String,
    expires: Millis,
}

#[derive(Default)]
struct State {
    done: HashMap<[u8; 32], Outcome>,
    order: VecDeque<[u8; 32]>,
    /// Renders stored or served since the last collection, with when (S5).
    uses: HashMap<ftll_protocol::lane::BlobId, Millis>,
    running: HashMap<[u8; 32], watch::Receiver<Option<Outcome>>>,
    links: HashMap<String, Page>,
    link_order: VecDeque<String>,
}

/// The commander's visuals: the renderer, what it has rendered, and the open links.
pub struct Visuals {
    renderer: Renderer,
    state: Arc<Mutex<State>>,
    blobs: Blobs,
    /// Held while a render is stored and recorded, and while renders are collected.
    storing: Arc<Mutex<()>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or_default()
}

/// What `source` renders as, for `theme` at `width`: a whole document, or why not.
fn document(source: &Source, theme: Theme, width: u32) -> Result<String, String> {
    match source {
        Source::Html { html, .. } => ftll_visual::html_document(html, theme).map_err(|e| e.to_string()),
        Source::Chart { spec, .. } => {
            let spec = chart(spec).map_err(|e| e.text)?;
            Ok(ftll_visual::chart::chart_document(&spec, theme, width))
        }
    }
}

fn key(source: &Source, theme: Theme, width: u32) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(ftll_visual::style_version().to_le_bytes());
    h.update([theme.dark() as u8]);
    h.update(width.to_le_bytes());
    h.update(serde_json::to_vec(source).unwrap_or_default());
    h.finalize().into()
}

impl Visuals {
    pub fn new(blobs: Blobs) -> Self {
        Self {
            renderer: Renderer::new(THREADS),
            state: Arc::default(),
            blobs,
            storing: Arc::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// `source` as a PNG blob: from memory when this key rendered before, joining a render of
    /// the same key already running, or rendering it now.
    pub async fn render(&self, source: &Source, theme: Theme, width: u32) -> Outcome {
        self.render_request(source, theme, width, false).await
    }

    async fn render_request(&self, source: &Source, theme: Theme, width: u32, retry: bool) -> Outcome {
        if !(WIDTH.0..=WIDTH.1).contains(&width) {
            return Err(RenderError::Width(width).to_string());
        }
        self.cached(key(source, theme, width), retry, self.draw(source, theme, width))
            .await
    }

    async fn draw(&self, source: &Source, theme: Theme, width: u32) -> Result<Rendered, RenderError> {
        let job_source = source.clone();
        let blobs = self.blobs.clone();
        let (storing, state) = (self.storing.clone(), self.state.clone());
        self.renderer
            .run(move || {
                let doc = document(&job_source, theme, width).map_err(RenderError::Failed)?;
                let png = ftll_visual::render_blocking(&doc, theme, width)?;
                // Stored and recorded as one step, so a collection never removes it in between.
                let _storing = lock(&storing);
                let blob = blobs
                    .store(&png.bytes)
                    .map_err(|e| RenderError::Failed(format!("storing it: {e}")))?;
                lock(&state).uses.insert(blob.clone(), now());
                Ok(Rendered {
                    blob,
                    width: png.width,
                    height: png.height,
                    cut: png.cut,
                })
            })
            .await
    }

    async fn cached(
        &self,
        key: [u8; 32],
        retry: bool,
        draw: impl Future<Output = Result<Rendered, RenderError>>,
    ) -> Outcome {
        let (tx, mut rx) = {
            let mut state = self.lock();
            match state.running.get(&key) {
                Some(rx) => (None, rx.clone()),
                None => {
                    match state.done.get(&key).cloned() {
                        Some(Ok(rendered)) => {
                            state.uses.insert(rendered.blob.clone(), now());
                            return Ok(rendered);
                        }
                        Some(Err(why)) if !retry => return Err(why),
                        Some(Err(_)) => {
                            state.done.remove(&key);
                            state.order.retain(|old| *old != key);
                        }
                        None => {}
                    }
                    let (tx, rx) = watch::channel(None);
                    state.running.insert(key, rx.clone());
                    (Some(tx), rx)
                }
            }
        };
        let Some(tx) = tx else {
            // Another caller renders this key: wait for its outcome.
            return match rx.wait_for(Option::is_some).await {
                Ok(outcome) => outcome
                    .clone()
                    .unwrap_or_else(|| Err("the render stopped".into())),
                Err(_) => Err("the render stopped before it finished; try again".into()),
            };
        };
        // Whatever happens below, the key stops running, so a later call tries again.
        struct Clear<'a>(&'a Visuals, [u8; 32]);
        impl Drop for Clear<'_> {
            fn drop(&mut self) {
                self.0.lock().running.remove(&self.1);
            }
        }
        let _clear = Clear(self, key);
        let outcome = draw.await;
        let keep = !matches!(outcome, Err(RenderError::Busy));
        let outcome = outcome.map_err(|e| match e {
            RenderError::Failed(why) => why,
            other => other.to_string(),
        });
        if keep {
            let mut state = self.lock();
            state.done.insert(key, outcome.clone());
            state.order.push_back(key);
            while state.order.len() > KEEP {
                if let Some(old) = state.order.pop_front() {
                    state.done.remove(&old);
                }
            }
        }
        tx.send_replace(Some(outcome.clone()));
        outcome
    }

    /// A link to `source` as a page, working for [`LINK_TTL`].
    pub async fn open(&self, source: &Source, theme: Theme, base: &str) -> Result<(String, Millis), String> {
        // Parsing and laying out is CPU work: the render threads do it, never a Tokio worker.
        let source = source.clone();
        let html = self
            .renderer
            .run(move || {
                let doc = document(&source, theme, 960).map_err(RenderError::Failed)?;
                Ok(ftll_visual::page::browser_page(source.title(), &doc))
            })
            .await
            .map_err(|e| match e {
                RenderError::Failed(why) => why,
                other => other.to_string(),
            })?;
        let mut token = [0u8; 24];
        getrandom::fill(&mut token).map_err(|e| e.to_string())?;
        let token: String = token.iter().map(|b| format!("{b:02x}")).collect();
        let expires = now() + LINK_TTL.as_millis() as Millis;
        let mut state = self.lock();
        let at = now();
        state.links.retain(|_, page| page.expires > at);
        let State {
            links, link_order, ..
        } = &mut *state;
        link_order.retain(|t| links.contains_key(t));
        while link_order.len() >= LINKS {
            if let Some(old) = link_order.pop_front() {
                links.remove(&old);
            }
        }
        links.insert(token.clone(), Page { html, expires });
        link_order.push_back(token.clone());
        Ok((format!("{base}{PAGE_PREFIX}{token}"), expires))
    }

    /// The page behind `token`, while its link works.
    pub fn page(&self, token: &str) -> Option<String> {
        let state = self.lock();
        let page = state.links.get(token)?;
        (page.expires > now()).then(|| page.html.clone())
    }
}

/// Where a browser on this machine (or the LAN) reaches the commander.
fn base(commander: &Commander) -> Result<String, RpcError> {
    let endpoint = commander.trust().advertised().ok_or_else(|| {
        RpcError::new(
            ErrorCode::Unsupported,
            "this construct serves no pages: it isn't listening on a port",
        )
    })?;
    let host = if endpoint.host.contains(':') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    Ok(format!("http://{host}:{}", endpoint.port))
}

fn theme(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}

/// `visual.*` from a client.
pub async fn command(commander: &Arc<Commander>, command: Command) -> Result<ftll_protocol::Reply, RpcError> {
    let reply = match command {
        Command::Render {
            source,
            dark,
            width,
            retry,
        } => {
            let rendered = commander
                .visuals()
                .render_request(&source, theme(dark), width, retry)
                .await
                .map_err(RpcError::bad_request)?;
            Reply::Rendered {
                blob: rendered.blob,
                width: rendered.width,
                height: rendered.height,
                scale: ftll_visual::render::SCALE,
                cut: rendered.cut,
            }
        }
        Command::Open { source, dark } => {
            let base = base(commander)?;
            let (url, expires) = commander
                .visuals()
                .open(&source, theme(dark), &base)
                .await
                .map_err(RpcError::bad_request)?;
            Reply::Link { url, expires }
        }
    };
    Ok(ftll_protocol::Reply::Visual(reply))
}

/// `GET /visual/<token>`: a page, read-only, under a policy that runs and loads nothing.
pub fn serve_page(commander: &Commander, path: &str) -> Option<String> {
    let token = path.strip_prefix(PAGE_PREFIX)?;
    if token.len() != 48 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    commander.visuals().page(token)
}

// S5: collecting renders
/// Removes renders unused for [`RETAIN`] before `now` that nothing else names. Returns how many
/// went. Runs on the blocking pool, under the core's lock.
pub async fn collect(commander: &Arc<Commander>, now: Millis) -> Result<usize, RpcError> {
    let me = commander.clone();
    commander
        .with(move |inner| {
            let visuals = me.visuals();
            let core = &inner.core;
            let _storing = lock(&visuals.storing);
            let mut state = visuals.lock();
            let uses = std::mem::take(&mut state.uses);
            let conn = core.conn();
            let mut record = conn.prepare_cached(
                "INSERT INTO visual_renders (blob, used_at) VALUES (?1, ?2)
                 ON CONFLICT (blob) DO UPDATE SET used_at = MAX(used_at, excluded.used_at)",
            )?;
            for (blob, at) in &uses {
                record.execute(rusqlite::params![blob.as_str(), at])?;
            }
            let before = now - RETAIN.as_millis() as Millis;
            let old: Vec<String> = conn
                .prepare_cached(
                    "SELECT blob FROM visual_renders WHERE used_at < ?1 ORDER BY used_at LIMIT ?2",
                )?
                .query_map(rusqlite::params![before, COLLECT_AT_MOST as i64], |row| {
                    row.get(0)
                })?
                .collect::<Result<_, _>>()?;
            let mut forget = conn.prepare_cached("DELETE FROM visual_renders WHERE blob = ?1")?;
            let mut removed = 0;
            for text in old {
                let Some(blob) = ftll_protocol::lane::BlobId::parse(&text) else {
                    forget.execute([&text])?;
                    continue;
                };
                // The same bytes as an artifact's body or a skill file: theirs now, kept.
                let named = crate::hub::artifact::names_blob(conn, &blob)?
                    || crate::loadout::names_blob(core, &blob)?;
                if !named {
                    match std::fs::remove_file(visuals.blobs.path(&blob)) {
                        Ok(()) => removed += 1,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => {
                            tracing::warn!(%blob, %error, "could not remove an old render");
                            continue;
                        }
                    }
                    let State { done, order, .. } = &mut *state;
                    done.retain(|_, outcome| !matches!(outcome, Ok(r) if r.blob == blob));
                    order.retain(|key| done.contains_key(key));
                }
                forget.execute([blob.as_str()])?;
            }
            if removed > 0 {
                tracing::info!(removed, "removed renders no one has asked for in a week");
            }
            Ok::<_, crate::Error>(removed)
        })
        .await
        .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))
}

/// Collects renders now and every [`COLLECT_EVERY`], while the commander lives.
pub async fn collect_every(commander: std::sync::Weak<Commander>, every: Duration) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let Some(commander) = commander.upgrade() else {
            return;
        };
        if let Err(error) = collect(&commander, now()).await {
            tracing::warn!(%error, "could not collect old renders");
        }
    }
}

/// `ftll_visual`.
pub struct VisualTool;

impl Handler for VisualTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let source = match parse(&arguments) {
                Ok(source) => source,
                Err(result) => return result.into(),
            };
            let visuals = ctx.commander.visuals();
            let title = source.title().trim().to_owned();
            let result = match visuals.render(&source, Theme::Dark, DEFAULT_WIDTH).await {
                Ok(rendered) => {
                    // The light theme too, so a client in either finds it ready.
                    let commander = ctx.commander.clone();
                    let light = source.clone();
                    tokio::spawn(async move {
                        let _ = commander
                            .visuals()
                            .render(&light, Theme::Light, DEFAULT_WIDTH)
                            .await;
                    });
                    let points = rendered.height as f32 / ftll_visual::render::SCALE;
                    let cut = if rendered.cut {
                        " It was cut at the most FTLL shows; make it shorter to show all of it."
                    } else {
                        ""
                    };
                    ToolResult::ok(format!(
                        "Posted \"{title}\" to this thread: {DEFAULT_WIDTH} by {points:.0} pt. The user sees \
                         it in the transcript; don't repeat its contents in your reply.{cut}"
                    ))
                }
                Err(why) => ToolResult::error(format!("\"{title}\" can't be shown: {why}.")),
            };
            Done::fresh(result)
        })
    }
}
