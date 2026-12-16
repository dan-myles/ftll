//! Roles (O2): a commander announcing itself on the LAN is found by a Mac looking for one, and
//! an endpoint that isn't a commander is not listed.

use std::time::Duration;

use ftll_link::iroh::{self, Relay, SecretKey};
use ftll_link::nearby::{Browser, Seen, commander_data};
use futures_util::StreamExt;
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commander_on_the_lan_is_found_by_name() {
    // GitHub's hosted runners don't deliver LAN multicast between processes, so mDNS discovery
    // can't be tested there; ci.yml sets this on hosted runners only. Real Macs run it.
    if std::env::var_os("FTLL_TEST_NO_LAN_MULTICAST").is_some_and(|value| !value.is_empty()) {
        eprintln!("skipped: no LAN multicast on this runner (FTLL_TEST_NO_LAN_MULTICAST)");
        return;
    }
    let bind = |secret| async move {
        let mut options = iroh::Options::new(secret, Relay::Off);
        options.accept = true;
        iroh::bind(options).await.unwrap()
    };
    let commander = bind(SecretKey::generate()).await;
    commander.set_user_data_for_address_lookup(commander_data("forge"));
    let other = bind(SecretKey::generate()).await;

    // The fixture publishes its name asynchronously. Wait for a named announcement
    // so the timed browser looks for a construct that is already advertising.
    {
        let lookup = MdnsAddressLookup::builder()
            .advertise(false)
            .service_name(iroh::MDNS_SERVICE)
            .build(SecretKey::generate().public())
            .unwrap();
        let mut announcements = lookup.subscribe().await;
        tokio::time::timeout(Duration::from_secs(60), async {
            while let Some(event) = announcements.next().await {
                if let DiscoveryEvent::Discovered { endpoint_info, .. } = event
                    && endpoint_info.endpoint_id == commander.id()
                    && endpoint_info.data.user_data().is_some()
                {
                    return;
                }
            }
            panic!("the fixture stopped advertising");
        })
        .await
        .expect("fixture advertised within 60 s");
    }

    let mut browser = Browser::start().await.unwrap();
    let found = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match browser.next().await {
                Some(Seen::Found(nearby)) if nearby.id == commander.id() => break nearby,
                Some(Seen::Found(nearby)) => assert_ne!(nearby.id, other.id(), "not a construct"),
                Some(Seen::Gone(_)) => {}
                None => panic!("the watch ended"),
            }
        }
    })
    .await
    .expect("found within 60 s");
    eprintln!("FTLL fixture discovery reply time: {:?}", found.discovery_time);
    assert_eq!(found.name, "forge");
    assert_eq!(found.system, std::env::consts::OS);
    assert!(!found.addrs.is_empty(), "with its LAN addresses");
    commander.close().await;
    other.close().await;
}
