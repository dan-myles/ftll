//! Canvas expressions: arithmetic, comparisons, a choice and a fixed set of functions over `t`,
//! `i`, `n`, `u`, `w`, `h` and live numbers. Compiled once to a flat stack program of at most
//! [`MAX_EXPR_OPS`] instructions; evaluating one can't loop, allocate, read or fail.

use ftll_protocol::canvas::{Binding, MAX_EXPR, MAX_EXPR_OPS, Source};

/// The values an expression may read, besides live numbers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Vars {
    /// Seconds since the node entered or last changed.
    pub t: f32,
    /// The item's index, the item count, and `i / n`.
    pub i: f32,
    pub n: f32,
    pub u: f32,
    /// The node's size in points.
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Var {
    T,
    I,
    N,
    U,
    W,
    H,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Func {
    Sin,
    Cos,
    Tan,
    Abs,
    Min,
    Max,
    Clamp,
    Floor,
    Fract,
    Sqrt,
    Pow,
    Lerp,
    Step,
    Smooth,
    Noise,
    Hash,
    Ease,
}

impl Func {
    fn named(name: &str) -> Option<(Func, std::ops::RangeInclusive<usize>)> {
        Some(match name {
            "sin" => (Func::Sin, 1..=1),
            "cos" => (Func::Cos, 1..=1),
            "tan" => (Func::Tan, 1..=1),
            "abs" => (Func::Abs, 1..=1),
            "min" => (Func::Min, 2..=2),
            "max" => (Func::Max, 2..=2),
            "clamp" => (Func::Clamp, 3..=3),
            "floor" => (Func::Floor, 1..=1),
            "fract" => (Func::Fract, 1..=1),
            "sqrt" => (Func::Sqrt, 1..=1),
            "pow" => (Func::Pow, 2..=2),
            "lerp" | "mix" => (Func::Lerp, 3..=3),
            "step" => (Func::Step, 2..=2),
            "smooth" => (Func::Smooth, 3..=3),
            "noise" => (Func::Noise, 1..=3),
            "hash" => (Func::Hash, 1..=1),
            "ease" => (Func::Ease, 2..=2),
            _ => return None,
        })
    }
}

/// The easings `ease(name, x)` knows, by the number its name compiles to.
const EASINGS: [&str; 4] = ["in", "out", "inout", "spring"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ins {
    Const(f32),
    Var(Var),
    Live(u8),
    Neg,
    Not,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Choose,
    Call(Func, u8),
}

/// A compiled expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    code: Vec<Ins>,
    /// The live numbers it reads, in the order [`Program::eval`] takes their values.
    pub bindings: Vec<Binding>,
    /// Whether it reads `t`, so a node using it moves.
    pub moves: bool,
}

impl Program {
    /// Compiles `src`, refusing anything outside the language or its bounds.
    pub fn compile(src: &str) -> Result<Program, String> {
        if src.len() > MAX_EXPR {
            return Err(format!("An expression has at most {MAX_EXPR} bytes."));
        }
        let mut p = Parser {
            s: src.as_bytes(),
            at: 0,
            out: Program {
                code: Vec::new(),
                bindings: Vec::new(),
                moves: false,
            },
            depth: 0,
        };
        p.expr(0)?;
        p.ws();
        if p.at != p.s.len() {
            return Err(format!("Unexpected `{}` in the expression.", &src[p.at..]));
        }
        if p.out.code.len() > MAX_EXPR_OPS {
            return Err(format!("An expression has at most {MAX_EXPR_OPS} operations."));
        }
        Ok(p.out)
    }

    /// The value for one item. `live` holds the current value of each of [`Program::bindings`];
    /// a missing one reads 0. Never fails: a division by zero or an overflow gives 0.
    pub fn eval(&self, v: &Vars, live: &[f32]) -> f32 {
        let mut stack = [0f32; MAX_EXPR_OPS];
        let mut sp = 0usize;
        macro_rules! pop {
            () => {{
                sp -= 1;
                stack[sp]
            }};
        }
        for ins in &self.code {
            let value = match *ins {
                Ins::Const(c) => c,
                Ins::Var(var) => match var {
                    Var::T => v.t,
                    Var::I => v.i,
                    Var::N => v.n,
                    Var::U => v.u,
                    Var::W => v.w,
                    Var::H => v.h,
                },
                Ins::Live(k) => live.get(k as usize).copied().unwrap_or(0.0),
                Ins::Neg => -pop!(),
                Ins::Not => f32::from(pop!() == 0.0),
                Ins::Choose => {
                    let (no, yes, cond) = (pop!(), pop!(), pop!());
                    if cond != 0.0 { yes } else { no }
                }
                Ins::Call(f, argc) => {
                    let mut args = [0f32; 3];
                    for k in (0..argc as usize).rev() {
                        args[k] = pop!();
                    }
                    call(f, argc, args)
                }
                binary => {
                    let (b, a) = (pop!(), pop!());
                    match binary {
                        Ins::Add => a + b,
                        Ins::Sub => a - b,
                        Ins::Mul => a * b,
                        Ins::Div => a / b,
                        Ins::Rem => a % b,
                        Ins::Pow => a.powf(b),
                        Ins::Lt => f32::from(a < b),
                        Ins::Gt => f32::from(a > b),
                        Ins::Le => f32::from(a <= b),
                        Ins::Ge => f32::from(a >= b),
                        Ins::Eq => f32::from(a == b),
                        Ins::Ne => f32::from(a != b),
                        Ins::And => f32::from(a != 0.0 && b != 0.0),
                        Ins::Or => f32::from(a != 0.0 || b != 0.0),
                        _ => 0.0,
                    }
                }
            };
            stack[sp] = value;
            sp += 1;
        }
        let out = if sp > 0 { stack[sp - 1] } else { 0.0 };
        if out.is_finite() { out } else { 0.0 }
    }

    /// Instructions, for the frame budget.
    pub fn cost(&self) -> usize {
        self.code.len()
    }
}

fn call(f: Func, argc: u8, a: [f32; 3]) -> f32 {
    match f {
        Func::Sin => a[0].sin(),
        Func::Cos => a[0].cos(),
        Func::Tan => a[0].tan(),
        Func::Abs => a[0].abs(),
        Func::Min => a[0].min(a[1]),
        Func::Max => a[0].max(a[1]),
        Func::Clamp => a[0].clamp(a[1].min(a[2]), a[2].max(a[1])),
        Func::Floor => a[0].floor(),
        Func::Fract => a[0].fract(),
        Func::Sqrt => a[0].max(0.0).sqrt(),
        Func::Pow => a[0].powf(a[1]),
        Func::Lerp => a[0] + (a[1] - a[0]) * a[2],
        Func::Step => f32::from(a[1] >= a[0]),
        Func::Smooth => {
            let x = ((a[2] - a[0]) / (a[1] - a[0])).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        }
        Func::Noise => noise(
            a[0],
            if argc > 1 { a[1] } else { 0.0 },
            if argc > 2 { a[2] } else { 0.0 },
        ),
        Func::Hash => hash(a[0], 0.0, 0.0),
        Func::Ease => ease(a[0] as usize, a[1]),
    }
}

/// One of [`EASINGS`] over 0..1.
pub fn ease(kind: usize, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match kind {
        0 => x * x * x,
        1 => 1.0 - (1.0 - x).powi(3),
        2 => {
            if x < 0.5 {
                4.0 * x * x * x
            } else {
                1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
            }
        }
        // Critically damped: the house never overshoots.
        _ => 1.0 - (1.0 + 6.0 * x) * (-6.0 * x).exp(),
    }
}

/// A repeatable pseudo-random 0..1 for a point.
pub fn hash(x: f32, y: f32, z: f32) -> f32 {
    let mut h = (x.to_bits() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y.to_bits() as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z.to_bits() as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn lattice(x: f32, y: f32, z: f32) -> f32 {
    hash(x.floor(), y.floor(), z.floor())
}

/// Smooth value noise in 0..1.
pub fn noise(x: f32, y: f32, z: f32) -> f32 {
    let (fx, fy, fz) = (x - x.floor(), y - y.floor(), z - z.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy, sz) = (s(fx), s(fy), s(fz));
    let mut c = [0f32; 8];
    for (k, v) in c.iter_mut().enumerate() {
        let (dx, dy, dz) = ((k & 1) as f32, ((k >> 1) & 1) as f32, ((k >> 2) & 1) as f32);
        *v = lattice(x + dx, y + dy, z + dz);
    }
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x0 = l(c[0], c[1], sx);
    let x1 = l(c[2], c[3], sx);
    let x2 = l(c[4], c[5], sx);
    let x3 = l(c[6], c[7], sx);
    l(l(x0, x1, sy), l(x2, x3, sy), sz)
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    out: Program,
    depth: u8,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.at).copied()
    }

    fn eat(&mut self, token: &str) -> bool {
        self.ws();
        if self.s[self.at..].starts_with(token.as_bytes()) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    fn emit(&mut self, ins: Ins) -> Result<(), String> {
        if self.out.code.len() >= MAX_EXPR_OPS {
            return Err(format!("An expression has at most {MAX_EXPR_OPS} operations."));
        }
        self.out.code.push(ins);
        Ok(())
    }

    /// Precedence climbing: `?:` 1, `||` 2, `&&` 3, comparisons 4, `+ -` 5, `* / %` 6, `^` 7.
    fn expr(&mut self, min: u8) -> Result<(), String> {
        self.depth += 1;
        if self.depth > 24 {
            return Err("The expression nests too deep.".into());
        }
        self.unary()?;
        loop {
            let (prec, ins, len) = match self.peek() {
                Some(b'?') if min <= 1 => {
                    self.at += 1;
                    self.expr(2)?;
                    if !self.eat(":") {
                        return Err("A `?` needs its `:`.".into());
                    }
                    self.expr(1)?;
                    self.emit(Ins::Choose)?;
                    continue;
                }
                Some(b'|') if self.s.get(self.at + 1) == Some(&b'|') => (2, Ins::Or, 2),
                Some(b'&') if self.s.get(self.at + 1) == Some(&b'&') => (3, Ins::And, 2),
                Some(b'<') if self.s.get(self.at + 1) == Some(&b'=') => (4, Ins::Le, 2),
                Some(b'>') if self.s.get(self.at + 1) == Some(&b'=') => (4, Ins::Ge, 2),
                Some(b'=') if self.s.get(self.at + 1) == Some(&b'=') => (4, Ins::Eq, 2),
                Some(b'!') if self.s.get(self.at + 1) == Some(&b'=') => (4, Ins::Ne, 2),
                Some(b'<') => (4, Ins::Lt, 1),
                Some(b'>') => (4, Ins::Gt, 1),
                Some(b'+') => (5, Ins::Add, 1),
                Some(b'-') => (5, Ins::Sub, 1),
                Some(b'*') => (6, Ins::Mul, 1),
                Some(b'/') => (6, Ins::Div, 1),
                Some(b'%') => (6, Ins::Rem, 1),
                Some(b'^') => (7, Ins::Pow, 1),
                _ => break,
            };
            if prec < min {
                break;
            }
            self.at += len;
            // `^` is right-associative; the rest left.
            self.expr(if ins == Ins::Pow { prec } else { prec + 1 })?;
            self.emit(ins)?;
        }
        self.depth -= 1;
        Ok(())
    }

    fn unary(&mut self) -> Result<(), String> {
        if self.eat("-") {
            self.unary()?;
            return self.emit(Ins::Neg);
        }
        if self.eat("!") {
            self.unary()?;
            return self.emit(Ins::Not);
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<(), String> {
        match self.peek() {
            Some(b'(') => {
                self.at += 1;
                self.expr(0)?;
                if !self.eat(")") {
                    return Err("A `(` needs its `)`.".into());
                }
                Ok(())
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.at;
                while self
                    .s
                    .get(self.at)
                    .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
                {
                    self.at += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.at]).unwrap_or("");
                let value: f32 = text.parse().map_err(|_| format!("`{text}` isn't a number."))?;
                self.emit(Ins::Const(value))
            }
            Some(b'@') => {
                let start = self.at + 1;
                self.at += 1;
                while self
                    .s
                    .get(self.at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"_-:./".contains(c))
                {
                    self.at += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.at]).unwrap_or("");
                let binding = binding(text)?;
                let k = match self.out.bindings.iter().position(|b| *b == binding) {
                    Some(k) => k,
                    None => {
                        if self.out.bindings.len() >= 8 {
                            return Err("An expression reads at most 8 live values.".into());
                        }
                        self.out.bindings.push(binding);
                        self.out.bindings.len() - 1
                    }
                };
                self.emit(Ins::Live(k as u8))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.at;
                while self.s.get(self.at).is_some_and(u8::is_ascii_alphanumeric) {
                    self.at += 1;
                }
                let name = std::str::from_utf8(&self.s[start..self.at]).unwrap_or("");
                if self.eat("(") {
                    let Some((func, arity)) = Func::named(name) else {
                        return Err(format!("`{name}` isn't a canvas function."));
                    };
                    let mut argc = 0usize;
                    if func == Func::Ease {
                        self.ws();
                        let s = self.at;
                        while self.s.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
                            self.at += 1;
                        }
                        let kind = std::str::from_utf8(&self.s[s..self.at]).unwrap_or("");
                        let Some(k) = EASINGS.iter().position(|e| *e == kind) else {
                            return Err(format!("ease takes one of {}.", EASINGS.join(", ")));
                        };
                        self.emit(Ins::Const(k as f32))?;
                        argc = 1;
                        if !self.eat(",") {
                            return Err("ease takes a name and a value.".into());
                        }
                    }
                    if !self.eat(")") {
                        loop {
                            self.expr(0)?;
                            argc += 1;
                            if self.eat(")") {
                                break;
                            }
                            if !self.eat(",") {
                                return Err(format!("`{name}(` needs its `)`."));
                            }
                        }
                    }
                    if !arity.contains(&argc) {
                        return Err(format!("`{name}` takes {} values.", arity.end()));
                    }
                    return self.emit(Ins::Call(func, argc as u8));
                }
                let var = match name {
                    "t" => {
                        self.out.moves = true;
                        Var::T
                    }
                    "i" => Var::I,
                    "n" => Var::N,
                    "u" => Var::U,
                    "w" => Var::W,
                    "h" => Var::H,
                    "pi" => return self.emit(Ins::Const(std::f32::consts::PI)),
                    "tau" => return self.emit(Ins::Const(std::f32::consts::TAU)),
                    _ => return Err(format!("`{name}` isn't something an expression can read.")),
                };
                self.emit(Ins::Var(var))
            }
            Some(c) => Err(format!("Unexpected `{}` in the expression.", c as char)),
            None => Err("The expression ends too soon.".into()),
        }
    }
}

/// `source:id.field`, as after an `@`.
pub fn binding(text: &str) -> Result<Binding, String> {
    let Some((source, rest)) = text.split_once(':') else {
        return Err(format!("`@{text}` needs a source: @machine:forge.load."));
    };
    let Some(source) = ftll_protocol::canvas::Source::ALL
        .into_iter()
        .find(|s| s.name() == source)
    else {
        let all: Vec<&str> = Source::ALL.iter().map(|s| s.name()).collect();
        return Err(format!(
            "`{source}` isn't a live source; use one of {}.",
            all.join(", ")
        ));
    };
    let (id, field) = match rest.rsplit_once('.') {
        Some((id, field)) if source.fields().contains(&field) => (id, field),
        _ => {
            return Err(format!(
                "@{} reads one of {}.",
                source.name(),
                source.fields().join(", ")
            ));
        }
    };
    if id.is_empty() || id.len() > 128 {
        return Err("A live value names an id of 1 to 128 bytes.".into());
    }
    Ok(Binding {
        source,
        id: id.to_owned(),
        field: field.to_owned(),
    })
}
