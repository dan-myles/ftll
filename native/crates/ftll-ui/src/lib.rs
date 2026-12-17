//! FTLL's interface: state, views and scenes, with no platform code.
//!
//! The hosts in `native/apps/` (desktop now; web and mobile later) only call [`run`]. Anything the
//! UI needs from a machine (files, git, terminals, agents) comes from the commander through
//! `ftll-client`, never from the local filesystem, so a remote machine looks the same as this one.
//!
//! One folder per area, so work on one area stays out of the others:
//!
//! - [`app`]: the shell layout, the state and every user action.
//! - [`sidebar`]: projects, their threads, adding a project.
//! - [`thread`]: the selected thread's header and transcript.
//! - [`composer`]: the message field, its pickers, popovers, queue and attachments.
//! - [`git`]: the right panel's Diff tab, the workspace and branch controls.
//! - [`hub`]: swarms: a project hub's row data, its page (overview and the orchestrator's chat).
//! - [`offline`]: a message for a machine that is offline, and sending it when it's back.
//! - [`machines`]: the Machines screen, pairing, the new-thread machine picker, and a thread's
//!   machine and its offline state.
//! - [`terminal`]: the right panel's Terminal tab: a thread's terminals, tabs and splits.
//! - [`files`]: the right panel's Files tab (tree, viewer, search in files) and Go to file.
//! - [`theme`]: the design system from `ftll-design`, re-exported. [`appearance`]: what it keeps
//!   between frames.
//! - [`widgets`]: overlays any area can use: menu, toast, confirm.
//! - [`approvals`]: approval and question cards, the runtime mode picker, and their shortcuts.
//! - [`keys`]: every action in one registry, the keys in effect, the app menu, quit-hold, and
//!   what the window remembers. [`palette`]: the command palette over them. [`notify`]: system
//!   notifications and the dock badge.
//! - [`onboarding`]: the first run, and Settings' "Set up again".
//! - [`scenes`]: named states for headless snapshots.

// Device-local interface language (N1).
#[macro_use]
mod i18n;
use i18n::Translate;

// N2: announcements, the window title, F6 regions.
pub mod a11y;
pub mod app;
// Baku (B1)
pub mod three_d;
// Swarms on the rail (B1)
pub mod chief;
pub mod swarms;
// N2: read aloud and dictation, through the host.
pub mod speech;
// N2: prompt links, `ftll://new?prompt=…`.
pub mod prompt_links;
// Self-update (U6)
pub mod app_update;
pub mod appearance;
// Boat machines (V1)
pub mod approvals;
pub mod boat;
pub mod chrome;
pub mod composer;
pub mod copy;
// New and publish (N1)
pub mod create;
// Files panel
pub mod files;
// Build hosts and device mirrors (F1)
pub mod fleet;
// Thread extras (U4)
pub mod details;
pub mod git;
// Hub core: swarms.
pub mod home;
pub mod hub;
// Named swarms (H7)
pub mod captains;
// Palette, keys and notifications
pub mod keys;
// Deep links (N1)
pub mod links;
// Fleet UI
pub mod machines;
// Issues agents file (I1)
pub mod feedback;
// Motion (A1): what moves when the machine changes something.
pub mod motion;
pub mod notify;
pub mod offline;
// Connection lamp (O2)
pub mod connection;
pub mod onboarding;
// Organize (N1)
pub mod organize;
pub mod palette;
// Pull requests (N3)
pub mod panel;
pub mod pulls;
// Outbox and the decision queue
pub mod queue;
pub mod scenes;
// Thread extras (U4)
pub mod search;
// Projects and scripts
pub mod scripts;
pub mod settings;
pub mod sidebar;
pub mod terminal;
pub mod theme;
pub mod thread;
// Agents' visuals (V1)
pub mod visual;
pub mod widgets;
// Thread windows (N1)
mod windows;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ftll_client::{Client, ClientConfig, LocalDevice};
use rune::{App, AppHandle, AppSpec};

pub use app::{State, view};

pub const APP_NAME: &str = "FTLL";

/// How the app's window looks: an L of chrome (the rail turning into the top bar) holding the
/// solid sidebar panel and the main column.
pub const APP_LOOK: ftll_design::window::WindowLook = ftll_design::window::WindowLook {
    translucent: false,
    frame: ftll_design::window::Frame::L,
    glass: ftll_design::theme::wallpaper::Glass::Solid,
    emulate: None,
    backdrop: None,
    frost: ftll_design::theme::backdrop::FROST,
    inset: ftll_design::window::Inset::Shared,
    chrome: ftll_design::window::ChromeMaterial::Solid,
    title: ftll_design::window::TitlePlace::Bar,
};

/// The app's first state: its look, and this device's settings.
fn initial() -> State {
    let mut s = State::default();
    s.appearance.look = APP_LOOK;
    s
}

/// What a host gives the app beyond its connection.
#[derive(Default)]
pub struct Platform {
    /// Makes the notifier once the window is up: the host's notifications and badge.
    #[expect(
        clippy::type_complexity,
        reason = "the host's notifier factory, named once in this field"
    )]
    pub notifier: Option<Box<dyn FnOnce(&rune::WindowHandle, AppHandle<State>) -> Arc<dyn notify::Notifier>>>,
    /// N2: the host's speech, for read aloud and dictation; none hides both.
    pub speech: Option<Arc<dyn speech::Speech>>,
    /// H1: the host's sandboxed webview for the Artifact Studio; none keeps HTML artifacts as
    /// their static preview.
    pub studio: Option<Arc<dyn hub::artifacts::studio::Host>>,
}

/// Opens the app and connects it with `config` once the window is up. Headless runs
/// (`--snap out.png --scene NAME`) never connect: they draw the scene.
pub fn run(config: ClientConfig) {
    run_with(ftll_client::Launch::configured(config), Platform::default());
}

/// AppKit connects to the spelling service on the first nonempty field.
/// Warm it alongside window setup. Only the constant word goes to the worker.
#[cfg(target_os = "macos")]
fn warm_spelling() {
    let _ = std::thread::Builder::new().name("spell-warmup".into()).spawn(|| {
        let _ = rune::spell::misspelled("Message", None);
    });
}

/// Scene fixtures stay offline unless a rehearsal names an already running test daemon.
/// Skip saved pairings, window preferences and the connector that can switch commanders.
pub fn run_scene(port: Option<u16>) {
    // Rehearsals use the default, spellcheck on, without reading device settings.
    #[cfg(target_os = "macos")]
    warm_spelling();
    let app = window_app((1180.0, 760.0));
    let mut config = port.map(|port| ClientConfig {
        addr: ([127, 0, 0, 1], port).into(),
        name: "ftll-desktop scene".into(),
        launch: None,
        remote: None,
        auth: ftll_client::local::local_auth(),
        handshake_timeout: ftll_client::connection::HANDSHAKE_TIMEOUT,
    });
    let handle = app.handle();
    app.on_ready(move |_| {
        if let Some(config) = config.take() {
            let name = config.name.clone();
            connect(&handle, &name, Some(config), Arc::new(AtomicBool::new(true)));
        }
    })
    .run();
}

/// The app's own files, saved through `ftll-client` off the UI thread. Roles (O2): nothing is
/// written until this Mac has a role, so a window opened and closed without choosing leaves no
/// folder behind.
struct UserFiles(ftll_client::userdata::Writer, Arc<AtomicBool>);

impl keys::Files for UserFiles {
    fn save(&self, name: &'static str, contents: String) {
        if self.1.load(Ordering::SeqCst) {
            self.0.save(name, contents);
        }
    }

    fn save_now(&self, name: &'static str, contents: String) {
        if self.1.load(Ordering::SeqCst) {
            self.0.save_now(name, contents);
        }
    }
}

/// [`run`] with the host's [`Platform`]. With no role chosen (`launch.config` is `None`) the
/// window opens on the role choice and connects to nothing until the user picks one.
pub fn run_with(launch: ftll_client::Launch, platform: Platform) {
    let chosen = Arc::new(AtomicBool::new(launch.role.is_some()));
    let choosing = launch.role.is_none();
    let config = launch.config;
    let name = launch.name;
    // Palette, keys and notifications: what the last launch left, read before the window opens
    // (it places the window). Small files, and no frame waits on them.
    let read = |name| ftll_client::userdata::read(name).ok().flatten();
    let keybindings = read(ftll_client::userdata::KEYBINDINGS);
    // Settings and providers: this device's own settings.
    let device =
        ftll_protocol::settings::Values::device(&read(ftll_client::userdata::SETTINGS).unwrap_or_default());
    #[cfg(target_os = "macos")]
    if device
        .resolve("appearance.spellcheck", None, None)
        .value
        .as_bool()
        .unwrap_or(true)
    {
        warm_spelling();
    }
    let remembered = read(ftll_client::userdata::WINDOW)
        .map(|text| keys::Remembered::parse(&text))
        .unwrap_or_default();
    i18n::native::install(remembered.language);
    let placement = remembered.placement;
    let scheme = remembered.scheme;
    let mut notifier = platform.notifier;
    let mut speech = platform.speech;
    let mut studio = platform.studio;
    let mut app = window_app((1180.0, 760.0))
        // Palette, keys and notifications: Edit's and Window's standard items, quit-hold, and
        // the window's place kept between launches.
        .standard_menus()
        .color_scheme(scheme.rune())
        .on_quit_request_with_reason(keys::quit::on_quit_request)
        .on_modifiers(keys::quit::on_modifiers)
        .on_placement(keys::on_placement)
        // Tx::quit can exit without a separate window close.
        .on_quit(keys::on_close)
        .on_close(|s, tx| {
            if !rune::quitting() {
                keys::on_close(s, tx);
            }
        })
        // Deep links (N1): `ftll://thread/…` and pairing links the system opens with the app.
        .on_open_url(links::on_open_url);
    if let Some(placement) = placement {
        app = app.window_placement(placement);
    }
    let handle = app.handle();
    let mut config = Some(config);
    let mut remembered = Some((keybindings, remembered, device));
    let files_chosen = chosen.clone();
    app.on_ready(move |window| {
        // Palette, keys and notifications
        if let Some((keybindings, remembered, device)) = remembered.take() {
            let notifier = notifier.take().map(|make| make(window, handle.clone()));
            let speech = speech.take();
            let studio = studio.take();
            let window = window.clone();
            let app = handle.clone();
            let files_chosen = files_chosen.clone();
            handle.update(move |s: &mut State, _| {
                s.load_keybindings(keybindings.as_deref());
                s.remember(remembered);
                s.keys.window = Some(window);
                s.keys.files = Some(Arc::new(UserFiles(
                    ftll_client::userdata::Writer::start(),
                    files_chosen,
                )));
                // Roles (O2): nothing chosen yet, so the first thing shown is what this Mac is for.
                if choosing {
                    s.first_launch();
                }
                // Settings and providers
                s.load_device_settings(device);
                s.register_window(app);
                s.notify.sink = notifier;
                s.speech.sink = speech;
                // H1
                s.hub.artifacts.studio.host = studio;
                keys::menu::sync(s);
            });
        }
        let Some(config) = config.take() else { return };
        connect(&handle, &name, config, chosen.clone());
    })
    .run();
}

// Thread windows (N1): each gets its own runtime, image caches, device callbacks and link.
fn window_app(size: (f32, f32)) -> App<State> {
    let app = App::new(AppSpec {
        scenes: scenes::SCENES,
        fonts: ftll_design::window::FONTS,
        families: ftll_design::window::FAMILIES,
        // Transcript
        setup: Some(|s: &mut State, waker| {
            s.motion.waker = Some(waker.clone());
            s.transcript.set_image_cache(rune::ImageCache::new(waker.clone()));
            // N2: a formula finished rendering off the UI thread.
            s.transcript.math = rune::Provided::new(thread::markdown::Math::with_waker(waker.clone()));
            // Agents' visuals (V1): rendered visuals decode off the UI thread and wake it.
            s.visuals
                .set_cache(rune::ImageCache::new(waker.clone()), waker.clone());
            // Artifacts (H5): images and HTML previews decode off the UI thread too.
            s.hub
                .artifacts
                .set_cache(rune::ImageCache::new(waker.clone()), waker.clone());
            // terminal: wakes the app when a terminal has something new to draw.
            s.terminal.set_waker(waker.clone());
            // Build hosts and device mirrors (F1)
            s.fleet.waker = Some(waker.clone());
            // Baku (B1): a scene's frames decode off the UI thread and wake it.
            s.three_d
                .set_cache(rune::ImageCache::new(waker.clone()), waker.clone());
            // Files panel: wakes the app when a highlight or an image decode finishes.
            s.files.set_waker(waker.clone());
            // git: wakes the app when a large diff arrives.
            s.git.set_waker(waker);
        }),
        on_key: Some(app::on_key),
        poll: Some(app::poll),
        ..AppSpec::new(APP_NAME, size, initial, view)
    });
    ftll_design::window::apply(app, APP_LOOK)
}

/// Starts the window's link with `config`, or, with none (no role chosen yet), only readies the
/// connector the role choice starts one through.
fn connect(handle: &AppHandle<State>, name: &str, config: Option<ClientConfig>, chosen: Arc<AtomicBool>) {
    // Composer: attachment previews, and the app's own machine (files to attach, prefs).
    let wake = handle.clone();
    let images = rune::ImageCache::new(Arc::new(move || wake.update(|_: &mut State, _| {})));
    handle.update(move |s: &mut State, _| s.images = Some(Arc::new(images)));
    let from_device = handle.clone();
    let device = LocalDevice::start(ftll_client::device::prefs_path(), move |event| {
        from_device.update(move |s: &mut State, tx| motion::device(s, event, tx));
    });
    handle.update(move |s: &mut State, _| match device {
        Ok(device) => s.device = Some(Arc::new(device)),
        Err(error) => {
            s.notice = Some(localized!(
                s,
                "Could not start the file reader: {error}",
                "No se pudo iniciar el lector de archivos: {error}"
            ))
        }
    });
    // Fleet UI: the connection can move to another commander, so it is the host's to restart.
    let host = Host(Arc::new(Inner {
        handle: handle.clone(),
        name: name.to_owned(),
        generation: Arc::new(AtomicU64::new(0)),
        remote: Mutex::new(
            config
                .as_ref()
                .and_then(|c| c.remote.as_ref().map(|r| r.commander.clone())),
        ),
        chosen,
        browsing: Mutex::new(None),
        asking: Mutex::new(None),
        key: Mutex::new(config.as_ref().and_then(|c| c.remote.as_ref().map(|r| r.key()))),
    }));
    if let Some(config) = config {
        let fixed = config.launch.is_none() && config.remote.is_none();
        host.0.start(config);
        if fixed {
            return;
        }
    }
    let connector: Arc<dyn machines::Connector + Send + Sync> = Arc::new(host);
    handle.update(move |s: &mut State, _| s.machines.connector = Some(connector));
}

// Fleet UI
/// The window's connection: started once it is up, and started again against another commander
/// when the app pairs with one. Updates from a replaced connection are dropped by generation.
struct Host(Arc<Inner>);

struct Inner {
    handle: AppHandle<State>,
    name: String,
    generation: Arc<AtomicU64>,
    /// The paired commander, when the app talks to one on another machine.
    remote: Mutex<Option<String>>,
    /// Roles (O2): this Mac has a role, so the app may keep its files.
    chosen: Arc<AtomicBool>,
    /// Connection lamp (O2): the paired commander's short key.
    key: Mutex<Option<String>>,
    /// The LAN watch running, by its stop flag.
    browsing: Mutex<Option<Arc<AtomicBool>>>,
    /// The ask waiting for approval, by its cancel flag.
    asking: Mutex<Option<Arc<AtomicBool>>>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Inner {
    /// A pairing's outcome: on success this Mac is a client of that commander, and the window
    /// connects to it.
    fn linked(
        &self,
        outcome: Result<(ftll_client::remote::Remote, String), ftll_client::remote::JoinError>,
        attempt: u64,
    ) {
        match outcome {
            Ok((remote, commander)) => {
                *locked(&self.key) = Some(remote.key());
                self.choose(ftll_client::role::Role::Client);
                self.set_remote(Some(remote.commander.clone()));
                let mut config = ftll_client::local_config(&self.name);
                config.remote(remote);
                self.start(config);
                self.handle.update(move |s: &mut State, tx| {
                    // Motion (A1): joined is an answer the person waits on.
                    s.joined(attempt, Ok(commander));
                    tx.animated();
                });
            }
            Err(error) => self.handle.update(move |s: &mut State, tx| {
                s.joined(attempt, Err(error));
                tx.animated();
            }),
        }
    }

    /// Roles (O2): keeps `role` as this Mac's. Blocking: called on the connector's threads.
    fn choose(&self, role: ftll_client::role::Role) {
        if let Some(root) = ftll_client::role::root()
            && let Err(error) = ftll_client::role::choose(&root, role)
        {
            let notice = format!("Could not keep this Mac's role: {error}");
            self.handle
                .update(move |s: &mut State, _| s.notice = Some(notice));
        }
        self.chosen.store(true, Ordering::SeqCst);
    }

    fn set_remote(&self, remote: Option<String>) {
        *self
            .remote
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = remote;
    }

    fn start(&self, config: ClientConfig) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current = self.generation.clone();
        let updates = self.handle.clone();
        let window_config = config.clone();
        let started = Client::start(config, move |update| {
            if current.load(Ordering::SeqCst) != generation {
                return;
            }
            // Motion (A1): the changes the user should see happen move; the rest lands at once.
            updates.update(move |s: &mut State, tx| motion::apply(s, update, tx));
        });
        let fresh = generation > 1;
        self.handle.update(move |s: &mut State, _| {
            if fresh {
                // Another commander: nothing the old one said holds.
                s.deselect();
                s.store = ftll_client::Store::default();
                s.sidebar.limited.clear();
                s.first_contact = home::FirstContact::New;
                s.sidebar.tabs.clear();
            }
            s.machines.fixed_commander = window_config.launch.is_none() && window_config.remote.is_none();
            s.machines.commander_route = Some(home::route(&window_config));
            s.windows.connect(window_config);
            match started {
                Ok(client) => s.outbox = Some(Arc::new(client)),
                Err(error) => {
                    s.notice = Some(localized!(
                        s,
                        "Could not connect: {error}",
                        "No se pudo conectar: {error}"
                    ))
                }
            }
        });
    }
}

impl machines::Connector for Host {
    fn join(&self, link: String, attempt: u64) {
        let inner = self.0.clone();
        std::thread::spawn(move || {
            let outcome = match ftll_client::remote::data_dir() {
                Some(dir) => ftll_client::remote::join_blocking(&link, &inner.name, &dir),
                None => Err("This app has no data folder to keep the pairing in.".into()),
            };
            inner.linked(outcome, attempt);
        });
    }

    fn go_local(&self) {
        let inner = self.0.clone();
        *locked(&inner.key) = None;
        std::thread::spawn(move || {
            if let Some(dir) = ftll_client::remote::data_dir()
                && let Err(error) = ftll_client::remote::forget(&dir)
            {
                inner.handle.update(move |s: &mut State, _| {
                    s.notice = Some(localized!(
                        s,
                        "Could not forget the other construct: {error}",
                        "No se pudo olvidar el otro constructo: {error}"
                    ));
                });
            }
            inner.choose(ftll_client::role::Role::Commander);
            inner.set_remote(None);
            inner.start(ftll_client::local_config(&inner.name));
        });
    }

    fn browse(&self, on: bool) {
        let mut slot = locked(&self.0.browsing);
        if let Some(stop) = slot.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if !on {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let handle = self.0.handle.clone();
        // Motion (A1): a commander found or gone on this network moves the list as a beat.
        let seen = move |change| {
            handle.update(move |s: &mut State, tx| {
                s.nearby_seen(change);
                tx.animated();
            })
        };
        match ftll_client::remote::watch_nearby(seen, stop.clone()) {
            Ok(()) => *slot = Some(stop),
            Err(error) => {
                let notice = format!("Could not look for constructs on this network: {error}");
                self.0
                    .handle
                    .update(move |s: &mut State, _| s.notice = Some(notice));
            }
        }
    }

    fn ask(&self, nearby: ftll_client::Nearby, attempt: u64) {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(old) = locked(&self.0.asking).replace(cancel.clone()) {
            old.store(true, Ordering::SeqCst);
        }
        let inner = self.0.clone();
        std::thread::spawn(move || {
            let phrase_to = inner.handle.clone();
            let phrase = move |words: String| {
                // Motion (A1): the six words arriving to compare is an answer the person waits on.
                phrase_to.update(move |s: &mut State, tx| {
                    s.asked_phrase(attempt, words);
                    tx.animated();
                });
            };
            let outcome = match ftll_client::remote::data_dir() {
                Some(dir) => ftll_client::remote::ask_blocking(&nearby, &inner.name, &dir, phrase, &cancel),
                None => Err("This app has no data folder to keep the pairing in.".into()),
            };
            inner.linked(outcome, attempt);
        });
    }

    fn stop_ask(&self) {
        if let Some(cancel) = locked(&self.0.asking).take() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    fn keep_running(&self) {
        let inner = self.0.clone();
        std::thread::spawn(move || {
            let port = std::env::var("FTLL_PORT")
                .ok()
                .and_then(|port| port.parse().ok())
                .unwrap_or(ftll_client::DEFAULT_PORT);
            let outcome = match ftll_client::role::root() {
                Some(root) => ftll_client::local::install_service(port, &root).and_then(|said| {
                    ftll_client::role::keep_service(&root, ftll_client::local::SERVICE)
                        .map(|()| said)
                        .map_err(|error| format!("Installed, but could not note it: {error}."))
                }),
                None => Err("This Mac has no home folder for FTLL.".into()),
            };
            if outcome.is_ok() {
                // The service runs FTLL now: connect to it, and never start one alongside it.
                let mut config = ftll_client::local_config(&inner.name);
                config.launch = None;
                inner.start(config);
            }
            inner.handle.update(move |s: &mut State, tx| {
                if s.onboarding.open && s.login_page_open() {
                    tx.animated();
                }
                s.kept_running(outcome.map(drop));
            });
        });
    }

    fn show_data_folder(&self) {
        let handle = self.0.handle.clone();
        std::thread::spawn(move || {
            if let Err(error) = ftll_client::this_mac::show_in_finder() {
                handle.update(move |s: &mut State, _| s.notice = Some(error));
            }
        });
    }

    fn survey(&self) {
        let handle = self.0.handle.clone();
        std::thread::spawn(move || {
            let found = ftll_client::this_mac::Places::here()
                .map(|places| ftll_client::this_mac::survey(&places))
                .unwrap_or_default();
            handle.update(move |s: &mut State, _| s.surveyed(found));
        });
    }

    fn remote_key(&self) -> Option<String> {
        locked(&self.0.key).clone()
    }

    fn disconnect(&self) {
        let inner = self.0.clone();
        *locked(&inner.key) = None;
        std::thread::spawn(move || {
            if let Some(dir) = ftll_client::remote::data_dir()
                && let Err(error) = ftll_client::remote::forget(&dir)
            {
                let notice = format!("Could not forget the construct: {error}");
                inner
                    .handle
                    .update(move |s: &mut State, _| s.notice = Some(notice));
            }
            // No commander now: stop the link, so nothing dials the old one.
            inner.generation.fetch_add(1, Ordering::SeqCst);
            inner.set_remote(None);
            inner.handle.update(|s: &mut State, _| {
                s.outbox = None;
                s.store = ftll_client::Store::default();
            });
        });
    }

    fn become_client(&self, found: ftll_client::this_mac::Footprint) {
        let inner = self.0.clone();
        std::thread::spawn(move || {
            let outcome = match ftll_client::this_mac::Places::here() {
                Some(places) => ftll_client::this_mac::stop_commander(&places, &found).map(drop),
                None => Err("This Mac has no home folder.".into()),
            };
            if outcome.is_ok() {
                // This Mac's FTLL is gone: stop the link, so it isn't started again.
                inner.generation.fetch_add(1, Ordering::SeqCst);
                inner.set_remote(None);
                inner.handle.update(|s: &mut State, _| s.outbox = None);
            }
            inner
                .handle
                .update(move |s: &mut State, _| s.became_client(outcome));
        });
    }

    fn remove_from_mac(&self, found: ftll_client::this_mac::Footprint) {
        let inner = self.0.clone();
        std::thread::spawn(move || {
            // Nothing is left to connect to: stop the link first, so it doesn't start FTLL again.
            inner.generation.fetch_add(1, Ordering::SeqCst);
            inner.handle.update(|s: &mut State, _| s.outbox = None);
            let outcome = match ftll_client::this_mac::Places::here() {
                Some(places) => ftll_client::this_mac::remove(&places, &found),
                None => Err("This Mac has no home folder.".into()),
            };
            inner
                .handle
                .update(move |s: &mut State, _| s.removed_from_mac(outcome));
        });
    }

    fn commander(&self) {
        let inner = self.0.clone();
        std::thread::spawn(move || {
            inner.choose(ftll_client::role::Role::Commander);
            inner.start(ftll_client::local_config(&inner.name));
        });
    }

    fn remote(&self) -> Option<String> {
        self.0
            .remote
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tier;
