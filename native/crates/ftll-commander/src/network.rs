//! How other machines reach the commander: `--transport iroh|tcp` and
//! `--relay auto|commander|n0|URL|off`.
//!
//! With iroh (the default) the commander runs an iroh endpoint on UDP at the link port, keyed by
//! its iroh key, beside the TCP listener, which keeps taking this machine's apps and devices that
//! paired over TCP and TLS. Pairing links name the iroh key, the relay and the direct address.
//!
//! - `auto` (the default): the commander's own relay when other machines can reach it (a public
//!   address, a VPS, a shared or overlay address), and n0's public relays and DNS when they can't (a private
//!   LAN address behind NAT). Checked again every [`RECHECK`]; a change rebinds the endpoint on
//!   the same key and port, and is logged. Links reconnect and resume on their own.
//! - `commander`: the commander's own relay ([`crate::relay`]), on the link port plus one. No n0
//!   relay and no n0 DNS: pairing links carry the addresses. For a port-forwarded commander too.
//! - `n0`: n0's public relays and DNS. Free, rate-limited, meant for hobby use.
//! - a URL: a relay the user runs elsewhere.
//! - `off`: no relay; direct addresses and the LAN (mDNS) only.
//!
//! The commander's relay runs in `auto` and `commander` modes. mDNS announces the commander on
//! the LAN unless it listens on loopback only, so peers on the same LAN always go direct.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_link::iroh::{self as quic, Endpoint, Relay as RelayMode, RelayChoice, RelayUrl, Watcher};
use ftll_link::pairing::{IrohTarget, RelayHint};
use ftll_link::{Link, Route};
use ftll_protocol::machine::{self, LinkRoute};
use tokio::sync::watch;

use crate::Commander;
use crate::listen::Listen;
use crate::relay::{PORT_OFFSET, Relay};

/// How often `auto` checks again whether other machines can reach the commander.
pub const RECHECK: Duration = Duration::from_secs(30);

/// A link on n0's relay this long has no direct path, and `ftll doctor` says so.
pub const STUCK_ON_N0: Duration = Duration::from_secs(60);

/// Which transport pairing links name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Iroh,
    Tcp,
}

impl Transport {
    pub fn name(self) -> &'static str {
        match self {
            Transport::Iroh => "iroh",
            Transport::Tcp => "tcp",
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "iroh" => Ok(Transport::Iroh),
            "tcp" | "tls" => Ok(Transport::Tcp),
            other => Err(format!("--transport takes iroh or tcp, not {other:?}")),
        }
    }
}

/// `--transport`, `--relay` and `--relay-port`, and test hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub transport: Transport,
    pub relay: RelayChoice,
    /// The relay's port; the link port plus one when `None`.
    pub relay_port: Option<u16>,
    /// Announce on the LAN by mDNS; on unless the commander listens on loopback only.
    pub mdns: Option<bool>,
    /// Test hook for `auto`: whether other machines can reach this commander, instead of judging
    /// by its address.
    pub reachable: Option<bool>,
    /// Test hook: what stands in for n0's relays (`FTLL_N0_RELAY`).
    pub n0_standin: Option<RelayUrl>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            transport: Transport::Iroh,
            relay: RelayChoice::Auto,
            relay_port: None,
            mdns: None,
            reachable: None,
            n0_standin: quic::n0_standin_from_env(),
        }
    }
}

/// The flags this module reads.
pub const USAGE: &str = "[--transport iroh|tcp] [--relay auto|commander|n0|off|URL] [--relay-port N]";

impl Settings {
    /// Takes `arg` (and its value from `args`) if it is one of this module's flags.
    pub fn take(&mut self, arg: &str, args: &mut impl Iterator<Item = String>) -> Option<Result<(), String>> {
        let mut value = |what: &str| args.next().ok_or_else(|| format!("{arg} needs {what}"));
        let outcome = match arg {
            "--transport" => value("iroh or tcp").and_then(|text| {
                self.transport = Transport::parse(&text)?;
                Ok(())
            }),
            "--relay" => value("auto, commander, n0, off or a URL").and_then(|text| {
                self.relay = text.parse()?;
                Ok(())
            }),
            "--relay-port" => value("a number").and_then(|text| {
                self.relay_port = Some(
                    text.parse()
                        .map_err(|_| "--relay-port needs a number".to_owned())?,
                );
                Ok(())
            }),
            _ => return None,
        };
        Some(outcome)
    }

    /// The flags that recreate these settings, for a service definition.
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.transport != Transport::Iroh {
            args.extend(["--transport".to_owned(), self.transport.name().to_owned()]);
        }
        if self.relay != RelayChoice::Auto {
            args.extend(["--relay".to_owned(), self.relay.name()]);
        }
        if let Some(port) = self.relay_port {
            args.extend(["--relay-port".to_owned(), port.to_string()]);
        }
        args
    }
}

/// Whether machines elsewhere can reach a commander named in links as `advertise`: a public
/// address or a shared (100.64.0.0/10) address can be; a private LAN address behind NAT can't be from outside
/// it; loopback is this machine only.
pub fn reachable(advertise: IpAddr) -> bool {
    if advertise.is_loopback() || advertise.is_unspecified() {
        return false;
    }
    !quic::is_local(advertise)
}

/// The relay `choice` means for a commander named as `advertise`.
pub fn effective(choice: &RelayChoice, advertise: IpAddr, reachable_hint: Option<bool>) -> RelayChoice {
    match choice {
        RelayChoice::Auto => {
            // Loopback: only this machine, which the commander's relay serves; n0 would not help.
            let reachable = reachable_hint.unwrap_or_else(|| advertise.is_loopback() || reachable(advertise));
            if reachable {
                RelayChoice::Commander
            } else {
                RelayChoice::N0
            }
        }
        other => other.clone(),
    }
}

/// Why other machines may not reach a commander, in a sentence, or `None`.
fn reachability(
    advertise: IpAddr,
    port: u16,
    choice: &RelayChoice,
    relay_port: Option<u16>,
) -> Option<String> {
    if advertise.is_loopback() {
        return Some(crate::listen::LOOPBACK_ONLY.to_owned());
    }
    if !quic::is_local(advertise) || !matches!(choice, RelayChoice::Commander | RelayChoice::Off) {
        return None;
    }
    let relay = match (choice, relay_port) {
        (RelayChoice::Commander, Some(relay)) => format!(" and TCP and UDP {relay} for its relay"),
        _ => String::new(),
    };
    Some(format!(
        "Machines on this network reach this construct directly. From outside it, forward UDP {port}{relay} \
         to this machine, or start it with --relay auto or --relay n0 ({}).",
        quic::N0_LIMITS
    ))
}

/// The commander's iroh endpoint and relay, while they run.
pub struct Network {
    endpoint: watch::Sender<Endpoint>,
    /// The commander's relay; it moves with the commander's address (dogfood follow-ups, F3).
    relay: Mutex<Option<Arc<Relay>>>,
    /// Where it listens and what links name: `auto`'s checks and a rebind read it here.
    place: Mutex<(Listen, Place)>,
    /// What `--transport` and `--relay` said, for a rebind.
    settings: Settings,
    /// One endpoint change at a time: `auto`'s switch, or a rebind.
    changing: tokio::sync::Mutex<()>,
    /// What `--relay` asked for.
    pub choice: RelayChoice,
    /// What it means now: never `auto`.
    current: Mutex<RelayChoice>,
    /// The relay pairing links name now.
    relay_url: Mutex<Option<RelayUrl>>,
    /// The direct addresses pairing links carry.
    addrs: Mutex<Vec<SocketAddr>>,
    pub transport: Transport,
    warning: Mutex<Option<String>>,
    n0_standin: Option<RelayUrl>,
}

impl std::fmt::Debug for Network {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Network")
            .field("id", &self.endpoint().id().to_string())
            .field("choice", &self.choice)
            .field("current", &self.current())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Network {
    /// The endpoint now; `auto` may replace it.
    pub fn endpoint(&self) -> Endpoint {
        self.endpoint.borrow().clone()
    }

    /// The commander's relay, while it runs one.
    pub fn relay(&self) -> Option<Arc<Relay>> {
        lock(&self.relay).clone()
    }

    /// Dogfood follow-ups (F3): moves the endpoint, and the relay with it, to `place` for
    /// `listen`, on the same UDP port. Links on the old endpoint reconnect to the new one on
    /// their own, as after `auto` switches relays.
    pub async fn rebind(
        self: &Arc<Self>,
        commander: &Arc<Commander>,
        listen: Listen,
        place: Place,
    ) -> io::Result<()> {
        let _one = self.changing.lock().await;
        let settings = &self.settings;
        if let Some(old) = self.relay() {
            let port = old.https_addr().map(|a| a.port()).unwrap_or(0);
            // Its port is free again once it's gone.
            *lock(&self.relay) = None;
            drop(old);
            let relay = match Relay::start(commander.trust().clone(), place.bind, port, place.advertise).await
            {
                Ok(relay) => relay,
                Err(error) if port != 0 => {
                    tracing::warn!(%error, port, "the relay's port is taken; it takes another");
                    Relay::start(commander.trust().clone(), place.bind, 0, place.advertise).await?
                }
                Err(error) => return Err(error),
            };
            *lock(&self.relay) = Some(Arc::new(relay));
        }
        let mode = effective(&settings.relay, place.advertise, settings.reachable);
        let old = self.endpoint();
        let port = old
            .bound_sockets()
            .first()
            .map(|addr| addr.port())
            .unwrap_or(place.port);
        old.close().await;
        let relay = self.relay();
        let endpoint = match bind_endpoint(commander, place, &mode, relay.as_deref(), settings, port).await {
            Ok(endpoint) => endpoint,
            Err(error) => {
                tracing::warn!(%error, port, "UDP port taken; the iroh endpoint takes another");
                bind_endpoint(commander, place, &mode, relay.as_deref(), settings, 0).await?
            }
        };
        self.endpoint.send_replace(endpoint);
        *lock(&self.place) = (listen, place);
        announce(commander, self, place, &mode);
        Ok(())
    }

    /// The relay mode in force now: `commander`, `n0`, a URL or `off`.
    pub fn current(&self) -> RelayChoice {
        lock(&self.current).clone()
    }

    pub fn relay_url(&self) -> Option<RelayUrl> {
        lock(&self.relay_url).clone()
    }

    pub fn addrs(&self) -> Vec<SocketAddr> {
        lock(&self.addrs).clone()
    }

    pub fn warning(&self) -> Option<String> {
        lock(&self.warning).clone()
    }

    /// What a relay URL a link rides is: the commander's own relay, n0's, or another.
    pub fn relay_kind(&self, url: &str) -> machine::Route {
        let own = self.relay().map(|relay| relay.url().to_string());
        let standin = self.n0_standin.as_ref().map(|url| url.to_string());
        let host = url
            .split("://")
            .nth(1)
            .unwrap_or(url)
            .split(['/', ':'])
            .next()
            .unwrap_or("")
            .trim_end_matches('.');
        if own.as_deref().is_some_and(|own| same_relay(own, url)) {
            machine::Route::RelayedCommander
        } else if host.ends_with("iroh.link")
            || standin.as_deref().is_some_and(|standin| same_relay(standin, url))
        {
            machine::Route::RelayedN0
        } else {
            machine::Route::Relayed
        }
    }
}

fn same_relay(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Where the endpoint binds and what links name, for one [`Listen`].
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub bind: IpAddr,
    pub advertise: IpAddr,
    pub port: u16,
    /// Whether the port was asked for (`--port N`) rather than picked by the OS (`--port 0`): a
    /// picked one gives the relay a picked port too.
    pub fixed: bool,
}

async fn bind_endpoint(
    commander: &Arc<Commander>,
    place: Place,
    mode: &RelayChoice,
    relay: Option<&Relay>,
    settings: &Settings,
    port: u16,
) -> io::Result<Endpoint> {
    let trust = commander.trust();
    let relay_mode = match (mode, relay) {
        (RelayChoice::Commander, Some(relay)) => RelayMode::Commander {
            url: relay.url().clone(),
            owner: trust.iroh_id(),
        },
        (RelayChoice::N0, _) => RelayMode::N0,
        (RelayChoice::Url(url), _) => RelayMode::Url(url.clone()),
        _ => RelayMode::Off,
    };
    let mut options = quic::Options::new(trust.iroh_secret().clone(), relay_mode);
    options.accept = true;
    options.mdns = settings.mdns.unwrap_or(!place.bind.is_loopback());
    options.gate = Some(trust.clone());
    options.bind = Some(SocketAddr::new(place.bind, port));
    options.commander = Some(trust.iroh_id());
    options.n0_standin = settings.n0_standin.clone();
    let mdns = options.mdns;
    let endpoint = quic::bind(options).await?;
    // Roles (O2): say on the LAN that this is a commander, and whose, so a Mac looking for one
    // can list it.
    if mdns {
        endpoint.set_user_data_for_address_lookup(ftll_link::nearby::commander_data(commander.name()));
    }
    Ok(endpoint)
}

/// What pairing links say now, and the warning to show with them.
fn announce(commander: &Commander, network: &Network, place: Place, mode: &RelayChoice) {
    let trust = commander.trust();
    let udp = network
        .endpoint()
        .bound_sockets()
        .into_iter()
        .map(|addr| addr.port())
        .next()
        .unwrap_or(place.port);
    let addrs = vec![SocketAddr::new(place.advertise, udp)];
    let relay = network.relay();
    let hint = match (mode, &relay) {
        (RelayChoice::Commander, Some(relay)) => RelayHint::Commander(relay.url().clone()),
        (RelayChoice::N0, _) => RelayHint::N0,
        (RelayChoice::Url(url), _) => RelayHint::Public(url.clone()),
        _ => RelayHint::Off,
    };
    let relay_port = relay
        .as_ref()
        .and_then(|relay| relay.https_addr())
        .map(|addr| addr.port());
    let warning = reachability(place.advertise, udp, mode, relay_port);
    *lock(&network.relay_url) = hint.url();
    *lock(&network.addrs) = addrs.clone();
    *lock(&network.warning) = warning.clone();
    *lock(&network.current) = mode.clone();
    trust.advertise_iroh(
        IrohTarget {
            id: trust.iroh_id(),
            relay: hint,
            addrs,
        },
        warning,
    );
}

/// Starts the commander's endpoint, and its relay in `auto` and `commander` modes, at `place`.
/// Accepts links until the commander stops; in `auto`, checks reachability every [`RECHECK`].
pub async fn start(
    commander: &Arc<Commander>,
    listen: Listen,
    place: Place,
    settings: &Settings,
) -> io::Result<Arc<Network>> {
    let trust = commander.trust().clone();
    let relay = match settings.relay {
        RelayChoice::Commander | RelayChoice::Auto => {
            let relay_port = match settings.relay_port {
                Some(port) => port,
                None if place.port == 0 || !place.fixed => 0,
                None => place.port.saturating_add(PORT_OFFSET),
            };
            match Relay::start(trust.clone(), place.bind, relay_port, place.advertise).await {
                Ok(relay) => Some(relay),
                Err(error) if relay_port != 0 && settings.relay_port.is_none() => {
                    // Devices learn the new port on their next link (`machine.reach`).
                    tracing::warn!(%error, relay_port, "the relay's port is taken; it takes another");
                    Some(Relay::start(trust.clone(), place.bind, 0, place.advertise).await?)
                }
                Err(error) => return Err(error),
            }
        }
        _ => None,
    };
    let mode = effective(&settings.relay, place.advertise, settings.reachable);
    let endpoint = match bind_endpoint(commander, place, &mode, relay.as_ref(), settings, place.port).await {
        Ok(endpoint) => endpoint,
        Err(error) if place.port != 0 => {
            tracing::warn!(%error, port = place.port, "UDP port taken; the iroh endpoint takes another");
            bind_endpoint(commander, place, &mode, relay.as_ref(), settings, 0).await?
        }
        Err(error) => return Err(error),
    };
    let network = Arc::new(Network {
        endpoint: watch::channel(endpoint).0,
        relay: Mutex::new(relay.map(Arc::new)),
        place: Mutex::new((listen, place)),
        settings: settings.clone(),
        changing: tokio::sync::Mutex::new(()),
        choice: settings.relay.clone(),
        current: Mutex::new(mode.clone()),
        relay_url: Mutex::new(None),
        addrs: Mutex::new(Vec::new()),
        transport: settings.transport,
        warning: Mutex::new(None),
        n0_standin: settings.n0_standin.clone(),
    });
    announce(commander, &network, place, &mode);
    trust.prefer_iroh(settings.transport == Transport::Iroh);
    commander.set_network(network.clone());
    tracing::info!(
        id = %trust.iroh_id(),
        relay = %settings.relay,
        now = %mode,
        addrs = ?network.addrs(),
        "iroh endpoint listening"
    );
    tokio::spawn(accept_loop(commander.clone(), network.endpoint.subscribe()));
    if settings.relay == RelayChoice::Auto {
        tokio::spawn(recheck(Arc::downgrade(commander), network.clone()));
    }
    Ok(network)
}

/// Accepts links on whichever endpoint is current, until there is none.
async fn accept_loop(commander: Arc<Commander>, mut endpoints: watch::Receiver<Endpoint>) {
    loop {
        let endpoint = endpoints.borrow_and_update().clone();
        let incoming = tokio::select! {
            incoming = endpoint.accept() => incoming,
            changed = endpoints.changed() => {
                if changed.is_err() {
                    return;
                }
                continue;
            }
        };
        let Some(incoming) = incoming else {
            // Closed: replaced by a rebind, or the commander is stopping.
            if endpoints.changed().await.is_err() {
                return;
            }
            continue;
        };
        let commander = commander.clone();
        tokio::spawn(async move {
            match quic::accept(incoming).await {
                Ok((stream, remote)) => {
                    let peer = stream.peer.clone();
                    if let Err(error) = commander.connection_iroh(stream, remote).await {
                        tracing::debug!(%peer, %error, "iroh link ended with an error");
                    }
                }
                Err(error) => tracing::debug!(%error, "an iroh connection didn't open"),
            }
        });
    }
}

/// Where `listen` is named now: its LAN address can change as the machine moves.
fn advertised_now(listen: &Listen, place: Place) -> IpAddr {
    match listen {
        Listen::Lan => crate::listen::lan_address().unwrap_or(place.advertise),
        _ => place.advertise,
    }
}

/// `auto`: checks every [`RECHECK`] whether the commander is reachable, and switches the
/// endpoint's relay when the answer changes.
async fn recheck(commander: std::sync::Weak<Commander>, network: Arc<Network>) {
    let settings = network.settings.clone();
    let mut tick = tokio::time::interval(RECHECK);
    tick.tick().await;
    loop {
        tick.tick().await;
        let Some(commander) = commander.upgrade() else {
            return;
        };
        // Dogfood follow-ups (F3): where it listens now, which a rebind may have moved.
        let _one = network.changing.lock().await;
        let (listen, mut place) = lock(&network.place).clone();
        let advertise = advertised_now(&listen, place);
        let mode = effective(&RelayChoice::Auto, advertise, settings.reachable);
        let current = network.current();
        if mode == current && advertise == place.advertise {
            continue;
        }
        tracing::info!(
            from = %current,
            to = %mode,
            address = %advertise,
            "relay auto: other machines {} reach this construct now; switching relays",
            if mode == RelayChoice::Commander { "can" } else { "can't" }
        );
        place.advertise = advertise;
        *lock(&network.place) = (listen.clone(), place);
        let old = network.endpoint();
        let port = old
            .bound_sockets()
            .first()
            .map(|addr| addr.port())
            .unwrap_or(place.port);
        old.close().await;
        let relay = network.relay();
        match bind_endpoint(&commander, place, &mode, relay.as_deref(), &settings, port).await {
            Ok(endpoint) => {
                network.endpoint.send_replace(endpoint);
                announce(&commander, &network, place, &mode);
            }
            Err(error) => {
                tracing::error!(%error, "relay auto: rebinding the endpoint failed; trying the old mode");
                if let Ok(endpoint) =
                    bind_endpoint(&commander, place, &current, relay.as_deref(), &settings, 0).await
                {
                    network.endpoint.send_replace(endpoint);
                    announce(&commander, &network, place, &current);
                }
            }
        }
    }
}

/// How a link travels, from its transport or, for TCP, its peer's address.
pub fn route(link: &Link, network: Option<&Network>) -> machine::Route {
    if let Some(info) = link.route_info() {
        return match info.route {
            Route::Direct => machine::Route::Direct,
            Route::Lan => machine::Route::Lan,
            Route::Relayed => match (&info.relay, network) {
                (Some(url), Some(network)) => network.relay_kind(url),
                _ => machine::Route::Relayed,
            },
        };
    }
    let peer = &link.remote().peer;
    // SSH bootstrap (P2)
    if peer.starts_with(crate::ssh::link::PEER) {
        return machine::Route::Ssh;
    }
    match peer.parse::<SocketAddr>() {
        Ok(addr) if addr.ip().is_loopback() => machine::Route::Local,
        Ok(addr) if quic::is_local(addr.ip()) => machine::Route::Lan,
        Ok(_) => machine::Route::Direct,
        Err(_) => machine::Route::Local,
    }
}

/// What a link runs over, for `ftll machines`.
pub fn transport_of(link: &Link) -> &'static str {
    let peer = &link.remote().peer;
    if link.has_lane_streams() {
        "iroh"
    } else if peer == "memory" {
        "memory"
    // SSH bootstrap (P2)
    } else if peer.starts_with(crate::ssh::link::PEER) {
        "ssh"
    } else {
        "tcp"
    }
}

/// The commander's network as `machine.network` answers it.
pub fn status(commander: &Commander) -> machine::Network {
    // Dogfood follow-ups (F3): who can reach it, and whether the app may change that.
    let (reach, reach_fixed) = match commander.reach() {
        Some(reach) => (
            crate::reach::choice_of(&reach.listen()),
            reach.fixed().map(str::to_owned),
        ),
        None => (None, None),
    };
    machine::Network {
        reach,
        reach_fixed,
        ..status_of_links(commander)
    }
}

fn status_of_links(commander: &Commander) -> machine::Network {
    let network = commander.network();
    let links = commander
        .live_links()
        .into_iter()
        .map(|link| {
            let info = link.route_info();
            LinkRoute {
                name: link.remote().name.clone(),
                role: link.remote().role,
                transport: transport_of(&link).to_owned(),
                route: Some(route(&link, network.as_deref())),
                relay: info.as_ref().and_then(|info| info.relay.clone()),
                relayed_secs: info
                    .and_then(|info| info.relayed_for)
                    .map(|elapsed| elapsed.as_secs()),
            }
        })
        .collect();
    let Some(network) = network else {
        return machine::Network {
            transport: Transport::Tcp.name().into(),
            links,
            warning: commander
                .trust()
                .advertised()
                .filter(|endpoint| endpoint.host == "127.0.0.1")
                .map(|_| crate::listen::LOOPBACK_ONLY.to_owned()),
            ..Default::default()
        };
    };
    let endpoint = network.endpoint();
    let statuses = endpoint.home_relay_status().get();
    let connected = (!statuses.is_empty()).then(|| statuses.iter().any(|status| status.is_connected()));
    let error = statuses
        .iter()
        .find_map(|status| status.last_error().map(|error| error.to_string()));
    let current = network.current();
    let relay = if network.choice == RelayChoice::Auto {
        format!("auto ({current})")
    } else {
        current.name()
    };
    machine::Network {
        transport: network.transport.name().into(),
        endpoint: Some(endpoint.id().to_string()),
        relay: Some(relay),
        relay_url: network.relay_url().map(|url| url.to_string()),
        relay_connected: connected,
        relay_error: error,
        addrs: network.addrs().iter().map(SocketAddr::to_string).collect(),
        links,
        warning: network.warning(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_parse_and_auto_is_the_default() {
        let mut settings = Settings::default();
        assert_eq!(settings.relay, RelayChoice::Auto);
        assert!(settings.args().is_empty());
        let mut rest = ["n0".to_owned()].into_iter();
        assert_eq!(settings.take("--relay", &mut rest), Some(Ok(())));
        assert_eq!(settings.relay, RelayChoice::N0);
        let mut rest = ["tcp".to_owned()].into_iter();
        assert_eq!(settings.take("--transport", &mut rest), Some(Ok(())));
        assert_eq!(settings.transport, Transport::Tcp);
        let mut rest = ["7500".to_owned()].into_iter();
        assert_eq!(settings.take("--relay-port", &mut rest), Some(Ok(())));
        assert_eq!(settings.relay_port, Some(7500));
        assert_eq!(
            settings.args(),
            ["--transport", "tcp", "--relay", "n0", "--relay-port", "7500"]
        );
        assert!(settings.take("--name", &mut std::iter::empty()).is_none());
        assert!(matches!(
            settings.take("--relay", &mut ["udp".to_owned()].into_iter()),
            Some(Err(_))
        ));
    }

    #[test]
    fn auto_uses_the_commanders_relay_only_when_others_can_reach_it() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        // A VPS or a public address.
        assert_eq!(
            effective(&RelayChoice::Auto, ip("203.0.113.9"), None),
            RelayChoice::Commander
        );
        // Shared address space (carrier-grade NAT or an overlay network).
        assert_eq!(
            effective(&RelayChoice::Auto, ip("100.101.2.3"), None),
            RelayChoice::Commander
        );
        // A home LAN behind NAT.
        assert_eq!(
            effective(&RelayChoice::Auto, ip("192.168.1.4"), None),
            RelayChoice::N0
        );
        assert_eq!(
            effective(&RelayChoice::Auto, ip("10.0.0.4"), None),
            RelayChoice::N0
        );
        // This machine only.
        assert_eq!(
            effective(&RelayChoice::Auto, ip("127.0.0.1"), None),
            RelayChoice::Commander
        );
        // Told otherwise.
        assert_eq!(
            effective(&RelayChoice::Auto, ip("192.168.1.4"), Some(true)),
            RelayChoice::Commander
        );
        assert_eq!(
            effective(&RelayChoice::Auto, ip("203.0.113.9"), Some(false)),
            RelayChoice::N0
        );
        // Explicit modes stay as they are.
        for choice in [RelayChoice::Commander, RelayChoice::N0, RelayChoice::Off] {
            assert_eq!(effective(&choice, ip("192.168.1.4"), None), choice);
        }
    }

    #[test]
    fn a_private_commander_says_how_to_reach_it_from_outside() {
        let lan = reachability(
            "192.168.1.4".parse().unwrap(),
            7420,
            &RelayChoice::Commander,
            Some(7421),
        )
        .unwrap();
        assert!(
            lan.contains("UDP 7420") && lan.contains("7421") && lan.contains("--relay n0"),
            "{lan}"
        );
        assert!(
            reachability(
                "203.0.113.9".parse().unwrap(),
                7420,
                &RelayChoice::Commander,
                Some(7421)
            )
            .is_none()
        );
        assert!(reachability("192.168.1.4".parse().unwrap(), 7420, &RelayChoice::N0, None).is_none());
        assert!(reachability("127.0.0.1".parse().unwrap(), 7420, &RelayChoice::Commander, None).is_some());
    }
}
