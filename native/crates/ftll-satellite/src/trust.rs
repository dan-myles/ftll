//! How this satellite reaches its commander and proves who it is.
//!
//! - **Joined** (`ftll join <link>` wrote `commander.json` here and put the token in the
//!   keychain): TLS pinned to the commander's fingerprint, with the device token. `--commander`
//!   overrides only the address, for a commander whose address changed.
//! - **Not joined, commander on this machine** (`--commander 127.0.0.1:PORT`): the commander's
//!   local token, read from its data folder beside or inside this one.
//! - **Joined over iroh** (`commander.json` names the commander's key): QUIC dialed by that key,
//!   with this device's iroh key and token from the keychain. The relay and addresses come from
//!   the pairing link and are refreshed by each link ([`crate::uplink`]).
//! - **Not joined, commander elsewhere**: refused before dialing, with how to pair.

use std::io;
use std::net::SocketAddr;

use ftll_link::pairing::{self, Joined};
use ftll_protocol::link::Role;
use ftll_protocol::machine::Credential;

use crate::config::Config;
use crate::uplink::Target;

fn is_loopback(addr: &str) -> bool {
    match addr.parse::<SocketAddr>() {
        Ok(addr) => addr.ip().is_loopback(),
        Err(_) => addr.starts_with("localhost:"),
    }
}

/// Where and how to dial the commander, or `None` when this satellite runs on its own. Blocking:
/// it may ask the OS keychain.
pub fn target(config: &Config) -> io::Result<Option<Target>> {
    let root = crate::config::default_data_dir().ok();
    target_in(
        config,
        &ftll_keychain::Keychain::open(&config.data_dir),
        root.as_deref(),
    )
}

/// As [`target`], reading tokens from `keychain`, with `root` as this machine's FTLL folder
/// (`FTLL_DATA_DIR`, else `~/.ftll`) for a loopback commander's local token.
pub fn target_in(
    config: &Config,
    keychain: &ftll_keychain::Keychain,
    root: Option<&std::path::Path>,
) -> io::Result<Option<Target>> {
    let joined = Joined::load(&config.data_dir)?;
    match (config.commander.clone(), joined) {
        (None, None) => Ok(None),
        (addr, Some(joined)) => {
            if joined.role != Role::Satellite {
                return Err(io::Error::other(format!(
                    "{} records a client's pairing, not a satellite's; join again with `ftll join <link>`",
                    config.data_dir.join(pairing::JOINED).display()
                )));
            }
            if joined.name != config.machine {
                return Err(io::Error::other(format!(
                    "this satellite joined its commander as {}, so it must run as that machine: start it with \
                     `--name {}`, or join again",
                    joined.name, joined.name
                )));
            }
            if let Some(iroh) = joined.iroh() {
                let target = iroh.map_err(|error| {
                    io::Error::other(format!(
                        "{} is damaged ({error}); join again",
                        config.data_dir.join(pairing::JOINED).display()
                    ))
                })?;
                let missing = |what: &str| {
                    io::Error::other(format!(
                        "this satellite joined the commander {}, but its {what} is missing from {}; join again",
                        joined.commander,
                        keychain.store().describe()
                    ))
                };
                let token = keychain.get(&joined.account())?.ok_or_else(|| missing("token"))?;
                let secret = keychain
                    .get(&joined.key_account())?
                    .and_then(|text| ftll_link::iroh::parse_secret(&text))
                    .ok_or_else(|| missing("iroh key"))?;
                return Ok(Some(Target {
                    addr: joined.commander.clone(),
                    pin: None,
                    auth: Some(Credential::Token(token).to_auth()),
                    iroh: Some(crate::uplink::Iroh {
                        target,
                        secret,
                        dir: config.data_dir.clone(),
                    }),
                }));
            }
            let pin = joined.pin().ok_or_else(|| {
                io::Error::other(format!(
                    "the commander fingerprint in {} is damaged; join again",
                    config.data_dir.join(pairing::JOINED).display()
                ))
            })?;
            let token = keychain.get(&joined.account())?.ok_or_else(|| {
                io::Error::other(format!(
                    "this satellite joined the commander at {}, but its token is missing from {}; join again",
                    joined.commander,
                    keychain.store().describe()
                ))
            })?;
            let addr = addr.unwrap_or(joined.commander);
            Ok(Some(Target {
                pin: Some(ftll_link::tls::Pinned::new(addr.clone(), pin)),
                addr,
                auth: Some(Credential::Token(token).to_auth()),
                iroh: None,
            }))
        }
        (Some(addr), None) if is_loopback(&addr) => {
            let candidates = local_candidates(&config.data_dir, root);
            for path in &candidates {
                if let Some(token) = pairing::read_local_token(path)? {
                    return Ok(Some(Target {
                        addr,
                        pin: None,
                        auth: Some(Credential::Local(token).to_auth()),
                        iroh: None,
                    }));
                }
            }
            Err(io::Error::other(format!(
                "no local token for the commander at {addr} (looked in {}); start the commander first, or \
                 pair this satellite with `ftll pair` and `ftll join`",
                candidates
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(" and ")
            )))
        }
        (Some(addr), None) => Err(io::Error::other(format!(
            "this satellite hasn't paired with the commander at {addr}: run `ftll pair` on the commander, then \
             `ftll join <link>` here"
        ))),
    }
}

/// Where the local token of the commander at a loopback address may be: beside or inside the
/// data folder, then in this machine's FTLL folder `root` (`FTLL_DATA_DIR`, else `~/.ftll`), so
/// a satellite given a `--data-dir` elsewhere still finds it (dogfood follow-ups, F3).
fn local_candidates(data_dir: &std::path::Path, root: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut candidates = pairing::local_token_near(data_dir);
    if let Some(path) = root.map(|root| root.join(pairing::COMMANDER_FOLDER).join(pairing::LOCAL_TOKEN))
        && !candidates.contains(&path)
    {
        candidates.push(path);
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests never touch a real keychain, or this machine's own FTLL folder.
    fn target(config: &Config) -> io::Result<Option<Target>> {
        target_in(config, &ftll_keychain::Keychain::file(&config.data_dir), None)
    }

    fn config(dir: &std::path::Path, commander: Option<&str>) -> Config {
        let mut config = Config::from_args([
            "--data-dir".to_owned(),
            dir.display().to_string(),
            "--name".to_owned(),
            "studio".to_owned(),
        ])
        .unwrap();
        config.commander = commander.map(str::to_owned);
        config
    }

    #[test]
    fn a_satellite_finds_its_credential_or_says_how_to_get_one() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sat");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(target(&config(&dir, None)).unwrap().is_none());

        let remote = target(&config(&dir, Some("10.0.0.2:7420"))).unwrap_err();
        assert!(remote.to_string().contains("ftll join"), "{remote}");
        let local = target(&config(&dir, Some("127.0.0.1:7420"))).unwrap_err();
        assert!(local.to_string().contains("no local token"), "{local}");

        // The commander's local token beside this data folder.
        let token = pairing::new_token();
        std::fs::create_dir_all(root.path().join("commander")).unwrap();
        std::fs::write(root.path().join("commander").join(pairing::LOCAL_TOKEN), &token).unwrap();
        let found = target(&config(&dir, Some("127.0.0.1:7420"))).unwrap().unwrap();
        assert_eq!(found.auth, Some(format!("local:{token}")));
        assert!(found.pin.is_none());
        // A data folder elsewhere looks in this machine's FTLL folder too, after its own places.
        let elsewhere = tempfile::tempdir().unwrap();
        let looked = local_candidates(&elsewhere.path().join("sat2"), Some(root.path()));
        assert_eq!(
            looked.last(),
            Some(&root.path().join("commander").join(pairing::LOCAL_TOKEN))
        );
        assert_eq!(looked.len(), 3, "{looked:?}");
    }

    #[test]
    fn a_joined_satellite_dials_with_tls_and_its_token() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = pairing::Fingerprint([3; 32]);
        let joined = Joined {
            commander: "10.0.0.2:7420".into(),
            fingerprint: fingerprint.to_string(),
            name: "studio".into(),
            role: Role::Satellite,
            joined: 1,
            endpoint: None,
            relay: None,
            addrs: Vec::new(),
            fleet: None,
        };
        joined.save(dir.path()).unwrap();
        let missing = target(&config(dir.path(), None)).unwrap_err();
        assert!(missing.to_string().contains("token is missing"), "{missing}");

        let token = pairing::new_token();
        ftll_keychain::Keychain::file(dir.path())
            .set(&joined.account(), &token)
            .unwrap();
        let found = target(&config(dir.path(), None)).unwrap().unwrap();
        assert_eq!(found.addr, "10.0.0.2:7420");
        assert_eq!(found.pin.unwrap().fingerprint(), fingerprint);
        assert_eq!(found.auth, Some(format!("token:{token}")));
        let moved = target(&config(dir.path(), Some("10.0.0.9:7420")))
            .unwrap()
            .unwrap();
        assert_eq!(moved.addr, "10.0.0.9:7420");

        let mut renamed = config(dir.path(), None);
        renamed.machine = "laptop".into();
        assert!(
            target(&renamed)
                .unwrap_err()
                .to_string()
                .contains("--name studio")
        );
    }

    #[test]
    fn a_satellite_joined_over_iroh_dials_the_commanders_key() {
        let dir = tempfile::tempdir().unwrap();
        let commander = ftll_link::iroh::SecretKey::generate().public();
        let joined = Joined {
            commander: commander.to_string(),
            fingerprint: String::new(),
            name: "studio".into(),
            role: Role::Satellite,
            joined: 1,
            endpoint: Some(commander.to_string()),
            relay: Some("https://192.168.1.4:7421".into()),
            addrs: vec!["192.168.1.4:7420".into()],
            fleet: None,
        };
        joined.save(dir.path()).unwrap();
        let keychain = ftll_keychain::Keychain::file(dir.path());
        let token = pairing::new_token();
        keychain.set(&joined.account(), &token).unwrap();
        let missing = target(&config(dir.path(), None)).unwrap_err();
        assert!(missing.to_string().contains("iroh key is missing"), "{missing}");
        let secret = ftll_link::iroh::SecretKey::generate();
        keychain
            .set(&joined.key_account(), &ftll_link::iroh::secret_text(&secret))
            .unwrap();
        let found = target(&config(dir.path(), None)).unwrap().unwrap();
        let iroh = found.iroh.expect("an iroh target");
        assert_eq!(iroh.target.id, commander);
        assert_eq!(iroh.secret.public(), secret.public());
        assert_eq!(iroh.target.addrs, vec!["192.168.1.4:7420".parse().unwrap()]);
        assert!(matches!(iroh.target.relay, pairing::RelayHint::Commander(_)));
        assert_eq!(found.auth, Some(format!("token:{token}")));
    }
}
