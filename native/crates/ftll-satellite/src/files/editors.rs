//! "Open in": the editors installed on this machine, and opening a file in one.
//!
//! The list follows T3 Code's picker: Cursor, the VS Code family, Windsurf, Zed, the JetBrains
//! IDEs, and the file manager. On macOS an editor is installed when its app bundle is in
//! `/Applications` or `~/Applications` (where JetBrains Toolbox puts them); elsewhere when its
//! command is on `PATH`. A file opens at a line through the editor's own command where it has
//! one (`code -g file:line`, `zed file:line`, `idea --line N file`), else through `open -a`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::files::Editor;
use ftll_protocol::{ErrorCode, RpcError};

/// How an editor takes a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// `-g file:line` (VS Code and its forks).
    Goto,
    /// `file:line` (Zed).
    Suffix,
    /// `--line N file` (JetBrains).
    LineFlag,
}

struct Known {
    id: &'static str,
    name: &'static str,
    /// macOS app bundles, any of which counts.
    apps: &'static [&'static str],
    /// The command on `PATH`, and inside a macOS bundle, relative to it.
    command: &'static str,
    bundled: &'static str,
    style: Style,
}

const fn known(
    id: &'static str,
    name: &'static str,
    apps: &'static [&'static str],
    command: &'static str,
    bundled: &'static str,
    style: Style,
) -> Known {
    Known {
        id,
        name,
        apps,
        command,
        bundled,
        style,
    }
}

const VSCODE_BIN: &str = "Contents/Resources/app/bin";

const KNOWN: &[Known] = &[
    known(
        "cursor",
        "Cursor",
        &["Cursor.app"],
        "cursor",
        VSCODE_BIN,
        Style::Goto,
    ),
    known(
        "vscode",
        "VS Code",
        &["Visual Studio Code.app"],
        "code",
        VSCODE_BIN,
        Style::Goto,
    ),
    known(
        "vscode-insiders",
        "VS Code Insiders",
        &["Visual Studio Code - Insiders.app"],
        "code-insiders",
        VSCODE_BIN,
        Style::Goto,
    ),
    known(
        "vscodium",
        "VSCodium",
        &["VSCodium.app"],
        "codium",
        VSCODE_BIN,
        Style::Goto,
    ),
    known(
        "windsurf",
        "Windsurf",
        &["Windsurf.app"],
        "windsurf",
        VSCODE_BIN,
        Style::Goto,
    ),
    known(
        "zed",
        "Zed",
        &["Zed.app", "Zed Preview.app"],
        "zed",
        "Contents/MacOS",
        Style::Suffix,
    ),
    known(
        "idea",
        "IntelliJ IDEA",
        &[
            "IntelliJ IDEA.app",
            "IntelliJ IDEA Ultimate.app",
            "IntelliJ IDEA CE.app",
            "IntelliJ IDEA Community Edition.app",
        ],
        "idea",
        "",
        Style::LineFlag,
    ),
    known(
        "webstorm",
        "WebStorm",
        &["WebStorm.app"],
        "webstorm",
        "",
        Style::LineFlag,
    ),
    known(
        "pycharm",
        "PyCharm",
        &[
            "PyCharm.app",
            "PyCharm CE.app",
            "PyCharm Professional Edition.app",
            "PyCharm Community Edition.app",
        ],
        "pycharm",
        "",
        Style::LineFlag,
    ),
    known("goland", "GoLand", &["GoLand.app"], "goland", "", Style::LineFlag),
    known(
        "rustrover",
        "RustRover",
        &["RustRover.app"],
        "rustrover",
        "",
        Style::LineFlag,
    ),
    known("clion", "CLion", &["CLion.app"], "clion", "", Style::LineFlag),
    known(
        "phpstorm",
        "PhpStorm",
        &["PhpStorm.app"],
        "phpstorm",
        "",
        Style::LineFlag,
    ),
    known(
        "rubymine",
        "RubyMine",
        &["RubyMine.app"],
        "rubymine",
        "",
        Style::LineFlag,
    ),
    known("rider", "Rider", &["Rider.app"], "rider", "", Style::LineFlag),
    known(
        "android-studio",
        "Android Studio",
        &["Android Studio.app"],
        "studio",
        "",
        Style::LineFlag,
    ),
];

/// The file manager's entry: Finder on macOS.
const FILES_ID: &str = "files";

fn files_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "File manager"
    }
}

/// Where an installed editor is.
enum Found {
    /// A macOS app bundle.
    App(PathBuf),
    /// A command on `PATH`.
    Command(PathBuf),
}

fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join("Applications"));
        dirs.push(Path::new(&home).join("Applications/JetBrains Toolbox"));
    }
    dirs
}

fn on_path(command: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(command))
        .find(|candidate| candidate.is_file())
}

fn find(known: &Known) -> Option<Found> {
    if cfg!(target_os = "macos") {
        for dir in app_dirs() {
            for app in known.apps {
                let bundle = dir.join(app);
                if bundle.is_dir() {
                    return Some(Found::App(bundle));
                }
            }
        }
        None
    } else {
        on_path(known.command).map(Found::Command)
    }
}

/// The editors installed here, in the picker's order, the file manager last. Blocks (a few
/// dozen `stat`s).
pub fn installed() -> Vec<Editor> {
    let mut editors: Vec<Editor> = KNOWN
        .iter()
        .filter(|known| find(known).is_some())
        .map(|known| Editor {
            id: known.id.to_owned(),
            name: known.name.to_owned(),
        })
        .collect();
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        editors.push(Editor {
            id: FILES_ID.to_owned(),
            name: files_name().to_owned(),
        });
    }
    editors
}

fn unsupported(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Unsupported, message)
}

/// The program and arguments that open `file` at `line` in `editor`. Blocks (`stat`s).
fn command_for(editor: &str, file: &Path, line: Option<u32>) -> Result<(PathBuf, Vec<String>), RpcError> {
    let file_arg = file.to_string_lossy().into_owned();
    if editor == FILES_ID {
        return if cfg!(target_os = "macos") {
            Ok(("/usr/bin/open".into(), vec!["-R".into(), file_arg]))
        } else if cfg!(target_os = "linux") {
            let folder = file.parent().unwrap_or(file).to_string_lossy().into_owned();
            let opener = on_path("xdg-open").ok_or_else(|| unsupported("xdg-open isn't installed"))?;
            Ok((opener, vec![folder]))
        } else {
            Err(unsupported(
                "opening the file manager isn't supported on this machine yet",
            ))
        };
    }
    let known = KNOWN
        .iter()
        .find(|k| k.id == editor)
        .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, format!("no editor called {editor}")))?;
    let found = find(known).ok_or_else(|| {
        RpcError::new(
            ErrorCode::NotFound,
            format!("{} isn't installed here", known.name),
        )
    })?;
    let line_args = |line: Option<u32>| -> Vec<String> {
        match (known.style, line) {
            (Style::Goto, Some(line)) => vec!["-g".into(), format!("{file_arg}:{line}")],
            (Style::Suffix, Some(line)) => vec![format!("{file_arg}:{line}")],
            (Style::LineFlag, Some(line)) => vec!["--line".into(), line.to_string(), file_arg.clone()],
            _ => vec![file_arg.clone()],
        }
    };
    match found {
        Found::Command(command) => Ok((command, line_args(line))),
        Found::App(bundle) => {
            // The bundle's own command takes a line; `open -a` only a file.
            let tool = match known.style {
                Style::Goto => Some(bundle.join(known.bundled).join(known.command)),
                Style::Suffix => Some(bundle.join(known.bundled).join("cli")),
                _ => None,
            };
            match tool.filter(|t| t.is_file()) {
                Some(tool) if line.is_some() => Ok((tool, line_args(line))),
                _ if known.style == Style::LineFlag && line.is_some() => {
                    let mut args = vec![
                        "-na".to_owned(),
                        bundle.to_string_lossy().into_owned(),
                        "--args".into(),
                    ];
                    args.extend(line_args(line));
                    Ok(("/usr/bin/open".into(), args))
                }
                _ => Ok((
                    "/usr/bin/open".into(),
                    vec!["-a".into(), bundle.to_string_lossy().into_owned(), file_arg],
                )),
            }
        }
    }
}

/// Opens `file` (absolute, already confined) at `line` in `editor`.
pub async fn open(editor: String, file: PathBuf, line: Option<u32>) -> Result<(), RpcError> {
    let (program, args) = tokio::task::spawn_blocking(move || command_for(&editor, &file, line))
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "the editor lookup stopped"))??;
    let mut child = tokio::process::Command::new(&program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| {
            RpcError::new(
                ErrorCode::Internal,
                format!("couldn't start {}: {error}", program.display()),
            )
        })?;
    // `open` and the editors' commands hand the file over and exit; one that stays up (a
    // command that is the editor itself) is left running and reaped when it ends.
    match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(RpcError::new(
            ErrorCode::Internal,
            format!("{} exited with {status}", program.display()),
        )),
        Ok(Err(error)) => Err(RpcError::new(ErrorCode::Internal, error.to_string())),
        Err(_) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_where_each_editor_takes_it() {
        let file = Path::new("/p/src/main.rs");
        assert!(matches!(
            command_for("nope", file, Some(3)),
            Err(RpcError {
                code: ErrorCode::BadRequest,
                ..
            })
        ));
        if cfg!(target_os = "macos") {
            let (program, args) = command_for(FILES_ID, file, None).unwrap();
            assert_eq!(program, Path::new("/usr/bin/open"));
            assert_eq!(args, ["-R", "/p/src/main.rs"]);
        }
    }
}
