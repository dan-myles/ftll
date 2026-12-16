//! Build hosts and device mirrors (F1): what this machine finds it has, as labels
//! (docs/FLEET.md §2). OS and arch come from the build; toolchains from asking each tool for its
//! version, each with a short deadline, off the async workers. Nothing here installs anything.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use ftll_protocol::fleet::Label;

/// How long one tool may take to say its version.
const PROBE: Duration = Duration::from_secs(5);
/// How often labels are looked for again while linked.
pub const REDETECT: Duration = Duration::from_secs(10 * 60);

/// The OS as labels say it: Rust's own names (`macos`, `linux`, `windows`).
fn os() -> &'static str {
    std::env::consts::OS
}

/// The arch as labels say it: `arm64` for Apple's and ARM's 64-bit, `x86_64` otherwise.
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    }
}

/// Runs `program args` and gives its stdout and stderr together, or `None` when it is missing,
/// fails, or takes longer than [`PROBE`]. A probe that overruns is killed.
fn probe(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let id = child.id();
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut text = String::new();
        if let Some(mut out) = stdout {
            let _ = out.read_to_string(&mut text);
        }
        if let Some(mut err) = stderr {
            let _ = err.read_to_string(&mut text);
        }
        let _ = tx.send(text);
    });
    match rx.recv_timeout(PROBE) {
        Ok(text) => child.wait().ok()?.success().then_some(text),
        Err(_) => {
            tracing::debug!(program, pid = id, "a label probe overran; stopping it");
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

/// `Xcode 16.4\nBuild version 16F6` → `16.4`.
fn xcode_version(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("Xcode "))
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// The first dotted number in `text`, up to `parts` parts: `v22.13.1` → `22` with one part.
fn version(text: &str, parts: usize) -> Option<String> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let number: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let joined = number
        .split('.')
        .filter(|p| !p.is_empty())
        .take(parts)
        .collect::<Vec<_>>()
        .join(".");
    (!joined.is_empty()).then_some(joined)
}

/// The Android SDK: `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, then the usual place.
fn android_home() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [
        std::env::var_os("ANDROID_HOME").map(PathBuf::from),
        std::env::var_os("ANDROID_SDK_ROOT").map(PathBuf::from),
        home.as_ref().map(|h| h.join("Library/Android/sdk")),
        home.as_ref().map(|h| h.join("Android/Sdk")),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("platforms").is_dir())
}

/// The newest `platforms/android-<n>` in an SDK.
fn android_api(sdk: &Path) -> Option<u32> {
    std::fs::read_dir(sdk.join("platforms"))
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.strip_prefix("android-")?.parse().ok())
        .max()
}

/// Publish only the model family. A hardware report also contains identifiers
/// that must never appear in a fleet label.
#[cfg(any(target_os = "macos", test))]
fn mac_family(report: &str) -> Option<String> {
    let report: serde_json::Value = serde_json::from_str(report).ok()?;
    let name = report["SPHardwareDataType"][0]["machine_name"].as_str()?;
    let family = name.split_whitespace().collect::<Vec<_>>().join("-");
    Label::parse(&format!("hardware={family}"))?.value
}

/// Everything this machine finds it has. Blocking: call it with `spawn_blocking`.
pub fn detect() -> Vec<Label> {
    let mut labels = vec![
        Label::detected("os", Some(os())),
        Label::detected("arch", Some(arch())),
    ];
    // An empty value is a label with no value.
    let mut add = |key: &str, value: Option<String>| {
        if let Some(value) = value {
            labels.push(Label::detected(
                key,
                Some(value.as_str()).filter(|v| !v.is_empty()),
            ));
        }
    };
    #[cfg(target_os = "macos")]
    add(
        "hardware",
        probe(
            "/usr/sbin/system_profiler",
            &[
                "SPHardwareDataType",
                "-detailLevel",
                "mini",
                "-timeout",
                "4",
                "-json",
            ],
        )
        .and_then(|report| mac_family(&report)),
    );
    // Xcode only when the developer directory is a full Xcode: Command Line Tools have no
    // simulators and no xcodebuild that works.
    if cfg!(target_os = "macos") && probe("xcode-select", &["-p"]).is_some_and(|dir| dir.contains(".app/")) {
        add(
            "xcode",
            probe("xcodebuild", &["-version"]).and_then(|t| xcode_version(&t)),
        );
    }
    if let Some(sdk) = android_home() {
        add("android-sdk", android_api(&sdk).map(|n| n.to_string()));
        if sdk.join("emulator").join("emulator").exists()
            || sdk.join("emulator").join("emulator.exe").exists()
        {
            add("android-emulator", Some(String::new()));
        }
    }
    // macOS's /usr/bin/java offers to install a JDK in a window when there is none: ask
    // java_home first, which only answers.
    if !cfg!(target_os = "macos") || probe("/usr/libexec/java_home", &[]).is_some() {
        add("java", probe("java", &["-version"]).and_then(|t| version(&t, 1)));
    }
    add("node", probe("node", &["--version"]).and_then(|t| version(&t, 1)));
    add(
        "rust",
        probe("rustc", &["--version"]).and_then(|t| version(&t, 2)),
    );
    add(
        "swift",
        probe("swift", &["--version"]).and_then(|t| version(&t, 2)),
    );
    add(
        "simlock",
        probe("simlock", &["--version"]).and_then(|t| version(&t, 3)),
    );
    // Baku (B1, docs/FLEET.md §9.2)
    if let Some(ba) = crate::baku::program() {
        add(
            "baku",
            probe(&ba.to_string_lossy(), &["--version"]).and_then(|t| crate::baku::version(&t)),
        );
    }
    if crate::baku::has_gpu() {
        add("gpu", Some(String::new()));
    }
    if cfg!(windows) {
        let vswhere = r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe";
        add(
            "msvc",
            probe(vswhere, &["-latest", "-property", "catalog_productLineVersion"])
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty()),
        );
    }
    labels.sort_by(|a, b| a.key.cmp(&b.key));
    labels
}

/// The last detection and when it ran, shared by every link this process makes.
static CACHE: Mutex<Option<(Instant, Vec<Label>)>> = Mutex::new(None);

/// The labels last detected, without waiting: empty before the first detection ends.
pub fn cached() -> Vec<Label> {
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|(_, labels)| labels.clone())
        .unwrap_or_default()
}

/// The labels, detected again when the last detection is older than `max_age`.
pub async fn fresh(max_age: Duration) -> Vec<Label> {
    let current = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|(at, _)| at.elapsed() < max_age)
        .map(|(_, labels)| labels.clone());
    if let Some(labels) = current {
        return labels;
    }
    let labels = tokio::task::spawn_blocking(detect).await.unwrap_or_default();
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), labels.clone()));
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_the_way_each_tool_prints_them() {
        assert_eq!(
            xcode_version("Xcode 16.4\nBuild version 16F6\n").as_deref(),
            Some("16.4")
        );
        assert_eq!(xcode_version("xcode-select: error").as_deref(), None);
        assert_eq!(version("v22.13.1\n", 1).as_deref(), Some("22"));
        assert_eq!(
            version("rustc 1.92.0 (abc 2026-01-01)", 2).as_deref(),
            Some("1.92")
        );
        assert_eq!(
            version("openjdk version \"21.0.4\" 2024-07-16", 1).as_deref(),
            Some("21")
        );
        assert_eq!(version("0.11.0\n", 3).as_deref(), Some("0.11.0"));
    }

    #[test]
    fn the_hardware_label_only_names_the_model_family() {
        let report = r#"{"SPHardwareDataType":[{"machine_name":"Mac Studio","serial_number":"private"}]}"#;
        assert_eq!(mac_family(report).as_deref(), Some("Mac-Studio"));
        assert_eq!(
            mac_family(r#"{"SPHardwareDataType":[{"serial_number":"private"}]}"#),
            None
        );
        assert_eq!(
            mac_family(r#"{"SPHardwareDataType":[{"machine_name":"bad,tag"}]}"#),
            None
        );
    }

    #[test]
    fn the_newest_android_platform_is_the_sdk_level() {
        let dir = tempfile::tempdir().unwrap();
        for p in ["android-34", "android-35", "android-TiramisuPrivacySandbox"] {
            std::fs::create_dir_all(dir.path().join("platforms").join(p)).unwrap();
        }
        assert_eq!(android_api(dir.path()), Some(35));
    }

    #[test]
    fn detection_always_names_the_os_and_arch() {
        let labels = detect();
        assert!(labels.iter().any(|l| l.key == "os"));
        assert!(labels.iter().any(|l| l.key == "arch"));
    }
}
