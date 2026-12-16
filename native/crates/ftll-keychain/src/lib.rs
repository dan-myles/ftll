//! Where a device keeps the secrets it was given: the token a commander knows it by.
//!
//! - **macOS**: the login Keychain, through the Security framework.
//! - **Linux** with a Secret Service (GNOME Keyring, KWallet) and `secret-tool` installed: there,
//!   with the secret passed on stdin, never on a command line.
//! - **Anywhere else**, or when the above fail: a file in the caller's folder that only this
//!   user can read (mode 0600, in a 0700 folder).
//!
//! `FTLL_KEYCHAIN=file` forces the file store: for tests, which must never touch a person's real
//! keychain, and for headless servers with no keychain to unlock.
//!
//! Every call blocks (a keychain may ask the OS, or run `secret-tool`); call from a blocking
//! thread in async code.

use std::io;
use std::path::{Path, PathBuf};

/// The service every FTLL secret is filed under.
pub const SERVICE: &str = "dev.ftll";
/// Set to `file` to use only the file store.
pub const ENV: &str = "FTLL_KEYCHAIN";
/// Under the fallback folder.
pub const FOLDER: &str = "keychain";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    MacKeychain,
    SecretService,
    File,
}

impl Store {
    /// For messages: "the macOS Keychain".
    pub fn describe(self) -> &'static str {
        match self {
            Store::MacKeychain => "the macOS Keychain",
            Store::SecretService => "the Secret Service keyring",
            Store::File => "a file only you can read",
        }
    }
}

/// A keychain, with a file store under `dir` beside it.
#[derive(Debug, Clone)]
pub struct Keychain {
    store: Store,
    dir: PathBuf,
}

impl Keychain {
    /// The best store on this machine, falling back to files in `dir/keychain`.
    pub fn open(dir: &Path) -> Self {
        let forced = std::env::var(ENV).is_ok_and(|value| value == "file");
        Self {
            store: if forced { Store::File } else { native() },
            dir: dir.join(FOLDER),
        }
    }

    /// Only the file store, in `dir/keychain`.
    pub fn file(dir: &Path) -> Self {
        Self {
            store: Store::File,
            dir: dir.join(FOLDER),
        }
    }

    /// Where secrets go first.
    pub fn store(&self) -> Store {
        self.store
    }

    /// Stores `secret` for `account`, replacing any earlier one. Returns where it went: the
    /// native store, or the file store if the native one failed.
    pub fn set(&self, account: &str, secret: &str) -> io::Result<Store> {
        if self.store != Store::File {
            match native_set(self.store, account, secret) {
                Ok(()) => {
                    // An older copy in the file store would shadow nothing but is still a secret
                    // lying around.
                    let _ = std::fs::remove_file(self.path(account));
                    return Ok(self.store);
                }
                Err(error) => tracing::warn!(
                    %error,
                    store = self.store.describe(),
                    "could not store a secret in the keychain; using a private file instead"
                ),
            }
        }
        self.file_set(account, secret)?;
        Ok(Store::File)
    }

    /// The secret for `account`, from the native store or else the file store.
    pub fn get(&self, account: &str) -> io::Result<Option<String>> {
        if self.store != Store::File {
            match native_get(self.store, account) {
                Ok(Some(secret)) => return Ok(Some(secret)),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, store = self.store.describe(), "could not read the keychain")
                }
            }
        }
        match std::fs::read_to_string(self.path(account)) {
            Ok(secret) => Ok(Some(secret.trim().to_owned())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Stores `secret` only where [`Self::store`] says, never falling back to the file store: an
    /// error if that store fails.
    pub fn set_strict(&self, account: &str, secret: &str) -> io::Result<()> {
        match self.store {
            Store::File => self.file_set(account, secret),
            store => native_set(store, account, secret),
        }
    }

    /// Reads `account` only from [`Self::store`]: an error if that store fails, never a look in
    /// the file store instead.
    pub fn get_strict(&self, account: &str) -> io::Result<Option<String>> {
        match self.store {
            Store::File => match std::fs::read_to_string(self.path(account)) {
                Ok(secret) => Ok(Some(secret.trim().to_owned())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            },
            store => native_get(store, account),
        }
    }

    /// Forgets `account`'s secret everywhere. Forgetting one that isn't there is fine.
    pub fn delete(&self, account: &str) -> io::Result<()> {
        if self.store != Store::File {
            native_delete(self.store, account)?;
        }
        match std::fs::remove_file(self.path(account)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    // Roles (O2)
    /// Every FTLL item this keychain holds: the native store's accounts under [`SERVICE`], and
    /// the file store's items (by file name, which keeps an account's safe characters).
    pub fn accounts(&self) -> io::Result<Vec<String>> {
        let mut accounts = if self.store == Store::File {
            Vec::new()
        } else {
            native_accounts(self.store)?
        };
        match std::fs::read_dir(&self.dir) {
            Ok(entries) => {
                for entry in entries {
                    let name = entry?.file_name().to_string_lossy().into_owned();
                    if let Some(account) = name.strip_suffix(".secret") {
                        accounts.push(account.to_owned());
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        accounts.sort();
        accounts.dedup();
        Ok(accounts)
    }

    /// Forgets every FTLL item: each native account under [`SERVICE`], and the file store's
    /// folder. Returns how many items there were.
    pub fn forget_all(&self) -> io::Result<usize> {
        let accounts = self.accounts()?;
        if self.store != Store::File {
            for account in native_accounts(self.store)? {
                native_delete(self.store, &account)?;
            }
        }
        match std::fs::remove_dir_all(&self.dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(accounts.len())
    }

    /// The file for `account`: its name with anything but `[A-Za-z0-9._-]` replaced.
    fn path(&self, account: &str) -> PathBuf {
        let name: String = account
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.dir.join(format!("{name}.secret"))
    }

    fn file_set(&self, account: &str, secret: &str) -> io::Result<()> {
        use std::io::Write;
        create_private_dir(&self.dir)?;
        let path = self.path(account);
        let temporary = path.with_extension("tmp");
        let _ = std::fs::remove_file(&temporary);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(secret.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, &path)
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn native() -> Store {
    Store::MacKeychain
}

#[cfg(target_os = "linux")]
fn native() -> Store {
    let session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some();
    let tool = std::process::Command::new("secret-tool")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok();
    if session && tool {
        Store::SecretService
    } else {
        Store::File
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn native() -> Store {
    Store::File
}

#[cfg(target_os = "macos")]
mod mac {
    use std::io;

    use security_framework::passwords;

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    pub fn set(account: &str, secret: &str) -> io::Result<()> {
        passwords::set_generic_password(super::SERVICE, account, secret.as_bytes()).map_err(io::Error::other)
    }

    pub fn get(account: &str) -> io::Result<Option<String>> {
        match passwords::get_generic_password(super::SERVICE, account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| io::Error::other("the keychain item is not text")),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    pub fn delete(account: &str) -> io::Result<()> {
        match passwords::delete_generic_password(super::SERVICE, account) {
            Err(error) if error.code() != NOT_FOUND => Err(io::Error::other(error)),
            _ => Ok(()),
        }
    }

    /// Roles (O2): the accounts of every generic password filed under FTLL's service.
    pub fn accounts() -> io::Result<Vec<String>> {
        use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
        let found = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(super::SERVICE)
            .load_attributes(true)
            .limit(Limit::All)
            .search();
        match found {
            Ok(results) => Ok(results
                .iter()
                .filter_map(|result| result.simplify_dict()?.get("acct").cloned())
                .collect()),
            Err(error) if error.code() == NOT_FOUND => Ok(Vec::new()),
            Err(error) => Err(io::Error::other(error)),
        }
    }
}

#[cfg(target_os = "linux")]
mod secret_tool {
    use std::io::{self, Write};
    use std::process::{Command, Stdio};

    fn attributes(account: &str) -> [&str; 4] {
        ["service", super::SERVICE, "account", account]
    }

    pub fn set(account: &str, secret: &str) -> io::Result<()> {
        let mut child = Command::new("secret-tool")
            .args(["store", "--label", "FTLL device token"])
            .args(attributes(account))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin"))?
            .write_all(secret.as_bytes())?;
        let output = child.wait_with_output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "secret-tool store failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )))
        }
    }

    pub fn get(account: &str) -> io::Result<Option<String>> {
        let output = Command::new("secret-tool")
            .arg("lookup")
            .args(attributes(account))
            .stdin(Stdio::null())
            .output()?;
        // `lookup` exits 1 with no output when nothing matches.
        let secret = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((output.status.success() && !secret.is_empty()).then_some(secret))
    }

    pub fn delete(account: &str) -> io::Result<()> {
        Command::new("secret-tool")
            .arg("clear")
            .args(attributes(account))
            .stdin(Stdio::null())
            .status()?;
        Ok(())
    }

    /// Roles (O2): the accounts of every item filed under FTLL's service. `search` prints each
    /// item's attributes (and its secret, which is read past and dropped).
    pub fn accounts() -> io::Result<Vec<String>> {
        let output = Command::new("secret-tool")
            .args(["search", "--all", "service", super::SERVICE])
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        Ok(text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("attribute.account = "))
            .map(str::to_owned)
            .collect())
    }
}

#[allow(
    unused_variables,
    reason = "on a platform with neither keychain the arguments go unused"
)]
fn native_set(store: Store, account: &str, secret: &str) -> io::Result<()> {
    match store {
        #[cfg(target_os = "macos")]
        Store::MacKeychain => mac::set(account, secret),
        #[cfg(target_os = "linux")]
        Store::SecretService => secret_tool::set(account, secret),
        _ => Err(io::Error::other("no native keychain here")),
    }
}

#[allow(
    unused_variables,
    reason = "on a platform with neither keychain the arguments go unused"
)]
fn native_get(store: Store, account: &str) -> io::Result<Option<String>> {
    match store {
        #[cfg(target_os = "macos")]
        Store::MacKeychain => mac::get(account),
        #[cfg(target_os = "linux")]
        Store::SecretService => secret_tool::get(account),
        _ => Ok(None),
    }
}

fn native_accounts(store: Store) -> io::Result<Vec<String>> {
    match store {
        #[cfg(target_os = "macos")]
        Store::MacKeychain => mac::accounts(),
        #[cfg(target_os = "linux")]
        Store::SecretService => secret_tool::accounts(),
        _ => Ok(Vec::new()),
    }
}

#[allow(
    unused_variables,
    reason = "on a platform with neither keychain the arguments go unused"
)]
fn native_delete(store: Store, account: &str) -> io::Result<()> {
    match store {
        #[cfg(target_os = "macos")]
        Store::MacKeychain => mac::delete(account),
        #[cfg(target_os = "linux")]
        Store::SecretService => secret_tool::delete(account),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O2: the file store lists what it holds, and forgetting all of it leaves no folder.
    #[test]
    fn the_file_store_lists_and_forgets_everything() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = Keychain::file(dir.path());
        assert!(keychain.accounts().unwrap().is_empty());
        keychain.set("a.client.laptop", "one").unwrap();
        keychain.set("b.client.laptop.iroh", "two").unwrap();
        assert_eq!(
            keychain.accounts().unwrap(),
            ["a.client.laptop", "b.client.laptop.iroh"]
        );
        assert_eq!(keychain.forget_all().unwrap(), 2);
        assert!(!dir.path().join(FOLDER).exists());
        assert_eq!(keychain.forget_all().unwrap(), 0, "again is fine");
    }

    #[test]
    fn the_file_store_keeps_secrets_private_and_forgets_them() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = Keychain::file(dir.path());
        assert_eq!(keychain.get("commander:abc").unwrap(), None);
        assert_eq!(keychain.set("commander:abc", "s3cret").unwrap(), Store::File);
        assert_eq!(keychain.get("commander:abc").unwrap().as_deref(), Some("s3cret"));
        keychain.set("commander:abc", "newer").unwrap();
        assert_eq!(keychain.get("commander:abc").unwrap().as_deref(), Some("newer"));
        // Accounts can't climb out of the folder.
        keychain.set("../../escape", "x").unwrap();
        assert!(dir.path().join(FOLDER).join(".._.._escape.secret").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = std::fs::metadata(keychain.path("commander:abc")).unwrap();
            assert_eq!(file.permissions().mode() & 0o777, 0o600);
            let folder = std::fs::metadata(dir.path().join(FOLDER)).unwrap();
            assert_eq!(folder.permissions().mode() & 0o777, 0o700);
        }
        keychain.delete("commander:abc").unwrap();
        keychain.delete("commander:abc").unwrap();
        assert_eq!(keychain.get("commander:abc").unwrap(), None);
    }
}
