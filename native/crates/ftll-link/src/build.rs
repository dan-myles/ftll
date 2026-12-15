//! Self-update (U6): which build of FTLL this process is. Every build says `ftll 0.1.0`, so the
//! version alone can't tell two apart; the SHA-256 of the running binary can. A link announces
//! [`software`], and a commander offers to update a machine whose build isn't its own.

use std::io::Read;
use std::sync::OnceLock;

use aws_lc_rs::digest::{Context, SHA256};

/// The package version every FTLL binary carries.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// Auto-updates (U7): bytes a test patches to make a build of another version, as U6's build stamp
// makes another build. Empty (all NUL after the prefix) in every real build.
#[used]
static VERSION_STAMP: [u8; 64] = *b"FTLL-VERSION-STAMP:\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
const STAMP_PREFIX: usize = "FTLL-VERSION-STAMP:".len();

/// This build's version: [`VERSION`], unless a test stamped another into the binary.
pub fn version() -> &'static str {
    static STAMPED: OnceLock<String> = OnceLock::new();
    STAMPED.get_or_init(|| {
        // Read at run time: the compiler may not fold what a test patches after the build.
        let stamp = std::hint::black_box(&VERSION_STAMP);
        let value = &stamp[STAMP_PREFIX..];
        let end = value.iter().position(|b| *b == 0).unwrap_or(value.len());
        match std::str::from_utf8(&value[..end]) {
            Ok(stamped) if !stamped.is_empty() => stamped.to_owned(),
            _ => VERSION.to_owned(),
        }
    })
}

/// The binary this process started from, canonical, or `None` when it can't be found. Found once,
/// as the process starts ([`warm`]): on Linux `current_exe` reads `/proc/self/exe`, which names
/// `<path> (deleted)` once an update has renamed a new build over the running one.
pub fn exe() -> Option<&'static std::path::Path> {
    static EXE: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().and_then(|exe| exe.canonicalize()).ok())
        .as_deref()
}

/// The running binary's SHA-256, hex, or `None` when it can't be read.
pub fn digest() -> Option<&'static str> {
    static DIGEST: OnceLock<Option<String>> = OnceLock::new();
    DIGEST.get_or_init(|| file_digest(exe()?).ok()).as_deref()
}

/// Starts finding [`software`] on a thread of its own, so the first link that announces it
/// doesn't wait on an async worker while the binary is read (Q2). Called as a process starts.
pub fn warm() {
    // The binary's path now, before anything could replace it; its digest on a thread.
    exe();
    if DIGEST_STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("ftll-build-digest".into())
        .spawn(|| {
            software();
        });
}

static DIGEST_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A file's SHA-256, hex. Blocking: it reads the whole file. AWS-LC's SHA-256 uses the CPU's
/// SHA instructions (`sha2` 0.10 uses them on aarch64 only with its `asm` feature): a 120 MB
/// binary in about 60 ms, not 230 (Q2).
pub fn file_digest(path: &std::path::Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Context::new(&SHA256);
    let mut chunk = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        hasher.update(&chunk[..read]);
    }
    Ok(hasher
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// What this build announces: `ftll 0.1.0 (build 1a2b3c4d5e6f)`, the build its binary's digest.
pub fn software() -> &'static str {
    static SOFTWARE: OnceLock<String> = OnceLock::new();
    SOFTWARE.get_or_init(|| match digest() {
        Some(digest) => format!("ftll {} (build {})", version(), &digest[..12]),
        None => format!("ftll {}", version()),
    })
}

pub use ftll_protocol::update::build_of;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_binary_is_found_once_and_its_digest_is_of_that_file() {
        let exe = exe().expect("this test binary");
        assert_eq!(exe, std::env::current_exe().unwrap().canonicalize().unwrap());
        // The same path every time, whatever happens to the file at it later.
        assert!(std::ptr::eq(exe, super::exe().unwrap()));
        assert_eq!(digest(), Some(file_digest(exe).unwrap().as_str()));
    }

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

    /// A file's digest is its SHA-256, as an update's blob is named: FIPS 180-2's "abc" vector,
    /// and a file read in more than one chunk against the same bytes hashed at once.
    #[test]
    fn a_file_digest_is_its_sha256() {
        let dir = std::env::temp_dir().join(format!("ftll-build-digest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let abc = dir.join("abc");
        std::fs::write(&abc, b"abc").unwrap();
        assert_eq!(
            file_digest(&abc).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let big: Vec<u8> = (0..3 * 1024 * 1024 + 7)
            .map(|i: u32| (i * 31 % 251) as u8)
            .collect();
        let path = dir.join("big");
        std::fs::write(&path, &big).unwrap();
        let whole = aws_lc_rs::digest::digest(&SHA256, &big);
        let hex: String = whole.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(file_digest(&path).unwrap(), hex);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
