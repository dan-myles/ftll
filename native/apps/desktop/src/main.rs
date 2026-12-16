//! The desktop host, `ftll-desktop`. All of the app lives in `ftll-ui`; this only opens it against
//! the commander this Mac's role names (`ftll-client`'s `app_launch`). On a first launch that is
//! none: the window asks what this Mac is for, and only "This Mac is the commander" starts
//! `ftll up`.
//! `cargo desktop` opens the window; `cargo desktop -- --snap ftll.png --scene streaming` renders it
//! headless.
//!
//! `ftll-desktop --check` does what the window does first, with no window: connects to this
//! machine's FTLL, starting `ftll up` (the one beside this binary in `FTLL.app`) if nothing
//! answers, prints the machine that answered and exits. `scripts/bundle-macos.sh` uses it to
//! check a bundle it built.

use std::time::{Duration, Instant};

// N2: read aloud and dictation with macOS's own speech.
#[cfg(target_os = "macos")]
mod speech;
// H1: the Artifact Studio's webview.
mod studio;

use ftll_client::Update;

/// How long `--check` waits for a link: long enough for a first `ftll up` to make its data folder,
/// its certificate and its token.
const CHECK_PATIENCE: Duration = Duration::from_secs(60);

const SCENE_ERROR: &str =
    "ftll-desktop: --scene --realtime requires FTLL_DATA_DIR and an explicit FTLL_PORT other than 0 or 7420";

fn scene_port(
    realtime: bool,
    port: Option<&str>,
    data: Option<&std::ffi::OsStr>,
) -> Result<Option<u16>, &'static str> {
    if !realtime {
        return Ok(None);
    }
    match port.and_then(|p| p.parse().ok()) {
        Some(0 | ftll_client::DEFAULT_PORT) | None => Err(SCENE_ERROR),
        Some(port) if data.is_some_and(|dir| !dir.to_string_lossy().trim().is_empty()) => Ok(Some(port)),
        _ => Err(SCENE_ERROR),
    }
}

fn main() {
    // Check before --check or app_launch can launch FTLL or load a saved pairing.
    if std::env::args().any(|arg| arg == "--scene" || arg.starts_with("--scene=")) {
        let port = scene_port(
            std::env::args().any(|arg| arg == "--realtime"),
            std::env::var("FTLL_PORT").ok().as_deref(),
            std::env::var_os("FTLL_DATA_DIR").as_deref(),
        )
        .unwrap_or_else(|message| {
            eprintln!("{message}");
            std::process::exit(2);
        });
        return ftll_ui::run_scene(port);
    }
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("ftll-desktop {}", env!("CARGO_PKG_VERSION")),
        Some("--check") => std::process::exit(check()),
        // Fleet UI, roles (O2): the commander this app paired with, this machine's when it is the
        // commander, or nothing until the window asks what this Mac is for.
        _ => ftll_ui::run_with(
            ftll_client::app_launch("ftll-desktop"),
            ftll_ui::Platform {
                notifier: Some(Box::new(notifier)),
                speech: platform_speech(),
                studio: studio::host(),
            },
        ),
    }
}

/// This platform's notifications and Dock badge: `rune-notify` posts (from a bundled `FTLL.app`;
/// an unbundled build has no notifications, and says so once), and the window's taskbar state
/// carries the badge. A click opens the thread and brings the window forward.
struct Desktop {
    window: rune::WindowHandle,
    posts: bool,
}

fn notifier(
    window: &rune::WindowHandle,
    app: rune::AppHandle<ftll_ui::State>,
) -> std::sync::Arc<dyn ftll_ui::notify::Notifier> {
    let posts = rune_notify::available();
    if posts {
        rune_notify::request_permission(|_| {});
        rune_notify::on_click(move |click| {
            app.update(move |s: &mut ftll_ui::State, _| {
                rune_notify::bring_to_front();
                s.open_notified(&click.id);
            });
        });
    } else {
        eprintln!("ftll-desktop: notifications need the bundled app (scripts/bundle-macos.sh)");
    }
    std::sync::Arc::new(Desktop {
        window: window.clone(),
        posts,
    })
}

impl ftll_ui::notify::Notifier for Desktop {
    fn post(&self, note: &ftll_ui::notify::Note) {
        if cfg!(debug_assertions) {
            eprintln!("ftll-desktop: notify {}: {} ({})", note.id, note.title, note.body);
        }
        if self.posts {
            rune_notify::post(
                &rune_notify::Notification::new(&note.id, &note.title)
                    .body(&note.body)
                    .info("thread", note.thread.to_string()),
            );
        }
    }

    fn withdraw(&self, id: &str) {
        if self.posts {
            rune_notify::remove(&[id]);
        }
    }

    fn badge(&self, count: u32) {
        let said = match count {
            1 => "1 thread waits on you".to_owned(),
            n => format!("{n} threads wait on you"),
        };
        if cfg!(debug_assertions) {
            eprintln!("ftll-desktop: badge {count}");
        }
        self.window.set_taskbar(rune::Taskbar::new().badge(count, said));
        #[cfg(all(target_os = "macos", debug_assertions))]
        if std::env::var_os("FTLL_INSPECT_NATIVE").is_some() {
            inspect_desktop(&self.window);
        }
    }
}

/// Rune's live inspector sees the element tree, but the Dock and menu bar belong to AppKit.
/// Read them back on the UI thread after Rune has applied the taskbar change.
#[cfg(all(target_os = "macos", debug_assertions))]
fn inspect_desktop(window: &rune::WindowHandle) {
    let Some(main) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(main);
    if let Some(menu) = app.mainMenu() {
        let names = (0..menu.numberOfItems())
            .filter_map(|i| {
                let sub = menu.itemAtIndex(i)?.submenu()?;
                // The application menu itself has no title on an unbundled build.
                if i == 0 {
                    return Some(
                        (0..sub.numberOfItems())
                            .filter_map(|j| sub.itemAtIndex(j))
                            .map(|item| item.title().to_string())
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                }
                Some(sub.title().to_string())
            })
            .collect::<Vec<_>>();
        eprintln!("ftll-desktop: menu {}", names.join("|"));
    }
    if let Some(p) = window.placement() {
        eprintln!(
            "ftll-desktop: frame {} {} {} {}",
            p.position.0, p.position.1, p.content_size.0, p.content_size.1
        );
    }
    let label = app.dockTile().badgeLabel();
    let visible = app
        .occlusionState()
        .contains(objc2_app_kit::NSApplicationOcclusionState::Visible);
    eprintln!("ftll-desktop: visible {visible}");
    eprintln!(
        "ftll-desktop: Dock {}",
        label.as_deref().map_or_else(|| "clear".into(), |s| s.to_string())
    );
}

/// N2: macOS speaks and dictates; elsewhere read aloud and dictation stay hidden for now.
fn platform_speech() -> Option<std::sync::Arc<dyn ftll_ui::speech::Speech>> {
    #[cfg(target_os = "macos")]
    return Some(std::sync::Arc::new(speech::MacSpeech));
    #[cfg(not(target_os = "macos"))]
    None
}

fn check() -> i32 {
    let config = ftll_client::local_config("ftll-desktop --check");
    let addr = config.addr;
    let (updates, received) = std::sync::mpsc::channel();
    let client = match ftll_client::Client::start(config, move |update| {
        let _ = updates.send(update);
    }) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("ftll-desktop: could not start a connection: {error}");
            return 1;
        }
    };
    let deadline = Instant::now() + CHECK_PATIENCE;
    let mut last = String::from("nothing answered");
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match received.recv_timeout(left) {
            Ok(Update::Connected { machine, .. }) => {
                println!("connected to FTLL on machine {} at {addr}", machine.0);
                // Closes the link; the `ftll up` it started keeps running, as after the window closes.
                drop(client);
                return 0;
            }
            Ok(Update::Disconnected { reason }) => last = reason,
            Ok(_) => {}
            Err(_) => {
                eprintln!(
                    "ftll-desktop: no FTLL at {addr} within {}s: {last}",
                    CHECK_PATIENCE.as_secs()
                );
                return 1;
            }
        }
    }
}

#[test]
fn realtime_scenes_require_an_explicit_test_endpoint() {
    let dir = Some(std::ffi::OsStr::new("fixture"));
    assert_eq!(scene_port(false, None, None), Ok(None));
    for port in [
        None,
        Some(""),
        Some("bad"),
        Some("0"),
        Some("7420"),
        Some("65536"),
    ] {
        assert_eq!(scene_port(true, port, dir), Err(SCENE_ERROR));
    }
    for data in [None, Some(std::ffi::OsStr::new(" "))] {
        assert_eq!(scene_port(true, Some("48000"), data), Err(SCENE_ERROR));
    }
    assert_eq!(scene_port(true, Some("48000"), dir), Ok(Some(48000)));
}
