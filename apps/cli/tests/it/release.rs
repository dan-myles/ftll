//! Auto-updates (U7): `ftll update` against a stand-in GitHub serving releases signed with a
//! throwaway key. The releases hold real builds of this binary with another version stamped in.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ftll_release::fake::FakeGithub;
use ftll_release::sign::Keys;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const STAMP: &[u8] = b"FTLL-VERSION-STAMP:";

/// A copy of this build at `to` that says it is `version` (unstamped when `None`), signed again on
/// macOS so it still runs.
pub fn build(to: &Path, version: Option<&str>) {
    let mut bytes = std::fs::read(FTLL).unwrap();
    if let Some(version) = version {
        let at = bytes
            .windows(STAMP.len())
            .position(|w| w == STAMP)
            .expect("the binary carries its version stamp")
            + STAMP.len();
        bytes[at..at + version.len()].copy_from_slice(version.as_bytes());
    }
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, bytes).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
    if cfg!(target_os = "macos") && version.is_some() {
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(to)
            .output()
            .unwrap();
        assert!(
            signed.status.success(),
            "{}",
            String::from_utf8_lossy(&signed.stderr)
        );
    }
}

/// The release assets for `version`: this machine's tarball, and on macOS the app zip.
pub fn assets(dir: &Path, version: &str) -> Vec<(String, Vec<u8>)> {
    let folder = dir.join(format!("assets-{version}"));
    build(&folder.join("ftll"), Some(version));
    let tarball = folder.join("ftll.tar.gz");
    // Fastest compression: the debug build is large, and the test is about the bytes, not the size.
    let packed = Command::new("sh")
        .arg("-c")
        .arg(r#"tar -cf - -C "$1" ftll | gzip -1 > "$2""#)
        .arg("sh")
        .arg(&folder)
        .arg(&tarball)
        .status()
        .unwrap();
    assert!(packed.success());
    let mut assets = vec![(
        ftll_release::binary_asset().expect("a released platform"),
        std::fs::read(&tarball).unwrap(),
    )];
    if cfg!(target_os = "macos") {
        let app = folder.join("FTLL.app");
        build(&app.join("Contents/MacOS/ftll"), Some(version));
        let zip = folder.join("app.zip");
        let zipped = Command::new("ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(&app)
            .arg(&zip)
            .status()
            .unwrap();
        assert!(zipped.success());
        assets.push((ftll_release::APP_ASSET.into(), std::fs::read(&zip).unwrap()));
    }
    assets
}

fn update(ftll: &Path, github: &FakeGithub, keys: &Keys, args: &[&str]) -> Output {
    Command::new(ftll)
        .arg("update")
        .args(args)
        .env(ftll_release::SOURCE_ENV, github.api())
        .env(ftll_release::KEY_ENV, keys.public())
        .output()
        .unwrap()
}

fn says(ftll: &Path) -> String {
    let out = Command::new(ftll).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ftll_update_takes_only_signed_releases_from_its_channel() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let github = FakeGithub::start().await;
    let keys = Keys::generate();
    let current = ftll_link::build::VERSION;
    let next = "0.1.1";
    let nightly = "0.2.0-nightly.202612150300.gabcdef0";
    assert!(
        ftll_release::Version::parse(next).unwrap() > ftll_release::Version::parse(current).unwrap(),
        "bump the test's versions past the workspace's {current}"
    );
    let ftll: PathBuf = root.join("bin/ftll");
    build(&ftll, None);

    // A release whose asset was swapped after signing, and one signed by another key: refused,
    // and this ftll is untouched.
    let released = assets(&root, next);
    github.publish(&keys, &format!("v{next}"), "Fixes.", released.clone());
    let tarball = ftll_release::binary_asset().unwrap();
    github.tamper(&format!("v{next}"), &tarball, b"not ftll".to_vec());
    let refused = update(&ftll, &github, &keys, &["--self"]);
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("isn't the file that was signed"),
        "{}",
        text(&refused)
    );
    let forged = update(&ftll, &github, &Keys::generate(), &["--self"]);
    assert!(
        text(&forged).contains("signature doesn't verify"),
        "{}",
        text(&forged)
    );
    assert_eq!(says(&ftll), format!("ftll {current}"));
    assert!(!ftll.with_file_name("ftll.prev").exists());

    // The real one: --check only says so; then it's installed, the old build kept.
    github.publish(&keys, &format!("v{next}"), "Fixes.", released);
    github.publish(&keys, &format!("v{nightly}"), "Nightly.", assets(&root, nightly));
    let check = update(&ftll, &github, &keys, &["--check"]);
    assert!(
        text(&check).contains(&format!("ftll {next} is out on stable")),
        "{}",
        text(&check)
    );
    assert_eq!(says(&ftll), format!("ftll {current}"));
    let updated = update(&ftll, &github, &keys, &["--self"]);
    assert!(updated.status.success(), "{}", text(&updated));
    assert_eq!(says(&ftll), format!("ftll {next}"));
    assert_eq!(says(&ftll.with_file_name("ftll.prev")), format!("ftll {current}"));
    let again = update(&ftll, &github, &keys, &["--self"]);
    assert!(text(&again).contains("up to date on stable"), "{}", text(&again));

    // Nightly takes the nightly.
    let nightly_update = update(&ftll, &github, &keys, &["--self", "--channel", "nightly"]);
    assert!(nightly_update.status.success(), "{}", text(&nightly_update));
    assert_eq!(says(&ftll), format!("ftll {nightly}"));

    // In FTLL.app the whole app is replaced.
    if cfg!(target_os = "macos") {
        let app = root.join("Applications/FTLL.app");
        let inside = app.join("Contents/MacOS/ftll");
        build(&inside, None);
        std::fs::write(app.join("Contents/Info.plist"), "old").unwrap();
        let updated = update(&inside, &github, &keys, &["--self"]);
        assert!(updated.status.success(), "{}", text(&updated));
        assert_eq!(says(&inside), format!("ftll {next}"));
        assert!(
            !app.join("Contents/Info.plist").exists(),
            "the app was replaced whole"
        );
        assert_eq!(
            says(&root.join("Applications/FTLL.app.prev/Contents/MacOS/ftll")),
            format!("ftll {current}")
        );
        let leftovers: Vec<_> = std::fs::read_dir(root.join("Applications"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(leftovers.len(), 2, "only the app and its .prev: {leftovers:?}");
    }
}
