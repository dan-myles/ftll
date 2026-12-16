//! Self-update (U6): the app takes its commander's bundle. The app compares the build of the `ftll`
//! inside its own bundle with the commander's; when they differ, "Restart to update" fetches the
//! commander's bundle (`update.app`, a zip in its blob store), and this unpacks it beside the
//! running one, checks its `ftll` is the commander's build, keeps the old bundle as
//! `<name>.app.prev`, puts the new one in its place and opens it. macOS only: elsewhere the app
//! isn't a bundle. A version refusal takes a separate path through the signed GitHub release
//! because the app cannot ask the Construct for its bundle until both speak the same protocol.

use std::path::{Path, PathBuf};

/// The app bundle this process runs from, if it runs from one.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    exe.ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_owned)
}

/// The build of the `ftll` in the app's bundle: the first 12 hex of its SHA-256. Blocking.
pub fn bundled_build() -> Option<String> {
    let ftll = bundle()?.join("Contents/MacOS/ftll");
    let digest = ftll_link::build::file_digest(&ftll).ok()?;
    Some(digest[..12].to_owned())
}

/// Puts the bundle zipped in `zip` in place of the running one, if its `ftll` is build `build`
/// (a full digest), and opens it. Blocking. The caller quits once this returns.
pub fn install(zip: &[u8], build: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("only the macOS app updates itself".into());
    }
    let bundle = bundle().ok_or("this app doesn't run from an app bundle")?;
    let parent = bundle.parent().ok_or("the app has no folder")?;
    let name = bundle.file_name().ok_or("the app has no name")?.to_owned();
    let stage = parent.join(format!(".ftll-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    let cleanup = |stage: &Path| {
        let _ = std::fs::remove_dir_all(stage);
    };
    let archive = stage.join("app.zip");
    std::fs::write(&archive, zip).map_err(|e| {
        cleanup(&stage);
        format!("{}: {e}", archive.display())
    })?;
    let unpacked = std::process::Command::new("ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&stage)
        .status()
        .map_err(|e| format!("ditto: {e}"))?;
    if !unpacked.success() {
        cleanup(&stage);
        return Err("the construct's app didn't unpack".into());
    }
    // The zip holds the bundle under the commander's name for it; take whichever `.app` it is.
    let new = std::fs::read_dir(&stage)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or("the construct's zip holds no app")?;
    let inside =
        ftll_link::build::file_digest(&new.join("Contents/MacOS/ftll")).map_err(|e| e.to_string())?;
    if inside != build {
        cleanup(&stage);
        return Err("the construct's app isn't the build it named".into());
    }
    let mut prev_name = name.clone();
    prev_name.push(".prev");
    let prev = parent.join(prev_name);
    let _ = std::fs::remove_dir_all(&prev);
    std::fs::rename(&bundle, &prev).map_err(|e| {
        cleanup(&stage);
        format!("keeping the old app: {e}")
    })?;
    if let Err(error) = std::fs::rename(&new, &bundle) {
        // Put the old one back: the app is never left missing.
        let _ = std::fs::rename(&prev, &bundle);
        cleanup(&stage);
        return Err(format!("putting the new app in place: {error}"));
    }
    cleanup(&stage);
    std::process::Command::new("open")
        .arg("-n")
        .arg(&bundle)
        .spawn()
        .map_err(|e| format!("opening the new app: {e}"))?;
    Ok(())
}

/// The handshake supplies a version, never an asset URL or a key. Build metadata
/// alone does not make a release newer.
pub(crate) fn offered(refusal: &ftll_protocol::link::Refusal) -> Option<String> {
    if refusal.code != ftll_protocol::link::RefusalCode::Version {
        return None;
    }
    let version = ftll_release::version_of(refusal.software.as_deref()?)?;
    newer(&version).then(|| version.to_string())
}

fn newer(version: &ftll_release::Version) -> bool {
    let current = ftll_release::Version::parse(ftll_link::build::version()).expect("workspace version");
    version.cmp_precedence(&current).is_gt()
}

/// Runs on an update thread. Keep the stage beside the app so the final rename
/// is on one volume. No pairing, preferences or role files take part in the swap.
pub(crate) fn install_release(version: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Only the macOS app updates itself.".into());
    }
    static UPDATING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = UPDATING
        .try_lock()
        .map_err(|_| "Another window is updating FTLL.")?;
    let at = bundle().ok_or("This app isn't running from a bundle.")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(replace(&ftll_release::Source::github(), version, &at, |app| {
        let status = std::process::Command::new("open")
            .arg("-n")
            .arg(app)
            .status()
            .map_err(|e| e.to_string())?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| "macOS couldn't open the new app.".into())
    }))
}

async fn replace(
    source: &ftll_release::Source,
    version: &str,
    at: &Path,
    open: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    use ftll_release::install::{self, Swap, Target};
    let wanted = ftll_release::Version::parse(version).map_err(|e| e.to_string())?;
    if !newer(&wanted) {
        return Err("This app already runs that version or a newer one.".into());
    }
    let tag = ftll_release::tag_of(&wanted);
    let release = source.release(&tag).await.map_err(|e| e.to_string())?;
    if release.tag != tag {
        return Err(format!("GitHub didn't return {tag}."));
    }
    let parent = at.parent().ok_or("The app has no parent folder.")?.to_owned();
    let stage = tokio::task::spawn_blocking(move || {
        tempfile::Builder::new()
            .prefix(".ftll-update-")
            .tempdir_in(parent)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let target = Target::Bundle(at.to_owned());
    let new = install::stage(source, &release, &target, stage.path())
        .await
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let _stage = stage;
        let swap = Swap::put(&target, &new).map_err(|e| e.to_string())?;
        if let Err(error) = open(swap.at()) {
            swap.undo()
                .map_err(|e| format!("{error} Couldn't restore the previous app. {e}"))?;
            return Err(error);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::link::{Refusal, RefusalCode};

    #[test]
    fn only_a_newer_version_refusal_offers_an_update() {
        let mut refusal = Refusal::new(RefusalCode::Version, "version mismatch");
        for version in ["bad", "0.0.0", ftll_link::build::version()] {
            refusal.software = Some(format!("ftll {version} (build 0123456789ab)"));
            assert_eq!(offered(&refusal), None);
        }
        refusal.code = RefusalCode::Auth;
        refusal.software = Some(format!("ftll {}", ftll_release::fake::newer_versions().0));
        assert_eq!(offered(&refusal), None);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_refused_client_installs_only_its_constructs_signed_release() {
        use crate::{Client, ClientConfig, Update};
        use ftll_link::{Authenticator, Link, LinkConfig, transport::tcp::TcpListener};
        use ftll_protocol::link::{Hello, Role};
        use ftll_release::{
            APP_ASSET, Source,
            fake::{FakeGithub, newer_versions},
            sign::Keys,
        };
        use std::{fs, os::unix::fs::PermissionsExt, process::Command, time::Duration};

        struct Newer(String);
        impl Authenticator for Newer {
            type Identity = ();
            async fn admit(&self, _: &Hello) -> Result<(), Refusal> {
                let mut refusal = Refusal::new(RefusalCode::Version, "different protocol");
                refusal.software = Some(format!("ftll {} (build 0123456789ab)", self.0));
                Err(refusal)
            }
        }
        let (wanted, latest) = newer_versions();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
        let client = Client::start(
            ClientConfig {
                addr: listener.local_addr().unwrap(),
                name: "old app".into(),
                launch: None,
                auth: None,
                remote: None,
                handshake_timeout: Duration::from_secs(60),
            },
            move |event| {
                let _ = send.send(event);
            },
        )
        .unwrap();
        let version = tokio::time::timeout(Duration::from_secs(60), async {
            let stream = listener.accept().await.unwrap();
            let result = Link::accept(
                stream,
                LinkConfig::new(Role::Commander, "studio"),
                &Newer(wanted.clone()),
            )
            .await;
            assert!(matches!(result, Err(ftll_link::LinkError::Refused(_))));
            loop {
                if let Update::AppUpgrade(version) = events.recv().await.unwrap() {
                    break version.unwrap();
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(version, wanted);
        drop(client);
        drop(listener);

        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let app = dir.join("Viewer.app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("old"), "previous build").unwrap();
        let bundle = dir.join("FTLL.app/Contents/MacOS");
        fs::create_dir_all(&bundle).unwrap();
        let cli = bundle.join("ftll");
        fs::write(&cli, format!("#!/bin/sh\necho 'ftll {wanted}'\n")).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        let status = Command::new("ditto")
            .current_dir(dir)
            .args(["-c", "-k", "--keepParent", "FTLL.app", "app.zip"])
            .status()
            .unwrap();
        assert!(status.success());
        let archive = fs::read(dir.join("app.zip")).unwrap();
        let github = FakeGithub::start().await;
        let keys = Keys::generate();
        let source = Source::with_key(&github.api(), &keys.public());
        let tag = format!("v{wanted}");
        let publish = || github.publish(&keys, &tag, "", vec![(APP_ASSET.into(), archive.clone())]);
        publish();
        github.publish(&keys, &format!("v{latest}"), "", vec![]);
        github.tamper(&tag, ftll_release::SIGNATURE, b"invalid".to_vec());
        assert!(
            replace(&source, &version, &app, |_| panic!("unsigned app opened"))
                .await
                .is_err()
        );
        publish();
        github.tamper(&tag, APP_ASSET, b"changed".to_vec());
        assert!(
            replace(&source, &version, &app, |_| panic!("tampered app opened"))
                .await
                .is_err()
        );
        assert!(app.join("old").exists());
        publish();
        assert!(
            replace(&source, &version, &app, |_| Err("launch failed".into()))
                .await
                .is_err()
        );
        assert!(app.join("old").exists());
        let expected = app.clone();
        replace(&source, &version, &app, move |new| {
            assert_eq!(new, expected);
            assert!(new.join("Contents/MacOS/ftll").is_file());
            Ok(())
        })
        .await
        .unwrap();
        assert!(dir.join("Viewer.app.prev/old").exists());
        assert_eq!(github.listed(), 0, "only the exact tag is fetched");
    }
}
