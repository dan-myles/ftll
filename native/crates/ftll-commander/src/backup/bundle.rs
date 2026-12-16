//! `ftll export` and `ftll import`: the whole commander in one file, to move it to another
//! machine or keep it somewhere else.
//!
//! **The file.** A magic line, one manifest line (JSON: the format, who wrote it, the commander's
//! log id, whether it is a move, how its secrets are wrapped, and every entry's path, size and
//! SHA-256), the entries' bytes back to back in the manifest's order, and an `END` line with the
//! SHA-256 of everything before it. Writing and reading both stream: memory stays bounded by the
//! manifest, whatever the commander's size. A changed byte fails its entry's checksum or the
//! last line's; a cut-short file ends before its `END` line. Either way nothing is imported.
//!
//! **What travels.** The databases, copied online ([`super::snapshot`]): the commander's (projects,
//! hubs, named swarms and their Drives, memory revisions, the Board, artifacts, automations,
//! settings, loadouts, devices, accounts) and every mirror. The blobs (skill files, artifact bodies, rendered visuals). The
//! app's reach choice. Sealed: the secrets key the vault and loadout secrets are sealed under,
//! and the commander's identity (its TLS certificate and key, its iroh key), so paired machines
//! and apps keep trusting it and iroh links find it wherever it runs.
//!
//! **What doesn't.** The local token (a new one is made), the file keychain (its one key travels
//! sealed instead), Executor's own install and data (`executor/`, reinstalled on first start; its
//! sources and catalog entries are in the database), and memory's and Drives' files on disk
//! (written again from the database on start).
//!
//! **Secrets.** The key and identity travel only inside the entry `secrets.sealed`: AES-256-GCM
//! under a key derived from a passphrase with PBKDF2-HMAC-SHA256 ([`ITERATIONS`]), bound to the
//! commander's log id. No secret is ever written to the bundle in the clear; the passphrase never
//! is at all. Values in the databases are sealed already (under the key that travels sealed), and
//! device tokens are kept as hashes.
//!
//! **Import** writes into a new folder beside the target and renames it into place only once
//! every checksum matched, the passphrase opened the secrets and the database checked out. A
//! process killed on the way leaves the target as it was (absent or empty), never half there.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use ftll_protocol::{LogId, Millis};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::snapshot::{self, sync_dir};
use crate::core::{DATABASE, MIRRORS};
use crate::loadout::seal::Sealer;

/// The first line of every bundle.
pub const MAGIC: &[u8] = b"FTLL-BUNDLE 1\n";
/// The bundle format this build writes and the newest it reads.
pub const FORMAT: u32 = 1;
// The FTLL Vault (K3): its folder, database and key file under the commander's folder.
const VAULT: &str = "vault";
const VAULT_DB: &str = "vault.sqlite";
const VAULT_KEY: &str = "key";

/// The entry holding the sealed secrets; first, so a wrong passphrase is found at once.
pub const SECRETS: &str = "secrets.sealed";
/// PBKDF2-HMAC-SHA256 rounds for the passphrase (OWASP's 2023 figure).
pub const ITERATIONS: u32 = 600_000;
/// The shortest passphrase export takes.
pub const MIN_PASSPHRASE: usize = 12;

/// Bounds on what an import reads before checking it.
const MAX_MANIFEST: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2_000_000;
const MAX_SECRETS: u64 = 1024 * 1024;
const MAX_ENTRY: u64 = 1 << 40;
const CHUNK: usize = 256 * 1024;

/// How a bundle's secrets are wrapped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kdf {
    /// `pbkdf2-sha256`.
    pub kind: String,
    pub iterations: u32,
    /// Hex.
    pub salt: String,
}

/// One file in a bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Relative to the commander's data folder, `/`-separated.
    pub path: String,
    pub size: u64,
    /// Hex.
    pub sha256: String,
}

/// A bundle's second line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// The version of `ftll` that wrote it.
    pub ftll: String,
    pub created_at: Millis,
    /// The commander's log id: its name for itself, and what its secrets are bound to.
    pub log: String,
    /// Exported as a move: the source no longer starts as a commander.
    pub moved: bool,
    pub kdf: Kdf,
    pub entries: Vec<Entry>,
}

/// The sealed entry's contents.
#[derive(Serialize, Deserialize)]
struct Secrets {
    /// The secrets key, hex, when the commander has made one.
    #[serde(default)]
    key: Option<String>,
    /// The identity files, by path, as hex.
    files: Vec<(String, String)>,
    // The FTLL Vault (K3)
    /// The vault's key file, when the commander has a vault: it travels only sealed, here, and
    /// the vault's database (already sealed under it) as the entry `vault/vault.sqlite`.
    #[serde(default)]
    vault: Option<String>,
    /// The SHA-256 of `vault/vault.sqlite`, sealed with the key, so a bundle's vault database
    /// can't be swapped for another (an older one, with rotated values back) without the
    /// passphrase.
    #[serde(default)]
    vault_sha256: Option<String>,
}

impl Drop for Secrets {
    fn drop(&mut self) {
        use zeroize::Zeroize as _;
        if let Some(key) = &mut self.key {
            key.zeroize();
        }
        for (_, bytes) in &mut self.files {
            bytes.zeroize();
        }
        if let Some(vault) = &mut self.vault {
            vault.zeroize();
        }
    }
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub log: LogId,
    pub entries: usize,
    pub bytes: u64,
    pub moved: bool,
}

/// What an import made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub log: LogId,
    pub entries: usize,
    pub bytes: u64,
    /// The bundle was exported as a move.
    pub moved: bool,
    /// Where the secrets key went.
    pub keychain: Option<ftll_keychain::Store>,
}

/// Which keychain holds the secrets key, as the commander that uses it looks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStore {
    /// The OS keychain, or the file store when `FTLL_KEYCHAIN=file` or there is none
    /// ([`ftll_keychain::Keychain::open`]): what a running commander uses.
    Os,
    /// Only the file store in the commander's folder: tests, which never touch a real keychain.
    File,
}

impl KeyStore {
    /// The keychain of the commander whose folder is `dir`.
    pub fn at(self, dir: &Path) -> ftll_keychain::Keychain {
        match self {
            KeyStore::Os => ftll_keychain::Keychain::open(dir),
            KeyStore::File => ftll_keychain::Keychain::file(dir),
        }
    }
}

/// Where an import is, for a test that stops the process there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// This many entries are written to the staging folder and checked.
    Entries(usize),
    /// Everything is checked and staged, the key filed; the rename is next.
    Staged,
}

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("no randomness"))?;
    Ok(bytes)
}

/// The key `passphrase` and `kdf` make.
fn derive(passphrase: &str, kdf: &Kdf) -> io::Result<Sealer> {
    if kdf.kind != "pbkdf2-sha256" || !(100_000..=10_000_000).contains(&kdf.iterations) {
        return Err(invalid(format!(
            "this bundle's secrets are wrapped with {} ({} rounds), which this ftll doesn't read",
            kdf.kind, kdf.iterations
        )));
    }
    let salt = unhex(&kdf.salt).ok_or_else(|| invalid("the bundle's salt is damaged"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    aws_lc_rs::pbkdf2::derive(
        aws_lc_rs::pbkdf2::PBKDF2_HMAC_SHA256,
        std::num::NonZeroU32::new(kdf.iterations).expect("checked above"),
        &salt,
        passphrase.as_bytes(),
        key.as_mut(),
    );
    Sealer::from_bytes(key.as_ref())
}

/// What the secrets are bound to: a bundle's sealed entry opens only as that commander's.
fn aad(log: &str) -> String {
    format!("ftll-bundle-secrets:{log}")
}

/// The keychain account a commander's secrets key is filed under.
pub fn key_account(log: &LogId) -> String {
    crate::loadout::secrets_account(log)
}

/// Whether `path` may be in a bundle, and so in an imported folder.
fn allowed(path: &str) -> bool {
    snapshot_path(path) || path == SECRETS || path.split_once('/') == Some((VAULT, VAULT_DB))
}

/// Files common to full bundles and backups. Identity and Vault data are full-bundle only.
pub(super) fn snapshot_path(path: &str) -> bool {
    let blob = |name: &str| {
        name.len() == 64
            && name
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    let mirror = |name: &str| {
        name.strip_suffix(".sqlite").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    };
    match path.split_once('/') {
        None => [DATABASE, snapshot::REACH].contains(&path),
        Some((folder, name)) if folder == MIRRORS => mirror(name),
        Some((folder, name)) if folder == crate::blobs::FOLDER => blob(name),
        Some(_) => false,
    }
}

/// The identity files a commander keeps in `dir`, by bundle path.
fn identity(dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    for name in [ftll_link::tls::CERTIFICATE, ftll_link::tls::KEY] {
        let path = dir.join(crate::auth::TLS).join(name);
        if path.is_file() {
            files.push((format!("{}/{name}", crate::auth::TLS), path));
        }
    }
    let iroh = dir.join(crate::auth::IROH_KEY);
    if iroh.is_file() {
        files.push((crate::auth::IROH_KEY.to_owned(), iroh));
    }
    Ok(files)
}

/// A writer that hashes what passes through it.
struct Hashing<W> {
    inner: W,
    hash: Sha256,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Removes a folder when dropped, unless kept.
struct Staging(Option<PathBuf>);

impl Staging {
    fn path(&self) -> &Path {
        self.0.as_deref().expect("not yet kept")
    }

    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

fn private_folder(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

pub(super) fn file_hash(path: &Path) -> io::Result<(u64, String)> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hash.finalize())))
}

fn now() -> Millis {
    ftll_store::now()
}

/// Writes the commander in `dir` to the bundle `out`, its secrets sealed with `passphrase`.
/// Blocking. The commander may be running, unless `moved`: a move needs it stopped (this takes its
/// folder's lock), and after the bundle is safely written it leaves the marker that keeps it from
/// starting again ([`super::Moved`]). `out` appears only once complete.
pub fn export(dir: &Path, out: &Path, passphrase: &str, moved: bool, keys: KeyStore) -> io::Result<Exported> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the passphrase needs at least {MIN_PASSPHRASE} characters"),
        ));
    }
    if !dir.join(DATABASE).is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("there is no construct in {}", dir.display()),
        ));
    }
    let lock = if moved {
        Some(crate::lock(dir).map_err(|_| {
            io::Error::other(
                "a move needs the construct stopped, so nothing changes after the bundle is written: quit \
                 FTLL, or `ftll service uninstall`, and export again",
            )
        })?)
    } else {
        None
    };
    let parent = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = out
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the bundle needs a file name"))?
        .to_string_lossy()
        .into_owned();
    let staging = Staging(Some(
        parent.join(format!(".{name}.export-{}", std::process::id())),
    ));
    let _ = std::fs::remove_dir_all(staging.path());
    private_folder(staging.path())?;

    let snapshot = snapshot::databases(dir, staging.path())?;
    let log = snapshot.log.clone();

    // The secrets: the key from the keychain this commander uses, and its identity files.
    let keychain = keys.at(dir);
    let key = keychain.get(&key_account(&log))?.map(|key| key.trim().to_owned());
    // The FTLL Vault (K3): its database copied online beside the others, its key only sealed.
    let vault_db = dir.join(VAULT).join(VAULT_DB);
    let (vault, vault_sha256) = if vault_db.is_file() {
        private_folder(&staging.path().join(VAULT))?;
        let copy = staging.path().join(VAULT).join(VAULT_DB);
        snapshot::online_copy(&vault_db, &copy)?;
        let (_, sha256) = file_hash(&copy)?;
        (
            Some(std::fs::read_to_string(dir.join(VAULT).join(VAULT_KEY))?),
            Some(sha256),
        )
    } else {
        (None, None)
    };
    let mut secrets = Secrets {
        key,
        files: Vec::new(),
        vault,
        vault_sha256,
    };
    for (path, file) in identity(dir)? {
        let bytes = Zeroizing::new(std::fs::read(file)?);
        secrets.files.push((path, hex(&bytes)));
    }
    let kdf = Kdf {
        kind: "pbkdf2-sha256".into(),
        iterations: ITERATIONS,
        salt: hex(&random::<16>()?),
    };
    let sealer = derive(passphrase, &kdf)?;
    let plain = Zeroizing::new(serde_json::to_string(&secrets)?);
    drop(secrets);
    let sealed = sealer.seal(&aad(log.as_str()), &plain)?;
    drop(plain);
    snapshot::write_synced(&staging.path().join(SECRETS), &sealed)?;

    // Every entry and where its bytes come from: the secrets first, then the databases, then
    // the blobs, straight from the live folder (content-addressed, never changed in place).
    let mut sources: Vec<(Entry, PathBuf)> = Vec::new();
    let vault_entry = staging.path().join(VAULT).join(VAULT_DB);
    let staged = std::iter::once(PathBuf::from(SECRETS))
        .chain(snapshot.files.iter().cloned())
        .chain(vault_entry.is_file().then(|| PathBuf::from(VAULT).join(VAULT_DB)));
    for relative in staged {
        let path = staging.path().join(&relative);
        let (size, sha256) = file_hash(&path)?;
        let entry = Entry {
            path: relative.to_string_lossy().replace('\\', "/"),
            size,
            sha256,
        };
        sources.push((entry, path));
    }
    let blobs = dir.join(crate::blobs::FOLDER);
    match std::fs::read_dir(&blobs) {
        Ok(read) => {
            let mut found: Vec<(String, PathBuf, u64)> = Vec::new();
            for item in read {
                let item = item?;
                let name = item.file_name().to_string_lossy().into_owned();
                let path = format!("{}/{name}", crate::blobs::FOLDER);
                if item.file_type()?.is_file() && allowed(&path) {
                    found.push((name, item.path(), item.metadata()?.len()));
                }
            }
            found.sort();
            for (name, path, size) in found {
                let entry = Entry {
                    path: format!("{}/{name}", crate::blobs::FOLDER),
                    size,
                    sha256: name,
                };
                sources.push((entry, path));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let manifest = Manifest {
        format: FORMAT,
        ftll: env!("CARGO_PKG_VERSION").into(),
        created_at: now(),
        log: log.as_str().into(),
        moved,
        kdf,
        entries: sources.iter().map(|(entry, _)| entry.clone()).collect(),
    };

    let partial = parent.join(format!(".{name}.partial-{}", std::process::id()));
    let written = (|| -> io::Result<u64> {
        let file = std::fs::File::create(&partial)?;
        write_contents(file, MAGIC, &manifest, &sources).map(|(bytes, _)| bytes)
    })();
    let bytes = match written {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
    };
    std::fs::rename(&partial, out)?;
    sync_dir(&parent)?;
    drop(staging);
    if moved {
        super::mark_moved(dir, &out.display().to_string())?;
    }
    drop(lock);
    Ok(Exported {
        log,
        entries: manifest.entries.len(),
        bytes,
        moved,
    })
}

/// The file checksum covers the footer too, so a saved backup can use it as a blob id.
pub(super) fn write_contents(
    file: std::fs::File,
    magic: &[u8],
    manifest: &impl Serialize,
    sources: &[(Entry, PathBuf)],
) -> io::Result<(u64, String)> {
    let mut out = Hashing {
        inner: io::BufWriter::with_capacity(CHUNK, file),
        hash: Sha256::new(),
    };
    out.write_all(magic)?;
    let header = serde_json::to_vec(manifest)?;
    if header.len() as u64 >= MAX_MANIFEST {
        return Err(invalid("the bundle lists too many files to restore"));
    }
    out.write_all(&header)?;
    drop(header);
    out.write_all(b"\n")?;
    let mut buffer = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    for (entry, path) in sources {
        let mut file = std::fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut left = entry.size;
        while left > 0 {
            let want = usize::try_from(left.min(CHUNK as u64)).expect("a chunk fits");
            let n = file.read(&mut buffer[..want])?;
            if n == 0 {
                return Err(io::Error::other(format!(
                    "{} changed while it was exported",
                    entry.path
                )));
            }
            hash.update(&buffer[..n]);
            out.write_all(&buffer[..n])?;
            left -= n as u64;
        }
        if hex(&hash.finalize()) != entry.sha256 {
            return Err(io::Error::other(format!(
                "{} is damaged on disk: its contents don't match its name",
                entry.path
            )));
        }
        bytes += entry.size;
    }
    let total = hex(&out.hash.clone().finalize());
    writeln!(out, "END {total}")?;
    let inner = out.inner;
    let file = inner.into_inner().map_err(|error| error.into_error())?;
    file.sync_all()?;
    Ok((bytes, hex(&out.hash.finalize())))
}

/// Reads the manifest of the bundle at `path`, without checking its entries.
pub fn manifest(path: &Path) -> io::Result<Manifest> {
    let mut reader = BufReader::new(std::fs::File::open(path)?);
    read_head(&mut reader, &mut Sha256::new())
}

pub(super) fn read_manifest<T: serde::de::DeserializeOwned>(
    reader: &mut impl BufRead,
    total: &mut Sha256,
    expected: &[u8],
) -> io::Result<T> {
    let mut magic = vec![0u8; expected.len()];
    reader
        .read_exact(&mut magic)
        .map_err(|_| invalid("this isn't an FTLL bundle"))?;
    if magic != expected {
        return Err(invalid("this isn't an FTLL bundle"));
    }
    total.update(&magic);
    let mut line = Vec::new();
    reader.take(MAX_MANIFEST).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(invalid("the bundle is cut short: its manifest is incomplete"));
    }
    total.update(&line);
    let manifest: T = serde_json::from_slice(&line)
        .map_err(|error| invalid(format!("the bundle's manifest is damaged: {error}")))?;
    Ok(manifest)
}

pub(super) fn validate_entries(entries: &[Entry], allowed: impl Fn(&str) -> bool) -> io::Result<()> {
    if entries.len() > MAX_ENTRIES {
        return Err(invalid("the bundle lists too many entries"));
    }
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        if !allowed(&entry.path) || !seen.insert(entry.path.as_str()) {
            return Err(invalid(format!(
                "the bundle names a file it may not: {:?}",
                entry.path
            )));
        }
        let blob = entry.path.strip_prefix(&format!("{}/", crate::blobs::FOLDER));
        if blob.is_some_and(|name| name != entry.sha256)
            || entry.size > MAX_ENTRY
            || unhex(&entry.sha256).is_none_or(|digest| digest.len() != 32)
        {
            return Err(invalid(format!(
                "the bundle's manifest is damaged at {}",
                entry.path
            )));
        }
    }
    Ok(())
}

fn read_head(reader: &mut impl BufRead, total: &mut Sha256) -> io::Result<Manifest> {
    let manifest: Manifest = read_manifest(reader, total, MAGIC)?;
    if manifest.format > FORMAT {
        return Err(invalid(format!(
            "this bundle is format {}, from ftll {}; this ftll reads up to format {FORMAT}. Update ftll first",
            manifest.format, manifest.ftll
        )));
    }
    validate_entries(&manifest.entries, allowed)?;
    if manifest.entries.first().map(|entry| entry.path.as_str()) != Some(SECRETS)
        || !manifest.entries.iter().any(|entry| entry.path == DATABASE)
        || manifest.entries[0].size > MAX_SECRETS
    {
        return Err(invalid(
            "the bundle's manifest is damaged: it has no database or no secrets",
        ));
    }
    Ok(manifest)
}

pub(super) fn read_entry(
    reader: &mut impl Read,
    total: &mut Sha256,
    buffer: &mut [u8],
    entry: &Entry,
    file: &mut std::fs::File,
) -> io::Result<Option<Vec<u8>>> {
    let mut hash = Sha256::new();
    let mut left = entry.size;
    let mut kept = (entry.path == SECRETS).then(Vec::new);
    while left > 0 {
        let want = usize::try_from(left.min(buffer.len() as u64)).expect("a chunk fits");
        let read = reader.read(&mut buffer[..want])?;
        if read == 0 {
            return Err(invalid(format!(
                "the bundle is cut short: it ends inside {} (truncated)",
                entry.path
            )));
        }
        hash.update(&buffer[..read]);
        total.update(&buffer[..read]);
        match &mut kept {
            Some(kept) => kept.extend_from_slice(&buffer[..read]),
            None => file.write_all(&buffer[..read])?,
        }
        left -= read as u64;
    }
    if hex(&hash.finalize()) != entry.sha256 {
        return Err(invalid(format!(
            "the bundle is damaged: {} doesn't match its checksum. Nothing was imported",
            entry.path
        )));
    }
    Ok(kept)
}

pub(super) fn check_end(reader: &mut impl BufRead, total: Sha256) -> io::Result<()> {
    let mut end = Vec::new();
    reader.by_ref().take(80).read_until(b'\n', &mut end)?;
    let expected = format!("END {}\n", hex(&total.finalize()));
    if end.is_empty() || !end.starts_with(b"END ") || end.last() != Some(&b'\n') {
        return Err(invalid(
            "the bundle is cut short: its last line is missing (truncated)",
        ));
    }
    if end != expected.as_bytes() {
        return Err(invalid(
            "the bundle is damaged: it doesn't match its checksum. Nothing was imported",
        ));
    }
    if reader.read(&mut [0])? != 0 {
        return Err(invalid("the bundle is damaged: there is more after its end"));
    }
    Ok(())
}

/// Whether `dir` is absent or an empty folder.
fn vacant(dir: &Path) -> io::Result<bool> {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().is_none()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

/// Imports the bundle at `bundle` as the commander in `dir`, which must be absent or empty.
/// Blocking. `passphrase` is asked once the manifest is read. `at` is told each step (tests stop
/// the process there). Writes into a folder beside `dir` and renames it into place last.
pub fn import(
    bundle: &Path,
    dir: &Path,
    keys: KeyStore,
    passphrase: impl FnOnce(&Manifest) -> io::Result<Zeroizing<String>>,
    mut at: impl FnMut(Step),
) -> io::Result<Imported> {
    if !vacant(dir)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{} already holds a construct or other files; import only into a new folder (move that one aside first)",
                dir.display()
            ),
        ));
    }
    let parent = dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    std::fs::create_dir_all(&parent)?;
    let name = dir
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the construct's folder needs a name"))?
        .to_string_lossy()
        .into_owned();
    // What an import killed on the way left beside the target.
    let prefix = format!(".{name}.import-");
    if let Ok(read) = std::fs::read_dir(&parent) {
        for item in read.flatten() {
            if item.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_dir_all(item.path());
            }
        }
    }
    let staging = Staging(Some(parent.join(format!(
        "{prefix}{}-{}",
        std::process::id(),
        hex(&random::<4>()?)
    ))));
    private_folder(staging.path())?;

    let mut reader = BufReader::with_capacity(CHUNK, std::fs::File::open(bundle)?);
    let mut total = Sha256::new();
    let manifest = read_head(&mut reader, &mut total)?;
    let passphrase = passphrase(&manifest)?;
    let sealer = derive(&passphrase, &manifest.kdf)?;
    drop(passphrase);

    let mut buffer = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    let mut secrets: Option<Secrets> = None;
    for (n, entry) in manifest.entries.iter().enumerate() {
        let path = staging.path().join(&entry.path);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = std::fs::File::create(&path)?;
        let kept = read_entry(&mut reader, &mut total, &mut buffer, entry, &mut file)?;
        if let Some(sealed) = kept {
            let plain = Zeroizing::new(sealer.open(&aad(&manifest.log), &sealed).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the passphrase doesn't open this bundle's secrets",
                )
            })?);
            secrets =
                Some(serde_json::from_str(&plain).map_err(|_| invalid("the bundle's secrets are damaged"))?);
            drop(file);
            std::fs::remove_file(&path)?;
        } else {
            file.sync_all()?;
        }
        bytes += entry.size;
        at(Step::Entries(n + 1));
    }
    check_end(&mut reader, total)?;
    let secrets = secrets.ok_or_else(|| invalid("the bundle has no secrets"))?;

    // The identity, private to this user.
    for (path, bytes) in &secrets.files {
        if !matches!(path.as_str(), p if p == crate::auth::IROH_KEY || p == format!("{}/{}", crate::auth::TLS, ftll_link::tls::CERTIFICATE) || p == format!("{}/{}", crate::auth::TLS, ftll_link::tls::KEY))
        {
            return Err(invalid(format!(
                "the bundle's secrets name a file they may not: {path:?}"
            )));
        }
        let bytes = Zeroizing::new(unhex(bytes).ok_or_else(|| invalid("the bundle's secrets are damaged"))?);
        let target = staging.path().join(path);
        if let Some(folder) = target.parent()
            && folder != staging.path()
        {
            private_folder(folder).or_else(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(error)
                }
            })?;
        }
        ftll_link::tls::write_private(&target, &bytes)?;
    }

    // The FTLL Vault (K3): its key, private, beside the database that came as an entry. A bundle
    // with one but not the other is refused: half a vault opens nothing.
    let vault_folder = staging.path().join(VAULT);
    match (&secrets.vault, vault_folder.join(VAULT_DB).is_file()) {
        (Some(key), true) => {
            let entry = manifest
                .entries
                .iter()
                .find(|entry| entry.path == format!("{VAULT}/{VAULT_DB}"))
                .map(|entry| entry.sha256.as_str());
            if secrets.vault_sha256.is_none() || entry != secrets.vault_sha256.as_deref() {
                return Err(invalid(
                    "the bundle's vault database isn't the one its passphrase-sealed secrets name: it was replaced. Nothing was imported",
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&vault_folder, std::fs::Permissions::from_mode(0o700))?;
                std::fs::set_permissions(
                    vault_folder.join(VAULT_DB),
                    std::fs::Permissions::from_mode(0o600),
                )?;
            }
            ftll_link::tls::write_private(&vault_folder.join(VAULT_KEY), key.as_bytes())?;
        }
        (None, false) => {}
        _ => {
            return Err(invalid(
                "the bundle's vault is incomplete: its key and its database must come together",
            ));
        }
    }

    // The database is whole and is this commander's.
    {
        let conn = rusqlite::Connection::open(staging.path().join(DATABASE)).map_err(io::Error::other)?;
        let check: String = conn
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(io::Error::other)?;
        if check != "ok" {
            return Err(invalid(format!("the bundle's database is damaged: {check}")));
        }
        let log: String = conn
            .query_row("SELECT value FROM meta WHERE key = 'log'", [], |row| row.get(0))
            .map_err(|_| invalid("the bundle's database has no log id"))?;
        if log != manifest.log {
            return Err(invalid(
                "the bundle's database is another construct's than its manifest says",
            ));
        }
    }

    // The secrets key, where the imported commander will look for it.
    let log = LogId(manifest.log.clone());
    let keychain = match &secrets.key {
        Some(key) => {
            let chain = keys.at(staging.path());
            let account = key_account(&log);
            match chain.get(&account)? {
                Some(there) if there.trim() != key => {
                    return Err(io::Error::other(format!(
                        "{} already holds a different secrets key for this construct ({}); remove that construct's key \
                         first, or import on another machine",
                        chain.store().describe(),
                        log
                    )));
                }
                Some(_) => Some(chain.store()),
                None => Some(chain.set(&account, key)?),
            }
        }
        None => None,
    };
    drop(secrets);
    sync_dir(staging.path())?;
    at(Step::Staged);

    // Into place: the one step that makes it there.
    if dir.exists() {
        // Empty (checked above); `rename` onto an empty folder replaces it on Unix, not elsewhere.
        std::fs::remove_dir(dir)?;
    }
    std::fs::rename(staging.path(), dir).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "could not move the imported construct into {}: {error}",
                dir.display()
            ),
        )
    })?;
    staging.keep();
    sync_dir(&parent)?;
    Ok(Imported {
        log,
        entries: manifest.entries.len(),
        bytes,
        moved: manifest.moved,
        keychain,
    })
}
