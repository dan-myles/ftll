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
//!   slow isn't tried again on every redraw; only "busy" is not kept.
//! - **`visual.open`.** The page as a browser shows it, kept for [`LINK_TTL`] under an
//!   unguessable token and served read-only at `GET /visual/<token>` on the commander's own port
//!   (beside the webhooks), under a policy that runs and loads nothing.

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
    running: HashMap<[u8; 32], watch::Receiver<Option<Outcome>>>,
    links: HashMap<String, Page>,
    link_order: VecDeque<String>,
}

/// The commander's visuals: the renderer, what it has rendered, and the open links.
pub struct Visuals {
    renderer: Renderer,
    state: Mutex<State>,
    blobs: Blobs,
}

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message.into())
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
            state: Mutex::default(),
            blobs,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `source` as a PNG blob: from memory when this key rendered before, joining a render of
    /// the same key already running, or rendering it now.
    pub async fn render(&self, source: &Source, theme: Theme, width: u32) -> Outcome {
        if !(WIDTH.0..=WIDTH.1).contains(&width) {
            return Err(RenderError::Width(width).to_string());
        }
        let key = key(source, theme, width);
        let (tx, mut rx) = {
            let mut state = self.lock();
            if let Some(outcome) = state.done.get(&key) {
                return outcome.clone();
            }
            match state.running.get(&key) {
                Some(rx) => (None, rx.clone()),
                None => {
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
        let job_source = source.clone();
        let blobs = self.blobs.clone();
        let outcome = self
            .renderer
            .run(move || {
                let doc = document(&job_source, theme, width).map_err(RenderError::Failed)?;
                let png = ftll_visual::render_blocking(&doc, theme, width)?;
                let blob = blobs
                    .store(&png.bytes)
                    .map_err(|e| RenderError::Failed(format!("storing it: {e}")))?;
                Ok(Rendered {
                    blob,
                    width: png.width,
                    height: png.height,
                    cut: png.cut,
                })
            })
            .await;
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

/// Where a browser on this machine (or the LAN, or the tailnet) reaches the commander.
fn base(commander: &Commander) -> Result<String, RpcError> {
    let endpoint = commander.trust().advertised().ok_or_else(|| {
        RpcError::new(
            ErrorCode::Unsupported,
            "this commander serves no pages: it isn't listening on a port",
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
        Command::Render { source, dark, width } => {
            let rendered = commander
                .visuals()
                .render(&source, theme(dark), width)
                .await
                .map_err(bad)?;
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
                .map_err(bad)?;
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
