//! The shell's state along a `<command>` line, for the placeholders of
//! [`expand_command`](super::expand_command) (new code, SEC-7): which
//! quotes, command substitutions, backquotes and comments the shell is in
//! where a placeholder starts, so that its value is escaped for them.
//!
//! The command line is read as POSIX `sh` (dash, bash, busybox's `ash`)
//! reads it, template text and inserted values alike:
//!
//! * single and double quotes, a backslash escaping the next character
//!   outside single quotes;
//! * `$'...'` (bash and `ash`; dash reads `$` and `'...'`): a value there
//!   leaves it (`''`) and is single-quoted, which both readings agree on;
//!   a backslash in its template text (read differently by the shells)
//!   refuses the later placeholders;
//! * `$( ... )` (a new unquoted context, even inside double quotes),
//!   counting the parentheses it holds; a `case` in it (whose patterns end
//!   with an unmatched `)`) refuses the later placeholders;
//! * backquotes: their body is a new unquoted context read once more
//!   without one backslash layer (`\$`, `` \` ``, `\\`, and `\"` inside
//!   double quotes): a value there gets that layer again; nested
//!   backquotes refuse the later placeholders;
//! * `#` at the start of an unquoted word, to the end of the line: a value
//!   there has its newlines made spaces;
//! * here-documents: no placeholder is expanded after the line holding a
//!   `<<` (their body is read by other rules, line by line).
//!
//! Not covered: a template that evaluates its own text again
//! (`sh -c "..."`, `eval`), which another shell reads.

use super::Quoting;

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
}

/// Here-documents on the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HereDoc {
    #[default]
    None,
    /// A `<<` was read: its body starts at the end of the line.
    Pending,
    /// In (or past) a body.
    Body,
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

/// The shell's state after the text read so far.
#[derive(Debug)]
pub(super) struct ShellLexer {
    /// Never empty: the line's own unquoted context first.
    stack: Vec<Frame>,
    /// A `\` was read outside single quotes: the next character is text.
    escaped: bool,
    /// A `\` was read in a backquote's body: its meaning depends on the
    /// next character.
    layer: bool,
    /// The last character was an unescaped `$` (unquoted or in double
    /// quotes).
    dollar: bool,
    /// Unquoted: the next character starts a word.
    word_start: bool,
    /// Unquoted: the last character was `<`.
    lt: bool,
    /// Unquoted: the current word's first bytes (a `case` keyword).
    word: [u8; 5],
    word_len: usize,
    heredoc: HereDoc,
    /// What makes the later placeholders refused.
    unsupported: Option<&'static str>,
}

impl Default for ShellLexer {
    fn default() -> Self {
        Self {
            stack: vec![Frame::Bare {
                subst: false,
                parens: 0,
            }],
            escaped: false,
            layer: false,
            dollar: false,
            word_start: true,
            lt: false,
            word: [0; 5],
            word_len: 0,
            heredoc: HereDoc::None,
            unsupported: None,
        }
    }
}

impl ShellLexer {
    /// Reads `text`, the next part of the command line.
    pub fn read(&mut self, text: &str) {
        for b in text.bytes() {
            self.byte(b);
        }
    }

    /// How a value is written at this point, or why none can be.
    pub fn placement(&self) -> Result<Placement, &'static str> {
        if self.heredoc == HereDoc::Body {
            return Err("is after a here-document");
        }
        if let Some(why) = self.unsupported {
            return Err(why);
        }
        let backquote = self.backquote().map(|i| match self.stack[i] {
            Frame::Backquote { in_double } => in_double,
            _ => false,
        });
        let pending = if self.escaped || self.layer { "\n" } else { "" };
        let (quoting, prefix, comment) = match self.top() {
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

    /// The innermost backquote's frame.
    fn backquote(&self) -> Option<usize> {
        self.stack
            .iter()
            .rposition(|f| matches!(f, Frame::Backquote { .. }))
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
                    self.escaped = false;
                    self.dollar = false;
                    self.word_start = false;
                    return;
                }
                _ => {}
            }
        }
        self.inner(b);
    }

    fn push_backquote(&mut self, in_double: bool) {
        if self.backquote().is_some() {
            self.unsupported = Some("is after nested backquotes");
        }
        self.push(Frame::Backquote { in_double });
        self.push(Frame::Bare {
            subst: false,
            parens: 0,
        });
        self.word_start = true;
        self.word_len = 0;
    }

    fn end_of_line(&mut self) {
        if self.heredoc == HereDoc::Pending {
            self.heredoc = HereDoc::Body;
        }
    }

    /// The end of an unquoted word: a `case` in a `$( )`.
    fn end_word(&mut self) {
        let subst = self
            .stack
            .iter()
            .any(|f| matches!(f, Frame::Bare { subst: true, .. }));
        if subst && self.word_len == 4 && &self.word[..4] == b"case" {
            self.unsupported = Some("is after a case inside $( )");
        }
        self.word_len = 0;
    }

    fn inner(&mut self, b: u8) {
        match self.top() {
            Frame::Comment => {
                if b == b'\n' {
                    self.pop();
                    self.word_start = true;
                    self.end_of_line();
                }
            }
            Frame::Single => {
                if b == b'\'' {
                    self.pop();
                }
            }
            Frame::AnsiC => match b {
                b'\'' => self.pop(),
                b'\\' => self.unsupported = Some("is after a backslash inside $'...'"),
                _ => {}
            },
            Frame::Double => {
                if self.escaped {
                    self.escaped = false;
                    self.dollar = false;
                    return;
                }
                let dollar = std::mem::replace(&mut self.dollar, b == b'$');
                match b {
                    b'\\' => self.escaped = true,
                    b'"' => self.pop(),
                    b'`' => self.push_backquote(true),
                    b'(' if dollar => {
                        self.push(Frame::Bare {
                            subst: true,
                            parens: 0,
                        });
                        self.word_start = true;
                        self.word_len = 0;
                    }
                    _ => {}
                }
            }
            // (never on top: a Bare frame sits above it)
            Frame::Backquote { .. } => {}
            Frame::Bare { .. } if self.escaped => {
                self.escaped = false;
                self.dollar = false;
                self.lt = false;
                self.word_start = false;
                self.push_word(b);
            }
            Frame::Bare { subst, .. } => {
                let dollar = std::mem::replace(&mut self.dollar, false);
                let lt = std::mem::replace(&mut self.lt, false);
                let separator = matches!(
                    b,
                    b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')'
                );
                if separator {
                    self.end_word();
                }
                match b {
                    b'\\' => {
                        self.escaped = true;
                        self.word_start = false;
                    }
                    b'\'' => {
                        self.push(if dollar { Frame::AnsiC } else { Frame::Single });
                        self.word_start = false;
                    }
                    b'"' => {
                        self.push(Frame::Double);
                        self.word_start = false;
                    }
                    b'`' => self.push_backquote(false),
                    b'(' => {
                        if dollar {
                            self.push(Frame::Bare {
                                subst: true,
                                parens: 0,
                            });
                        } else if let Some(Frame::Bare {
                            subst: true,
                            parens,
                        }) = self.stack.last_mut()
                        {
                            *parens += 1;
                        }
                        self.word_start = true;
                    }
                    b')' => {
                        if subst {
                            match self.stack.last_mut() {
                                Some(Frame::Bare { parens, .. }) if *parens > 0 => *parens -= 1,
                                _ => self.pop(),
                            }
                        }
                        self.word_start = true;
                    }
                    b'#' if self.word_start => self.push(Frame::Comment),
                    b'<' => {
                        if lt && self.heredoc == HereDoc::None {
                            self.heredoc = HereDoc::Pending;
                        }
                        self.lt = true;
                        self.word_start = true;
                    }
                    b'\n' => {
                        self.word_start = true;
                        self.end_of_line();
                    }
                    _ if separator => self.word_start = true,
                    b'$' => {
                        self.dollar = true;
                        self.word_start = false;
                        self.push_word(b);
                    }
                    _ => {
                        self.word_start = false;
                        self.push_word(b);
                    }
                }
            }
        }
    }

    fn push_word(&mut self, b: u8) {
        if self.word_len < self.word.len() {
            self.word[self.word_len] = b;
        }
        self.word_len = self.word_len.saturating_add(1);
    }
}
