//! The text of a game's launch command (new code, SEC-7): ES's text
//! everywhere, repaired with ES's own backslashes where it would run code
//! or break the launch, the game refused where no backslash can carry the
//! value.
//!
//! [`expand_command`] substitutes the placeholders in one pass as ES and
//! Batocera do, with ES's (Batocera's for its placeholders) own text for
//! each value ([`PlaceholderValue`]). For each occurrence, the template's
//! reading ([`shell_lexer`], the template alone, never a value) gives its
//! [`Level`]s: the quotes the shell is in there, then where it stands each
//! time its word is read again, by a shell the template names (`sh -c`,
//! `eval`, backquotes) or, for a value inside the template's quotes, by a
//! program the template does not show (`ssh host "..."`, a `sh -c "$1"`
//! wrapper): one more reading outside quotes is always assumed after the
//! last quoted level.
//!
//! [`check`] reads the text through those levels as the shells do: each
//! byte of the value must stay text (a quote of the value closed by the
//! value, an escape of the value's own character, a blank where ES split
//! the value, an expansion of a variable in the last reading). Anything
//! else (an operator, a quote opening or closing the template's, an
//! expansion whose result is read again, a backquote, a comment, a line
//! break) is a fault, and:
//!
//! * a character of the value its style did not escape gets ES's
//!   backslash before it (`\|`, `` \` ``, a tab, `\(` in a raw
//!   `%BASENAME%`...), Batocera's wrapping quotes get one before them;
//! * a character already escaped (ES's `\$` read again inside double
//!   quotes, `\'` inside single quotes, a line break, NUL) cannot be
//!   carried: the game is refused (the template never is).
//!
//! The constructs reading a value as more than an argument
//! ([`Restriction`]) take only harmless values ([`harmless`]); a value
//! naming a command is refused.

use super::shell_lexer::{
    Context, Level, Next, Place, Refusal, Restriction, Shape, TemplateReader,
};

/// The placeholder a startup game's stored command keeps for the boot.
pub const CONTROLLERS_PLACEHOLDER: &str = "%CONTROLLERSCONFIG%";

/// The characters ES's `getEscapedPath` escapes.
const ES_ESCAPED: &[u8] = b"\\ '\"!$^&*(){}[]?;<>";

/// Every character the shells read as more than text: what a raw
/// `%BASENAME%` gets escaped outside quotes (its blanks still split it, as
/// in ES).
const SPECIAL: &[u8] = b"\\'\"!$^&*(){}[]?;<>|`#~";

/// How ES or Batocera writes a piece of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// ES's `getEscapedPath`: [`ES_ESCAPED`] escaped; one argument.
    Path,
    /// Raw (`%BASENAME%`, `%ROM_RAW%` in ES, Batocera's netplay values):
    /// split at its blanks outside quotes.
    Raw,
    /// Batocera's `formatCommandLineArgument`: `"` escaped, between double
    /// quotes when it has a space; one argument.
    Name,
    /// Between double quotes as is (Batocera's pad names and state file);
    /// one argument.
    Quoted,
    /// Batocera's own text around values (option names, numbers, spaces).
    Literal,
    /// The options engine's: as is, or between single quotes.
    Option,
}

/// A piece of a value's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    data: String,
    style: Style,
}

impl Piece {
    /// Batocera's own text, written as is (an option's name, a number, the
    /// spaces between arguments).
    pub fn literal(text: impl Into<String>) -> Self {
        Self {
            data: text.into(),
            style: Style::Literal,
        }
    }

    /// A value Batocera writes raw (split at its blanks outside quotes).
    pub fn raw(text: impl Into<String>) -> Self {
        Self {
            data: text.into(),
            style: Style::Raw,
        }
    }

    /// A name Batocera writes as `%GAMENAME%` (`formatCommandLineArgument`:
    /// between double quotes when it has a space).
    #[must_use]
    pub fn name(text: impl Into<String>) -> Self {
        Self {
            data: text.into(),
            style: Style::Name,
        }
    }

    /// A value Batocera writes between double quotes as is (a pad's name,
    /// a state's file).
    pub fn quoted(text: impl Into<String>) -> Self {
        Self {
            data: text.into(),
            style: Style::Quoted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// The configuration's text, read as the template's (ES).
    Config(String),
    /// The placeholder kept for the boot ([`expand_startup_command`]).
    Kept(String),
    Pieces(Vec<Piece>),
}

/// What a placeholder of a `<command>` stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderValue {
    kind: Kind,
    /// A path: it may name the command (never a builtin).
    path: bool,
    /// Exactly one argument outside quotes.
    single: bool,
}

impl PlaceholderValue {
    fn of(pieces: Vec<Piece>, single: bool) -> Self {
        Self {
            kind: Kind::Pieces(pieces),
            path: false,
            single,
        }
    }

    /// The configuration's own text (`%SYSTEM%`, `%HOME%`...), written as
    /// ES does and read as the template's.
    pub fn config(text: impl Into<String>) -> Self {
        Self {
            kind: Kind::Config(text.into()),
            path: false,
            single: false,
        }
    }

    /// ES's `getEscapedPath(path)` (`%ROM%`): the generic path, ES's
    /// characters escaped.
    pub fn escaped_path(path: &str) -> Self {
        let generic = crate::core::utils::file_system_util::get_generic_path(path);
        Self::of(
            vec![Piece {
                data: generic,
                style: Style::Path,
            }],
            true,
        )
    }

    /// A text ES writes raw (`%BASENAME%`, `%ROM_RAW%`): split at its
    /// blanks outside quotes (ES quirk).
    pub fn raw(text: impl Into<String>) -> Self {
        Self::of(vec![Piece::raw(text)], false)
    }

    /// `%GAMENAME%` / `%SYSTEMNAME%`: Batocera's text for the name
    /// ([`format_command_line_argument`]).
    pub fn name(name: impl Into<String>) -> Self {
        Self::of(
            vec![Piece {
                data: name.into(),
                style: Style::Name,
            }],
            true,
        )
    }

    /// A value of the options engine (`%OPTION:<key>%`): as is when it only
    /// has safe characters, else between single quotes.
    pub fn option(value: impl Into<String>) -> Self {
        Self::of(
            vec![Piece {
                data: value.into(),
                style: Style::Option,
            }],
            true,
        )
    }

    /// Batocera's arguments, piece by piece.
    pub fn pieces(pieces: Vec<Piece>) -> Self {
        Self::of(pieces, false)
    }

    /// `%<key>%` kept in the command for the boot.
    pub fn kept(key: &str) -> Self {
        Self {
            kind: Kind::Kept(format!("%{key}%")),
            path: false,
            single: false,
        }
    }

    /// A path placeholder (`%ROM%`, `%ROM_RAW%`, `%STATE_FILE%`,
    /// `%GAMEINFOXML%`, `%RETROARCHCONFIG%`): it may name the command.
    pub fn path(mut self) -> Self {
        self.path = true;
        self
    }

    /// ES's (or Batocera's) text for it.
    pub fn text(&self) -> String {
        match &self.kind {
            Kind::Config(text) | Kind::Kept(text) => text.clone(),
            Kind::Pieces(pieces) => {
                let repairs = vec![Repair::default(); pieces.len()];
                bytes_of(&render(pieces, &repairs))
            }
        }
    }

    fn shape(&self) -> Shape {
        Shape {
            path: self.path,
            single: self.single,
        }
    }

    /// The value's characters (for the restrictions).
    fn data(&self) -> String {
        match &self.kind {
            Kind::Config(text) | Kind::Kept(text) => text.clone(),
            Kind::Pieces(pieces) => pieces.iter().map(|p| p.data.as_str()).collect(),
        }
    }
}

/// Batocera's `formatCommandLineArgument(name)`: `"` escaped, the whole
/// quoted when it has a space.
#[cfg(test)]
pub fn format_command_line_argument(name: &str) -> String {
    PlaceholderValue::name(name).text()
}

/// The characters harmless wherever the shell reads them, even evaluated:
/// letters, digits, space, `. _ - + , / @ :` and non-ASCII.
pub fn harmless(text: &str) -> bool {
    text.chars()
        .all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || " ._-+,/@:".contains(c))
}

/// ES's `getEscapedPath` (Linux): the generic path with a backslash
/// before each of `\ ' " ! $ ^ & * ( ) { } [ ] ? ; < >`.
pub fn es_escaped_path(path: &str) -> String {
    PlaceholderValue::escaped_path(path).text()
}

/// The repairs of a piece: the characters escaped besides its style's,
/// and its wrapping quotes escaped (an option written with backslashes).
#[derive(Debug, Clone, Default)]
struct Repair {
    extra: Vec<u8>,
    unwrapped: bool,
}

/// What a byte of a value's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A character of the value.
    Data,
    /// The backslash its style puts before a character.
    Escape,
    /// A quote its style puts around it.
    Wrap,
    /// Batocera's own text.
    Literal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tag {
    piece: usize,
    role: Role,
    /// The byte (the character escaped, for a backslash).
    byte: u8,
}

/// The option values written as is.
fn option_safe(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_./:=,+@%-".contains(&b)
}

fn escapes(piece: &Piece, repair: &Repair, b: u8) -> bool {
    repair.extra.contains(&b)
        || match piece.style {
            Style::Path => ES_ESCAPED.contains(&b),
            Style::Name => b == b'"',
            // (an option written with backslashes: those a reading needs)
            Style::Raw | Style::Quoted | Style::Literal | Style::Option => false,
        }
}

/// The text of `pieces` with their repairs, each byte tagged.
fn render(pieces: &[Piece], repairs: &[Repair]) -> Vec<(u8, Tag)> {
    let mut out = Vec::new();
    for (i, (piece, repair)) in pieces.iter().zip(repairs).enumerate() {
        let tag = |role, byte| Tag {
            piece: i,
            role,
            byte,
        };
        let data = piece.data.as_bytes();
        if piece.style == Style::Literal {
            out.extend(data.iter().map(|&b| (b, tag(Role::Literal, b))));
            continue;
        }
        let single = piece.style == Style::Option
            && !repair.unwrapped
            && !data.iter().all(|&b| option_safe(b));
        if single {
            out.push((b'\'', tag(Role::Wrap, b'\'')));
            for &b in data {
                if b == b'\'' {
                    // (`'\''`: the value's quote, escaped between its
                    // quotes; a later reading outside quotes sees it as
                    // the value's)
                    out.extend([
                        (b'\'', tag(Role::Wrap, b'\'')),
                        (b'\\', tag(Role::Escape, b'\'')),
                        (b'\'', tag(Role::Data, b'\'')),
                        (b'\'', tag(Role::Wrap, b'\'')),
                    ]);
                } else {
                    // (for an outer reading: `sh -c "emu 'x\$y'"`)
                    if escapes(piece, repair, b) {
                        out.push((b'\\', tag(Role::Escape, b)));
                    }
                    out.push((b, tag(Role::Data, b)));
                }
            }
            out.push((b'\'', tag(Role::Wrap, b'\'')));
            continue;
        }
        let wrap = match piece.style {
            Style::Name => data.contains(&b' '),
            Style::Quoted => true,
            _ => false,
        };
        let quote = |out: &mut Vec<(u8, Tag)>| {
            if wrap {
                if repair.unwrapped {
                    out.push((b'\\', tag(Role::Wrap, b'"')));
                }
                out.push((b'"', tag(Role::Wrap, b'"')));
            }
        };
        quote(&mut out);
        for &b in data {
            if escapes(piece, repair, b) {
                out.push((b'\\', tag(Role::Escape, b)));
            }
            out.push((b, tag(Role::Data, b)));
        }
        quote(&mut out);
    }
    out
}

fn bytes_of(text: &[(u8, Tag)]) -> String {
    let bytes: Vec<u8> = text.iter().map(|&(b, _)| b).collect();
    // (only ASCII bytes are added to the values' UTF-8)
    String::from_utf8(bytes).unwrap_or_default()
}

/// Where the reading of a value's text fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fault {
    tag: Tag,
    why: Refusal,
}

/// The reading again ES's escaped text (`%ROM%`'s) is assumed to get after
/// the template's quotes: a program the template does not show reading
/// its argument as a script (`ssh host "emu %ROM%"`). ES's backslashes are
/// already in that text, so the assumption costs a direct program
/// nothing. Text ES writes raw (`%BASENAME%`, `%ROM_RAW%`, Batocera's
/// names, the options engine's values) is not given it: a direct program
/// gets exactly ES's argument, and `ssh host "emu %BASENAME%"` runs a `;`
/// of it as ES did (the template's choice, as `ssh host emu %ROM%` outside
/// quotes is).
const UNSEEN: Level = Level {
    context: Context::Bare,
    brace: false,
    recognized: false,
    next: Next::Placeholder,
    word_start: true,
    command_start: true,
    after_dollar: false,
    after_backslash: false,
    tail_clean: false,
    assignment: false,
};

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// What a `$` followed by `b` starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dollar {
    /// A plain `$`.
    Literal,
    /// A variable's value (data).
    Variable,
    /// A substitution, arithmetic, a quote, or unknown.
    Syntax,
}

/// [`dollar`] inside double quotes (`$"`, `$'`: a plain `$`).
fn dollar_in_double(b: Option<u8>) -> Dollar {
    match b {
        Some(b'"' | b'\'') => Dollar::Literal,
        _ => dollar(b),
    }
}

fn dollar(b: Option<u8>) -> Dollar {
    match b {
        None => Dollar::Literal,
        Some(c) if is_name(c) || b"?#!@*-$".contains(&c) => Dollar::Variable,
        Some(b'(' | b'{' | b'[' | b'\'' | b'"' | b'`') => Dollar::Syntax,
        Some(_) => Dollar::Literal,
    }
}

/// The byte after a value's last byte at `level`.
fn after(level: &Level) -> Result<Option<u8>, ()> {
    match level.next {
        Next::Byte(b) => Ok(Some(b)),
        Next::End => Ok(None),
        Next::Placeholder => Err(()),
    }
}

/// Reads a value's `text` through its levels: `Ok` when every byte stays
/// text.
fn check(text: &[(u8, Tag)], levels: &[Level], pieces: &[Piece]) -> Result<(), Fault> {
    let mut levels: Vec<Level> = levels.to_vec();
    if pieces.iter().all(|p| p.style == Style::Path) {
        if !matches!(
            levels.last().map(|l| l.context),
            Some(Context::Bare | Context::Comment)
        ) {
            levels.push(UNSEEN);
        }
    } else if let Some(unseen) = levels.iter().position(|l| !l.recognized) {
        // (raw text: only the readings the template shows, see [`UNSEEN`])
        levels.truncate(unseen);
    }
    let splits = |tag: Tag| {
        tag.role == Role::Literal || matches!(pieces[tag.piece].style, Style::Raw | Style::Literal)
    };
    let mut current = text.to_vec();
    for (n, level) in levels.iter().enumerate() {
        let last = n + 1 == levels.len();
        match read_level(&current, level, last, &splits)? {
            Some(next) => current = next,
            None => break,
        }
    }
    Ok(())
}

/// One reading of `text` at `level`: what the next level gets (`None`:
/// nothing more is read).
fn read_level(
    text: &[(u8, Tag)],
    level: &Level,
    last: bool,
    splits: &dyn Fn(Tag) -> bool,
) -> Result<Option<Vec<(u8, Tag)>>, Fault> {
    let fault = |tag: Tag, why| Err(Fault { tag, why });
    let mut out = Vec::with_capacity(text.len());
    let n = text.len();
    let next_of = |i: usize| -> Result<Option<u8>, ()> {
        if i + 1 < n {
            Ok(Some(text[i + 1].0))
        } else {
            after(level)
        }
    };
    // right after the template's `\`: the value's first byte is text,
    // never its style's backslash or quote
    if level.after_backslash
        && let Some(&(_, tag)) = text.first()
        && tag.role != Role::Data
    {
        return fault(tag, "a placeholder right after a \\");
    }
    // right after the template's `$` or `$NAME`: the value continues it
    if level.after_dollar
        && let Some(&(b, tag)) = text.first()
        && dollar(Some(b)) != Dollar::Literal
        && !(last && level.context == Context::Bare && dollar(Some(b)) == Dollar::Variable)
    {
        return fault(tag, "an expansion the template starts");
    }
    match level.context {
        Context::Comment => {
            if let Some(&(_, tag)) = text.iter().find(|&&(b, _)| b == b'\n') {
                return fault(tag, "a line break ending a comment");
            }
            Ok(None)
        }
        Context::Single | Context::QuotedBody => {
            for &(b, tag) in text {
                if b == b'\'' && level.context == Context::Single {
                    return fault(tag, "a quote closing the template's");
                }
                if b == b'\n' && level.context == Context::QuotedBody {
                    return fault(tag, "a line break in a here-document");
                }
                if b == 0 {
                    return fault(tag, "a NUL");
                }
                out.push((b, tag));
            }
            Ok(Some(out))
        }
        Context::Backquote => {
            let mut i = 0;
            while i < n {
                let (b, tag) = text[i];
                match b {
                    b'\\' => {
                        let Some(&(c, ctag)) = text.get(i + 1) else {
                            return fault(tag, "a backslash before the template's text");
                        };
                        if c == b'\n' {
                            return fault(ctag, "a line break");
                        }
                        if !matches!(c, b'$' | b'`' | b'\\') {
                            out.push((b, tag));
                        } else if tag.role == Role::Data {
                            return fault(tag, "a backslash of the value");
                        }
                        out.push((c, ctag));
                        i += 2;
                        continue;
                    }
                    b'`' => return fault(tag, "a backquote"),
                    0 => return fault(tag, "a NUL"),
                    _ => out.push((b, tag)),
                }
                i += 1;
            }
            Ok(Some(out))
        }
        Context::Double | Context::Body => {
            let body = level.context == Context::Body;
            let mut i = 0;
            while i < n {
                let (b, tag) = text[i];
                match b {
                    b'\\' => {
                        let Some(&(c, ctag)) = text.get(i + 1) else {
                            return fault(tag, "a backslash before the template's text");
                        };
                        match c {
                            b'\n' => return fault(ctag, "a line break"),
                            b'}' if level.brace => return fault(ctag, "a } in a ${...}"),
                            b'$' | b'`' | b'\\' => {}
                            b'"' if !body => {}
                            _ => {
                                out.push((b, tag));
                                out.push((c, ctag));
                                i += 2;
                                continue;
                            }
                        }
                        if tag.role == Role::Data {
                            return fault(tag, "a backslash of the value");
                        }
                        out.push((c, ctag));
                        i += 2;
                        continue;
                    }
                    b'"' if !body => return fault(tag, "a quote closing the template's"),
                    // (bash reads it as a quote there, dash does not)
                    b'\'' if level.brace => {
                        return fault(tag, "a single quote in a double-quoted ${...}");
                    }
                    b'`' => return fault(tag, "a backquote"),
                    b'$' => {
                        // (the result of an expansion here is read again)
                        if dollar_in_double(next_of(i).unwrap_or(Some(b'('))) != Dollar::Literal {
                            return fault(tag, "an expansion read again");
                        }
                    }
                    b'}' if level.brace => return fault(tag, "a } ending the ${...}"),
                    b'\n' if body => return fault(tag, "a line break in a here-document"),
                    0 => return fault(tag, "a NUL"),
                    _ => {}
                }
                out.push((b, tag));
                i += 1;
            }
            Ok(Some(out))
        }
        Context::Bare => read_bare(text, level, last, splits).map(Some),
    }
}

/// One reading outside quotes.
fn read_bare(
    text: &[(u8, Tag)],
    level: &Level,
    last: bool,
    splits: &dyn Fn(Tag) -> bool,
) -> Result<Vec<(u8, Tag)>, Fault> {
    let fault = |tag: Tag, why| Err(Fault { tag, why });
    let n = text.len();
    let next_of = |i: usize| -> Result<Option<u8>, ()> {
        if i + 1 < n {
            Ok(Some(text[i + 1].0))
        } else {
            after(level)
        }
    };
    // (a program the template does not show: a syntax error is all a
    // parenthesis or a quote left open can give there)
    let unseen = !level.recognized;
    let mut out = Vec::with_capacity(n);
    // (a word starts at the value's start, and after each of its blanks)
    let mut word_start = level.word_start && !level.after_dollar;
    let mut i = 0;
    while i < n {
        let (b, tag) = text[i];
        let starts = std::mem::take(&mut word_start);
        match b {
            b'\\' => {
                let Some(&(c, ctag)) = text.get(i + 1) else {
                    return fault(tag, "a backslash before the template's text");
                };
                if tag.role == Role::Data {
                    return fault(tag, "a backslash of the value");
                }
                if c == b'\n' {
                    return fault(ctag, "a line break");
                }
                if c == 0 {
                    return fault(ctag, "a NUL");
                }
                out.push((c, ctag));
                i += 2;
                continue;
            }
            b'"' | b'\'' => {
                // a quote around the value (Batocera's, the options
                // engine's), closed by the value; the value's own quotes
                // are its text but where an unseen program reads it again
                if tag.role == Role::Data && !unseen {
                    return fault(tag, "a quote of the value");
                }
                let mut j = i + 1;
                let mut inner = Vec::new();
                let mut closed = false;
                while j < n {
                    let (c, ctag) = text[j];
                    if c == b {
                        if ctag.role == Role::Data && !unseen {
                            return fault(ctag, "a quote of the value");
                        }
                        closed = true;
                        break;
                    }
                    if b == b'"' {
                        match c {
                            b'\\' => {
                                let Some(&(d, dtag)) = text.get(j + 1) else {
                                    break;
                                };
                                if d == b'\n' {
                                    return fault(dtag, "a line break");
                                }
                                if !matches!(d, b'$' | b'`' | b'"' | b'\\') {
                                    inner.push((c, ctag));
                                } else if ctag.role == Role::Data {
                                    return fault(ctag, "a backslash of the value");
                                }
                                inner.push((d, dtag));
                                j += 2;
                                continue;
                            }
                            b'`' => return fault(ctag, "a backquote"),
                            b'$' => {
                                let kind = if j + 1 < n {
                                    dollar_in_double(Some(text[j + 1].0))
                                } else {
                                    Dollar::Syntax
                                };
                                if kind == Dollar::Syntax
                                    || (kind == Dollar::Variable && !(last && unseen))
                                {
                                    return fault(ctag, "an expansion");
                                }
                            }
                            _ => {}
                        }
                    }
                    if c == 0 {
                        return fault(ctag, "a NUL");
                    }
                    inner.push((c, ctag));
                    j += 1;
                }
                if !closed {
                    if unseen && last && level.tail_clean {
                        // the rest is in a quote left open: a syntax error
                        return Ok(out);
                    }
                    return fault(tag, "a quote left open");
                }
                out.extend(inner);
                i = j + 1;
                continue;
            }
            b'\n' | b';' | b'&' | b'|' | b'<' | b'>' => return fault(tag, "an operator"),
            b'(' | b')' => {
                // (only at a command's start does `(` open a subshell)
                if !(unseen && last && !(i == 0 && level.command_start)) {
                    return fault(tag, "a parenthesis");
                }
            }
            b'`' => return fault(tag, "a backquote"),
            b'$' => match next_of(i).map(dollar) {
                Ok(Dollar::Literal) => {}
                // (a variable's value where ES's text is only read again
                // by a program the template does not show: data)
                Ok(Dollar::Variable) if last && unseen => {}
                _ => return fault(tag, "an expansion"),
            },
            b'#' if starts => return fault(tag, "a comment"),
            b' ' | b'\t' => {
                if !last || !splits(tag) {
                    return fault(tag, "a blank splitting the argument");
                }
                if level.assignment {
                    return fault(tag, "a blank ending an assignment");
                }
                // (the template's next word starts after a last blank)
                if i + 1 == n && level.next == Next::Byte(b'#') {
                    return fault(tag, "a blank starting a comment");
                }
                word_start = true;
            }
            b'}' if level.brace => return fault(tag, "a } ending the ${...}"),
            // (a pattern, braces or a tilde: data where ES's text is read
            // again by a program the template does not show, or for a
            // value split at its blanks; else not the argument)
            b'*' | b'?' | b'[' | b'{' | b'}' if !last || !(unseen || splits(tag)) => {
                return fault(tag, "a pattern");
            }
            b'~' if starts && (!last || !(unseen || splits(tag))) => {
                return fault(tag, "a tilde");
            }
            0 => return fault(tag, "a NUL"),
            _ => {}
        }
        out.push((b, tag));
        i += 1;
    }
    Ok(out)
}

/// Why a game's launch is refused: the placeholder, and why its value
/// cannot stand there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub placeholder: String,
    pub why: Refusal,
}

/// [`expand_command`]'s result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expansion {
    /// The shell command to run (and to log); empty when refused.
    pub command: String,
    /// The placeholders given ES's backslashes where ES's text would not
    /// hold.
    pub repaired: Vec<String>,
    /// Why this game cannot be launched with this template.
    pub refused: Option<Refused>,
}

/// One placeholder of a template.
struct Occurrence {
    key: String,
    value: PlaceholderValue,
    place: usize,
}

/// The restrictions of `place` on `value`: why it cannot stand there.
fn restricted(value: &PlaceholderValue, place: &Place) -> Option<Refusal> {
    let data = value.data();
    let text = value.text();
    for restriction in &place.restrictions {
        match restriction {
            Restriction::Command(why) => return Some(why),
            Restriction::Harmless(why) if !harmless(&data) => return Some(why),
            Restriction::NoDoubleQuote(why) if text.contains('"') => return Some(why),
            // (`dirname`'s output: the text before the last `/`, or `.`)
            Restriction::HarmlessDirectory(why)
                if !harmless(data.rfind('/').map_or("", |at| &data[..at])) =>
            {
                return Some(why);
            }
            Restriction::VariableName(why)
                if !harmless(&data) || super::shell_lexer::evaluated(data.as_bytes()) =>
            {
                return Some(why);
            }
            Restriction::HereDoc {
                delimiter,
                strip,
                before,
                after,
            } => {
                if text.contains('\n') {
                    return Some("a line break in a here-document");
                }
                let ends = match (before, after) {
                    (Some(before), Some(after)) => {
                        let mut line = before.clone();
                        line.extend_from_slice(text.as_bytes());
                        line.extend_from_slice(after);
                        let start = if *strip {
                            line.iter().position(|&c| c != b'\t').unwrap_or(line.len())
                        } else {
                            0
                        };
                        line[start..] == delimiter[..]
                    }
                    _ => {
                        delimiter
                            .windows(text.len().max(1))
                            .any(|w| w == text.as_bytes())
                            || text.is_empty()
                    }
                };
                if ends {
                    return Some("a here-document's delimiter");
                }
            }
            _ => {}
        }
    }
    None
}

/// The text of `pieces` standing at `place`: ES's (Batocera's), repaired
/// with backslashes where a byte would not stay text; whether it was
/// repaired.
fn place_text(pieces: &[Piece], place: &Place) -> Result<(String, bool), Refusal> {
    let mut repairs = vec![Repair::default(); pieces.len()];
    // a raw `%BASENAME%` in a script's words (the template's, or one a
    // shell it names reads): every special character escaped but its
    // blanks (they split it, as in ES)
    if place
        .levels
        .last()
        .is_some_and(|l| l.context == Context::Bare && l.recognized)
    {
        for (piece, repair) in pieces.iter().zip(&mut repairs) {
            if piece.style == Style::Raw && !piece.data.bytes().all(|b| !SPECIAL.contains(&b)) {
                repair.extra = SPECIAL.to_vec();
            }
        }
    }
    let ess_text = bytes_of(&render(pieces, &vec![Repair::default(); pieces.len()]));
    // (a reading outside quotes, among those the template shows, takes the
    // options engine's quotes away)
    let quotes_read = place
        .levels
        .iter()
        .take_while(|l| l.recognized)
        .any(|l| l.context == Context::Bare);
    loop {
        let text = render(pieces, &repairs);
        let Err(Fault { tag, why }) = check(&text, &place.levels, pieces) else {
            let text = bytes_of(&text);
            let repaired = text != ess_text;
            return Ok((text, repaired));
        };
        let piece = &pieces[tag.piece];
        let repair = &mut repairs[tag.piece];
        let culprit = tag.byte;
        match tag.role {
            Role::Data if culprit == b'\n' || culprit == 0 || !culprit.is_ascii() => {
                return Err(why);
            }
            // an option's value between the options engine's quotes: its
            // backslash inside them when a later reading takes the quotes
            // away, else the value without them (the program gets the
            // value, not the quotes)
            Role::Data
                if piece.style == Style::Option
                    && !repair.unwrapped
                    && !(quotes_read && !escapes(piece, repair, culprit)) =>
            {
                repair.unwrapped = true;
            }
            Role::Data if !escapes(piece, repair, culprit) => repair.extra.push(culprit),
            Role::Wrap if !repair.unwrapped => repair.unwrapped = true,
            _ => return Err(why),
        }
    }
}

/// Expands the `%NAME%` placeholders of a `<command>` in one pass: `value`
/// gives what a placeholder stands for, `None` for an unknown one (kept as
/// is). A value is never scanned again.
///
/// ES bug fixed: ES replaced its placeholders one after the other, so a
/// path holding `%BASENAME%` was expanded again.
///
/// ES bug fixed (SEC-7): ES wrote each value's text into the command, so a
/// ROM's, a game's or a pad's name with a character ES did not escape for
/// where the template put it ran its shell syntax (or broke the launch).
/// The command is ES's text, with ES's backslashes added where that text
/// would not hold, and the game is refused where no backslash can carry
/// the value (see the [module](self)).
pub fn expand_command(
    template: &str,
    mut value: impl FnMut(&str) -> Option<PlaceholderValue>,
) -> Expansion {
    let mut reader = TemplateReader::default();
    // the template's text between the placeholders, then each placeholder
    let mut pieces: Vec<(String, Option<Occurrence>)> = Vec::new();
    let mut text = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('%') {
        text.push_str(&rest[..start]);
        reader.read(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            rest = &rest[start..];
            break;
        };
        let key = &after[..end];
        match value(key) {
            // the configuration's text: the template's
            Some(PlaceholderValue {
                kind: Kind::Config(config),
                ..
            }) => {
                text.push_str(&config);
                reader.read(&config);
                rest = &after[end + 1..];
            }
            Some(v) => {
                let place = reader.placeholder(v.shape());
                pieces.push((
                    std::mem::take(&mut text),
                    Some(Occurrence {
                        key: key.to_owned(),
                        value: v,
                        place,
                    }),
                ));
                rest = &after[end + 1..];
            }
            None => {
                // not a placeholder: its closing '%' may open the next one
                text.push('%');
                reader.read("%");
                rest = after;
            }
        }
    }
    text.push_str(rest);
    reader.read(rest);
    pieces.push((text, None));
    let places = reader.finish();

    let refused = |key: &str, why| Expansion {
        command: String::new(),
        repaired: Vec::new(),
        refused: Some(Refused {
            placeholder: key.to_owned(),
            why,
        }),
    };
    let mut command = String::with_capacity(template.len() + 64);
    let mut repaired = Vec::new();
    for (text, occurrence) in &pieces {
        command.push_str(text);
        let Some(Occurrence { key, value, place }) = occurrence else {
            continue;
        };
        match &value.kind {
            // (a stored startup command: the boot replaces only its own
            // placeholder, never one in a value's text)
            Kind::Config(text) | Kind::Kept(text) => command.push_str(text),
            Kind::Pieces(parts) => {
                let place = &places[*place];
                if let Some(why) = restricted(value, place) {
                    return refused(key, why);
                }
                match place_text(parts, place) {
                    Ok((text, changed)) => {
                        if kept_marker(&text) {
                            return refused(key, "a value holding the controllers' placeholder");
                        }
                        if changed && !repaired.contains(key) {
                            repaired.push(key.clone());
                        }
                        command.push_str(&text);
                    }
                    Err(why) => return refused(key, why),
                }
            }
        }
    }
    Expansion {
        command,
        repaired,
        refused: None,
    }
}

fn kept_marker(text: &str) -> bool {
    text.contains(CONTROLLERS_PLACEHOLDER)
}

/// The stored startup command at boot: its `%CONTROLLERSCONFIG%` replaced
/// by the players' arguments (`pads`), nothing else of the command read as
/// placeholders.
///
/// The stored command is Batocera's text (or an earlier version's) with the
/// placeholder kept; the pads' text goes there as at a launch: Batocera's,
/// repaired with backslashes, or the launch refused.
pub fn expand_startup_command(command: &str, pads: &PlaceholderValue) -> Expansion {
    expand_command(command, |key| {
        (key == &CONTROLLERS_PLACEHOLDER[1..CONTROLLERS_PLACEHOLDER.len() - 1])
            .then(|| pads.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(template: &str, value: PlaceholderValue) -> Expansion {
        expand_command(template, |key| (key == "X").then(|| value.clone()))
    }

    #[test]
    fn es_escaped_path_is_es_s() {
        assert_eq!(
            es_escaped_path("/r/Sonic (USA) [!].zip"),
            "/r/Sonic\\ \\(USA\\)\\ \\[\\!\\].zip"
        );
        assert_eq!(
            es_escaped_path("/r/it's & $x;<>"),
            "/r/it\\'s\\ \\&\\ \\$x\\;\\<\\>"
        );
        // ES's misses: kept as ES writes them
        assert_eq!(es_escaped_path("/r/a`b`|c\td"), "/r/a`b`|c\td");
    }

    #[test]
    fn batocera_s_name_text() {
        assert_eq!(format_command_line_argument("Mario"), "Mario");
        assert_eq!(
            format_command_line_argument("Super \"Mario\""),
            "\"Super \\\"Mario\\\"\""
        );
        assert_eq!(format_command_line_argument("a\"b"), "a\\\"b");
    }

    #[test]
    fn es_s_text_where_it_holds() {
        let rom = || PlaceholderValue::escaped_path("/r/Sonic (USA) & it's $!.zip");
        let es = "/r/Sonic\\ \\(USA\\)\\ \\&\\ it\\'s\\ \\$\\!.zip";
        for template in [
            "emu %X%",
            "emu \"%X%\"",
            "sh -c \"emu %X%\"",
            "ssh h \"emu %X%\"",
        ] {
            let e = expand(template, rom());
            assert_eq!(e.command, template.replace("%X%", es), "{template}");
            assert!(e.repaired.is_empty() && e.refused.is_none(), "{template}");
        }
    }

    #[test]
    fn es_s_misses_get_its_backslash() {
        let e = expand(
            "emu %X%",
            PlaceholderValue::escaped_path("/r/a|b\tc`d`.zip"),
        );
        assert_eq!(e.command, "emu /r/a\\|b\\\tc\\`d\\`.zip");
        assert_eq!(e.repaired, ["X"]);
        // the backquote cannot be carried inside double quotes
        let e = expand("emu \"%X%\"", PlaceholderValue::escaped_path("/r/a`b`.zip"));
        assert_eq!(e.refused.map(|r| r.why), Some("a backquote"));
        let e = expand("emu \"%X%\"", PlaceholderValue::escaped_path("/r/a|b.zip"));
        assert_eq!(e.command, "emu \"/r/a\\|b.zip\"");
    }

    #[test]
    fn single_quotes_take_no_quote() {
        let e = expand("emu '%X%'", PlaceholderValue::escaped_path("/r/it's.zip"));
        assert!(e.refused.is_some());
        let e = expand(
            "sh -c \"emu '%X%'\"",
            PlaceholderValue::escaped_path("/r/it's.zip"),
        );
        assert!(e.refused.is_some());
        let e = expand("emu '%X%'", PlaceholderValue::escaped_path("/r/a (b).zip"));
        assert_eq!(e.command, "emu '/r/a\\ \\(b\\).zip'");
    }

    #[test]
    fn raw_basename_outside_quotes_is_escaped_but_its_blanks() {
        let e = expand("mame %X%", PlaceholderValue::raw("Sonic (USA) [!]"));
        assert_eq!(e.command, "mame Sonic \\(USA\\) \\[\\!\\]");
        let e = expand("mame %X%", PlaceholderValue::raw("sf2"));
        assert_eq!(e.command, "mame sf2");
        assert!(e.repaired.is_empty());
        // inside double quotes: ES's text unless it would run when read again
        let e = expand("emu \"%X%\"", PlaceholderValue::raw("Sonic (USA)"));
        assert_eq!(e.command, "emu \"Sonic (USA)\"");
        let e = expand("emu \"%X%\"", PlaceholderValue::raw("Ren & Stimpy"));
        // (no reading again assumed for raw text: ES's, byte for byte)
        assert_eq!(e.command, "emu \"Ren & Stimpy\"");
        let e = expand("emu \"%X%\"", PlaceholderValue::raw("Player's Edge"));
        assert_eq!(e.command, "emu \"Player's Edge\"");
    }

    /// SEC-7 (tenth review, 7): an option's value the template's quotes
    /// hold gets only the backslashes a reading there needs (the program
    /// gets the value), not every special character's.
    #[test]
    fn option_values_get_only_the_backslashes_needed() {
        let option = || PlaceholderValue::option("x$(T) y");
        for (template, command) in [
            ("emu \"%X%\"", "emu \"x\\$(T) y\""),
            ("emu '%X%'", "emu 'x$(T) y'"),
            ("emu %X%", "emu 'x$(T) y'"),
            ("sh -c \"emu %X%\"", "sh -c \"emu 'x\\$(T) y'\""),
        ] {
            let e = expand(template, option());
            assert_eq!(e.command, command, "{template}");
        }
        // (its own quote: `'\''` holds one reading outside quotes, not two)
        let quote = || PlaceholderValue::option("x'y");
        assert_eq!(expand("emu %X%", quote()).command, "emu 'x'\\''y'");
        assert!(expand("sh -c emu\\ %X%", quote()).refused.is_some());
    }

    #[test]
    fn harmless_characters() {
        assert!(harmless("Super Mario World, The - v1.1 @x:/é"));
        for c in "()[]{}'\"`$;&|<>*?!#~=%\\\n\t^".chars() {
            assert!(!harmless(&c.to_string()), "{c:?}");
        }
    }
}
