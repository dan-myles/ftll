//! The script that turns a fresh Linux VM into an FTLL satellite. The commander sends it on the
//! provider's exec stdin (Boat leaves stdin out of its command history) and runs it with
//! `bash -s`.
//!
//! Trust is decided on the commander, never on the VM. The commander checks the release's
//! minisign-signed `SHA256SUMS` (U7's `ftll-release`) and pins the tarball's SHA-256 into the
//! script. The VM refuses to unpack anything whose hash differs. OpenCode is pinned the same way:
//! the platform package's npm tarball, checked against its sha512 integrity, then its one binary
//! is installed and its version checked. npm is never run, so no other package is fetched.
//!
//! Then, as O2 laid out for a headless systemd host:
//! 1. `loginctl enable-linger` and wait for the user bus, so the user unit starts with no login.
//! 2. `ftll join` with the one-use pairing link, into the data folder, before the service exists.
//! 3. `ftll service install --role satellite --data-dir …` with `opencode` on `PATH`.
//!
//! The pairing link is the only secret in the script. It expires within minutes and works once,
//! it is never echoed, and `ftll join`'s output goes to a file only the VM's user can read. The
//! provider key never appears: the script is built from [`Pins`] and a [`PairingLink`], neither
//! of which can hold it.

use std::fmt::Write as _;

use zeroize::Zeroizing;

/// One artifact the VM downloads, with the hash it must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub url: String,
    pub check: Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// Lowercase hex SHA-256.
    Sha256(String),
    /// An npm integrity string, `sha512-<base64>`.
    Sha512Integrity(String),
}

/// What to install, every byte pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pins {
    /// The release tag, `v0.1.0`: the satellite reports it, and ready checks it.
    pub ftll_version: String,
    /// `ftll-x86_64-unknown-linux-gnu.tar.gz`, with `ftll` at its root.
    pub ftll: Artifact,
    /// OpenCode's version, checked against `opencode --version` after the install.
    pub opencode_version: String,
    /// `@opencode/cli-linux-x64`'s tarball, with `package/bin/opencode` in it.
    pub opencode: Artifact,
    /// curl's `--proto` value: `=https` for real VMs; a test may allow `=http` for a local server.
    pub protocols: String,
}

/// A one-use satellite pairing link (`ftll://…`). Prints as `PairingLink(…)`.
pub struct PairingLink(Zeroizing<String>);

impl PairingLink {
    pub fn new(link: impl Into<String>) -> Self {
        Self(Zeroizing::new(link.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PairingLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairingLink(…)")
    }
}

/// Where things go on the VM.
#[derive(Debug, Clone)]
pub struct Layout {
    /// The VM's login user (Boat: `user`).
    pub user: String,
    /// `$HOME/.ftll` on a real VM.
    pub data_dir: String,
    /// `$HOME/.local/bin` on a real VM.
    pub bin_dir: String,
    /// Run `loginctl enable-linger` and install the systemd unit. Off in a local test, which has
    /// no systemd to hand.
    pub service: bool,
}

impl Layout {
    /// A Boat VM.
    pub fn boat() -> Self {
        Self {
            user: "user".into(),
            data_dir: "/home/user/.ftll".into(),
            bin_dir: "/home/user/.local/bin".into(),
            service: true,
        }
    }
}

/// The exit codes the script uses, so the commander can say what failed.
pub mod exit {
    pub const DOWNLOAD: i32 = 40;
    pub const FTLL_HASH: i32 = 41;
    pub const OPENCODE_HASH: i32 = 42;
    pub const OPENCODE_VERSION: i32 = 43;
    pub const JOIN: i32 = 44;
    pub const SERVICE: i32 = 45;
    pub const UNPACK: i32 = 46;
}

/// What an exit code means, for the machine's error line.
pub fn explain(code: i32) -> &'static str {
    match code {
        exit::DOWNLOAD => "A download failed.",
        exit::FTLL_HASH => "The FTLL release didn't match its signed checksum, so nothing was installed.",
        exit::OPENCODE_HASH => {
            "OpenCode's package didn't match its pinned checksum, so nothing was installed."
        }
        exit::OPENCODE_VERSION => "OpenCode installed but reports another version.",
        exit::JOIN => "The machine couldn't pair with this construct.",
        exit::SERVICE => "The FTLL service didn't install or start.",
        exit::UNPACK => "The FTLL release couldn't be unpacked.",
        _ => "The setup script failed.",
    }
}

/// Single-quotes `text` for bash.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn checked(text: &str, allowed: impl Fn(u8) -> bool) -> bool {
    !text.is_empty() && text.bytes().all(allowed)
}

/// Whether a value is safe inside the script even before quoting (defence in depth: every value
/// is quoted too).
fn plain(text: &str) -> bool {
    checked(text, |b| b.is_ascii_alphanumeric() || b"._-/:=+@%~".contains(&b))
}

#[derive(Debug, thiserror::Error)]
#[error("refusing to build a setup script: {0}")]
pub struct ScriptError(String);

/// Builds the setup script for `name`, the machine name it joins as.
pub fn script(
    pins: &Pins,
    link: &PairingLink,
    name: &str,
    layout: &Layout,
) -> Result<Zeroizing<String>, ScriptError> {
    for (what, value) in [
        ("the FTLL URL", pins.ftll.url.as_str()),
        ("the OpenCode URL", pins.opencode.url.as_str()),
        ("the FTLL version", pins.ftll_version.as_str()),
        ("the OpenCode version", pins.opencode_version.as_str()),
        ("the curl protocols", pins.protocols.as_str()),
        ("the machine name", name),
        ("the data folder", layout.data_dir.as_str()),
        ("the bin folder", layout.bin_dir.as_str()),
        ("the user", layout.user.as_str()),
    ] {
        if !plain(value) {
            return Err(ScriptError(format!(
                "{what} has characters a setup script won't take"
            )));
        }
    }
    let Check::Sha256(ftll_sha) = &pins.ftll.check else {
        return Err(ScriptError("the FTLL release must be pinned by SHA-256".into()));
    };
    if ftll_sha.len() != 64
        || !ftll_sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(ScriptError(
            "the FTLL release's SHA-256 isn't 64 lowercase hex digits".into(),
        ));
    }
    let Check::Sha512Integrity(oc_integrity) = &pins.opencode.check else {
        return Err(ScriptError(
            "OpenCode must be pinned by its npm sha512 integrity".into(),
        ));
    };
    let Some(oc_b64) = oc_integrity.strip_prefix("sha512-") else {
        return Err(ScriptError("OpenCode's integrity isn't sha512".into()));
    };
    if oc_b64.len() != 88
        || !oc_b64
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
    {
        return Err(ScriptError("OpenCode's integrity isn't a sha512 digest".into()));
    }
    let link = link.expose();
    if !link.starts_with("ftll://") || !checked(link, |b| b.is_ascii_graphic() && b != b'\'') {
        return Err(ScriptError("the pairing link isn't an ftll:// link".into()));
    }

    let mut s = String::with_capacity(4096);
    let w = &mut s;
    let _ = writeln!(w, "#!/usr/bin/env bash");
    let _ = writeln!(
        w,
        "# FTLL satellite setup. Sent by the construct; nothing here is a provider key."
    );
    let _ = writeln!(w, "set -euo pipefail");
    let _ = writeln!(w, "umask 077");
    let _ = writeln!(w, "export LC_ALL=C");
    let _ = writeln!(w, "DATA={}", quote(&layout.data_dir));
    let _ = writeln!(w, "BIN={}", quote(&layout.bin_dir));
    let _ = writeln!(w, "NAME={}", quote(name));
    let _ = writeln!(w, "PROTO={}", quote(&pins.protocols));
    let _ = writeln!(w, "FTLL_URL={}", quote(&pins.ftll.url));
    let _ = writeln!(w, "FTLL_SHA256={}", quote(ftll_sha));
    let _ = writeln!(w, "OC_URL={}", quote(&pins.opencode.url));
    let _ = writeln!(w, "OC_SHA512={}", quote(oc_b64));
    let _ = writeln!(w, "OC_VERSION={}", quote(&pins.opencode_version));
    let _ = w.write_str(
        r#"mkdir -p "$DATA/logs" "$BIN"
chmod 700 "$DATA"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
fetch() { curl -fsSL --proto "$PROTO" --retry 3 --max-time 900 -o "$2" "$1" || exit 40; }
sha256_of() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
sha512_of() { openssl dgst -sha512 -binary "$1" | openssl base64 -A; }

echo "ftll: downloading the pinned release"
fetch "$FTLL_URL" "$WORK/ftll.tar.gz"
[ "$(sha256_of "$WORK/ftll.tar.gz")" = "$FTLL_SHA256" ] || { echo "ftll: the release doesn't match its signed checksum" >&2; exit 41; }
mkdir "$WORK/ftll"
tar -xzf "$WORK/ftll.tar.gz" -C "$WORK/ftll" --no-same-owner || exit 46
[ -f "$WORK/ftll/ftll" ] || exit 46
install -m 0755 "$WORK/ftll/ftll" "$BIN/ftll"

echo "ftll: downloading the pinned OpenCode"
fetch "$OC_URL" "$WORK/opencode.tgz"
[ "$(sha512_of "$WORK/opencode.tgz")" = "$OC_SHA512" ] || { echo "ftll: OpenCode doesn't match its pinned checksum" >&2; exit 42; }
mkdir "$WORK/oc"
tar -xzf "$WORK/opencode.tgz" -C "$WORK/oc" --no-same-owner package/bin/opencode || exit 42
install -m 0755 "$WORK/oc/package/bin/opencode" "$BIN/opencode"
export PATH="$BIN:$PATH"
"$BIN/opencode" --version 2>/dev/null | grep -Eq "(^|[^0-9.])v?$(printf '%s' "$OC_VERSION" | sed 's/[.]/[.]/g')([^0-9.]|$)" || { echo "ftll: OpenCode reports another version" >&2; exit 43; }
"#,
    );
    let _ = writeln!(w, "export FTLL_DATA_DIR=\"$DATA\"");
    let _ = writeln!(w, "echo \"ftll: pairing as $NAME\"");
    // The link is read from a here-doc into the join's argument and never printed; the join's own
    // output goes to a file only this user reads.
    let _ = writeln!(w, "LINK=$(cat <<'FTLL_PAIRING_LINK'");
    let _ = writeln!(w, "{link}");
    let _ = writeln!(w, "FTLL_PAIRING_LINK");
    let _ = writeln!(w, ")");
    let _ = w.write_str(
        r#""$BIN/ftll" join "$LINK" --name "$NAME" --data-dir "$DATA" >"$DATA/logs/join.log" 2>&1 || { echo "ftll: pairing failed; see $DATA/logs/join.log" >&2; exit 44; }
unset LINK
"#,
    );
    if layout.service {
        let _ = writeln!(w, "U={}", quote(&layout.user));
        let _ = w.write_str(
            r#"echo "ftll: installing the service"
sudo -n loginctl enable-linger "$U"
UID_N="$(id -u "$U")"
for _ in $(seq 1 120); do [ -S "/run/user/$UID_N/bus" ] && break; sleep 1; done
[ -S "/run/user/$UID_N/bus" ] || { echo "ftll: the user's systemd didn't start" >&2; exit 45; }
export XDG_RUNTIME_DIR="/run/user/$UID_N"
export DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$UID_N/bus"
"$BIN/ftll" service install --role satellite --data-dir "$DATA" || exit 45
"$BIN/ftll" service status --role satellite || exit 45
"#,
        );
    }
    let _ = writeln!(w, "echo \"ftll: done\"");
    Ok(Zeroizing::new(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins() -> Pins {
        Pins {
            ftll_version: "v0.1.0".into(),
            ftll: Artifact {
                url: "https://github.com/dan-myles/ftll/releases/download/v0.1.0/ftll-x86_64-unknown-linux-gnu.tar.gz"
                    .into(),
                check: Check::Sha256("a".repeat(64)),
            },
            opencode_version: "2.4.6".into(),
            opencode: Artifact {
                url: "https://registry.npmjs.org/@opencode/cli-linux-x64/-/cli-linux-x64-2.4.6.tgz".into(),
                check: Check::Sha512Integrity(
                    "sha512-yTgIhVV52NAgbbRQZ+p/Y7nhGIXLuqJQXjE6LpVXjll77YsjFdpOrx1wXWHfswXoZHnwpY4MEKf5Kz40eBBU6g==".into(),
                ),
            },
            protocols: "=https".into(),
        }
    }

    #[test]
    fn refuses_what_it_cant_pin_or_quote() {
        let link = PairingLink::new("ftll://pair/abc");
        assert!(script(&pins(), &link, "boat-1", &Layout::boat()).is_ok());
        let mut bad = pins();
        bad.ftll.check = Check::Sha256("nothex".into());
        assert!(script(&bad, &link, "boat-1", &Layout::boat()).is_err());
        assert!(script(&pins(), &link, "boat-1; rm -rf ~", &Layout::boat()).is_err());
        assert!(
            script(
                &pins(),
                &PairingLink::new("ftll://x'y"),
                "boat-1",
                &Layout::boat()
            )
            .is_err()
        );
        assert_eq!(format!("{link:?}"), "PairingLink(…)");
    }
}
