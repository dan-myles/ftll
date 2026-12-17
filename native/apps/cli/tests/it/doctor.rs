//! Run both the CLI and the satellite's child doctor against one disposable installation.
//! A private HOME alone still leaves the system bundle and the user's launchd domain visible.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use ftll_testkit::fleet::KEYCHAIN;

const LABEL: &str = "dev.ftll.test-doctor-none";
#[cfg(target_os = "macos")]
pub const NIGHTLY: &str = "0.3.0-nightly.202612170945.g4394b70";
const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

pub struct Installation {
    home: PathBuf,
}

impl Installation {
    pub fn new(root: &Path) -> Self {
        let home = root.join("doctor-home");
        std::fs::create_dir_all(&home).unwrap();
        #[cfg(target_os = "macos")]
        {
            bundle(&home);
            script(
                &home.join("launchctl"),
                r#"echo "${2##*/}" >> "$HOME/services"
exit 1"#,
            );
            // Fail before the real tools could inspect any other installation.
            script(
                &home.join("codesign"),
                r#"echo "$3" >> "$HOME/apps"
[ "$3" = "$HOME/Fixture.app" ] || exit 1
exec /usr/bin/codesign "$@""#,
            );
            script(
                &home.join("plutil"),
                r#"echo "$6" >> "$HOME/plists"
[ "$6" = "$HOME/Fixture.app/Contents/Info.plist" ] || exit 1
exec /usr/bin/plutil "$@""#,
            );
        }
        #[cfg(target_os = "linux")]
        script(
            &home.join("systemctl"),
            r#"echo "${3%.service}" >> "$HOME/services"
echo LoadState=not-found"#,
        );
        Self { home }
    }

    pub fn env(&self) -> Vec<(OsString, OsString)> {
        let home = &self.home;
        vec![
            ("HOME".into(), home.into()),
            ("FTLL_DATA_DIR".into(), home.join("data").into()),
            ("FTLL_PORT".into(), "0".into()),
            (KEYCHAIN.0.into(), KEYCHAIN.1.into()),
            ("FTLL_DOCTOR_LABEL".into(), LABEL.into()),
            #[cfg(target_os = "macos")]
            ("FTLL_DOCTOR_APP".into(), home.join("Fixture.app").into()),
            (
                "PATH".into(),
                format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", home.display()).into(),
            ),
        ]
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(FTLL);
        command.env_clear().envs(self.env()).arg("doctor");
        command
    }

    /// Every invocation must have reached the probes, and only for our installation.
    pub fn check(&self) {
        let only = |file: &str, expected: &str| {
            let log = self.home.join(file);
            let calls = std::fs::read_to_string(&log).unwrap();
            assert!(
                !calls.is_empty() && calls.lines().all(|s| s == expected),
                "{file}: {calls}"
            );
            std::fs::remove_file(log).unwrap();
        };
        only("services", LABEL);
        #[cfg(target_os = "macos")]
        {
            let app = self.home.join("Fixture.app");
            only("apps", app.to_str().unwrap());
            only(
                "versions",
                &format!("{}/Contents/MacOS/ftll --version", app.display()),
            );
            only("plists", app.join("Contents/Info.plist").to_str().unwrap());
        }
    }

    #[cfg(unix)]
    pub fn opencode(&self, version: &str) -> PathBuf {
        let path = self.home.join("opencode");
        script(&path, &format!("echo 'opencode v{version}'"));
        path
    }
}

#[cfg(unix)]
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(target_os = "macos")]
fn bundle(home: &Path) {
    let app = home.join("Fixture.app");
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::copy("/usr/bin/true", macos.join("ftll-desktop")).unwrap();
    script(
        &macos.join("ftll"),
        &format!(
            r#"echo "$0 $*" >> "$HOME/versions"
echo 'ftll {NIGHTLY}'"#
        ),
    );
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>ftll-desktop</string>
<key>CFBundleIdentifier</key><string>dev.ftll.fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{NIGHTLY}</string>
</dict></plist>"#
        ),
    )
    .unwrap();
    let signed = Command::new("/usr/bin/codesign")
        .env("HOME", home)
        .args(["--force", "--deep", "--sign", "-"])
        .arg(app)
        .output()
        .unwrap();
    assert!(
        signed.status.success(),
        "{}",
        String::from_utf8_lossy(&signed.stderr)
    );
}
