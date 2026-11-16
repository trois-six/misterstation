//! The shell's state along a `<command>` line, for the placeholders of
//! [`expand_command`](super::expand_command) (new code, SEC-7): which
//! quotes, command substitutions, backquotes and comments the shell is in
//! where a placeholder starts, so that its value is escaped for them.
//!
//! Fail closed: the line is read as POSIX `sh` (dash, bash, busybox's
//! `ash`) reads it, template text and inserted values alike, and a value
//! is written only in the contexts modeled exactly:
//!
//! * unquoted words, single and double quotes, a backslash escaping the
//!   next character outside single quotes, and a backslash-newline removed
//!   (a line continuation) outside single quotes and comments, as the
//!   shells do before reading the line;
//! * `$'...'` (bash and `ash`; dash reads `$` and `'...'`): a value there
//!   leaves it (`''`) and is single-quoted, which both readings agree on;
//! * `$( ... )` (a new unquoted context, even inside double quotes),
//!   counting the parentheses it holds;
//! * backquotes: their body is a new unquoted context read once more
//!   without one backslash layer (`\$`, `` \` ``, `\\`, and `\"` inside
//!   double quotes): a value there gets that layer again;
//! * `#` at the start of an unquoted word, to the end of the line: a value
//!   there has its newlines made spaces;
//! * `${name}`, `${name:-word}`... holding no quote, backslash, `$`,
//!   backquote or brace, with no value inside;
//! * `$$` (the PID).
//!
//! Anything else before a placeholder refuses it, and the whole command
//! ([`Refusal`]): here-documents, arithmetic, the commands evaluating
//! their arguments (`let`, `read`, `eval`, `trap`...), array subscripts,
//! other `${...}`, `$"..."`, `$$(`, nested backquotes, a `case` in a
//! `$( )`, a backslash in a `$'...'`.
//!
//! Not covered: a template running its own text through another shell
//! (`sh -c "..."`, `su -c`, `ssh`), which reads it again.

use super::Quoting;

/// Why a placeholder cannot be written: what the line holds before it.
/// The whole command is refused (an error logged, the game not launched).
pub(super) type Refusal = &'static str;

/// A context the shell has opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// Unquoted text: the line, a backquote's body, or the body of a
    /// `$( )` (`subst`), closed by the `)` matching it (`parens`: the
    /// other `(` it holds).
    Bare {
        subst: bool,
        parens: u32,
    },
    Single,
    Double,
    /// `$'...'`.
    AnsiC,
    /// `` `...` ``, inside double quotes or not (a Bare frame for its body
    /// sits above it).
    Backquote {
        in_double: bool,
    },
    /// `#` to the end of the line.
    Comment,
    /// `${...}` (`braces`: the other `{` it holds; `fresh`: nothing read
    /// in it yet).
    Param {
        braces: u32,
        fresh: bool,
    },
}

/// How a value is written where a placeholder starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placement {
    /// The quoting the value is escaped for.
    pub quoting: Quoting,
    /// Written before the value: a newline after a pending backslash (a
    /// line continuation, both removed), `''` leaving `$'...'`.
    prefix: &'static str,
    /// In a comment: the value's newlines become spaces.
    comment: bool,
    /// Inside a backquote (inside double quotes or not): one backslash
    /// layer added.
    backquote: Option<bool>,
}

impl Placement {
    /// `value` (escaped for [`quoting`](Self::quoting)) as written into the
    /// command line.
    pub fn write(&self, value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 8);
        out.push_str(self.prefix);
        for c in value.chars() {
            let c = if self.comment && c == '\n' { ' ' } else { c };
            if let Some(in_double) = self.backquote
                && (matches!(c, '\\' | '`' | '$') || (in_double && c == '"'))
            {
                out.push('\\');
            }
            out.push(c);
        }
        out
    }
}

/// The unquoted reading state a backslash-newline gives back (a line
/// continuation is removed before the line is read).
#[derive(Debug, Clone, Copy)]
struct Word {
    /// The last character was an unescaped `$`.
    dollar: bool,
    /// The last two characters were `$$` (the PID).
    ddollar: bool,
    /// The last character was an unescaped `<`.
    lt: bool,
    /// The last unescaped character (`((`, `[[`).
    last: u8,
    /// The next character starts a word.
    word_start: bool,
    /// The current word's first bytes.
    bytes: [u8; 12],
    len: usize,
    /// A byte of an inserted value is in the word (not a keyword of the
    /// template's).
    has_value: bool,
    /// The command has a `printf`, `test`, `[` or `wait` word (a `-v` or
    /// `-p` after it names a variable, whose subscript bash evaluates).
    name_flag: bool,
    /// The word holds a `[` of the template (an array assignment): the
    /// depth of its context.
    bracket: Option<usize>,
}

impl Word {
    fn push(&mut self, b: u8) {
        if self.len < self.bytes.len() {
            self.bytes[self.len] = b;
        }
        self.len = self.len.saturating_add(1);
    }

    fn is(&self, word: &[u8]) -> bool {
        self.len == word.len() && &self.bytes[..word.len().min(12)] == word
    }
}

/// The shell's state after the text read so far.
#[derive(Debug)]
pub(super) struct ShellLexer {
    /// Never empty: the line's own unquoted context first.
    stack: Vec<Frame>,
    /// A `\` was read outside single quotes: the next character is text,
    /// or, a newline, nothing (the state before the `\` comes back).
    escaped: Option<Word>,
    /// A `\` was read in a backquote's body: its meaning depends on the
    /// next character.
    layer: bool,
    w: Word,
    /// What refuses the later placeholders.
    refusal: Option<Refusal>,
    /// The text read is an inserted value's ([`read_value`](Self::read_value)).
    value: bool,
}

impl Default for ShellLexer {
    fn default() -> Self {
        Self {
            stack: vec![Frame::Bare {
                subst: false,
                parens: 0,
            }],
            escaped: None,
            layer: false,
            w: Word {
                dollar: false,
                ddollar: false,
                lt: false,
                last: 0,
                word_start: true,
                bytes: [0; 12],
                len: 0,
                has_value: false,
                name_flag: false,
                bracket: None,
            },
            refusal: None,
            value: false,
        }
    }
}

/// The commands that evaluate an argument: as an arithmetic expression or
/// a variable name (bash expands the array subscripts it holds: `let`,
/// `declare`..., `read`, `unset`...), or as a command line again (`eval`,
/// `trap`, `alias`).
const EVALUATING_COMMANDS: &[&[u8]] = &[
    b"let",
    b"declare",
    b"typeset",
    b"local",
    b"readonly",
    b"read",
    b"unset",
    b"mapfile",
    b"readarray",
    b"getopts",
    b"eval",
    b"trap",
    b"alias",
];

impl ShellLexer {
    /// Reads `text`, the next part of the command line.
    pub fn read(&mut self, text: &str) {
        for b in text.bytes() {
            self.byte(b);
        }
    }

    /// Reads `text`, a value inserted (escaped): its words are not the
    /// template's keywords (a game named `local`).
    pub fn read_value(&mut self, text: &str) {
        self.value = true;
        self.read(text);
        self.value = false;
    }

    fn push_word(&mut self, b: u8) {
        self.w.push(b);
        self.w.has_value |= self.value;
    }

    /// How a value is written at this point, or why none can be.
    pub fn placement(&self) -> Result<Placement, Refusal> {
        if let Some(why) = self.refusal {
            return Err(why);
        }
        if self.w.bracket.is_some() {
            return Err("is inside a name[subscript] (an array element)");
        }
        let backquote = self.backquote().map(|i| match self.stack[i] {
            Frame::Backquote { in_double } => in_double,
            _ => false,
        });
        let pending = if self.escaped.is_some() || self.layer {
            "\n"
        } else {
            ""
        };
        let (quoting, prefix, comment) = match self.top() {
            Frame::Param { .. } => return Err("is inside a ${...} expansion"),
            Frame::Single => (Quoting::Single, pending, false),
            Frame::Double => (Quoting::Double, pending, false),
            Frame::AnsiC => (Quoting::Single, "''", false),
            Frame::Comment => (Quoting::Bare, pending, true),
            Frame::Bare { .. } | Frame::Backquote { .. } => (Quoting::Bare, pending, false),
        };
        Ok(Placement {
            quoting,
            prefix,
            comment,
            backquote,
        })
    }

    fn top(&self) -> Frame {
        self.stack[self.stack.len() - 1]
    }

    fn push(&mut self, frame: Frame) {
        self.stack.push(frame);
    }

    fn pop(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }

    fn refuse(&mut self, why: Refusal) {
        self.refusal.get_or_insert(why);
    }

    /// The innermost backquote's frame.
    fn backquote(&self) -> Option<usize> {
        self.stack
            .iter()
            .rposition(|f| matches!(f, Frame::Backquote { .. }))
    }

    fn in_subst(&self) -> bool {
        self.stack
            .iter()
            .any(|f| matches!(f, Frame::Bare { subst: true, .. }))
    }

    fn byte(&mut self, b: u8) {
        if let Some(i) = self.backquote() {
            let in_double = matches!(self.stack[i], Frame::Backquote { in_double: true });
            if self.layer {
                self.layer = false;
                if matches!(b, b'$' | b'`' | b'\\') || (in_double && b == b'"') {
                    self.inner(b);
                } else {
                    self.inner(b'\\');
                    self.inner(b);
                }
                return;
            }
            match b {
                b'\\' => {
                    self.layer = true;
                    return;
                }
                b'`' => {
                    // the end of the body, whatever it holds
                    self.stack.truncate(i);
                    self.escaped = None;
                    self.w.dollar = false;
                    self.w.word_start = false;
                    self.w.last = b;
                    return;
                }
                _ => {}
            }
        }
        self.inner(b);
    }

    /// A new unquoted context (a backquote's or a `$( )`'s body).
    fn new_command(&mut self) {
        self.w.word_start = true;
        self.w.len = 0;
        self.w.has_value = false;
        self.w.name_flag = false;
    }

    fn push_backquote(&mut self, in_double: bool) {
        if self.backquote().is_some() {
            self.refuse("is after nested backquotes");
        }
        self.push(Frame::Backquote { in_double });
        self.push(Frame::Bare {
            subst: false,
            parens: 0,
        });
        self.new_command();
    }

    /// `$(`, or `$((` (arithmetic).
    fn push_subst(&mut self) {
        self.push(Frame::Bare {
            subst: true,
            parens: 0,
        });
        self.new_command();
        self.w.last = b'(';
    }

    /// The end of an unquoted word: the keywords the lexer cannot follow,
    /// wherever they are (fail closed: a command position is not followed
    /// through assignments, `command`, `sudo`...).
    fn end_word(&mut self) {
        // (the word holding a `[` ends only in its own context, not in
        // a `$( )` inside it)
        if self.w.bracket == Some(self.stack.len()) {
            self.w.bracket = None;
        }
        if self.w.len == 0 || self.w.has_value {
            self.w.len = 0;
            self.w.has_value = false;
            return;
        }
        if EVALUATING_COMMANDS.iter().any(|k| self.w.is(k)) {
            self.refuse(
                "is after a command evaluating its arguments \
                 (let, declare, read, unset, eval, trap...)",
            );
        }
        if self.w.name_flag && (self.w.is(b"-v") || self.w.is(b"-p")) {
            self.refuse("is after printf -v, test -v or wait -p");
        }
        if [&b"printf"[..], b"test", b"[", b"wait"]
            .iter()
            .any(|k| self.w.is(k))
        {
            self.w.name_flag = true;
        }
        if self.w.is(b"case") && self.in_subst() {
            self.refuse("is after a case inside $( )");
        }
        self.w.len = 0;
        self.w.has_value = false;
    }

    fn inner(&mut self, b: u8) {
        match self.top() {
            Frame::Comment => {
                if b == b'\n' {
                    self.pop();
                    self.new_command();
                }
            }
            // (a quoted part of a word is part of it: `'l'et`)
            Frame::Single => {
                if b == b'\'' {
                    self.pop();
                } else {
                    self.push_word(b);
                }
            }
            Frame::AnsiC => match b {
                b'\'' => self.pop(),
                b'\\' => self.refuse("is after a backslash inside $'...'"),
                _ => self.push_word(b),
            },
            Frame::Param { braces, fresh } => {
                self.set_param(braces, false);
                match b {
                    // bash's `${ cmd; }` and `${| cmd; }`
                    b' ' | b'\t' | b'\n' | b'|' if fresh => {
                        self.refuse("is after a ${ command; } substitution");
                    }
                    b'}' if braces == 0 => {
                        self.pop();
                        self.w.dollar = false;
                    }
                    b'}' => self.set_param(braces - 1, false),
                    b'{' | b'\'' | b'"' | b'`' | b'\\' | b'$' => {
                        self.refuse("is after a ${...} holding quotes, expansions or braces");
                        if b == b'{' {
                            self.set_param(braces + 1, false);
                        }
                    }
                    _ => {}
                }
            }
            Frame::Double => self.double(b),
            // (never on top: a Bare frame sits above it)
            Frame::Backquote { .. } => {}
            Frame::Bare { subst, .. } => self.bare(b, subst),
        }
    }

    fn set_param(&mut self, n: u32, first: bool) {
        if let Some(Frame::Param { braces, fresh }) = self.stack.last_mut() {
            *braces = n;
            *fresh = first;
        }
    }

    /// After `$$` (`ddollar`): dash and busybox read the PID and `b`, but
    /// bash, finding the end of a word, reads `$(`, `${` or `$[` there.
    fn after_pid(&mut self, b: u8, ddollar: bool) {
        if ddollar && matches!(b, b'(' | b'{' | b'[') {
            self.refuse("is after $$( or $${, read differently by bash");
        }
    }

    /// After a `$` (`dollar`): the expansions it starts; whether `b` was
    /// one.
    fn expansion(&mut self, b: u8, dollar: bool) -> bool {
        if !dollar {
            return false;
        }
        match b {
            b'(' => self.push_subst(),
            b'{' => {
                self.push(Frame::Param {
                    braces: 0,
                    fresh: true,
                });
                self.w.last = b;
            }
            b'[' => self.refuse("is after a $[ ] arithmetic expansion"),
            _ => return false,
        }
        true
    }

    fn double(&mut self, b: u8) {
        if let Some(saved) = self.escaped.take() {
            if b == b'\n' {
                // a line continuation: removed
                self.w = saved;
            } else {
                self.w.dollar = false;
                self.push_word(b);
            }
            return;
        }
        let saved = self.w;
        let dollar = std::mem::replace(&mut self.w.dollar, false);
        let ddollar = std::mem::replace(&mut self.w.ddollar, false);
        self.after_pid(b, ddollar);
        if self.expansion(b, dollar) {
            return;
        }
        match b {
            b'\\' => self.escaped = Some(saved),
            b'"' => self.pop(),
            b'`' => self.push_backquote(true),
            // (`$$` is a parameter: the second `$` starts nothing)
            b'$' => {
                self.w.dollar = !dollar;
                self.w.ddollar = dollar;
            }
            _ => self.push_word(b),
        }
    }

    fn bare(&mut self, b: u8, subst: bool) {
        if let Some(saved) = self.escaped.take() {
            if b == b'\n' {
                // a line continuation: removed
                self.w = saved;
            } else {
                self.w.dollar = false;
                self.w.lt = false;
                self.w.last = 0;
                self.w.word_start = false;
                self.push_word(b);
            }
            return;
        }
        let saved = self.w;
        let dollar = std::mem::replace(&mut self.w.dollar, false);
        let ddollar = std::mem::replace(&mut self.w.ddollar, false);
        self.after_pid(b, ddollar);
        let lt = std::mem::replace(&mut self.w.lt, false);
        let last = std::mem::replace(&mut self.w.last, b);
        let separator = matches!(
            b,
            b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')'
        );
        // (a `$(` continues the word: a subscript holding it stays one)
        if separator && !(dollar && b == b'(') {
            self.end_word();
        }
        if self.expansion(b, dollar) {
            return;
        }
        match b {
            b'\\' => {
                self.escaped = Some(saved);
                self.w.word_start = false;
            }
            b'\'' => {
                self.push(if dollar { Frame::AnsiC } else { Frame::Single });
                self.w.word_start = false;
            }
            b'"' => {
                if dollar {
                    self.refuse("is after a $\"...\" string");
                }
                self.push(Frame::Double);
                self.w.word_start = false;
            }
            b'`' => self.push_backquote(false),
            b'(' => {
                if last == b'(' {
                    self.refuse("is after an arithmetic (( )) or $(( ))");
                }
                if subst && let Some(Frame::Bare { parens, .. }) = self.stack.last_mut() {
                    *parens += 1;
                }
                self.new_command();
            }
            b')' => {
                if subst {
                    match self.stack.last_mut() {
                        Some(Frame::Bare { parens, .. }) if *parens > 0 => *parens -= 1,
                        _ => self.pop(),
                    }
                }
                self.w.word_start = true;
            }
            b'#' if self.w.word_start => self.push(Frame::Comment),
            b'<' => {
                if lt {
                    self.refuse("is after a here-document");
                }
                self.w.lt = true;
                self.w.word_start = true;
            }
            b'[' if last == b'[' => self.refuse("is after a [[ ]] test"),
            // `name[subscript]=` (bash evaluates the subscript)
            b'[' if self.w.len > 0 && !self.value => {
                self.w.bracket = Some(self.stack.len());
                self.push_word(b);
            }
            b'=' if self.w.bracket.is_some() => {
                self.refuse("is after an array assignment");
                self.push_word(b);
            }
            b'\n' | b';' | b'&' | b'|' => self.new_command(),
            _ if separator => self.w.word_start = true,
            b'$' => {
                // (`$$` is a parameter: the second `$` starts nothing)
                self.w.dollar = !dollar;
                self.w.ddollar = dollar;
                self.w.word_start = false;
                self.push_word(b);
            }
            _ => {
                self.w.word_start = false;
                self.push_word(b);
            }
        }
    }
}
