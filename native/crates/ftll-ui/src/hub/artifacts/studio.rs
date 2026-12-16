//! The Artifact Studio (unit H1): an HTML artifact running live and interactive in the reader,
//! through the host's sandboxed webview, with live data from the commander.
//!
//! - **The host's webview, never the UI's.** The desktop host gives a [`Host`] (`ftll-webview`,
//!   WKWebView on macOS); this crate never links a webview. Without one (another platform, a
//!   headless run, a scene) the reader keeps the commander's static preview: the studio is gated
//!   by the host being there, as a backend's features are by its capabilities.
//! - **Alive only while it shows.** The studio's [`rune::NativeView`] slot exists while the open
//!   artifact is an HTML version on screen, and the webview is created once that slot is in a
//!   window. Leaving the tab, the page or the artifact drops both, so a hidden studio costs
//!   nothing: no web process, no frames. While it shows, Rune moves, clips and rounds it with the
//!   layout and hides it under a modal; FTLL fades it out while the palette is open, since a
//!   native view draws above everything Rune paints.
//! - **A narrow, versioned bridge.** The page gets `window.ftll` ([`BRIDGE`], version 1). It
//!   receives the topics it declares in `<meta name="ftll-data" content="store swarm threads">`
//!   ([`Topic`]) and the theme, and may write its own key-value store (`artifact.kv`), nothing
//!   else. Each topic is sent again only when its value changed, so a resting studio sends
//!   nothing.
//! - **Sandboxed by the host.** The document has an opaque origin, no network, no navigation and
//!   no storage of its own (`ftll-webview`). Libraries from a CDN load only from hosts the user
//!   allowed on this device ([`CDNS`]).
//! - **Static Blitz stays.** The preview image draws under the live page, so it shows while the
//!   page loads, and in place of it wherever there's no studio.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use ftll_protocol::hub::artifact::{self as wire, Kind};
use ftll_protocol::{Command, ProjectId};
use rune::{El, NativeView, el};
use serde_json::{Value, json};

use super::Asked;
use crate::app::State;

/// The bridge the page runs before its own scripts.
pub const BRIDGE: &str = include_str!("studio/bridge.js");

/// The library hosts a user may let artifacts load scripts, styles and fonts from.
pub const CDNS: [&str; 3] = ["cdnjs.cloudflare.com", "cdn.jsdelivr.net", "unpkg.com"];

/// An inline studio's height before the page says how tall it is, and its bounds.
pub const FIRST_HEIGHT: f32 = 420.0;
pub const MIN_HEIGHT: f32 = 120.0;
pub const MAX_HEIGHT: f32 = 4_000.0;

/// Threads the `threads` topic carries at most, newest first.
pub const MAX_THREADS: usize = 100;

/// Frames the studio wakes itself for while its slot reaches a window.
const ATTEMPTS: u32 = 120;

/// Messages from the page held between polls at most; more are dropped.
const INBOX: usize = 256;

/// What the host does: show a page in a native view slot.
pub trait Host: Send + Sync {
    /// Whether `slot` can take a webview now (it is in a window).
    fn ready(&self, slot: &NativeView) -> bool {
        slot.in_window()
    }

    /// Opens `page` in `slot`. Each message from the page goes to `inbox`.
    fn open(&self, slot: &NativeView, page: Page, inbox: Inbox) -> Result<Box<dyn View>, String>;

    /// A stand-in with no webview (scenes): the frame says where the live page would draw.
    fn stand_in(&self) -> bool {
        false
    }
}

/// The host scenes use: it opens nothing, and the frame marks where the webview draws.
pub struct StandIn;

struct Nothing;

impl View for Nothing {
    fn load(&self, _: Page) {}
    fn post(&self, _: &str) {}
}

impl Host for StandIn {
    fn ready(&self, _: &NativeView) -> bool {
        true
    }

    fn open(&self, _: &NativeView, _: Page, _: Inbox) -> Result<Box<dyn View>, String> {
        Ok(Box::new(Nothing))
    }

    fn stand_in(&self) -> bool {
        true
    }
}

/// A live page. Dropping it removes the webview.
pub trait View {
    /// Shows another document in place.
    fn load(&self, page: Page);
    /// Hands the page one bridge message.
    fn post(&self, json: &str);
}

/// A document for the host to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// The whole document: FTLL's head, then the artifact's HTML.
    pub html: String,
    /// The library hosts allowed.
    pub cdns: Vec<String>,
    /// The bridge script.
    pub bridge: &'static str,
    /// FTLL's two faces, served beside the document as `font/sans` and `font/mono`.
    pub fonts: [&'static [u8]; 2],
    /// The ground behind the page while it loads.
    pub background: [u8; 4],
}

/// Where the host puts the page's messages; the next poll reads them.
#[derive(Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<Vec<String>>>,
    waker: Option<rune::Waker>,
}

impl Inbox {
    pub fn push(&self, message: &str) {
        {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.len() >= INBOX {
                return;
            }
            queue.push(message.to_owned());
        }
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Live data a page may declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Topic {
    /// `"dark"` or `"light"`, always sent.
    Theme,
    /// The swarm in brief: its state, its threads by status, what waits on you, its artifacts.
    Swarm,
    /// The project's threads, newest first: id, title, status and when each last moved.
    Threads,
    /// The artifact's own key-value store.
    Store,
}

impl Topic {
    pub fn name(self) -> &'static str {
        match self {
            Topic::Theme => "theme",
            Topic::Swarm => "swarm",
            Topic::Threads => "threads",
            Topic::Store => "store",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Topic::Swarm, Topic::Threads, Topic::Store]
            .into_iter()
            .find(|topic| topic.name() == name)
    }
}

/// The value of attribute `name` in tag text `tag`, unquoted.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        from = start + name.len();
        let before = lower[..start].chars().next_back();
        if !before.is_some_and(|c| c.is_whitespace()) {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        return Some(match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        });
    }
    None
}

/// The topics `html` declares in `<meta name="ftll-data" content="…">`, in order.
pub fn declared(html: &str) -> Vec<Topic> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at;
        let end = lower[start..].find('>').map_or(html.len(), |e| start + e);
        from = end;
        let tag = &html[start..end];
        if attribute(tag, "name").is_some_and(|n| n.eq_ignore_ascii_case("ftll-data")) {
            for word in attribute(tag, "content").unwrap_or("").split([' ', ',']) {
                if let Some(topic) = Topic::named(word.trim())
                    && !out.contains(&topic)
                {
                    out.push(topic);
                }
            }
        }
    }
    out
}

/// The library hosts [`CDNS`] that `html` names in a URL.
pub fn cdns_named(html: &str) -> Vec<&'static str> {
    CDNS.into_iter()
        .filter(|host| html.contains(&format!("//{host}/")))
        .collect()
}

/// The document the host shows: FTLL's head (the theme, its tokens for both themes, its faces
/// and stylesheet, and the topics' first values), then the artifact's HTML.
pub fn document(html: &str, dark: bool, first: &[(Topic, Value)]) -> String {
    let theme = if dark { "dark" } else { "light" };
    let tokens = |dark: bool| {
        let css = ftll_design::theme::visual::css_tokens(&ftll_design::theme::Theme::new(dark));
        let scope = if dark {
            ":root[data-theme=\"dark\"]"
        } else {
            ":root[data-theme=\"light\"]"
        };
        css.replacen(":root", scope, 1)
    };
    // The first values arrive before the page's scripts run, as a later push would.
    let mut seed = String::new();
    for (topic, value) in first {
        let message = json!({ "v": 1, "topic": topic.name(), "data": value });
        seed.push_str(&format!("window.__ftll.receive({message});"));
    }
    let head = format!(
        "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <style id=\"ftll-tokens\">{dark_tokens}\n{light_tokens}\n\
         @font-face {{ font-family: \"Space Grotesk\"; src: url(\"{scheme}://studio/font/sans\"); font-weight: 300 700; }}\n\
         @font-face {{ font-family: \"JetBrains Mono\"; src: url(\"{scheme}://studio/font/mono\"); font-weight: 100 800; }}\n\
         :root {{ color-scheme: {theme}; }}\n{sheet}</style>\
         <script>document.documentElement.setAttribute(\"data-theme\",\"{theme}\");{seed}</script>",
        dark_tokens = tokens(true),
        light_tokens = tokens(false),
        scheme = SCHEME,
        sheet = SHEET,
    );
    let lower = html.to_ascii_lowercase();
    let after = |tag: &str| {
        lower
            .find(tag)
            .and_then(|at| lower[at..].find('>').map(|end| at + end + 1))
    };
    if let Some(at) = after("<head") {
        format!("{}{head}{}", &html[..at], &html[at..])
    } else if let Some(at) = after("<html") {
        format!("{}<head>{head}</head>{}", &html[..at], &html[at..])
    } else {
        format!("<!doctype html><html><head>{head}</head><body>{html}</body></html>")
    }
}

/// The scheme the host serves the document's files on (`ftll-webview`'s).
const SCHEME: &str = "ftll-studio";

/// FTLL's stylesheet for agents' HTML, the one the commander's previews render with, so a page
/// looks the same live as in its preview.
const SHEET: &str = include_str!("../../../../ftll-visual/assets/ftll.css");

/// What a studio shows: the version, and the library hosts it may load from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shows {
    project: ProjectId,
    slug: String,
    version: u64,
    cdns: Vec<String>,
}

/// The studio between frames.
#[derive(Default)]
pub struct Studio {
    /// The host's webview; none keeps the static preview.
    pub host: Option<Arc<dyn Host>>,
    /// The slot the webview lives in, while the studio shows.
    pub slot: Option<NativeView>,
    view: Option<Box<dyn View>>,
    shows: Option<Shows>,
    inbox: Inbox,
    /// The page said it is ready: topics go to it.
    ready: bool,
    /// The page's own height, as it last said.
    pub height: Option<f32>,
    /// The hash of each topic's value as last sent.
    sent: HashMap<Topic, u64>,
    /// The theme the reader draws in, as the view last drew it.
    pub dark: Cell<bool>,
    /// The open artifact's store as last read: its project, slug, revision and entries.
    store: Option<(ProjectId, String, u64, Value)>,
    /// The project's store summary when the store was last asked for, and whether a read is out.
    store_seen: Option<u64>,
    store_asking: bool,
    attempts: u32,
    /// Why the webview couldn't open; the preview shows instead.
    pub failed: Option<String>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("host", &self.host.is_some())
            .field("live", &self.view.is_some())
            .field("ready", &self.ready)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Studio {
    pub fn set_waker(&mut self, waker: rune::Waker) {
        self.inbox.waker = Some(waker);
    }

    /// Whether a webview is open now.
    pub fn live(&self) -> bool {
        self.view.is_some()
    }

    /// Drops the webview and its slot.
    fn close(&mut self) {
        self.view = None;
        self.slot = None;
        self.shows = None;
        self.ready = false;
        self.height = None;
        self.sent.clear();
        self.attempts = 0;
        self.inbox.take();
    }

    fn post(&self, message: &Value) {
        if let Some(view) = &self.view {
            view.post(&message.to_string());
        }
    }
}

fn hash(value: &Value) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.to_string().hash(&mut hasher);
    hasher.finish()
}

fn status(status: ftll_protocol::ThreadStatus) -> &'static str {
    use ftll_protocol::ThreadStatus as S;
    match status {
        S::Idle => "idle",
        S::Running => "running",
        S::NeedsApproval => "needs_approval",
        S::NeedsInput => "needs_input",
        S::Failed => "failed",
        S::Interrupted => "interrupted",
    }
}

impl State {
    /// What the studio should show now: the open HTML version, when the reader is on screen and
    /// the host has a webview. `None` closes it.
    fn studio_wanted(&self) -> Option<(Shows, &str)> {
        let artifacts = &self.hub.artifacts;
        artifacts.studio.host.as_ref()?;
        if artifacts.studio.failed.is_some() || !self.artifacts_on_screen() {
            return None;
        }
        let open = artifacts.open.as_ref()?;
        let text = open.text.as_deref().filter(|_| open.version.kind == Kind::Html)?;
        let named = cdns_named(text);
        let cdns = self
            .keys
            .remembered
            .studio_cdns
            .iter()
            .filter(|host| named.contains(&host.as_str()))
            .cloned()
            .collect();
        Some((
            Shows {
                project: artifacts.project.clone()?,
                slug: open.artifact.slug.clone(),
                version: open.version.version,
                cdns,
            },
            text,
        ))
    }

    /// The value of `topic` for the open artifact now.
    fn studio_topic(&self, topic: Topic, shows: &Shows) -> Option<Value> {
        let artifacts = &self.hub.artifacts;
        Some(match topic {
            Topic::Theme => json!(if artifacts.studio.dark.get() {
                "dark"
            } else {
                "light"
            }),
            Topic::Store => match &artifacts.studio.store {
                Some((project, slug, _, entries)) if *project == shows.project && *slug == shows.slug => {
                    entries.clone()
                }
                _ => return None,
            },
            Topic::Swarm => {
                let hub = self.hub_of(&shows.project);
                let name = self
                    .store
                    .shell
                    .projects
                    .iter()
                    .find(|p| p.id == shows.project)
                    .map_or("", |p| p.name.as_str());
                let mut by_status: HashMap<&str, u32> = HashMap::new();
                for worker in hub.map_or(&[][..], |h| &h.workers[..]) {
                    let now = self
                        .store
                        .shell
                        .thread(&worker.thread)
                        .map_or(worker.status, |t| t.status);
                    *by_status.entry(status(now)).or_default() += 1;
                }
                json!({
                    "project": name,
                    "state": hub.map(|h| serde_json::to_value(h.state).unwrap_or(Value::Null)),
                    "threads": by_status,
                    "waiting_on_you": hub.map_or(0, |h| h.board.waiting),
                    "artifacts": hub.map_or(0, |h| h.artifacts.artifacts),
                    "open_comments": hub.map_or(0, |h| h.artifacts.open_comments),
                })
            }
            Topic::Threads => {
                let mut threads: Vec<&ftll_protocol::Thread> = self
                    .store
                    .shell
                    .threads
                    .iter()
                    .filter(|t| t.project == shows.project)
                    .collect();
                threads.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
                Value::Array(
                    threads
                        .into_iter()
                        .take(MAX_THREADS)
                        .map(|t| {
                            json!({
                                "id": t.id,
                                "title": t.title,
                                "status": status(t.status),
                                "updated_at": t.updated_at,
                            })
                        })
                        .collect(),
                )
            }
        })
    }

    /// The topics the open page receives: the theme, and what it declared.
    fn studio_topics(text: &str) -> Vec<Topic> {
        let mut topics = vec![Topic::Theme];
        topics.extend(declared(text));
        topics
    }

    fn studio_page(&self, shows: &Shows, text: &str) -> Page {
        let first: Vec<(Topic, Value)> = Self::studio_topics(text)
            .into_iter()
            .filter_map(|topic| Some((topic, self.studio_topic(topic, shows)?)))
            .collect();
        let dark = self.hub.artifacts.studio.dark.get();
        let ground = ftll_design::theme::Theme::new(dark).raised;
        Page {
            html: document(text, dark, &first),
            cdns: shows.cdns.clone(),
            bridge: BRIDGE,
            fonts: ftll_design::window::STUDIO_FONTS,
            background: {
                let b = |x: f32| (rune::theme::srgb_encode(x.clamp(0.0, 1.0)) * 255.0).round() as u8;
                [b(ground.r), b(ground.g), b(ground.b), 255]
            },
        }
    }

    /// Lets interactive artifacts on this device load libraries from `hosts` (of [`CDNS`]).
    pub fn studio_allow(&mut self, hosts: &[&str]) {
        let cdns = &mut self.keys.remembered.studio_cdns;
        for host in hosts.iter().filter(|h| CDNS.contains(h)) {
            cdns.insert((*host).to_owned());
        }
        self.save_remembered();
    }

    /// Tries to open the webview again after it failed.
    pub fn studio_retry(&mut self) {
        self.hub.artifacts.studio.failed = None;
    }

    /// One message from the page.
    fn studio_message(&mut self, shows: &Shows, topics: &[Topic], text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if message["v"] != 1 {
            return;
        }
        let studio = &mut self.hub.artifacts.studio;
        match message["op"].as_str() {
            Some("ready") => {
                studio.ready = true;
                // A reload starts the page over: everything goes again.
                studio.sent.clear();
            }
            Some("size") => {
                if let Some(height) = message["height"].as_f64() {
                    studio.height = Some((height as f32).clamp(MIN_HEIGHT, MAX_HEIGHT));
                }
            }
            Some("store.set") => {
                let Some(id) = message["id"].as_u64() else {
                    return;
                };
                let refuse =
                    |studio: &Studio, why: &str| studio.post(&json!({ "v": 1, "re": id, "error": why }));
                if !topics.contains(&Topic::Store) {
                    refuse(
                        studio,
                        "This page didn't declare the store: add <meta name=\"ftll-data\" content=\"store\">.",
                    );
                    return;
                }
                let Some(key) = message["key"].as_str() else {
                    refuse(studio, "A store key is a string.");
                    return;
                };
                let set = wire::KvSet {
                    key: key.to_owned(),
                    value: Some(message["value"].clone()),
                };
                let command = wire::Command::Kv {
                    project: shows.project.clone(),
                    slug: shows.slug.clone(),
                    set: Some(set),
                };
                match self.send(Command::Artifact(command)) {
                    Some(request) => {
                        self.hub.artifacts.asked.insert(
                            request,
                            Asked::Kv(shows.project.clone(), shows.slug.clone(), Some(id)),
                        );
                    }
                    None => refuse(&self.hub.artifacts.studio, "FTLL isn't connected."),
                }
            }
            _ => {}
        }
    }

    /// The answer to a store read or write.
    pub(super) fn studio_store(
        &mut self,
        project: ProjectId,
        slug: String,
        call: Option<u64>,
        outcome: Result<(u64, Value), String>,
    ) {
        let studio = &mut self.hub.artifacts.studio;
        if call.is_none() {
            studio.store_asking = false;
        }
        match outcome {
            Ok((revision, entries)) => {
                // A late answer never rolls the store back.
                let newer = studio
                    .store
                    .as_ref()
                    .is_none_or(|(p, s, r, _)| *p != project || *s != slug || *r <= revision);
                if newer {
                    studio.store = Some((project, slug, revision, entries));
                }
                if let Some(id) = call {
                    studio.post(&json!({ "v": 1, "re": id, "value": true }));
                }
            }
            Err(why) => {
                if let Some(id) = call {
                    studio.post(&json!({ "v": 1, "re": id, "error": why }));
                }
            }
        }
    }
}

/// The app's poll for the studio: opens and closes the webview with what shows, reads the
/// page's messages, and sends it what changed. Returns whether the view should draw again.
pub fn poll(s: &mut State) -> bool {
    let Some((shows, text)) = s.studio_wanted().map(|(shows, text)| (shows, text.to_owned())) else {
        let studio = &mut s.hub.artifacts.studio;
        let had = studio.slot.is_some();
        studio.close();
        if studio.store.is_some() && s.hub.artifacts.open.is_none() {
            studio.store = None;
        }
        return had;
    };
    let mut changed = false;
    let topics = State::studio_topics(&text);
    // The store, read first and again whenever its project's summary moves.
    if topics.contains(&Topic::Store) {
        let moved = s.hub_of(&shows.project).map(|hub| hub.artifacts.kv);
        let studio = &s.hub.artifacts.studio;
        let stale = studio
            .store
            .as_ref()
            .is_none_or(|(p, slug, ..)| *p != shows.project || *slug != shows.slug)
            || moved != studio.store_seen;
        // Not connected (yet): nothing to ask, and no notice to raise for a background read.
        if stale && !studio.store_asking && s.outbox.is_some() {
            let command = wire::Command::Kv {
                project: shows.project.clone(),
                slug: shows.slug.clone(),
                set: None,
            };
            if let Some(request) = s.send(Command::Artifact(command)) {
                let artifacts = &mut s.hub.artifacts;
                artifacts.asked.insert(
                    request,
                    Asked::Kv(shows.project.clone(), shows.slug.clone(), None),
                );
                artifacts.studio.store_asking = true;
                artifacts.studio.store_seen = moved;
            }
        }
    }
    let studio = &mut s.hub.artifacts.studio;
    if studio.shows.as_ref().is_some_and(|old| *old != shows) && studio.view.is_some() {
        // Another version, or other hosts allowed: the same webview, a new document.
        let page = s.studio_page(&shows, &text);
        let studio = &mut s.hub.artifacts.studio;
        if let Some(view) = &studio.view {
            view.load(page);
        }
        studio.shows = Some(shows.clone());
        studio.ready = false;
        studio.height = None;
        studio.sent.clear();
        changed = true;
    }
    let studio = &mut s.hub.artifacts.studio;
    if studio.slot.is_none() {
        studio.slot = Some(NativeView::new());
        studio.attempts = 0;
        changed = true;
    }
    if studio.view.is_none() {
        let host = studio.host.clone();
        let slot = studio.slot.clone();
        match (host, slot) {
            (Some(host), Some(slot)) if host.ready(&slot) => {
                let page = s.studio_page(&shows, &text);
                let studio = &mut s.hub.artifacts.studio;
                match host.open(&slot, page, studio.inbox.clone()) {
                    Ok(view) => {
                        studio.view = Some(view);
                        studio.shows = Some(shows.clone());
                        studio.ready = false;
                        studio.sent.clear();
                    }
                    Err(why) => {
                        if cfg!(debug_assertions) {
                            eprintln!("ftll: the studio couldn't open its webview: {why}");
                        }
                        studio.failed = Some(why);
                        studio.close();
                    }
                }
                changed = true;
            }
            _ => {
                // The slot reaches its window when the frame that mounts it presents: look again
                // on the next frames. A window that presents nothing (covered, or a locked
                // screen) stops being woken, and the next frame it does present opens the page.
                studio.attempts += 1;
                if studio.attempts <= ATTEMPTS
                    && let Some(waker) = &studio.inbox.waker
                {
                    waker();
                }
                return changed;
            }
        }
    }
    for message in s.hub.artifacts.studio.inbox.take() {
        let before = s.hub.artifacts.studio.height;
        s.studio_message(&shows, &topics, &message);
        changed |= s.hub.artifacts.studio.height != before;
    }
    if s.hub.artifacts.studio.ready {
        for topic in topics {
            let Some(value) = s.studio_topic(topic, &shows) else {
                continue;
            };
            let studio = &mut s.hub.artifacts.studio;
            let now = hash(&value);
            if studio.sent.get(&topic) != Some(&now) {
                studio.sent.insert(topic, now);
                studio.post(&json!({ "v": 1, "topic": topic.name(), "data": value }));
            }
        }
    }
    changed
}

/// The studio in the reader: the page's frame over its static preview. `full` fills the page.
pub fn frame(s: &State, th: &crate::theme::Theme, preview: El) -> El {
    use crate::i18n::Translate;
    use crate::theme::{radius, space, text};
    let studio = &s.hub.artifacts.studio;
    if studio.dark.get() != th.dark {
        studio.dark.set(th.dark);
        // The poll sends the page its new theme.
        if let Some(waker) = &studio.inbox.waker {
            waker();
        }
    }
    let height = studio.height.unwrap_or(FIRST_HEIGHT);
    // A native view draws above all Rune paints, the palette too: the page fades out under it
    // and back after, alive all along (A1's springs).
    let covered = s.palette.open || s.hub.artifacts.share.is_some();
    let mut page = rune::col()
        .key("artifact-studio-page")
        .w_full()
        .h_full()
        .radius(radius::CONTROL)
        .clip_rounded(radius::CONTROL)
        .opacity(if covered { 0.0 } else { 1.0 })
        .opacity_motion(if covered {
            ftll_design::theme::motion::EXIT
        } else {
            ftll_design::theme::motion::ENTER
        })
        .children(studio.host.as_ref().filter(|h| h.stand_in()).map(|_| {
            // Scenes: where the system webview draws the live page over its preview.
            text::line(th, th.tr("Webview: the live page draws here"), text::FIGURE)
                .key("artifact-studio-stand-in")
                .color(th.ink2)
                .px(space::X2)
                .py(space::X1)
                .fill(th.well)
        }))
        .child(preview);
    if let Some(slot) = &studio.slot {
        page = page.native_view(slot);
    }
    let frame = el()
        .key("artifact-studio")
        .role("document")
        .label(
            s.hub
                .artifacts
                .open
                .as_ref()
                .map_or(String::new(), |o| o.version.title.clone()),
        )
        .w_full()
        .padding(1.0)
        .radius(radius::CONTROL)
        .border(1.0, th.line)
        .fill(th.raised)
        .child(page);
    // Expanded, a live page takes the whole page.
    if s.hub.artifacts.expanded {
        frame.grow(1.0).h(0.0)
    } else {
        frame.h(height + 2.0)
    }
}
