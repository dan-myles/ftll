//! The desktop host, `ftll-desktop`. All of the app lives in `ftll-ui`; this only opens it against
//! this machine's FTLL, which `ftll-client` starts (`ftll up`) when none is running.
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

use ftll_client::Update;

/// How long `--check` waits for a link: long enough for a first `ftll up` to make its data folder,
/// its certificate and its token.
const CHECK_PATIENCE: Duration = Duration::from_secs(60);

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("ftll-desktop {}", env!("CARGO_PKG_VERSION")),
        Some("--check") => std::process::exit(check()),
        // Fleet UI: the commander this app paired with, else this machine's.
        _ => ftll_ui::run_with(
            ftll_client::app_config("ftll-desktop"),
            ftll_ui::Platform {
                notifier: Some(Box::new(notifier)),
                speech: platform_speech(),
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
    }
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
