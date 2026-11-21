//! The reading of a `<command>` template (new code, SEC-7): where each
//! placeholder stands for the shell, level by level, and which constructs
//! around it read its value as more than an argument.
//!
//! The reader reads the template's own text (and the configuration's raw
//! placeholders, `%SYSTEM%`, `%HOME%`...), never a value. For each
//! placeholder occurrence it gives a [`Place`]:
//!
//! * its [`Level`]s: the quotes the shell is in there, then, when the word
//!   holding it is read again as a script, where it stands in that script,
//!   and so on. A word is read again when the template has a shell read it
//!   (`sh -c`, `bash -c --`, `su -c`, `eval`, backquotes: `recognized`),
//!   and, for a placeholder inside the template's quotes, by a program the
//!   template does not show (`ssh host "..."`, `sh -c "$1"` wrappers): the
//!   value must stay safe there too;
//! * the [`Restriction`]s of the constructs that read its value as more
//!   than an argument.
//!
//! `command_text` writes the value's ES text there, repaired with ES's
//! backslashes, or refuses the game.
//!
//! Restrictions are attached to the occurrences standing inside the
//! construct, never to the template: a construct elsewhere changes
//! nothing. Values flowing through a variable the template assigned from
//! a placeholder (`n=%GAMENAME%; eval "$n"`, `for n in %GAMENAME%`,
//! `read n <<< %GAMENAME%`, `printf -v n %GAMENAME%`) carry the
//! restriction back to that placeholder.
//!
//! * [`Restriction::Harmless`] (only letters, digits, space,
//!   `. _ - + , / @ :` and non-ASCII, else the game is refused):
//!   arithmetic (`$(( ))`, `(( ))`, `$[ ]`, `let`, the operands of `[[`'s
//!   arithmetic operators, `${X:offset}`, array subscripts),
//!   `declare` / `local` / `typeset` values with `-i`, `-n`, `-a`, `-A`,
//!   the arguments of commands running code later or in ways not followed
//!   (`alias`, `trap`'s signals, `watch`, `env -S`...; `eval`'s
//!   arguments and `trap`'s action are followed as scripts), a value in a
//!   substitution whose output a shell the template names reads again
//!   (`sh -c "x $(basename %ROM%)"`), a `test` / `[` operand
//!   that could be an operator, `printf`'s format, `wait`'s arguments,
//!   assignments to the variables the shells evaluate (`PS0`-`PS4`,
//!   `BASH_ENV`, `ENV`, `PROMPT_COMMAND`, `OPTIND`, `RANDOM`...), a `for`
//!   over them, and the places the reading does not model (after `\`, `$`
//!   or `$NAME`, in a `${...}` name, in `$'...'`, nested quotes in a
//!   double-quoted `${...}`, backquotes inside backquotes, quotes nested
//!   deeper than [`DEPTH`], and anything after a construct the shells read
//!   differently: `$'...'`, `<( )`, `@( )`, a `#` right after `)`, a `'` in
//!   a double-quoted `${...}`, a quote in backquotes inside double quotes);
//!   only the directory of `dirname`'s operand in a substitution read
//!   again ([`Restriction::HarmlessDirectory`]); no `"` in a value in
//!   backquotes inside double quotes ([`Restriction::NoDoubleQuote`]);
//! * [`Restriction::VariableName`] (harmless, and no variable the shells
//!   evaluate): a name position (`export %X%=`, `read %X%`, `unset`,
//!   `printf -v`, `wait -p`, `test -v`, `declare %X%`);
//! * [`Restriction::Command`] (the game is refused): a placeholder that is
//!   no path (`%ROM%`, `%ROM_RAW%`, `%STATE_FILE%`, `%GAMEINFOXML%`,
//!   `%RETROARCHCONFIG%` are) naming the command, directly, through a
//!   chain of programs running another (`exec`, `env`, `nohup`, `sudo`,
//!   `nice`, `timeout`, `xargs`...), or as the first word of a script read
//!   again (also pasted there by a substitution);
//! * [`Restriction::HereDoc`] (no line break, and the body's line never
//!   becomes the delimiter): a here-document's body.
//!
//! The command position follows bash's reserved words (`!`, `{`, `if`,
//! `then`, `else`, `elif`, `while`, `until`, `do`, `time`, `coproc`, met
//! anywhere) and the `command` / `builtin` prefixes and their options; an
//! unquoted expansion alone may give no word, the next one is then the
//! command.

use std::collections::HashMap;

/// Why a place is restricted.
pub(super) type Refusal = &'static str;

/// How many times a word is read again, at most: a placeholder deeper in
/// quotes is held to the harmless set.
pub(super) const DEPTH: u8 = 4;

/// What the shell reads a placeholder's text as, at one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    Bare,
    Double,
    Single,
    /// Inside backquotes: their first reading (`\$`, `` \` ``, `\\`); the
    /// next level reads the rest.
    Backquote,
    /// A comment: up to the line's end.
    Comment,
    /// A here-document's body (expanded: `$`, backquotes, `\`).
    Body,
    /// A here-document's body with a quoted delimiter (literal).
    QuotedBody,
}

/// What follows a placeholder in its script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    Byte(u8),
    End,
    /// Another placeholder (its text is not known here).
    Placeholder,
}

/// Where a placeholder stands at one level of reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Level {
    pub context: Context,
    /// In the word of a `${NAME<op>word}` (a `}` ends it).
    pub brace: bool,
    /// The template, or a script the template has a shell read
    /// (`sh -c`, `eval`, backquotes); `false`: a quoted word a program
    /// the template does not show may read again.
    pub recognized: bool,
    pub next: Next,
    /// Nothing of its word before it.
    pub word_start: bool,
    /// It starts a command's name.
    pub command_start: bool,
    /// Right after a `$` or `$NAME`: its text continues the expansion.
    pub after_dollar: bool,
    /// Right after the template's `\`: its first byte is escaped.
    pub after_backslash: bool,
    /// No quote, backquote nor placeholder after it in its script.
    pub tail_clean: bool,
    /// In an assignment at a command's start (`A=%X% cmd`): a blank would
    /// end it, the next word being the command.
    pub assignment: bool,
}

/// What a construct around a placeholder requires of its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Restriction {
    /// Harmless characters only.
    Harmless(Refusal),
    /// Harmless characters only in the value's directory (its text before
    /// its last `/`): `dirname`'s output, the file name left out.
    HarmlessDirectory(Refusal),
    /// No `"` in the value's text (backquotes inside double quotes, where
    /// the shells read `\"` and `"` differently).
    NoDoubleQuote(Refusal),
    /// Harmless, and no variable the shells evaluate.
    VariableName(Refusal),
    /// The value names a command: refused.
    Command(Refusal),
    /// No line break, and its body line never equals `delimiter`
    /// (`before` / `after`: the line's text around it, `None` when another
    /// placeholder is on the line; `strip`: `<<-`, leading tabs removed).
    HereDoc {
        delimiter: Vec<u8>,
        strip: bool,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
    },
}

/// Where a placeholder stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    /// The template's level first, then each reading again.
    pub levels: Vec<Level>,
    pub restrictions: Vec<Restriction>,
    /// Its own level in `levels` (the next ones come from readings again).
    own: usize,
    /// Its word was read again already.
    merged: bool,
}

/// What a placeholder's value is, known from the placeholder alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    /// A path: it may name the command (never a builtin).
    pub path: bool,
    /// Exactly one argument outside quotes (a `test` operand).
    pub single: bool,
}

/// The commands running their arguments again as a script.
const SCRIPT_COMMANDS: &[&[u8]] = &[
    b"eval",
    b"trap",
    b"alias",
    b"fc",
    b"bind",
    b"complete",
    b"compgen",
];

/// The commands whose arguments are arithmetic or attributes.
const DECLARING_COMMANDS: &[&[u8]] = &[b"declare", b"typeset", b"local"];

/// The commands taking variable names as arguments.
const NAME_COMMANDS: &[&[u8]] = &[b"read", b"unset", b"getopts", b"mapfile", b"readarray"];

/// The reserved words after which a command's name comes (`time`: its
/// options too).
const RESERVED_PREFIXES: &[&[u8]] = &[
    b"!", b"{", b"if", b"then", b"else", b"elif", b"while", b"until", b"do", b"time", b"coproc",
];

/// A program running the program its arguments name, after its options
/// and operands.
#[derive(Debug)]
struct Runner {
    name: &'static [u8],
    /// Its short options taking an argument: the rest of their word, or
    /// the next word.
    short: &'static [u8],
    /// Its long options taking the next word as their argument (or the
    /// text after `=`).
    long: &'static [&'static [u8]],
    /// Its operands before the program (`timeout DURATION`, `flock FILE`,
    /// `chroot DIR`, `chrt PRIORITY`, `taskset MASK`).
    operands: u8,
}

const fn runner(
    name: &'static [u8],
    short: &'static [u8],
    long: &'static [&'static [u8]],
    operands: u8,
) -> Runner {
    Runner {
        name,
        short,
        long,
        operands,
    }
}

/// The programs running the program their arguments name, with their
/// options taking an argument (bash's `exec`, coreutils, util-linux, sudo,
/// doas, findutils' `xargs`, procps' `watch`, strace, GNU time).
const RUNNERS: &[Runner] = &[
    runner(b"exec", b"a", &[], 0),
    // (`-S`: [`TemplateReader::split_string`])
    runner(b"env", b"uC", &[b"--unset", b"--chdir"], 0),
    runner(b"nohup", b"", &[], 0),
    runner(
        b"sudo",
        b"CDghpRrtTUu",
        &[
            b"--close-from",
            b"--chdir",
            b"--group",
            b"--host",
            b"--prompt",
            b"--chroot",
            b"--role",
            b"--type",
            b"--command-timeout",
            b"--other-user",
            b"--user",
        ],
        0,
    ),
    runner(b"doas", b"uC", &[], 0),
    runner(b"pkexec", b"", &[b"--user"], 0),
    runner(b"nice", b"n", &[b"--adjustment"], 0),
    runner(
        b"ionice",
        b"cnpPu",
        &[b"--class", b"--classdata", b"--pid", b"--pgid", b"--uid"],
        0,
    ),
    runner(b"timeout", b"sk", &[b"--signal", b"--kill-after"], 1),
    runner(
        b"xargs",
        b"adEILnPs",
        &[
            b"--arg-file",
            b"--delimiter",
            b"--max-args",
            b"--max-procs",
            b"--max-chars",
            b"--process-slot-var",
        ],
        0,
    ),
    runner(b"setsid", b"", &[], 0),
    runner(b"stdbuf", b"ioe", &[b"--input", b"--output", b"--error"], 0),
    runner(
        b"chrt",
        b"TPD",
        &[b"--sched-runtime", b"--sched-period", b"--sched-deadline"],
        1,
    ),
    runner(b"taskset", b"", &[], 1),
    runner(b"chroot", b"", &[b"--userspec", b"--groups"], 1),
    // (`flock FILE -c SCRIPT`: a shell reads the script)
    runner(b"flock", b"wE", &[b"--timeout", b"--conflict-exit-code"], 1),
    // (its arguments joined are a script `sh -c` reads, but with `-x`)
    runner(b"watch", b"nq", &[b"--interval", b"--equexit"], 0),
    runner(
        b"strace",
        b"abeEIOoPpSsuX",
        &[
            b"--output",
            b"--signal",
            b"--user",
            b"--env",
            b"--trace",
            b"--attach",
        ],
        0,
    ),
    runner(b"time", b"fo", &[b"--format", b"--output"], 0),
    runner(b"gamemoderun", b"", &[], 0),
    runner(
        b"xvfb-run",
        b"efnpsw",
        &[
            b"--error-file",
            b"--auth-file",
            b"--server-num",
            b"--xauth-protocol",
            b"--server-args",
            b"--wait",
        ],
        0,
    ),
    runner(
        b"dbus-run-session",
        b"",
        &[b"--config-file", b"--dbus-daemon"],
        0,
    ),
    runner(
        b"unshare",
        b"GRSw",
        &[
            b"--setgid",
            b"--root",
            b"--setuid",
            b"--wd",
            b"--map-user",
            b"--map-group",
        ],
        0,
    ),
    runner(b"fakeroot", b"bfils", &[b"--lib", b"--faked"], 0),
    // (its options are `--name=value`)
    runner(b"firejail", b"", &[], 0),
    runner(b"prime-run", b"", &[], 0),
    // (the next word names a script)
    runner(b"source", b"", &[], 0),
    runner(b".", b"", &[], 0),
];

/// Whether the runner's option `text` takes the next word as its argument:
/// a long option of its table without `=`, or a cluster of short options
/// ending with the first one taking an argument (`-n`, `-un`; `-n5` holds
/// it).
fn runner_option_takes_next(runner: &Runner, text: &[u8]) -> bool {
    if text.starts_with(b"--") {
        return runner.long.contains(&text);
    }
    text.iter()
        .skip(1)
        .position(|c| runner.short.contains(c))
        .is_some_and(|i| i + 2 == text.len())
}

/// The variables the shells evaluate: as code (prompts, traces, startup
/// files) or as arithmetic (bash's integer variables).
pub(super) const EVALUATED_VARIABLES: &[&str] = &[
    "PS0",
    "PS1",
    "PS2",
    "PS3",
    "PS4",
    "ENV",
    "BASH_ENV",
    "PROMPT_COMMAND",
    "OPTIND",
    "RANDOM",
    "SRANDOM",
    "HISTCMD",
    "SECONDS",
    "BASHPID",
    "LINENO",
];

/// The shells (and `su`) whose `-c` argument is a script read again.
const SHELLS: &[&[u8]] = &[
    b"sh", b"bash", b"dash", b"ash", b"hush", b"zsh", b"ksh", b"mksh", b"su", b"runuser",
];

/// `test`'s binary operators.
const BINARY_OPERATORS: &[&[u8]] = &[
    b"=", b"==", b"!=", b"<", b">", b"-eq", b"-ne", b"-lt", b"-le", b"-gt", b"-ge", b"-nt", b"-ot",
    b"-ef",
];

/// `[[`'s arithmetic operators.
const ARITHMETIC_OPERATORS: &[&[u8]] = &[b"-eq", b"-ne", b"-lt", b"-le", b"-gt", b"-ge"];

const ARITHMETIC: Refusal = "arithmetic";
const EVALUATED: Refusal = "a variable the shells evaluate (PS4, BASH_ENV, OPTIND...)";
const PASTED: Refusal = "a substitution's output read again as a script";
/// bash 5.2 expands the word of `>&word` a second time when it is not a
/// descriptor (`&>word`): `>&'$(cmd)'` runs `cmd`.
const DUPLICATED: Refusal = "a duplication's target bash expands again";
const QUOTE_IN_BACKQUOTES: Refusal = "after a quote in backquotes inside double quotes";

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// One of [`EVALUATED_VARIABLES`].
pub(super) fn evaluated(name: &[u8]) -> bool {
    EVALUATED_VARIABLES.iter().any(|v| v.as_bytes() == name)
}

/// The kind of a command list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    /// The template (or a script read again).
    Template,
    /// `$( )`.
    Substitution,
    /// `` `...` ``, nested `level` times (`` \` ``).
    Backquote { level: u8 },
}

/// A word or a command's arguments read again: its reader, and the outer
/// occurrences with their index in it.
#[derive(Debug)]
struct Script {
    reader: Box<TemplateReader>,
    map: Vec<(usize, usize)>,
    /// A shell the template names reads it.
    recognized: bool,
}

impl Script {
    fn new(
        depth: u8,
        seen: bool,
        taint: &HashMap<Vec<u8>, Vec<usize>>,
        recognized: bool,
        redefined: bool,
    ) -> Self {
        Self {
            reader: Box::new(TemplateReader {
                depth,
                seen: seen && recognized,
                redefined,
                // (the variables of a script the template has a shell read
                // are the template's)
                taint: if recognized {
                    taint.clone()
                } else {
                    HashMap::new()
                },
                ..TemplateReader::default()
            }),
            map: Vec::new(),
            recognized,
        }
    }
}

/// The word being read (template text only, quotes removed).
#[derive(Debug, Default)]
struct Word {
    text: Vec<u8>,
    started: bool,
    /// Where in `text` the first placeholder or expansion stands.
    value_at: Option<usize>,
    /// The placeholders in it, and where each stands in `text`.
    occurrences: Vec<usize>,
    positions: Vec<usize>,
    /// A placeholder that is no path is in it.
    nonpath: bool,
    /// The variables it expands.
    refs: Vec<Vec<u8>>,
    /// It holds an expansion.
    expansion: bool,
    /// A part of it gives an unknown number of arguments.
    unknown: bool,
    /// A quote or a `\` was read in it.
    quoted: bool,
    /// An unquoted `{` was read in it.
    brace: bool,
    /// The word read again as a script.
    reparse: Option<Script>,
    /// A script a shell reads deeper than [`DEPTH`].
    beyond: bool,
    /// A placeholder in it is `dirname`'s operand in a substitution whose
    /// output a shell reads again (decided when it ends).
    pasted: bool,
}

/// What a simple command's command word makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Other,
    /// `test`, `[`.
    Test,
    /// `[[`.
    Conditional,
    Wait,
    Printf,
    /// `read`, `unset`, `getopts`, `mapfile`.
    Names,
    /// `export`, `readonly`.
    Assigning,
    /// `declare`, `local`, `typeset`.
    Declaring,
    Let,
    /// `eval`, `trap`, `alias`...: its arguments are a script.
    Script(ScriptKind),
    /// `for NAME in ...`, `select`.
    For,
}

/// A command running its arguments as a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    /// `eval`: its arguments joined by spaces, read now (followed).
    Eval,
    /// `trap`: its first argument, read at the signal (followed); the
    /// others name signals.
    Trap,
    /// `alias`, `fc`, `bind`, `complete`, `compgen`: read later, in ways
    /// the reading does not follow.
    Other,
}

/// A runner's arguments being read.
#[derive(Debug, Clone, Copy)]
struct RunnerState {
    /// Its index in [`RUNNERS`] (a small [`List`]).
    index: u8,
    /// Its operands still before the program.
    operands: u8,
    /// `--` or an operand was read: no more options.
    options_done: bool,
    /// `env -S`: the next word is a command line env splits.
    split_next: bool,
}

impl RunnerState {
    /// The runner named `base`.
    fn named(base: &[u8]) -> Option<Self> {
        let index = RUNNERS.iter().position(|r| r.name == base)?;
        Some(Self {
            index: u8::try_from(index).ok()?,
            operands: RUNNERS[index].operands,
            options_done: false,
            split_next: false,
        })
    }

    fn runner(self) -> &'static Runner {
        &RUNNERS[usize::from(self.index)]
    }
}

/// An argument of the simple command.
#[derive(Debug)]
struct Arg {
    text: Vec<u8>,
    occurrences: Vec<usize>,
    refs: Vec<Vec<u8>>,
    /// Holds a value or an expansion giving one argument.
    pinned: bool,
    /// Gives an unknown number of arguments.
    unknown: bool,
}

/// A word after a command's name, read for the inner shell or a runner.
#[derive(Debug, Clone, Copy)]
struct Argument<'a> {
    /// The template's text (quotes removed, values left out).
    text: &'a [u8],
    has_value: bool,
    /// A placeholder that is no path is in it.
    nonpath: bool,
    /// Where in `text` the first placeholder or expansion stands.
    value_at: Option<usize>,
    occurrences: &'a [usize],
    refs: &'a [Vec<u8>],
}

/// Where `dirname`'s operand is in the simple command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dirname {
    /// The first command of its list, not `dirname` (or not read yet).
    None,
    /// `dirname`: its (first) operand next.
    Operand,
    /// After its operand: more operands give more lines.
    Done,
    /// A command came before in its list (its output is pasted too).
    Later,
}

/// Where the inner shell's script is in the simple command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptSlot {
    None,
    /// `busybox`: the applet's name next.
    Applet,
    /// A shell is the command: its options until `-c` (an operand is a
    /// script file).
    Options,
    /// `su`, `runuser`, `script`: options and operands until `-c`.
    UserOptions,
    /// After `-c`: the first operand (options, and `-o NAME`, skipped).
    Next,
    /// After `-c ... --`: the next word.
    Operand,
}

/// A command list and its simple command being read.
#[derive(Debug)]
struct List {
    kind: ListKind,
    word: Word,
    /// The next word is a command's name.
    command_pos: bool,
    /// After `command`, `builtin` or `time`: their options.
    after_prefix: bool,
    /// After a program running another: its options and operands.
    runner: Option<RunnerState>,
    /// After `watch`: its arguments are a script `sh -c` reads.
    rereads: bool,
    /// The command is `dirname`: where its operand is.
    dirname: Dirname,
    /// The next word is an option's argument (a runner's, `bash -o`).
    skip_next: bool,
    command: Command,
    args: Vec<Arg>,
    /// The arguments of a script command, read again as a script.
    script: Option<Script>,
    /// A script command deeper than [`DEPTH`]: its arguments' placeholders
    /// are refused.
    beyond: bool,
    slot: ScriptSlot,
    /// The next word is a redirection's target; a here-document's
    /// delimiter (`<<-`: tabs stripped); a here-string.
    target: bool,
    /// The target is a duplication's (`>&`, `<&`).
    duplication: bool,
    delimiter: Option<bool>,
    here_string: bool,
    /// The placeholders of its here-strings.
    redirected: Vec<usize>,
    /// `<<` was read: `<<<` (a here-string) or a here-document.
    here: bool,
    /// The previous byte, when it was an operator.
    prev: u8,
    /// Open `(` and `case`s (their `)` is not this list's end).
    parens: u32,
    cases: u32,
    /// Nothing read yet (`$((`).
    opened: bool,
}

impl List {
    fn new(kind: ListKind) -> Self {
        Self {
            kind,
            word: Word::default(),
            command_pos: true,
            after_prefix: false,
            runner: None,
            rereads: false,
            dirname: Dirname::None,
            skip_next: false,
            command: Command::Other,
            args: Vec::new(),
            script: None,
            beyond: false,
            slot: ScriptSlot::None,
            target: false,
            duplication: false,
            delimiter: None,
            here_string: false,
            redirected: Vec::new(),
            here: false,
            prev: 0,
            parens: 0,
            cases: 0,
            opened: true,
        }
    }
}

/// Where a `${...}` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BraceStage {
    /// Right after `${`.
    Start,
    /// The parameter's name.
    Name,
    /// Inside `${NAME[`.
    Subscript,
    /// After `${NAME:`.
    Colon,
    /// The operator's word.
    Word,
}

/// A here-document waiting for its body.
#[derive(Debug, Clone)]
struct HereDoc {
    delimiter: Vec<u8>,
    strip: bool,
    /// The delimiter was quoted: the body is literal.
    quoted: bool,
}

#[derive(Debug)]
enum Frame {
    List(List),
    Double {
        /// Inside a double-quoted `${...}`'s word.
        in_brace: bool,
    },
    Single,
    /// `$'...'` (followed as bash reads it).
    DollarSingle,
    Brace {
        /// Inside double quotes.
        quoted: bool,
        stage: BraceStage,
        /// Open `{` in its word.
        depth: u32,
        /// The parameter's name, then a subscript's text.
        name: Vec<u8>,
        /// An array's name, once its subscript is read (`${X[0]@P}`).
        array: Vec<u8>,
        /// The word is arithmetic (`${X:offset}`).
        arithmetic: bool,
        /// `${NAME=...}` of an evaluated variable, or `${!NAME}`.
        evaluated: bool,
        /// `${!NAME}`: the variable's value names the variable expanded.
        indirect: bool,
        /// An arithmetic word's text (its identifiers are variables).
        word: Vec<u8>,
        /// A placeholder stands in its word: read again, the expansion's
        /// result is that value (else a word, `x`).
        forwarded: bool,
    },
    /// `$(( ))`, `(( ))`, `$[ ]`: open parentheses (or 0 for `$[`).
    Arithmetic {
        depth: u32,
        bracket: bool,
    },
    Comment,
    Body {
        here: HereDoc,
        /// The line, `None` in it for a placeholder.
        line: Vec<Option<u8>>,
        /// The line's placeholders: their place, their position in `line`.
        holders: Vec<(usize, usize)>,
    },
}

/// The reading of a template.
#[derive(Debug)]
pub(super) struct TemplateReader {
    frames: Vec<Frame>,
    /// A `\` was read: the next byte is text (or a line continuation).
    escaped: bool,
    /// A `$` was read: an expansion may start.
    dollar: bool,
    /// Inside a `$NAME`: its name.
    dollar_name: Option<Vec<u8>>,
    /// An identifier being read in arithmetic.
    arith_name: Vec<u8>,
    /// 0 for the template, then one more for each reading again.
    depth: u8,
    /// The template, or a script a shell it names reads (not a quoted word
    /// a program it does not show may read).
    seen: bool,
    places: Vec<Place>,
    /// The variables assigned from placeholders, and those placeholders.
    taint: HashMap<Vec<u8>, Vec<usize>>,
    /// The variables the template set to a literal (`L=let`): `$L` as a
    /// command is that command.
    literals: HashMap<Vec<u8>, Vec<u8>>,
    /// From here on the shells may read the template differently.
    drift: Option<Refusal>,
    /// The template defines a function or an alias, or changes how a
    /// command name is found (`hash`, `enable`): `dirname` may not be
    /// the program.
    redefined: bool,
    /// A command's name ended, no argument after it yet (`NAME ()`).
    name_alone: bool,
    /// The here-documents whose body starts at the next line.
    pending: Vec<HereDoc>,
    /// The places waiting for the byte after them, and those whose tail
    /// is still clean.
    awaiting: Vec<usize>,
    tails: Vec<usize>,
}

impl Default for TemplateReader {
    fn default() -> Self {
        Self {
            frames: vec![Frame::List(List::new(ListKind::Template))],
            escaped: false,
            dollar: false,
            dollar_name: None,
            arith_name: Vec::new(),
            depth: 0,
            seen: true,
            places: Vec::new(),
            taint: HashMap::new(),
            literals: HashMap::new(),
            drift: None,
            redefined: false,
            name_alone: false,
            pending: Vec::new(),
            awaiting: Vec::new(),
            tails: Vec::new(),
        }
    }
}

impl TemplateReader {
    /// Reads `text`, the next part of the template (or a raw placeholder's
    /// value, the configuration's text).
    pub fn read(&mut self, text: &str) {
        for b in text.bytes() {
            self.byte(b);
        }
    }

    fn set_next(&mut self, next: Next) {
        for i in std::mem::take(&mut self.awaiting) {
            let own = self.places[i].own;
            self.places[i].levels[own].next = next;
        }
    }

    fn dirty_tails(&mut self) {
        for i in std::mem::take(&mut self.tails) {
            let own = self.places[i].own;
            self.places[i].levels[own].tail_clean = false;
        }
    }

    /// A placeholder of `shape` stands here: its occurrence's index.
    pub fn placeholder(&mut self, shape: Shape) -> usize {
        self.set_next(Next::Placeholder);
        self.dirty_tails();
        let mut restrictions = Vec::new();
        let mut harmless = |why| restrictions.push(Restriction::Harmless(why));
        let after_backslash = std::mem::take(&mut self.escaped);
        if after_backslash {
            harmless("a placeholder right after a \\");
        }
        let after_dollar = std::mem::take(&mut self.dollar) | self.dollar_name.take().is_some();
        if after_dollar {
            harmless("a placeholder right after a $ or $NAME");
        }
        if let Some(why) = self.drift {
            harmless(why);
        }
        self.arith_name.clear();
        let (word_start, command_start, assignment) = self
            .frames
            .iter()
            .rev()
            .find_map(|f| match f {
                Frame::List(list) => Some((
                    !list.word.started,
                    !list.word.started && list.command_pos,
                    list.command_pos && assignment_prefix(&list.word.text),
                )),
                _ => None,
            })
            .unwrap_or((true, true, false));
        let level = |context, brace| Level {
            context,
            brace,
            recognized: true,
            next: Next::End,
            word_start,
            command_start,
            after_dollar,
            after_backslash,
            tail_clean: true,
            assignment,
        };
        let mut levels = Vec::new();
        // backquotes: their first reading, then the text inside them
        let backquotes = self
            .frames
            .iter()
            .filter(|f| {
                matches!(
                    f,
                    Frame::List(List {
                        kind: ListKind::Backquote { .. },
                        ..
                    })
                )
            })
            .count();
        if backquotes > 1 {
            harmless("a placeholder in nested backquotes");
        }
        // a substitution whose output is pasted into a script a shell the
        // template names reads again (`sh -c "x $(basename %ROM%)"`,
        // `eval "$(echo %X%)"`): that reading of the value is not followed
        let innermost = self
            .frames
            .iter()
            .rposition(|f| matches!(f, Frame::List(_)));
        let pasted = innermost.is_some_and(|i| {
            self.frames[..i].iter().any(|f| match f {
                Frame::List(list) => {
                    list.script.is_some()
                        || list.beyond
                        || list.word.beyond
                        || list.word.reparse.as_ref().is_some_and(|s| s.recognized)
                }
                _ => false,
            })
        });
        // (`dirname`'s operand: decided when its word ends, the output
        // holding only the value's directory)
        let dirname_operand = innermost.is_some_and(|i| {
            matches!(&self.frames[i], Frame::List(list)
                if list.dirname == Dirname::Operand && !list.command_pos)
        });
        if pasted && !dirname_operand {
            harmless(PASTED);
        }
        let pasted_operand = pasted && dirname_operand;
        // (its output naming the command of the script read again, or read
        // deeper than the reading follows: a value that is no path refused)
        let pasted_beyond = innermost.is_some_and(|i| {
            self.frames[..i].iter().any(|f| match f {
                Frame::List(list) => list.beyond || list.word.beyond,
                _ => false,
            })
        });
        let pasted_command = innermost.is_some_and(|i| {
            self.frames[..i].iter().any(|f| match f {
                Frame::List(list) => {
                    let at_command = |s: &Script| s.reader.at_command_start();
                    list.script.as_ref().is_some_and(at_command)
                        || list
                            .word
                            .reparse
                            .as_ref()
                            .is_some_and(|s| s.recognized && at_command(s))
                }
                _ => false,
            })
        });
        // backquotes inside double quotes: read as elsewhere but for `\"`
        // and `"` there, which the shells read differently (no `"` in the
        // value's text; one in the template's is a drift)
        let in_double = self.backquote_in_double();
        if backquotes == 1 {
            levels.push(level(Context::Backquote, false));
        }
        let brace = self.in_brace_word();
        let own = match self.frames.last() {
            Some(Frame::Comment) => level(Context::Comment, false),
            Some(&Frame::Double { in_brace }) => {
                if in_brace {
                    // bash reads them as unquoted, dash and busybox as quoted
                    harmless("nested double quotes in a double-quoted ${...}");
                }
                level(Context::Double, brace)
            }
            Some(Frame::Single) => level(Context::Single, brace),
            Some(Frame::DollarSingle) => {
                harmless("a placeholder in $'...'");
                level(Context::Single, brace)
            }
            Some(&Frame::Brace {
                quoted,
                stage,
                arithmetic,
                evaluated,
                ..
            }) => {
                if stage != BraceStage::Word {
                    harmless("a placeholder in a ${...} name or subscript");
                }
                if arithmetic {
                    harmless(ARITHMETIC);
                }
                if evaluated {
                    harmless(EVALUATED);
                }
                let context = if quoted {
                    Context::Double
                } else {
                    Context::Bare
                };
                level(context, true)
            }
            Some(Frame::Arithmetic { .. }) => {
                harmless(ARITHMETIC);
                level(Context::Bare, false)
            }
            Some(Frame::Body { here, .. }) => {
                let context = if here.quoted {
                    Context::QuotedBody
                } else {
                    Context::Body
                };
                level(context, false)
            }
            Some(Frame::List(_)) | None => level(Context::Bare, brace),
        };
        let context = own.context;
        levels.push(own);
        if pasted_beyond {
            restrictions.push(Restriction::Command(
                "a substitution read again deeper than the reading follows",
            ));
        }
        if pasted_command && !shape.path {
            restrictions.push(Restriction::Command(
                "a value a substitution pastes as the command of a script read again",
            ));
        }
        if in_double {
            restrictions.push(Restriction::NoDoubleQuote(
                "a \" in backquotes inside double quotes",
            ));
        }
        if self.depth >= DEPTH && self.seen && !matches!(context, Context::Bare | Context::Comment)
        {
            restrictions.push(Restriction::Command(
                "a placeholder in quotes nested deeper than the reading follows",
            ));
        }
        if let Some(Frame::Brace { forwarded, .. }) = self
            .frames
            .iter_mut()
            .rev()
            .take_while(|f| !matches!(f, Frame::List(_)))
            .find(|f| matches!(f, Frame::Brace { .. }))
        {
            *forwarded = true;
        }
        let index = self.places.len();
        let own = levels.len() - 1;
        self.places.push(Place {
            levels,
            restrictions,
            own,
            merged: false,
        });
        self.awaiting.push(index);
        self.tails.push(index);
        if pasted_operand
            && matches!(
                self.frames.last(),
                Some(Frame::Body { .. } | Frame::Comment)
            )
        {
            // (no operand of `dirname` there)
            self.restrict(&[index], &Restriction::Harmless(PASTED));
        }
        if let Some(Frame::Body { line, holders, .. }) = self.frames.last_mut() {
            holders.push((index, line.len()));
            line.push(None);
            return index;
        }
        if context == Context::Comment {
            return index;
        }
        let depth = self.depth;
        let Some(list) = Self::top_list_in(&mut self.frames) else {
            return index;
        };
        list.prev = 0;
        list.opened = false;
        list.here = false;
        Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
        let beyond = list.word.beyond || list.beyond;
        let word = &mut list.word;
        word.pasted |= pasted_operand;
        word.value_at.get_or_insert(word.text.len());
        word.occurrences.push(index);
        word.positions.push(word.text.len());
        word.nonpath |= !shape.path;
        if !shape.single && context == Context::Bare {
            word.unknown = true;
        }
        // read again: its place there
        if let Some(script) = word.reparse.as_mut() {
            let i = script.reader.placeholder(shape);
            script.map.push((index, i));
        }
        if let Some(script) = list.script.as_mut() {
            let i = script.reader.placeholder(shape);
            script.map.push((index, i));
        }
        if beyond {
            self.restrict(
                &[index],
                &Restriction::Command("a script nested deeper than the reading follows"),
            );
        }
        index
    }

    /// The text read so far ends in a command's name (not an
    /// assignment): what is pasted there names the command.
    fn at_command_start(&self) -> bool {
        self.frames
            .iter()
            .rev()
            .find_map(|f| match f {
                Frame::List(list) => Some(list),
                _ => None,
            })
            .is_some_and(|list| list.command_pos && !assignment_prefix(&list.word.text))
    }

    /// The end of the template: the place of each occurrence.
    pub fn finish(mut self) -> Vec<Place> {
        self.end_dollar_name();
        while self.frames.len() > 1 {
            match self.frames.pop() {
                Some(Frame::List(list)) => {
                    // (a list left open: its command ends)
                    self.frames.push(Frame::List(list));
                    self.end_command();
                    self.frames.pop();
                }
                Some(Frame::Body {
                    line,
                    holders,
                    here,
                }) => {
                    self.end_body_line(&here, &line, &holders);
                }
                _ => {}
            }
        }
        self.end_command();
        self.set_next(Next::End);
        self.places
    }

    fn restrict(&mut self, occurrences: &[usize], restriction: &Restriction) {
        for &i in occurrences {
            if let Some(place) = self.places.get_mut(i)
                && !place.restrictions.contains(restriction)
            {
                place.restrictions.push(restriction.clone());
            }
        }
    }

    /// The occurrences behind variables the template assigned from
    /// placeholders.
    fn tainted(&self, refs: &[Vec<u8>]) -> Vec<usize> {
        refs.iter()
            .filter_map(|r| self.taint.get(r))
            .flatten()
            .copied()
            .collect()
    }

    fn restrict_arg(&mut self, arg: &Arg, restriction: Restriction) {
        let mut all = arg.occurrences.clone();
        all.extend(self.tainted(&arg.refs));
        self.restrict(&all, &restriction);
    }

    fn taint_with(&mut self, name: Vec<u8>, occurrences: Vec<usize>) {
        if !occurrences.is_empty() {
            self.taint.entry(name).or_default().extend(occurrences);
        }
    }

    fn backquote_in_double(&self) -> bool {
        let mut double = false;
        for frame in &self.frames {
            match frame {
                Frame::Double { .. } => double = true,
                Frame::List(List {
                    kind: ListKind::Backquote { .. },
                    ..
                }) if double => return true,
                _ => {}
            }
        }
        false
    }

    fn in_brace_word(&self) -> bool {
        self.frames
            .iter()
            .rev()
            .take_while(|f| !matches!(f, Frame::List(_)))
            .any(|f| matches!(f, Frame::Brace { .. }))
    }

    /// The innermost command list (the word being read belongs to it).
    fn top_list(&mut self) -> Option<&mut List> {
        Self::top_list_in(&mut self.frames)
    }

    /// [`top_list`](Self::top_list), borrowing the frames alone.
    fn top_list_in(frames: &mut [Frame]) -> Option<&mut List> {
        frames.iter_mut().rev().find_map(|f| match f {
            Frame::List(list) => Some(list),
            _ => None,
        })
    }

    /// A word of `list` starts: it will be read again (by the shell the
    /// template names when the last word was its `-c`).
    fn start_word(
        list: &mut List,
        depth: u8,
        seen: bool,
        taint: &HashMap<Vec<u8>, Vec<usize>>,
        redefined: bool,
    ) {
        if list.word.started {
            return;
        }
        list.word.started = true;
        let recognized =
            matches!(list.slot, ScriptSlot::Next | ScriptSlot::Operand) && !list.target;
        if depth >= DEPTH {
            // (a script a shell reads deeper than the reading follows: its
            // placeholders are refused)
            list.word.beyond = recognized && seen;
            return;
        }
        list.word.reparse = Some(Script::new(depth + 1, seen, taint, recognized, redefined));
    }

    /// Feeds the scripts reading the current word again with a byte.
    fn feed(list: &mut List, b: u8) {
        if let Some(script) = list.word.reparse.as_mut() {
            script.reader.byte(b);
        }
        if let Some(script) = list.script.as_mut() {
            script.reader.byte(b);
        }
    }

    /// The current word holds an expansion; `unknown`: outside quotes (it
    /// gives any number of arguments).
    fn mark_expansion(&mut self, unknown: bool) {
        self.mark_expansion_fed(unknown, true);
    }

    /// [`mark_expansion`](Self::mark_expansion); `feed`: the readers of the
    /// word get a word for its result now (a `${...}` gives them its result
    /// when it ends, [`close_brace`](Self::close_brace)).
    fn mark_expansion_fed(&mut self, unknown: bool, feed: bool) {
        let depth = self.depth;
        if let Some(list) = Self::top_list_in(&mut self.frames) {
            Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
            let word = &mut list.word;
            word.value_at.get_or_insert(word.text.len());
            word.expansion = true;
            word.unknown |= unknown;
            // (read again, the expansion's result: a word)
            if feed {
                Self::feed(list, b'x');
            }
        }
    }

    /// The `${...}` being read ends: without a placeholder in its word, its
    /// result is a word for the readers of the word.
    fn close_brace(&mut self) {
        if let Some(Frame::Brace { forwarded, .. }) = self.frames.pop()
            && !forwarded
            && let Some(list) = self.top_list()
        {
            Self::feed(list, b'x');
        }
    }

    /// A `${...}` expands variable `name`; `indirect`: `${!name}`, whose
    /// value names the variable read (a subscript in it is arithmetic).
    fn brace_ref(&mut self, name: Vec<u8>, indirect: bool) {
        if indirect {
            let tainted = self.tainted(std::slice::from_ref(&name));
            self.restrict(&tainted, &Restriction::Harmless(EVALUATED));
        }
        self.add_ref(name);
    }

    /// The current word expands variable `name`.
    fn add_ref(&mut self, name: Vec<u8>) {
        if self
            .frames
            .iter()
            .any(|f| matches!(f, Frame::Arithmetic { .. }))
        {
            let tainted = self.tainted(std::slice::from_ref(&name));
            self.restrict(&tainted, &Restriction::Harmless(ARITHMETIC));
        }
        if let Some(list) = self.top_list() {
            list.word.refs.push(name);
        }
    }

    /// Whether the innermost frame is outside quotes.
    fn unquoted(&self) -> bool {
        matches!(
            self.frames.last(),
            Some(Frame::List(_) | Frame::Brace { quoted: false, .. } | Frame::Arithmetic { .. })
        )
    }

    /// A byte of the current word's text.
    fn word_byte(&mut self, b: u8) {
        let depth = self.depth;
        // (a `${...}` word is the expansion's, never the word's own text)
        let in_brace = self.in_brace_word();
        if let Some(list) = Self::top_list_in(&mut self.frames) {
            if in_brace {
                Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
                return;
            }
            Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
            list.word.text.push(b);
            Self::feed(list, b);
            // `su --command=...`: the script is the rest of the word
            if matches!(list.slot, ScriptSlot::Options | ScriptSlot::UserOptions)
                && list.word.value_at.is_none()
                && list.word.text == b"--command="
            {
                if depth < DEPTH {
                    list.word.reparse = Some(Script::new(
                        depth + 1,
                        self.seen,
                        &self.taint,
                        true,
                        self.redefined,
                    ));
                } else {
                    list.word.beyond = self.seen;
                }
            }
        }
    }

    /// The current word holds a quote or an escape.
    fn word_quoted(&mut self) {
        let depth = self.depth;
        if let Some(list) = Self::top_list_in(&mut self.frames) {
            Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
            list.word.quoted = true;
        }
    }

    /// The `$NAME` being read ends.
    fn end_dollar_name(&mut self) {
        if let Some(name) = self.dollar_name.take() {
            self.add_ref(name);
        }
    }

    fn byte(&mut self, b: u8) {
        self.set_next(Next::Byte(b));
        if matches!(b, b'\'' | b'"' | b'`') {
            self.dirty_tails();
        }
        if let Some(name) = self.dollar_name.as_mut() {
            if is_name(b) {
                name.push(b);
                return;
            }
            self.end_dollar_name();
        }
        let literal = matches!(
            self.frames.last(),
            Some(
                Frame::Single
                    | Frame::Comment
                    | Frame::Body {
                        here: HereDoc { quoted: true, .. },
                        ..
                    }
            )
        );
        if std::mem::take(&mut self.escaped) {
            let continuation =
                b == b'\n' && !matches!(self.frames.last(), Some(Frame::DollarSingle));
            if continuation {
                // a line continuation: nothing (the state before it goes on)
                return;
            }
            if std::mem::take(&mut self.dollar) {
                // `$\x`: a plain `$`
                self.word_byte(b'$');
            }
            self.escaped_byte(b);
            return;
        }
        if self.dollar && b == b'\\' && !literal {
            // (`$\<newline>(` is `$(`: the `$` waits for the next byte)
            self.escaped = true;
            return;
        }
        if std::mem::take(&mut self.dollar) && self.after_dollar(b) {
            return;
        }
        match self.frames.last_mut() {
            Some(Frame::Comment) => {
                // (inside backquotes, the closing backquote ends it too:
                // the shells cut the backquotes' text first)
                let backquote = b == b'`'
                    && matches!(
                        self.frames.iter().rev().nth(1),
                        Some(Frame::List(List {
                            kind: ListKind::Backquote { .. },
                            ..
                        }))
                    );
                if b == b'\n' || backquote {
                    self.frames.pop();
                    self.list_byte(b);
                }
            }
            Some(Frame::Body { .. }) => self.body_byte(b),
            Some(Frame::Single) => {
                if b == b'\'' {
                    self.frames.pop();
                } else {
                    self.word_byte(b);
                }
            }
            Some(Frame::DollarSingle) => match b {
                b'\\' => self.escaped = true,
                b'\'' => {
                    self.frames.pop();
                }
                _ => self.word_byte(b),
            },
            Some(Frame::Double { .. }) => match b {
                b'"' => {
                    self.frames.pop();
                }
                b'\\' => self.escaped = true,
                b'$' => self.dollar = true,
                b'`' => {
                    self.mark_expansion(false);
                    self.frames
                        .push(Frame::List(List::new(ListKind::Backquote { level: 0 })));
                }
                _ => self.word_byte(b),
            },
            Some(Frame::Brace { .. }) => self.brace_byte(b),
            Some(Frame::Arithmetic { .. }) => self.arithmetic_byte(b),
            Some(Frame::List(_)) | None => self.list_byte(b),
        }
    }

    /// The byte after a `\`.
    fn escaped_byte(&mut self, b: u8) {
        if let Some(Frame::Body { line, .. }) = self.frames.last_mut() {
            // (in a body, `\` stays before other characters)
            if !matches!(b, b'$' | b'`' | b'\\') {
                line.push(Some(b'\\'));
            }
            line.push(Some(b));
            return;
        }
        let in_backquote = self.frames.iter().any(|f| {
            matches!(
                f,
                Frame::List(List {
                    kind: ListKind::Backquote { .. },
                    ..
                })
            )
        });
        let level = match self.frames.last() {
            Some(Frame::List(List {
                kind: ListKind::Backquote { level },
                ..
            })) => Some(*level),
            // (inside backquotes, the first reading takes `\$`, `\\` and
            // `` \` `` out of the double quotes too)
            Some(Frame::Double { .. }) if in_backquote => Some(0),
            _ => None,
        };
        match (level, b) {
            (Some(level), b'`') => {
                if level > 0 && matches!(self.frames.last(), Some(Frame::List(_))) {
                    self.end_command();
                    self.frames.pop();
                } else {
                    self.mark_expansion(true);
                    self.frames.push(Frame::List(List::new(ListKind::Backquote {
                        level: level + 1,
                    })));
                }
            }
            (Some(_), b'$') => self.dollar = true,
            (Some(_), b'\\') => self.escaped = true,
            _ => {
                if b == b'"' && self.backquote_in_double() {
                    // (bash reads a quote there, dash a `"`)
                    self.drift.get_or_insert(QUOTE_IN_BACKQUOTES);
                }
                if let Some(Frame::List(list)) = self.frames.last_mut() {
                    list.prev = 0;
                    list.opened = false;
                    list.here = false;
                }
                self.word_quoted();
                // (inside double quotes `\` stays before other characters)
                let keeps_backslash = matches!(self.frames.last(), Some(Frame::Double { .. }))
                    && !matches!(b, b'$' | b'`' | b'"' | b'\\');
                if keeps_backslash {
                    self.word_byte(b'\\');
                }
                self.word_byte(b);
            }
        }
    }

    /// The byte after a `$`; whether it was taken by the expansion.
    fn after_dollar(&mut self, b: u8) -> bool {
        let quoted = !self.unquoted();
        if let Some(Frame::Body { line, .. }) = self.frames.last_mut() {
            // (a body's expansions: their result is data)
            line.push(Some(b'$'));
            if b != b'\n' {
                line.push(Some(b));
                return true;
            }
            return false;
        }
        match b {
            b'{' => {
                self.mark_expansion_fed(!quoted, false);
                self.frames.push(Frame::Brace {
                    quoted,
                    stage: BraceStage::Start,
                    depth: 0,
                    name: Vec::new(),
                    array: Vec::new(),
                    arithmetic: false,
                    evaluated: false,
                    indirect: false,
                    word: Vec::new(),
                    forwarded: false,
                });
            }
            b'(' => {
                self.mark_expansion(!quoted);
                self.frames
                    .push(Frame::List(List::new(ListKind::Substitution)));
            }
            b'[' => {
                self.mark_expansion(!quoted);
                self.frames.push(Frame::Arithmetic {
                    depth: 0,
                    bracket: true,
                });
            }
            b'\'' if !quoted => {
                // dash reads `$` then a single-quoted string: from here on
                // the shells may read the template differently
                self.drift.get_or_insert("after $'...'");
                self.word_quoted();
                self.frames.push(Frame::DollarSingle);
            }
            // `$"..."`: a double-quoted string (translated by bash)
            b'"' if !quoted => {
                self.word_quoted();
                self.frames.push(Frame::Double { in_brace: false });
            }
            // the special parameters: a status, a process, a count, flags,
            // never data
            b'?' | b'!' | b'$' | b'#' | b'-' => self.word_byte(b'0'),
            _ if b.is_ascii_digit() || b"@*".contains(&b) => self.mark_expansion(!quoted),
            _ if is_name(b) => {
                self.mark_expansion(!quoted);
                self.dollar_name = Some(vec![b]);
            }
            _ => {
                // a plain `$`
                self.word_byte(b'$');
                return false;
            }
        }
        true
    }

    fn brace_byte(&mut self, b: u8) {
        let Some(Frame::Brace {
            quoted,
            stage,
            depth,
            name,
            array,
            evaluated: is_evaluated,
            indirect,
            arithmetic,
            word,
            ..
        }) = self.frames.last_mut()
        else {
            return;
        };
        let quoted = *quoted;
        if *arithmetic && *stage == BraceStage::Word && b != b'}' {
            word.push(b);
        }
        match *stage {
            BraceStage::Start => match b {
                b'}' => {
                    self.close_brace();
                }
                b'!' => {
                    *stage = BraceStage::Name;
                    *is_evaluated = true;
                    *indirect = true;
                }
                b' ' | b'\t' | b'\n' | b'|' => {
                    // bash 5.3's `${ command; }`
                    *stage = BraceStage::Word;
                    self.drift
                        .get_or_insert("after a ${ command; } substitution");
                }
                _ => {
                    *stage = BraceStage::Name;
                    if b != b'#' {
                        name.push(b);
                    }
                }
            },
            BraceStage::Name => {
                let indirect = *indirect;
                match b {
                    b'}' => {
                        let name = std::mem::take(name);
                        self.close_brace();
                        self.brace_ref(name, indirect);
                    }
                    b':' => *stage = BraceStage::Colon,
                    b'[' => {
                        *stage = BraceStage::Subscript;
                        let n = std::mem::take(name);
                        array.clone_from(&n);
                        self.brace_ref(n, indirect);
                    }
                    b'=' => {
                        *stage = BraceStage::Word;
                        *is_evaluated |= evaluated(name);
                        let n = std::mem::take(name);
                        self.brace_ref(n, indirect);
                    }
                    _ if is_name(b) => name.push(b),
                    _ => {
                        *stage = BraceStage::Word;
                        let n = std::mem::take(name);
                        // (after a subscript: the array's, `${X[0]@P}`)
                        let n = if n.is_empty() {
                            std::mem::take(array)
                        } else {
                            n
                        };
                        // bash's `${X@P}` runs the value's `$( )` (prompt
                        // expansion), `@E` reads its escapes, `@A` / `@K`
                        // quote it for a later `eval`: evaluating
                        let operator = b == b'@';
                        self.brace_ref(n, indirect || operator);
                        self.brace_word_byte(b, quoted);
                    }
                }
            }
            BraceStage::Subscript => {
                if b == b']' {
                    *stage = BraceStage::Name;
                    // (an identifier in a subscript is arithmetic)
                    let sub = std::mem::take(name);
                    let tainted = self.tainted(&identifiers(&sub));
                    self.restrict(&tainted, &Restriction::Harmless("an array subscript"));
                } else {
                    name.push(b);
                }
            }
            BraceStage::Colon if b == b'}' => {
                // `${X:}`, `${X:%P%}`: its end
                let n = std::mem::take(name);
                let indirect = *indirect;
                self.close_brace();
                self.brace_ref(n, indirect);
            }
            BraceStage::Colon => {
                *stage = BraceStage::Word;
                if b == b'=' {
                    *is_evaluated |= evaluated(name);
                }
                let n = std::mem::take(name);
                let offset = !matches!(b, b'-' | b'=' | b'?' | b'+');
                if offset {
                    *arithmetic = true;
                    word.push(b);
                }
                let indirect = *indirect;
                self.brace_ref(n, indirect);
                if offset {
                    self.brace_word_byte(b, quoted);
                }
            }
            BraceStage::Word => {
                if b == b'}' {
                    if *depth == 0 {
                        // (an offset's identifiers are variables)
                        let text = std::mem::take(word);
                        self.close_brace();
                        let tainted = self.tainted(&identifiers(&text));
                        self.restrict(&tainted, &Restriction::Harmless(ARITHMETIC));
                    } else {
                        *depth -= 1;
                        self.word_byte(b);
                    }
                    return;
                }
                if b == b'{' {
                    *depth += 1;
                }
                self.brace_word_byte(b, quoted);
            }
        }
    }

    /// A byte of a `${...}` operator's word.
    fn brace_word_byte(&mut self, b: u8, quoted: bool) {
        if quoted && b == b'\'' {
            // bash reads it as a quote when it looks for the `}`, dash
            // does not
            self.drift
                .get_or_insert("after a single quote in a double-quoted ${...}");
        }
        match b {
            b'"' => {
                if self.backquote_in_double() {
                    self.drift.get_or_insert(QUOTE_IN_BACKQUOTES);
                }
                self.word_quoted();
                self.frames.push(Frame::Double { in_brace: quoted });
            }
            b'\'' if !quoted => {
                self.word_quoted();
                self.frames.push(Frame::Single);
            }
            b'\\' => self.escaped = true,
            b'$' => self.dollar = true,
            b'`' => {
                self.mark_expansion(!quoted);
                self.frames
                    .push(Frame::List(List::new(ListKind::Backquote { level: 0 })));
            }
            _ => self.word_byte(b),
        }
    }

    /// A byte of arithmetic: identifiers are variables read by name.
    fn arithmetic_byte(&mut self, b: u8) {
        if is_name(b) && !(self.arith_name.is_empty() && b.is_ascii_digit()) {
            self.arith_name.push(b);
            return;
        }
        if !self.arith_name.is_empty() {
            let name = std::mem::take(&mut self.arith_name);
            let tainted = self.tainted(&[name]);
            self.restrict(&tainted, &Restriction::Harmless(ARITHMETIC));
        }
        let Some(Frame::Arithmetic { depth, bracket }) = self.frames.last_mut() else {
            return;
        };
        match b {
            b'(' => *depth += 1,
            b')' if !*bracket => {
                *depth = depth.saturating_sub(1);
                if *depth == 0 {
                    self.frames.pop();
                }
            }
            b']' if *bracket => {
                self.frames.pop();
            }
            b'$' => self.dollar = true,
            b'\\' => self.escaped = true,
            b'`' => {
                self.mark_expansion(false);
                self.frames
                    .push(Frame::List(List::new(ListKind::Backquote { level: 0 })));
            }
            _ => {}
        }
    }

    /// A byte of a here-document's body.
    fn body_byte(&mut self, b: u8) {
        let Some(Frame::Body {
            here,
            line,
            holders,
        }) = self.frames.last_mut()
        else {
            return;
        };
        match b {
            b'\\' if !here.quoted => {
                self.escaped = true;
                return;
            }
            b'$' if !here.quoted => {
                self.dollar = true;
                return;
            }
            b'\n' => {}
            _ => {
                line.push(Some(b));
                return;
            }
        }
        let text: Vec<u8> = line.iter().map(|c| c.unwrap_or(0)).collect();
        let start = if here.strip {
            text.iter().position(|&c| c != b'\t').unwrap_or(text.len())
        } else {
            0
        };
        let end = holders.is_empty() && text[start..] == here.delimiter[..];
        let here = here.clone();
        let line = std::mem::take(line);
        let holders = std::mem::take(holders);
        self.end_body_line(&here, &line, &holders);
        if end {
            self.frames.pop();
            self.start_body();
        }
    }

    /// The restrictions of the placeholders on a body's line.
    fn end_body_line(&mut self, here: &HereDoc, line: &[Option<u8>], holders: &[(usize, usize)]) {
        let alone = holders.len() == 1;
        for &(place, at) in holders {
            let text = |part: &[Option<u8>]| part.iter().map(|c| c.unwrap_or(0)).collect();
            let (before, after) = if alone {
                (Some(text(&line[..at])), Some(text(&line[at + 1..])))
            } else {
                (None, None)
            };
            self.restrict(
                &[place],
                &Restriction::HereDoc {
                    delimiter: here.delimiter.clone(),
                    strip: here.strip,
                    before,
                    after,
                },
            );
        }
    }

    /// The next pending here-document's body starts.
    fn start_body(&mut self) {
        if !self.pending.is_empty() {
            let here = self.pending.remove(0);
            self.frames.push(Frame::Body {
                here,
                line: Vec::new(),
                holders: Vec::new(),
            });
        }
    }

    fn list_byte(&mut self, b: u8) {
        let depth = self.depth;
        let Some(Frame::List(list)) = self.frames.last_mut() else {
            return;
        };
        let (prev, opened) = (list.prev, list.opened);
        list.opened = false;
        list.prev = 0;
        if std::mem::take(&mut list.here) {
            if b == b'<' {
                // `<<<`: a here-string, a word
                list.delimiter = None;
                list.here_string = true;
                list.prev = b'<';
                return;
            } else if b == b'-' {
                list.delimiter = Some(true);
                return;
            }
        }
        match b {
            b' ' | b'\t' => self.end_word(),
            b'\n' => {
                self.end_command();
                self.set_prev(b);
                self.start_body();
            }
            b';' => {
                self.end_command();
                self.set_prev(b);
            }
            b'&' => {
                if matches!(prev, b'<' | b'>') {
                    // `>&2`: a duplication, its target next
                    list.target = true;
                    list.duplication = true;
                } else {
                    self.end_command();
                }
                self.set_prev(b);
            }
            b'|' => {
                // (`>|`: a redirection, its target next)
                if prev != b'>' {
                    self.end_command();
                }
                self.set_prev(b);
            }
            b'<' | b'>' => {
                // (`2>`: the digits are the descriptor)
                let word = &list.word;
                let descriptor = word.started
                    && word.value_at.is_none()
                    && !word.text.is_empty()
                    && word.text.iter().all(u8::is_ascii_digit);
                if descriptor {
                    list.word = Word::default();
                } else if !matches!(prev, b'<' | b'>') {
                    self.end_word();
                }
                let Some(Frame::List(list)) = self.frames.last_mut() else {
                    return;
                };
                if b == b'<' && prev == b'<' {
                    list.here = true;
                    list.delimiter = Some(false);
                }
                list.target = true;
                list.duplication = false;
                self.set_prev(b);
            }
            b'(' => {
                let substitution = list.kind == ListKind::Substitution;
                let extglob = list.word.started
                    && matches!(
                        list.word.text.last(),
                        Some(b'@' | b'!' | b'*' | b'+' | b'?')
                    );
                if extglob {
                    // bash's `@(a|b)`: a pattern, its `|` and `#` no operators
                    self.drift
                        .get_or_insert("after an extended glob (@( ), !( )...)");
                }
                if matches!(prev, b'<' | b'>') {
                    // bash's and busybox's `<( )`: a word, not a redirection
                    self.drift
                        .get_or_insert("after a process substitution (<( ), >( ))");
                }
                if opened && substitution {
                    // `$((`: arithmetic
                    self.frames.pop();
                    self.frames.push(Frame::Arithmetic {
                        depth: 2,
                        bracket: false,
                    });
                    return;
                }
                if prev == b'(' {
                    // `((`: arithmetic
                    if let Some(Frame::List(list)) = self.frames.last_mut() {
                        list.parens = list.parens.saturating_sub(1);
                    }
                    self.frames.push(Frame::Arithmetic {
                        depth: 2,
                        bracket: false,
                    });
                    return;
                }
                // `NAME ()` / `NAME()`: a function's definition
                let defines = self.name_alone
                    || matches!(self.frames.last(), Some(Frame::List(list))
                        if list.command_pos
                            && list.word.started
                            && !list.word.text.is_empty()
                            && !assignment_prefix(&list.word.text));
                self.redefined |= defines;
                self.end_command();
                if let Some(Frame::List(list)) = self.frames.last_mut() {
                    list.parens += 1;
                }
                self.set_prev(b);
            }
            b')' => {
                self.end_command();
                let Some(Frame::List(list)) = self.frames.last_mut() else {
                    return;
                };
                if list.parens > 0 {
                    list.parens -= 1;
                } else if list.cases > 0 {
                    // a `case` pattern's end
                } else if list.kind == ListKind::Substitution {
                    self.frames.pop();
                    return;
                }
                self.set_prev(b);
            }
            b'`' => {
                if matches!(list.kind, ListKind::Backquote { .. }) {
                    self.end_command();
                    self.frames.pop();
                } else {
                    self.mark_expansion(true);
                    self.frames
                        .push(Frame::List(List::new(ListKind::Backquote { level: 0 })));
                }
            }
            b'\'' => {
                self.word_quoted();
                self.frames.push(Frame::Single);
            }
            b'"' => {
                if self.backquote_in_double() {
                    self.drift.get_or_insert(QUOTE_IN_BACKQUOTES);
                }
                self.word_quoted();
                self.frames.push(Frame::Double { in_brace: false });
            }
            b'\\' => self.escaped = true,
            b'$' => {
                Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
                self.dollar = true;
            }
            b'#' if !list.word.started => {
                if prev == b')' {
                    // (`a=(x)#`, `@(x)#`: bash reads no comment there)
                    self.drift.get_or_insert("after a # right after a )");
                }
                self.frames.push(Frame::Comment);
            }
            b'{' => {
                Self::start_word(list, depth, self.seen, &self.taint, self.redefined);
                list.word.brace = true;
                self.word_byte(b);
            }
            _ => self.word_byte(b),
        }
    }

    fn set_prev(&mut self, b: u8) {
        if let Some(Frame::List(list)) = self.frames.last_mut() {
            list.prev = b;
        }
    }

    /// The end of a word of the innermost list: its checks.
    fn end_word(&mut self) {
        self.end_dollar_name();
        let redefined = self.redefined;
        let Some(list) = self.top_list() else {
            return;
        };
        let mut word = std::mem::take(&mut list.word);
        if !word.started {
            return;
        }
        self.name_alone = false;
        let Some(list) = self.top_list() else {
            return;
        };
        let command = list.command;
        let target = std::mem::take(&mut list.target);
        let duplication = std::mem::take(&mut list.duplication);
        let has_value = word.value_at.is_some();
        let text = std::mem::take(&mut word.text);
        // `dirname`'s operand in a substitution read again as a script: its
        // output is the value's directory alone (`sh -c "cd $(dirname
        // %ROM%) && emu"`), when the word is the placeholder alone, one
        // argument, its first operand; else the generic rule
        if !list.command_pos && list.dirname == Dirname::Operand {
            let option = !has_value && text.starts_with(b"-");
            let operand = word.occurrences.len() == 1
                && text.is_empty()
                && word.refs.is_empty()
                && !word.unknown;
            let restriction = if word.pasted && operand && !target && !redefined {
                Some(Restriction::HarmlessDirectory(
                    "a directory dirname gives a script read again",
                ))
            } else {
                word.pasted.then_some(Restriction::Harmless(PASTED))
            };
            if !option && !target {
                list.dirname = Dirname::Done;
            }
            if let Some(restriction) = restriction {
                self.restrict(&word.occurrences, &restriction);
            }
        } else if word.pasted {
            self.restrict(&word.occurrences, &Restriction::Harmless(PASTED));
        }
        // the word read again
        if let Some(script) = word.reparse.take() {
            let option = script.recognized
                && !has_value
                && (text.starts_with(b"-") || text.starts_with(b"+"))
                && text.len() > 1;
            let list = self.top_list().expect("a list");
            if option {
                // `bash -c -e "..."`, `-o NAME`, `--`: the script is later
                if text == b"--" {
                    list.slot = ScriptSlot::Operand;
                } else if list.slot == ScriptSlot::Next {
                    list.skip_next = takes_argument(&text);
                }
            } else if script.recognized {
                if std::mem::take(&mut list.skip_next) {
                    // `-o NAME`'s name
                } else {
                    list.slot = ScriptSlot::None;
                    self.merge(script);
                }
            } else if !matches!(command, Command::Script(_)) {
                self.merge(script);
            }
        }
        let Some(list) = self.top_list() else {
            return;
        };
        if let Some(script) = list.script.as_mut() {
            // (the arguments of `eval` are joined by spaces)
            script.reader.byte(b' ');
        }
        if target {
            if std::mem::take(&mut list.here_string) {
                list.redirected.extend(word.occurrences.iter().copied());
            }
            if let Some(strip) = list.delimiter.take() {
                self.pending.push(HereDoc {
                    delimiter: text,
                    strip,
                    quoted: word.quoted,
                });
            }
            if duplication {
                self.restrict(&word.occurrences, &Restriction::Harmless(DUPLICATED));
            }
            return;
        }
        let literal = &text[..word.value_at.unwrap_or(text.len())];
        // its leading name: alone, or before `=`, `+=`, `[`
        let name_len = match literal.first() {
            Some(c) if c.is_ascii_alphabetic() || *c == b'_' => {
                literal.iter().take_while(|&&c| is_name(c)).count()
            }
            _ => 0,
        };
        let after = &literal[name_len..];
        let assignment = name_len > 0 && (after.starts_with(b"=") || after.starts_with(b"+="));
        let element = name_len > 0 && after.starts_with(b"[");
        let name = text[..name_len].to_vec();
        let occurrences = word.occurrences.clone();
        let refs = word.refs.clone();
        let mut carried = occurrences.clone();
        carried.extend(self.tainted(&refs));
        let mut restrictions: Vec<(Vec<usize>, Restriction)> = Vec::new();
        let list = self.top_list().expect("a list");
        // assignments: the variable carries its placeholders
        let assigning = assignment
            && (list.command_pos || matches!(command, Command::Assigning | Command::Declaring));
        if assigning {
            // (a literal value: what `$NAME` runs as a command)
            let literal = &text[name_len..];
            match literal.strip_prefix(b"=") {
                // (`a=` or `a=(b c)`, an array: no command name known)
                Some(value) if !has_value && !word.quoted && !value.is_empty() => {
                    self.literals.insert(name.clone(), value.to_vec());
                }
                _ => {
                    self.literals.remove(&name);
                }
            }
            if evaluated(&name) {
                let mut evaluated_from = carried.clone();
                // (`OPTIND=n`: the variable `n` read as a number)
                evaluated_from.extend(self.tainted(&identifiers(&text[name_len..])));
                restrictions.push((evaluated_from, Restriction::Harmless(EVALUATED)));
            }
            self.taint_with(name.clone(), carried.clone());
        }
        // array elements: the subscript is arithmetic
        let compound =
            text.starts_with(b"[") && (contains(&text, b"]=") || contains(&text, b"]+="));
        if element || compound {
            restrictions.push((carried.clone(), Restriction::Harmless("an array element")));
            if let Some(sub) = subscript(&text) {
                let tainted = self.tainted(&identifiers(sub));
                restrictions.push((tainted, Restriction::Harmless("an array subscript")));
            }
        }
        let list = self.top_list().expect("a list");
        // the command's arguments
        if !list.command_pos && command != Command::Other {
            list.args.push(Arg {
                text: text.clone(),
                occurrences: occurrences.clone(),
                refs: refs.clone(),
                pinned: !occurrences.is_empty() || word.expansion,
                unknown: word.unknown,
            });
        }
        // export / readonly / declare: a name position, a brace expansion
        if matches!(command, Command::Assigning | Command::Declaring) && !list.command_pos {
            let eq = text.iter().position(|&c| c == b'=');
            let in_name: Vec<usize> = occurrences
                .iter()
                .zip(&word.positions)
                .filter(|&(_, &at)| eq.is_none_or(|eq| at <= eq))
                .map(|(&i, _)| i)
                .collect();
            if !in_name.is_empty() {
                restrictions.push((
                    in_name,
                    Restriction::VariableName("an export, readonly or declare name"),
                ));
            }
            if word.brace && has_value {
                restrictions.push((
                    occurrences.clone(),
                    Restriction::Harmless("an export or declare argument with a brace expansion"),
                ));
            }
        }
        // the inner shell's options, a runner's arguments
        if !list.command_pos {
            let argument = Argument {
                text: &text,
                has_value,
                nonpath: word.nonpath,
                value_at: word.value_at,
                occurrences: &occurrences,
                refs: &refs,
            };
            self.argument_word(&argument, &mut restrictions);
        }
        // `$L` alone, the template having set `L=let`: `let`
        let literal_command = match &refs[..] {
            [name] if has_value && occurrences.is_empty() && text.is_empty() => {
                self.literals.get(name).cloned()
            }
            _ => None,
        };
        let (text, has_value) = match literal_command {
            Some(command) => (command, false),
            None => (text, has_value),
        };
        let list = self.top_list().expect("a list");
        if !has_value && RESERVED_PREFIXES.contains(&&text[..]) && list.command_pos {
            list.after_prefix = text == b"time";
        } else if list.command_pos && !assignment && !element {
            if has_value {
                if word.nonpath {
                    restrictions.push((
                        occurrences.clone(),
                        Restriction::Command("a command named by a placeholder that is no path"),
                    ));
                }
                restrictions.push((
                    self.tainted(&refs),
                    Restriction::Command("a command named by a variable holding a placeholder"),
                ));
                let shell = shell_variable(&text, has_value, &occurrences, &refs);
                let list = self.top_list().expect("a list");
                // (an unquoted expansion alone may give no word: the next
                // one is the command then, `${a} eval x`; `$SHELL -c` is a
                // shell's)
                list.command_pos = text.is_empty() && word.unknown && !shell;
                if shell {
                    self.check_shell(&text, has_value, shell);
                }
            } else if !(list.after_prefix && text.starts_with(b"-")) {
                list.command_pos = false;
                list.after_prefix = false;
                let base = text.rsplit(|&c| c == b'/').next().unwrap_or(&text).to_vec();
                match &base[..] {
                    b"command" | b"builtin" => {
                        list.command_pos = true;
                        list.after_prefix = true;
                    }
                    b"case" => list.cases += 1,
                    b"esac" => list.cases = list.cases.saturating_sub(1),
                    b"export" | b"readonly" => list.command = Command::Assigning,
                    b"test" | b"[" => list.command = Command::Test,
                    b"[[" => list.command = Command::Conditional,
                    b"wait" => list.command = Command::Wait,
                    b"printf" => list.command = Command::Printf,
                    b"dirname" if list.dirname == Dirname::None => {
                        list.dirname = Dirname::Operand;
                    }
                    b"let" => list.command = Command::Let,
                    b"for" | b"select" => list.command = Command::For,
                    _ if NAME_COMMANDS.contains(&&base[..]) => list.command = Command::Names,
                    _ if DECLARING_COMMANDS.contains(&&base[..]) => {
                        list.command = Command::Declaring;
                    }
                    _ if SCRIPT_COMMANDS.contains(&&base[..]) => {
                        list.command = Command::Script(match &base[..] {
                            b"eval" => ScriptKind::Eval,
                            b"trap" => ScriptKind::Trap,
                            _ => ScriptKind::Other,
                        });
                        if self.depth < DEPTH {
                            let script = Script::new(
                                self.depth + 1,
                                self.seen,
                                &self.taint,
                                true,
                                self.redefined,
                            );
                            let list = self.top_list().expect("a list");
                            list.script = Some(script);
                        } else {
                            let seen = self.seen;
                            let list = self.top_list().expect("a list");
                            list.beyond = seen;
                        }
                    }
                    _ => {
                        if let Some(runner) = RunnerState::named(&base) {
                            list.runner = Some(runner);
                            list.rereads = runner.runner().name == b"watch";
                        }
                    }
                }
                self.check_shell(&text, false, false);
                // (a definition, or a command found elsewhere: `dirname`
                // may not be the program any more)
                self.name_alone = true;
                if matches!(&base[..], b"function" | b"alias" | b"hash" | b"enable") {
                    self.redefined = true;
                }
            }
        }
        for (occurrences, restriction) in restrictions {
            self.restrict(&occurrences, &restriction);
        }
    }

    /// A word after the command's name: the inner shell's options, a
    /// runner's options, operands and program.
    fn argument_word(
        &mut self,
        word: &Argument<'_>,
        restrictions: &mut Vec<(Vec<usize>, Restriction)>,
    ) {
        let Argument {
            text, has_value, ..
        } = *word;
        let Some(list) = self.top_list() else {
            return;
        };
        if list.rereads && (has_value || !word.refs.is_empty()) {
            // (`watch`: its arguments joined are read again by `sh -c`)
            let mut all = word.occurrences.to_vec();
            all.extend(self.tainted(word.refs));
            restrictions.push((all, Restriction::Harmless("a script watch runs")));
        }
        let list = self.top_list().expect("a list");
        match list.slot {
            ScriptSlot::Applet => {
                list.slot = if !has_value && SHELLS.contains(&text) {
                    ScriptSlot::Options
                } else {
                    ScriptSlot::None
                };
                // (`busybox env`, `busybox timeout 5`: the applet runs the
                // program its arguments name)
                if !has_value && let Some(runner) = RunnerState::named(text) {
                    list.runner = Some(runner);
                    list.rereads = runner.runner().name == b"watch";
                    return;
                }
            }
            ScriptSlot::Options | ScriptSlot::UserOptions => {
                if std::mem::take(&mut list.skip_next) {
                    // an option's argument (`-o pipefail`, `--rcfile FILE`)
                } else if !has_value && is_script_option(text) {
                    list.slot = ScriptSlot::Next;
                    // (`-oc NAME script`: the option's argument first)
                    list.skip_next = takes_argument(text);
                } else if !has_value && takes_argument(text) {
                    list.skip_next = true;
                } else if (has_value || !(text.starts_with(b"-") || text.starts_with(b"+")))
                    && list.slot == ScriptSlot::Options
                {
                    // `bash ~/launch.sh -c x`: a script file, its arguments
                    list.slot = ScriptSlot::None;
                }
            }
            _ => {}
        }
        // a program run by another (`exec %GAMENAME%`, `env X=1 %X%`,
        // `nice -n 5 ionice -c 3 sh -c ...`)
        let Some(mut state) = list.runner else {
            return;
        };
        let runner = state.runner();
        if std::mem::take(&mut list.skip_next) {
            // a runner option's argument
            return;
        }
        if std::mem::take(&mut state.split_next) {
            list.runner = Some(state);
            self.split_string(word, restrictions);
            return;
        }
        let option = !has_value
            && !state.options_done
            && text.starts_with(b"-")
            && (text.len() > 1 || runner.name == b"env");
        if option {
            if text == b"--" {
                state.options_done = true;
            } else if runner.name == b"env" && text == b"--split-string" {
                state.split_next = true;
            } else if runner.name == b"env"
                && let Some(rest) = text
                    .strip_prefix(b"--split-string=")
                    .or_else(|| env_split_string(text))
            {
                if rest.is_empty() {
                    // (`-S`, `-iS`: the next word)
                    state.split_next = true;
                    list.runner = Some(state);
                    return;
                }
                list.runner = Some(state);
                let split = Argument {
                    text: rest,
                    has_value: false,
                    nonpath: false,
                    value_at: None,
                    occurrences: &[],
                    refs: &[],
                };
                self.split_string(&split, restrictions);
                return;
            } else {
                // (`watch -x`: the program run directly)
                let exec = text == b"--exec" || (!text.starts_with(b"--") && text.contains(&b'x'));
                if runner.name == b"watch" && exec {
                    list.rereads = false;
                }
                list.skip_next = runner_option_takes_next(runner, text);
            }
            list.runner = Some(state);
            return;
        }
        let assignment = !has_value
            && !state.options_done
            && matches!(runner.name, b"env" | b"sudo")
            && assignment_prefix(text);
        if assignment {
            // `env X=1 ...`
            list.runner = Some(state);
            return;
        }
        if state.operands > 0 {
            // `timeout 5`, `flock FILE`, `chroot DIR`
            state.operands -= 1;
            state.options_done = true;
            list.runner = Some(state);
            return;
        }
        if runner.name == b"flock" && !has_value && matches!(text, b"-c" | b"--command") {
            // `flock FILE -c SCRIPT`: `sh -c SCRIPT`
            list.runner = None;
            list.slot = ScriptSlot::Next;
            return;
        }
        // the program: another runner, or the end of the runners
        let base = text.rsplit(|&c| c == b'/').next().unwrap_or(text);
        if !has_value && let Some(next) = RunnerState::named(base) {
            list.runner = Some(next);
            list.rereads |= next.runner().name == b"watch";
            return;
        }
        list.runner = None;
        if word.nonpath {
            restrictions.push((
                word.occurrences.to_vec(),
                Restriction::Command("a program named by a placeholder that is no path"),
            ));
        }
        restrictions.push((
            self.tainted(word.refs),
            Restriction::Command("a program named by a variable holding a placeholder"),
        ));
        let shell = shell_variable(text, has_value, word.occurrences, word.refs);
        self.check_shell(text, has_value, shell);
    }

    /// `env -S STRING`: env splits the string into the program and its
    /// arguments.
    fn split_string(
        &mut self,
        word: &Argument<'_>,
        restrictions: &mut Vec<(Vec<usize>, Restriction)>,
    ) {
        if word.has_value || !word.refs.is_empty() {
            // (env reads its own quotes, escapes and `${NAME}` there: not
            // followed; the program it names is not known)
            let mut all = word.occurrences.to_vec();
            all.extend(self.tainted(word.refs));
            restrictions.push((all.clone(), Restriction::Harmless("env -S's command line")));
            if word.value_at == Some(0) && word.nonpath {
                restrictions.push((
                    all,
                    Restriction::Command("a program named by a placeholder that is no path"),
                ));
            }
            if let Some(list) = self.top_list() {
                list.runner = None;
            }
            return;
        }
        for token in word
            .text
            .split(|&c| c == b' ' || c == b'\t')
            .filter(|t| !t.is_empty())
        {
            let token = Argument {
                text: token,
                has_value: false,
                nonpath: false,
                value_at: None,
                occurrences: &[],
                refs: &[],
            };
            self.argument_word(&token, restrictions);
        }
    }

    /// The command word `text` is a shell (`shell`: `$SHELL`): its `-c`
    /// script will be read again.
    fn check_shell(&mut self, text: &[u8], has_value: bool, shell: bool) {
        if shell {
            if let Some(list) = self.top_list() {
                list.slot = ScriptSlot::Options;
            }
            return;
        }
        if has_value {
            return;
        }
        let base = text.rsplit(|&c| c == b'/').next().unwrap_or(text);
        let slot = if matches!(base, b"su" | b"runuser" | b"script") {
            ScriptSlot::UserOptions
        } else if SHELLS.contains(&base) {
            ScriptSlot::Options
        } else if base == b"busybox" {
            ScriptSlot::Applet
        } else {
            return;
        };
        if let Some(list) = self.top_list() {
            list.slot = slot;
        }
    }

    /// A word or a command's arguments were read again: the levels found
    /// there follow the outer occurrences' own (for a recognized script, or
    /// a placeholder inside the template's quotes); a script a shell the
    /// template names reads also gives its restrictions.
    fn merge(&mut self, script: Script) {
        let Script {
            reader,
            map,
            recognized,
        } = script;
        // (a definition in a script the template's shell runs: `eval`)
        self.redefined |= recognized && reader.redefined;
        let inner = reader.finish();
        for (outer, i) in map {
            let Some(found) = inner.get(i) else {
                continue;
            };
            let Some(place) = self.places.get_mut(outer) else {
                continue;
            };
            let quoted = matches!(
                place.levels[place.own].context,
                Context::Double | Context::Single
            );
            if place.merged || !(recognized || quoted) {
                continue;
            }
            place.merged = true;
            let mut levels = found.levels.clone();
            for level in levels.iter_mut().take(found.own + 1) {
                level.recognized = recognized;
            }
            place.levels.extend(levels);
            if recognized {
                for r in &found.restrictions {
                    if !place.restrictions.contains(r) {
                        place.restrictions.push(r.clone());
                    }
                }
            }
        }
    }

    /// The end of a simple command of the innermost list (`;`, `&`, `|`,
    /// a newline, a parenthesis...).
    fn end_command(&mut self) {
        self.end_word();
        self.name_alone = false;
        let Some(list) = self.top_list() else {
            return;
        };
        let command = list.command;
        let args = std::mem::take(&mut list.args);
        let script = list.script.take();
        list.beyond = false;
        let redirected = std::mem::take(&mut list.redirected);
        list.command_pos = true;
        list.after_prefix = false;
        list.runner = None;
        list.rereads = false;
        // (`dirname` only as the first command of a substitution)
        list.dirname = Dirname::Later;
        list.skip_next = false;
        list.command = Command::Other;
        list.slot = ScriptSlot::None;
        list.target = false;
        list.duplication = false;
        list.delimiter = None;
        list.here_string = false;
        if let Some(script) = script {
            self.merge(script);
        }
        match command {
            Command::Test => self.check_test(&args),
            Command::Conditional => self.check_conditional(&args),
            Command::Wait => {
                let mut name_next = false;
                for a in &args {
                    if name_next {
                        self.restrict_arg(a, Restriction::VariableName("wait -p's name"));
                    } else if a.pinned {
                        self.restrict_arg(a, Restriction::Harmless("wait's arguments"));
                    }
                    name_next =
                        !a.pinned && a.text.first() == Some(&b'-') && a.text.contains(&b'p');
                }
            }
            Command::Printf => {
                let mut name: Option<&Arg> = None;
                let mut name_next = false;
                let mut format_seen = false;
                let mut data = Vec::new();
                for a in &args {
                    if name_next {
                        self.restrict_arg(a, Restriction::VariableName("printf -v's name"));
                        name = Some(a);
                        name_next = false;
                    } else if !a.pinned && a.text == b"-v" && !format_seen {
                        name_next = true;
                    } else if !format_seen && !(a.text.starts_with(b"-") && !a.pinned) {
                        format_seen = true;
                        self.restrict_arg(a, Restriction::Harmless("printf's format"));
                    } else if format_seen {
                        data.extend(a.occurrences.iter().copied());
                        data.extend(self.tainted(&a.refs));
                    }
                }
                if let Some(name) = name {
                    self.taint_with(name.text.clone(), data);
                }
            }
            Command::Names => {
                for a in &args {
                    self.restrict_arg(a, Restriction::VariableName("a variable name"));
                    if !a.pinned && !a.text.starts_with(b"-") {
                        if evaluated(&a.text) {
                            self.restrict(&redirected, &Restriction::Harmless(EVALUATED));
                        }
                        self.taint_with(a.text.clone(), redirected.clone());
                    }
                }
            }
            Command::Assigning | Command::Declaring => {
                // the options making the values arithmetic (`-i`), names
                // (`-n`) or arrays a quoted `(...)` assigns (`-a`, `-A`)
                let evaluating: &[u8] = if command == Command::Declaring {
                    b"iaAn"
                } else {
                    b"aA"
                };
                let mut flagged = false;
                for a in &args {
                    let option = !a.pinned
                        && a.text.len() > 1
                        && (a.text.starts_with(b"-") || a.text.starts_with(b"+"));
                    if option {
                        flagged |= a.text[1..].iter().any(|c| evaluating.contains(c));
                    } else if flagged {
                        self.restrict_arg(
                            a,
                            Restriction::Harmless("declare -i, -n, -a or -A (or readonly -a)"),
                        );
                    } else if a.pinned && !a.text.contains(&b'=') {
                        // (a name: its subscript is arithmetic)
                        self.restrict_arg(a, Restriction::VariableName("a declared name"));
                    }
                }
            }
            Command::Let => {
                for a in &args {
                    let mut all = a.occurrences.clone();
                    let mut ids = identifiers(&a.text);
                    ids.extend(a.refs.iter().cloned());
                    all.extend(self.tainted(&ids));
                    self.restrict(&all, &Restriction::Harmless(ARITHMETIC));
                }
            }
            Command::Script(kind) => {
                // `eval`'s arguments, `trap`'s first one: the script read
                // is followed (its levels and restrictions merged); not
                // after an option (`--`, `-p`), nor the others
                let mut followed = kind != ScriptKind::Other;
                for (i, a) in args.iter().enumerate() {
                    if i == 0 && !a.pinned && a.text.starts_with(b"-") {
                        followed = false;
                    }
                    if !(followed && (kind == ScriptKind::Eval || i == 0)) {
                        self.restrict(
                            &a.occurrences,
                            &Restriction::Harmless("a script run again (alias, trap's signals...)"),
                        );
                    }
                    // (where a variable's value lands in the script is not
                    // read: it may be a command)
                    let tainted = self.tainted(&a.refs);
                    self.restrict(
                        &tainted,
                        &Restriction::Command("a variable holding a placeholder run as a script"),
                    );
                }
            }
            Command::For => {
                if let Some((variable, words)) = args.split_first() {
                    let words = words.iter().skip_while(|a| !a.pinned && a.text == b"in");
                    let mut carried = Vec::new();
                    for a in words {
                        if evaluated(&variable.text) {
                            self.restrict_arg(a, Restriction::Harmless(EVALUATED));
                        }
                        carried.extend(a.occurrences.iter().copied());
                        carried.extend(self.tainted(&a.refs));
                    }
                    if !variable.pinned {
                        self.taint_with(variable.text.clone(), carried);
                    }
                }
            }
            Command::Other => {}
        }
    }

    /// `test` / `[`: a value only as the operand of a literal operator.
    fn check_test(&mut self, args: &[Arg]) {
        let mut args: &[Arg] = args;
        if let Some((last, rest)) = args.split_last()
            && last.text == b"]"
            && !last.pinned
        {
            args = rest;
        }
        let literal = |a: &Arg, set: &[&[u8]]| !a.pinned && set.contains(&&a.text[..]);
        let unary = |a: &Arg| {
            !a.pinned && a.text.len() == 2 && a.text[0] == b'-' && a.text[1].is_ascii_alphabetic()
        };
        let names = |a: &Arg| !a.pinned && matches!(&a.text[..], b"-v" | b"-R");
        let pinned_ok = !args.iter().any(|a| a.unknown)
            && match args {
                [_] => true,
                [op, _] => unary(op) || literal(op, &[b"!"]),
                [a, op, _] => literal(op, BINARY_OPERATORS) || (literal(a, &[b"!"]) && unary(op)),
                _ => !args.iter().any(|a| a.pinned),
            };
        for (i, a) in args.iter().enumerate() {
            if !a.pinned {
                continue;
            }
            if i > 0 && names(&args[i - 1]) {
                self.restrict_arg(a, Restriction::VariableName("test -v's name"));
            } else if !pinned_ok {
                self.restrict_arg(
                    a,
                    Restriction::Harmless("a test operand that could be an operator"),
                );
            }
        }
    }

    /// `[[`: the operands of its arithmetic operators, `-v`'s name.
    fn check_conditional(&mut self, args: &[Arg]) {
        for (i, a) in args.iter().enumerate() {
            let arithmetic = |j: usize| {
                args.get(j)
                    .is_some_and(|o| !o.pinned && ARITHMETIC_OPERATORS.contains(&&o.text[..]))
            };
            let near = (i > 0 && arithmetic(i - 1)) || arithmetic(i + 1);
            let names =
                i > 0 && !args[i - 1].pinned && matches!(&args[i - 1].text[..], b"-v" | b"-R");
            if near {
                let mut all = a.occurrences.clone();
                let mut ids = identifiers(&a.text);
                ids.extend(a.refs.iter().cloned());
                all.extend(self.tainted(&ids));
                self.restrict(&all, &Restriction::Harmless(ARITHMETIC));
            } else if names {
                self.restrict_arg(a, Restriction::VariableName("[[ -v ]]'s name"));
            }
        }
    }
}

/// The word is `$SHELL` or `$BASH` (`"$SHELL"`, `${SHELL:-sh}`) alone: a
/// shell.
fn shell_variable(text: &[u8], has_value: bool, occurrences: &[usize], refs: &[Vec<u8>]) -> bool {
    has_value
        && text.is_empty()
        && occurrences.is_empty()
        && !refs.is_empty()
        && refs.iter().all(|r| r == b"SHELL" || r == b"BASH")
}

/// `env`'s short option cluster holding `-S` (`-S`, `-iS`, `-vS'sh -c'`):
/// the text after it (empty: the next word), unless an option taking an
/// argument comes first in the cluster (`-uS`: `S` is `-u`'s).
fn env_split_string(text: &[u8]) -> Option<&[u8]> {
    if !text.starts_with(b"-") || text.starts_with(b"--") {
        return None;
    }
    for (i, &c) in text.iter().enumerate().skip(1) {
        match c {
            b'S' => return Some(&text[i + 1..]),
            b'u' | b'C' => return None,
            _ => {}
        }
    }
    None
}

/// `NAME=` or `NAME+=` starts `text`.
fn assignment_prefix(text: &[u8]) -> bool {
    let name = text.iter().take_while(|&&c| is_name(c)).count();
    name > 0
        && !text[0].is_ascii_digit()
        && (text[name..].starts_with(b"=") || text[name..].starts_with(b"+="))
}

fn contains(text: &[u8], needle: &[u8]) -> bool {
    text.windows(needle.len()).any(|w| w == needle)
}

/// The subscript of `name[...]` or `[...]=`.
fn subscript(text: &[u8]) -> Option<&[u8]> {
    let open = text.iter().position(|&c| c == b'[')?;
    let close = text[open..].iter().position(|&c| c == b']')? + open;
    Some(&text[open + 1..close])
}

/// The identifiers of an arithmetic text.
fn identifiers(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut current = Vec::new();
    for &c in text {
        if is_name(c) && !(current.is_empty() && c.is_ascii_digit()) {
            current.push(c);
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// A shell option taking the next word as its argument: `--rcfile`,
/// `--init-file`, or a cluster of short options holding `o` or `O` (`-o`,
/// `+o`, `-O`, `+O`, `-eo`): bash's, dash's and busybox's.
fn takes_argument(text: &[u8]) -> bool {
    matches!(text, b"--rcfile" | b"--init-file")
        || (text.len() >= 2
            && (text[0] == b'-' || text[0] == b'+')
            && text[1] != b'-'
            && text[1..].iter().all(u8::is_ascii_alphabetic)
            && text[1..].iter().any(|&c| c == b'o' || c == b'O'))
}

/// `-c`, or a cluster of short options holding `c` (`-lc`, `-ec`), or
/// `--command`: the next operand is a script.
fn is_script_option(text: &[u8]) -> bool {
    text == b"--command"
        || (text.len() >= 2
            && text[0] == b'-'
            && text[1] != b'-'
            && text[1..].iter().all(u8::is_ascii_alphabetic)
            && text.contains(&b'c'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places the template gives each `%P%` (a path placeholder) and
    /// `%N%` (a name), in order.
    fn places(template: &str) -> Vec<Place> {
        let mut reader = TemplateReader::default();
        let mut seen = Vec::new();
        let mut rest = template;
        loop {
            let next = [("%P%", true), ("%N%", false)]
                .into_iter()
                .filter_map(|(p, path)| rest.find(p).map(|at| (at, path)))
                .min();
            let Some((at, path)) = next else { break };
            reader.read(&rest[..at]);
            seen.push(reader.placeholder(Shape { path, single: true }));
            rest = &rest[at + 3..];
        }
        reader.read(rest);
        let all = reader.finish();
        seen.into_iter().map(|i| all[i].clone()).collect()
    }

    /// The reading follows each placeholder through the scripts its word
    /// becomes: the shells the template names (`sh -c` with its options and
    /// redirections, `su`, `busybox sh`, `eval`, backquotes), and, for a value
    /// inside the template's quotes, one more reading by a program the
    /// template does not show (`ssh`, `sh -c "$1"`).
    #[test]
    fn the_reading_follows_each_placeholder_through_its_scripts() {
        use Context::{Backquote, Bare, Body, Comment, Double, QuotedBody, Single};
        let levels = |t: &str| -> Vec<Vec<(Context, bool)>> {
            places(t)
                .iter()
                .map(|p| p.levels.iter().map(|l| (l.context, l.recognized)).collect())
                .collect()
        };
        let (seen, unseen) = (true, false);
        let script = |outer| vec![vec![(outer, seen), (Bare, seen)]];
        let reread = |outer| vec![vec![(outer, seen), (Bare, unseen)]];
        for (template, expected) in [
            ("emu %P%", vec![vec![(Bare, seen)]]),
            (
                "emu \"%P%\" '%P%'",
                vec![
                    vec![(Double, seen), (Bare, unseen)],
                    vec![(Single, seen), (Bare, unseen)],
                ],
            ),
            ("sh -c \"emu %P%\"", script(Double)),
            (
                "sh -c \"sh -c 'emu %P%'\"",
                vec![vec![(Double, seen), (Single, seen), (Bare, seen)]],
            ),
            ("bash -c -- \"emu %P%\"", script(Double)),
            ("bash -c -e \"emu %P%\"", script(Double)),
            ("bash -c -o errexit 'emu %P%'", script(Single)),
            ("sh -c 2>/dev/null \"emu %P%\"", script(Double)),
            ("bash -lc \"emu %P%\"", script(Double)),
            ("su --command=\"emu %P%\"", script(Double)),
            ("su - pi -c \"emu %P%\"", script(Double)),
            ("sudo -u pi sh -c \"emu %P%\"", script(Double)),
            ("busybox sh -c \"emu %P%\"", script(Double)),
            ("eval \"emu %P%\"", script(Double)),
            ("busybox unzip -c \"%P%\"", reread(Double)),
            ("bash ~/launch.sh -c \"%P%\"", reread(Double)),
            (
                "ssh h \"emu '%P%'\"",
                vec![vec![(Double, seen), (Single, unseen), (Bare, unseen)]],
            ),
            (
                "emu `echo %P%`",
                vec![vec![(Backquote, seen), (Bare, seen)]],
            ),
            ("emu # %P%", vec![vec![(Comment, seen)]]),
            ("cat <<EOF\n%P%\nEOF\nemu", vec![vec![(Body, seen)]]),
            ("cat <<'EOF'\n%P%\nEOF\nemu", vec![vec![(QuotedBody, seen)]]),
            (
                "emu \"$(echo '%P%')\"",
                vec![vec![(Single, seen), (Bare, unseen)]],
            ),
        ] {
            assert_eq!(levels(template), expected, "{template:?}");
        }
    }

    /// bash 5.2 expands the word of `>&word` a second time when it is not
    /// a descriptor (`echo x >&'$(cmd)'` runs `cmd`): a placeholder in a
    /// duplication's target takes only harmless values; one in a plain
    /// redirection's target stays a word read once.
    #[test]
    fn a_duplications_target_takes_only_harmless_values() {
        let harmless_only = |t: &str| -> Vec<bool> {
            places(t)
                .iter()
                .map(|p| p.restrictions.contains(&Restriction::Harmless(DUPLICATED)))
                .collect()
        };
        for (template, expected) in [
            ("emu >&%P%", vec![true]),
            ("emu >&'%N%' %P%", vec![true, false]),
            ("emu 2>&1\"%N%\"", vec![true]),
            ("emu <& %P%", vec![true]),
            ("emu >%P% 2>&1 %N%", vec![false, false]),
            ("emu >&2 %P%", vec![false]),
            ("sh -c \"emu >&%P%\"", vec![true]),
        ] {
            assert_eq!(harmless_only(template), expected, "{template:?}");
        }
    }

    /// SEC-7 (eighth review, 2): the evaluating constructs restrict only the
    /// placeholders standing inside them (or reaching them through a variable
    /// the template assigned from one); a construct elsewhere in the template
    /// changes nothing.
    #[test]
    fn constructs_restrict_only_the_placeholders_inside_them() {
        let restricted = |t: &str| -> Vec<bool> {
            places(t)
                .iter()
                .map(|p| !p.restrictions.is_empty())
                .collect()
        };
        for template in [
            "[[ -f %P% ]] && emu %P%",
            "\"$EMU\" %P%",
            "$RETROARCH -L x.so %P%",
            "declare -x A=alsa; emu %P%",
            ". \"$HOME/.profile\"; emu %P%",
            "source $HOME/env.sh && emu %P%",
            "eval \"$(ssh-agent -s)\"; emu %P%",
            "eval $(resize); emu %P%",
            "trap \"rm -f $TMP\" EXIT; emu %P%",
            "cat x | . /dev/stdin; emu %P%",
            "printf '%s\\n' %P% >> ~/played.txt; emu %P%",
            "emu %P% $((1+1))",
            "exec -a %N% emu %P%",
            "[ -f %P% ] && emu %P%",
            "test -n \"%N%\" && emu %P%",
            "export X=%P%; emu",
            "for f in %P%; do emu \"$f\"; done",
            "%P% --fullscreen",
        ] {
            assert!(
                restricted(template).iter().all(|r| !r),
                "{template:?}: {:?}",
                places(template)
            );
        }
        for (template, expected) in [
            ("emu $((%P% + 1)) %P%", &[true, false][..]),
            ("let x=%P%; emu %P%", &[true, false]),
            ("[[ %P% -eq 1 ]] && emu %P%", &[true, false]),
            ("declare -i A=%P%; emu %P%", &[true, false]),
            ("alias e=\"emu %P%\"; emu %P%", &[true, false]),
            ("n=%N%; eval \"$n\"; emu %P%", &[true, false]),
            ("for n in %N%; do eval $n; done; emu %P%", &[true, false]),
            ("read n <<< %N%; eval $n; emu %P%", &[true, false]),
            ("printf -v n '%s' %N%; eval $n; emu %P%", &[true, false]),
            ("printf %N%; emu %P%", &[true, false]),
            ("export %N%=%P%; emu", &[true, false]),
            ("PS4=%N% emu %P%", &[true, false]),
            ("%N% %P%", &[true, false]),
            ("exec %N%", &[true]),
            ("n=%N%; $n %P%", &[true, false]),
            ("cat <<EOF\n%N%\nEOF\nemu %P%", &[true, false]),
            ("emu ${x:%N%} %P%", &[true, false]),
            ("emu \"${a[%N%]}\" %P%", &[true, false]),
            ("sh -c \"%N% x\"; emu %P%", &[true, false]),
        ] {
            assert_eq!(restricted(template), expected, "{template:?}");
        }
    }

    /// SEC-7 (ninth review): shell options taking an argument before `-c`
    /// (`-o NAME`, `-O NAME`, `+o NAME`, `--rcfile FILE`, `--init-file FILE`)
    /// do not hide the shell's script.
    #[test]
    fn options_with_an_argument_before_the_script() {
        let levels = |t: &str| -> Vec<Vec<(Context, bool)>> {
            places(t)
                .iter()
                .map(|p| p.levels.iter().map(|l| (l.context, l.recognized)).collect())
                .collect()
        };
        let script = vec![vec![(Context::Double, true), (Context::Bare, true)]];
        for template in [
            "bash -o pipefail -c \"emu %P%\"",
            "bash -O extglob -c \"emu %P%\"",
            "bash +o posix -c \"emu %P%\"",
            "bash --rcfile /x -c \"emu %P%\"",
            "bash --init-file /x -c \"emu %P%\"",
            "sh -eo errexit -c \"emu %P%\"",
            "sh -co errexit \"emu %P%\"",
            "bash -c -o errexit \"emu %P%\"",
        ] {
            assert_eq!(levels(template), script, "{template:?}");
        }
        // (the restrictions of the script come back)
        let restricted = places("bash -o pipefail -c \"X=%N%; eval \\$X\"");
        assert!(!restricted[0].restrictions.is_empty());
    }

    /// SEC-7 (ninth review): a script a shell reads deeper than the reading
    /// follows refuses its placeholders (fails closed), never leaves them
    /// unread; a quoted word nobody shown reads is not concerned.
    #[test]
    fn scripts_deeper_than_the_reading_refuse_their_placeholders() {
        let refused = |t: &str| {
            places(t)
                .iter()
                .map(|p| {
                    p.restrictions
                        .iter()
                        .any(|r| matches!(r, Restriction::Command(_)))
                })
                .collect::<Vec<_>>()
        };
        let mut template = String::from("sh -c %P%");
        for _ in 0..4 {
            template = format!("sh -c '{}'", template.replace('\'', "'\\''"));
        }
        assert_eq!(refused(&template), [true], "{template}");
        let mut template = String::from("eval %P%");
        for _ in 0..5 {
            template = format!("eval '{}'", template.replace('\'', "'\\''"));
        }
        assert_eq!(refused(&template), [true], "{template}");
        // (quotes a program the template does not show might read)
        let mut template = String::from("emu %P%");
        for _ in 0..6 {
            template = format!("emu '{}'", template.replace('\'', "'\\''"));
        }
        assert_eq!(refused(&template), [false], "{template}");
    }

    /// SEC-7 (ninth review): bash's `${X@P}` (prompt expansion, which runs
    /// `$( )`) and the other `@` operators of a variable assigned from a
    /// placeholder evaluate it.
    #[test]
    fn at_operators_evaluate() {
        for template in [
            "X=%N%; emu \"${X@P}\"",
            "X=%N%; emu ${X@E}",
            "for X in %N%; do emu \"${X@P}\"; done",
            "read -r X <<< %N%; emu \"${X@A}\"",
            // (tenth review, 4: an array's element)
            "X=%N%; emu \"${X[0]@P}\"",
            "X=%N%; emu \"${X[@]@P}\"",
            "X=%N%; emu ${X[*]@E}",
            "mapfile -t A <<< %N%; emu \"${A[0]@P}\"",
        ] {
            assert!(!places(template)[0].restrictions.is_empty(), "{template:?}");
        }
        for template in [
            "X=%N%; emu \"${X}\"",
            "X=%N%; emu \"${X[0]}\"",
            "X=%N%; emu \"${X[@]:-x}\"",
        ] {
            assert!(places(template)[0].restrictions.is_empty(), "{template:?}");
        }
    }

    /// SEC-7 (tenth review, 2): a runner running another runner, each
    /// with its own options (those taking an argument, its operands), does
    /// not hide the inner shell, nor the program a value names.
    #[test]
    fn runner_chains_show_the_inner_shell() {
        let levels = |t: &str| -> Vec<Vec<(Context, bool)>> {
            places(t)
                .iter()
                .map(|p| p.levels.iter().map(|l| (l.context, l.recognized)).collect())
                .collect()
        };
        let script = vec![vec![(Context::Double, true), (Context::Bare, true)]];
        for template in [
            "nice -n 5 ionice -c 3 sh -c \"emu %P%\"",
            "nice -n5 ionice -c3 -t sh -c \"emu %P%\"",
            "sudo nice sh -c \"emu %P%\"",
            "sudo -n -u pi nice -n 5 sh -c \"emu %P%\"",
            "sudo -nu pi sh -c \"emu %P%\"",
            "exec env sh -c \"emu %P%\"",
            "exec -c sh -c \"emu %P%\"",
            "exec -a emu sh -c \"emu %P%\"",
            "nohup nice sh -c \"emu %P%\"",
            "env - X=1 sh -c \"emu %P%\"",
            "env -i -u X -C / sh -c \"emu %P%\"",
            "env -S sh -c \"emu %P%\"",
            "env -S \"sh -c\" \"emu %P%\"",
            "env -S'sh -c' \"emu %P%\"",
            "xargs -t sh -c \"emu %P%\"",
            "xargs -0 -n 1 -I {} sh -c \"emu %P%\"",
            "setsid -c sh -c \"emu %P%\"",
            "stdbuf -o L sh -c \"emu %P%\"",
            "stdbuf -oL sh -c \"emu %P%\"",
            "timeout -s KILL 5 sh -c \"emu %P%\"",
            "timeout --foreground 5m sh -c \"emu %P%\"",
            "chrt -f 50 sh -c \"emu %P%\"",
            "taskset -c 0,1 sh -c \"emu %P%\"",
            "chroot /srv sh -c \"emu %P%\"",
            "flock /tmp/l sh -c \"emu %P%\"",
            "flock -w 5 /tmp/l -c \"emu %P%\"",
            "script -qc \"emu %P%\" /dev/null",
            "$SHELL -c \"emu %P%\"",
            "\"$SHELL\" -c \"emu %P%\"",
            "${SHELL:-sh} -c \"emu %P%\"",
            "nice $SHELL -c \"emu %P%\"",
            "/usr/bin/time -f %e nice sh -c \"emu %P%\"",
            // (round 11: `env`'s clusters, busybox's applets, more runners)
            "env -iS 'sh -c' \"emu %P%\"",
            "env -vS'sh -c' \"emu %P%\"",
            "env -uS sh -c \"emu %P%\"",
            "busybox env sh -c \"emu %P%\"",
            "busybox timeout 5 sh -c \"emu %P%\"",
            "busybox nohup busybox sh -c \"emu %P%\"",
            "xvfb-run -a sh -c \"emu %P%\"",
            "xvfb-run -s '-screen 0 1x1x8' sh -c \"emu %P%\"",
            "dbus-run-session -- sh -c \"emu %P%\"",
            "unshare -r sh -c \"emu %P%\"",
            "fakeroot sh -c \"emu %P%\"",
            "firejail --quiet sh -c \"emu %P%\"",
            "$BASH -c \"emu %P%\"",
        ] {
            assert_eq!(levels(template), script, "{template:?}");
        }
        let refused = |t: &str| {
            places(t)
                .iter()
                .map(|p| {
                    p.restrictions
                        .iter()
                        .any(|r| matches!(r, Restriction::Command(_)))
                })
                .collect::<Vec<_>>()
        };
        for template in [
            "nice env %N%",
            "exec nohup %N%",
            "sudo -n nice -n 5 %N%",
            "timeout 5 %N%",
            "env -S %N%",
            "nice -n 5 ionice -c 3 sh -c \"X=%N%; eval \\$X\"",
        ] {
            assert_eq!(refused(template), [true], "{template:?}");
        }
        assert_eq!(refused("nice env emu %N%"), [false]);
        // `watch`: its arguments joined are a script `sh -c` reads
        let restricted = |t: &str| !places(t)[0].restrictions.is_empty();
        assert!(restricted("watch -n 1 emu %P%"));
        assert!(!restricted("watch -x emu %P%"));
    }

    /// SEC-7 (tenth review, 1): a placeholder in a substitution whose output
    /// a shell the template names reads again as a script: harmless only (that
    /// reading is not followed); a substitution whose output is an argument
    /// is not concerned.
    #[test]
    fn substitutions_read_again_take_harmless_values() {
        let restricted = |t: &str| -> Vec<bool> {
            places(t)
                .iter()
                .map(|p| !p.restrictions.is_empty())
                .collect()
        };
        for template in [
            "sh -c \"argl $(basename %P%)\"",
            "bash -c \"cd $(dirname %P%) && argl\"",
            "eval \"argl $(basename %P%)\"",
            "eval \"$(echo argl %P%)\"",
            "eval $(echo argl %P%)",
            "eval `echo argl %P%`",
            "sh -c \"$(printf 'argl %s' %N%)\"",
            "sh -c \"x=\\$(echo y); argl $(echo %P%)\"",
            "nice sh -c \"argl $(basename %P%)\"",
        ] {
            assert_eq!(restricted(template), [true], "{template:?}");
        }
        for template in [
            "argl \"$(basename %P%)\"",
            "cd \"$(dirname %P%)\" && argl",
            "sh -c \"argl \\$(basename %P%)\"",
            "ssh h \"argl $(basename %P%)\"",
            "argl `basename %P%`",
        ] {
            assert_eq!(restricted(template), [false], "{template:?}");
        }
    }

    /// SEC-7 (tenth review, 1, owner's compatibility point): `dirname`'s
    /// output is the value's directory alone, so only that part is held to
    /// harmless characters where a shell reads it again (`sh -c "cd
    /// $(dirname %ROM%) && ..."` keeps ES's text for names with
    /// parentheses); any other use keeps the generic rule.
    #[test]
    fn dirname_output_holds_only_the_directory() {
        let kinds = |t: &str| -> Vec<Vec<&'static str>> {
            places(t)
                .iter()
                .map(|p| {
                    p.restrictions
                        .iter()
                        .map(|r| match r {
                            Restriction::Harmless(_) => "harmless",
                            Restriction::HarmlessDirectory(_) => "directory",
                            Restriction::NoDoubleQuote(_) => "no quote",
                            Restriction::Command(_) => "command",
                            _ => "other",
                        })
                        .collect()
                })
                .collect()
        };
        for template in [
            "sh -c \"cd $(dirname %P%) && argl\"",
            "sh -c \"cd \\\"$(dirname %P%)\\\" && argl\"",
            "sh -c \"cd $(dirname \"%P%\") && argl\"",
            "sh -c \"cd $(dirname -- %P%) && argl\"",
            "eval \"cd $(dirname %P%)\"",
            "bash -c \"cd $(dirname %P% | cat)\"",
        ] {
            assert_eq!(kinds(template), [vec!["directory"]], "{template:?}");
        }
        assert_eq!(
            kinds("sh -c \"cd `dirname %P%` && argl\""),
            [vec!["no quote", "directory"]]
        );
        for template in [
            "sh -c \"cd $(dirname %P%x)\"",
            "sh -c \"argl $(basename %P%)\"",
            "sh -c \"argl $(dirname $(echo %P%))\"",
            "sh -c \"argl $(dirname /x >%P%)\"",
            "sh -c \"argl $(echo x; dirname %P%)\"",
        ] {
            assert_eq!(kinds(template), [vec!["harmless"]], "{template:?}");
        }
        assert_eq!(
            kinds("sh -c \"argl $(dirname %P% %P%)\""),
            [vec!["directory"], vec!["harmless"]]
        );
        // (round 11: a template defining a function or an alias, or
        // changing how a name is found: `dirname` may not be the program)
        for template in [
            "dirname() { echo \"$1\"; }; sh -c \"argl $(dirname %P%)\"",
            "dirname () { echo \"$1\"; }\nsh -c \"argl $(dirname %P%)\"",
            "function dirname { echo $1; }; bash -c \"argl $(dirname %P%)\"",
            "alias dirname=echo\nsh -c \"argl $(dirname %P%)\"",
            "command() { echo \"$2\"; }; sh -c \"argl $(command dirname %P%)\"",
            "eval 'dirname() { echo \"$1\"; }'; sh -c \"argl $(dirname %P%)\"",
            "hash -p /bin/echo dirname; sh -c \"argl $(dirname %P%)\"",
        ] {
            assert_eq!(kinds(template), [vec!["harmless"]], "{template:?}");
        }
        assert_eq!(
            kinds("A=(x y); sh -c \"argl $(dirname %P%)\""),
            [vec!["directory"]]
        );
        // (an argument, not read again: unrestricted)
        assert!(kinds("argl \"$(dirname %P%)\"")[0].is_empty());
        // pasted as the command of the script read again: a path only
        assert_eq!(kinds("sh -c \"$(echo %P%) x\""), [vec!["harmless"]]);
        assert_eq!(
            kinds("sh -c \"$(echo %N%) x\""),
            [vec!["harmless", "command"]]
        );
        assert_eq!(
            kinds("eval \"$(dirname %N%)/emu x\""),
            [vec!["command", "directory"]]
        );
        assert_eq!(kinds("sh -c \"X=$(echo %N%); argl\""), [vec!["harmless"]]);
        // backquotes inside double quotes: followed but for a quote
        assert_eq!(kinds("argl \"`basename %P%`\""), [vec!["no quote"]]);
        assert!(
            places("argl \"`echo \\\"x\\\"` %P%\"")[0]
                .restrictions
                .iter()
                .any(|r| matches!(r, Restriction::Harmless(_)))
        );
    }

    /// SEC-7 (tenth review, 6): `eval`'s arguments and `trap`'s action are
    /// scripts the reading follows (ES's backslashes proven there, as for
    /// `sh -c`), and `declare` / `typeset` / `local` / `export` / `readonly`
    /// read only their names (or evaluate with `-i`, `-n`, `-a`, `-A`).
    #[test]
    fn eval_trap_and_declarations_are_followed() {
        let restricted = |t: &str| -> Vec<bool> {
            places(t)
                .iter()
                .map(|p| !p.restrictions.is_empty())
                .collect()
        };
        for template in [
            "eval \"emu %P%\"",
            "eval 'emu %P%'",
            "eval emu %P%",
            "eval \"emu \\\"%P%\\\"\"",
            "trap \"emu %P%\" EXIT",
            "declare -x R=%P%; emu \"$R\"",
            "typeset R=%P%; emu \"$R\"",
            "f() { local R=%P%; emu \"$R\"; }; f",
            "export R=%P%; emu \"$R\"",
            "readonly R=%P%; emu \"$R\"",
            "declare -r -x R=%N%; emu \"$R\"",
        ] {
            assert_eq!(restricted(template), [false], "{template:?}");
        }
        for template in [
            "trap -- \"emu %P%\" EXIT",
            "trap \"emu\" %P%",
            "alias e=\"emu %P%\"",
            "declare -i R=%P%",
            "declare -n R=%P%",
            "local -a R=%P%",
            "typeset -A R=%P%",
            "readonly -a R=%P%",
            "declare %N%",
            "declare %N%=1",
            "eval \"%N% x\"",
            "n=%N%; eval \"$n\"",
        ] {
            assert_eq!(restricted(template), [true], "{template:?}");
        }
        // (the levels of a followed script)
        let levels: Vec<Vec<(Context, bool)>> = places("eval 'emu %P%'")
            .iter()
            .map(|p| p.levels.iter().map(|l| (l.context, l.recognized)).collect())
            .collect();
        assert_eq!(levels, [[(Context::Single, true), (Context::Bare, true)]]);
    }
}
