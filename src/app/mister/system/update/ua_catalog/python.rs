//! A reader of the declarative Python Update_All's catalog is written in
//! (`databases.py`, `settings_screen_model.py`): its tokens, its
//! statements by indentation, and its expressions as a tree.
//!
//! Strict: the lexer refuses what these files never hold (a character
//! that is no Python token, a non-ASCII name, an unclosed bracket or
//! string), and the expression parser accepts Python's expression grammar
//! only (literals, names, calls, subscripts, attributes, operators,
//! conditional expressions, lambdas, comprehensions, displays): any other
//! token where an expression is expected is an error, so a file that is
//! no longer the kind of Python [`super`] reads fails instead of giving a
//! wrong catalog. Nothing is evaluated; f-strings keep their text.
//!
//! Only what the catalog needs is kept: string literals decoded, every
//! other literal as written. Memory: the tokens of a file and the tree of
//! the expressions asked for, freed when the catalog is built.

use std::fmt;
use std::ops::Range;

/// Why a file was refused: where and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PyError {
    /// 1-based line.
    pub line: u32,
    pub message: String,
}

impl fmt::Display for PyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for PyError {}

fn err<T>(line: u32, message: impl Into<String>) -> Result<T, PyError> {
    Err(PyError {
        line,
        message: message.into(),
    })
}

/// A token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    /// A name or a keyword.
    Name(String),
    /// A string literal (not an f-string), its escapes decoded.
    Str(String),
    /// An f-string: its text, the replacement fields kept as written.
    FStr(String),
    /// A number, as written.
    Num(String),
    /// An operator or a delimiter.
    Op(&'static str),
}

/// A token and where it is.
#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    /// 1-based line.
    pub line: u32,
    /// 0-based column (characters).
    pub col: u32,
    /// The first token of a logical line: a new statement.
    pub starts_stmt: bool,
    /// The brackets around it (an opening and its closing bracket are at
    /// the level outside them).
    pub depth: u32,
}

impl Token {
    #[must_use]
    pub fn is_op(&self, op: &str) -> bool {
        matches!(self.tok, Tok::Op(o) if o == op)
    }

    #[must_use]
    pub fn is_name(&self, name: &str) -> bool {
        matches!(&self.tok, Tok::Name(n) if n == name)
    }

    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match &self.tok {
            Tok::Name(n) => Some(n),
            _ => None,
        }
    }

    #[must_use]
    pub fn str(&self) -> Option<&str> {
        match &self.tok {
            Tok::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// The operators and delimiters, longest first.
const OPS: [&str; 47] = [
    "**=", "//=", ">>=", "<<=", "...", "->", ":=", "**", "//", "==", "!=", "<=", ">=", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "@=", ">>", "<<", "(", ")", "[", "]", "{", "}", ",", ":",
    ";", ".", "+", "-", "*", "/", "%", "<", ">", "=", "&", "|", "^", "~", "@",
];

/// The tokens of `src`.
///
/// # Errors
///
/// A character that starts no token, an unclosed string or bracket, a
/// closing bracket without its opening one, a bad escape.
pub fn tokenize(src: &str) -> Result<Vec<Token>, PyError> {
    Lexer {
        src,
        i: 0,
        line: 1,
        line_start: 0,
        depth: 0,
        stack: Vec::new(),
        new_line: true,
    }
    .run()
}

/// [`tokenize`]'s state.
struct Lexer<'a> {
    src: &'a str,
    i: usize,
    line: u32,
    /// Where the current line starts.
    line_start: usize,
    depth: u32,
    /// The opening brackets not closed yet.
    stack: Vec<u8>,
    /// The next token starts a logical line.
    new_line: bool,
}

impl Lexer<'_> {
    fn run(mut self) -> Result<Vec<Token>, PyError> {
        let mut toks = Vec::with_capacity(self.src.len() / 6);
        while self.i < self.src.len() {
            if self.trivia()? {
                continue;
            }
            let col = u32::try_from(self.src[self.line_start..self.i].chars().count())
                .unwrap_or(u32::MAX);
            let line = self.line;
            let starts_stmt = self.new_line && self.depth == 0;
            self.new_line = false;
            let (tok, depth) = self.token()?;
            toks.push(Token {
                tok,
                line,
                col,
                starts_stmt,
                depth,
            });
        }
        if !self.stack.is_empty() {
            return err(self.line, "a bracket is not closed");
        }
        Ok(toks)
    }

    /// Skips a blank, a line end, a comment or a line continuation:
    /// whether one was there.
    fn trivia(&mut self) -> Result<bool, PyError> {
        let b = self.src.as_bytes();
        match b[self.i] {
            b' ' | b'\t' | b'\x0c' | b'\r' => self.i += 1,
            b'\n' => {
                self.i += 1;
                self.line += 1;
                self.line_start = self.i;
                if self.depth == 0 {
                    self.new_line = true;
                }
            }
            b'#' => {
                while self.i < b.len() && b[self.i] != b'\n' {
                    self.i += 1;
                }
            }
            b'\\' => {
                let mut j = self.i + 1;
                if b.get(j) == Some(&b'\r') {
                    j += 1;
                }
                if b.get(j) != Some(&b'\n') {
                    return err(self.line, "a backslash outside a string");
                }
                self.i = j + 1;
                self.line += 1;
                self.line_start = self.i;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The token at `i` and its bracket level.
    fn token(&mut self) -> Result<(Tok, u32), PyError> {
        let b = self.src.as_bytes();
        let c = b[self.i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let s = self.i;
            while self.i < b.len() && (b[self.i].is_ascii_alphanumeric() || b[self.i] == b'_') {
                self.i += 1;
            }
            let word = &self.src[s..self.i];
            if matches!(b.get(self.i), Some(b'\'' | b'"')) && is_prefix(word) {
                let lower = word.to_ascii_lowercase();
                let text = self.string(lower.contains('r'))?;
                let tok = if lower.contains('f') {
                    Tok::FStr(text)
                } else {
                    Tok::Str(text)
                };
                return Ok((tok, self.depth));
            }
            return Ok((Tok::Name(word.to_owned()), self.depth));
        }
        if c == b'\'' || c == b'"' {
            return Ok((Tok::Str(self.string(false)?), self.depth));
        }
        if c.is_ascii_digit() || (c == b'.' && b.get(self.i + 1).is_some_and(u8::is_ascii_digit)) {
            return Ok((self.number(), self.depth));
        }
        let rest = &self.src[self.i..];
        let Some(op) = OPS.iter().copied().find(|op| rest.starts_with(*op)) else {
            let ch = rest.chars().next().unwrap_or('?');
            return err(self.line, format!("unexpected character {ch:?}"));
        };
        self.i += op.len();
        let depth = self.bracket(op)?;
        Ok((Tok::Op(op), depth))
    }

    /// A number, as written.
    fn number(&mut self) -> Tok {
        let b = self.src.as_bytes();
        let s = self.i;
        while self.i < b.len() {
            let d = b[self.i];
            let exp_sign = (d == b'+' || d == b'-')
                && matches!(b[self.i - 1], b'e' | b'E')
                && !self.src[s..self.i].starts_with("0x");
            if d.is_ascii_alphanumeric() || d == b'_' || d == b'.' || exp_sign {
                self.i += 1;
            } else {
                break;
            }
        }
        Tok::Num(self.src[s..self.i].to_owned())
    }

    /// Follows the brackets: the level of operator `op`.
    fn bracket(&mut self, op: &str) -> Result<u32, PyError> {
        let open = match op {
            "(" | "[" | "{" => {
                self.stack.push(op.as_bytes()[0]);
                self.depth += 1;
                return Ok(self.depth - 1);
            }
            ")" => b'(',
            "]" => b'[',
            "}" => b'{',
            _ => return Ok(self.depth),
        };
        if self.stack.pop() != Some(open) {
            return err(self.line, format!("'{op}' without its opening bracket"));
        }
        self.depth -= 1;
        Ok(self.depth)
    }

    /// The string literal at `i` (its opening quote), the lines it spans
    /// counted.
    fn string(&mut self, raw: bool) -> Result<String, PyError> {
        let (text, end, lines) = string(self.src, self.i, raw, self.line)?;
        self.i = end;
        if lines > 0 {
            self.line += lines;
            self.line_start = self.src[..end].rfind('\n').map_or(0, |p| p + 1);
        }
        Ok(text)
    }
}

/// Whether `word` is a string prefix (`r`, `b`, `f`, `u`, `rb`, `fr`...).
fn is_prefix(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    matches!(
        w.as_str(),
        "r" | "u" | "b" | "f" | "br" | "rb" | "fr" | "rf"
    )
}

/// The string literal at `start` (its opening quote): its text, the index
/// after it, the newlines it spans.
fn string(src: &str, start: usize, raw: bool, line: u32) -> Result<(String, usize, u32), PyError> {
    let bytes = src.as_bytes();
    let quote = bytes[start];
    let triple = bytes.len() >= start + 3 && bytes[start + 1] == quote && bytes[start + 2] == quote;
    let mut i = start + if triple { 3 } else { 1 };
    let mut out = String::new();
    let mut lines = 0u32;
    loop {
        let Some(ch) = src[i..].chars().next() else {
            return err(line, "a string is not closed");
        };
        if ch == quote as char {
            if !triple {
                return Ok((out, i + 1, lines));
            }
            if bytes.get(i + 1) == Some(&quote) && bytes.get(i + 2) == Some(&quote) {
                return Ok((out, i + 3, lines));
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\n' {
            if !triple {
                return err(line + lines, "a string is not closed on its line");
            }
            lines += 1;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch != '\\' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(esc) = src[i + 1..].chars().next() else {
            return err(line + lines, "a string is not closed");
        };
        if raw {
            out.push('\\');
            out.push(esc);
            if esc == '\n' {
                lines += 1;
            }
            i += 1 + esc.len_utf8();
            continue;
        }
        i += 1 + esc.len_utf8();
        match esc {
            '\n' => lines += 1,
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0' => out.push('\0'),
            'x' | 'u' | 'U' => {
                let len = match esc {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let hex = src.get(i..i + len).unwrap_or("");
                let ch = u32::from_str_radix(hex, 16)
                    .ok()
                    .filter(|_| hex.len() == len)
                    .and_then(char::from_u32);
                let Some(ch) = ch else {
                    return err(line + lines, format!("a bad \\{esc} escape"));
                };
                out.push(ch);
                i += len;
            }
            // Python keeps the backslash of an unknown escape
            _ => {
                out.push('\\');
                out.push(esc);
            }
        }
    }
}

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// String literals (adjacent ones joined).
    Str(String),
    /// An f-string (or literals joined with one), its text.
    FStr(String),
    Name(String),
    Num(String),
    /// `{k: v, **spread}`: `None` keys are the spreads.
    Dict(Vec<(Option<Expr>, Expr)>),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    /// `f(a, k=b, *c, **d)`: the keyword's name, `*`/`**` for the
    /// unpackings, `None` for a positional argument.
    Call(Box<Expr>, Vec<(Option<String>, Expr)>),
    /// `*x` in a display or a call.
    Starred(Box<Expr>),
    /// `lambda ...: body`.
    Lambda(Box<Expr>),
    /// `value[index]`.
    Subscript(Box<Expr>, Box<Expr>),
    /// `value.name`.
    Attr(Box<Expr>, String),
    /// Any other expression (operators, conditional expressions,
    /// comprehensions, sets, slices): its parts.
    Other(Vec<Expr>),
}

impl Expr {
    /// The value of `key` (a string) in a dict display.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Expr> {
        match self {
            Expr::Dict(items) => items.iter().find_map(|(k, v)| match k {
                Some(Expr::Str(s)) if s == key => Some(v),
                _ => None,
            }),
            _ => None,
        }
    }

    /// The text of a plain string literal.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Expr::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The parts of this expression, in source order.
    #[must_use]
    pub fn children(&self) -> Vec<&Expr> {
        match self {
            Expr::Str(_) | Expr::FStr(_) | Expr::Name(_) | Expr::Num(_) => Vec::new(),
            Expr::Dict(items) => items
                .iter()
                .flat_map(|(k, v)| k.iter().chain(std::iter::once(v)))
                .collect(),
            Expr::List(v) | Expr::Tuple(v) | Expr::Other(v) => v.iter().collect(),
            Expr::Call(f, args) => std::iter::once(&**f)
                .chain(args.iter().map(|(_, a)| a))
                .collect(),
            Expr::Starred(e) | Expr::Lambda(e) | Expr::Attr(e, _) => vec![&**e],
            Expr::Subscript(a, b) => vec![&**a, &**b],
        }
    }

    /// Visits this expression and every part of it, depth first in source
    /// order.
    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        f(self);
        for c in self.children() {
            c.visit(f);
        }
    }

    /// Visits this expression and every part of it, depth first in source
    /// order, until `f` returns `Some`.
    #[must_use]
    pub fn find_map<'a, T>(&'a self, f: &mut dyn FnMut(&'a Expr) -> Option<T>) -> Option<T> {
        if let Some(t) = f(self) {
            return Some(t);
        }
        self.children().into_iter().find_map(|c| c.find_map(f))
    }
}

/// Parses `toks` as one expression (all of them).
///
/// # Errors
///
/// Tokens that are not an expression, or more than one.
pub fn parse_expr(toks: &[Token]) -> Result<Expr, PyError> {
    let mut p = Parser { toks, pos: 0 };
    let e = p.test()?;
    if let Some(t) = toks.get(p.pos) {
        return err(
            t.line,
            format!("unexpected {:?} after an expression", t.tok),
        );
    }
    Ok(e)
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn peek_op(&self, op: &str) -> bool {
        self.peek().is_some_and(|t| t.is_op(op))
    }

    fn peek_name(&self, name: &str) -> bool {
        self.peek().is_some_and(|t| t.is_name(name))
    }

    fn line(&self) -> u32 {
        self.peek()
            .or_else(|| self.toks.last())
            .map_or(0, |t| t.line)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        let yes = self.peek_op(op);
        if yes {
            self.pos += 1;
        }
        yes
    }

    fn eat_name(&mut self, name: &str) -> bool {
        let yes = self.peek_name(name);
        if yes {
            self.pos += 1;
        }
        yes
    }

    fn expect_op(&mut self, op: &str) -> Result<(), PyError> {
        if self.eat_op(op) {
            Ok(())
        } else {
            err(
                self.line(),
                format!("'{op}' expected, found {:?}", self.peek().map(|t| &t.tok)),
            )
        }
    }

    /// `lambda` or a conditional expression.
    fn test(&mut self) -> Result<Expr, PyError> {
        if self.eat_name("lambda") {
            // the parameters (names, defaults, stars) up to the colon
            while !self.peek_op(":") {
                if self.peek().is_none() {
                    return err(self.line(), "a lambda without its colon");
                }
                self.pos += 1;
            }
            self.pos += 1;
            return Ok(Expr::Lambda(Box::new(self.test()?)));
        }
        let e = self.or_test()?;
        if self.eat_name("if") {
            let cond = self.or_test()?;
            if !self.eat_name("else") {
                return err(self.line(), "'else' expected");
            }
            let other = self.test()?;
            return Ok(Expr::Other(vec![e, cond, other]));
        }
        Ok(e)
    }

    fn or_test(&mut self) -> Result<Expr, PyError> {
        let mut parts = vec![self.and_test()?];
        while self.eat_name("or") {
            parts.push(self.and_test()?);
        }
        Ok(one_or_other(parts))
    }

    fn and_test(&mut self) -> Result<Expr, PyError> {
        let mut parts = vec![self.not_test()?];
        while self.eat_name("and") {
            parts.push(self.not_test()?);
        }
        Ok(one_or_other(parts))
    }

    fn not_test(&mut self) -> Result<Expr, PyError> {
        if self.eat_name("not") {
            return Ok(Expr::Other(vec![self.not_test()?]));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Expr, PyError> {
        let mut parts = vec![self.arith()?];
        loop {
            let t = self.peek();
            let op = t.is_some_and(|t| {
                ["<", ">", "==", ">=", "<=", "!="]
                    .iter()
                    .any(|o| t.is_op(o))
                    || t.is_name("in")
                    || t.is_name("is")
            });
            if op {
                self.pos += 1;
                // `is not`
                self.eat_name("not");
            } else if self.peek_name("not")
                && self.toks.get(self.pos + 1).is_some_and(|t| t.is_name("in"))
            {
                self.pos += 2;
            } else {
                break;
            }
            parts.push(self.arith()?);
        }
        Ok(one_or_other(parts))
    }

    /// Every binary operator of Python's arithmetic and bitwise levels
    /// (their precedences do not matter here).
    fn arith(&mut self) -> Result<Expr, PyError> {
        let mut parts = vec![self.unary()?];
        while self.peek().is_some_and(|t| {
            [
                "+", "-", "*", "/", "//", "%", "**", "|", "&", "^", "<<", ">>", "@",
            ]
            .iter()
            .any(|o| t.is_op(o))
        }) {
            self.pos += 1;
            parts.push(self.unary()?);
        }
        Ok(one_or_other(parts))
    }

    fn unary(&mut self) -> Result<Expr, PyError> {
        if self.eat_op("-") || self.eat_op("+") || self.eat_op("~") {
            return Ok(Expr::Other(vec![self.unary()?]));
        }
        self.power()
    }

    fn power(&mut self) -> Result<Expr, PyError> {
        let mut e = self.atom()?;
        loop {
            if self.eat_op("(") {
                let args = self.call_args()?;
                e = Expr::Call(Box::new(e), args);
            } else if self.eat_op("[") {
                let index = self.subscripts()?;
                self.expect_op("]")?;
                e = Expr::Subscript(Box::new(e), Box::new(index));
            } else if self.eat_op(".") {
                let Some(name) = self.peek().and_then(Token::name).map(str::to_owned) else {
                    return err(self.line(), "a name expected after '.'");
                };
                self.pos += 1;
                e = Expr::Attr(Box::new(e), name);
            } else {
                return Ok(e);
            }
        }
    }

    /// The arguments of a call, its `)` eaten.
    fn call_args(&mut self) -> Result<Vec<(Option<String>, Expr)>, PyError> {
        let mut args = Vec::new();
        while !self.eat_op(")") {
            let arg = if self.eat_op("**") {
                (Some("**".to_owned()), self.test()?)
            } else if self.eat_op("*") {
                (Some("*".to_owned()), self.test()?)
            } else if self.peek().and_then(Token::name).is_some()
                && self.toks.get(self.pos + 1).is_some_and(|t| t.is_op("="))
            {
                let name = self.peek().and_then(Token::name).unwrap_or("").to_owned();
                self.pos += 2;
                (Some(name), self.test()?)
            } else {
                let e = self.test()?;
                if self.peek_name("for") {
                    (None, self.comprehension(vec![e])?)
                } else {
                    (None, e)
                }
            };
            args.push(arg);
            if !self.eat_op(",") {
                self.expect_op(")")?;
                break;
            }
        }
        Ok(args)
    }

    /// `a`, `a:b`, `a:b:c`, several separated by commas.
    fn subscripts(&mut self) -> Result<Expr, PyError> {
        let mut items = Vec::new();
        loop {
            let mut parts = Vec::new();
            let mut slice = false;
            loop {
                if self.eat_op(":") {
                    slice = true;
                    continue;
                }
                if self.peek_op("]") || self.peek_op(",") {
                    break;
                }
                parts.push(self.test()?);
                if !self.peek_op(":") {
                    break;
                }
            }
            items.push(if slice || parts.len() != 1 {
                Expr::Other(parts)
            } else {
                parts.remove(0)
            });
            if !self.eat_op(",") || self.peek_op("]") {
                break;
            }
        }
        Ok(one_or_other(items))
    }

    /// `for targets in iterable [if cond]...` after `head`.
    fn comprehension(&mut self, mut parts: Vec<Expr>) -> Result<Expr, PyError> {
        while self.eat_name("for") {
            loop {
                parts.push(self.unary()?);
                if !self.eat_op(",") {
                    break;
                }
            }
            if !self.eat_name("in") {
                return err(self.line(), "'in' expected in a comprehension");
            }
            parts.push(self.or_test()?);
            while self.eat_name("if") {
                parts.push(self.or_test()?);
            }
        }
        Ok(Expr::Other(parts))
    }

    fn atom(&mut self) -> Result<Expr, PyError> {
        let Some(t) = self.peek() else {
            return err(self.line(), "an expression expected");
        };
        let line = t.line;
        match &t.tok {
            Tok::Str(_) | Tok::FStr(_) => {
                let mut text = String::new();
                let mut f = false;
                while let Some(t) = self.peek() {
                    match &t.tok {
                        Tok::Str(s) => text.push_str(s),
                        Tok::FStr(s) => {
                            text.push_str(s);
                            f = true;
                        }
                        _ => break,
                    }
                    self.pos += 1;
                }
                Ok(if f { Expr::FStr(text) } else { Expr::Str(text) })
            }
            Tok::Num(n) => {
                let n = n.clone();
                self.pos += 1;
                Ok(Expr::Num(n))
            }
            Tok::Name(n) => {
                if KEYWORDS.contains(&n.as_str()) {
                    return err(line, format!("unexpected keyword '{n}'"));
                }
                let n = n.clone();
                self.pos += 1;
                Ok(Expr::Name(n))
            }
            Tok::Op("...") => {
                self.pos += 1;
                Ok(Expr::Name("...".to_owned()))
            }
            Tok::Op("(") => {
                self.pos += 1;
                self.display(")").map(|(items, tuple, comp)| {
                    if comp || (!tuple && items.len() == 1) {
                        items.into_iter().next().unwrap_or(Expr::Tuple(Vec::new()))
                    } else {
                        Expr::Tuple(items)
                    }
                })
            }
            Tok::Op("[") => {
                self.pos += 1;
                self.display("]").map(|(items, _, comp)| {
                    if comp {
                        items.into_iter().next().unwrap_or(Expr::List(Vec::new()))
                    } else {
                        Expr::List(items)
                    }
                })
            }
            Tok::Op("{") => {
                self.pos += 1;
                self.brace()
            }
            Tok::Op(other) => err(line, format!("unexpected '{other}'")),
        }
    }

    /// The items of a `(...)` or `[...]` display up to `close` (eaten):
    /// the items, whether a comma was seen, whether it is a comprehension
    /// (then its one item).
    fn display(&mut self, close: &str) -> Result<(Vec<Expr>, bool, bool), PyError> {
        let mut items = Vec::new();
        let mut comma = false;
        while !self.eat_op(close) {
            let e = if self.eat_op("*") {
                Expr::Starred(Box::new(self.arith()?))
            } else {
                self.test()?
            };
            if items.is_empty() && self.peek_name("for") {
                let c = self.comprehension(vec![e])?;
                self.expect_op(close)?;
                return Ok((vec![c], false, true));
            }
            items.push(e);
            if self.eat_op(",") {
                comma = true;
            } else {
                self.expect_op(close)?;
                break;
            }
        }
        Ok((items, comma, false))
    }

    /// A dict or set display (or comprehension), its `{` eaten.
    fn brace(&mut self) -> Result<Expr, PyError> {
        let mut items: Vec<(Option<Expr>, Expr)> = Vec::new();
        let mut set: Vec<Expr> = Vec::new();
        while !self.eat_op("}") {
            if self.eat_op("**") {
                items.push((None, self.arith()?));
            } else {
                let k = if self.eat_op("*") {
                    Expr::Starred(Box::new(self.arith()?))
                } else {
                    self.test()?
                };
                if self.eat_op(":") {
                    let v = self.test()?;
                    if items.is_empty() && set.is_empty() && self.peek_name("for") {
                        let c = self.comprehension(vec![k, v])?;
                        self.expect_op("}")?;
                        return Ok(c);
                    }
                    items.push((Some(k), v));
                } else {
                    if items.is_empty() && set.is_empty() && self.peek_name("for") {
                        let c = self.comprehension(vec![k])?;
                        self.expect_op("}")?;
                        return Ok(c);
                    }
                    set.push(k);
                }
            }
            if !self.eat_op(",") {
                self.expect_op("}")?;
                break;
            }
        }
        if !set.is_empty() {
            if !items.is_empty() {
                return err(self.line(), "a display mixing a dict and a set");
            }
            return Ok(Expr::Other(set));
        }
        Ok(Expr::Dict(items))
    }
}

/// Python's keywords that cannot start an atom.
const KEYWORDS: [&str; 26] = [
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass",
];

fn one_or_other(mut parts: Vec<Expr>) -> Expr {
    if parts.len() == 1 {
        parts.remove(0)
    } else {
        Expr::Other(parts)
    }
}

/// A logical line: its tokens and its indentation.
#[derive(Debug, Clone)]
pub struct Stmt {
    /// Its tokens in the module's.
    pub toks: Range<usize>,
    pub col: u32,
    pub line: u32,
}

/// The tokens of a file and its statements.
pub struct Module {
    pub toks: Vec<Token>,
    pub stmts: Vec<Stmt>,
}

/// A compound statement's body: the tokens after its header's colon on
/// the same line, and the statements indented under it.
#[derive(Debug, Clone)]
pub struct Body {
    pub inline: Range<usize>,
    pub stmts: Range<usize>,
}

impl Module {
    /// Reads `src`.
    ///
    /// # Errors
    ///
    /// See [`tokenize`]; a semicolon between statements is refused too.
    pub fn parse(src: &str) -> Result<Self, PyError> {
        let toks = tokenize(src)?;
        let mut stmts: Vec<Stmt> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            if t.depth == 0 && t.is_op(";") {
                return err(t.line, "a semicolon between statements");
            }
            if t.starts_stmt {
                if let Some(last) = stmts.last_mut() {
                    last.toks.end = i;
                }
                stmts.push(Stmt {
                    toks: i..toks.len(),
                    col: t.col,
                    line: t.line,
                });
            }
        }
        Ok(Self { toks, stmts })
    }

    /// The tokens of statement `i`.
    #[must_use]
    pub fn stmt_toks(&self, i: usize) -> &[Token] {
        &self.toks[self.stmts[i].toks.clone()]
    }

    /// The body of the compound statement `i` (`def`, `class`, `if`...):
    /// the tokens after its header's colon (at the statement's bracket
    /// level) and the statements indented more than it, up to the first
    /// that is not.
    ///
    /// # Errors
    ///
    /// No colon ends the header.
    pub fn body(&self, i: usize) -> Result<Body, PyError> {
        let s = &self.stmts[i];
        let colon = self.toks[s.toks.clone()]
            .iter()
            .position(|t| t.depth == 0 && t.is_op(":"))
            .map(|p| s.toks.start + p);
        let Some(colon) = colon else {
            return err(s.line, "a block without its colon");
        };
        let end = (i + 1..self.stmts.len())
            .find(|&j| self.stmts[j].col <= s.col)
            .unwrap_or(self.stmts.len());
        Ok(Body {
            inline: colon + 1..s.toks.end,
            stmts: i + 1..end,
        })
    }

    /// The statements at the top level (column 0), their indices.
    pub fn top_level(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.stmts.len()).filter(|&i| self.stmts[i].col == 0)
    }

    /// The top-level `def NAME(...)`: its statement index.
    #[must_use]
    pub fn find_def(&self, name: &str) -> Option<usize> {
        self.top_level().find(|&i| {
            let t = self.stmt_toks(i);
            t.len() > 1 && t[0].is_name("def") && t[1].is_name(name)
        })
    }

    /// The parameter names of the `def` statement `i`.
    #[must_use]
    pub fn def_params(&self, i: usize) -> Vec<String> {
        let t = self.stmt_toks(i);
        let mut params = Vec::new();
        // after `def name (`: a name at depth 1 after `(` or `,`
        for (k, tok) in t.iter().enumerate().skip(3) {
            if tok.depth == 0 {
                break;
            }
            let before = |j: usize| t[j].is_op("(") || t[j].is_op(",");
            let after_star = (t[k - 1].is_op("*") || t[k - 1].is_op("**")) && before(k - 2);
            if tok.depth == 1
                && (before(k - 1) || after_star)
                && let Some(n) = tok.name()
            {
                params.push(n.to_owned());
            }
        }
        params
    }

    /// The expression a function returns when its body is one `return`
    /// (`def f(): return {...}` or the same on the next line).
    ///
    /// # Errors
    ///
    /// The expression does not parse.
    pub fn returned(&self, def: usize) -> Result<Option<Expr>, PyError> {
        let body = self.body(def)?;
        let toks = if body.inline.is_empty() {
            if body.stmts.len() != 1 {
                return Ok(None);
            }
            &self.toks[self.stmts[body.stmts.start].toks.clone()]
        } else {
            &self.toks[body.inline]
        };
        match toks.split_first() {
            Some((first, rest)) if first.is_name("return") => parse_expr(rest).map(Some),
            _ => Ok(None),
        }
    }

    /// The tokens of the `def` statement `i` and of its body.
    #[must_use]
    pub fn def_toks(&self, i: usize) -> &[Token] {
        let end = (i + 1..self.stmts.len())
            .find(|&j| self.stmts[j].col == 0)
            .map_or(self.toks.len(), |j| self.stmts[j].toks.start);
        &self.toks[self.stmts[i].toks.start..end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expr(src: &str) -> Expr {
        parse_expr(&tokenize(src).unwrap()).unwrap()
    }

    #[test]
    fn strings_are_decoded_and_joined() {
        assert_eq!(expr(r#"'a\'b' "c\n" r'\d'"#), Expr::Str("a'bc\n\\d".into()));
        assert_eq!(expr("f'x{y}' 'z'"), Expr::FStr("x{y}z".into()));
        assert_eq!(expr("'''a\nb'''"), Expr::Str("a\nb".into()));
        assert_eq!(expr(r"'\x41\u00e9'"), Expr::Str("Aé".into()));
        assert!(tokenize("'abc").is_err());
        assert!(tokenize("'a\nb'").is_err());
        assert!(tokenize(r"'\x4'").is_err());
    }

    #[test]
    fn displays_calls_and_operators_parse() {
        let e = expr(
            "{'a': [1, *b], **c, 'd': f(x, k=y, *z, **w), 'e': (1,), 'g': lambda t: [*t], \
             'h': x if c else y, 'i': {k: v for k, v in d.items() if k}, 'j': a[1:-2], \
             'k': not a and b or c in d, 'l': -x ** 2, 'm': (y for y in z), 'n': {1, 2}}",
        );
        assert_eq!(
            e.get("a"),
            Some(&Expr::List(vec![
                Expr::Num("1".into()),
                Expr::Starred(Box::new(Expr::Name("b".into())))
            ]))
        );
        let Some(Expr::Call(f, args)) = e.get("d") else {
            panic!("{e:?}")
        };
        assert_eq!(**f, Expr::Name("f".into()));
        let names: Vec<Option<&str>> = args.iter().map(|(n, _)| n.as_deref()).collect();
        assert_eq!(names, [None, Some("k"), Some("*"), Some("**")]);
        assert_eq!(e.get("e"), Some(&Expr::Tuple(vec![Expr::Num("1".into())])));
        assert!(matches!(e.get("g"), Some(Expr::Lambda(_))));
        assert!(e.get("zz").is_none());
    }

    #[test]
    fn what_is_not_an_expression_is_refused() {
        for bad in [
            "{'a': }",
            "f(",
            "[1 2]",
            "x = 1",
            "a $ b",
            "def",
            "{'a': 1, 2}",
            "é",
        ] {
            assert!(tokenize(bad).and_then(|t| parse_expr(&t)).is_err(), "{bad}");
        }
        assert!(tokenize(")").is_err());
        assert!(tokenize("(]").is_err());
    }

    #[test]
    fn statements_follow_the_indentation() {
        let m = Module::parse(
            "X: str = 'a'  # c\nclass A:\n    def __init__(self):\n        self.a = f(\n            1)\n\n        self.b = 2\n    def g(self): pass\n\ndef h(p, q=1, *r): return {\n    'k': p,\n}\nY = \\\n  3\n",
        )
        .unwrap();
        let top: Vec<u32> = m.top_level().map(|i| m.stmts[i].line).collect();
        assert_eq!(top, [1, 2, 10, 13]);
        let class = m.top_level().nth(1).unwrap();
        let body = m.body(class).unwrap();
        assert!(body.inline.is_empty());
        let init = body.stmts.start;
        let init_body = m.body(init).unwrap();
        assert_eq!(init_body.stmts.len(), 2);
        assert_eq!(m.stmts[init_body.stmts.start].line, 4);
        let h = m.find_def("h").unwrap();
        assert_eq!(m.def_params(h), ["p", "q", "r"]);
        let r = m.returned(h).unwrap().unwrap();
        assert_eq!(r.get("k"), Some(&Expr::Name("p".into())));
        assert!(Module::parse("a = 1; b = 2").is_err());
    }
}
