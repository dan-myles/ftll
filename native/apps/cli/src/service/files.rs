//! The service files, as text: a launchd property list and a systemd unit, written from a
//! [`Spec`] and read back into [`Installed`]. Pure, so both are tested on any platform. Also the
//! small file helpers `install` and `logs` use.

pub use ftll_release::service::{Installed, parse_plist, parse_unit};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::Spec;

// launchd

fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// A launchd agent: started at login (`RunAtLoad`), started again whenever it exits with a
/// failure or by a signal (`KeepAlive.SuccessfulExit = false`), never more often than every
/// 5 seconds. A clean exit (`ftll` got SIGTERM and stopped) leaves it stopped.
pub fn plist(spec: &Spec) -> String {
    let string = |text: &str| format!("<string>{}</string>", xml_escape(text));
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    let key = |out: &mut String, key: &str, value: String| {
        out.push_str(&format!("\t<key>{key}</key>\n\t{value}\n"));
    };
    key(&mut out, "Label", string(&spec.label));
    let mut argv = String::from("<array>\n");
    for arg in spec.argv() {
        argv.push_str(&format!("\t\t{}\n", string(&arg)));
    }
    argv.push_str("\t</array>");
    key(&mut out, "ProgramArguments", argv);
    let mut env = String::from("<dict>\n");
    for (name, value) in spec.environment() {
        env.push_str(&format!(
            "\t\t<key>{}</key>\n\t\t{}\n",
            xml_escape(&name),
            string(&value)
        ));
    }
    env.push_str("\t</dict>");
    key(&mut out, "EnvironmentVariables", env);
    let data_dir = spec.data_dir.display().to_string();
    key(&mut out, "WorkingDirectory", string(&data_dir));
    let log = spec.log.display().to_string();
    key(&mut out, "StandardOutPath", string(&log));
    key(&mut out, "StandardErrorPath", string(&log));
    key(&mut out, "RunAtLoad", "<true/>".into());
    key(
        &mut out,
        "KeepAlive",
        "<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>".into(),
    );
    key(&mut out, "ThrottleInterval", "<integer>5</integer>".into());
    // Agent runs are the user's work, not background maintenance: no throttled CPU or I/O.
    key(&mut out, "ProcessType", string("Interactive"));
    out.push_str("</dict>\n</plist>\n");
    out
}

// systemd

/// A word in a unit file: `%` is a specifier, so it is doubled.
fn unit_escape(text: &str) -> String {
    text.replace('%', "%%")
}

/// One argument of `ExecStart=`, double-quoted: `\` and `"` are escaped, `%` and `$` doubled
/// (systemd expands both there), and control characters written as C escapes.
fn exec_quote(arg: &str) -> String {
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '%' => quoted.push_str("%%"),
            '$' => quoted.push_str("$$"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => quoted.push_str(&format!("\\x{:02x}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// `Environment="NAME=value"`: like [`exec_quote`] but `$` stays (systemd doesn't expand it here).
fn environment_quote(name: &str, value: &str) -> String {
    exec_quote(&format!("{name}={value}")).replace("$$", "$")
}

/// A systemd user unit: started with the user's session (`WantedBy=default.target`, and at boot
/// with lingering), restarted 2 seconds after it fails or is killed (`Restart=on-failure`), its
/// output appended to the log. Stopping it sends SIGTERM to `ftll`, which stops `opencode serve`
/// itself; anything left after 20 seconds is killed.
pub fn unit(spec: &Spec) -> String {
    let mut out = String::new();
    out.push_str("[Unit]\n");
    out.push_str(&format!(
        "Description=FTLL: ftll {} ({})\n",
        spec.role.command(),
        unit_escape(&spec.label)
    ));
    out.push_str("Documentation=https://github.com/dan-myles/ftll\n");
    out.push_str("\n[Service]\n");
    out.push_str("Type=simple\n");
    let argv: Vec<String> = spec.argv().iter().map(|arg| exec_quote(arg)).collect();
    out.push_str(&format!("ExecStart={}\n", argv.join(" ")));
    for (name, value) in spec.environment() {
        out.push_str(&format!("Environment={}\n", environment_quote(&name, &value)));
    }
    out.push_str(&format!(
        "WorkingDirectory={}\n",
        unit_escape(&spec.data_dir.display().to_string())
    ));
    let log = unit_escape(&spec.log.display().to_string());
    out.push_str(&format!("StandardOutput=append:{log}\n"));
    out.push_str(&format!("StandardError=append:{log}\n"));
    out.push_str("Restart=on-failure\n");
    out.push_str("RestartSec=2\n");
    out.push_str("TimeoutStopSec=20\n");
    out.push_str("\n[Install]\n");
    out.push_str("WantedBy=default.target\n");
    out
}

// Files

/// Makes `dir` and its parents. A folder this makes is private to this user (0700); one that
/// was already there keeps its mode.
pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Writes `bytes` to `path` through a temporary file and a rename, so a reader never sees half
/// a service file. The file is readable by all (0644), as launchd and systemd expect.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644);
    }
    let written = options.open(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&temporary, path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Where the last `lines` lines of `file` start. Reads backwards in blocks, so a large log costs
/// only its tail.
pub fn tail_start(file: &mut std::fs::File, lines: usize) -> std::io::Result<u64> {
    const BLOCK: u64 = 16 * 1024;
    let length = file.seek(SeekFrom::End(0))?;
    if lines == 0 {
        return Ok(length);
    }
    // A last line without a newline still counts; a trailing newline doesn't start a line.
    let mut seen = 0usize;
    let mut end = length;
    let mut skip_trailing = true;
    let mut block = vec![0u8; BLOCK as usize];
    while end > 0 {
        let start = end.saturating_sub(BLOCK);
        let size = (end - start) as usize;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut block[..size])?;
        for index in (0..size).rev() {
            if block[index] != b'\n' {
                skip_trailing = false;
                continue;
            }
            if skip_trailing && start + index as u64 + 1 == length {
                skip_trailing = false;
                continue;
            }
            seen += 1;
            if seen == lines {
                return Ok(start + index as u64 + 1);
            }
        }
        end = start;
    }
    Ok(0)
}
