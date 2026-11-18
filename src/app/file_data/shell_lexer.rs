//! The accepted grammar of a `<command>` holding placeholders (new code,
//! SEC-7): which quotes the shell is in where a placeholder starts, so that
//! its value is escaped for them, and whether the command stays within a
//! grammar small enough to be read the same way by every POSIX `sh`
//! (dash, bash, busybox's `ash`).
//!
//! Review rounds found a shell construct the lexer did not model in each;
//! the grammar is shrunk instead of the model grown. A command holding a
//! placeholder is read whole (every line, before and after the
//! placeholders) and refused when its text has anything but:
//!
//! * unquoted words of plain characters (letters, digits, non-ASCII and
//!   `_ - . / : , + = @ % ~ ^ [ ] * ?`), separated by spaces or tabs;
//! * `'...'` (anything but `'` inside);
//! * `"..."` holding no `` ` `` and no `\` but in `\"`, `\\`, `\$` and
//!   `` \` ``;
//! * plain parameter references `$NAME` and `${NAME}` (letters, digits,
//!   `_`), unquoted or inside `"..."`, not starting a word;
//! * the operators `;`, `&`, `&&`, `||`, `|` and newlines;
//! * the redirections `<`, `>`, `>>`, `<>`, `>&N` and `N>&M`.
//!
//! No comment. A placeholder stands as (part of) an unquoted word, or
//! inside `'...'` or `"..."`; never right after a `$`, `$NAME` or a `\`.
//! Refused too, wherever they are: the words of the commands evaluating
//! their arguments (`let`, `eval`, `trap`...; `read`, `local`, `source`,
//! `.`... as a command's name), a simple command holding `test`, `[`,
//! `printf` or `wait` and a placeholder or a `$` expansion, `set` with an
//! option, an array element `name[`, an assignment to `PS1`...`PS4`,
//! `ENV`, `BASH_ENV` or `PROMPT_COMMAND`.
//!
//! The inserted values are read too (their own quotes and backslashes, as
//! escaped for their context), so that the state after them is the
//! shell's. The startup game's stored command, checked when it was
//! stored, is read at boot without the grammar ([`ShellLexer::lenient`]).

use super::Quoting;

/// Why a command is refused: what its template holds.
pub(super) type Refusal = &'static str;

/// Where the reading is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Bare,
    Single,
    Double,
    /// `#` to the end of the line (refused, but for the boot's reading).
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

/// The leading unquoted name of a word (`name=`, `name[`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lead {
    Start,
    Name,
    Other,
}

/// The commands evaluating an argument, wherever their word is: as an
/// arithmetic expression or a variable name (bash expands the array
/// subscripts in it), or as a command line again.
const EVALUATING_WORDS: &[&[u8]] = &[
    b"let",
    b"declare",
    b"typeset",
    b"readonly",
    b"unset",
    b"mapfile",
    b"readarray",
    b"getopts",
    b"eval",
    b"trap",
    b"compgen",
    b"complete",
    b"shopt",
];

/// The same, only as a command's name (plain arguments elsewhere:
/// `find . -name x`).
const EVALUATING_COMMANDS: &[&[u8]] =
    &[b"read", b"local", b"alias", b"bind", b"fc", b"source", b"."];

/// The words keeping the next one in a command's name position: reserved
/// words and prefix commands (their options too).
const PREFIX_WORDS: &[&[u8]] = &[
    b"!", b"{", b"}", b"if", b"then", b"else", b"elif", b"while", b"until", b"do", b"time",
    b"command", b"builtin", b"exec", b"nohup", b"sudo", b"env", b"nice",
];

/// The commands taking a variable name or an operator from an argument:
/// no value nor `$` expansion in their simple command.
const NAME_TAKING_COMMANDS: &[&[u8]] = &[b"test", b"[", b"printf", b"wait"];

/// The variables bash or ash expand as code (traces, prompts, startup).
const CODE_VARIABLES: &[&[u8]] = &[
    b"PS1",
    b"PS2",
    b"PS3",
    b"PS4",
    b"ENV",
    b"BASH_ENV",
    b"PROMPT_COMMAND",
];

/// The reading of a command line.
#[derive(Debug, Clone)]
pub(super) struct ShellLexer {
    /// The grammar is checked (the boot's reading only follows quotes).
    strict: bool,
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
    /// The current word's bytes (quotes left out).
    word: Vec<u8>,
    /// The word holds a value, starts with a `$` expansion.
    word_value: bool,
    word_dollar_start: bool,
    lead: Lead,
    /// The next word is in a command's name position.
    command_pos: bool,
    /// The next word is a redirection's target.
    target: bool,
    /// The simple command holds: a name-taking command's word, a value, a
    /// `$` expansion, a `set` word, an option word.
    sc_name_taking: bool,
    sc_value: bool,
    sc_dollar: bool,
    sc_set: bool,
    sc_option: bool,
    /// A placeholder was expanded.
    expanded: bool,
    refusal: Option<Refusal>,
}

impl Default for ShellLexer {
    fn default() -> Self {
        Self {
            strict: true,
            state: State::Bare,
            value: false,
            escaped: false,
            dollar: Dollar::None,
            prev: b'\n',
            word_start: true,
            word: Vec::new(),
            word_value: false,
            word_dollar_start: false,
            lead: Lead::Start,
            command_pos: true,
            target: false,
            sc_name_taking: false,
            sc_value: false,
            sc_dollar: false,
            sc_set: false,
            sc_option: false,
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
    /// The reading of the startup game's stored command at boot: its
    /// quotes followed for `%CONTROLLERSCONFIG%`, nothing refused (the
    /// command was checked when it was stored, and holds ES's escapes).
    pub fn lenient() -> Self {
        Self {
            strict: false,
            ..Self::default()
        }
    }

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
        // (an operator's first character before the value is not the
        // value's: `>%X%&` is no `>&`)
        self.prev = b'a';
    }

    /// A placeholder starts here: the quoting its value is escaped for
    /// (the command is refused, at its end, when no value may stand here).
    pub fn placeholder(&mut self) -> Quoting {
        self.expanded = true;
        self.sc_value = true;
        if self.dollar != Dollar::None {
            self.refuse("a placeholder right after a $");
        }
        if self.escaped {
            self.refuse("a placeholder right after a \\");
        }
        // (a word holding a value is not one of the template's keywords)
        self.word_value = true;
        match self.state {
            State::Bare => {
                self.word_start = false;
                self.lead = Lead::Other;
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
            State::Bare | State::Comment => self.end_command(),
        }
        match self.refusal {
            Some(why) if self.expanded && self.strict => Err(why),
            _ => Ok(()),
        }
    }

    fn refuse(&mut self, why: Refusal) {
        self.refusal.get_or_insert(why);
    }

    fn push_word(&mut self, b: u8) {
        self.word.push(b);
        self.word_value |= self.value;
    }

    fn word_is(&self, words: &[&[u8]]) -> bool {
        words.iter().any(|w| self.word == *w)
    }

    /// An unquoted, unescaped byte of the word: its leading name
    /// (`name=`, `name[`).
    fn lead_byte(&mut self, b: u8) {
        self.lead = match self.lead {
            Lead::Start if b.is_ascii_alphabetic() || b == b'_' => Lead::Name,
            Lead::Name if is_name(b) => Lead::Name,
            Lead::Name if b == b'[' => {
                // `name[subscript]`: bash evaluates the subscript of an
                // assignment, a `declare`, a `read`...
                self.refuse("an array element (name[...])");
                Lead::Other
            }
            Lead::Name if b == b'=' => {
                // `name=`: `self.word` holds the name and the `=`
                let name = &self.word[..self.word.len().saturating_sub(1)];
                if CODE_VARIABLES.contains(&name) {
                    self.refuse("an assignment to PS1-PS4, ENV, BASH_ENV or PROMPT_COMMAND");
                }
                Lead::Other
            }
            _ => Lead::Other,
        };
    }

    /// The end of an unquoted word.
    fn end_word(&mut self) {
        self.check_word();
        self.word.clear();
        self.word_value = false;
        self.word_dollar_start = false;
        self.lead = Lead::Start;
        self.word_start = true;
    }

    /// The checks of the word ending.
    fn check_word(&mut self) {
        let (value, dollar_start) = (self.word_value, self.word_dollar_start);
        if self.word.is_empty() && !value && !dollar_start {
            return;
        }
        if self.target {
            self.target = false;
            return;
        }
        if dollar_start {
            // a command's name built from an expansion, wherever the
            // command's name is (`if $L ...`, `command -p $L ...`)
            self.refuse("a word starting with a $ expansion");
        }
        if value {
            // (a value may be empty: the next word may be a command's name)
            return;
        }
        if self.word_is(EVALUATING_WORDS) {
            self.refuse("a command evaluating its arguments (let, eval, trap...)");
        }
        if self.word == b"[[" {
            self.refuse("a [[ ]] test");
        }
        if self.word_is(NAME_TAKING_COMMANDS) {
            self.sc_name_taking = true;
        }
        if self.word == b"set" {
            self.sc_set = true;
        }
        if matches!(self.word.first(), Some(b'-' | b'+')) {
            self.sc_option = true;
        }
        if self.command_pos {
            if self.word_is(EVALUATING_COMMANDS) {
                self.refuse("a command evaluating its arguments (read, local, source...)");
            }
            let keeps = self.word_is(PREFIX_WORDS)
                || self.word.first() == Some(&b'-')
                || self.word.contains(&b'=');
            self.command_pos = keeps;
        }
    }

    /// The end of a simple command (`;`, `&`, `|`, a newline...).
    fn end_command(&mut self) {
        self.end_word();
        if self.sc_name_taking && (self.sc_value || self.sc_dollar) {
            self.refuse("a value or a $ expansion in a test, [, printf or wait command");
        }
        if self.sc_set && self.sc_option {
            self.refuse("set with an option");
        }
        self.sc_name_taking = false;
        self.sc_value = false;
        self.sc_dollar = false;
        self.sc_set = false;
        self.sc_option = false;
        self.command_pos = true;
        self.target = false;
    }

    /// A `$` expansion of the template, at `b`; whether `b` was taken.
    fn dollar_byte(&mut self, b: u8) -> bool {
        match self.dollar {
            Dollar::None => {
                if b == b'$' {
                    self.dollar = Dollar::After;
                    self.sc_dollar = true;
                    if self.word.is_empty() && !self.word_value {
                        self.word_dollar_start = true;
                    }
                    self.lead = Lead::Other;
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
                    self.push_word(b);
                }
                State::Bare | State::Double => {
                    if self.state == State::Bare {
                        self.lead = Lead::Other;
                    }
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
                self.lead = Lead::Other;
            }
            b'"' => {
                self.state = State::Double;
                self.word_start = false;
                self.lead = Lead::Other;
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
                let descriptor = !self.word.is_empty()
                    && !self.word_value
                    && self.word.iter().all(u8::is_ascii_digit);
                if descriptor {
                    self.word.clear();
                    self.lead = Lead::Start;
                    self.word_start = true;
                } else if !matches!(prev, b'<' | b'>') {
                    self.end_word();
                }
                self.target = true;
            }
            b'#' if self.word_start => {
                if self.strict {
                    self.refuse("a comment");
                }
                self.state = State::Comment;
            }
            b'\\' => {
                if self.strict {
                    self.refuse("a \\ outside double quotes");
                }
                self.escaped = true;
            }
            _ if is_plain(b) => {
                self.word_start = false;
                self.push_word(b);
                self.lead_byte(b);
            }
            _ => self.refuse("a character outside the accepted grammar"),
        }
    }

    fn value_byte(&mut self, b: u8) {
        if self.escaped {
            self.escaped = false;
            if self.state == State::Bare {
                self.push_word(b);
                self.word_start = false;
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
                _ => {
                    self.push_word(b);
                    self.word_start = false;
                }
            },
        }
    }
}
