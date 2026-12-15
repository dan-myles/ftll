//! The service files, as text: a launchd property list and a systemd unit, written from a
//! [`Spec`] and read back into [`Installed`]. Pure, so both are tested on any platform. Also the
//! small file helpers `install` and `logs` use.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::Spec;

/// What an installed service file says, as far as `status`, `logs` and `doctor` care.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Installed {
    /// The binary and its arguments.
    pub argv: Vec<String>,
    pub data_dir: Option<PathBuf>,
    pub log: Option<PathBuf>,
    /// The `PATH` the service runs with.
    pub path: Option<String>,
}

impl Installed {
    fn from_parts(argv: Vec<String>, env: &BTreeMap<String, String>, log: Option<String>) -> Self {
        Installed {
            argv,
            data_dir: env.get("FTLL_DATA_DIR").map(PathBuf::from),
            log: log.map(PathBuf::from),
            path: env.get("PATH").cloned(),
        }
    }

    /// The `ftll` binary it runs.
    pub fn binary(&self) -> Option<&Path> {
        self.argv.first().map(Path::new)
    }
}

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

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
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

/// The tags and texts of a property list, in order: `("key", "Label")`, `("array", "")`,
/// `("/array", "")` and so on. Enough to read back what [`plist`] writes.
fn plist_tokens(text: &str) -> Vec<(String, String)> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let tag = rest[..close].trim().to_owned();
        rest = &rest[close + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if tag == "key" || tag == "string" {
            let end = format!("</{tag}>");
            let Some(stop) = rest.find(&end) else { break };
            tokens.push((tag, xml_unescape(&rest[..stop])));
            rest = &rest[stop + end.len()..];
        } else {
            tokens.push((tag.trim_end_matches('/').trim().to_owned(), String::new()));
        }
    }
    tokens
}

/// Reads a property list [`plist`] wrote (or one edited by hand in the same shape).
pub fn parse_plist(text: &str) -> Option<Installed> {
    let tokens = plist_tokens(text);
    let mut argv = Vec::new();
    let mut env = BTreeMap::new();
    let mut log = None;
    // Only the top dict's keys: depth 1 is inside `<plist><dict>`.
    let mut depth = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        let (tag, value) = &tokens[i];
        match tag.as_str() {
            "dict" | "array" => depth += 1,
            "/dict" | "/array" => depth = depth.saturating_sub(1),
            "key" if depth == 1 => match value.as_str() {
                // Each reads its whole `<array>` or `<dict>` here, closing tag included, so the
                // depth count never sees it.
                "ProgramArguments" if tokens.get(i + 1).is_some_and(|(tag, _)| tag == "array") => {
                    i += 2;
                    while let Some((tag, value)) = tokens.get(i)
                        && tag == "string"
                    {
                        argv.push(value.clone());
                        i += 1;
                    }
                    i += 1; // `</array>`
                    continue;
                }
                "EnvironmentVariables" if tokens.get(i + 1).is_some_and(|(tag, _)| tag == "dict") => {
                    i += 2;
                    while let (Some((key, name)), Some((string, value))) = (tokens.get(i), tokens.get(i + 1))
                        && key == "key"
                        && string == "string"
                    {
                        env.insert(name.clone(), value.clone());
                        i += 2;
                    }
                    i += 1; // `</dict>`
                    continue;
                }
                "StandardOutPath" => {
                    if let Some((tag, value)) = tokens.get(i + 1)
                        && tag == "string"
                    {
                        log = Some(value.clone());
                    }
                }
                _ => {}
            },
            _ => {}
        }
        i += 1;
    }
    if argv.is_empty() && log.is_none() {
        return None;
    }
    Some(Installed::from_parts(argv, &env, log))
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

/// Splits a line of double-quoted words back into words, undoing [`exec_quote`]. `dollars`
/// says whether `$$` means `$` (in `ExecStart=`) or stays as it is (in `Environment=`).
fn unit_words(text: &str, dollars: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&first) = chars.peek() else { break };
        let mut word = String::new();
        let quoted = first == '"';
        if quoted {
            chars.next();
        }
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted => break,
                c if c.is_whitespace() && !quoted => break,
                '\\' => match chars.next() {
                    Some('n') => word.push('\n'),
                    Some('t') => word.push('\t'),
                    Some('x') => {
                        let hex: String = [chars.next(), chars.next()].into_iter().flatten().collect();
                        if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            word.push(c);
                        }
                    }
                    Some(other) => word.push(other),
                    None => {}
                },
                '%' if chars.peek() == Some(&'%') => {
                    chars.next();
                    word.push('%');
                }
                '$' if dollars && chars.peek() == Some(&'$') => {
                    chars.next();
                    word.push('$');
                }
                c => word.push(c),
            }
        }
        words.push(word);
    }
    words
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

/// Reads a unit [`unit`] wrote.
pub fn parse_unit(text: &str) -> Option<Installed> {
    let mut argv = Vec::new();
    let mut env = BTreeMap::new();
    let mut log = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(command) = line.strip_prefix("ExecStart=") {
            argv = unit_words(command, true);
        } else if let Some(assignments) = line.strip_prefix("Environment=") {
            for assignment in unit_words(assignments, false) {
                if let Some((name, value)) = assignment.split_once('=') {
                    env.insert(name.to_owned(), value.to_owned());
                }
            }
        } else if let Some(path) = line.strip_prefix("StandardOutput=append:") {
            log = Some(path.replace("%%", "%"));
        }
    }
    if argv.is_empty() {
        return None;
    }
    Some(Installed::from_parts(argv, &env, log))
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

#[cfg(test)]
pub(crate) mod tests {
    use super::super::Role;
    use super::*;

    pub fn spec() -> Spec {
        Spec {
            label: "dev.ftll.up".into(),
            role: Role::Up,
            binary: "/Applications/FTLL.app/Contents/MacOS/ftll".into(),
            data_dir: "/Users/me/.ftll-test".into(),
            args: vec!["--listen".into(), "lan".into()],
            env: [
                ("PATH", "/opt/homebrew/bin:/usr/bin:/bin"),
                ("FTLL_MACHINE", "studio"),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect(),
            log: "/Users/me/.ftll-test/logs/dev.ftll.up.log".into(),
        }
    }

    /// A spec whose every string needs escaping somewhere.
    fn awkward() -> Spec {
        Spec {
            label: "dev.ftll.test-1".into(),
            role: Role::Satellite,
            binary: "/opt/my apps/50% & <more>/ftll".into(),
            data_dir: "/home/me/data \"quoted\" $HOME".into(),
            args: vec![
                "--commander".into(),
                "hq.local:7420".into(),
                "--name".into(),
                "it's a \\ back\tslash $5 100%".into(),
            ],
            env: [("PATH", "/a b/bin:/c%d/bin"), ("HOSTNAME", "box")]
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            log: "/home/me/data \"quoted\" $HOME/logs/x 100%.log".into(),
        }
    }

    fn expected(spec: &Spec) -> Installed {
        Installed {
            argv: spec.argv(),
            data_dir: Some(spec.data_dir.clone()),
            log: Some(spec.log.clone()),
            path: spec.env.get("PATH").cloned(),
        }
    }

    #[test]
    fn the_plist_is_the_one_launchd_expects() {
        let text = plist(&spec());
        let want = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">
<plist version=\"1.0\">
<dict>
\t<key>Label</key>
\t<string>dev.ftll.up</string>
\t<key>ProgramArguments</key>
\t<array>
\t\t<string>/Applications/FTLL.app/Contents/MacOS/ftll</string>
\t\t<string>up</string>
\t\t<string>--listen</string>
\t\t<string>lan</string>
\t</array>
\t<key>EnvironmentVariables</key>
\t<dict>
\t\t<key>FTLL_DATA_DIR</key>
\t\t<string>/Users/me/.ftll-test</string>
\t\t<key>FTLL_MACHINE</key>
\t\t<string>studio</string>
\t\t<key>FTLL_SERVICE_LOG</key>
\t\t<string>/Users/me/.ftll-test/logs/dev.ftll.up.log</string>
\t\t<key>NO_COLOR</key>
\t\t<string>1</string>
\t\t<key>PATH</key>
\t\t<string>/opt/homebrew/bin:/usr/bin:/bin</string>
\t</dict>
\t<key>WorkingDirectory</key>
\t<string>/Users/me/.ftll-test</string>
\t<key>StandardOutPath</key>
\t<string>/Users/me/.ftll-test/logs/dev.ftll.up.log</string>
\t<key>StandardErrorPath</key>
\t<string>/Users/me/.ftll-test/logs/dev.ftll.up.log</string>
\t<key>RunAtLoad</key>
\t<true/>
\t<key>KeepAlive</key>
\t<dict>
\t\t<key>SuccessfulExit</key>
\t\t<false/>
\t</dict>
\t<key>ThrottleInterval</key>
\t<integer>5</integer>
\t<key>ProcessType</key>
\t<string>Interactive</string>
</dict>
</plist>
";
        assert_eq!(text, want);
    }

    #[test]
    fn a_plist_reads_back_what_was_written() {
        for spec in [spec(), awkward()] {
            assert_eq!(parse_plist(&plist(&spec)), Some(expected(&spec)));
        }
        assert_eq!(parse_plist("not a plist"), None);
    }

    /// launchd's own parser agrees: `plutil -lint` accepts the file and reads the same values.
    #[cfg(target_os = "macos")]
    #[test]
    fn plutil_accepts_the_plist() {
        let dir = tempfile::tempdir().unwrap();
        for (index, spec) in [spec(), awkward()].iter().enumerate() {
            let path = dir.path().join(format!("{index}.plist"));
            std::fs::write(&path, plist(spec)).unwrap();
            let lint = std::process::Command::new("plutil")
                .arg("-lint")
                .arg(&path)
                .output()
                .unwrap();
            assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
            let json = std::process::Command::new("plutil")
                .args(["-convert", "json", "-o", "-"])
                .arg(&path)
                .output()
                .unwrap();
            let json: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
            assert_eq!(json["Label"], spec.label.as_str());
            assert_eq!(json["ProgramArguments"], serde_json::json!(spec.argv()));
            assert_eq!(
                json["EnvironmentVariables"]["FTLL_DATA_DIR"],
                spec.data_dir.display().to_string()
            );
            assert_eq!(json["StandardOutPath"], spec.log.display().to_string());
            assert_eq!(json["KeepAlive"]["SuccessfulExit"], false);
            assert_eq!(json["RunAtLoad"], true);
        }
    }

    #[test]
    fn the_unit_is_the_one_systemd_expects() {
        let text = unit(&spec());
        let want = "[Unit]
Description=FTLL: ftll up (dev.ftll.up)
Documentation=https://github.com/dan-myles/ftll

[Service]
Type=simple
ExecStart=\"/Applications/FTLL.app/Contents/MacOS/ftll\" \"up\" \"--listen\" \"lan\"
Environment=\"FTLL_DATA_DIR=/Users/me/.ftll-test\"
Environment=\"FTLL_MACHINE=studio\"
Environment=\"FTLL_SERVICE_LOG=/Users/me/.ftll-test/logs/dev.ftll.up.log\"
Environment=\"NO_COLOR=1\"
Environment=\"PATH=/opt/homebrew/bin:/usr/bin:/bin\"
WorkingDirectory=/Users/me/.ftll-test
StandardOutput=append:/Users/me/.ftll-test/logs/dev.ftll.up.log
StandardError=append:/Users/me/.ftll-test/logs/dev.ftll.up.log
Restart=on-failure
RestartSec=2
TimeoutStopSec=20

[Install]
WantedBy=default.target
";
        assert_eq!(text, want);
    }

    #[test]
    fn a_unit_reads_back_what_was_written() {
        for spec in [spec(), awkward()] {
            assert_eq!(parse_unit(&unit(&spec)), Some(expected(&spec)));
        }
        assert_eq!(parse_unit("[Unit]\n"), None);
    }

    /// The rules of systemd's unit syntax (systemd.syntax(7), systemd.service(5), systemd.exec(5))
    /// that a unit can break, checked on the text. There is no `systemd-analyze` on macOS and no
    /// container runtime on this machine, so this stands in for `systemd-analyze verify`.
    #[test]
    fn the_unit_keeps_to_systemd_syntax() {
        let known: &[(&str, &[&str])] = &[
            ("Unit", &["Description", "Documentation"]),
            (
                "Service",
                &[
                    "Type",
                    "ExecStart",
                    "Environment",
                    "WorkingDirectory",
                    "StandardOutput",
                    "StandardError",
                    "Restart",
                    "RestartSec",
                    "TimeoutStopSec",
                ],
            ),
            ("Install", &["WantedBy"]),
        ];
        for spec in [spec(), awkward()] {
            let text = unit(&spec);
            let mut section = None;
            let mut seen = Vec::new();
            for line in text.lines() {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                    let keys = known.iter().find(|(known, _)| *known == name);
                    assert!(keys.is_some(), "unknown section [{name}]");
                    section = keys.map(|(_, keys)| *keys);
                    seen.push(name.to_owned());
                    continue;
                }
                let (key, value) = line.split_once('=').expect("key=value");
                let keys = section.expect("a key before any section");
                assert!(keys.contains(&key), "{key} in the wrong section");
                // Every `%` is a specifier; the only one a unit of ours uses is `%%`.
                let unpaired = value.replace("%%", "");
                assert!(!unpaired.contains('%'), "a lone % in {line}");
                assert!(!value.ends_with('\\'), "a continuation in {line}");
                match key {
                    "Type" => assert_eq!(value, "simple"),
                    "Restart" => assert_eq!(value, "on-failure"),
                    "RestartSec" | "TimeoutStopSec" => assert!(value.parse::<u32>().is_ok()),
                    "ExecStart" => {
                        let words = unit_words(value, true);
                        assert!(
                            Path::new(&words[0]).is_absolute(),
                            "ExecStart needs an absolute path"
                        );
                        assert_eq!(words, spec.argv());
                        // Outside quotes there is only the space between words.
                        let mut quoted = false;
                        let mut escaped = false;
                        for c in value.chars() {
                            match c {
                                _ if escaped => escaped = false,
                                '\\' => escaped = true,
                                '"' => quoted = !quoted,
                                c => assert!(quoted || c == ' ', "{c:?} outside quotes in {line}"),
                            }
                        }
                        assert!(!quoted);
                    }
                    "Environment" => {
                        let words = unit_words(value, false);
                        assert_eq!(words.len(), 1);
                        let (name, _) = words[0].split_once('=').expect("NAME=value");
                        assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                    }
                    "WorkingDirectory" => assert!(value.starts_with('/')),
                    "StandardOutput" | "StandardError" => {
                        let path = value.strip_prefix("append:").expect("append:PATH");
                        assert!(path.starts_with('/'));
                    }
                    "WantedBy" => assert_eq!(value, "default.target"),
                    _ => {}
                }
            }
            assert_eq!(seen, ["Unit", "Service", "Install"]);
        }
    }

    #[test]
    fn the_tail_starts_at_the_right_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let tail = |text: &str, lines: usize| {
            std::fs::write(&path, text).unwrap();
            let mut file = std::fs::File::open(&path).unwrap();
            let start = tail_start(&mut file, lines).unwrap() as usize;
            text[start..].to_owned()
        };
        assert_eq!(tail("a\nb\nc\n", 2), "b\nc\n");
        assert_eq!(tail("a\nb\nc", 2), "b\nc");
        assert_eq!(tail("a\nb\nc\n", 10), "a\nb\nc\n");
        assert_eq!(tail("a\nb\nc\n", 0), "");
        assert_eq!(tail("", 3), "");
        // Across blocks.
        let long: String = (0..10_000).map(|n| format!("line {n}\n")).collect();
        assert_eq!(tail(&long, 3), "line 9997\nline 9998\nline 9999\n");
    }

    #[test]
    fn files_are_written_whole_and_folders_private() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agents/x.plist");
        write_atomically(&file, b"one").unwrap();
        write_atomically(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        let private = dir.path().join("a/b");
        make_private_dir(&private).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&private).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o644);
        }
    }
}
