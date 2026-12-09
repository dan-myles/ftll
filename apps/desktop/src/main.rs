//! The desktop host. All of the app lives in `ftll-ui`; this only opens it against this machine's
//! `ftlld`, which `ftll-client` starts when none is running.
//! `cargo desktop` opens the window; `cargo desktop -- --snap ftll.png --scene streaming` renders it
//! headless.

fn main() {
    ftll_ui::run(ftll_client::local_config("ftll-desktop"));
}
