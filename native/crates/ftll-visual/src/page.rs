//! The documents a visual becomes: the one Blitz renders for a theme, and the page the browser
//! opens. Both are FTLL's tokens, then its stylesheet, then the agent's own styles and body, so
//! the agent's CSS wins where it says something and FTLL's shows everywhere else.

use crate::sanitize::Clean;

/// FTLL's stylesheet for visuals: what classes mean, on the token variables.
pub const SHEET: &str = include_str!("../assets/ftll.css");
/// The tokens for each theme, generated from `ftll-design` (`theme::visual::css_tokens`).
pub const TOKENS_DARK: &str = include_str!("../assets/tokens-dark.css");
pub const TOKENS_LIGHT: &str = include_str!("../assets/tokens-light.css");

/// The policy the browser page is served under: nothing runs, nothing loads from anywhere, the
/// page can't be framed or navigated by a form.
pub const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src 'self'; \
form-action 'none'; frame-ancestors 'none'; base-uri 'none'";

/// FTLL's faces for the browser page, served beside it ([`FONTS_PATH`]).
pub const SANS: &[u8] = include_bytes!("../../ftll-design/assets/fonts/SpaceGrotesk-Variable.ttf");
pub const MONO: &[u8] = include_bytes!("../../ftll-design/assets/fonts/JetBrainsMono-Variable.ttf");
/// Where a page finds the fonts, relative to the server's root.
pub const FONTS_PATH: &str = "/visual/fonts/";

/// The font served at `path`, when it is one of FTLL's.
pub fn font(path: &str) -> Option<&'static [u8]> {
    match path.strip_prefix(FONTS_PATH)? {
        "space-grotesk.ttf" | "geist.ttf" => Some(SANS),
        "jetbrains-mono.ttf" | "geist-mono.ttf" => Some(MONO),
        _ => None,
    }
}

/// A visual's theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn tokens(self) -> &'static str {
        match self {
            Theme::Dark => TOKENS_DARK,
            Theme::Light => TOKENS_LIGHT,
        }
    }

    pub fn dark(self) -> bool {
        self == Theme::Dark
    }

    /// The tokens as `(name, value)`, such as `("--ink", "#ebebeb")`.
    pub fn vars(self) -> Vec<(&'static str, &'static str)> {
        let tokens = self.tokens();
        let Some(open) = tokens.find('{') else {
            return Vec::new();
        };
        let close = tokens.rfind('}').unwrap_or(tokens.len());
        tokens[open + 1..close]
            .split(';')
            .filter_map(|decl| {
                let (name, value) = decl.split_once(':')?;
                let name = name.trim();
                name.starts_with("--").then(|| (name, value.trim()))
            })
            .collect()
    }

    /// The token named `name` (without `--`), such as `ink`.
    pub fn var(self, name: &str) -> Option<&'static str> {
        self.vars()
            .into_iter()
            .find(|(n, _)| n.strip_prefix("--") == Some(name))
            .map(|(_, v)| v)
    }
}

/// `text` with every `var(--token)` of FTLL's replaced by its value in `theme`. Blitz hands an
/// inline `<svg>` to usvg as a document of its own, where the page's custom properties don't
/// reach, so an agent's `fill="var(--series-1)"` is resolved here first.
pub fn resolve_vars(text: &str, theme: Theme) -> String {
    if !text.contains("var(--") {
        return text.to_owned();
    }
    let mut vars = theme.vars();
    // Longest first, so `--series-1` never eats the start of `--series-10`.
    vars.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let mut out = text.to_owned();
    for (name, value) in vars {
        out = out.replace(&format!("var({name})"), value);
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The document Blitz renders for `theme`.
pub fn render_document(clean: &Clean, theme: Theme) -> String {
    let doc = format!(
        "<!doctype html><html><head><style>{}</style><style>{SHEET}</style>{}</head><body>{}</body></html>",
        theme.tokens(),
        clean.head,
        clean.body
    );
    resolve_vars(&doc, theme)
}

/// The page the browser opens: the document for `theme` with a title and a viewport, served
/// under [`CSP`] (also set as a header by whoever serves it).
pub fn browser_page(title: &str, body_document: &str) -> String {
    let head = format!(
        "<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{}\"><title>{}</title>\
<style>@font-face {{ font-family: Space Grotesk; src: url({FONTS_PATH}space-grotesk.ttf); font-weight: 300 700; }}\
@font-face {{ font-family: \"JetBrains Mono\"; src: url({FONTS_PATH}jetbrains-mono.ttf); font-weight: 100 800; }}\
body {{ max-width: 960px; margin: 0 auto; }}</style>",
        escape(CSP),
        escape(title)
    );
    body_document.replacen("<head>", &head, 1)
}
