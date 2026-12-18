//! The studio's sandbox and bridge in the real system webview (H1). A window holds a
//! [`ftll_webview::Studio`] showing the studio's e2e page (`apps/cli/tests/fixtures`) with the
//! app's own bridge (`ftll-ui`'s `bridge.js`). This plays the app's part: it answers the page's
//! store writes and sends it topics, and checks that the page
//!
//! - runs with an opaque origin, and fails every way out: `fetch`, `file://`, XHR, WebSocket, a
//!   remote image, storage, cookies, a popup, navigating itself or the top window;
//! - gets the topics sent to it and answers a live change through the bridge;
//! - is replaced in place by `Studio::load`, whose new document speaks again.
//!
//! It needs AppKit's main thread and a login session, so it runs only with `FTLL_WEBVIEW_PROBE=1`
//! (`FTLL_WEBVIEW_PROBE=1 cargo test -p ftll-webview --test it`), and says it skipped otherwise.

fn main() {
    if std::env::var_os("FTLL_WEBVIEW_PROBE").is_none() {
        println!("studio probe: skipped (FTLL_WEBVIEW_PROBE=1 in a login session runs it)");
        return;
    }
    #[cfg(target_os = "macos")]
    mac::run();
    #[cfg(not(target_os = "macos"))]
    println!("studio probe: no studio webview on this platform");
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use ftll_webview::{Page, Studio, csp};
    use serde_json::{Value, json};
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId};

    // docs/VISUALS.md's example page, with the e2e's sandbox probes after it.
    const PAGE: &str = concat!(
        include_str!("../../../../../docs/examples/studio-board.html"),
        include_str!("../../../../apps/cli/tests/fixtures/studio-probes.html")
    );
    const BRIDGE: &str = include_str!("../../../ftll-ui/src/hub/artifacts/studio/bridge.js");
    const SECOND: &str =
        "<!doctype html><p>two</p><script>ftll.on('store', () => ftll.store.set('second', true))</script>";

    fn page(html: &str) -> Page {
        Page {
            html: html.to_owned(),
            csp: csp(&[]),
            bridge: BRIDGE.to_owned(),
            files: Vec::new(),
            background: [36, 37, 36, 255],
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Step {
        Ready,
        Sandbox,
        Live,
        Second,
        Control,
        Done,
    }

    struct Probe {
        window: Option<Window>,
        studio: Option<Studio>,
        inbox: Rc<RefCell<Vec<Value>>>,
        store: Value,
        step: Step,
        started: Instant,
        at: Instant,
        failed: Option<String>,
    }

    impl Probe {
        fn send(&self, topic: &str, data: &Value) {
            if let Some(studio) = &self.studio {
                studio.post(&json!({ "v": 1, "topic": topic, "data": data }).to_string());
            }
        }

        /// The app's part: answers the page's messages.
        fn answer(&mut self) -> bool {
            let mut ready = false;
            for message in std::mem::take(&mut *self.inbox.borrow_mut()) {
                assert_eq!(message["v"], 1, "a bridge message: {message}");
                match message["op"].as_str() {
                    Some("ready") => {
                        ready = true;
                        self.send("theme", &json!("dark"));
                        self.send("swarm", &json!({ "project": "probe" }));
                        let threads =
                            json!([{ "id": "t1", "title": "Build", "status": "running", "updated_at": 1 }]);
                        self.send("threads", &threads);
                        self.send("store", &self.store.clone());
                    }
                    Some("store.set") => {
                        let key = message["key"].as_str().unwrap().to_owned();
                        match &message["value"] {
                            Value::Null => {
                                self.store.as_object_mut().unwrap().remove(&key);
                            }
                            value => self.store[key] = value.clone(),
                        }
                        if let Some(studio) = &self.studio {
                            studio.post(&json!({ "v": 1, "re": message["id"], "value": true }).to_string());
                        }
                        self.send("store", &self.store.clone());
                    }
                    _ => {}
                }
            }
            ready
        }

        fn advance(&mut self) {
            let ready = self.answer();
            let store = &self.store;
            let next = match self.step {
                Step::Ready if ready => {
                    println!(
                        "studio probe: the page was ready in {} ms",
                        self.started.elapsed().as_millis()
                    );
                    Step::Sandbox
                }
                Step::Sandbox
                    if store["sandbox"].is_object()
                        && store["threads_seen"] == 1
                        && store["swarm_seen"] == "probe" =>
                {
                    let probes = store["sandbox"].clone();
                    println!("studio probe: sandbox {probes}");
                    for way in [
                        "fetch",
                        "file",
                        "xhr",
                        "websocket",
                        "storage",
                        "cookie",
                        "image",
                        "popup",
                        "navigate",
                    ] {
                        if probes[way] != "blocked" {
                            self.failed = Some(format!("{way} got out: {probes}"));
                        }
                    }
                    if probes["origin"] != "null" {
                        self.failed = Some(format!("the origin isn't opaque: {probes}"));
                    }
                    if store["theme_seen"] != "dark" {
                        self.failed = Some(format!("the theme didn't arrive: {store}"));
                    }
                    // A live change: the page sees it and answers through the bridge.
                    self.store["goal"] = json!(12);
                    self.send("store", &self.store.clone());
                    self.at = Instant::now();
                    Step::Live
                }
                Step::Live if store["goal_seen"] == 12 => {
                    println!(
                        "studio probe: the page answered a live change in {} ms",
                        self.at.elapsed().as_millis()
                    );
                    if let Some(studio) = &self.studio {
                        studio.load(page(SECOND));
                    }
                    Step::Second
                }
                Step::Second if store["second"] == true => {
                    println!("studio probe: a second document replaced the first in place");
                    // A control, so the probes can't pass by failing: the same page under a policy
                    // that lets images in loads the remote one.
                    self.store = json!({});
                    if let Some(studio) = &self.studio {
                        let mut open = page(PAGE);
                        open.csp = "sandbox allow-scripts; default-src * 'unsafe-inline'".into();
                        studio.load(open);
                    }
                    Step::Control
                }
                Step::Control if store["sandbox"].is_object() => {
                    let image = &store["sandbox"]["image"];
                    if image == "open" {
                        println!("studio probe: control: under an open policy the remote image loads");
                    } else {
                        println!("studio probe: control: the remote image didn't load (offline?): {image}");
                    }
                    Step::Done
                }
                step => step,
            };
            if next != self.step {
                self.step = next;
                self.at = Instant::now();
            } else if self.at.elapsed() > Duration::from_secs(60) {
                self.failed = Some(format!("stuck at {:?} for 60 s: {}", self.step, self.store));
            }
        }
    }

    impl ApplicationHandler for Probe {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let attributes = Window::default_attributes()
                .with_title("FTLL studio probe")
                .with_inner_size(winit::dpi::LogicalSize::new(900.0, 700.0));
            let window = event_loop.create_window(attributes).expect("a window");
            let inbox = self.inbox.clone();
            let studio = Studio::open(&window, page(PAGE), move |message| {
                inbox
                    .borrow_mut()
                    .push(serde_json::from_str(message).unwrap_or(Value::Null));
            })
            .expect("a studio");
            self.studio = Some(studio);
            self.window = Some(window);
            self.at = Instant::now();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if self.studio.is_some() {
                self.advance();
            }
            if self.step == Step::Done || self.failed.is_some() {
                self.studio = None;
                event_loop.exit();
                return;
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(20)));
        }
    }

    pub fn run() {
        let event_loop = EventLoop::new().expect("an event loop on the main thread");
        let mut probe = Probe {
            window: None,
            studio: None,
            inbox: Rc::default(),
            store: json!({}),
            step: Step::Ready,
            started: Instant::now(),
            at: Instant::now(),
            failed: None,
        };
        event_loop.run_app(&mut probe).expect("the probe's loop");
        if let Some(why) = probe.failed {
            eprintln!("studio probe: FAILED: {why}");
            std::process::exit(1);
        }
        assert_eq!(probe.step, Step::Done);
        println!("studio probe: ok");
    }
}
