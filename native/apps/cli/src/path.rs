//! `ftll path`: the `ftll` command in a terminal, for an `ftll` that lives inside `FTLL.app`.
//!
//! `install` writes a small shim, `~/.local/bin/ftll` by default, that runs this binary, and when
//! the login shell's `PATH` lacks that folder, adds one marked line to the shell's profile. A
//! shim rather than a link: it says what happened when the app moved, instead of "no such file".
//! `uninstall` takes back exactly what `install` wrote (the shim and the marked line), and
//! leaves a file it didn't write alone. `--json` is for the app, which runs these for its
//! palette's "Install the ftll command".

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The shim's second line, and the end of the profile line: how `ftll path` knows its own.
const MARKER: &str = "Written by FTLL (ftll path install)";
/// The profile line's comment.
const PROFILE_MARK: &str = "# Added by FTLL (ftll path install)";

const USAGE: &str = "ftll path install [--dir DIR] [--no-profile] [--json] | uninstall [--dir DIR] [--json] | status [--dir DIR] [--json]
  install    write DIR/ftll (default ~/.local/bin), which runs this ftll, and put DIR on the shell's PATH
  uninstall  remove what install wrote: the shim and the profile line
  status     whether the command is installed, where it points, and whether DIR is on PATH";

/// What `install`, `uninstall` and `status` report, as `--json` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The shim's path.
    pub shim: String,
    /// The shim is there and is ours (or `ftll` there is this binary itself).
    pub installed: bool,
    /// The binary it runs.
    pub runs: Option<String>,
    /// The login shell's `PATH` has the shim's folder.
    pub on_path: bool,
    /// The profile file install added a line to, or uninstall took one from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// What to do next, in a sentence, when something is left to the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Where and for whom: the parts of the machine `install` reads, passed in so tests choose them.
#[derive(Debug, Clone)]
pub struct Place {
    /// This `ftll`, symlinks resolved.
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub home: PathBuf,
    /// `$SHELL`.
    pub shell: String,
    /// The login shell's `PATH`, when it said.
    pub login_path: Option<String>,
}

pub fn run(args: Vec<String>) -> std::process::ExitCode {
    let mut json = false;
    let mut dir = None;
    let mut profile = true;
    let mut action = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--no-profile" => profile = false,
            "--dir" => match it.next() {
                Some(d) => dir = Some(PathBuf::from(d)),
                None => return usage("--dir needs a folder"),
            },
            "help" | "--help" | "-h" => {
                println!("{USAGE}");
                return std::process::ExitCode::SUCCESS;
            }
            "install" | "uninstall" | "status" if action.is_none() => action = Some(arg),
            other => return usage(&format!("unknown argument {other}")),
        }
    }
    let place = match place(dir) {
        Ok(place) => place,
        Err(error) => return fail(json, &error),
    };
    let outcome = match action.as_deref().unwrap_or("status") {
        "install" => install(&place, profile),
        "uninstall" => uninstall(&place),
        _ => Ok(status(&place)),
    };
    match outcome {
        Ok(report) => {
            if json {
                println!("{}", serde_json::to_string(&report).unwrap_or_default());
            } else {
                say(&report);
            }
            std::process::ExitCode::SUCCESS
        }
        Err(error) => fail(json, &error),
    }
}

fn usage(error: &str) -> std::process::ExitCode {
    eprintln!("ftll path: {error}\n{USAGE}");
    std::process::ExitCode::from(2)
}

fn fail(json: bool, error: &str) -> std::process::ExitCode {
    if json {
        println!("{}", serde_json::json!({ "error": error }));
    } else {
        eprintln!("ftll path: {error}");
    }
    std::process::ExitCode::FAILURE
}

fn say(report: &Report) {
    match (&report.installed, &report.runs) {
        (true, Some(runs)) => println!("{} runs {runs}", report.shim),
        (true, None) => println!("{} is installed", report.shim),
        (false, _) => println!("{} is not installed", report.shim),
    }
    if let Some(profile) = &report.profile {
        println!("changed {profile}");
    }
    if let Some(next) = &report.next {
        println!("{next}");
    }
}

/// This machine's place: this binary, `~/.local/bin` unless `dir`, the user's shell and its
/// login `PATH`.
fn place(dir: Option<PathBuf>) -> Result<Place, String> {
    if !cfg!(unix) {
        return Err("installing the ftll command is for macOS and Linux".into());
    }
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .map_err(|error| format!("could not find this ftll: {error}"))?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let dir = dir.unwrap_or_else(|| home.join(".local/bin"));
    Ok(Place {
        exe,
        dir,
        home,
        shell: std::env::var("SHELL").unwrap_or_default(),
        login_path: crate::shell_path::login_path(),
    })
}

fn shim_text(exe: &Path) -> String {
    let quoted = exe.display().to_string().replace('\'', "'\"'\"'");
    format!(
        "#!/bin/sh\n# {MARKER}: runs the ftll inside the FTLL app.\nexe='{quoted}'\nif [ ! -x \"$exe\" ]; then\n  echo \"ftll: FTLL has moved or been removed ($exe). Open FTLL and install the command again (palette: Install the ftll command).\" >&2\n  exit 127\nfi\nexec \"$exe\" \"$@\"\n"
    )
}

/// The binary a shim of ours runs, read from its `exe='…'` line; `None` for a file not ours.
fn runs(shim: &Path) -> Option<String> {
    let text = std::fs::read_to_string(shim).ok()?;
    if !text.contains(MARKER) {
        return None;
    }
    let line = text.lines().find(|l| l.starts_with("exe='"))?;
    let quoted = line.strip_prefix("exe='")?.strip_suffix('\'')?;
    Some(quoted.replace("'\"'\"'", "'"))
}

/// Whether `dir` is one of `path`'s folders, symlinks resolved on both sides.
fn on_path(dir: &Path, path: Option<&str>) -> bool {
    let want = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    path.is_some_and(|path| {
        std::env::split_paths(path).any(|entry| entry.canonicalize().unwrap_or(entry) == want)
    })
}

pub fn status(place: &Place) -> Report {
    let shim = place.dir.join("ftll");
    let itself = shim.canonicalize().is_ok_and(|real| real == place.exe);
    let ours = runs(&shim);
    Report {
        shim: shim.display().to_string(),
        installed: itself || ours.is_some(),
        runs: if itself {
            Some(place.exe.display().to_string())
        } else {
            ours
        },
        on_path: on_path(&place.dir, place.login_path.as_deref()),
        profile: None,
        next: None,
    }
}

/// The profile file the user's shell reads at login, and the line that puts `dir` first on
/// its `PATH`.
fn profile_for(place: &Place) -> (PathBuf, String) {
    let dir = place.dir.display().to_string().replace('"', "\\\"");
    let shell = Path::new(&place.shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("sh");
    match shell {
        "zsh" => (
            place.home.join(".zshrc"),
            format!("export PATH=\"{dir}:$PATH\"  {PROFILE_MARK}"),
        ),
        "bash" if cfg!(target_os = "macos") => (
            place.home.join(".bash_profile"),
            format!("export PATH=\"{dir}:$PATH\"  {PROFILE_MARK}"),
        ),
        "bash" => (
            place.home.join(".bashrc"),
            format!("export PATH=\"{dir}:$PATH\"  {PROFILE_MARK}"),
        ),
        "fish" => (
            place.home.join(".config/fish/conf.d/ftll.fish"),
            format!("fish_add_path \"{dir}\"  {PROFILE_MARK}"),
        ),
        _ => (
            place.home.join(".profile"),
            format!("export PATH=\"{dir}:$PATH\"  {PROFILE_MARK}"),
        ),
    }
}

/// Every profile file a line of ours may be in.
fn profiles(home: &Path) -> [PathBuf; 5] {
    [
        home.join(".zshrc"),
        home.join(".bash_profile"),
        home.join(".bashrc"),
        home.join(".profile"),
        home.join(".config/fish/conf.d/ftll.fish"),
    ]
}

/// Writes `text` to `path` through a file beside it, so a reader never sees half of it.
fn write_atomically(path: &Path, text: &str, mode: u32) -> Result<(), String> {
    let dir = path.parent().ok_or("a file needs a folder")?;
    let staging = dir.join(format!(".ftll-path-{}", std::process::id()));
    std::fs::write(&staging, text)
        .map_err(|error| format!("could not write {}: {error}", staging.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = mode;
    std::fs::rename(&staging, path).map_err(|error| {
        let _ = std::fs::remove_file(&staging);
        format!("could not write {}: {error}", path.display())
    })
}

pub fn install(place: &Place, profile: bool) -> Result<Report, String> {
    let shim = place.dir.join("ftll");
    let before = status(place);
    // A file there that isn't ours (another tool's `ftll`, or a copy someone put there) stays.
    let taken = std::fs::symlink_metadata(&shim).is_ok() && !before.installed;
    if taken {
        return Err(format!(
            "{} is already there and FTLL didn't write it; remove it or pass --dir",
            shim.display()
        ));
    }
    let itself = shim.canonicalize().is_ok_and(|real| real == place.exe);
    if !itself {
        std::fs::create_dir_all(&place.dir)
            .map_err(|error| format!("could not make {}: {error}", place.dir.display()))?;
        write_atomically(&shim, &shim_text(&place.exe), 0o755)?;
    }
    let mut report = status(place);
    if report.on_path {
        return Ok(report);
    }
    if !profile {
        report.next = Some(format!("Add {} to your PATH to use `ftll`.", place.dir.display()));
        return Ok(report);
    }
    let (file, line) = profile_for(place);
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    if !existing.lines().any(|l| l.contains(PROFILE_MARK)) {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not make {}: {error}", parent.display()))?;
        }
        let mut text = existing;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
        text.push('\n');
        write_atomically(&file, &text, 0o644)?;
        report.profile = Some(file.display().to_string());
    }
    report.next = Some("Open a new terminal to use `ftll`.".into());
    Ok(report)
}

pub fn uninstall(place: &Place) -> Result<Report, String> {
    let shim = place.dir.join("ftll");
    if runs(&shim).is_some() {
        std::fs::remove_file(&shim)
            .map_err(|error| format!("could not remove {}: {error}", shim.display()))?;
    }
    let mut changed = None;
    for file in profiles(&place.home) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if !text.lines().any(|l| l.contains(PROFILE_MARK)) {
            continue;
        }
        let kept: String = text
            .lines()
            .filter(|l| !l.contains(PROFILE_MARK))
            .map(|l| format!("{l}\n"))
            .collect();
        write_atomically(&file, &kept, 0o644)?;
        changed = Some(file.display().to_string());
    }
    let mut report = status(place);
    report.profile = changed;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(root: &Path, shell: &str, login_path: Option<&str>) -> Place {
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        // `echo` stands in for this ftll: the shim runs it with the shim's arguments.
        Place {
            exe: PathBuf::from("/bin/echo"),
            dir: home.join(".local/bin"),
            home,
            shell: shell.into(),
            login_path: login_path.map(str::to_owned),
        }
    }

    #[test]
    fn install_writes_a_shim_that_runs_ftll_and_a_profile_line_once_and_uninstall_takes_both_back() {
        let root = tempfile::tempdir().unwrap();
        let place = place(root.path(), "/bin/zsh", Some("/usr/bin:/bin"));
        let zshrc = place.home.join(".zshrc");
        std::fs::write(&zshrc, "alias ll='ls -l'").unwrap();

        let report = install(&place, true).unwrap();
        assert!(report.installed);
        assert_eq!(report.runs.as_deref(), Some("/bin/echo"));
        assert_eq!(report.profile.as_deref(), Some(zshrc.to_str().unwrap()));
        let ran = std::process::Command::new(place.dir.join("ftll"))
            .args(["up", "it's"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            "up it's\n",
            "the shim passes its arguments on"
        );

        // Again: the same shim, and no second profile line.
        let again = install(&place, true).unwrap();
        assert_eq!(again.profile, None);
        let rc = std::fs::read_to_string(&zshrc).unwrap();
        assert_eq!(rc.matches(PROFILE_MARK).count(), 1);
        assert!(rc.starts_with("alias ll='ls -l'\nexport PATH=\""), "{rc}");

        let gone = uninstall(&place).unwrap();
        assert!(!gone.installed);
        assert!(!place.dir.join("ftll").exists());
        assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), "alias ll='ls -l'\n");
    }

    #[test]
    fn another_programs_ftll_stays_and_a_folder_already_on_path_needs_no_profile() {
        let root = tempfile::tempdir().unwrap();
        let mut place = place(root.path(), "/bin/bash", None);
        std::fs::create_dir_all(&place.dir).unwrap();
        std::fs::write(place.dir.join("ftll"), "#!/bin/sh\necho someone else's\n").unwrap();
        let refused = install(&place, true).unwrap_err();
        assert!(refused.contains("FTLL didn't write it"), "{refused}");
        assert!(uninstall(&place).is_ok());
        assert!(
            place.dir.join("ftll").exists(),
            "uninstall leaves a file it didn't write"
        );

        place.dir = place.home.join("bin");
        place.login_path = Some(format!("/usr/bin:{}", place.dir.display()));
        let report = install(&place, true).unwrap();
        assert!(report.on_path);
        assert_eq!((report.profile, report.next), (None, None));
        assert!(profiles(&place.home).iter().all(|file| !file.exists()));
    }
}
