//! `ftll loadout` and `ftll secret` against a real `ftll up` (no agent backend): every command
//! goes through the CLI binary, and the home satellite's config folder shows what it applied.
//!
//! - new, add (mcp, skill, rule, setting), assign, status, resolve, show, list, rm.
//! - secret set from stdin, list; no plaintext in any file under the data folder.
//! - export to a folder and apply-dir back.
//! - import from fixture home folders: a dry run writes nothing; with --yes it fills a loadout and
//!   stores the secrets it found.

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Output, Stdio};
use std::time::{Duration, Instant};

use ftll_testkit::fleet::{KEYCHAIN, UP_LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);
const SECRET: &str = "s3cr3t-value-for-the-loadout-test";
const IMPORTED_SECRET: &str = "ghp_importedsecretvalue0123456789abcdefgh";

struct Up {
    child: Child,
    port: u16,
    data: PathBuf,
}

impl Up {
    fn start(data: &Path) -> Self {
        Self::start_with(data, |_| {})
    }

    fn start_with(data: &Path, configure: impl FnOnce(&mut Process)) -> Self {
        let mut command = Process::new(FTLL);
        configure(&mut command);
        command
            .args([
                "up",
                "--port",
                "0",
                "--no-opencode",
                "--name",
                "home",
                "--data-dir",
            ])
            .arg(data)
            .env("RUST_LOG", "warn")
            .env(KEYCHAIN.0, KEYCHAIN.1);
        let (child, addr) = spawn(command, UP_LISTENING, "ftll up").unwrap();
        Self {
            child,
            port: addr.port(),
            data: data.to_owned(),
        }
    }

    /// Runs `ftll ARGS` against this commander, with `stdin` piped in.
    fn ftll(&self, args: &[&str], stdin: Option<&str>) -> Output {
        let mut command = Process::new(FTLL);
        // The commander's flags go right after the subcommand, before any `--`.
        command
            .arg(args[0])
            .arg("--port")
            .arg(self.port.to_string())
            .arg("--data-dir")
            .arg(self.data.join("commander"))
            .args(&args[1..])
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = stdin {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        }
        child.wait_with_output().unwrap()
    }

    /// `ftll ARGS`, which must succeed; its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let output = self.ftll(args, None);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "ftll {} failed: {}{}",
            args.join(" "),
            stdout,
            String::from_utf8_lossy(&output.stderr)
        );
        stdout
    }

    fn config_dir(&self) -> PathBuf {
        self.data.join("satellite").join("opencode")
    }

    fn opencode_json(&self) -> serde_json::Value {
        std::fs::read(self.config_dir().join("opencode.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Waits until the home satellite runs the commander's current bundle.
    fn settled(&self) -> serde_json::Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let output = self.ok(&["loadout", "status", "--json"]);
            let status: serde_json::Value = serde_json::from_str(&output).unwrap();
            let home = status["machines"]
                .as_array()
                .and_then(|machines| machines.iter().find(|m| m["machine"] == "home").cloned());
            if let Some(home) = home
                && home["in_sync"] == true
            {
                return home;
            }
            assert!(
                Instant::now() < deadline,
                "home never applied its config: {output}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn loadouts_from_the_cli_reach_the_home_satellite() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let up = Up::start(&root.join("data"));
    // Wait for the home satellite.
    up.settled();

    let out = up.ok(&["loadout", "new", "base", "--description", "Shared tools"]);
    assert!(out.contains("Done"), "{out}");
    up.ok(&[
        "loadout",
        "add",
        "base",
        "mcp",
        "files",
        "--env",
        "MODE=read",
        "--",
        "/bin/cat",
        "-u",
    ]);
    let skill = root.join("pdf-skill");
    write(
        &skill.join("SKILL.md"),
        "---\nname: pdf\ndescription: Reads PDFs.\n---\nUse pdftotext.\n",
    );
    write(&skill.join("scripts/run.sh"), "#!/bin/sh\necho pdf\n");
    let out = up.ok(&["loadout", "add", "base", "skill", skill.to_str().unwrap()]);
    assert!(out.contains("Added skill:pdf"), "{out}");
    write(&root.join("style.md"), "Keep diffs small.\n");
    up.ok(&[
        "loadout",
        "add",
        "base",
        "rule",
        root.join("style.md").to_str().unwrap(),
    ]);
    up.ok(&["loadout", "add", "base", "setting", "model=opencode/big-pickle"]);
    // A secret from stdin, then a server that uses it.
    let set = up.ftll(&["secret", "set", "TOKEN"], Some(&format!("{SECRET}\n")));
    assert!(set.status.success(), "{}", String::from_utf8_lossy(&set.stderr));
    up.ok(&[
        "loadout",
        "add",
        "base",
        "mcp",
        "gh",
        "--env",
        "GITHUB_TOKEN=secret:TOKEN",
        "--",
        "/bin/cat",
    ]);
    let out = up.ok(&["loadout", "assign", "base", "--global"]);
    assert!(out.contains("Assigned base to global"), "{out}");

    let home = up.settled();
    assert_eq!(home["took"]["state"], "no_backend");
    let config = up.opencode_json();
    let dir = up.config_dir();
    assert_eq!(
        config["mcp"]["servers"]["files"]["command"],
        serde_json::json!(["/bin/cat", "-u"])
    );
    assert_eq!(
        config["mcp"]["servers"]["gh"]["environment"]["GITHUB_TOKEN"],
        "{env:FTLL_SECRET_TOKEN}"
    );
    assert_eq!(config["model"], "opencode/big-pickle");
    assert_eq!(
        std::fs::read_to_string(dir.join("skills/pdf/scripts/run.sh")).unwrap(),
        "#!/bin/sh\necho pdf\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("rules/style.md")).unwrap(),
        "Keep diffs small.\n"
    );

    let listed = up.ok(&["loadout", "list"]);
    assert!(
        listed.contains("base") && listed.contains("2 mcp") && listed.contains("global"),
        "{listed}"
    );
    let resolved = up.ok(&["loadout", "resolve", "--machine", "home"]);
    assert!(
        resolved.contains("skill:pdf") && resolved.contains("base (global)"),
        "{resolved}"
    );
    let status = up.ok(&["loadout", "status"]);
    assert!(status.contains("home") && status.contains("in sync"), "{status}");
    let shown = up.ok(&["loadout", "show", "base"]);
    assert!(
        // MCP servers live in the commander's catalog; the loadout names them.
        shown.contains("Keep diffs small.") && shown.contains("kind: mcp_ref") && !shown.contains("/bin/cat"),
        "{shown}"
    );
    let secrets = up.ok(&["secret", "list"]);
    assert!(
        secrets.contains("TOKEN") && secrets.contains("used by base"),
        "{secrets}"
    );
    assert!(!secrets.contains(SECRET));

    // Export, change the folder, apply it back.
    let exported = root.join("exported");
    up.ok(&["loadout", "export", "base", exported.to_str().unwrap()]);
    assert!(exported.join("skills/pdf/SKILL.md").is_file());
    let yaml = std::fs::read_to_string(exported.join("loadout.yaml")).unwrap();
    assert!(
        yaml.contains("dir: skills/pdf") && !yaml.contains(SECRET),
        "{yaml}"
    );
    std::fs::write(
        exported.join("loadout.yaml"),
        yaml.replace("Shared tools", "Shared tools, from git"),
    )
    .unwrap();
    up.ok(&["loadout", "apply-dir", exported.to_str().unwrap()]);
    assert!(
        up.ok(&["loadout", "show", "base"])
            .contains("Shared tools, from git")
    );

    // Removing an item removes its files.
    up.ok(&["loadout", "rm", "base", "rule:style"]);
    up.settled();
    assert!(!dir.join("rules/style.md").exists());
    assert!(dir.join("skills/pdf/SKILL.md").is_file());

    // Import: a dry run shows and writes nothing; --yes copies.
    let home_dir = root.join("home");
    write(
        &home_dir.join(".claude.json"),
        &serde_json::json!({ "mcpServers": { "github": {
            "command": "gh-mcp", "env": { "GITHUB_TOKEN": IMPORTED_SECRET }
        } } })
        .to_string(),
    );
    write(
        &home_dir.join(".claude/skills/notes/SKILL.md"),
        "---\nname: notes\ndescription: Notes.\n---\nbody\n",
    );
    write(&home_dir.join(".codex/AGENTS.md"), "Codex rules.\n");
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let home_arg = home_dir.to_str().unwrap();
    let project_arg = project.to_str().unwrap();
    let dry = up.ok(&[
        "loadout",
        "import",
        "--from",
        "all",
        "--dry-run",
        "--home",
        home_arg,
        "--project-dir",
        project_arg,
    ]);
    assert!(
        dry.contains("mcp:github") && dry.contains("skill:notes") && dry.contains("rule:codex-agents-md"),
        "{dry}"
    );
    assert!(
        dry.contains("secret:GITHUB_GITHUB_TOKEN") && dry.contains("Dry run"),
        "{dry}"
    );
    assert!(!dry.contains(IMPORTED_SECRET), "a dry run printed a secret");
    assert!(!up.ok(&["loadout", "list"]).contains("imported"));
    let refused = up.ftll(
        &[
            "loadout",
            "import",
            "--home",
            home_arg,
            "--project-dir",
            project_arg,
        ],
        None,
    );
    assert!(
        !refused.status.success(),
        "no terminal and no --yes must not import"
    );
    let done = up.ok(&[
        "loadout",
        "import",
        "--yes",
        "--home",
        home_arg,
        "--project-dir",
        project_arg,
    ]);
    assert!(
        done.contains("Copied 3 items into the loadout imported"),
        "{done}"
    );
    let imported = up.ok(&["loadout", "show", "imported"]);
    assert!(
        imported.contains("kind: mcp_ref")
            && imported.contains("name: github")
            && imported.contains("kind: skill"),
        "{imported}"
    );
    assert!(up.ok(&["secret", "list"]).contains("GITHUB_GITHUB_TOKEN"));

    // No file under the data folder holds either secret in plaintext.
    let mut every = Vec::new();
    files(&root.join("data"), &mut every);
    for path in &every {
        // A temporary file (a journal, a staging file) may go between listing and reading.
        let Ok(bytes) = std::fs::read(path) else { continue };
        for secret in [SECRET, IMPORTED_SECRET] {
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "{} holds a secret in plaintext",
                path.display()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn deadbolt_is_resolved_by_the_home_satellite() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let helper = root.join("deadbolt");
    // Only the helper knows the fixture value. Require the same reference both when
    // the satellite checks the bundle and when a local MCP server starts.
    write(
        &helper,
        r#"#!/bin/sh
set -eu
case "$*" in
  "run --env FTLL_CHECK_0=deadbolt://work/db/password -- true") touch "$0.checked" ;;
  "run --env DB_PASSWORD=deadbolt://work/db/password -- "*)
    shift 4
    export DB_PASSWORD=fixture-from-this-satellite
    exec "$@" ;;
  *) exit 2 ;;
esac
"#,
    );
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let up = Up::start_with(&root.join("data"), |cmd| {
        cmd.env("FTLL_DEADBOLT", &helper);
    });
    up.settled();
    up.ok(&["loadout", "new", "local"]);
    up.ok(&[
        "loadout",
        "add",
        "local",
        "mcp",
        "db",
        "--env",
        "DB_PASSWORD=deadbolt://work/db/password",
        "--",
        "/bin/sh",
        "-c",
        "printf %s \"$DB_PASSWORD\"",
    ]);
    up.ok(&["loadout", "assign", "local", "--global"]);
    let home = up.settled();
    assert_eq!(home["deadbolt"], "deadbolt unlocked, 1 reference resolves");
    assert!(root.join("deadbolt.checked").exists());
    let config = up.opencode_json();
    let argv: Vec<String> =
        serde_json::from_value(config["mcp"]["servers"]["db"]["command"].clone()).unwrap();
    assert_eq!(Path::new(&argv[0]), helper);
    let result = Process::new(&argv[0])
        .args(&argv[1..])
        .env_remove("DB_PASSWORD")
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"fixture-from-this-satellite");
    let mut paths = Vec::new();
    files(&up.data, &mut paths);
    for path in paths {
        if let Ok(bytes) = std::fs::read(&path) {
            assert!(
                !bytes.windows(result.stdout.len()).any(|w| w == result.stdout),
                "plaintext in {}",
                path.display()
            );
        }
    }
}
