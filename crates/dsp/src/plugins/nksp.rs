//! Lightweight, pure-Rust NKSP-compatible scripting engine for `ZoneSampler`.
//!
//! Compiles `on init`, `on note`, `on release`, and `on controller` callbacks into a compact
//! AST off the audio thread, and executes them with zero heap allocations and a bounded step
//! budget on the audio thread to automate sample start/end, fade in/out, volume, pan, filter
//! (cutoff/resonance/drive), modulation intensity/LFO rate, and the AHDSR volume envelope.

/// Maximum number of scalar variables (`$var`) per script.
pub const MAX_VARS: usize = 64;
/// Maximum modulation slots addressable by script.
pub const MAX_MOD_SLOTS: usize = 8;
/// Instruction budget per callback invocation (prevents infinite loops on the audio thread).
const MAX_STEPS: usize = 4096;

/// Engine parameters automatable from NKSP scripts via `set_engine_par` or `set_param`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptParam {
    Start,
    End,
    FadeIn,
    FadeOut,
    Volume,
    Pan,
    Cutoff,
    Resonance,
    Drive,
    ModAmount,
    LfoRate,
    Curve,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
    Keyswitch,
}

impl ScriptParam {
    pub fn from_name(name: &str) -> Option<Self> {
        let up = name.trim().trim_matches('"').trim_start_matches('$').to_ascii_uppercase();
        match up.as_str() {
            "ENGINE_PAR_START" | "ZONE_PAR_START" | "START" | "SAMPLE_START" => Some(Self::Start),
            "ENGINE_PAR_END" | "ZONE_PAR_END" | "END" | "SAMPLE_END" => Some(Self::End),
            "ENGINE_PAR_FADE_IN" | "ZONE_PAR_FADE_IN" | "FADE_IN" => Some(Self::FadeIn),
            "ENGINE_PAR_FADE_OUT" | "ZONE_PAR_FADE_OUT" | "FADE_OUT" => Some(Self::FadeOut),
            "ENGINE_PAR_VOLUME" | "VOLUME" => Some(Self::Volume),
            "ENGINE_PAR_PAN" | "PAN" => Some(Self::Pan),
            "ENGINE_PAR_CUTOFF" | "CUTOFF" => Some(Self::Cutoff),
            "ENGINE_PAR_RESONANCE" | "RESONANCE" => Some(Self::Resonance),
            "ENGINE_PAR_DRIVE" | "DRIVE" => Some(Self::Drive),
            "ENGINE_PAR_MOD_TARGET_INTENSITY" | "ENGINE_PAR_MOD_AMOUNT" | "MOD_AMOUNT" | "MODULATION" => Some(Self::ModAmount),
            "ENGINE_PAR_LFO_RATE" | "LFO_RATE" => Some(Self::LfoRate),
            "ENGINE_PAR_ATK_CURVE" | "ENGINE_PAR_CURVE" | "CURVE" | "ENV_CURVE" => Some(Self::Curve),
            "ENGINE_PAR_ATTACK" | "ATTACK" => Some(Self::Attack),
            "ENGINE_PAR_HOLD" | "HOLD" => Some(Self::Hold),
            "ENGINE_PAR_DECAY" | "DECAY" => Some(Self::Decay),
            "ENGINE_PAR_SUSTAIN" | "SUSTAIN" => Some(Self::Sustain),
            "ENGINE_PAR_RELEASE" | "RELEASE" => Some(Self::Release),
            "ENGINE_PAR_KEYSWITCH" | "KEYSWITCH" | "KS" => Some(Self::Keyswitch),
            _ => None,
        }
    }
}

/// Live parameter overrides written by an NKSP script.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptOverrides {
    pub start_pct: Option<f32>,
    pub end_pct: Option<f32>,
    pub fade_in_ms: Option<f32>,
    pub fade_out_ms: Option<f32>,
    pub volume_db: Option<f32>,
    pub pan: Option<f32>,
    pub cutoff_hz: Option<f32>,
    pub resonance_pct: Option<f32>,
    pub drive_pct: Option<f32>,
    pub lfo_rate_hz: Option<f32>,
    pub mod_amount: [Option<f32>; MAX_MOD_SLOTS],
    pub curve_pct: Option<f32>,
    pub attack_ms: Option<f32>,
    pub hold_ms: Option<f32>,
    pub decay_ms: Option<f32>,
    pub sustain_pct: Option<f32>,
    pub release_ms: Option<f32>,
    pub keyswitch: Option<u8>,
    pub ignore_note: bool,
}

impl ScriptOverrides {
    pub fn apply(&mut self, param: ScriptParam, value: f32, slot: usize) {
        if !value.is_finite() {
            return;
        }
        match param {
            ScriptParam::Start => self.start_pct = Some(value.clamp(0.0, 99.0)),
            ScriptParam::End => self.end_pct = Some(value.clamp(1.0, 100.0)),
            ScriptParam::FadeIn => self.fade_in_ms = Some(value.clamp(0.0, 5000.0)),
            ScriptParam::FadeOut => self.fade_out_ms = Some(value.clamp(0.0, 5000.0)),
            ScriptParam::Volume => self.volume_db = Some(value.clamp(-48.0, 12.0)),
            ScriptParam::Pan => self.pan = Some(value.clamp(-100.0, 100.0)),
            ScriptParam::Cutoff => self.cutoff_hz = Some(value.clamp(20.0, 20_000.0)),
            ScriptParam::Resonance => self.resonance_pct = Some(value.clamp(0.0, 100.0)),
            ScriptParam::Drive => self.drive_pct = Some(value.clamp(0.0, 100.0)),
            ScriptParam::ModAmount => {
                if slot < MAX_MOD_SLOTS {
                    // Accept either -100..=100 (%) or -1.0..=1.0 if small? NKSP uses -100..=100 for clarity.
                    let norm = if value.abs() > 1.0 { (value / 100.0).clamp(-1.0, 1.0) } else { value.clamp(-1.0, 1.0) };
                    self.mod_amount[slot] = Some(norm);
                }
            }
            ScriptParam::LfoRate => self.lfo_rate_hz = Some(value.clamp(0.05, 20.0)),
            ScriptParam::Curve => self.curve_pct = Some(value.clamp(-100.0, 100.0)),
            ScriptParam::Attack => self.attack_ms = Some(value.clamp(0.1, 5000.0)),
            ScriptParam::Hold => self.hold_ms = Some(value.clamp(0.0, 2000.0)),
            ScriptParam::Decay => self.decay_ms = Some(value.clamp(1.0, 10_000.0)),
            ScriptParam::Sustain => self.sustain_pct = Some(value.clamp(0.0, 100.0)),
            ScriptParam::Release => self.release_ms = Some(value.clamp(1.0, 10_000.0)),
            ScriptParam::Keyswitch => {
                self.keyswitch = if value < 0.0 { None } else { Some(value.round().clamp(0.0, 127.0) as u8) };
            }
        }
    }
}

/// Built-in read-only callback variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuiltinVar {
    EventNote,
    EventVelocity,
    NoteCount,
    CcNum,
    CcVal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
enum Expr {
    Num(f32),
    Var(usize),
    Builtin(BuiltinVar),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Random(Box<Expr>, Box<Expr>),
    Abs(Box<Expr>),
    Min(Box<Expr>, Box<Expr>),
    Max(Box<Expr>, Box<Expr>),
    Clamp(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone)]
enum Stmt {
    Assign(usize, Expr),
    SetPar { param: ScriptParam, value: Expr, slot: Option<Expr> },
    IgnoreEvent,
    If { cond: Expr, then_body: Vec<Stmt>, else_body: Vec<Stmt> },
    While { cond: Expr, body: Vec<Stmt> },
}

/// Compiled NKSP program (immutable, shared via `Arc` with the audio thread).
#[derive(Debug, Clone, Default)]
pub struct NkspProgram {
    pub num_vars: usize,
    init: Vec<Stmt>,
    note: Vec<Stmt>,
    release: Vec<Stmt>,
    controller: Vec<Stmt>,
}

impl NkspProgram {
    pub fn statement_count(&self) -> usize {
        self.init.len() + self.note.len() + self.release.len() + self.controller.len()
    }
}

/// Zero-allocation realtime execution state for [`NkspProgram`].
#[derive(Debug, Clone, Copy)]
pub struct NkspRuntime {
    vars: [f32; MAX_VARS],
    pub overrides: ScriptOverrides,
    rng: u32,
    note_count: u32,
    event_note: u8,
    event_vel: u8,
    cc_num: u8,
    cc_val: u8,
    steps: usize,
}

impl Default for NkspRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl NkspRuntime {
    pub const fn new() -> Self {
        Self {
            vars: [0.0; MAX_VARS],
            overrides: ScriptOverrides {
                start_pct: None,
                end_pct: None,
                fade_in_ms: None,
                fade_out_ms: None,
                volume_db: None,
                pan: None,
                cutoff_hz: None,
                resonance_pct: None,
                drive_pct: None,
                lfo_rate_hz: None,
                mod_amount: [None; MAX_MOD_SLOTS],
                curve_pct: None,
                attack_ms: None,
                hold_ms: None,
                decay_ms: None,
                sustain_pct: None,
                release_ms: None,
                keyswitch: None,
                ignore_note: false,
            },
            rng: 0xC0DE_5EED,
            note_count: 0,
            event_note: 60,
            event_vel: 100,
            cc_num: 0,
            cc_val: 0,
            steps: 0,
        }
    }

    pub fn reset(&mut self) {
        self.vars.fill(0.0);
        self.overrides = ScriptOverrides::default();
        self.note_count = 0;
    }

    pub fn run_init(&mut self, prog: &NkspProgram) {
        self.reset();
        self.steps = 0;
        self.exec_block(&prog.init);
    }

    pub fn run_note(&mut self, prog: &NkspProgram, note: u8, velocity: u8) {
        self.event_note = note;
        self.event_vel = velocity;
        self.note_count = self.note_count.wrapping_add(1);
        self.overrides.ignore_note = false;
        self.steps = 0;
        self.exec_block(&prog.note);
    }

    pub fn run_release(&mut self, prog: &NkspProgram, note: u8, velocity: u8) {
        self.event_note = note;
        self.event_vel = velocity;
        self.steps = 0;
        self.exec_block(&prog.release);
    }

    pub fn run_controller(&mut self, prog: &NkspProgram, cc_num: u8, cc_val: u8) {
        self.cc_num = cc_num;
        self.cc_val = cc_val;
        self.steps = 0;
        self.exec_block(&prog.controller);
    }

    fn next_rand(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.rng >> 8) as f32 / ((1u32 << 24) as f32)
    }

    fn exec_block(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            if self.steps >= MAX_STEPS {
                return;
            }
            self.steps += 1;
            match s {
                Stmt::Assign(idx, expr) => {
                    let v = self.eval(expr);
                    if let Some(slot) = self.vars.get_mut(*idx) {
                        *slot = v;
                    }
                }
                Stmt::SetPar { param, value, slot } => {
                    let v = self.eval(value);
                    let sl = slot.as_ref().map_or(0, |e| self.eval(e).round().max(0.0) as usize);
                    self.overrides.apply(*param, v, sl);
                }
                Stmt::IgnoreEvent => {
                    self.overrides.ignore_note = true;
                }
                Stmt::If { cond, then_body, else_body } => {
                    if self.eval(cond) != 0.0 {
                        self.exec_block(then_body);
                    } else {
                        self.exec_block(else_body);
                    }
                }
                Stmt::While { cond, body } => {
                    while self.steps < MAX_STEPS && self.eval(cond) != 0.0 {
                        self.steps += 1;
                        self.exec_block(body);
                    }
                }
            }
        }
    }

    fn eval(&mut self, e: &Expr) -> f32 {
        match e {
            Expr::Num(n) => *n,
            Expr::Var(i) => self.vars.get(*i).copied().unwrap_or(0.0),
            Expr::Builtin(b) => match b {
                BuiltinVar::EventNote => f32::from(self.event_note),
                BuiltinVar::EventVelocity => f32::from(self.event_vel),
                BuiltinVar::NoteCount => self.note_count as f32,
                BuiltinVar::CcNum => f32::from(self.cc_num),
                BuiltinVar::CcVal => f32::from(self.cc_val),
            },
            Expr::Neg(x) => -self.eval(x),
            Expr::Not(x) => {
                if self.eval(x) == 0.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Expr::Bin(op, a, b) => {
                let l = self.eval(a);
                let r = self.eval(b);
                match op {
                    BinOp::Add => l + r,
                    BinOp::Sub => l - r,
                    BinOp::Mul => l * r,
                    BinOp::Div => {
                        if r.abs() > 1e-9 {
                            l / r
                        } else {
                            0.0
                        }
                    }
                    BinOp::Mod => {
                        if r.abs() > 1e-9 {
                            l % r
                        } else {
                            0.0
                        }
                    }
                    BinOp::Eq => {
                        if (l - r).abs() < 1e-5 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Ne => {
                        if (l - r).abs() >= 1e-5 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Lt => {
                        if l < r {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Le => {
                        if l <= r {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Gt => {
                        if l > r {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Ge => {
                        if l >= r {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::And => {
                        if l != 0.0 && r != 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    BinOp::Or => {
                        if l != 0.0 || r != 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                }
            }
            Expr::Random(a, b) => {
                let lo = self.eval(a);
                let hi = self.eval(b);
                let (lo, hi) = (lo.min(hi), lo.max(hi));
                lo + self.next_rand() * (hi - lo)
            }
            Expr::Abs(x) => self.eval(x).abs(),
            Expr::Min(a, b) => self.eval(a).min(self.eval(b)),
            Expr::Max(a, b) => self.eval(a).max(self.eval(b)),
            Expr::Clamp(x, lo, hi) => {
                let v = self.eval(x);
                let a = self.eval(lo);
                let b = self.eval(hi);
                v.clamp(a.min(b), a.max(b))
            }
        }
    }
}

/// Compiles an NKSP script string into an [`NkspProgram`], returning a line-numbered error on failure.
pub fn compile(src: &str) -> Result<NkspProgram, String> {
    let cleaned = strip_comments(src);
    let mut parser = Parser::new(&cleaned);
    parser.parse_program()
}

fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    let mut in_brace = false;
    while let Some(c) = chars.next() {
        if in_brace {
            if c == '}' {
                in_brace = false;
            } else if c == '\n' {
                out.push('\n');
            }
            continue;
        }
        if c == '{' {
            in_brace = true;
            continue;
        }
        if c == '/' && chars.peek() == Some(&'/') {
            for nc in chars.by_ref() {
                if nc == '\n' {
                    out.push('\n');
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Var(String),
    Str(String),
    Num(f32),
    Assign, // :=
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
    Newline,
}

fn tokenize(src: &str) -> Vec<(usize, Tok)> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut line = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' => i += 1,
            b'\n' => {
                out.push((line, Tok::Newline));
                line += 1;
                i += 1;
            }
            b'(' => {
                out.push((line, Tok::LParen));
                i += 1;
            }
            b')' => {
                out.push((line, Tok::RParen));
                i += 1;
            }
            b',' => {
                out.push((line, Tok::Comma));
                i += 1;
            }
            b'+' => {
                out.push((line, Tok::Plus));
                i += 1;
            }
            b'-' => {
                out.push((line, Tok::Minus));
                i += 1;
            }
            b'*' => {
                out.push((line, Tok::Star));
                i += 1;
            }
            b'/' => {
                out.push((line, Tok::Slash));
                i += 1;
            }
            b'#' => {
                out.push((line, Tok::Ne));
                i += 1;
            }
            b'=' => {
                out.push((line, Tok::Eq));
                i += 1;
            }
            b':' if bytes.get(i + 1) == Some(&b'=') => {
                out.push((line, Tok::Assign));
                i += 2;
            }
            b'!' if bytes.get(i + 1) == Some(&b'=') => {
                out.push((line, Tok::Ne));
                i += 2;
            }
            b'<' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    out.push((line, Tok::Le));
                    i += 2;
                } else {
                    out.push((line, Tok::Lt));
                    i += 1;
                }
            }
            b'>' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    out.push((line, Tok::Ge));
                    i += 2;
                } else {
                    out.push((line, Tok::Gt));
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\n' {
                    i += 1;
                }
                let s = String::from_utf8_lossy(&bytes[start..i]).to_string();
                if i < bytes.len() && bytes[i] == b'"' {
                    i += 1;
                }
                out.push((line, Tok::Str(s)));
            }
            b'$' => {
                i += 1;
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let s = String::from_utf8_lossy(&bytes[start..i]).to_string();
                out.push((line, Tok::Var(s)));
            }
            b'0'..=b'9' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                let s = String::from_utf8_lossy(&bytes[start..i]);
                out.push((line, Tok::Num(s.parse::<f32>().unwrap_or(0.0))));
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let s = String::from_utf8_lossy(&bytes[start..i]).to_string();
                out.push((line, Tok::Ident(s)));
            }
            _ => i += 1,
        }
    }
    out
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    pos: usize,
    vars: Vec<String>,
}

impl Parser {
    fn new(src: &str) -> Self {
        Self { toks: tokenize(src), pos: 0, vars: Vec::new() }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|(_, t)| t)
    }

    fn line(&self) -> usize {
        self.toks.get(self.pos).map_or(1, |(l, _)| *l)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).map(|(_, t)| t.clone());
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn skip_nl(&mut self) {
        while matches!(self.peek(), Some(Tok::Newline)) {
            self.pos += 1;
        }
    }

    fn var_slot(&mut self, name: &str) -> Result<usize, String> {
        if let Some(i) = self.vars.iter().position(|v| v.eq_ignore_ascii_case(name)) {
            return Ok(i);
        }
        if self.vars.len() >= MAX_VARS {
            return Err(format!("Line {}: too many variables (max {MAX_VARS})", self.line()));
        }
        self.vars.push(name.to_string());
        Ok(self.vars.len() - 1)
    }

    fn parse_program(&mut self) -> Result<NkspProgram, String> {
        let mut prog = NkspProgram::default();
        self.skip_nl();
        while let Some(tok) = self.peek().cloned() {
            if let Tok::Ident(kw) = tok
                && kw.eq_ignore_ascii_case("on")
            {
                self.next();
                let cb = match self.next() {
                    Some(Tok::Ident(name)) => name.to_ascii_lowercase(),
                    _ => return Err(format!("Line {}: expected callback name after `on`", self.line())),
                };
                let body = self.parse_block(&["end"])?;
                self.expect_end("on")?;
                match cb.as_str() {
                    "init" => prog.init.extend(body),
                    "note" => prog.note.extend(body),
                    "release" => prog.release.extend(body),
                    "controller" => prog.controller.extend(body),
                    other => return Err(format!("Line {}: unknown callback `on {other}`", self.line())),
                }
            } else {
                // Allow bare top-level statements as `on note` convenience if no `on` block is used.
                let stmt = self.parse_stmt()?;
                if let Some(s) = stmt {
                    prog.note.push(s);
                }
            }
            self.skip_nl();
        }
        prog.num_vars = self.vars.len();
        Ok(prog)
    }

    fn expect_end(&mut self, what: &str) -> Result<(), String> {
        match self.next() {
            Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("end") => {}
            _ => return Err(format!("Line {}: expected `end {what}`", self.line())),
        }
        match self.next() {
            Some(Tok::Ident(k)) if k.eq_ignore_ascii_case(what) => Ok(()),
            _ => Err(format!("Line {}: expected `{what}` after `end`", self.line())),
        }
    }

    fn parse_block(&mut self, stop: &[&str]) -> Result<Vec<Stmt>, String> {
        let mut out = Vec::new();
        self.skip_nl();
        while let Some(tok) = self.peek() {
            if let Tok::Ident(kw) = tok
                && stop.iter().any(|s| kw.eq_ignore_ascii_case(s))
            {
                break;
            }
            if let Some(s) = self.parse_stmt()? {
                out.push(s);
            }
            self.skip_nl();
        }
        Ok(out)
    }

    fn parse_stmt(&mut self) -> Result<Option<Stmt>, String> {
        let tok = match self.peek().cloned() {
            Some(t) => t,
            None => return Ok(None),
        };
        match tok {
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("declare") => {
                self.next();
                let vname = match self.next() {
                    Some(Tok::Var(v)) => v,
                    _ => return Err(format!("Line {}: expected $variable after `declare`", self.line())),
                };
                let idx = self.var_slot(&vname)?;
                if matches!(self.peek(), Some(Tok::Assign | Tok::Eq)) {
                    self.next();
                    let expr = self.parse_expr()?;
                    Ok(Some(Stmt::Assign(idx, expr)))
                } else {
                    Ok(Some(Stmt::Assign(idx, Expr::Num(0.0))))
                }
            }
            Tok::Var(vname) => {
                self.next();
                if !matches!(self.next(), Some(Tok::Assign | Tok::Eq)) {
                    return Err(format!("Line {}: expected `:=` after `${vname}`", self.line()));
                }
                let idx = self.var_slot(&vname)?;
                let expr = self.parse_expr()?;
                Ok(Some(Stmt::Assign(idx, expr)))
            }
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("if") => {
                self.next();
                let cond = self.parse_expr()?;
                let then_body = self.parse_block(&["else", "end"])?;
                let else_body = if matches!(self.peek(), Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("else")) {
                    self.next();
                    self.parse_block(&["end"])?
                } else {
                    Vec::new()
                };
                self.expect_end("if")?;
                Ok(Some(Stmt::If { cond, then_body, else_body }))
            }
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("while") => {
                self.next();
                let cond = self.parse_expr()?;
                let body = self.parse_block(&["end"])?;
                self.expect_end("while")?;
                Ok(Some(Stmt::While { cond, body }))
            }
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("set_engine_par") || kw.eq_ignore_ascii_case("set_param") => {
                self.next();
                self.parse_set_par()
            }
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("ignore_event") => {
                self.next();
                if matches!(self.peek(), Some(Tok::LParen)) {
                    self.next();
                    while !matches!(self.peek(), Some(Tok::RParen) | None) {
                        self.next();
                    }
                    self.next();
                }
                Ok(Some(Stmt::IgnoreEvent))
            }
            Tok::Ident(kw) if kw.eq_ignore_ascii_case("message") || kw.eq_ignore_ascii_case("wait") => {
                self.next();
                if matches!(self.peek(), Some(Tok::LParen)) {
                    self.next();
                    let mut depth = 1usize;
                    while depth > 0 {
                        match self.next() {
                            Some(Tok::LParen) => depth += 1,
                            Some(Tok::RParen) | None => depth -= 1,
                            _ => {}
                        }
                    }
                }
                Ok(None)
            }
            other => Err(format!("Line {}: unexpected token `{other:?}`", self.line())),
        }
    }

    fn parse_set_par(&mut self) -> Result<Option<Stmt>, String> {
        if !matches!(self.next(), Some(Tok::LParen)) {
            return Err(format!("Line {}: expected `(` after set_engine_par", self.line()));
        }
        let pname = match self.next() {
            Some(Tok::Var(s)) | Some(Tok::Str(s)) | Some(Tok::Ident(s)) => s,
            _ => return Err(format!("Line {}: expected parameter name (e.g. $ENGINE_PAR_CUTOFF)", self.line())),
        };
        let param = ScriptParam::from_name(&pname).ok_or_else(|| format!("Line {}: unknown engine parameter `{pname}`", self.line()))?;
        if !matches!(self.next(), Some(Tok::Comma)) {
            return Err(format!("Line {}: expected `,` after parameter name", self.line()));
        }
        let value = self.parse_expr()?;
        // Optional extra NKSP args: (group, slot, generic) — we use `slot` for ModAmount if provided!
        let mut extra = Vec::new();
        while matches!(self.peek(), Some(Tok::Comma)) {
            self.next();
            extra.push(self.parse_expr()?);
        }
        if !matches!(self.next(), Some(Tok::RParen)) {
            return Err(format!("Line {}: expected `)` closing set_engine_par", self.line()));
        }
        let slot = if extra.len() >= 2 { Some(extra.remove(1)) } else { extra.into_iter().next() };
        Ok(Some(Stmt::SetPar { param, value, slot }))
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("or")) {
            self.next();
            let rhs = self.parse_and()?;
            lhs = Expr::Bin(BinOp::Or, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_cmp()?;
        while matches!(self.peek(), Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("and")) {
            self.next();
            let rhs = self.parse_cmp()?;
            lhs = Expr::Bin(BinOp::And, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Eq) => BinOp::Eq,
                Some(Tok::Ne) => BinOp::Ne,
                Some(Tok::Lt) => BinOp::Lt,
                Some(Tok::Le) => BinOp::Le,
                Some(Tok::Gt) => BinOp::Gt,
                Some(Tok::Ge) => BinOp::Ge,
                _ => break,
            };
            self.next();
            let rhs = self.parse_add()?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => BinOp::Add,
                Some(Tok::Minus) => BinOp::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.parse_mul()?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Star) => BinOp::Mul,
                Some(Tok::Slash) => BinOp::Div,
                Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("mod") => BinOp::Mod,
                _ => break,
            };
            self.next();
            let rhs = self.parse_unary()?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.next();
                Ok(Expr::Neg(Box::new(self.parse_unary()?)))
            }
            Some(Tok::Ident(k)) if k.eq_ignore_ascii_case("not") => {
                self.next();
                Ok(Expr::Not(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(Expr::Num(n)),
            Some(Tok::LParen) => {
                let e = self.parse_expr()?;
                if !matches!(self.next(), Some(Tok::RParen)) {
                    return Err(format!("Line {}: expected `)`", self.line()));
                }
                Ok(e)
            }
            Some(Tok::Var(name)) => {
                let up = name.to_ascii_uppercase();
                match up.as_str() {
                    "EVENT_NOTE" => Ok(Expr::Builtin(BuiltinVar::EventNote)),
                    "EVENT_VELOCITY" => Ok(Expr::Builtin(BuiltinVar::EventVelocity)),
                    "NOTE_COUNT" | "RR_STEP" => Ok(Expr::Builtin(BuiltinVar::NoteCount)),
                    "CC_NUM" => Ok(Expr::Builtin(BuiltinVar::CcNum)),
                    "CC_VAL" => Ok(Expr::Builtin(BuiltinVar::CcVal)),
                    _ => Ok(Expr::Var(self.var_slot(&name)?)),
                }
            }
            Some(Tok::Ident(func)) => self.parse_call(&func),
            other => Err(format!("Line {}: expected expression, got `{other:?}`", self.line())),
        }
    }

    fn parse_call(&mut self, func: &str) -> Result<Expr, String> {
        if !matches!(self.next(), Some(Tok::LParen)) {
            return Err(format!("Line {}: expected `(` after `{func}`", self.line()));
        }
        let mut args = Vec::new();
        if !matches!(self.peek(), Some(Tok::RParen)) {
            loop {
                args.push(self.parse_expr()?);
                if matches!(self.peek(), Some(Tok::Comma)) {
                    self.next();
                } else {
                    break;
                }
            }
        }
        if !matches!(self.next(), Some(Tok::RParen)) {
            return Err(format!("Line {}: expected `)` after `{func}` arguments", self.line()));
        }
        let f = func.to_ascii_lowercase();
        let mut it = args.into_iter();
        match f.as_str() {
            "random" => match (it.next(), it.next()) {
                (Some(a), Some(b)) => Ok(Expr::Random(Box::new(a), Box::new(b))),
                _ => Err(format!("Line {}: random(min, max) requires 2 arguments", self.line())),
            },
            "abs" => it.next().map(|a| Expr::Abs(Box::new(a))).ok_or_else(|| format!("Line {}: abs(x) requires 1 argument", self.line())),
            "min" => match (it.next(), it.next()) {
                (Some(a), Some(b)) => Ok(Expr::Min(Box::new(a), Box::new(b))),
                _ => Err(format!("Line {}: min(a, b) requires 2 arguments", self.line())),
            },
            "max" => match (it.next(), it.next()) {
                (Some(a), Some(b)) => Ok(Expr::Max(Box::new(a), Box::new(b))),
                _ => Err(format!("Line {}: max(a, b) requires 2 arguments", self.line())),
            },
            "clamp" => match (it.next(), it.next(), it.next()) {
                (Some(x), Some(a), Some(b)) => Ok(Expr::Clamp(Box::new(x), Box::new(a), Box::new(b))),
                _ => Err(format!("Line {}: clamp(x, lo, hi) requires 3 arguments", self.line())),
            },
            _ => Err(format!("Line {}: unknown function `{func}`", self.line())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nksp_automates_all_requested_parameters() {
        let src = r#"
        { Automate every sample, filter, modulation, and AHDSR envelope parameter }
        on init
            declare $base_cut := 1200
            set_engine_par($ENGINE_PAR_START, 5, 0, -1, -1)
            set_engine_par($ENGINE_PAR_END, 92, 0, -1, -1)
            set_engine_par($ENGINE_PAR_FADE_IN, 45, 0, -1, -1)
            set_engine_par($ENGINE_PAR_FADE_OUT, 180, 0, -1, -1)
            set_engine_par($ENGINE_PAR_VOLUME, -3.5, 0, -1, -1)
            set_engine_par($ENGINE_PAR_PAN, -25, 0, -1, -1)
            set_engine_par($ENGINE_PAR_RESONANCE, 35, 0, -1, -1)
            set_engine_par($ENGINE_PAR_DRIVE, 20, 0, -1, -1)
            set_engine_par($ENGINE_PAR_MOD_TARGET_INTENSITY, 60, 0, 0, -1)
            set_engine_par($ENGINE_PAR_LFO_RATE, 4.5, 0, -1, -1)
            set_engine_par($ENGINE_PAR_ATK_CURVE, -33, 0, -1, -1)
            set_engine_par($ENGINE_PAR_ATTACK, 57.3, 0, -1, -1)
            set_engine_par($ENGINE_PAR_HOLD, 2.1, 0, -1, -1)
            set_engine_par($ENGINE_PAR_DECAY, 500, 0, -1, -1)
            set_engine_par($ENGINE_PAR_SUSTAIN, 80, 0, -1, -1)
            set_engine_par($ENGINE_PAR_RELEASE, 379.6, 0, -1, -1)
        end on

        on note
            set_engine_par($ENGINE_PAR_CUTOFF, $base_cut + $EVENT_VELOCITY * 40, 0, -1, -1)
        end on
        "#;
        let prog = compile(src).unwrap();
        let mut rt = NkspRuntime::new();
        rt.run_init(&prog);
        assert_eq!(rt.overrides.start_pct, Some(5.0));
        assert_eq!(rt.overrides.end_pct, Some(92.0));
        assert_eq!(rt.overrides.fade_in_ms, Some(45.0));
        assert_eq!(rt.overrides.fade_out_ms, Some(180.0));
        assert_eq!(rt.overrides.volume_db, Some(-3.5));
        assert_eq!(rt.overrides.pan, Some(-25.0));
        assert_eq!(rt.overrides.resonance_pct, Some(35.0));
        assert_eq!(rt.overrides.drive_pct, Some(20.0));
        assert_eq!(rt.overrides.mod_amount[0], Some(0.6));
        assert_eq!(rt.overrides.lfo_rate_hz, Some(4.5));
        assert_eq!(rt.overrides.curve_pct, Some(-33.0));
        assert_eq!(rt.overrides.attack_ms, Some(57.3));
        assert_eq!(rt.overrides.hold_ms, Some(2.1));
        assert_eq!(rt.overrides.decay_ms, Some(500.0));
        assert_eq!(rt.overrides.sustain_pct, Some(80.0));
        assert_eq!(rt.overrides.release_ms, Some(379.6));

        rt.run_note(&prog, 60, 100);
        assert_eq!(rt.overrides.cutoff_hz, Some(5200.0));
    }
}
