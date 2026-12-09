//! The desktop host. All of the app lives in `ftll-ui`; this only opens it.
//! `cargo desktop` opens the window; `cargo desktop -- --snap ftll.png --scene demo` renders it headless.

fn main() {
    ftll_ui::run();
}
