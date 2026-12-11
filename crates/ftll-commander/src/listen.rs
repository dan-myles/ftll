//! Where the commander listens: `--listen loopback|lan|tailscale|ADDR`.
//!
//! Loopback is always among the addresses, so apps and `ftll pair` on this machine reach it with
//! the local token. The other address takes TLS links from other machines (one port serves both;
//! see [`crate::auth`]). Pairing links name the address other machines should dial.
//!
//! - `loopback` (the default): `127.0.0.1` only. Pairing works for this machine alone.
//! - `lan`: every interface (`0.0.0.0`); links name this machine's LAN address.
//! - `tailscale`: the tailnet address, from `tailscale ip -4`, or an interface in
//!   `100.64.0.0/10` when the CLI isn't installed. No other service is involved.
//! - an address: that one, plus loopback.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use ftll_link::pairing::Endpoint;
use ftll_link::transport::tcp::TcpListener;

/// The warning on a pairing link when nothing outside this machine can reach it. A sentence, as
/// the app shows it under the link and `ftll pair` prints it.
pub const LOOPBACK_ONLY: &str = "Only this machine can use this link: the commander listens on 127.0.0.1 alone. \
     To pair another machine, let the LAN or your tailnet reach it in the app (Settings, Machines), or start it \
     with --listen lan or --listen tailscale.";

/// How long `tailscale ip` may take.
const TAILSCALE_CLI: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    Loopback,
    Lan,
    Tailscale,
    Addr(IpAddr),
}

impl Listen {
    /// What `--listen` takes for it.
    pub fn name(&self) -> String {
        match self {
            Listen::Loopback => "loopback".into(),
            Listen::Lan => "lan".into(),
            Listen::Tailscale => "tailscale".into(),
            Listen::Addr(ip) => ip.to_string(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "loopback" | "localhost" => Ok(Listen::Loopback),
            "lan" => Ok(Listen::Lan),
            "tailscale" => Ok(Listen::Tailscale),
            other => other
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<IpAddr>()
                .map(|ip| {
                    if ip.is_loopback() {
                        Listen::Loopback
                    } else {
                        Listen::Addr(ip)
                    }
                })
                .map_err(|_| {
                    format!("--listen takes lan, tailscale, loopback or an IP address, not {other:?}")
                }),
        }
    }
}

/// The bound listeners, and what pairing links should name.
pub struct Bound {
    pub listeners: Vec<TcpListener>,
    /// The loopback address: where this machine's apps and `ftll pair` connect.
    pub local: SocketAddr,
    pub advertise: Endpoint,
    pub warning: Option<String>,
}

/// Binds what `listen` asks for on `port` (0 picks one, the same for every address).
pub async fn bind(listen: &Listen, port: u16) -> io::Result<Bound> {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    // A loopback listener its parent handed over, already bound.
    if let Some(listener) = ftll_link::transport::tcp::inherited(port)? {
        let local = listener.local_addr()?;
        if *listen != Listen::Loopback || local.ip() != loopback {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("a listener handed over must be loopback only, not {local} for {listen:?}"),
            ));
        }
        return Ok(Bound {
            listeners: vec![TcpListener::from(tokio::net::TcpListener::from_std(listener)?)],
            local,
            advertise: Endpoint {
                host: loopback.to_string(),
                port: local.port(),
            },
            warning: Some(LOOPBACK_ONLY.to_owned()),
        });
    }
    let (outside, advertise_ip, warning) = match listen {
        Listen::Loopback => (None, loopback, Some(LOOPBACK_ONLY.to_owned())),
        Listen::Lan => match lan_address() {
            Some(ip) => (Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)), ip, None),
            None => (
                Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
                loopback,
                Some("no LAN address found on this machine; pass --host to `ftll pair` with one other machines can reach".to_owned()),
            ),
        },
        Listen::Tailscale => {
            let ip = tailscale_address().await?;
            (Some(ip), ip, None)
        }
        Listen::Addr(ip) if ip.is_unspecified() => (
            Some(*ip),
            lan_address().unwrap_or(loopback),
            None,
        ),
        Listen::Addr(ip) => (Some(*ip), *ip, None),
    };
    let mut listeners = Vec::new();
    let port = match outside {
        Some(ip) => {
            let listener = TcpListener::bind(SocketAddr::new(ip, port))
                .await
                .map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("could not listen on {}: {error}", SocketAddr::new(ip, port)),
                    )
                })?;
            let port = listener.local_addr()?.port();
            listeners.push(listener);
            port
        }
        None => port,
    };
    // `0.0.0.0` already takes loopback connections; anything else needs its own loopback listener.
    let covered = outside.is_some_and(|ip| ip.is_unspecified());
    if !covered {
        let listener = TcpListener::bind(SocketAddr::new(loopback, port)).await?;
        listeners.push(listener);
    }
    let port = listeners[0].local_addr()?.port();
    Ok(Bound {
        listeners,
        local: SocketAddr::new(loopback, port),
        advertise: Endpoint {
            host: advertise_ip.to_string(),
            port,
        },
        warning,
    })
}

pub(crate) fn is_tailnet(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// This machine's LAN address: a private IPv4 address that isn't the tailnet's, or else any
/// non-loopback IPv4 address.
pub(crate) fn lan_address() -> Option<IpAddr> {
    let addresses: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .filter_map(|interface| match interface.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() && !is_tailnet(ip) => Some(ip),
            _ => None,
        })
        .collect();
    addresses
        .iter()
        .find(|ip| ip.is_private())
        .or_else(|| addresses.first())
        .map(|ip| IpAddr::V4(*ip))
}

/// The tailnet address: `tailscale ip -4`, or an interface in `100.64.0.0/10`.
async fn tailscale_address() -> io::Result<IpAddr> {
    let cli = tokio::time::timeout(
        TAILSCALE_CLI,
        tokio::process::Command::new("tailscale")
            .args(["ip", "-4"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    if let Ok(Ok(output)) = cli
        && output.status.success()
        && let Some(ip) = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.trim().parse::<Ipv4Addr>().ok())
    {
        return Ok(IpAddr::V4(ip));
    }
    let interface = tokio::task::spawn_blocking(|| {
        if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .find_map(|interface| match interface.ip() {
                IpAddr::V4(ip) if is_tailnet(ip) => Some(IpAddr::V4(ip)),
                _ => None,
            })
    })
    .await
    .map_err(io::Error::other)?;
    interface.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no Tailscale address on this machine: `tailscale ip -4` found none and no interface is in \
             100.64.0.0/10. Is Tailscale up?",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_names_and_addresses_parse() {
        assert_eq!(Listen::parse("lan"), Ok(Listen::Lan));
        assert_eq!(Listen::parse("tailscale"), Ok(Listen::Tailscale));
        assert_eq!(Listen::parse("127.0.0.1"), Ok(Listen::Loopback));
        assert_eq!(
            Listen::parse("10.1.2.3"),
            Ok(Listen::Addr("10.1.2.3".parse().unwrap()))
        );
        assert_eq!(Listen::parse("[::1]"), Ok(Listen::Loopback));
        assert!(Listen::parse("wifi").unwrap_err().contains("lan, tailscale"));
        assert!(is_tailnet(Ipv4Addr::new(100, 101, 2, 3)));
        assert!(!is_tailnet(Ipv4Addr::new(100, 128, 0, 1)));
    }

    #[tokio::test]
    async fn loopback_binds_one_listener_and_warns() {
        let bound = bind(&Listen::Loopback, 0).await.unwrap();
        assert_eq!(bound.listeners.len(), 1);
        assert!(bound.local.ip().is_loopback());
        assert_eq!(bound.advertise.host, "127.0.0.1");
        assert_eq!(bound.advertise.port, bound.local.port());
        assert!(bound.warning.is_some());
    }

    #[tokio::test]
    async fn lan_listens_everywhere_on_one_port() {
        let bound = bind(&Listen::Lan, 0).await.unwrap();
        assert_eq!(bound.listeners.len(), 1);
        assert_eq!(
            bound.listeners[0].local_addr().unwrap().ip(),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        );
        assert_eq!(bound.advertise.port, bound.local.port());
    }
}
