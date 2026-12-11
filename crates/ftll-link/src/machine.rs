//! What this machine is called on links when nobody names it: `FTLL_MACHINE`, else the host's
//! own name. Satellites, commanders and `ftll join` share it, so a machine is one name everywhere.
//!
//! macOS shells don't export `HOSTNAME`, so the environment alone named every Mac
//! `this-machine`; the name comes from the system instead (`gethostname`, `COMPUTERNAME` on
//! Windows), without its domain: `stapler.local` is `stapler`.

/// The variable that names this machine, over the host's name.
pub const ENV: &str = "FTLL_MACHINE";
/// The name of last resort, when the system gives none.
pub const FALLBACK: &str = "this-machine";

/// `FTLL_MACHINE` when it is set and not blank.
pub fn named() -> Option<String> {
    std::env::var(ENV)
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// This machine's name: `FTLL_MACHINE`, else the host's name, else `HOSTNAME`, else
/// [`FALLBACK`].
pub fn local() -> String {
    named()
        .or_else(host)
        .or_else(|| std::env::var("HOSTNAME").ok().and_then(|name| short(&name)))
        .unwrap_or_else(|| FALLBACK.to_owned())
}

/// The host's name from the system, without its domain.
pub fn host() -> Option<String> {
    #[cfg(unix)]
    let name = nix::unistd::gethostname().ok()?.into_string().ok()?;
    #[cfg(not(unix))]
    let name = std::env::var("COMPUTERNAME").ok()?;
    short(&name)
}

/// `name`'s first label, trimmed: `stapler.local` is `stapler`; `None` when nothing is left or
/// it is only `localhost`.
fn short(name: &str) -> Option<String> {
    let label = name.trim().split('.').next()?.trim();
    (!label.is_empty() && !label.eq_ignore_ascii_case("localhost")).then(|| label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_name_loses_its_domain_and_localhost_is_no_name() {
        assert_eq!(short("stapler.local").as_deref(), Some("stapler"));
        assert_eq!(short(" forge ").as_deref(), Some("forge"));
        assert_eq!(short("localhost.localdomain"), None);
        assert_eq!(short(""), None);
        // The system answers on every machine this builds on.
        assert!(host().is_some());
    }
}
