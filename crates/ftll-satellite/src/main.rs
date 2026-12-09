//! `ftlld [--port N] [--data-dir PATH] [--no-opencode] [--opencode-bin PATH]`
//!
//! Starts `opencode serve` (from `PATH` unless `--opencode-bin`) next to the daemon, under
//! `ftlld --watchdog`, a mode of this same binary that only the daemon starts.

use ftll_daemon::Config;
use tracing_subscriber::EnvFilter;

fn main() -> std::io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--watchdog") {
        std::process::exit(ftll_opencode::watchdog::run());
    }
    daemon()
}

#[tokio::main]
async fn daemon() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let config = Config::from_args(std::env::args().skip(1))?;

    // Returning drops the backends, which stops `opencode serve`.
    tokio::select! {
        result = ftll_daemon::run(config) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
        _ = terminated() => {
            tracing::info!("terminated; shutting down");
            Ok(())
        }
    }
}

#[cfg(unix)]
async fn terminated() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending().await
}
