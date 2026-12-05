//! The automatic check in a process of its own (MiSTerStation, not in
//! Batocera: its check runs a script).
//!
//! A check makes many small allocations: the MiSTer check parses
//! Downloader's store (about 5 MB of heap at its peak on armv7), the
//! release check TLS and JSON. On the check's thread they came from the
//! program's allocator, and the DE10-Nano's (musl's mallocng) kept 7 to
//! 8 MB of them resident for good once the check had ended, while the
//! live heap had grown by 0.3 MB: groups of the allocator the check had
//! freed, partly taken again by the UI's later allocations, so never
//! given back (measured on the board on 2026-12-05, every theme: carbon
//! 28.7 MB of RSS before the check, 36.4 MB after;
//! `docs/porting/mister-system-update.md`, "Memory").
//!
//! So the check thread runs the plan's check in a child,
//! `/proc/self/exe --update-check <plan> <log level>` (the running
//! binary, even replaced on disk by an update), whose memory goes back
//! to the system when it exits. The child does nothing else: it runs the
//! check and writes, one record a line on its standard output, the log
//! lines of the check (logged again by the parent, at their level), the
//! MiSTer check's report for the UPDATES menu (`auto_check`'s lines) and
//! the outcome. The thread reads them and waits for the child; [`kill`]
//! ends it at exit (and the child dies with the thread that started it,
//! `PR_SET_PDEATHSIG`). A child that cannot be started: the check runs on
//! the thread, as before.
//!
//! Same outcomes, report, log lines and schedule as a check on the
//! thread; the process costs an `exec` of the binary already in the page
//! cache.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::Outcome;

/// The child's first argument.
pub const ARG: &str = "--update-check";

/// The plans checked in a child: their names on the command line.
pub const MISTER: &str = "mister";
pub const RELEASE: &str = "release";

/// The most read of a child's output (a few lines in practice).
const MAX_OUTPUT: u64 = 1024 * 1024;

/// The running child's pid (0: none), for [`kill`].
static CHILD: Mutex<u32> = Mutex::new(0);

// ---------------------------------------------------------------------------
// The records

/// One line of the child's output.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Record {
    Log(log::Level, String),
    /// A line of the MiSTer check's report, as `auto_check::report_lines`
    /// makes it.
    Report(String),
    Outcome(Outcome),
}

/// `s` with backslash, tab, line feed and carriage return escaped (a field
/// of a record).
#[must_use]
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// [`escape`] undone.
#[must_use]
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(c) => out.push(c),
            None => out.push('\\'),
        }
    }
    out
}

impl Record {
    /// The record as a line (without its line feed).
    fn line(&self) -> String {
        match self {
            Self::Log(level, msg) => format!("log\t{}\t{}", *level as usize, escape(msg)),
            Self::Report(line) => format!("report\t{line}"),
            Self::Outcome(Outcome::UpToDate) => "outcome\tuptodate".to_owned(),
            Self::Outcome(Outcome::Offline) => "outcome\toffline".to_owned(),
            Self::Outcome(Outcome::Available(text)) => {
                format!("outcome\tavailable\t{}", escape(text))
            }
            Self::Outcome(Outcome::Failed(e)) => format!("outcome\tfailed\t{}", escape(e)),
        }
    }

    /// The record of `line`, `None` when it is not one.
    fn parse(line: &str) -> Option<Self> {
        if let Some(report) = line.strip_prefix("report\t") {
            return Some(Self::Report(report.to_owned()));
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let text = |i: usize| fields.get(i).map(|f| unescape(f));
        Some(match fields.as_slice() {
            ["log", level, _] => {
                let level = match *level {
                    "1" => log::Level::Error,
                    "2" => log::Level::Warn,
                    "3" => log::Level::Info,
                    "4" => log::Level::Debug,
                    "5" => log::Level::Trace,
                    _ => return None,
                };
                Self::Log(level, text(2)?)
            }
            ["outcome", "uptodate"] => Self::Outcome(Outcome::UpToDate),
            ["outcome", "offline"] => Self::Outcome(Outcome::Offline),
            ["outcome", "available", _] => Self::Outcome(Outcome::Available(text(2)?)),
            ["outcome", "failed", _] => Self::Outcome(Outcome::Failed(text(2)?)),
            _ => return None,
        })
    }
}

/// What a child's records say: its log lines are logged here; its
/// report's lines and its outcome (`None` without one) are returned.
fn apply(records: impl IntoIterator<Item = Record>) -> (Vec<String>, Option<Outcome>) {
    let mut report = Vec::new();
    let mut outcome = None;
    for record in records {
        match record {
            Record::Log(level, msg) => log::log!(level, "{msg}"),
            Record::Report(line) => report.push(line),
            Record::Outcome(o) => outcome = Some(o),
        }
    }
    (report, outcome)
}

// ---------------------------------------------------------------------------
// The parent (the check thread)

/// The check of the plan named `plan` ([`MISTER`], [`RELEASE`]) in a
/// child; `None` when the child could not be started (the caller then
/// checks on its thread).
pub fn check(plan: &str, cancel: &AtomicBool) -> Option<Outcome> {
    let mut command = Command::new("/proc/self/exe");
    command.args([ARG, plan, &(log::max_level() as usize).to_string()]);
    check_with(command, cancel)
}

/// [`check`] with `command` (the tests' fake children).
fn check_with(mut command: Command, cancel: &AtomicBool) -> Option<Outcome> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = {
        let mut pid = CHILD.lock().unwrap_or_else(PoisonError::into_inner);
        if cancel.load(Ordering::Relaxed) {
            return Some(Outcome::Failed("cancelled".to_owned()));
        }
        match command.spawn() {
            Ok(child) => {
                *pid = child.id();
                child
            }
            Err(e) => {
                log::debug!("Update check: no process of its own ({e}): checked on its thread");
                return None;
            }
        }
    };
    let mut records = Vec::new();
    if let Some(out) = child.stdout.take() {
        let mut lines = BufReader::new(out.take(MAX_OUTPUT)).lines();
        while let Some(Ok(line)) = lines.next() {
            if let Some(record) = Record::parse(&line) {
                records.push(record);
            }
        }
    }
    // no kill from now on: the pid stays ours until it is waited for
    *CHILD.lock().unwrap_or_else(PoisonError::into_inner) = 0;
    let status = child.wait();
    // an exec that failed after the spawn (a `vfork`-less spawn, as under
    // qemu-user, reports it as the child's exit status 127): not started
    if records.is_empty() && matches!(&status, Ok(s) if s.code() == Some(127)) {
        log::debug!("Update check: its process could not run: checked on its thread");
        return None;
    }
    let (report, outcome) = apply(records);
    if !report.is_empty() {
        keep_report(&report);
    }
    Some(outcome.unwrap_or_else(|| {
        let status = status.map_or_else(|e| e.to_string(), |s| s.to_string());
        if !cancel.load(Ordering::Relaxed) {
            log::error!("Update check: its process ended without a result ({status})");
        }
        Outcome::Failed(format!("the check's process ended ({status})"))
    }))
}

/// The MiSTer check's report (its lines), for the UPDATES menu.
#[cfg(any(feature = "mister-system", test))]
fn keep_report(lines: &[String]) {
    use crate::app::mister::system::update::auto_check;
    if let Some(report) = auto_check::report_from_lines(lines) {
        auto_check::keep_report(Some(report));
    }
}

#[cfg(not(any(feature = "mister-system", test)))]
fn keep_report(_: &[String]) {}

/// Ends the running child, if any (MiSTerStation's exit).
pub fn kill() {
    let pid = CHILD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Ok(target) = i32::try_from(*pid)
        && target > 0
    {
        let _ = crate::core::sys::process::kill(target, libc::SIGKILL);
    }
}

// ---------------------------------------------------------------------------
// The child

/// The child's log: each record a line on the standard output.
struct ToParent;

impl log::Log for ToParent {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = Record::Log(record.level(), record.args().to_string()).line();
        let _ = writeln!(std::io::stdout().lock(), "{line}");
    }

    fn flush(&self) {}
}

static TO_PARENT: ToParent = ToParent;

/// MiSTerStation started as a check's child (`argv[1]` is [`ARG`]):
/// runs the check and returns the exit code; `None` otherwise.
#[must_use]
pub fn child_main(argv: &[String]) -> Option<i32> {
    if argv.get(1).map(String::as_str) != Some(ARG) {
        return None;
    }
    // dies with the check thread (MiSTerStation's exit or crash)
    let _ = rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    let level = argv
        .get(3)
        .and_then(|l| l.parse::<usize>().ok())
        .map_or(log::LevelFilter::Info, level_filter);
    if log::set_logger(&TO_PARENT).is_ok() {
        log::set_max_level(level);
    }
    let cancel = AtomicBool::new(false);
    let (report, outcome): (Vec<String>, Outcome) = match argv.get(2).map(String::as_str) {
        #[cfg(feature = "mister-system")]
        Some(MISTER) => {
            use crate::app::mister::system::update::auto_check;
            let outcome = auto_check::check(&cancel);
            let report = auto_check::take_report();
            (
                report.map_or_else(Vec::new, |r| auto_check::report_lines(&r)),
                outcome,
            )
        }
        Some(RELEASE) => (Vec::new(), super::check_release(&cancel)),
        _ => return Some(2),
    };
    let mut out = std::io::stdout().lock();
    for record in report
        .into_iter()
        .map(Record::Report)
        .chain([Record::Outcome(outcome)])
    {
        let _ = writeln!(out, "{}", record.line());
    }
    Some(i32::from(out.flush().is_err()))
}

/// The `log::LevelFilter` of `level` (`LevelFilter as usize`).
fn level_filter(level: usize) -> log::LevelFilter {
    match level {
        0 => log::LevelFilter::Off,
        1 => log::LevelFilter::Error,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Info,
        4 => log::LevelFilter::Debug,
        _ => log::LevelFilter::Trace,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::update::auto_check;
    use crate::app::mister::system::update::check::{CheckReport, DbState};

    #[test]
    fn records_survive_their_lines() {
        let records = [
            Record::Log(log::Level::Debug, "a\tb\nc\\d\re".to_owned()),
            Record::Log(log::Level::Error, String::new()),
            Record::Report("db\tx\\ty\tfailed\tno\\nroute".to_owned()),
            Record::Outcome(Outcome::UpToDate),
            Record::Outcome(Outcome::Offline),
            Record::Outcome(Outcome::Available("MISTERSTATION 0.2.0, LINUX".to_owned())),
            Record::Outcome(Outcome::Failed("a\\nb".to_owned())),
        ];
        for r in records {
            let line = r.line();
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(Record::parse(&line), Some(r));
        }
        for junk in ["", "log\t9\tx", "outcome", "report", "what\tever"] {
            assert_eq!(Record::parse(junk), None, "{junk:?}");
        }
        assert_eq!(unescape("end\\"), "end\\");
    }

    #[test]
    fn the_report_and_outcome_come_back() {
        let report = CheckReport {
            dbs: vec![
                ("distribution_mister".to_owned(), DbState::UpToDate),
                (
                    "jtcores".to_owned(),
                    DbState::UpdateAvailable { changed_files: 3 },
                ),
                (
                    "odd\tid".to_owned(),
                    DbState::Failed("no\nroute\\".to_owned()),
                ),
            ],
            linux: Some(("261011".to_owned(), "261203".to_owned())),
        };
        let outcome = Outcome::Available("JTCORES, LINUX 261203".to_owned());
        let lines: Vec<String> = auto_check::report_lines(&report)
            .into_iter()
            .map(Record::Report)
            .chain([Record::Outcome(outcome.clone())])
            .map(|r| r.line())
            .collect();
        let (back, got) = apply(lines.iter().filter_map(|l| Record::parse(l)));
        assert_eq!(got, Some(outcome));
        assert_eq!(auto_check::report_from_lines(&back), Some(report));
        let empty = CheckReport::default();
        assert_eq!(
            auto_check::report_from_lines(&auto_check::report_lines(&empty)),
            Some(empty)
        );
        assert_eq!(auto_check::report_from_lines(&[]), None);
    }

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn a_child_gives_its_outcome_and_report() {
        // the running child and the report are process-wide
        let _lock = crate::core::test_lock::lock();
        let _ = auto_check::take_report();
        let outcome = check_with(
            sh(
                "printf 'noise\\nreport\\tstart\\nreport\\tdb\\tjtcores\\tavailable\\t2\\n\
                 outcome\\tavailable\\tMISTERSTATION 0.2.0\\n'",
            ),
            &AtomicBool::new(false),
        );
        assert_eq!(
            outcome,
            Some(Outcome::Available("MISTERSTATION 0.2.0".to_owned()))
        );
        assert_eq!(
            auto_check::take_report(),
            Some(CheckReport {
                dbs: vec![(
                    "jtcores".to_owned(),
                    DbState::UpdateAvailable { changed_files: 2 }
                )],
                linux: None,
            })
        );
    }

    #[test]
    fn a_child_without_a_result_is_a_failure() {
        let _lock = crate::core::test_lock::lock();
        let Some(Outcome::Failed(e)) = check_with(sh("exit 3"), &AtomicBool::new(false)) else {
            panic!("a failure");
        };
        assert!(e.contains('3'), "{e}");
        assert_eq!(
            check_with(
                Command::new("/nonexistent/misterstation"),
                &AtomicBool::new(false)
            ),
            None,
            "not started: checked on the thread"
        );
    }

    #[test]
    fn a_child_is_killed_at_exit() {
        let _lock = crate::core::test_lock::lock();
        let started = std::time::Instant::now();
        let killer = std::thread::spawn(|| {
            // the child started
            while *CHILD.lock().unwrap_or_else(PoisonError::into_inner) == 0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            kill();
        });
        let cancel = AtomicBool::new(true);
        // cancelled before it starts: no child
        assert_eq!(
            check_with(sh("exec sleep 30"), &cancel),
            Some(Outcome::Failed("cancelled".to_owned()))
        );
        cancel.store(false, Ordering::Relaxed);
        let outcome = check_with(sh("exec sleep 30"), &cancel);
        killer.join().unwrap();
        assert!(matches!(outcome, Some(Outcome::Failed(_))), "{outcome:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        assert_eq!(*CHILD.lock().unwrap_or_else(PoisonError::into_inner), 0);
    }

    #[test]
    fn levels_round_trip() {
        for level in [
            log::LevelFilter::Off,
            log::LevelFilter::Error,
            log::LevelFilter::Warn,
            log::LevelFilter::Info,
            log::LevelFilter::Debug,
            log::LevelFilter::Trace,
        ] {
            assert_eq!(level_filter(level as usize), level);
        }
        assert_eq!(child_main(&["misterstation".to_owned()]), None);
    }
}
