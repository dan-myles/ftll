//! Commanders on this LAN (O2), found by the mDNS FTLL endpoints already announce
//! ([`crate::iroh::MDNS_SERVICE`]).
//!
//! A commander says it is one, and its name, in its announcement's user data
//! ([`commander_data`]). A client browses with [`Browser`]: it listens and never announces, and
//! binds no endpoint of its own, so a Mac that only looks for a commander listens for nothing
//! once it stops looking.

use std::collections::BTreeMap;
use std::io;
use std::net::SocketAddr;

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
}

impl Nearby {
    /// A commander as a scene or test shows one: a fixed key from `seed`, and `addr`.
    pub fn sample(seed: u8, name: &str, system: &str, addr: SocketAddr) -> Self {
        Self {
            id: SecretKey::from_bytes(&[seed; 32]).public(),
            name: name.to_owned(),
            system: system.to_owned(),
            addrs: vec![addr],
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
                    let nearby = Nearby {
                        id,
                        name,
                        system,
                        addrs: endpoint_info.data.ip_addrs().copied().collect(),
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
    fn only_a_commanders_announcement_names_it() {
        let data = data_for("linux", "forge:2\u{7}").unwrap();
        assert_eq!(commander_of(&data), Some(("linux".into(), "forge:2".into())));
        assert_eq!(commander_of(&"satellite".parse().unwrap()), None);
        assert_eq!(commander_of(&commander_data("  ").unwrap()), None);
        let long = commander_data(&"é".repeat(400)).unwrap();
        assert!(long.as_ref().len() <= 245);
    }
}
