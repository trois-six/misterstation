//! Batocera's theme expression language (`Utils::MathExpr`), used by `if`
//! filter attributes, expression variables and `{namespace:path}` bindings
//! in the `batocera` theme dialect.
//!
//! Batocera evaluates the expression text every time, rewriting function
//! calls and ternaries as strings before a shunting-yard pass. Here an
//! expression is **compiled once** ([`Expr::compile`]) into a small tree
//! built by the same shunting-yard rules (same precedences, same
//! left-associativity, unary operators as `0 op x`), then evaluated as many
//! times as needed ([`Expr::evaluate`]) against a [`Scope`] giving the
//! variables and bindings. No allocation happens during evaluation except
//! for string results.
//!
//! Language:
//! * literals: numbers (`strtod` syntax without hex), `'...'` / `"..."`
//!   strings (no escapes), `true` / `false` (1 / 0); with `as_color`, bare
//!   HTML colors (`red`, `FF0000`) are numbers (`0xRRGGBBAA`);
//! * variables: `name.with.dots` and `${name}`; bindings `{ns:path}`;
//! * operators, lowest to highest: `c ? a : b`; `||` `|` `or`; `&&` `&`
//!   `and`; `> >= < <= == !=`; `<< >>`; `+ -`; `* /`; `^`; unary `! - +`;
//! * functions `f(x, ...)` or `x.f(...)` (names are case-insensitive):
//!   files `exists isdirectory getextension filename stem directory
//!   filesize filesizekb filesizemb firstfile`; strings `empty lower upper
//!   trim proper tointeger toboolean translate contains startswith endswith
//!   inlist translatelist default`; math `min max clamp tostring`; dates
//!   `year month day date elapsed time expandseconds formatseconds`.

use std::fmt;

use super::html_color;
use crate::core::utils::file_system_util as fs;
use crate::core::utils::{pugixml, string_util, time_util};

/// A value (`MathExpr::Value`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    /// The result of an empty expression.
    #[default]
    Undefined,
    Number(f64),
    Str(String),
}

impl Value {
    /// `toNumber`: strings are read with `atof`.
    pub fn to_number(&self) -> f64 {
        match self {
            Value::Undefined => 0.0,
            Value::Number(n) => *n,
            Value::Str(s) => pugixml::as_double(s),
        }
    }

    /// `toString`: integral numbers without decimals, others like
    /// `std::to_string` (`%f`).
    pub fn to_text(&self) -> String {
        match self {
            Value::Undefined => String::new(),
            Value::Number(n) => number_text(*n),
            Value::Str(s) => s.clone(),
        }
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Value::Str(_))
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Number(_))
    }

    /// A ternary condition or an `if` filter holds: a non-zero number
    /// (a string condition is false).
    pub fn is_true(&self) -> bool {
        matches!(self, Value::Number(n) if *n != 0.0)
    }
}

/// An integral number as an integer, others like `std::to_string`.
pub fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 2_147_483_648.0 {
        format!("{}", n as i64)
    } else {
        std_to_string(n)
    }
}

/// `std::to_string(double)` (`%f`).
pub fn std_to_string(n: f64) -> String {
    if n.is_nan() {
        return if n.is_sign_negative() { "-nan" } else { "nan" }.to_owned();
    }
    if n.is_infinite() {
        return if n < 0.0 { "-inf" } else { "inf" }.to_owned();
    }
    format!("{n:.6}")
}

/// An error compiling or evaluating an expression (`std::domain_error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprError(pub String);

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExprError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(msg.into()))
}

/// What an expression reads while it is evaluated.
pub trait Scope {
    /// A variable (`name` or `${name}`); `None` is an evaluation error
    /// ("Unable to find the variable").
    fn variable(&self, name: &str) -> Option<Value>;

    /// A binding `{key}` (`key` is `namespace:path`); `None` is an
    /// evaluation error.
    fn binding(&self, _key: &str) -> Option<Value> {
        None
    }

    /// `_()`: the translation of a message.
    fn translate(&self, text: &str) -> String {
        text.to_owned()
    }

    /// `ngettext`: the translation of a message with a count.
    fn translate_plural(&self, singular: &str, plural: &str, n: u64) -> String {
        self.translate(if n == 1 { singular } else { plural })
    }

    /// `Settings::ClockMode12()`, for `time()`.
    fn clock_mode_12(&self) -> bool {
        false
    }

    /// The `%`-format of `date()` (`nl_langinfo(D_FMT)`; `%m/%d/%y` in the
    /// C locale).
    fn date_format(&self) -> String {
        "%m/%d/%y".to_owned()
    }
}

/// A scope without variables nor bindings.
pub struct EmptyScope;

impl Scope for EmptyScope {
    fn variable(&self, _name: &str) -> Option<Value> {
        None
    }
}

// Tokens ------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    /// `${name}`
    Var(String),
    /// `{ns:path}`
    Bind(String),
    Color(u32),
    Op(BinOp),
    LParen,
    RParen,
    Comma,
    Question,
    Colon,
    Dot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    BitOr,
    And,
    BitAnd,
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Not,
}

impl BinOp {
    /// `opPrecedence`.
    fn precedence(self) -> i32 {
        match self {
            BinOp::Or | BinOp::BitOr => -3,
            BinOp::And | BinOp::BitAnd => -2,
            BinOp::Gt | BinOp::Ge | BinOp::Lt | BinOp::Le | BinOp::Eq | BinOp::Ne => -1,
            BinOp::Shl | BinOp::Shr => 1,
            BinOp::Add | BinOp::Sub => 2,
            BinOp::Mul | BinOp::Div => 3,
            BinOp::Pow => 4,
            BinOp::Not => 5,
        }
    }
}

/// `xplimiter` of Batocera's `iscolor`: what ends a bare color.
fn is_color_delimiter(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}'
            | '&'
            | '|'
            | '>'
            | '<'
            | '='
            | '!'
            | '+'
            | '-'
            | '*'
            | '^'
            | '/'
            | '?'
            | ':'
            | '{'
            | '}'
            | '('
            | ')'
            | '$'
            | '.'
            | '\''
            | '"'
    )
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.'
}

fn tokenize(src: &str, as_color: bool) -> Result<Vec<Tok>, ExprError> {
    let b = src.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < b.len() {
        // see MAX_TOKENS (checked again once complete)
        if toks.len() > MAX_TOKENS {
            return err("Expression too long.");
        }
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        if as_color {
            let end = src[i..]
                .char_indices()
                .find(|(_, ch)| is_color_delimiter(*ch))
                .map_or(src.len(), |(o, _)| i + o);
            if end > i && html_color::is_html_color(&src[i..end]) {
                toks.push(Tok::Color(html_color::parse(&src[i..end])));
                i = end;
                continue;
            }
        }

        if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            toks.push(Tok::Num(pugixml::as_double(&src[start..i])));
            continue;
        }

        if is_ident_start(c) {
            let start = i;
            while i < b.len() && is_ident_char(b[i]) {
                i += 1;
            }
            let ident = &src[start..i];
            // `a.b.f(`: method `f` called on the variable `a.b`
            let mut j = i;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len()
                && b[j] == b'('
                && let Some(dot) = ident.rfind('.').filter(|&d| d > 0 && d + 1 < ident.len())
            {
                toks.push(Tok::Ident(ident[..dot].to_owned()));
                toks.push(Tok::Dot);
                toks.push(Tok::Ident(ident[dot + 1..].to_owned()));
                continue;
            }
            match ident {
                "and" => toks.push(Tok::Op(BinOp::And)),
                "or" => toks.push(Tok::Op(BinOp::Or)),
                _ => toks.push(Tok::Ident(ident.to_owned())),
            }
            continue;
        }

        match c {
            b'$' if b.get(i + 1) == Some(&b'{') => {
                let end = src[i + 2..].find('}').map_or(src.len(), |e| i + 2 + e);
                toks.push(Tok::Var(src[i + 2..end].to_owned()));
                i = (end + 1).min(src.len());
            }
            b'{' => {
                let end = src[i + 1..].find('}').map_or(src.len(), |e| i + 1 + e);
                toks.push(Tok::Bind(src[i + 1..end].to_owned()));
                i = (end + 1).min(src.len());
            }
            b'\'' | b'"' => {
                let end = src[i + 1..]
                    .find(c as char)
                    .map_or(src.len(), |e| i + 1 + e);
                toks.push(Tok::Str(src[i + 1..end].to_owned()));
                i = (end + 1).min(src.len());
            }
            b'(' => {
                toks.push(Tok::LParen);
                i += 1;
            }
            b')' => {
                toks.push(Tok::RParen);
                i += 1;
            }
            b',' => {
                toks.push(Tok::Comma);
                i += 1;
            }
            b'?' => {
                toks.push(Tok::Question);
                i += 1;
            }
            b':' => {
                toks.push(Tok::Colon);
                i += 1;
            }
            b'.' => {
                toks.push(Tok::Dot);
                i += 1;
            }
            _ => {
                let two = src.get(i..i + 2).unwrap_or("");
                let (op, len) = match two {
                    "||" => (BinOp::Or, 2),
                    "&&" => (BinOp::And, 2),
                    "==" => (BinOp::Eq, 2),
                    "!=" => (BinOp::Ne, 2),
                    ">=" => (BinOp::Ge, 2),
                    "<=" => (BinOp::Le, 2),
                    "<<" => (BinOp::Shl, 2),
                    ">>" => (BinOp::Shr, 2),
                    _ => match c {
                        b'>' => (BinOp::Gt, 1),
                        b'<' => (BinOp::Lt, 1),
                        b'+' => (BinOp::Add, 1),
                        b'-' => (BinOp::Sub, 1),
                        b'*' => (BinOp::Mul, 1),
                        b'/' => (BinOp::Div, 1),
                        b'^' => (BinOp::Pow, 1),
                        b'!' => (BinOp::Not, 1),
                        b'&' => (BinOp::BitAnd, 1),
                        b'|' => (BinOp::BitOr, 1),
                        _ => {
                            let ch = src[i..].chars().next().unwrap_or('?');
                            return err(format!("Unknown operator: '{ch}'"));
                        }
                    },
                };
                toks.push(Tok::Op(op));
                i += len;
            }
        }
    }
    Ok(toks)
}

// Tree ----------------------------------------------------------------------

/// A built-in function (`_methods`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Func {
    Exists,
    IsDirectory,
    GetExtension,
    FileName,
    Stem,
    Directory,
    FileSize,
    FileSizeKb,
    FileSizeMb,
    FirstFile,
    Empty,
    Lower,
    Upper,
    Trim,
    Proper,
    ToInteger,
    ToBoolean,
    Translate,
    Contains,
    StartsWith,
    EndsWith,
    InList,
    TranslateList,
    Min,
    Max,
    Clamp,
    ToString,
    Default,
    Year,
    Month,
    Day,
    Elapsed,
    Date,
    Time,
    ExpandSeconds,
    FormatSeconds,
}

/// `_methods.find({name, argc})`, then the variadic `{name, -1}`.
fn find_func(name: &str, argc: usize) -> Option<Func> {
    let name = name.to_ascii_lowercase();
    let (f, n) = match name.as_str() {
        "exists" => (Func::Exists, 1),
        "isdirectory" => (Func::IsDirectory, 1),
        "getextension" => (Func::GetExtension, 1),
        "filename" => (Func::FileName, 1),
        "stem" => (Func::Stem, 1),
        "directory" => (Func::Directory, 1),
        "filesize" => (Func::FileSize, 1),
        "filesizekb" => (Func::FileSizeKb, 1),
        "filesizemb" => (Func::FileSizeMb, 1),
        "firstfile" => return Some(Func::FirstFile),
        "empty" => (Func::Empty, 1),
        "lower" => (Func::Lower, 1),
        "upper" => (Func::Upper, 1),
        "trim" => (Func::Trim, 1),
        "proper" => (Func::Proper, 1),
        "tointeger" => (Func::ToInteger, 1),
        "toboolean" => (Func::ToBoolean, 1),
        "translate" => (Func::Translate, 1),
        "contains" => (Func::Contains, 2),
        "startswith" => (Func::StartsWith, 2),
        "endswith" => (Func::EndsWith, 2),
        "inlist" => (Func::InList, 2),
        "translatelist" => (Func::TranslateList, 1),
        "min" => (Func::Min, 2),
        "max" => (Func::Max, 2),
        "clamp" => (Func::Clamp, 3),
        "tostring" => (Func::ToString, 1),
        "default" => (Func::Default, 1),
        "year" => (Func::Year, 1),
        "month" => (Func::Month, 1),
        "day" => (Func::Day, 1),
        "elapsed" => (Func::Elapsed, 1),
        "date" => (Func::Date, 1),
        "time" => (Func::Time, 1),
        "expandseconds" => (Func::ExpandSeconds, 1),
        "formatseconds" => (Func::FormatSeconds, 1),
        _ => return None,
    };
    (n == argc).then_some(f)
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Lit(Value),
    Var(Box<str>),
    Bind(Box<str>),
    Bin(BinOp, Box<Node>, Box<Node>),
    Ternary(Box<Node>, Box<Node>, Box<Node>),
    Call(Func, Vec<Node>),
}

/// The most tokens an expression may have (not in Batocera; the longest
/// `if` of Batocera's carbon has about 20).
///
/// Batocera bug fixed: the parser and the evaluation recurse along the
/// expression's tree, so an attribute of a few kilobytes (`((((...`,
/// `1+1+1...`, `x.lower().lower()...`) overflowed the stack. Longer or
/// deeper expressions fail to compile.
pub const MAX_TOKENS: usize = 1024;

/// The deepest nesting of parentheses (groups and calls).
pub const MAX_NESTING: usize = 128;

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    /// The parentheses open around the current token ([`MAX_NESTING`]).
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn peek_at(&self, offset: usize) -> Option<&Tok> {
        self.toks.get(self.pos + offset)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn expect(&mut self, tok: &Tok, what: &str) -> Result<(), ExprError> {
        if self.peek() == Some(tok) {
            self.pos += 1;
            Ok(())
        } else {
            err(format!("Expected {what}"))
        }
    }

    /// `c ? a : b`, nestable on both sides.
    fn ternary(&mut self) -> Result<Node, ExprError> {
        let cond = self.sequence()?;
        if self.peek() != Some(&Tok::Question) {
            return Ok(cond);
        }
        self.pos += 1;
        let a = self.ternary()?;
        self.expect(&Tok::Colon, "':'")?;
        let b = self.ternary()?;
        Ok(Node::Ternary(Box::new(cond), Box::new(a), Box::new(b)))
    }

    /// Dijkstra's shunting-yard, as Batocera's `toRPN`: an operator pops
    /// every operator of higher or equal precedence; a unary operator is a
    /// binary one with a `0` left operand.
    fn sequence(&mut self) -> Result<Node, ExprError> {
        let mut out: Vec<Node> = Vec::new();
        let mut ops: Vec<BinOp> = Vec::new();
        let mut last_was_op = true;

        fn reduce(out: &mut Vec<Node>, op: BinOp) -> Result<(), ExprError> {
            let (Some(r), Some(l)) = (out.pop(), out.pop()) else {
                return err("Invalid equation.");
            };
            out.push(Node::Bin(op, Box::new(l), Box::new(r)));
            Ok(())
        }

        loop {
            match self.peek() {
                Some(Tok::Op(op)) => {
                    let op = *op;
                    self.pos += 1;
                    if last_was_op {
                        // Convert unary operators to binary
                        if matches!(op, BinOp::Sub | BinOp::Add | BinOp::Not) {
                            out.push(Node::Lit(Value::Number(0.0)));
                        } else {
                            return err(format!("Unrecognized unary operator: '{op:?}'"));
                        }
                    }
                    while let Some(&top) = ops.last() {
                        if op.precedence() > top.precedence() {
                            break;
                        }
                        ops.pop();
                        reduce(&mut out, top)?;
                    }
                    ops.push(op);
                    last_was_op = true;
                }
                Some(
                    Tok::Num(_)
                    | Tok::Str(_)
                    | Tok::Ident(_)
                    | Tok::Var(_)
                    | Tok::Bind(_)
                    | Tok::Color(_)
                    | Tok::LParen,
                ) => {
                    if !last_was_op {
                        return err("Invalid evaluation.");
                    }
                    let operand = self.operand()?;
                    out.push(operand);
                    last_was_op = false;
                }
                _ => break,
            }
        }

        if out.is_empty() && ops.is_empty() {
            return Ok(Node::Lit(Value::Undefined));
        }
        if last_was_op {
            return err("Invalid equation.");
        }
        while let Some(op) = ops.pop() {
            reduce(&mut out, op)?;
        }
        if out.len() != 1 {
            return err("Invalid evaluation.");
        }
        Ok(out.pop().expect("one node"))
    }

    /// Opens a parenthesis ([`MAX_NESTING`]).
    fn enter(&mut self) -> Result<(), ExprError> {
        if self.depth >= MAX_NESTING {
            return err("Expression nested too deeply.");
        }
        self.depth += 1;
        Ok(())
    }

    fn args(&mut self) -> Result<Vec<Node>, ExprError> {
        self.expect(&Tok::LParen, "'('")?;
        self.enter()?;
        let args = self.args_inner();
        self.depth -= 1;
        args
    }

    fn args_inner(&mut self) -> Result<Vec<Node>, ExprError> {
        let mut args = Vec::new();
        if self.peek() == Some(&Tok::RParen) {
            self.pos += 1;
            return Ok(args);
        }
        loop {
            args.push(self.ternary()?);
            match self.next() {
                Some(Tok::Comma) => {}
                Some(Tok::RParen) => return Ok(args),
                _ => return err("Expected ')'"),
            }
        }
    }

    fn call(name: &str, args: Vec<Node>) -> Result<Node, ExprError> {
        match find_func(name, args.len()) {
            Some(f) => Ok(Node::Call(f, args)),
            None => err(format!(
                "Unknown method name{}()",
                name.to_ascii_lowercase()
            )),
        }
    }

    fn operand(&mut self) -> Result<Node, ExprError> {
        let mut node = match self.next() {
            Some(Tok::Num(n)) => Node::Lit(Value::Number(n)),
            Some(Tok::Str(s)) => Node::Lit(Value::Str(s)),
            Some(Tok::Color(c)) => Node::Lit(Value::Number(f64::from(c))),
            Some(Tok::Var(name)) => Node::Var(name.into()),
            Some(Tok::Bind(key)) => Node::Bind(key.into()),
            Some(Tok::LParen) => {
                self.enter()?;
                let inner = self.ternary()?;
                self.expect(&Tok::RParen, "')'")?;
                self.depth -= 1;
                inner
            }
            Some(Tok::Ident(name)) => {
                if self.peek() == Some(&Tok::LParen) {
                    let args = self.args()?;
                    Self::call(&name, args)?
                } else {
                    match name.as_str() {
                        "true" => Node::Lit(Value::Number(1.0)),
                        "false" => Node::Lit(Value::Number(0.0)),
                        _ => Node::Var(name.into()),
                    }
                }
            }
            _ => return err("Invalid token"),
        };

        // extension methods: `x.f(...)`
        while self.peek() == Some(&Tok::Dot)
            && matches!(self.peek_at(1), Some(Tok::Ident(_)))
            && self.peek_at(2) == Some(&Tok::LParen)
        {
            self.pos += 1;
            let Some(Tok::Ident(name)) = self.next() else {
                unreachable!("checked above");
            };
            let mut args = vec![node];
            args.extend(self.args()?);
            node = Self::call(&name, args)?;
        }
        Ok(node)
    }
}

/// A compiled expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    root: Node,
}

impl Expr {
    /// Compiles `src` (`MathExpr::evaluate`'s parse, done once).
    pub fn compile(src: &str) -> Result<Self, ExprError> {
        Self::compile_with(src, false)
    }

    /// Compiles `src`; with `as_color`, bare HTML colors are numbers
    /// (bindings of color properties).
    pub fn compile_with(src: &str, as_color: bool) -> Result<Self, ExprError> {
        let toks = tokenize(src, as_color)?;
        if toks.len() > MAX_TOKENS {
            return err("Expression too long.");
        }
        let mut parser = Parser {
            toks,
            pos: 0,
            depth: 0,
        };
        let root = parser.ternary()?;
        if parser.pos < parser.toks.len() {
            return err("Invalid evaluation.");
        }
        Ok(Self { root })
    }

    /// Evaluates the expression.
    pub fn evaluate(&self, scope: &dyn Scope) -> Result<Value, ExprError> {
        eval(&self.root, scope)
    }

    /// Whether the expression reads a `{ns:path}` binding.
    pub fn has_bindings(&self) -> bool {
        fn walk(n: &Node) -> bool {
            match n {
                Node::Bind(_) => true,
                Node::Lit(_) | Node::Var(_) => false,
                Node::Bin(_, a, b) => walk(a) || walk(b),
                Node::Ternary(a, b, c) => walk(a) || walk(b) || walk(c),
                Node::Call(_, args) => args.iter().any(walk),
            }
        }
        walk(&self.root)
    }
}

/// Compiles and evaluates `src` once.
pub fn evaluate(src: &str, scope: &dyn Scope) -> Result<Value, ExprError> {
    Expr::compile(src)?.evaluate(scope)
}

fn eval(node: &Node, scope: &dyn Scope) -> Result<Value, ExprError> {
    match node {
        Node::Lit(v) => Ok(v.clone()),
        Node::Var(name) => scope
            .variable(name)
            .ok_or_else(|| ExprError(format!("Unable to find the variable '{name}'."))),
        Node::Bind(key) => scope
            .binding(key)
            .ok_or_else(|| ExprError(format!("Unable to find the variable '{key}'."))),
        Node::Ternary(c, a, b) => {
            // an invalid condition is false
            let cond = eval(c, scope).is_ok_and(|v| v.is_true());
            eval(if cond { a } else { b }, scope)
        }
        Node::Bin(op, l, r) => {
            let left = eval(l, scope)?;
            let right = eval(r, scope)?;
            binary(*op, &left, &right)
        }
        Node::Call(f, args) => {
            let mut values = Vec::with_capacity(args.len());
            for a in args {
                values.push(eval(a, scope)?);
            }
            call(*f, &values, scope)
        }
    }
}

fn truth(b: bool) -> Value {
    Value::Number(if b { 1.0 } else { 0.0 })
}

fn as_int(v: f64) -> i32 {
    // C's `(int)` conversion, saturated instead of undefined
    v as i32
}

fn binary(op: BinOp, left: &Value, right: &Value) -> Result<Value, ExprError> {
    Ok(match op {
        BinOp::Add => match left {
            Value::Number(l) => Value::Number(l + right.to_number()),
            Value::Str(l) => Value::Str(format!("{l}{}", right.to_text())),
            Value::Undefined => return err("Unknown operator: +"),
        },
        BinOp::Mul => Value::Number(left.to_number() * right.to_number()),
        BinOp::Sub => Value::Number(left.to_number() - right.to_number()),
        BinOp::Div => {
            let r = right.to_number();
            if r == 0.0 {
                Value::Number(0.0)
            } else {
                Value::Number(left.to_number() / r)
            }
        }
        BinOp::Shl => Value::Number(f64::from(
            as_int(left.to_number()).wrapping_shl(as_int(right.to_number()) as u32),
        )),
        BinOp::Shr => Value::Number(f64::from(
            as_int(left.to_number()).wrapping_shr(as_int(right.to_number()) as u32),
        )),
        BinOp::Pow => Value::Number(left.to_number().powf(right.to_number())),
        BinOp::Gt => truth(left.to_number() > right.to_number()),
        BinOp::Ge => truth(left.to_number() >= right.to_number()),
        BinOp::Lt => truth(left.to_number() < right.to_number()),
        BinOp::Le => truth(left.to_number() <= right.to_number()),
        BinOp::And => truth(left.to_number() != 0.0 && right.to_number() != 0.0),
        BinOp::BitAnd => Value::Number(f64::from(
            as_int(left.to_number()) & as_int(right.to_number()),
        )),
        BinOp::Or => truth(left.to_number() != 0.0 || right.to_number() != 0.0),
        BinOp::BitOr => Value::Number(f64::from(
            as_int(left.to_number()) | as_int(right.to_number()),
        )),
        BinOp::Eq | BinOp::Ne => {
            let eq = match (left, right) {
                (Value::Number(l), Value::Number(r)) => l == r,
                (Value::Str(l), Value::Str(r)) => l == r,
                (Value::Str(l), r) => *l == r.to_text(),
                (l, r) => l.to_number() == r.to_number(),
            };
            truth(if op == BinOp::Eq { eq } else { !eq })
        }
        BinOp::Not => truth(right.to_number() == 0.0),
    })
}

/// The text of an argument as Batocera's functions see it (quotes
/// removed).
fn text(v: &Value) -> String {
    v.to_text()
}

fn flag(b: bool) -> Value {
    truth(b)
}

/// Batocera's `kiloBytesToString` / `megaBytesToString`.
fn size_to_string(mut size: u64, units: &[&str]) -> String {
    let mut div = 0;
    let mut rem = 0;
    while size >= 1024 && div < units.len() {
        rem = size % 1024;
        div += 1;
        size /= 1024;
    }
    // Batocera bug fixed: for huge sizes Batocera reads one past its unit
    // list (undefined behavior); the unit is empty here
    let unit = units.get(div).copied().unwrap_or("");
    let size_d = size as f32 as f64 + rem as f32 as f64 / 1024.0;
    format!("{size_d:.2} {unit}")
}

fn file_size(path: &str) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// `Utils::String::proper`.
fn proper(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = first.to_ascii_uppercase().to_string();
            out.push_str(&chars.as_str().to_ascii_lowercase());
            out
        }
    }
}

/// `Utils::String::toBoolean`.
pub fn to_boolean(s: &str) -> bool {
    matches!(s.as_bytes().first(), Some(b'1' | b't' | b'T' | b'y' | b'Y'))
}

/// `Utils::String::toInteger`: digits up to `.`, space or end; anything
/// else gives 0.
pub fn to_integer(s: &str) -> i64 {
    let s = s.trim_start_matches(' ');
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut value: i64 = 0;
    for c in s.bytes() {
        if matches!(c, b'.' | b' ' | b'\r' | b'\n') {
            break;
        }
        if !c.is_ascii_digit() {
            return 0;
        }
        value = value.wrapping_mul(10).wrapping_add(i64::from(c - b'0'));
    }
    if neg { -value } else { value }
}

/// Batocera's `secondsToString`.
fn seconds_to_string(scope: &dyn Scope, seconds: i64, as_time: bool) -> String {
    if seconds == 0 {
        return scope.translate("never");
    }
    let d = seconds / 86400;
    let mut h = (seconds / 3600) % 24;
    let m = (seconds / 60) % 60;
    let s = seconds % 60;
    if as_time {
        return if d > 0 {
            format!("{d:02} {h:02}:{m:02}:{s:02}")
        } else if h > 0 {
            format!("{h:02}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        };
    }
    let fmt = |key: &str, n: i64| scope.translate(key).replacen("%d", &n.to_string(), 1);
    if d > 1 {
        let days = fmt("%d d", d);
        if h > 0 {
            let hours = fmt("%d h", h);
            if m > 0 {
                return format!("{days} {hours} {}", fmt("%d mn", m));
            }
            return format!("{days} {hours}");
        } else if m > 0 {
            return format!("{days} {}", fmt("%d mn", m));
        }
        days
    } else if h > 0 || d > 0 {
        if d > 0 {
            h += d * 24;
        }
        let hours = fmt("%d h", h);
        if m > 0 {
            return format!("{hours} {}", fmt("%d mn", m));
        }
        hours
    } else if m > 0 {
        fmt("%d mn", m)
    } else {
        fmt("%d sec", s)
    }
}

/// Batocera's `getElapsedSinceString`.
fn elapsed_since(scope: &dyn Scope, time: time_util::TimeT) -> String {
    if time == 0 || time == -1 {
        return scope.translate("never");
    }
    let dur = time_util::Duration::new(time_util::now() - time);
    let (one, many, n) = if dur.get_days() > 365 {
        ("%d year ago", "%d years ago", dur.get_days() / 365)
    } else if dur.get_days() > 0 {
        ("%d day ago", "%d days ago", dur.get_days())
    } else if dur.get_hours() > 0 {
        ("%d hour ago", "%d hours ago", dur.get_hours())
    } else if dur.get_minutes() > 0 {
        ("%d minute ago", "%d minutes ago", dur.get_minutes())
    } else {
        ("%d second ago", "%d seconds ago", dur.get_seconds())
    };
    scope
        .translate_plural(one, many, u64::from(n))
        .replacen("%d", &n.to_string(), 1)
}

fn date_part(arg: &Value, parse_format: &str, out_format: &str) -> Value {
    let time = time_util::string_to_time(&text(arg), parse_format);
    Value::Str(if time <= 0 {
        String::new()
    } else {
        time_util::time_to_string(time, out_format)
    })
}

/// The value of a function's text result that Batocera re-reads as an
/// expression token: a number when it is one, else an error.
fn reparse_number(s: &str) -> Result<Value, ExprError> {
    let t = s.trim();
    if !t.is_empty() && t.parse::<f64>().is_ok() {
        Ok(Value::Number(pugixml::as_double(t)))
    } else {
        err(format!("Unable to find the variable '{t}'."))
    }
}

fn call(f: Func, args: &[Value], scope: &dyn Scope) -> Result<Value, ExprError> {
    let a = |i: usize| text(&args[i]);
    Ok(match f {
        Func::Exists => flag(fs::exists(&a(0))),
        Func::IsDirectory => flag(fs::is_directory(&a(0))),
        Func::GetExtension => Value::Str(string_util::to_lower(&fs::get_extension(&a(0)))),
        Func::FileName => Value::Str(fs::get_file_name(&a(0))),
        Func::Stem => Value::Str(fs::get_stem(&a(0))),
        Func::Directory => Value::Str(fs::get_parent(&a(0))),
        Func::FileSize => Value::Number(file_size(&a(0)) as f64),
        Func::FileSizeKb => Value::Str(size_to_string(
            file_size(&a(0)) / 1024,
            &["KB", "MB", "GB", "TB"],
        )),
        Func::FileSizeMb => Value::Str(size_to_string(
            file_size(&a(0)) / 1024 / 1024,
            &["MB", "GB", "TB"],
        )),
        Func::FirstFile => args
            .iter()
            .find(|v| fs::exists(&text(v)))
            .cloned()
            .unwrap_or_else(|| Value::Str(String::new())),
        Func::Empty => flag(a(0).is_empty()),
        Func::Lower => match &args[0] {
            Value::Str(s) => Value::Str(string_util::to_lower(s)),
            v => v.clone(),
        },
        Func::Upper => match &args[0] {
            Value::Str(s) => Value::Str(string_util::to_upper(s)),
            v => v.clone(),
        },
        Func::Trim => Value::Str(string_util::trim(&a(0))),
        Func::Proper => Value::Str(proper(&a(0))),
        Func::ToInteger => match &args[0] {
            Value::Str(s) => reparse_number(s)?,
            v => v.clone(),
        },
        Func::ToBoolean => flag(to_boolean(&a(0))),
        Func::Translate => Value::Str(scope.translate(&a(0))),
        Func::Contains => flag(a(0).contains(a(1).as_str())),
        Func::StartsWith => flag(a(0).starts_with(a(1).as_str())),
        Func::EndsWith => flag(a(0).ends_with(a(1).as_str())),
        Func::InList => {
            let list = string_util::to_upper(&a(0));
            let item = string_util::to_upper(&a(1));
            flag(list.split(',').filter(|s| !s.is_empty()).any(|s| s == item))
        }
        Func::TranslateList => {
            // Batocera bug fixed: Batocera translated the whole list once
            // per item instead of each item
            let list = a(0);
            let items: Vec<String> = list
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| scope.translate(s))
                .collect();
            Value::Str(items.join(","))
        }
        Func::Min => Value::Number(f64::from(
            (args[0].to_number() as f32).min(args[1].to_number() as f32),
        )),
        Func::Max => Value::Number(f64::from(
            (args[0].to_number() as f32).max(args[1].to_number() as f32),
        )),
        Func::Clamp => {
            // Batocera bug fixed: Batocera's `Math::clamp` receives its
            // arguments in the wrong order and only enforces the lower
            // bound; `clamp(x, min, max)` clamps to both bounds here
            let (x, lo, hi) = (
                args[0].to_number() as f32,
                args[1].to_number() as f32,
                args[2].to_number() as f32,
            );
            Value::Number(f64::from(x.min(hi).max(lo)))
        }
        Func::ToString => Value::Str(a(0)),
        Func::Default => {
            let data = a(0);
            Value::Str(if data.is_empty() {
                scope.translate("Unknown")
            } else if data == "0" {
                scope.translate("None")
            } else {
                data
            })
        }
        Func::Year => date_part(&args[0], "%Y%m%d", "%Y"),
        Func::Month => date_part(&args[0], "%Y%m%d", "%m"),
        Func::Day => date_part(&args[0], "%Y%m%d", "%d"),
        Func::Date => date_part(&args[0], "%Y%m%d", &scope.date_format()),
        Func::Time => date_part(
            &args[0],
            "%Y%m%dT%H%M%S",
            if scope.clock_mode_12() {
                "%I:%M %p"
            } else {
                "%H:%M"
            },
        ),
        Func::Elapsed => {
            let time = time_util::string_to_time(&a(0), "%Y%m%dT%H%M%S");
            Value::Str(if time <= 0 {
                String::new()
            } else {
                elapsed_since(scope, time)
            })
        }
        Func::ExpandSeconds | Func::FormatSeconds => {
            let seconds = to_integer(&a(0));
            Value::Str(if seconds == 0 {
                String::new()
            } else {
                seconds_to_string(scope, seconds, f == Func::FormatSeconds)
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Vars(HashMap<&'static str, Value>);

    impl Scope for Vars {
        fn variable(&self, name: &str) -> Option<Value> {
            self.0.get(name).cloned()
        }
        fn binding(&self, key: &str) -> Option<Value> {
            self.0.get(key).cloned()
        }
    }

    fn vars() -> Vars {
        Vars(HashMap::from([
            ("game:gametime", Value::Number(10.0)),
            ("game.duration", Value::Number(5.0)),
            ("name", Value::Str("Alien".to_owned())),
            ("five", Value::Str("5".to_owned())),
            ("system.cheevos", Value::Number(1.0)),
        ]))
    }

    fn ev(src: &str) -> Value {
        evaluate(src, &vars()).unwrap_or_else(|e| panic!("{src}: {e}"))
    }

    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    fn n(v: f64) -> Value {
        Value::Number(v)
    }

    #[test]
    fn batocera_self_tests() {
        // Batocera's own `performUnitTests`
        assert_eq!(ev("game.duration.tostring()"), s("5"));
        assert_eq!(ev("\"toto\".startswith(\"to\")"), n(1.0));
        assert_eq!(ev("\"c:/testpath/toto.zip\".filename()"), s("toto.zip"));
        assert_eq!(
            ev("\"c:/testpath/toto.zip\".directory().filename()"),
            s("testpath")
        );
        assert_eq!(
            ev("tostring(game.duration).upper().lower().tointeger().tostring()"),
            s("5")
        );
        assert_eq!(
            ev("upper(lower(tostring(game.duration + 5))).tointeger().tostring()"),
            s("10")
        );
        assert_eq!(ev("tostring(0.5)"), s("0.500000"));
        assert_eq!(
            ev(
                "{game:gametime} == 0 ? \"never\".upper() : ({game:gametime}.tostring() + \" sec\").upper()"
            ),
            s("10 SEC")
        );
        assert_eq!(
            ev("${game.duration} == 0 ? \"never\" : (${game.duration}.tostring() + \" sec\")"),
            s("5 sec")
        );
        assert_eq!(
            ev("upper({game:gametime} == 0 ? \"never\" : ({game:gametime}.tostring() + \" sec\"))"),
            s("10 SEC")
        );
        assert_eq!(
            ev("(5 + (6 < 10 ? 3 + 2 == 5 ? 1 : 0 : 10)).tostring()"),
            s("6")
        );
        assert_eq!(ev("lower(tostring({game:gametime}))"), s("10"));
        assert_eq!(
            ev("!empty(\"Alien Syndrome\") ? upper(\"test\") : \"\""),
            s("TEST")
        );
    }

    #[test]
    fn operators_follow_batocera_precedence() {
        assert_eq!(ev("1 + 2 * 3"), n(7.0));
        assert_eq!(ev("2 ^ 3 ^ 2"), n(64.0)); // left-associative
        assert_eq!(ev("10 / 0"), n(0.0));
        assert_eq!(ev("1 < 2 && 3 > 4 || 1"), n(1.0));
        assert_eq!(ev("1 and 0 or 1"), n(1.0));
        assert_eq!(ev("-2 ^ 2"), n(-4.0)); // 0 - (2 ^ 2)
        assert_eq!(ev("!0"), n(1.0));
        assert_eq!(ev("!1 + 1"), n(1.0));
        assert_eq!(ev("1 << 4"), n(16.0));
        assert_eq!(ev("6 & 3"), n(2.0));
        assert_eq!(ev("6 | 3"), n(7.0));
        assert_eq!(ev("true + true"), n(2.0));
        // Batocera quirk kept: `a * -b` is `(a * 0) - b`
        assert_eq!(ev("3 * -2"), n(-2.0));
    }

    #[test]
    fn strings_and_comparisons() {
        assert_eq!(ev("'a' + 1"), s("a1"));
        assert_eq!(ev("${five} + 1"), s("51"));
        assert_eq!(ev("1 + ${five}"), n(6.0));
        assert_eq!(ev("name == 'Alien'"), n(1.0));
        assert_eq!(ev("name != 'Alien'"), n(0.0));
        assert_eq!(ev("${five} == 5"), n(1.0));
        assert_eq!(ev("'10' > '9'"), n(1.0)); // numeric
        assert_eq!(ev("''"), s(""));
        assert_eq!(ev(""), Value::Undefined);
        // a string condition is false
        assert_eq!(ev("'x' ? 1 : 2"), n(2.0));
        // an invalid condition is false
        assert_eq!(ev("nope ? 1 : 2"), n(2.0));
    }

    #[test]
    fn errors() {
        let v = vars();
        assert!(evaluate("undefined_var", &v).is_err());
        assert!(evaluate("1 +", &v).is_err());
        assert!(evaluate("* 2", &v).is_err());
        assert!(evaluate("1 2", &v).is_err());
        assert!(evaluate("(1", &v).is_err());
        assert!(evaluate("nofunc(1)", &v).is_err());
        assert!(evaluate("lower(1, 2)", &v).is_err());
        assert!(evaluate("./a.png", &v).is_err());
        assert!(evaluate("1 = 2", &v).is_err());
        assert!(evaluate("{game:missing}", &v).is_err());
    }

    #[test]
    fn size_and_nesting_are_bounded() {
        // Batocera bug fixed: deep expressions overflowed the stack
        let v = vars();
        let parens = |n: usize| "(".repeat(n) + "1" + &")".repeat(n);
        assert_eq!(ev(&parens(MAX_NESTING)), Value::Number(1.0));
        assert_eq!(
            evaluate(&parens(MAX_NESTING + 1), &v)
                .unwrap_err()
                .to_string(),
            "Expression nested too deeply."
        );
        let calls = |n: usize| "lower(".repeat(n) + "'A'" + &")".repeat(n);
        assert_eq!(ev(&calls(MAX_NESTING)), Value::Str("a".to_owned()));
        assert!(evaluate(&calls(MAX_NESTING + 1), &v).is_err());
        // a long chain: too many tokens
        let sum = |n: usize| vec!["1"; n].join("+");
        assert_eq!(
            ev(&sum(MAX_TOKENS / 2)),
            Value::Number((MAX_TOKENS / 2) as f64)
        );
        assert_eq!(
            evaluate(&sum(MAX_TOKENS / 2 + 1), &v)
                .unwrap_err()
                .to_string(),
            "Expression too long."
        );
        let methods = "'A'".to_owned() + &".lower()".repeat(MAX_TOKENS);
        assert!(evaluate(&methods, &v).is_err());
        // a megabyte of parentheses: an error, not a crash
        assert!(evaluate(&"(".repeat(1 << 20), &v).is_err());
    }

    #[test]
    fn functions() {
        assert_eq!(ev("min(3, 4)"), n(3.0));
        assert_eq!(ev("max(3, 4)"), n(4.0));
        assert_eq!(ev("clamp(5, 0, 1)"), n(1.0));
        assert_eq!(ev("clamp(-5, 0, 1)"), n(0.0));
        assert_eq!(ev("inlist('a,b,c', 'B')"), n(1.0));
        assert_eq!(ev("inlist('a,b,c', 'd')"), n(0.0));
        assert_eq!(ev("contains('hello', 'ell')"), n(1.0));
        assert_eq!(ev("endswith('hello', 'lo')"), n(1.0));
        assert_eq!(ev("proper('hELLO world')"), s("Hello world"));
        assert_eq!(ev("trim('  a ')"), s("a"));
        assert_eq!(ev("default('')"), s("Unknown"));
        assert_eq!(ev("default(0)"), s("None"));
        assert_eq!(ev("default('x')"), s("x"));
        assert_eq!(ev("toboolean('yes')"), n(1.0));
        assert_eq!(ev("'5.5'.tointeger()"), n(5.5));
        assert_eq!(ev("empty('')"), n(1.0));
        assert_eq!(ev("year('19900215')"), s("1990"));
        assert_eq!(ev("month('19900215')"), s("02"));
        assert_eq!(ev("day('')"), s(""));
        assert_eq!(ev("formatseconds(3725)"), s("01:02:05"));
        assert_eq!(ev("expandseconds(3725)"), s("1 h 2 mn"));
        assert_eq!(ev("expandseconds(0)"), s(""));
        assert_eq!(ev("exists('/nonexistent/x')"), n(0.0));
        assert_eq!(ev("firstfile('/nonexistent/a', '/')"), s("/"));
        assert_eq!(ev("getextension('a/B.PNG')"), s(".png"));
        assert_eq!(ev("stem('a/b.png')"), s("b"));
        assert_eq!(ev("EXISTS('/')"), n(1.0));
    }

    #[test]
    fn colors() {
        let v = vars();
        let e = Expr::compile_with("{game:gametime} > 5 ? red : 00FF00", true).unwrap();
        assert_eq!(e.evaluate(&v).unwrap(), n(f64::from(0xFF0000FFu32)));
        assert!(e.has_bindings());
        let e = Expr::compile_with("0 ? red : 00FF00", true).unwrap();
        assert_eq!(e.evaluate(&v).unwrap(), n(f64::from(0x00FF00FFu32)));
        // without the color mode a bare name is a variable
        assert!(evaluate("red", &v).is_err());
    }

    #[test]
    fn number_texts() {
        assert_eq!(number_text(5.0), "5");
        assert_eq!(number_text(0.5), "0.500000");
        assert_eq!(std_to_string(1.0), "1.000000");
        assert_eq!(to_integer(" 12.7"), 12);
        assert_eq!(to_integer("-3"), -3);
        assert_eq!(to_integer("1x"), 0);
    }
}
