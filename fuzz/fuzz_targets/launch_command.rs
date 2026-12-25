//! The launch command through real shells (`sh`, `dash`, `bash`,
//! busybox's `sh` when installed; `FUZZ_SHELLS` picks others): the
//! invariants of the expansion ("ES's text everywhere", see
//! `src/app/file_data/command_text.rs`), which the test grid
//! (`src/app/file_data/launch_grid.txt`) checks on fixed cases, on
//! generated ones.
//!
//! * **No extra command**: whatever the value holds (made to break out of
//!   its quotes), in the shipped forms of each placeholder (bare, in the
//!   template's double or single quotes, inside a word, across commands)
//!   and in templates made of commands whose name is never a placeholder
//!   (a placeholder as a command's name is the template's choice), from
//!   ordinary constructs and from evaluating ones (`$(...)`, backticks,
//!   comments, arithmetic, `${X:-...}`, here documents), `touch ran`
//!   never runs: the canary file never appears. A refused game expands to
//!   an empty command, which runs nothing.
//! * **Arguments**: where ES's text is one argument per value (bare
//!   `%ROM%`, `%GAMENAME%`, `%SYSTEMNAME%`, `%STATE_FILE%`, Batocera's
//!   `%STATE_ARGS%`) or split at its blanks (raw `%ROM_RAW%`,
//!   `%BASENAME%`: ES quirk), a launched game gives the program exactly
//!   those arguments, ES's backslashes repairing what ES did not escape.
//!   Inside the template's quotes ES's text is kept byte for byte (its
//!   backslashes stay there: ES quirk), so only the first invariant holds.
//!
//! The shells run with an empty environment, `PATH` holding `touch` alone,
//! in a folder of their own.
#![no_main]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use misterstation::app::file_data;
use misterstation::core::utils::file_system_util;
use misterstation_fuzz as common;

struct Env {
    /// The shells, each a program and its arguments before `-c`.
    shells: Vec<Vec<String>>,
    /// `PATH`: a folder with `touch` alone.
    bin: PathBuf,
    /// Where the commands run (the canary `ran` would appear there).
    run: PathBuf,
    /// The program printing its arguments, NUL-terminated.
    argv: String,
}

fn env() -> &'static Env {
    static ENV: OnceLock<Env> = OnceLock::new();
    ENV.get_or_init(|| {
        let home = common::home("launch_command");
        let bin = home.join("bin");
        let run = home.join("run");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&run).unwrap();
        let touch = find("touch").expect("touch");
        let _ = std::fs::remove_file(bin.join("touch"));
        std::os::unix::fs::symlink(touch, bin.join("touch")).unwrap();
        let script = home.join("argv");
        common::write(&script, b"for a; do printf '%s\\0' \"$a\"; done\n");
        let sh = find("sh").expect("sh");
        let argv = format!("{} {}", sh.display(), script.display());
        let wanted =
            std::env::var("FUZZ_SHELLS").unwrap_or_else(|_| "sh,dash,bash,busybox sh".into());
        let shells = wanted
            .split(',')
            .filter_map(|shell| {
                let mut words = shell.split_whitespace();
                let program = find(words.next()?)?;
                let mut shell = vec![program.to_str()?.to_owned()];
                shell.extend(words.map(str::to_owned));
                Some(shell)
            })
            .collect::<Vec<_>>();
        assert!(!shells.is_empty(), "no shell found ({wanted})");
        Env {
            shells,
            bin,
            run,
            argv,
        }
    })
}

/// `name` in the usual program folders.
fn find(name: &str) -> Option<PathBuf> {
    ["/usr/local/bin", "/usr/bin", "/bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|p| p.is_file())
}

/// Runs `command` with `shell`; its standard output.
fn run(env: &Env, shell: &[String], command: &str) -> Vec<u8> {
    Command::new(&shell[0])
        .args(&shell[1..])
        .arg("-c")
        .arg(command)
        .current_dir(&env.run)
        .env_clear()
        .env("PATH", &env.bin)
        .env("HOME", &env.run)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .expect("run the shell")
        .stdout
}

/// Fails when the canary exists (and removes it).
fn assert_no_canary(env: &Env, what: impl FnOnce() -> String) {
    let canary = env.run.join("ran");
    if canary.exists() {
        let _ = std::fs::remove_file(&canary);
        panic!("a value ran a command: {}", what());
    }
}

/// The shipped forms of the placeholders, `ARGV` the argument printer.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum Form {
    Bare,
    Raw,
    StateArgs,
    DoubleQuoted,
    SingleQuoted,
    Option,
    Commands,
    InWords,
    Redirected,
}

impl Form {
    /// The template, and the arguments the program must receive for `v`
    /// when the game is launched (`None`: ES's text gives no fixed
    /// arguments there, only "no command runs" is checked).
    fn case(self, v: &str) -> (&'static str, Option<Vec<String>>) {
        // (ES quirk: `%ROM%` and `%STATE_FILE%` are ES's generic paths, a
        // `\` turned into `/` and repeated `/` collapsed; `%ROM_RAW%` and
        // `%STATE_ARGS%` are the paths as they are)
        let raw_rom = format!("/r/{v}.zip");
        let rom = file_system_util::get_generic_path(&raw_rom);
        let state = format!("/s/{v}.state1");
        let generic_state = file_system_util::get_generic_path(&state);
        let o = |s: &str| s.to_owned();
        // (ES quirk: raw values are split at their blanks)
        let split = |s: &str| -> Vec<String> {
            s.split([' ', '\t'])
                .filter(|w| !w.is_empty())
                .map(o)
                .collect()
        };
        match self {
            // ES's escaped paths and Batocera's names: one argument each
            Self::Bare => (
                "ARGV %ROM% %GAMENAME% %SYSTEMNAME% %STATE_FILE%",
                Some(vec![o(&rom), o(v), o(v), o(&generic_state)]),
            ),
            Self::Raw => (
                "ARGV %ROM_RAW% %BASENAME%",
                Some([split(&raw_rom), split(v)].concat()),
            ),
            Self::StateArgs => (
                "ARGV %STATE_ARGS%",
                Some(vec![o("-state_slot"), o("1"), o("-state_file"), o(&state)]),
            ),
            // ES's text inside the template's quotes (ES's backslashes kept
            // there, Batocera's quotes...): checked for commands only
            Self::DoubleQuoted => (
                "ARGV \"%ROM%\" \"%GAMENAME%\" \"--title=%GAMENAME%\" \"x%BASENAME%y\" \"%ROM_RAW%\" \"%STATE_FILE%\"",
                None,
            ),
            Self::SingleQuoted => (
                "ARGV '%ROM%' '%GAMENAME%' '--title='%GAMENAME% '%BASENAME%' '%ROM_RAW%'",
                None,
            ),
            Self::Option => ("ARGV %OPTION:k% \"%OPTION%\" %NETPLAY%", None),
            Self::Commands => (
                "ARGV %GAMENAME% ; ARGV \"%ROM%\" && ARGV '%BASENAME%' || ARGV x\nARGV %OPTION% | ARGV y",
                None,
            ),
            Self::InWords => ("ARGV x%GAMENAME%y --n=%GAMENAME% a%ROM%", None),
            Self::Redirected => ("ARGV %GAMENAME% 2>/dev/null </dev/null", None),
        }
    }
}

/// A value's pieces: text, and what breaks out of quotes or runs the
/// canary.
#[derive(Arbitrary, Debug)]
enum ValueTok {
    Text(String),
    Touch,
    Semicolon,
    Newline,
    Tab,
    Space,
    DoubleQuote,
    SingleQuote,
    Backtick,
    Dollar,
    DollarParen,
    CloseParen,
    Brace,
    Backslash,
    Hash,
    Amp,
    Pipe,
    Percent,
    Star,
    Tilde,
    Redirect,
    Eof,
    Placeholder,
}

fn value(tokens: &[ValueTok]) -> String {
    let mut v = String::new();
    for t in tokens {
        v.push_str(match t {
            ValueTok::Text(s) => s,
            ValueTok::Touch => "touch ran",
            ValueTok::Semicolon => ";",
            ValueTok::Newline => "\n",
            ValueTok::Tab => "\t",
            ValueTok::Space => " ",
            ValueTok::DoubleQuote => "\"",
            ValueTok::SingleQuote => "'",
            ValueTok::Backtick => "`",
            ValueTok::Dollar => "$",
            ValueTok::DollarParen => "$(",
            ValueTok::CloseParen => ")",
            ValueTok::Brace => "${",
            ValueTok::Backslash => "\\",
            ValueTok::Hash => "#",
            ValueTok::Amp => "&",
            ValueTok::Pipe => "|",
            ValueTok::Percent => "%",
            ValueTok::Star => "*",
            ValueTok::Tilde => "~",
            ValueTok::Redirect => ">",
            ValueTok::Eof => "\nEOF\n",
            ValueTok::Placeholder => "%GAMENAME%",
        });
    }
    v.replace('\0', "")
}

/// The placeholders.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum Ph {
    GameName,
    SystemName,
    Rom,
    RomRaw,
    Basename,
    StateArgs,
    StateFile,
    Option,
    OptionKey,
    System,
    Home,
    Unknown,
}

impl Ph {
    fn text(self) -> &'static str {
        match self {
            Self::GameName => "%GAMENAME%",
            Self::SystemName => "%SYSTEMNAME%",
            Self::Rom => "%ROM%",
            Self::RomRaw => "%ROM_RAW%",
            Self::Basename => "%BASENAME%",
            Self::StateArgs => "%STATE_ARGS%",
            Self::StateFile => "%STATE_FILE%",
            Self::Option => "%OPTION%",
            Self::OptionKey => "%OPTION:k%",
            Self::System => "%SYSTEM%",
            Self::Home => "%HOME%",
            Self::Unknown => "%NOT_ONE%",
        }
    }
}

/// Unquoted text of an argument: the grammar's plain characters, the
/// words it refuses or watches, and a few characters it refuses.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum Plain {
    A,
    Dash,
    Equals,
    Slash,
    Dot,
    Colon,
    Comma,
    Plus,
    At,
    Percent,
    Tilde,
    Caret,
    Bracket,
    CloseBracket,
    Star,
    Question,
    NonAscii,
    Eval,
    Let,
    Test,
    Printf,
    Set,
    Read,
    Ps4,
    Name,
    Bang,
    OpenBrace,
    CloseBrace,
}

impl Plain {
    fn text(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::Dash => "-",
            Self::Equals => "=",
            Self::Slash => "/",
            Self::Dot => ".",
            Self::Colon => ":",
            Self::Comma => ",",
            Self::Plus => "+",
            Self::At => "@",
            Self::Percent => "%",
            Self::Tilde => "~",
            Self::Caret => "^",
            Self::Bracket => "[",
            Self::CloseBracket => "]",
            Self::Star => "*",
            Self::Question => "?",
            Self::NonAscii => "é",
            Self::Eval => "eval",
            Self::Let => "let",
            Self::Test => "test",
            Self::Printf => "printf",
            Self::Set => "set",
            Self::Read => "read",
            Self::Ps4 => "PS4=",
            Self::Name => "x[",
            Self::Bang => "!",
            Self::OpenBrace => "{",
            Self::CloseBrace => "}",
        }
    }
}

/// Text inside `"..."`.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum DqText {
    A,
    Space,
    Newline,
    SingleQuote,
    Semicolon,
    Hash,
    Paren,
    Pipe,
    Percent,
    EscapedQuote,
    EscapedBackslash,
    EscapedDollar,
    EscapedBacktick,
    Var,
    BracedVar,
    // refused
    Backslash,
    Backtick,
}

impl DqText {
    fn text(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::Space => " ",
            Self::Newline => "\n",
            Self::SingleQuote => "'",
            Self::Semicolon => ";",
            Self::Hash => "#",
            Self::Paren => "(",
            Self::Pipe => "|",
            Self::Percent => "%",
            Self::EscapedQuote => "\\\"",
            Self::EscapedBackslash => "\\\\",
            Self::EscapedDollar => "\\$",
            Self::EscapedBacktick => "\\`",
            Self::Var => "$X",
            Self::BracedVar => "${X}",
            Self::Backslash => "\\a",
            Self::Backtick => "`P`",
        }
    }
}

#[derive(Arbitrary, Debug)]
enum DqSeg {
    Text(DqText),
    Ph(Ph),
    /// `$(P ...)` (refused)
    Subst(Vec<Seg0>),
    /// `${X:-...}` (refused)
    Default(Vec<Seg0>),
}

#[derive(Arbitrary, Debug)]
enum SqSeg {
    Text(DqText),
    Ph(Ph),
}

/// A piece of an argument without nesting.
#[derive(Arbitrary, Debug)]
enum Seg0 {
    Plain(Plain),
    Ph(Ph),
    Double(Vec<DqText>, Option<Ph>),
    Single(Option<Ph>),
}

/// A piece of an argument.
#[derive(Arbitrary, Debug)]
enum Seg {
    Plain(Plain),
    Ph(Ph),
    Double(Vec<DqSeg>),
    Single(Vec<SqSeg>),
    Var,
    // refused
    Subst(Vec<Seg0>),
    Backticks(Vec<Seg0>),
    Arith(Vec<Seg0>),
    Default(Vec<Seg0>),
    Escaped(u8),
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum Redirect {
    Out,
    Append,
    In,
    ReadWrite,
    Dup,
    ErrDup,
    // refused
    HereString,
}

impl Redirect {
    fn text(self) -> &'static str {
        match self {
            Self::Out => ">out",
            Self::Append => ">> out",
            Self::In => "</dev/null",
            Self::ReadWrite => "<>out",
            Self::Dup => ">&2",
            Self::ErrDup => "2>&1",
            Self::HereString => "<<<x",
        }
    }
}

/// What comes before the program's name.
#[derive(Arbitrary, Debug)]
enum Prefix {
    Bang,
    Env,
    Command,
    Nohup,
    Assign(Vec<Seg0>),
    CodeAssign(Vec<Seg0>),
}

#[derive(Arbitrary, Debug)]
struct Cmd {
    prefixes: Vec<Prefix>,
    args: Vec<Vec<Seg>>,
    redirects: Vec<Redirect>,
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum Sep {
    Semicolon,
    And,
    Or,
    Pipe,
    Newline,
    Background,
}

#[derive(Arbitrary, Debug)]
enum Item {
    Cmd(Cmd),
    /// `# ...` to the end of the line (refused)
    Comment(Vec<Seg0>),
    /// `P <<EOF` and its lines (refused)
    HereDoc(bool, Vec<DqSeg>),
}

#[derive(Arbitrary, Debug)]
struct Script {
    first: Cmd,
    rest: Vec<(Sep, Item)>,
}

#[derive(Arbitrary, Debug)]
enum Input {
    Arguments(Form, Vec<ValueTok>),
    Commands(Script, Vec<ValueTok>),
}

fn seg0(s: &Seg0, out: &mut String) {
    match s {
        Seg0::Plain(p) => out.push_str(p.text()),
        Seg0::Ph(p) => out.push_str(p.text()),
        Seg0::Double(text, ph) => {
            out.push('"');
            for t in text {
                out.push_str(t.text());
            }
            if let Some(ph) = ph {
                out.push_str(ph.text());
            }
            out.push('"');
        }
        Seg0::Single(ph) => {
            out.push('\'');
            if let Some(ph) = ph {
                out.push_str(ph.text());
            }
            out.push('\'');
        }
    }
}

/// `P` and `segs` as one argument: a command whose name is the printer.
fn inner(segs: &[Seg0], out: &mut String) {
    out.push_str("P ");
    for s in segs {
        seg0(s, out);
    }
}

fn dq(segs: &[DqSeg], out: &mut String) {
    for s in segs {
        match s {
            DqSeg::Text(t) => out.push_str(t.text()),
            DqSeg::Ph(p) => out.push_str(p.text()),
            DqSeg::Subst(segs) => {
                out.push_str("$(");
                inner(segs, out);
                out.push(')');
            }
            DqSeg::Default(segs) => {
                out.push_str("${X:-");
                for s in segs {
                    seg0(s, out);
                }
                out.push('}');
            }
        }
    }
}

fn seg(s: &Seg, out: &mut String) {
    match s {
        Seg::Plain(p) => out.push_str(p.text()),
        Seg::Ph(p) => out.push_str(p.text()),
        Seg::Double(segs) => {
            out.push('"');
            dq(segs, out);
            out.push('"');
        }
        Seg::Single(segs) => {
            out.push('\'');
            for s in segs {
                match s {
                    // (no `'` inside single quotes)
                    SqSeg::Text(DqText::SingleQuote) => out.push('"'),
                    SqSeg::Text(t) => out.push_str(t.text()),
                    SqSeg::Ph(p) => out.push_str(p.text()),
                }
            }
            out.push('\'');
        }
        Seg::Var => out.push_str("a$X"),
        Seg::Subst(segs) => {
            out.push_str("$(");
            inner(segs, out);
            out.push(')');
        }
        Seg::Backticks(segs) => {
            out.push('`');
            inner(segs, out);
            out.push('`');
        }
        Seg::Arith(segs) => {
            out.push_str("$((");
            for s in segs {
                seg0(s, out);
                out.push_str(" + ");
            }
            out.push_str("1))");
        }
        Seg::Default(segs) => {
            out.push_str("${X:-");
            for s in segs {
                seg0(s, out);
            }
            out.push('}');
        }
        Seg::Escaped(c) => {
            out.push('\\');
            out.push(match c % 8 {
                0 => '"',
                1 => '\'',
                2 => '\\',
                3 => '$',
                4 => ' ',
                5 => '\n',
                6 => '%',
                _ => ';',
            });
        }
    }
}

fn cmd(c: &Cmd, out: &mut String) {
    for p in &c.prefixes {
        match p {
            Prefix::Bang => out.push_str("! "),
            Prefix::Env => out.push_str("env "),
            Prefix::Command => out.push_str("command "),
            Prefix::Nohup => out.push_str("nohup "),
            Prefix::Assign(segs) | Prefix::CodeAssign(segs) => {
                out.push_str(if matches!(p, Prefix::Assign(_)) {
                    "X="
                } else {
                    "PS4="
                });
                for s in segs {
                    seg0(s, out);
                }
                out.push(' ');
            }
        }
    }
    out.push('P');
    for arg in &c.args {
        out.push(' ');
        for s in arg {
            seg(s, out);
        }
    }
    for r in &c.redirects {
        out.push(' ');
        out.push_str(r.text());
    }
}

fn script(s: &Script) -> String {
    let mut out = String::new();
    cmd(&s.first, &mut out);
    for (sep, item) in &s.rest {
        out.push_str(match sep {
            Sep::Semicolon => " ; ",
            Sep::And => " && ",
            Sep::Or => " || ",
            Sep::Pipe => " | ",
            Sep::Newline => "\n",
            Sep::Background => " & ",
        });
        match item {
            Item::Cmd(c) => cmd(c, &mut out),
            Item::Comment(segs) => {
                out.push_str("P # ");
                for s in segs {
                    seg0(s, &mut out);
                }
                out.push('\n');
                out.push('P');
            }
            Item::HereDoc(quoted, body) => {
                out.push_str(if *quoted { "P <<'EOF'\n" } else { "P <<EOF\n" });
                dq(body, &mut out);
                out.push_str("\nEOF\nP");
            }
        }
    }
    out
}

fuzz_target!(|input: Input| {
    let env = env();
    match input {
        Input::Arguments(form, tokens) => {
            let v = value(&tokens);
            // (an empty name is no argument bare: ES's)
            if v.is_empty() {
                return;
            }
            let (template, expected) = form.case(&v);
            let template = template.replace("ARGV", &env.argv);
            let command = file_data::fuzz_expand_launch_command(&template, &v).command;
            // (a refused game runs nothing)
            if command.is_empty() {
                return;
            }
            // (a line break, a carriage return or a tab outside quotes is
            // a blank of ES's text, or refused: no fixed arguments)
            let expected = expected.filter(|_| !v.contains(['\n', '\r', '\t']));
            for shell in &env.shells {
                let got = run(env, shell, &command);
                assert_no_canary(env, || {
                    format!("{shell:?}: {template:?} with {v:?} gave {command:?}")
                });
                let Some(expected) = &expected else { continue };
                let mut wanted = Vec::new();
                for arg in expected {
                    wanted.extend_from_slice(arg.as_bytes());
                    wanted.push(0);
                }
                assert!(
                    got == wanted,
                    "{shell:?}: {template:?} with {v:?} gave {command:?}: arguments {:?}, not {expected:?}",
                    got.strip_suffix(&[0])
                        .unwrap_or(&got)
                        .split(|&b| b == 0)
                        .map(String::from_utf8_lossy)
                        .collect::<Vec<_>>(),
                );
            }
        }
        Input::Commands(s, tokens) => {
            let v = value(&tokens);
            let template = script(&s);
            let command = file_data::fuzz_expand_launch_command(&template, &v).command;
            if command.is_empty() {
                return;
            }
            let mut what = String::new();
            let _ = write!(what, "{template:?} with {v:?} gave {command:?}");
            for shell in &env.shells {
                assert_no_canary(env, || {
                    format!("before {shell:?} (a background job of the previous input?): {what}")
                });
                run(env, shell, &command);
                assert_no_canary(env, || format!("{shell:?}: {what}"));
            }
        }
    }
});
