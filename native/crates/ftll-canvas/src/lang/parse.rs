//! Lines into tokens, and tokens into raw values, before the catalog says what they mean.

/// A unit after a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    None,
    Pt,
    Pct,
    Ms,
    S,
    Deg,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// Ids, paths, kinds, keywords and tokens: `east.l`, `strand`, `left`.
    Word(String),
    Str(String),
    Num(f32, Unit),
    /// `{...}`, without the braces.
    Expr(String),
    /// `@source:id.field`, without the `@`.
    Live(String),
    /// `$name`, without the `$`.
    Param(String),
    Eq,
    Arrow,
    Comma,
    Colon,
    Plus,
    LParen,
    RParen,
}

/// A token and where it sits in the line, in bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Spanned {
    pub tok: Tok,
    pub at: (usize, usize),
}

pub fn tokens(line: &str) -> Result<Vec<Spanned>, String> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let tok = match c {
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'#' => break,
            b'"' => {
                i += 1;
                let mut s = String::new();
                loop {
                    match b.get(i) {
                        None => return Err("A string needs its closing \".".into()),
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(b'\\') => {
                            match b.get(i + 1) {
                                Some(b'n') => s.push('\n'),
                                Some(b'"') => s.push('"'),
                                Some(b'\\') => s.push('\\'),
                                _ => return Err("Use \\\", \\\\ or \\n in a string.".into()),
                            }
                            i += 2;
                        }
                        Some(_) => {
                            let ch = line[i..].chars().next().unwrap_or(' ');
                            s.push(ch);
                            i += ch.len_utf8();
                        }
                    }
                }
                Tok::Str(s)
            }
            b'{' => {
                let mut depth = 0;
                let mut j = i;
                loop {
                    match b.get(j) {
                        None => return Err("An expression needs its closing }.".into()),
                        Some(b'{') => depth += 1,
                        Some(b'}') => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let src = line[i + 1..j].trim().to_owned();
                i = j + 1;
                Tok::Expr(src)
            }
            b'@' | b'$' => {
                i += 1;
                while b
                    .get(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"_-:./".contains(c))
                {
                    i += 1;
                }
                // A trailing `.` or `:` belongs to what follows, not to the name.
                let text = line[start + 1..i].to_owned();
                if c == b'@' {
                    Tok::Live(text)
                } else {
                    Tok::Param(text)
                }
            }
            b'=' => {
                i += 1;
                Tok::Eq
            }
            b',' => {
                i += 1;
                Tok::Comma
            }
            b':' => {
                i += 1;
                Tok::Colon
            }
            b'+' => {
                i += 1;
                Tok::Plus
            }
            b'(' => {
                i += 1;
                Tok::LParen
            }
            b')' => {
                i += 1;
                Tok::RParen
            }
            b'-' if b.get(i + 1) == Some(&b'>') => {
                i += 2;
                Tok::Arrow
            }
            b'-' | b'.' | b'0'..=b'9'
                if c.is_ascii_digit()
                    || b.get(i + 1)
                        .is_some_and(|n| n.is_ascii_digit() || (c == b'-' && *n == b'.')) =>
            {
                i += 1;
                while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                    i += 1;
                }
                let value: f32 = line[start..i]
                    .parse()
                    .map_err(|_| format!("`{}` isn't a number.", &line[start..i]))?;
                let unit_start = i;
                while b.get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%') {
                    i += 1;
                }
                let unit = match &line[unit_start..i] {
                    "" => Unit::None,
                    "pt" => Unit::Pt,
                    "%" => Unit::Pct,
                    "ms" => Unit::Ms,
                    "s" => Unit::S,
                    "deg" => Unit::Deg,
                    other => return Err(format!("`{other}` isn't a unit; use pt, %, ms, s or deg.")),
                };
                if !value.is_finite() || value.abs() > 1.0e6 {
                    return Err("Numbers stay within a million.".into());
                }
                Tok::Num(value, unit)
            }
            b'-' if out.is_empty() => {
                i += 1;
                Tok::Word("-".into())
            }
            c if c.is_ascii_alphabetic() || c == b'_' || c == b'.' => {
                i += 1;
                while b
                    .get(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"_-./>".contains(c))
                {
                    // `a->` is `a` then `->`.
                    if b[i] == b'-' && b.get(i + 1) == Some(&b'>') {
                        break;
                    }
                    i += 1;
                }
                Tok::Word(line[start..i].to_owned())
            }
            _ => {
                let ch = line[i..].chars().next().unwrap_or('?');
                return Err(format!("`{ch}` has no meaning here. {QUOTE}"));
            }
        };
        out.push(Spanned { tok, at: (start, i) });
    }
    Ok(out)
}

/// A value as written, before a prop's kind reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Raw {
    Num(f32, Unit),
    Str(String),
    Word(String),
    /// `node:pin+dx,dy` or `node:42%`.
    Ref {
        node: String,
        spot: Spot,
        dx: f32,
        dy: f32,
    },
    /// `a:b` that isn't a reference: a queue key, an open target.
    Key(String),
    Expr(String),
    Live(String),
    Param(String),
    List(Vec<Raw>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Pin(String),
    Along(f32),
}

/// Reads tokens into values.
pub struct Cursor<'a> {
    pub toks: &'a [Spanned],
    pub at: usize,
}

impl Cursor<'_> {
    pub fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at).map(|t| &t.tok)
    }

    pub fn peek2(&self) -> Option<&Tok> {
        self.toks.get(self.at + 1).map(|t| &t.tok)
    }

    pub fn next(&mut self) -> Option<&Tok> {
        let t = self.toks.get(self.at).map(|t| &t.tok);
        self.at += 1;
        t
    }

    pub fn done(&self) -> bool {
        self.at >= self.toks.len()
    }

    /// The byte span from token `from` up to the cursor.
    pub fn span(&self, from: usize) -> (usize, usize) {
        let start = self.toks.get(from).map_or(0, |t| t.at.0);
        let end = self.toks.get(self.at.saturating_sub(1)).map_or(start, |t| t.at.1);
        (start, end)
    }

    /// One value, or a comma list of them.
    pub fn value(&mut self) -> Result<Raw, String> {
        let first = self.item()?;
        if self.peek() != Some(&Tok::Comma) {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.peek() == Some(&Tok::Comma) {
            self.at += 1;
            items.push(self.item()?);
            if items.len() > ftll_protocol::canvas::MAX_LIST {
                return Err("A list holds at most 256 items.".into());
            }
        }
        Ok(Raw::List(items))
    }

    fn item(&mut self) -> Result<Raw, String> {
        let raw = match self.next().cloned() {
            Some(Tok::Num(v, u)) => Raw::Num(v, u),
            Some(Tok::Str(s)) => Raw::Str(s),
            Some(Tok::Expr(e)) => Raw::Expr(e),
            Some(Tok::Live(l)) => Raw::Live(l),
            Some(Tok::Param(p)) => Raw::Param(p),
            Some(Tok::Word(w)) if self.peek() == Some(&Tok::Colon) => {
                self.at += 1;
                match self.next().cloned() {
                    Some(Tok::Num(v, Unit::Pct)) => {
                        let (dx, dy) = self.offset()?;
                        Raw::Ref {
                            node: w,
                            spot: Spot::Along(v / 100.0),
                            dx,
                            dy,
                        }
                    }
                    Some(Tok::Word(pin)) if crate::catalog::PINS.contains(&pin.as_str()) => {
                        let (dx, dy) = self.offset()?;
                        Raw::Ref {
                            node: w,
                            spot: Spot::Pin(pin),
                            dx,
                            dy,
                        }
                    }
                    // `go:b-24,0`: a pin with a negative offset reads as one word.
                    Some(Tok::Word(rest))
                        if rest.split_once('-').is_some_and(|(pin, dx)| {
                            crate::catalog::PINS.contains(&pin) && dx.parse::<f32>().is_ok()
                        }) && self.peek() == Some(&Tok::Comma) =>
                    {
                        let (pin, dx) = rest.split_once('-').unwrap_or_default();
                        let dx = -dx.parse::<f32>().unwrap_or(0.0);
                        self.at += 1;
                        let dy = match self.next() {
                            Some(Tok::Num(v, Unit::None | Unit::Pt)) => *v,
                            _ => return Err("An offset is +dx,dy in points.".into()),
                        };
                        Raw::Ref {
                            node: w,
                            spot: Spot::Pin(pin.to_owned()),
                            dx,
                            dy,
                        }
                    }
                    Some(Tok::Word(rest)) => self.key(format!("{w}:{rest}")),
                    // `api:"API schema"`: an item with its label.
                    Some(Tok::Str(label)) => Raw::Key(format!("{w}:{label}")),
                    Some(Tok::Num(v, Unit::None)) => self.key(format!("{w}:{v}")),
                    _ => {
                        return Err(format!(
                            "`{w}:` needs a pin ({}) or a share.",
                            crate::catalog::PINS.join(" ")
                        ));
                    }
                }
            }
            Some(Tok::Word(w)) => Raw::Word(w),
            Some(other) => return Err(format!("A value can't start with {other:?}. {QUOTE}")),
            None => return Err("A value is missing.".into()),
        };
        Ok(raw)
    }

    /// The rest of a key with more segments: `approval:thread:id`.
    fn key(&mut self, mut key: String) -> Raw {
        while self.peek() == Some(&Tok::Colon) {
            match self.peek2().cloned() {
                Some(Tok::Word(w)) => key.push_str(&format!(":{w}")),
                Some(Tok::Num(v, Unit::None)) => key.push_str(&format!(":{v}")),
                _ => break,
            }
            self.at += 2;
        }
        Raw::Key(key)
    }

    /// `+dx,dy` or `-dx,dy` after a reference.
    fn offset(&mut self) -> Result<(f32, f32), String> {
        match self.peek() {
            Some(Tok::Plus) => self.at += 1,
            // `-8,4` reads as a negative number.
            Some(Tok::Num(v, Unit::None | Unit::Pt)) if *v < 0.0 => {}
            _ => return Ok((0.0, 0.0)),
        }
        let dx = match self.next() {
            Some(Tok::Num(v, Unit::None | Unit::Pt)) => *v,
            _ => return Err("An offset is +dx,dy in points.".into()),
        };
        if self.next() != Some(&Tok::Comma) {
            return Err("An offset is +dx,dy in points.".into());
        }
        let dy = match self.next() {
            Some(Tok::Num(v, Unit::None | Unit::Pt)) => *v,
            _ => return Err("An offset is +dx,dy in points.".into()),
        };
        Ok((dx, dy))
    }
}

/// The usual cause of a stray character: a value with a space or an apostrophe left unquoted.
const QUOTE: &str = "A value with spaces or an apostrophe goes in double quotes: waits=\"Sam's review\".";
