//! The accepted grammar of a `<command>` holding placeholders (new code,
//! SEC-7): which quotes the shell is in where a placeholder starts, so that
//! its value is escaped for them, and whether the command stays within a
//! grammar small enough to be read the same way by every POSIX `sh`
//! (dash, bash, busybox's `ash`).
//!
//! Four review rounds found a shell construct the lexer did not model in
//! each; the grammar is now shrunk instead of the model grown. A command
//! holding a placeholder is read whole (every line, before and after the
//! placeholders) and refused when its text has anything but:
//!
//! * unquoted words of plain characters (letters, digits, non-ASCII and
//!   `_ - . / : , + = @ % ~ ^`), separated by spaces or tabs;
//! * `'...'` (anything but `'` inside);
//! * `"..."` holding no `` ` `` and no `\` but in `\"`, `\\`, `\$` and
//!   `` \` ``;
//! * plain parameter references `$NAME` and `${NAME}` (letters, digits,
//!   `_`), unquoted or inside `"..."`;
//! * the operators `;`, `&`, `&&`, `||`, `|` and newlines;
//! * the redirections `<`, `>`, `>>`, `<>`, `>&N` and `N>&M`;
//! * `#` comments at the start of a word (to the end of the line).
//!
//! A placeholder stands as (part of) an unquoted word, or inside `'...'`
//! or `"..."`; never right after a `$`, `$NAME` or a `\`, never in a
//! comment. The words of the commands evaluating their arguments (`let`,
//! `read`, `eval`, `trap`...) are refused anywhere, a command name built
//! from a `$` expansion too, and a placeholder in a `test` command or in
//! the options of `printf` or `wait`.
//!
//! The inserted values are read too (their own quotes and backslashes,
//! as escaped for their context), so that the state after them is the
//! shell's.

use super::Quoting;

/// Why a command is refused: what its template holds.
pub(super) type Refusal = &'static str;

/// Where the reading is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Bare,
    Single,
    Double,
    /// `#` to the end of the line.
    Comment,
}

/// A `$` being read (template text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dollar {
    None,
    /// `$`: a name or `{` must follow.
    After,
    /// `$NAME`: more name characters may follow.
    Name,
    /// `${`: a name must follow.
    Brace,
    /// `${NAME`: more name characters, then `}`.
    BraceName,
}

/// The words of the commands that evaluate an argument: as an arithmetic
/// expression or a variable name (bash expands the array subscripts in
/// it), or as a command line again.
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
    b"compgen",
    b"complete",
    b"bind",
    b"fc",
    b"shopt",
    b"source",
    b".",
];

/// The words after which the next word is still the command's name.
const PREFIX_WORDS: &[&[u8]] = &[
    b"command", b"builtin", b"exec", b"nohup", b"sudo", b"env", b"nice", b"time",
];

/// How a command word restricts the placeholders after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restricted {
    No,
    /// `printf`, `wait`: options (`-v`, `-p` name a variable) until the
    /// first word not starting with `-`.
    Options,
    /// `test`: any argument may be an operator.
    Whole,
}

/// The reading of a command line.
#[derive(Debug, Clone)]
pub(super) struct ShellLexer {
    state: State,
    /// The text read is an inserted value's.
    value: bool,
    /// A `\` was read (in a value, or refused in the template): the next
    /// character is text.
    escaped: bool,
    dollar: Dollar,
    /// The last template character outside quotes (operator sequences).
    prev: u8,
    /// The next character starts a word.
    word_start: bool,
    /// The current word: its first bytes (quotes left out).
    word: [u8; 12],
    word_len: usize,
    /// The word holds a value's bytes, or a `$` expansion.
    word_value: bool,
    word_dollar: bool,
    /// The next word is the command's name (assignments and prefix words
    /// before it).
    command_pos: bool,
    /// The next word is a redirection's target.
    target: bool,
    restricted: Restricted,
    /// A placeholder was expanded.
    expanded: bool,
    refusal: Option<Refusal>,
}

impl Default for ShellLexer {
    fn default() -> Self {
        Self {
            state: State::Bare,
            value: false,
            escaped: false,
            dollar: Dollar::None,
            prev: b'\n',
            word_start: true,
            word: [0; 12],
            word_len: 0,
            word_value: false,
            word_dollar: false,
            command_pos: true,
            target: false,
            restricted: Restricted::No,
            expanded: false,
            refusal: None,
        }
    }
}

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// A character of an unquoted word of the accepted grammar (`[ ] * ?`:
/// glob patterns, which never run anything).
fn is_plain(b: u8) -> bool {
    is_name(b) || b >= 0x80 || b"-./:,+=@%~^[]*?".contains(&b)
}

impl ShellLexer {
    /// Reads `text`, the next part of the template.
    pub fn read(&mut self, text: &str) {
        for b in text.bytes() {
            self.byte(b);
        }
    }

    /// Reads `text`, an inserted value (escaped for its context): its
    /// quotes and backslashes are followed, its words are not the
    /// template's.
    pub fn read_value(&mut self, text: &str) {
        self.value = true;
        for b in text.bytes() {
            self.value_byte(b);
        }
        self.value = false;
    }

    /// A placeholder starts here: the quoting its value is escaped for
    /// (the command is refused, at its end, when no value may stand here).
    pub fn placeholder(&mut self) -> Quoting {
        self.expanded = true;
        if self.dollar != Dollar::None {
            self.refuse("a placeholder right after a $");
        }
        if self.escaped {
            self.refuse("a placeholder right after a \\");
        }
        match self.restricted {
            Restricted::No => {}
            Restricted::Options => self.refuse("a placeholder in the options of printf or wait"),
            Restricted::Whole => self.refuse("a placeholder in a test command"),
        }
        // (a word holding a value is not one of the template's keywords)
        self.word_value = true;
        match self.state {
            State::Bare => {
                self.word_start = false;
                Quoting::Bare
            }
            State::Single => Quoting::Single,
            State::Double => Quoting::Double,
            State::Comment => {
                self.refuse("a placeholder in a comment");
                Quoting::Bare
            }
        }
    }

    /// The end of the command line: why it is refused, if it holds a
    /// placeholder.
    pub fn finish(&mut self) -> Result<(), Refusal> {
        if matches!(
            self.dollar,
            Dollar::After | Dollar::Brace | Dollar::BraceName
        ) {
            self.refuse("an unfinished $ expansion");
        }
        if self.escaped {
            self.refuse("a \\ at the end");
        }
        match self.state {
            State::Single | State::Double => self.refuse("an unterminated quote"),
            State::Bare => self.end_word(),
            State::Comment => {}
        }
        match self.refusal {
            Some(why) if self.expanded => Err(why),
            _ => Ok(()),
        }
    }

    fn refuse(&mut self, why: Refusal) {
        self.refusal.get_or_insert(why);
    }

    fn push_word(&mut self, b: u8) {
        if self.word_len < self.word.len() {
            self.word[self.word_len] = b;
        }
        self.word_len = self.word_len.saturating_add(1);
        self.word_value |= self.value;
    }

    fn word_is(&self, word: &[u8]) -> bool {
        self.word_len == word.len() && self.word[..word.len().min(12)] == *word
    }

    /// The end of an unquoted word.
    fn end_word(&mut self) {
        self.check_word();
        self.word_len = 0;
        self.word_value = false;
        self.word_dollar = false;
        self.word_start = true;
    }

    /// The checks of the word ending.
    fn check_word(&mut self) {
        let len = self.word_len;
        let (value, dollar) = (self.word_value, self.word_dollar);
        if len == 0 && !value && !dollar {
            return;
        }
        if self.target {
            self.target = false;
            return;
        }
        if !value && EVALUATING_COMMANDS.iter().any(|k| self.word_is(k)) {
            self.refuse("a command evaluating its arguments (let, read, eval, trap...)");
        }
        let first = self.word[0];
        let option_vp = !value
            && len > 0
            && first == b'-'
            && self.word[..len.min(12)]
                .iter()
                .any(|&b| b == b'v' || b == b'p');
        // (a value may reach them through a variable: `n=%X%; test -v "$n"`)
        match self.restricted {
            Restricted::Options if dollar => {
                self.refuse("a $ expansion in the options of printf or wait");
            }
            Restricted::Options if option_vp => self.refuse("printf -v or wait -p"),
            Restricted::Options if !value && len > 0 && first == b'-' => {}
            Restricted::Options => self.restricted = Restricted::No,
            Restricted::Whole if dollar => self.refuse("a $ expansion in a test command"),
            Restricted::Whole if option_vp => self.refuse("test -v"),
            _ => {}
        }
        if !value && self.word_is(b"[[") {
            self.refuse("a [[ ]] test");
        }
        if self.command_pos {
            let assignment = len > 0 && (first.is_ascii_alphabetic() || first == b'_');
            let name_end = self.word[..len.min(12)]
                .iter()
                .position(|&b| !is_name(b))
                .unwrap_or(len.min(12));
            if assignment && self.word.get(name_end) == Some(&b'[') {
                // `name[subscript]=`: bash evaluates the subscript
                self.refuse("an array element assignment");
            }
            if assignment && self.word.get(name_end) == Some(&b'=') {
                return;
            }
            if dollar {
                self.refuse("a command name built from a $ expansion");
            }
            if !value && PREFIX_WORDS.iter().any(|k| self.word_is(k)) {
                return;
            }
            self.command_pos = false;
            if !value {
                if self.word_is(b"printf") || self.word_is(b"wait") {
                    self.restricted = Restricted::Options;
                } else if self.word_is(b"test") || self.word_is(b"[") {
                    self.restricted = Restricted::Whole;
                }
            }
        }
    }

    /// The end of a command (`;`, `&`, `|`, a newline...).
    fn end_command(&mut self) {
        self.end_word();
        self.command_pos = true;
        self.target = false;
        self.restricted = Restricted::No;
    }

    /// A `$` expansion of the template, at `b`; whether `b` was taken.
    fn dollar_byte(&mut self, b: u8) -> bool {
        match self.dollar {
            Dollar::None => {
                if b == b'$' {
                    self.dollar = Dollar::After;
                    self.word_dollar = true;
                    return true;
                }
                false
            }
            Dollar::After => {
                self.dollar = match b {
                    b'{' => Dollar::Brace,
                    _ if is_name(b) => Dollar::Name,
                    _ => {
                        self.refuse("a $ not followed by a name ($( ), $$, $', ${...}...)");
                        Dollar::None
                    }
                };
                true
            }
            Dollar::Name => {
                if is_name(b) {
                    return true;
                }
                self.dollar = Dollar::None;
                false
            }
            Dollar::Brace => {
                if is_name(b) {
                    self.dollar = Dollar::BraceName;
                } else {
                    self.refuse("a ${...} not holding a plain name");
                    self.dollar = Dollar::None;
                }
                true
            }
            Dollar::BraceName => {
                if b == b'}' {
                    self.dollar = Dollar::None;
                } else if !is_name(b) {
                    self.refuse("a ${...} with an operator (${X:-...}, ${#X}...)");
                    self.dollar = Dollar::None;
                }
                true
            }
        }
    }

    fn byte(&mut self, b: u8) {
        if self.escaped {
            self.escaped = false;
            match self.state {
                State::Double if !matches!(b, b'"' | b'\\' | b'$' | b'`') => {
                    self.refuse("a \\ in double quotes not before \", \\, $ or `");
                }
                State::Bare | State::Double => {
                    self.push_word(b);
                    self.word_start = false;
                }
                State::Single | State::Comment => {}
            }
            return;
        }
        match self.state {
            State::Comment => {
                if b == b'\n' {
                    self.state = State::Bare;
                    self.prev = b'\n';
                    self.end_command();
                }
            }
            State::Single => {
                if b == b'\'' {
                    self.state = State::Bare;
                } else {
                    self.push_word(b);
                }
            }
            State::Double => {
                if self.dollar_byte(b) {
                    return;
                }
                match b {
                    b'"' => self.state = State::Bare,
                    b'\\' => self.escaped = true,
                    b'`' => self.refuse("a backquote"),
                    _ => self.push_word(b),
                }
            }
            State::Bare => self.bare(b),
        }
    }

    fn bare(&mut self, b: u8) {
        if self.dollar_byte(b) {
            self.prev = b'$';
            self.word_start = false;
            return;
        }
        let prev = std::mem::replace(&mut self.prev, b);
        match b {
            b'\'' => {
                self.state = State::Single;
                self.word_start = false;
            }
            b'"' => {
                self.state = State::Double;
                self.word_start = false;
            }
            b' ' | b'\t' => self.end_word(),
            b'\n' => self.end_command(),
            b';' => {
                if prev == b';' {
                    self.refuse(";;");
                }
                self.end_command();
            }
            b'&' => {
                if matches!(prev, b'>' | b'<') {
                    // `>&2`, `2>&1`: a duplication, its target next
                    self.target = true;
                } else if prev == b'|' {
                    self.refuse("|&");
                } else {
                    self.end_command();
                }
            }
            b'|' => {
                if prev == b'>' {
                    self.refuse(">|");
                }
                self.end_command();
            }
            b'<' | b'>' => {
                if b == b'<' && prev == b'<' {
                    self.refuse("a here-document (<<)");
                }
                if b == b'>' && prev == b'&' && !self.target {
                    self.refuse("&>");
                }
                if b == b'<' && prev == b'>' {
                    self.refuse("><");
                }
                // (`2>`: the digit is the descriptor)
                let descriptor = self.word_len > 0
                    && !self.word_value
                    && self.word[..self.word_len.min(12)]
                        .iter()
                        .all(u8::is_ascii_digit);
                if descriptor {
                    self.word_len = 0;
                    self.word_start = true;
                } else if !matches!(prev, b'<' | b'>') {
                    self.end_word();
                }
                self.target = true;
            }
            b'#' if self.word_start => self.state = State::Comment,
            b'\\' => {
                self.refuse("a \\ outside double quotes");
                self.escaped = true;
            }
            _ if is_plain(b) => {
                self.word_start = false;
                self.push_word(b);
            }
            _ => self.refuse("a character outside the accepted grammar"),
        }
    }

    fn value_byte(&mut self, b: u8) {
        if self.escaped {
            self.escaped = false;
            if self.state == State::Bare {
                self.push_word(b);
            }
            return;
        }
        match self.state {
            // (no placeholder stands in a comment: refused)
            State::Comment => {}
            State::Single => {
                if b == b'\'' {
                    self.state = State::Bare;
                }
            }
            State::Double => match b {
                b'\\' => self.escaped = true,
                b'"' => self.state = State::Bare,
                _ => {}
            },
            State::Bare => match b {
                b'\\' => self.escaped = true,
                b'\'' => self.state = State::Single,
                b'"' => self.state = State::Double,
                b' ' | b'\t' | b'\n' => self.end_word(),
                _ => self.push_word(b),
            },
        }
    }
}
