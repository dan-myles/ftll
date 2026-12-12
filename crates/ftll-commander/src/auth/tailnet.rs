//! Tailscale vouching for a machine that asks to join (N3/S5, `docs/COMMANDER.md` §2.2).
//!
//! Off by default (`machines.tailscale_approve`), and only while the commander is reached over
//! Tailscale. A machine that asks to join from a tailnet address is let in at once when
//! `tailscale whois` says it is signed in to the same Tailscale account as the commander's own
//! address. A tagged node (a server under an ACL tag, no person behind it), another account, an
//! address off the tailnet, or any failure to ask leaves it waiting for a person, as before.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// How long one `tailscale whois` may take.
const ASK_FOR: Duration = Duration::from_secs(5);

/// What vouching needs: the commander's own tailnet address and the `tailscale` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tailnet {
    pub own: IpAddr,
    pub tailscale: PathBuf,
}

/// Whether `ip` is a tailnet address: 100.64.0.0/10, or Tailscale's IPv6 range fd7a:115c:a1e0::/48.
pub fn is_tailnet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

/// Who Tailscale says is at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whois {
    /// The account it is signed in to, as `LoginName`.
    pub login: String,
    /// The machine's name on the tailnet.
    pub node: String,
    /// It carries ACL tags: a server, with no person's account behind it.
    pub tagged: bool,
}

/// Reads `tailscale whois --json`'s answer.
pub fn parse(json: &str) -> Result<Whois, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("unreadable whois: {e}"))?;
    let login = value["UserProfile"]["LoginName"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let node = value["Node"]["ComputedName"]
        .as_str()
        .or_else(|| value["Node"]["Name"].as_str())
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_owned();
    let tagged = value["Node"]["Tags"]
        .as_array()
        .is_some_and(|tags| !tags.is_empty())
        || login == "tagged-devices";
    if login.is_empty() {
        return Err("whois named no account".into());
    }
    Ok(Whois { login, node, tagged })
}

/// Asks `tailscale` who is at `ip`, waiting at most [`ASK_FOR`]. Blocking.
pub fn whois(tailscale: &Path, ip: IpAddr) -> Result<Whois, String> {
    let child = Command::new(tailscale)
        .args(["whois", "--json", &ip.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run {}: {e}", tailscale.display()))?;
    let id = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let output = match rx.recv_timeout(ASK_FOR) {
        Ok(output) => output.map_err(|e| e.to_string())?,
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &id.to_string()]).status();
            return Err(format!(
                "tailscale whois {ip} took longer than {} s",
                ASK_FOR.as_secs()
            ));
        }
    };
    if !output.status.success() {
        return Err(format!(
            "tailscale whois {ip}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

/// Whether Tailscale vouches for the machine at `peer`: who let it in, in words, when it is on
/// the tailnet and signed in to the commander's own account ("Tailscale (dan@example.com)");
/// `None` otherwise, with why logged.
pub fn vouch(tailnet: &Tailnet, peer: IpAddr) -> Option<String> {
    if !is_tailnet(peer) {
        return None;
    }
    let asked =
        whois(&tailnet.tailscale, tailnet.own).and_then(|own| Ok((own, whois(&tailnet.tailscale, peer)?)));
    match asked {
        Ok((own, them)) if !them.tagged && !own.tagged && them.login == own.login => {
            tracing::info!(%peer, login = %them.login, node = %them.node, "Tailscale vouches for this machine");
            // The machine's own name is already the device's: who vouched is what to keep.
            Some(format!("Tailscale ({})", them.login))
        }
        Ok((own, them)) => {
            tracing::info!(%peer, own = %own.login, them = %them.login, tagged = them.tagged, "Tailscale doesn't vouch for this machine; it waits for a person");
            None
        }
        Err(error) => {
            tracing::warn!(%peer, %error, "could not ask Tailscale about a machine; it waits for a person");
            None
        }
    }
}
