//! A disposable sidebar print. Only the worker reads or writes this file.
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// A 2x sidebar is about 2.2 MB. Never size a buffer from the file.
const MAX_BYTES: usize = 8 * 1024 * 1024;

pub struct Cache {
    path: PathBuf,
    stamp: Sha256,
}

impl Cache {
    /// Keep one file per size and style. A change of artwork or rendering
    /// inputs invalidates that file in place.
    pub fn new(slot: &str, artwork: &[u8], inputs: &[u8]) -> Option<Self> {
        let dir = crate::remote::data_dir()?.join("prints");
        Some(Self::in_dir(&dir, slot, artwork, inputs))
    }

    fn in_dir(dir: &Path, slot: &str, artwork: &[u8], inputs: &[u8]) -> Self {
        Self {
            path: dir.join(format!("{:x}", Sha256::digest(slot.as_bytes()))),
            stamp: Sha256::new()
                .chain_update(slot)
                .chain_update(Sha256::digest(artwork))
                .chain_update(inputs),
        }
    }

    pub fn read(&self, len: usize) -> Option<Vec<u8>> {
        if len > MAX_BYTES {
            return None;
        }
        let mut file = std::fs::File::open(&self.path).ok()?;
        let mut bytes = vec![0; len];
        let mut digest = [0; 32];
        file.read_exact(&mut bytes).ok()?;
        file.read_exact(&mut digest).ok()?;
        if file.read(&mut [0]).ok()? != 0 || self.stamp.clone().chain_update(&bytes).finalize()[..] != digest
        {
            return None;
        }
        Some(bytes)
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::other("sidebar print too large"));
        }
        let tmp = self.path.with_extension(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(self.path.parent().expect("print directory"))?;
        let mut file = std::fs::File::create_new(&tmp)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.write_all(&self.stamp.clone().chain_update(bytes).finalize())?;
            drop(file);
            std::fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        result
    }
}

#[test]
fn a_cached_print_must_match_its_source_style_size_and_checksum() {
    let dir = tempfile::tempdir().unwrap();
    let cache = |art, inputs| Cache::in_dir(dir.path(), "dark", art, inputs);
    let print = cache(b"photo", b"ink");
    print.write(b"rgba").unwrap();
    assert_eq!(print.read(4).unwrap(), b"rgba");
    assert!(cache(b"new", b"ink").read(4).is_none());
    assert!(cache(b"photo", b"new").read(4).is_none());
    assert!(print.read(3).is_none());
    assert!(print.read(5).is_none());
    assert!(print.read(usize::MAX).is_none());
    std::fs::OpenOptions::new()
        .write(true)
        .open(&print.path)
        .unwrap()
        .write_all(b"x")
        .unwrap();
    assert!(print.read(4).is_none());
    print.write(b"next").unwrap();
    assert_eq!(print.read(4).unwrap(), b"next");
}
