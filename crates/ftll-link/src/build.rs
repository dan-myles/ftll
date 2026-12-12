//! Self-update (U6): which build of FTLL this process is. Every build says `ftll 0.1.0`, so the
//! version alone can't tell two apart; the SHA-256 of the running binary can. A link announces
//! [`software`], and a commander offers to update a machine whose build isn't its own.

use std::io::Read;
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

/// The package version every FTLL binary carries.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The running binary's SHA-256, hex, or `None` when it can't be read.
pub fn digest() -> Option<&'static str> {
    static DIGEST: OnceLock<Option<String>> = OnceLock::new();
    DIGEST
        .get_or_init(|| {
            let path = std::env::current_exe().ok()?;
            file_digest(&path).ok()
        })
        .as_deref()
}

/// A file's SHA-256, hex. Blocking: it reads the whole file.
pub fn file_digest(path: &std::path::Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        hasher.update(&chunk[..read]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// What this build announces: `ftll 0.1.0 (build 1a2b3c4d5e6f)`, the build its binary's digest.
pub fn software() -> &'static str {
    static SOFTWARE: OnceLock<String> = OnceLock::new();
    SOFTWARE.get_or_init(|| match digest() {
        Some(digest) => format!("ftll {VERSION} (build {})", &digest[..12]),
        None => format!("ftll {VERSION}"),
    })
}

pub use ftll_protocol::update::build_of;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_read_back_from_what_a_link_announces() {
        assert_eq!(build_of("ftll 0.1.0 (build 1a2b3c4d5e6f)"), Some("1a2b3c4d5e6f"));
        assert_eq!(
            build_of("ftll 0.1.0"),
            None,
            "a build from before builds were named"
        );
        assert!(software().starts_with("ftll "));
    }
}
