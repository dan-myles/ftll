//! Commanders on this LAN (O2), found by the mDNS FTLL endpoints already announce
//! ([`crate::iroh::MDNS_SERVICE`]).
//!
//! A commander says it is one, and its name, in its announcement's user data
//! ([`commander_data`]). A client browses with [`Browser`]: it listens and never announces, and
//! binds no endpoint of its own, so a Mac that only looks for a commander listens for nothing
//! once it stops looking.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use iroh::address_lookup::UserData;
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};

use crate::iroh::{EndpointId, MDNS_SERVICE, SecretKey};
use crate::pairing::{IrohTarget, RelayHint};

/// What a commander's announcement starts with; its system (`macos`, `linux`), a colon and its
/// name follow.
const TAG: &str = "ftll-commander:";
/// The longest name kept: user data is at most 245 bytes.
const MAX_NAME: usize = 200;
/// The most commanders a list holds. A LAN with more is not one FTLL expects.
pub const MAX_FOUND: usize = 64;

// The lookup reports changes, but not when it sent its question. Ask once at
// subscribe time so the first replies have a start time. This is one service
// question for the whole LAN, independent of the number of announcements.
// Never dial addresses supplied by an unpaired device to measure latency.
const REPLY_WINDOW: Duration = Duration::from_millis(250);
const QUESTION_INTERVAL: Duration = Duration::from_secs(3);

fn reserve_question(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|t| now.saturating_duration_since(t) < QUESTION_INTERVAL) {
        return false;
    }
    *last = Some(now);
    true
}

async fn discovery_question() -> Option<Instant> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().ok()?;
        if !reserve_question(&mut last, Instant::now()) {
            return None;
        }
    }

    // DNS-SD PTR question for _ftll._udp.local., class IN. The existing
    // browser receives the multicast announcements. IPv6-only networks and
    // failed sends still get normal discovery, without a time estimate.
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    socket.set_multicast_ttl_v4(1).ok()?;
    let mut question = vec![0u8; 12];
    question[5] = 1; // QDCOUNT
    question.push((MDNS_SERVICE.len() + 1) as u8);
    question.push(b'_');
    question.extend_from_slice(MDNS_SERVICE.as_bytes());
    question.extend_from_slice(b"\x04_udp\x05local\x00\x00\x0c\x00\x01");
    let sent = Instant::now();
    socket
        .send_to(&question, (Ipv4Addr::new(224, 0, 0, 251), 5353))
        .await
        .ok()?;
    Some(sent)
}

fn reply_time(sent: Option<Instant>, now: Instant) -> Option<Duration> {
    now.checked_duration_since(sent?)
        .filter(|time| *time <= REPLY_WINDOW)
}

/// The user data a commander called `name`, on this system, announces.
pub fn commander_data(name: &str) -> Option<UserData> {
    data_for(std::env::consts::OS, name)
}

fn data_for(system: &str, name: &str) -> Option<UserData> {
    let mut name: String = name.chars().filter(|c| !c.is_control()).collect();
    while name.len() > MAX_NAME {
        name.pop();
    }
    format!("{TAG}{system}:{name}").parse().ok()
}

/// The commander's system and name in `data`, when it is a commander's announcement.
fn commander_of(data: &UserData) -> Option<(String, String)> {
    let (system, name) = data.as_ref().strip_prefix(TAG)?.split_once(':')?;
    let (system, name) = (system.trim(), name.trim());
    let known = system.len() <= 16 && system.chars().all(|c| c.is_ascii_alphanumeric());
    (known && !name.is_empty()).then(|| (system.to_owned(), name.to_owned()))
}

/// A commander found on the LAN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nearby {
    pub id: EndpointId,
    /// The name it announces: its machine's.
    pub name: String,
    /// Its system as Rust names it: `macos`, `linux`, `windows`.
    pub system: String,
    /// Its addresses on this LAN.
    pub addrs: Vec<SocketAddr>,
    /// Approximate time to answer the initial mDNS question, including the
    /// responder's scheduling delay. A later announcement has no estimate.
    pub discovery_time: Option<Duration>,
}

impl Nearby {
    /// A commander as a scene or test shows one: a fixed key from `seed`, and `addr`.
    pub fn sample(seed: u8, name: &str, system: &str, addr: SocketAddr) -> Self {
        Self {
            id: SecretKey::from_bytes(&[seed; 32]).public(),
            name: name.to_owned(),
            system: system.to_owned(),
            addrs: vec![addr],
            discovery_time: None,
        }
    }

    /// Where to reach it: these addresses directly. Asking to join goes over the LAN, since a
    /// commander's relay carries only devices it already knows.
    pub fn target(&self) -> IrohTarget {
        IrohTarget {
            id: self.id,
            relay: RelayHint::Off,
            addrs: self.addrs.clone(),
        }
    }
}

/// A change in what the LAN shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    Found(Nearby),
    Gone(EndpointId),
}

/// Watches the LAN for commanders. Dropping it stops the watch.
pub struct Browser {
    _lookup: MdnsAddressLookup,
    events: Box<dyn futures_util::Stream<Item = DiscoveryEvent> + Send + Unpin>,
    found: BTreeMap<EndpointId, Nearby>,
    asked: Option<Instant>,
}

impl Browser {
    /// Starts watching. Needs a Tokio runtime.
    pub async fn start() -> io::Result<Self> {
        // A throwaway id: the browser never announces it, and nothing can dial it.
        let id = SecretKey::generate().public();
        let lookup = MdnsAddressLookup::builder()
            .advertise(false)
            .service_name(MDNS_SERVICE)
            .build(id)
            .map_err(|error| io::Error::other(format!("looking on the LAN: {error}")))?;
        let events = Box::new(lookup.subscribe().await);
        Ok(Self {
            _lookup: lookup,
            events,
            found: BTreeMap::new(),
            asked: tokio::time::timeout(REPLY_WINDOW, discovery_question())
                .await
                .ok()
                .flatten(),
        })
    }

    /// The next change: a commander found or changed, or one gone. `None` once the watch ends.
    pub async fn next(&mut self) -> Option<Seen> {
        loop {
            match self.events.next().await? {
                DiscoveryEvent::Discovered { endpoint_info, .. } => {
                    let Some((system, name)) = endpoint_info.data.user_data().and_then(commander_of) else {
                        continue;
                    };
                    let id = endpoint_info.endpoint_id;
                    if !self.found.contains_key(&id) && self.found.len() >= MAX_FOUND {
                        continue;
                    }
                    let addrs: Vec<_> = endpoint_info.data.ip_addrs().copied().collect();
                    let discovery_time = match self.found.get(&id) {
                        Some(old) if old.addrs == addrs => old.discovery_time,
                        Some(_) => None,
                        None if addrs.iter().any(SocketAddr::is_ipv4) => {
                            reply_time(self.asked, Instant::now())
                        }
                        None => None,
                    };
                    let nearby = Nearby {
                        id,
                        name,
                        system,
                        addrs,
                        discovery_time,
                    };
                    if self.found.get(&id) == Some(&nearby) {
                        continue;
                    }
                    self.found.insert(id, nearby.clone());
                    return Some(Seen::Found(nearby));
                }
                DiscoveryEvent::Expired { endpoint_id } if self.found.remove(&endpoint_id).is_some() => {
                    return Some(Seen::Gone(endpoint_id));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_question_times_the_first_replies_only() {
        let now = Instant::now();
        let mut sent = None;
        assert_eq!(reply_time(sent, now), None);
        assert!(reserve_question(&mut sent, now));
        for ms in [4, 11] {
            let delay = Duration::from_millis(ms);
            assert_eq!(reply_time(sent, now + delay), Some(delay));
        }
        assert!(!reserve_question(&mut sent, now + REPLY_WINDOW));
        assert_eq!(reply_time(sent, now + Duration::from_secs(1)), None);
        assert!(reserve_question(&mut sent, now + QUESTION_INTERVAL));
    }

    #[test]
    fn only_a_commanders_announcement_names_it() {
        let data = data_for("linux", "forge:2\u{7}").unwrap();
        assert_eq!(commander_of(&data), Some(("linux".into(), "forge:2".into())));
        assert_eq!(commander_of(&"satellite".parse().unwrap()), None);
        assert_eq!(commander_of(&commander_data("  ").unwrap()), None);
        let long = commander_data(&"é".repeat(400)).unwrap();
        assert!(long.as_ref().len() <= 245);
    }
}
