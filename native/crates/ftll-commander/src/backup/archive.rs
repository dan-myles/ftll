//! A saved backup travels without the Construct's identity or the keys that unlock it.
//! It has its own magic and manifest, but uses the full bundle's streaming checksums.

use std::fs;
use std::io::{self, BufReader};
use std::path::Path;

use ftll_protocol::backup::{Archive, Backup};
use ftll_protocol::lane::BlobId;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::bundle::{self, Entry, invalid};
use super::{DATABASE, INFO, Info, MIRRORS, folder, plain, snapshot};
use crate::blobs;

const MAGIC: &[u8] = b"FTLL-BACKUP 1\n";
pub(super) const EXPORTS: &str = "exports";

#[derive(Serialize, Deserialize)]
struct Manifest {
    backup: Backup,
    log: String,
    entries: Vec<Entry>,
}

fn real_dir(path: &Path) -> io::Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(invalid("expected a backup folder"));
    }
    Ok(())
}

fn database(path: &Path) -> io::Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(io::Error::other)
}

fn log(db: &Connection) -> io::Result<String> {
    db.query_row("SELECT value FROM meta WHERE key = 'log'", [], |row| row.get(0))
        .map_err(|_| invalid("the database has no Construct log id"))
}

fn inspect(source: &Path, expected: &str) -> io::Result<()> {
    let db = database(&source.join(DATABASE))?;
    if log(&db)? != expected {
        return Err(invalid("this backup belongs to another Construct"));
    }
    let mut mirrors = db
        .prepare("SELECT log FROM mirrors WHERE relayed > 0")
        .map_err(io::Error::other)?;
    for id in mirrors
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(io::Error::other)?
    {
        let id = ftll_protocol::LogId(id.map_err(io::Error::other)?);
        let path = crate::mirror::path(&source.join(MIRRORS), &id).map_err(io::Error::other)?;
        if !path.is_file() {
            return Err(invalid("the backup is missing a machine database"));
        }
    }
    Ok(())
}

/// Run under the rotation lock. The source is always an existing backup, never the live data.
pub(super) fn export(dir: &Path, name: &str) -> io::Result<Archive> {
    if !plain(name) {
        return Err(invalid("invalid backup name"));
    }
    let source = folder(dir).join(name);
    real_dir(&source)?;
    let metadata = source.join(INFO);
    if !metadata.symlink_metadata()?.is_file() {
        return Err(invalid("missing backup description"));
    }
    let info: Info = serde_json::from_slice(&fs::read(metadata)?)?;
    let backup = Backup {
        name: name.into(),
        at: info.at,
        reason: super::Reason::parse(&info.reason).ok_or_else(|| invalid("unknown backup type"))?,
        bytes: info.bytes,
    };
    let mut paths = vec![DATABASE.to_owned()];
    if source.join(snapshot::REACH).try_exists()? {
        paths.push(snapshot::REACH.to_owned());
    }
    for sub in [MIRRORS, blobs::FOLDER] {
        let subdir = source.join(sub);
        if !subdir.try_exists()? {
            continue;
        }
        real_dir(&subdir)?;
        for item in fs::read_dir(&subdir)? {
            let path = format!("{sub}/{}", item?.file_name().to_string_lossy());
            if bundle::snapshot_path(&path) {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut sources = Vec::with_capacity(paths.len());
    for path in paths {
        let file = source.join(&path);
        let meta = file.symlink_metadata()?;
        if !meta.is_file() {
            return Err(invalid("a backup entry isn't a regular file"));
        }
        let (size, sha256) = match path.split_once('/') {
            Some((blobs::FOLDER, digest)) => (meta.len(), digest.to_owned()),
            _ => bundle::file_hash(&file)?,
        };
        sources.push((Entry { path, size, sha256 }, file));
    }
    if log(&database(&dir.join(DATABASE))?)? != info.log {
        return Err(invalid("this backup belongs to another Construct"));
    }
    inspect(&source, &info.log)?;
    let manifest = Manifest {
        backup,
        log: info.log,
        entries: sources.iter().map(|(entry, _)| entry.clone()).collect(),
    };
    bundle::validate_entries(&manifest.entries, bundle::snapshot_path)?;
    let exports = dir.join(EXPORTS);
    if exports.try_exists()? {
        real_dir(&exports)?;
    }
    crate::private_dir(&exports)?;
    let (file, temp) = tempfile::NamedTempFile::new_in(&exports)?.into_parts();
    let (_, digest) = bundle::write_contents(file, MAGIC, &manifest, &sources)?;
    let blob = BlobId::parse(&digest).expect("a SHA-256 digest");
    let path = exports.join(blob.as_str());
    let bytes = fs::metadata(&temp)?.len();
    temp.persist(&path).map_err(|e| e.error)?;
    snapshot::sync_dir(&exports)?;
    Ok(Archive {
        name: name.into(),
        path: path.display().to_string(),
        blob,
        bytes,
    })
}

/// Verify every entry and the footer before touching live state or creating a rollback backup.
pub(super) fn extract(dir: &Path, file: &Path, source: &Path) -> io::Result<Backup> {
    let mut reader = BufReader::new(fs::File::open(file)?);
    let mut total = Sha256::new();
    let manifest: Manifest = bundle::read_manifest(&mut reader, &mut total, MAGIC)?;
    bundle::validate_entries(&manifest.entries, bundle::snapshot_path)?;
    if !plain(&manifest.backup.name) || !manifest.entries.iter().any(|entry| entry.path == DATABASE) {
        return Err(invalid("the archive has no named backup database"));
    }
    let expected = log(&database(&dir.join(DATABASE))?)?;
    if manifest.log != expected {
        return Err(invalid("this backup belongs to another Construct"));
    }
    let mut buffer = vec![0; 256 * 1024];
    for entry in &manifest.entries {
        let path = source.join(&entry.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create_new(&path)?;
        bundle::read_entry(&mut reader, &mut total, &mut buffer, entry, &mut out)?;
        out.sync_all()?;
    }
    bundle::check_end(&mut reader, total)?;
    for entry in &manifest.entries {
        if entry.path == DATABASE || entry.path.ends_with(".sqlite") {
            let db = database(&source.join(&entry.path))?;
            let check: String = db
                .query_row("PRAGMA quick_check", [], |row| row.get(0))
                .map_err(io::Error::other)?;
            if check != "ok" {
                return Err(invalid(format!("{} is damaged", entry.path)));
            }
        }
    }
    inspect(source, &expected)?;
    Ok(manifest.backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::{self, Reason};
    use crate::blobs::Blobs;

    #[test]
    fn restore_checks_the_original_construct_and_every_byte_before_it_can_replace_anything() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("original");
        let other = root.path().join("different");
        drop(crate::Core::open(&dir).unwrap());
        drop(crate::Core::open(&other).unwrap());
        let blobs = Blobs::new(dir.join(blobs::FOLDER));
        let blob = blobs.store(b"backup attachment").unwrap();
        let reach = dir.join(snapshot::REACH);
        fs::write(&reach, b"before").unwrap();
        let saved = backup::take(&dir, Reason::Manual, 1).unwrap();
        let source = folder(&dir).join(&saved.name);
        for file in ["iroh.key", "local.token", "vault/key", "tls/key", bundle::SECRETS] {
            let path = source.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"never-copy-this").unwrap();
        }
        fs::write(&reach, b"after").unwrap();
        fs::remove_file(blobs.path(&blob)).unwrap();
        assert!(export(&dir, "../original").is_err());
        let archive = export(&dir, &saved.name).unwrap();
        let file = Path::new(&archive.path);
        let mut bytes = fs::read(file).unwrap();
        assert!(!bytes.windows(15).any(|w| w == b"never-copy-this"));
        assert_eq!(archive.blob, ftll_client::blob_id(&bytes));
        assert_eq!(bytes.len() as u64, archive.bytes);
        assert!(!dir.join(backup::MOVED).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(dir.join(EXPORTS)).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        assert!(
            backup::restore_archive(&other, file)
                .unwrap_err()
                .to_string()
                .contains("another Construct")
        );
        assert!(backup::list(&other).unwrap().is_empty());
        fs::remove_dir_all(source).unwrap();
        let bad = root.path().join("damaged.ftll-backup");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(&bad, &bytes).unwrap();
        assert!(backup::restore_archive(&dir, &bad).is_err());
        assert!(backup::list(&dir).unwrap().is_empty());
        assert_eq!(fs::read(&reach).unwrap(), b"after");
        let result = backup::restore_archive(&dir, file).unwrap();
        assert_eq!(saved, result.restored);
        assert_eq!(fs::read(&reach).unwrap(), b"before");
        assert_eq!(fs::read(blobs.path(&blob)).unwrap(), b"backup attachment");
        backup::restore(&dir, &result.before.name, || {}).unwrap();
        assert_eq!(fs::read(&reach).unwrap(), b"after");
    }

    #[test]
    fn a_backup_manifest_cannot_name_secrets_or_files_outside_the_snapshot() {
        for path in [
            "../commander.sqlite",
            "mirrors/../secrets.sqlite",
            "blobs/anything",
            "vault/vault.sqlite",
            bundle::SECRETS,
            "iroh.key",
        ] {
            assert!(!bundle::snapshot_path(path), "{path}");
        }
    }
}
