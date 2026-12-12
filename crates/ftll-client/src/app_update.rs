//! Self-update (U6): the app takes its commander's bundle. The app compares the build of the `ftll`
//! inside its own bundle with the commander's; when they differ, "Restart to update" fetches the
//! commander's bundle (`update.app`, a zip in its blob store), and this unpacks it beside the
//! running one, checks its `ftll` is the commander's build, keeps the old bundle as
//! `<name>.app.prev`, puts the new one in its place and opens it. macOS only: elsewhere the app
//! isn't a bundle.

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
        return Err("the commander's app didn't unpack".into());
    }
    // The zip holds the bundle under the commander's name for it; take whichever `.app` it is.
    let new = std::fs::read_dir(&stage)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or("the commander's zip holds no app")?;
    let inside =
        ftll_link::build::file_digest(&new.join("Contents/MacOS/ftll")).map_err(|e| e.to_string())?;
    if inside != build {
        cleanup(&stage);
        return Err("the commander's app isn't the build it named".into());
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
