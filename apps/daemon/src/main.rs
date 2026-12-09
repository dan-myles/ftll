//! `ftlld [--port N] [--opencode]`
//!
//! `--opencode` also starts `opencode serve` (from `PATH` for now) next to the daemon.

use ftll_daemon::{DEFAULT_PORT, Daemon};
use ftll_protocol::MachineId;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut port = DEFAULT_PORT;
    let mut with_opencode = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                port = args
                    .next()
                    .and_then(|p| p.parse().ok())
                    .ok_or_else(|| usage("--port needs a number"))?
            }
            "--opencode" => with_opencode = true,
            other => return Err(usage(&format!("unknown argument {other}"))),
        }
    }

    // Kept alive for the daemon's lifetime; dropping it stops opencode.
    let _opencode = if with_opencode {
        Some(ftll_opencode::Server::spawn(
            &ftll_opencode::ServerConfig::default(),
        )?)
    } else {
        None
    };

    // Loopback only until clients authenticate. Remote machines arrive over SSH or peer-to-peer.
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!(addr = %listener.local_addr()?, "ftlld listening");

    let daemon = Daemon::new(MachineId(machine_name()));
    tokio::select! {
        result = daemon.serve(listener) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
    }
}

fn machine_name() -> String {
    std::env::var("FTLL_MACHINE")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "this-machine".into())
}

fn usage(message: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("{message}\nusage: ftlld [--port N] [--opencode]"),
    )
}
