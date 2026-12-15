//! A satellite on the [`Scripted`] backend in a process of its own, for fleets that need runs.
//!
//! A test binary plays it: a test that calls [`satellite_entry`] does nothing in a normal run, and
//! runs the satellite when [`ENV`] holds its flags (`ftll satellite`'s), as
//! [`crate::fleet::Launcher::Scripted`] starts it. It prints [`crate::fleet::LISTENING`] like
//! `ftll satellite` and exits cleanly on SIGTERM.

use std::ffi::OsString;
use std::io::Write;

use crate::Scripted;

/// The satellite's flags, separated by [`SEPARATOR`].
pub const ENV: &str = "FTLL_SCRIPTED_SATELLITE";
const SEPARATOR: char = '\u{1f}';

/// `flags` as [`ENV`] carries them.
pub fn join(flags: &[OsString]) -> OsString {
    let mut joined = OsString::new();
    for (index, flag) in flags.iter().enumerate() {
        if index > 0 {
            joined.push(SEPARATOR.to_string());
        }
        joined.push(flag);
    }
    joined
}

/// Runs a scripted satellite and exits the process when [`ENV`] is set; returns at once otherwise.
pub fn satellite_entry() {
    let Ok(flags) = std::env::var(ENV) else {
        return;
    };
    let config = match ftll_satellite::Config::from_args(flags.split(SEPARATOR).map(str::to_owned)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("scripted satellite: {error}");
            std::process::exit(2);
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    let code = runtime.block_on(async move {
        let listening = |addr| {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{}{addr}", crate::fleet::LISTENING);
            let _ = stdout.flush();
        };
        // MCP for everything: its agents call FTLL's tools, as OpenCode's would.
        let run = ftll_satellite::run_with_tools(config, listening, |_, sink, tools| async move {
            let backend = Scripted::new(sink);
            *backend.tools.lock().unwrap() = Some(tools);
            Ok(Some(backend))
        });
        let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("a SIGTERM handler");
        tokio::select! {
            result = run => match result {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("scripted satellite: {error}");
                    1
                }
            },
            _ = terminate.recv() => 0,
        }
    });
    std::process::exit(code);
}
