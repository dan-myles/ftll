//! The token-only source lint. It walks a crate's `src/**/*.rs`, skipping the token layer, and
//! reports every line that styles something by hand. A line may opt out with a trailing
//! `// design: <reason>`; the report lists every opt-out so a reviewer sees them.

use std::fmt;
use std::path::{Path, PathBuf};

/// What the lint forbids outside the token layer, and why each is one.
pub const FORBIDDEN: &[(&str, &str)] = &[
    ("oklch(", "a colour"),
    ("oklcha(", "a colour"),
    ("hex(", "a colour"),
    ("Color::rgb", "a colour"),
    ("Color::WHITE", "a colour"),
    ("Color::BLACK", "a colour"),
    ("rune::tok", "Rune's own tokens"),
    ("Kit::neutral", "rune-kit's unthemed look"),
    (".backdrop_blur(", "a blur"),
    (".system_material(", "a native material"),
    (".blur(", "a blur"),
    ("Transition::blur", "an animated blur"),
    (".blur_motion(", "an animated blur"),
    (".box_shadow(", "a shadow"),
    (".shadow(", "a shadow"),
    ("Shadow {", "a shadow"),
    (".border_gradient(", "a rim"),
    ("gradient(", "a gradient"),
    ("Spring::new(", "a spring"),
    ("TextStyle::new(", "a type style"),
    (".text_case(", "capitals outside `label()`"),
    (".tracking(", "tracking outside `label()`"),
    ("effect(", "an effect slot outside `theme::dither`"),
    (".pixels(", "a CPU image outside `theme::dither`"),
];

const OPT_OUT: &str = "// design:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub file: PathBuf,
    pub line: usize,
    pub what: &'static str,
    pub text: String,
}

impl fmt::Display for Hit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.file.display(),
            self.line,
            self.text.trim(),
            self.what
        )
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub violations: Vec<Hit>,
    pub opt_outs: Vec<Hit>,
    pub files: usize,
}

/// Lints `crate_dir/src`, skipping any path under it that starts with one of `token_layer`
/// (relative to `src`, such as `"theme/"`).
pub fn lint_crate(crate_dir: &Path, token_layer: &[&str]) -> std::io::Result<Report> {
    let src = crate_dir.join("src");
    let mut files = Vec::new();
    collect(&src, &mut files)?;
    files.sort();
    let mut report = Report::default();
    for file in files {
        let rel = file
            .strip_prefix(&src)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if token_layer.iter().any(|t| rel.starts_with(t)) {
            continue;
        }
        report.files += 1;
        let text = std::fs::read_to_string(&file)?;
        lint_text(&file, &text, &mut report);
    }
    Ok(report)
}

/// Lints one file's text into `report`.
pub fn lint_text(file: &Path, text: &str, report: &mut Report) {
    for (i, raw) in text.lines().enumerate() {
        let code = code_part(raw);
        let Some(what) = offence(code) else { continue };
        let hit = Hit {
            file: file.to_path_buf(),
            line: i + 1,
            what,
            text: raw.to_string(),
        };
        if raw.contains(OPT_OUT) {
            report.opt_outs.push(hit)
        } else {
            report.violations.push(hit)
        }
    }
}

fn code_part(line: &str) -> &str {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return "";
    }
    match line.find(" //") {
        Some(at) => &line[..at],
        None => line,
    }
}

fn offence(code: &str) -> Option<&'static str> {
    if let Some((_, what)) = FORBIDDEN.iter().find(|(p, _)| code.contains(p)) {
        return Some(what);
    }
    if literal(code, ".radius(") {
        return Some("a radius off the scale");
    }
    literal(code, ".alpha(").then_some("an alpha outside `theme::tint`")
}

/// `call` given a number written out.
fn literal(code: &str, call: &str) -> bool {
    code.match_indices(call).any(|(at, m)| {
        code[at + m.len()..]
            .trim_start()
            .starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
    })
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}
