//! A pack of files: the untracked files a build carries, and a folder artifact (an `.app`).
//!
//! The format is FTLL's own and small: `FTLLPACK1\n`, then per entry a kind byte (file or
//! symlink), the path's length (u16, big-endian) and bytes, the mode (u32), the size (u64) and
//! the bytes (a symlink's are its target). Unpacking checks every path ([`relative`]), never
//! writes through a symlink, and writes symlinks last, so an entry can't reach outside the root.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use ftll_protocol::build::relative;

const MAGIC: &[u8] = b"FTLLPACK1\n";
const FILE: u8 = 0;
const LINK: u8 = 1;

fn invalid(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.into())
}

/// Packs `paths` (relative to `root`, `/`-separated) into `out`, refusing past `cap` bytes.
/// Paths that are gone or are neither files nor symlinks are skipped.
pub fn pack(root: &Path, paths: &[String], out: &mut impl Write, cap: u64) -> std::io::Result<u64> {
    out.write_all(MAGIC)?;
    let mut total = MAGIC.len() as u64;
    for path in paths {
        relative(path).map_err(|why| invalid(format!("{path}: {why}")))?;
        let full = root.join(path);
        let Ok(meta) = std::fs::symlink_metadata(&full) else {
            continue;
        };
        let (kind, size, mode) = if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&full)?;
            (LINK, target.as_os_str().len() as u64, 0o777)
        } else if meta.is_file() {
            (FILE, meta.len(), mode_of(&meta))
        } else {
            continue;
        };
        total += 1 + 2 + path.len() as u64 + 4 + 8 + size;
        if total > cap {
            return Err(std::io::Error::new(
                std::io::ErrorKind::FileTooLarge,
                format!("the files come to more than {} MB", cap / (1024 * 1024)),
            ));
        }
        let name = path.as_bytes();
        let len = u16::try_from(name.len()).map_err(|_| invalid("a path is too long"))?;
        out.write_all(&[kind])?;
        out.write_all(&len.to_be_bytes())?;
        out.write_all(name)?;
        out.write_all(&mode.to_be_bytes())?;
        out.write_all(&size.to_be_bytes())?;
        if kind == LINK {
            out.write_all(std::fs::read_link(&full)?.as_os_str().as_encoded_bytes())?;
        } else {
            let copied = std::io::copy(&mut std::fs::File::open(&full)?.take(size), out)?;
            if copied != size {
                return Err(invalid(format!("{path} changed while it was packed")));
            }
        }
    }
    Ok(total)
}

/// Every file under `dir` (relative to `root`), for packing a folder; symlinks are kept as links.
pub fn walk(root: &Path, dir: &str) -> std::io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(root.join(&at))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{at}/{name}");
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn mode_of(_: &std::fs::Metadata) -> u32 {
    0o644
}

/// Creates the folders above `path` under `root`, refusing any that is a symlink.
fn parents(root: &Path, path: &str) -> std::io::Result<PathBuf> {
    let mut at = root.to_path_buf();
    let rel = Path::new(path);
    let parent = rel.parent().unwrap_or(Path::new(""));
    for part in parent.components() {
        let Component::Normal(part) = part else {
            return Err(invalid(format!("{path} isn't a plain relative path")));
        };
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(invalid(format!("{path} would be written through a symlink")));
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => std::fs::remove_file(&at).and_then(|()| std::fs::create_dir(&at))?,
            Err(_) => std::fs::create_dir(&at)?,
        }
    }
    Ok(root.join(rel))
}

/// Writes a regular file at `full`, replacing whatever is there without following a link.
fn write_file(full: &Path, mode: u32, from: &mut impl Read, size: u64) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(full) {
        if meta.is_dir() {
            std::fs::remove_dir_all(full)?;
        } else {
            std::fs::remove_file(full)?;
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode & 0o777);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(full)?;
    let copied = std::io::copy(&mut from.take(size), &mut file)?;
    if copied != size {
        return Err(invalid("the pack ends early"));
    }
    Ok(())
}

/// Writes one file at `path` under `root` from `from`, with the checks [`unpack`] makes.
pub fn write_one(root: &Path, path: &str, mode: u32, from: &mut impl Read, size: u64) -> std::io::Result<()> {
    relative(path).map_err(|why| invalid(format!("{path}: {why}")))?;
    let full = parents(root, path)?;
    write_file(&full, mode, from, size)
}

/// Unpacks `from` under `root`, returning the paths written.
pub fn unpack(root: &Path, from: &mut impl Read) -> std::io::Result<Vec<String>> {
    let mut magic = [0u8; MAGIC.len()];
    from.read_exact(&mut magic)?;
    if magic != MAGIC {
        return Err(invalid("not an FTLL pack"));
    }
    let mut written = Vec::new();
    let mut links = Vec::new();
    loop {
        let mut kind = [0u8; 1];
        if from.read(&mut kind)? == 0 {
            break;
        }
        let mut len = [0u8; 2];
        from.read_exact(&mut len)?;
        let mut name = vec![0u8; u16::from_be_bytes(len) as usize];
        from.read_exact(&mut name)?;
        let path = String::from_utf8(name).map_err(|_| invalid("a path isn't UTF-8"))?;
        relative(&path).map_err(|why| invalid(format!("{path}: {why}")))?;
        let mut mode = [0u8; 4];
        from.read_exact(&mut mode)?;
        let mut size = [0u8; 8];
        from.read_exact(&mut size)?;
        let size = u64::from_be_bytes(size);
        match kind[0] {
            FILE => {
                let full = parents(root, &path)?;
                write_file(&full, u32::from_be_bytes(mode), from, size)?;
            }
            LINK => {
                if size > 4096 {
                    return Err(invalid("a symlink's target is too long"));
                }
                let mut target = vec![0u8; size as usize];
                from.read_exact(&mut target)?;
                links.push((path.clone(), String::from_utf8_lossy(&target).into_owned()));
            }
            _ => return Err(invalid("an entry of an unknown kind")),
        }
        written.push(path);
    }
    for (path, target) in links {
        let full = parents(root, &path)?;
        if let Ok(meta) = std::fs::symlink_metadata(&full) {
            if meta.is_dir() {
                std::fs::remove_dir_all(&full)?;
            } else {
                std::fs::remove_file(&full)?;
            }
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &full)?;
        #[cfg(not(unix))]
        let _ = (target, full);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_round_trip_and_never_write_through_a_symlink() {
        let from = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(from.path().join("a/b")).unwrap();
        std::fs::write(from.path().join("a/b/c.txt"), b"hello").unwrap();
        std::fs::write(from.path().join("top"), vec![7u8; 100_000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("b/c.txt", from.path().join("a/link")).unwrap();
        let paths = walk(from.path(), "a").unwrap();
        let mut all = paths.clone();
        all.push("top".into());
        let mut bytes = Vec::new();
        pack(from.path(), &all, &mut bytes, 1 << 20).unwrap();
        assert!(
            pack(from.path(), &all, &mut Vec::new(), 1000).is_err(),
            "over the cap"
        );

        let to = tempfile::tempdir().unwrap();
        std::fs::write(to.path().join("top"), b"old").unwrap();
        let written = unpack(to.path(), &mut bytes.as_slice()).unwrap();
        assert_eq!(written.len(), all.len());
        assert_eq!(std::fs::read(to.path().join("a/b/c.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(to.path().join("top")).unwrap().len(), 100_000);
        #[cfg(unix)]
        assert_eq!(
            std::fs::read_to_string(to.path().join("a/link")).unwrap(),
            "hello"
        );

        // A pack whose second entry goes through a symlink the first made is refused, and one
        // that names a path outside is too.
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let evil = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), evil.path().join("out")).unwrap();
            std::fs::write(evil.path().join("x"), b"x").unwrap();
            let mut bytes = Vec::new();
            pack(evil.path(), &["out".into()], &mut bytes, 1 << 20).unwrap();
            // Hand-append a file entry under `out/`.
            bytes.extend_from_slice(&[FILE]);
            bytes.extend_from_slice(&5u16.to_be_bytes());
            bytes.extend_from_slice(b"out/x");
            bytes.extend_from_slice(&0o644u32.to_be_bytes());
            bytes.extend_from_slice(&1u64.to_be_bytes());
            bytes.push(b'!');
            let target = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), target.path().join("out")).unwrap();
            assert!(unpack(target.path(), &mut bytes.as_slice()).is_err());
            assert!(!outside.path().join("x").exists(), "nothing escaped");
        }
        let mut climbing = MAGIC.to_vec();
        climbing.extend_from_slice(&[FILE]);
        climbing.extend_from_slice(&6u16.to_be_bytes());
        climbing.extend_from_slice(b"../esc");
        climbing.extend_from_slice(&[0; 12]);
        assert!(unpack(to.path(), &mut climbing.as_slice()).is_err());
    }
}
