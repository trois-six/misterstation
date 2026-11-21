//! Shared code of the differential tests against the reference
//! EmulationStation (`tests/es_reference_*.rs`, see `docs/es-reference.md`).
//!
//! [`Harness`] drives `tools/es-reference/harness` (ES's own sources behind a
//! line protocol); [`Diff`] collects the differences between ES's answers
//! and MiSTerStation's, separating the documented deviations from the
//! unexpected ones.
//!
//! Environment:
//! * `ES_REFERENCE_DIR`: build root of `scripts/build-es-reference.sh`
//!   (default `target/es-reference`);
//! * `ES_REFERENCE_REQUIRED=1`: fail instead of skipping when the harness is
//!   missing (set by `scripts/test-es-reference.sh`);
//! * `ES_REFERENCE_SEED`, `ES_REFERENCE_ITERATIONS`: randomized corpora;
//! * `ES_REFERENCE_VERBOSE=1`: show ES's log on stderr and list the
//!   documented deviations met.

#![allow(dead_code)]

use std::fmt::{Debug, Display};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use rand::SeedableRng;
use rand::rngs::StdRng;

/// The build root of the reference (`ES_REFERENCE_DIR`).
pub fn reference_dir() -> PathBuf {
    match std::env::var_os("ES_REFERENCE_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/es-reference"),
    }
}

/// The pinned carbon theme fetched by `scripts/build-es-reference.sh`.
///
/// Called once the harness runs: a missing theme fails the test (a test
/// reading it would else pass on nothing, or see ES crash on a missing
/// font), as a missing harness does under `ES_REFERENCE_REQUIRED=1`.
pub fn carbon_theme_dir() -> PathBuf {
    let dir = reference_dir().join("themes/carbon");
    assert!(
        dir.join("theme.xml").is_file(),
        "no carbon theme at {}: run scripts/build-es-reference.sh without ES_REFERENCE_SKIP_THEME",
        dir.display()
    );
    dir
}

/// The repository's fixtures for these tests.
pub fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/es-reference/fixtures")
}

fn required() -> bool {
    std::env::var("ES_REFERENCE_REQUIRED").is_ok_and(|v| v == "1")
}

fn verbose() -> bool {
    std::env::var("ES_REFERENCE_VERBOSE").is_ok_and(|v| v == "1")
}

/// The fixed seed of the randomized corpora (`ES_REFERENCE_SEED`).
pub fn rng() -> StdRng {
    let seed = std::env::var("ES_REFERENCE_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x45_53_52_45_46_u64); // "ESREF"
    StdRng::seed_from_u64(seed)
}

/// How many random cases each generator produces (`ES_REFERENCE_ITERATIONS`).
pub fn iterations(default: usize) -> usize {
    std::env::var("ES_REFERENCE_ITERATIONS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

/// A harness answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// `ok` and the result fields.
    Ok(Vec<Vec<u8>>),
    /// ES threw a C++ exception with this `what()`.
    Exception(String),
}

/// A running `es-harness` process.
pub struct Harness {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    /// The process' home path (`ES_HARNESS_HOME`).
    pub home: tempfile::TempDir,
}

/// The home path of [`Harness::start_with_shared_home`] (not created: only
/// the paths it gives matter).
pub const SHARED_HOME: &str = "/es-reference-home";

impl Harness {
    /// Starts the harness with a fresh empty home (with its
    /// `.emulationstation` folder), or returns `None` (after printing why)
    /// when the reference is not built and not required.
    pub fn start() -> Option<Self> {
        let exe = reference_dir().join("harness-build/es-harness");
        if !exe.is_file() {
            let msg = format!(
                "ES reference harness not built ({}): run scripts/build-es-reference.sh \
                 or scripts/test-es-reference.sh",
                exe.display()
            );
            assert!(!required(), "{msg}");
            // straight to the stderr stream, so the message shows even
            // though the test harness captures `eprintln!`
            let _ = writeln!(std::io::stderr(), "skipped: {msg}");
            return None;
        }
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(home.path().join(".emulationstation")).unwrap();
        let mut child = Command::new(&exe)
            .env("ES_HARNESS_HOME", home.path())
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if verbose() {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", exe.display()));
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut harness = Self {
            child,
            stdin,
            stdout,
            home,
        };
        assert_eq!(harness.ok("ping", &[]), vec!["pong".to_owned()]);
        Some(harness)
    }

    /// [`Harness::start`], then the same home on both sides: ES's and
    /// MiSTerStation's home paths set to [`SHARED_HOME`] (theme paths and
    /// `MD_PATH` values use `~/`).
    pub fn start_with_shared_home() -> Option<Self> {
        let mut es = Self::start()?;
        es.ok("fs.sethome", &[SHARED_HOME]);
        misterstation::core::utils::file_system_util::set_home_path(SHARED_HOME);
        Some(es)
    }

    /// The home path given to ES, as a string.
    pub fn home_path(&self) -> String {
        self.home.path().to_str().unwrap().to_owned()
    }

    /// Sends one request with byte arguments.
    pub fn call_bytes(&mut self, cmd: &str, args: &[&[u8]]) -> Response {
        let mut line = escape(cmd.as_bytes());
        for a in args {
            line.push(b'\t');
            line.extend(escape(a));
        }
        line.push(b'\n');
        self.stdin
            .write_all(&line)
            .and_then(|()| self.stdin.flush())
            .unwrap_or_else(|e| panic!("harness died before {cmd}: {e}"));
        let mut answer = Vec::new();
        self.stdout
            .read_until(b'\n', &mut answer)
            .unwrap_or_else(|e| panic!("harness died on {cmd}: {e}"));
        assert!(
            answer.ends_with(b"\n"),
            "harness crashed on {cmd} {:?} (status {:?})",
            args.iter()
                .map(|a| String::from_utf8_lossy(a))
                .collect::<Vec<_>>(),
            self.child.try_wait()
        );
        answer.pop();
        let mut fields = answer.split(|&b| b == b'\t').map(unescape);
        let status = fields.next().unwrap_or_default();
        let rest: Vec<Vec<u8>> = fields.collect();
        match status.as_slice() {
            b"ok" => Response::Ok(rest),
            b"ex" => Response::Exception(lossy(rest.first().map_or(&[][..], |v| v))),
            _ => panic!(
                "harness protocol error on {cmd}: {}",
                lossy(rest.first().map_or(&[][..], |v| v))
            ),
        }
    }

    /// Sends one request with string arguments.
    pub fn call(&mut self, cmd: &str, args: &[&str]) -> Response {
        let args: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        self.call_bytes(cmd, &args)
    }

    /// Sends a request that must succeed; returns its fields as strings
    /// (lossy UTF-8).
    pub fn ok(&mut self, cmd: &str, args: &[&str]) -> Vec<String> {
        match self.call(cmd, args) {
            Response::Ok(fields) => fields.iter().map(|f| lossy(f)).collect(),
            Response::Exception(e) => panic!("ES threw on {cmd} {args:?}: {e}"),
        }
    }

    /// [`ok`](Self::ok) returning the single field.
    pub fn ok1(&mut self, cmd: &str, args: &[&str]) -> String {
        let mut fields = self.ok(cmd, args);
        assert_eq!(fields.len(), 1, "{cmd} {args:?}: {fields:?}");
        fields.pop().unwrap()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The protocol's field escaping.
pub fn escape(input: &[u8]) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(input.len());
    for &c in input {
        match c {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0x20..=0x7E => out.push(c),
            _ => out.extend_from_slice(&[
                b'\\',
                b'x',
                HEX[usize::from(c >> 4)],
                HEX[usize::from(c & 15)],
            ]),
        }
    }
    out
}

/// The protocol's field unescaping.
pub fn unescape(input: &[u8]) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] != b'\\' || i + 1 >= input.len() {
            out.push(input[i]);
            i += 1;
            continue;
        }
        i += 1;
        match input[i] {
            b't' => out.push(b'\t'),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b'x' if i + 2 < input.len()
                && hex(input[i + 1]).is_some()
                && hex(input[i + 2]).is_some() =>
            {
                out.push(hex(input[i + 1]).unwrap() * 16 + hex(input[i + 2]).unwrap());
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// C's `%.9g` (what the harness prints floats with).
pub fn fmt_f(v: f32) -> String {
    misterstation::core::utils::xml_writer::format_float(v)
}

/// The harness' `x y` pair.
pub fn fmt_v2(x: f32, y: f32) -> String {
    format!("{} {}", fmt_f(x), fmt_f(y))
}

/// `0`/`1`.
pub fn fmt_b(v: bool) -> String {
    if v { "1" } else { "0" }.to_owned()
}

/// One difference between ES and MiSTerStation.
struct Mismatch {
    what: String,
    es: String,
    ours: String,
}

/// Collects comparisons; [`finish`](Diff::finish) fails the test on any
/// difference that is not a documented deviation.
pub struct Diff {
    area: &'static str,
    checked: usize,
    unexpected: Vec<Mismatch>,
    /// Documented deviations met: (reference to the porting notes, count,
    /// first example).
    deviations: Vec<(&'static str, usize, String)>,
    /// Known porting divergences met (ids of `docs/es-reference.md`): id,
    /// count, first example.
    known: Vec<(&'static str, usize, String)>,
}

impl Diff {
    pub fn new(area: &'static str) -> Self {
        Self {
            area,
            checked: 0,
            unexpected: Vec::new(),
            deviations: Vec::new(),
            known: Vec::new(),
        }
    }

    /// Compares one result.
    pub fn eq<T: PartialEq + Debug>(&mut self, what: impl Display, es: T, ours: T) -> bool {
        self.checked += 1;
        if es == ours {
            return true;
        }
        self.unexpected.push(Mismatch {
            what: what.to_string(),
            es: format!("{es:?}"),
            ours: format!("{ours:?}"),
        });
        false
    }

    /// Compares one result that may differ by a documented deviation:
    /// `deviation` says (from the inputs) whether the documented difference
    /// applies, `doc` names the porting-notes entry.
    pub fn eq_or_deviation<T: PartialEq + Debug>(
        &mut self,
        what: impl Display,
        es: T,
        ours: T,
        deviation: bool,
        doc: &'static str,
    ) {
        if es == ours {
            self.checked += 1;
            return;
        }
        if deviation {
            self.checked += 1;
            self.record_deviation(doc, format!("{what}: ES {es:?}, ours {ours:?}"));
            return;
        }
        self.eq(what, es, ours);
    }

    /// Compares one result that may differ by a known, reported porting
    /// divergence (`known`: its id in `docs/es-reference.md`, when the
    /// inputs exhibit it). Known divergences are listed but only fail the
    /// test with `ES_REFERENCE_STRICT=1`.
    pub fn eq_or_known<T: PartialEq + Debug>(
        &mut self,
        what: impl Display,
        es: T,
        ours: T,
        known: Option<&'static str>,
    ) {
        match known {
            Some(id) if es != ours => {
                self.checked += 1;
                let example = format!("{what}: ES {es:?}, ours {ours:?}");
                match self.known.iter_mut().find(|(d, _, _)| *d == id) {
                    Some(entry) => entry.1 += 1,
                    None => self.known.push((id, 1, example)),
                }
            }
            _ => {
                self.eq(what, es, ours);
            }
        }
    }

    /// Records a documented deviation met without comparing.
    pub fn record_deviation(&mut self, doc: &'static str, example: String) {
        match self.deviations.iter_mut().find(|(d, _, _)| *d == doc) {
            Some(entry) => entry.1 += 1,
            None => self.deviations.push((doc, 1, example)),
        }
    }

    /// Number of comparisons that differ unexpectedly so far.
    pub fn failures(&self) -> usize {
        self.unexpected.len()
    }

    /// Prints the summary and fails on unexpected differences.
    pub fn finish(self) {
        eprintln!(
            "[es-reference/{}] {} comparisons, {} unexpected differences, {} documented deviations, {} known divergences",
            self.area,
            self.checked,
            self.unexpected.len(),
            self.deviations.iter().map(|d| d.1).sum::<usize>(),
            self.known.iter().map(|d| d.1).sum::<usize>()
        );
        for (doc, count, example) in &self.deviations {
            if verbose() {
                eprintln!("  deviation ({doc}) x{count}, e.g. {example}");
            }
        }
        for (id, count, example) in &self.known {
            eprintln!("  KNOWN DIVERGENCE {id} x{count}, e.g. {example}");
        }
        let strict = std::env::var("ES_REFERENCE_STRICT").is_ok_and(|v| v == "1");
        assert!(
            !strict || self.known.is_empty(),
            "known divergences met in strict mode ({}): {:?}",
            self.area,
            self.known.iter().map(|k| k.0).collect::<Vec<_>>()
        );
        if self.unexpected.is_empty() {
            return;
        }
        let mut msg = format!(
            "{} differences between EmulationStation and MiSTerStation ({}):\n",
            self.unexpected.len(),
            self.area
        );
        let max = std::env::var("ES_REFERENCE_MAX_PRINT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(40);
        for m in self.unexpected.iter().take(max) {
            msg += &format!("--- {}\n  ES:   {}\n  ours: {}\n", m.what, m.es, m.ours);
        }
        if self.unexpected.len() > max {
            msg += &format!("... and {} more\n", self.unexpected.len() - max);
        }
        panic!("{msg}");
    }
}

/// Runs `f`, turning a panic into `Err(message)` (a crash of the port is
/// reported as a difference instead of aborting the whole comparison).
pub fn catch<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|e| {
        e.downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "panic".to_owned())
    })
}
