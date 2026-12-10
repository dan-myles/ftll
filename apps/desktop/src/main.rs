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

use ftll_client::Update;

/// How long `--check` waits for a link: long enough for a first `ftll up` to make its data folder,
/// its certificate and its token.
const CHECK_PATIENCE: Duration = Duration::from_secs(60);

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("ftll-desktop {}", env!("CARGO_PKG_VERSION")),
        Some("--check") => std::process::exit(check()),
        // Fleet UI: the commander this app paired with, else this machine's.
        _ => ftll_ui::run(ftll_client::app_config("ftll-desktop")),
    }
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
