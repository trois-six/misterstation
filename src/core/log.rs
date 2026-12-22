//! Port of `es-core/src/Log.{h,cpp}`. `LOG(LogError) << x` is
//! `log::error!("{x}")` (the `log` crate facade); this module provides the
//! sink: `es_log.txt` in the home folder, rotated to `es_log.txt.bak`, and
//! the reporting level.
//!
//! Line format, as ES writes it: `strftime("%b %d %T ")` of the local time,
//! then `lvl<N>: \t` (`N` = 0 error, 1 warning, 2 info, 3 debug), the
//! message and `\n`, e.g. `Oct 31 14:05:03 lvl2: \tES started`.
//!
//! Like ES:
//! * messages above the reporting level are not even formatted (the
//!   facade's max level follows [`set_reporting_level`]);
//! * the file is buffered and only flushed by [`flush`] (once per frame in
//!   the main loop) and [`close`];
//! * errors, and every message when the reporting level is debug, are also
//!   written to stderr;
//! * before [`open`], messages go to stderr after the line
//!   `ERROR - tried to write to log file before it was open! The following
//!   won't be logged:`.
//!
//! MiSTerStation addition (Batocera's parallel system loading): the lines
//! a thread logs can be held back ([`capture`]) and written later in a
//! chosen order ([`CapturedLog::emit`]), so that the log of the systems
//! loaded on several workers reads as if they were loaded one after the
//! other. A resource the workers read once for all of them logs at its
//! first request in that order ([`shared_ref`], [`shared_init`]).
//!
//! Differences: `log::trace!` has no ES equivalent and is ignored, and only
//! records emitted by this crate are written (dependencies such as the
//! HTTP/TLS stack also log through the facade; ES's log only ever contains
//! ES's own messages), with one exception: the Sinden light gun driver's
//! (target `sinden_driver`: the gun found, the camera, the errors that end
//! a gun's driver), which `core::sinden` reads from the driver's standard
//! error (a child process) and logs again under the driver's own target:
//! the log of a feature of MiSTerStation's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::test_lock;
use super::utils::time_util;

/// `enum LogLevel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum LogLevel {
    Error = 0,
    Warning = 1,
    Info = 2,
    Debug = 3,
}

impl LogLevel {
    /// The level of its number (`LogLevel as u8`); above 3, debug.
    #[must_use]
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Error,
            1 => Self::Warning,
            2 => Self::Info,
            _ => Self::Debug,
        }
    }

    /// The facade level corresponding to this ES level.
    fn to_filter(self) -> log::LevelFilter {
        match self {
            Self::Error => log::LevelFilter::Error,
            Self::Warning => log::LevelFilter::Warn,
            Self::Info => log::LevelFilter::Info,
            Self::Debug => log::LevelFilter::Debug,
        }
    }

    /// The ES level of a facade record (`None` for `trace`).
    fn from_log(level: log::Level) -> Option<Self> {
        match level {
            log::Level::Error => Some(Self::Error),
            log::Level::Warn => Some(Self::Warning),
            log::Level::Info => Some(Self::Info),
            log::Level::Debug => Some(Self::Debug),
            log::Level::Trace => None,
        }
    }
}

/// `Log::reportingLevel` (default `LogInfo`).
static REPORTING_LEVEL: AtomicU8 = AtomicU8::new(LogLevel::Info as u8);
/// `Log::file`. C stdio buffers `FILE*` writes; so does this.
static FILE: Mutex<Option<BufWriter<File>>> = Mutex::new(None);

fn file() -> MutexGuard<'static, Option<BufWriter<File>>> {
    FILE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `log` facade sink.
struct EsLogger;

static LOGGER: EsLogger = EsLogger;

/// Crate whose records are written (see the module documentation).
const CRATE_TARGET: &str = env!("CARGO_CRATE_NAME");
/// The Sinden light gun driver's target (the crate's own module paths).
const SINDEN_TARGET: &str = "sinden_driver";

impl log::Log for EsLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        LogLevel::from_log(metadata.level()).is_some_and(|level| level <= get_reporting_level())
            && (metadata.target().starts_with(CRATE_TARGET)
                || metadata.target().starts_with(SINDEN_TARGET))
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if let Some(level) = LogLevel::from_log(record.level()) {
            write_message(level, &record.args().to_string());
        }
    }

    fn flush(&self) {
        flush();
    }
}

/// Installs the sink as the `log` facade's logger (idempotent). Called by
/// [`init`], [`open`] and [`set_reporting_level`]; call it earlier to see
/// messages logged before those (ES prints them to stderr).
pub fn install() {
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(get_reporting_level().to_filter());
}

/// `Log::get(level)` + the message + `std::endl`: one formatted line.
pub fn format_line(level: LogLevel, message: &str) -> String {
    let mut line = time_util::time_to_string(time_util::now(), "%b %d %T ");
    line.push_str("lvl");
    line.push(char::from(b'0' + level as u8));
    line.push_str(": \t");
    line.push_str(message);
    line.push('\n');
    line
}

/// One entry of a held-back log.
enum Held {
    /// A formatted line.
    Line(LogLevel, String),
    /// The request of a resource read once ([`shared_ref`]): the lines
    /// of its reading go here, if not written yet.
    Shared(&'static str),
}

/// What a thread holding back its log logged while it read a resource
/// for every thread ([`shared_init`]), and whether it was written.
#[derive(Default)]
struct SharedLines {
    held: Vec<Held>,
    emitted: bool,
}

type SharedMap = HashMap<&'static str, SharedLines>;

static SHARED: Mutex<Option<SharedMap>> = Mutex::new(None);

fn shared() -> MutexGuard<'static, Option<SharedMap>> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    /// The log this thread holds back ([`capture`]), and the resources
    /// requested in it so far.
    static CAPTURE: RefCell<Option<(Vec<Held>, Vec<&'static str>)>> =
        const { RefCell::new(None) };
    /// The resource whose reading this thread logs ([`shared_init`]).
    static SHARED_INIT: std::cell::Cell<Option<&'static str>> =
        const { std::cell::Cell::new(None) };
    /// The messages this thread keeps instead of writing them
    /// ([`capture_messages`]).
    static MESSAGES: RefCell<Option<Vec<(LogLevel, String)>>> = const { RefCell::new(None) };
    /// Set while this thread reads a resource read once for every thread
    /// inside [`capture_messages`]: those lines are written.
    static MESSAGES_PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f`, keeping what this thread logs meanwhile as messages (level
/// and text, not written, not formatted) instead of writing it: the
/// library index stores a system's loading log with the system, to write
/// it again when the system is reused ([`write_message_again`]). What a
/// resource read once for every thread logs ([`shared_init`]) is written
/// as usual: the reuse does not read it.
pub fn capture_messages<R>(f: impl FnOnce() -> R) -> (R, Vec<(LogLevel, String)>) {
    let outer = MESSAGES.with(|m| m.borrow_mut().replace(Vec::new()));
    let result = f();
    let messages = MESSAGES.with(|m| std::mem::replace(&mut *m.borrow_mut(), outer));
    (result, messages.unwrap_or_default())
}

/// Logs again a message [`capture_messages`] kept (held back if this
/// thread holds back its log, see [`capture`]), when the reporting level
/// takes it.
pub fn write_message_again(level: LogLevel, message: &str) {
    if level <= get_reporting_level() {
        write_message(level, message);
    }
}

/// Holds `held` back: in the reading of a resource ([`shared_init`]) or
/// in the thread's [`capture`]; given back when neither.
fn hold(held: Held) -> Option<Held> {
    if let Some(key) = SHARED_INIT.with(std::cell::Cell::get)
        && let Some(lines) = shared().as_mut().and_then(|m| m.get_mut(key))
    {
        lines.held.push(held);
        return None;
    }
    // (`try_with`: a line logged while the thread's locals are destroyed
    // is written)
    let mut held = Some(held);
    let _ = CAPTURE.try_with(|c| {
        if let Some((capture, _)) = c.borrow_mut().as_mut()
            && let Some(entry) = held.take()
        {
            capture.push(entry);
        }
    });
    held
}

/// Writes held-back entries in order.
fn emit_held(held: Vec<Held>) {
    for entry in held {
        match entry {
            Held::Line(level, line) => write_line(level, &line),
            Held::Shared(key) => {
                let lines = shared()
                    .as_mut()
                    .and_then(|m| m.get_mut(key))
                    .filter(|s| !s.emitted)
                    .map(|s| {
                        s.emitted = true;
                        std::mem::take(&mut s.held)
                    });
                if let Some(lines) = lines {
                    emit_held(lines);
                }
            }
        }
    }
}

/// What a thread logged while [`capture`] held it back.
#[must_use = "the lines are written by `emit`"]
pub struct CapturedLog(Vec<Held>);

impl CapturedLog {
    /// Writes the lines held back, in their order, as they would have been
    /// written (their time is the time they were logged), and at each
    /// request of a resource read once the lines of its reading, if no
    /// other log wrote them before.
    pub fn emit(self) {
        emit_held(self.0);
    }
}

/// Runs `f`, holding back what this thread logs meanwhile: written by
/// [`CapturedLog::emit`]. A nested capture holds back its own lines.
pub fn capture<R>(f: impl FnOnce() -> R) -> (R, CapturedLog) {
    let outer = CAPTURE.with(|c| c.borrow_mut().replace((Vec::new(), Vec::new())));
    let result = f();
    let held = CAPTURE.with(|c| std::mem::replace(&mut *c.borrow_mut(), outer));
    (
        result,
        CapturedLog(held.map(|(held, _)| held).unwrap_or_default()),
    )
}

/// A request of the resource `key`, read once for every thread (a
/// process-wide cache): where the lines of its reading are written in a
/// log held back by [`capture`], whichever thread read it. Nothing
/// outside a capture.
pub fn shared_ref(key: &'static str) {
    // (only the first request of a capture matters: a resource is a cache
    // asked for once per game by some systems)
    let first = CAPTURE
        .try_with(|c| {
            c.borrow_mut().as_mut().is_some_and(|(_, refs)| {
                let first = !refs.contains(&key);
                if first {
                    refs.push(key);
                }
                first
            })
        })
        .unwrap_or(false);
    if first {
        // (a request made while reading another resource goes with it)
        let _ = hold(Held::Shared(key));
    }
}

/// Runs `f`, the reading of the resource `key` (see [`shared_ref`]): in a
/// thread holding back its log, what it logs is kept for the first
/// request of the resource that is written; elsewhere it is written as
/// usual.
pub fn shared_init<R>(key: &'static str, f: impl FnOnce() -> R) -> R {
    let capturing = CAPTURE.try_with(|c| c.borrow().is_some()).unwrap_or(false);
    if !capturing {
        // (written, not kept by `capture_messages`)
        let paused = MESSAGES_PAUSED
            .try_with(|p| p.replace(true))
            .unwrap_or(false);
        let result = f();
        let _ = MESSAGES_PAUSED.try_with(|p| p.set(paused));
        return result;
    }
    shared()
        .get_or_insert_with(HashMap::new)
        .insert(key, SharedLines::default());
    let outer = SHARED_INIT.with(|s| s.replace(Some(key)));
    let result = f();
    SHARED_INIT.with(|s| s.set(outer));
    result
}

/// `Log::~Log()`: writes one message (or holds it back, see [`capture`]).
fn write_message(message_level: LogLevel, message: &str) {
    // kept by `capture_messages`, unless a shared resource is read
    let mut kept = None;
    let _ = MESSAGES.try_with(|m| {
        if let Some(messages) = m.borrow_mut().as_mut()
            && !MESSAGES_PAUSED
                .try_with(std::cell::Cell::get)
                .unwrap_or(false)
        {
            messages.push((message_level, message.to_owned()));
            kept = Some(());
        }
    });
    if kept.is_some() {
        return;
    }
    let line = format_line(message_level, message);
    if let Some(Held::Line(level, line)) = hold(Held::Line(message_level, line)) {
        write_line(level, &line);
    }
}

/// Writes a formatted line to the log file (and stderr, see the module
/// documentation).
fn write_line(message_level: LogLevel, line: &str) {
    let mut file = file();

    let Some(output) = file.as_mut() else {
        drop(file);
        // not open yet, print to stdout
        to_stderr(&[
            "ERROR - tried to write to log file before it was open! The following won't be logged:\n",
            line,
        ]);
        return;
    };

    let _ = output.write_all(line.as_bytes());
    drop(file);

    //if it's an error, also print to console
    //print all messages if using --debug
    if message_level == LogLevel::Error || get_reporting_level() >= LogLevel::Debug {
        to_stderr(&[line]);
    }
}

/// Writes log text to stderr. In test builds it goes through `eprint!`,
/// which the test harness captures and shows with a failing test's output
/// only: written straight to the descriptor, the lines of the passing
/// tests made ~420 KB of noise per `cargo test` run, in which failures
/// drowned.
fn to_stderr(parts: &[&str]) {
    #[cfg(test)]
    eprint!("{}", parts.concat());
    #[cfg(not(test))]
    {
        let mut stderr = std::io::stderr().lock();
        for part in parts {
            let _ = stderr.write_all(part.as_bytes());
        }
    }
}

/// `Log::getReportingLevel`.
pub fn get_reporting_level() -> LogLevel {
    LogLevel::from_u8(REPORTING_LEVEL.load(Ordering::Relaxed))
}

/// `Log::setReportingLevel`.
pub fn set_reporting_level(level: LogLevel) {
    test_lock::assert_held("log::set_reporting_level");
    REPORTING_LEVEL.store(level as u8, Ordering::Relaxed);
    install();
}

/// The log's file name, when it is not ES's ([`set_name`]).
#[cfg(not(feature = "mister-system"))]
static NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Batocera's `Log::init(name)`: the program logs to `<name>.txt`, called
/// before [`init`] (the control center's program runs beside the
/// frontend, whose log it must not touch).
#[cfg(not(feature = "mister-system"))]
pub fn set_name(name: &'static str) {
    let _ = NAME.set(name);
}

fn name() -> &'static str {
    #[cfg(not(feature = "mister-system"))]
    if let Some(name) = NAME.get() {
        return name;
    }
    "es_log"
}

/// `Log::getLogPath`: `~/.emulationstation/es_log.txt` (Batocera's
/// configuration folder on a Batocera installation, as Batocera's
/// `Log::getLogPath`).
pub fn get_log_path() -> String {
    crate::core::paths::user_es() + "/" + name() + ".txt"
}

/// `Log::flush`.
pub fn flush() {
    if let Some(output) = file().as_mut() {
        let _ = output.flush();
    }
}

/// `Log::init`: rotates the previous log to `es_log.txt.bak`.
pub fn init() {
    test_lock::assert_held("log::init");
    install();
    let path = get_log_path();
    let _ = std::fs::remove_file(path.clone() + ".bak");
    // rename previous log file
    let _ = std::fs::rename(&path, path.clone() + ".bak");
}

/// `Log::open`: truncates and opens the log file (`fopen(path, "w")`).
pub fn open() {
    test_lock::assert_held("log::open");
    install();
    let output = File::create(get_log_path())
        .ok()
        .map(|f| BufWriter::with_capacity(8192, f));
    *file() = output;
}

/// Writes a panic's message, place and thread (and a backtrace when
/// `RUST_BACKTRACE` asks for one) to the log as an error, flushed at
/// once, then lets the previous hook print it to stderr. Release builds
/// abort on a panic (`panic = "abort"`, so the `catch_unwind` safety nets
/// only matter in debug and test builds), and stderr usually goes nowhere
/// on MiSTer and Batocera: without this, a crash leaves nothing in
/// `es_log.txt`. Installed once, early in `main`.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("Box<dyn Any>");
        let place = info
            .location()
            .map(|l| format!(" at {}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default();
        let thread = std::thread::current();
        let mut text = format!(
            "panic in thread '{}'{place}: {message}",
            thread.name().unwrap_or("<unnamed>")
        );
        let backtrace = std::backtrace::Backtrace::capture();
        if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
            text += &format!("\n{backtrace}");
        }
        let line = format_line(LogLevel::Error, &text);
        // not `file()`: the panicking thread may hold the lock already
        // (another thread holds it for one line at most)
        let mut file = None;
        for _ in 0..20 {
            match FILE.try_lock() {
                Ok(f) => file = Some(f),
                Err(std::sync::TryLockError::Poisoned(p)) => file = Some(p.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
            }
            break;
        }
        if let Some(output) = file.as_mut().and_then(|f| f.as_mut()) {
            let _ = output.write_all(line.as_bytes());
            let _ = output.flush();
        }
        drop(file);
        previous(info);
    }));
}

/// `Log::close`.
pub fn close() {
    test_lock::assert_held("log::close");
    if let Some(mut output) = file().take() {
        let _ = output.flush();
    }
}

/// The reporting level and whether the file is open, saved and restored
/// (the file closed) by the test lock.
#[cfg(test)]
pub(crate) type TestState = (u8, bool);

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    (REPORTING_LEVEL.load(Ordering::Relaxed), file().is_some())
}

#[cfg(test)]
pub(crate) fn restore_test_state((level, open): TestState) {
    REPORTING_LEVEL.store(level, Ordering::Relaxed);
    log::set_max_level(get_reporting_level().to_filter());
    if !open && let Some(mut output) = file().take() {
        let _ = output.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

    #[test]
    fn line_format() {
        let line = format_line(LogLevel::Warning, "hello");
        // "Mon dd hh:mm:ss lvl1: \thello\n"
        assert_eq!(line.len(), 16 + "lvl1: \thello\n".len());
        assert!(line[3..].starts_with(' '));
        assert_eq!(&line[6..7], " ");
        assert_eq!(line.as_bytes()[9], b':');
        assert!(line.ends_with(" lvl1: \thello\n"));
    }

    #[test]
    fn file_rotation_and_levels() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap();
        set_home_path(home);
        std::fs::create_dir(format!("{home}/.emulationstation")).unwrap();
        let path = get_log_path();
        assert_eq!(path, format!("{home}/.emulationstation/es_log.txt"));
        std::fs::write(&path, "previous").unwrap();

        init();
        assert_eq!(
            std::fs::read_to_string(path.clone() + ".bak").unwrap(),
            "previous"
        );
        assert!(!std::path::Path::new(&path).exists());
        open();

        log::info!("info line");
        log::debug!("hidden debug line");
        log::error!("error line");
        set_reporting_level(LogLevel::Debug);
        log::debug!("debug line");
        set_reporting_level(LogLevel::Info);
        flush();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains(" lvl2: \tinfo line\n"));
        assert!(content.contains(" lvl0: \terror line\n"));
        assert!(content.contains(" lvl3: \tdebug line\n"));
        assert!(!content.contains("hidden"));
        close();
        log::info!("after close");
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("after close")
        );
    }

    /// The Sinden light gun driver's records are written, other
    /// dependencies' are not.
    #[test]
    fn the_sinden_driver_s_records_are_written() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap();
        set_home_path(home);
        std::fs::create_dir(format!("{home}/.emulationstation")).unwrap();
        open();
        log::info!(target: "sinden_driver::driver", "gun found");
        log::info!(target: "ureq::run", "a request");
        flush();
        let content = std::fs::read_to_string(get_log_path()).unwrap();
        close();
        assert!(content.contains(" lvl2: \tgun found\n"), "{content}");
        assert!(!content.contains("a request"), "{content}");
    }

    /// A panic is written to the log, flushed, before the program goes
    /// (release builds abort).
    #[test]
    fn panics_are_logged() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap();
        set_home_path(home);
        std::fs::create_dir(format!("{home}/.emulationstation")).unwrap();
        open();
        install_panic_hook();
        let thread = std::thread::Builder::new()
            .name("es-test-panic".to_owned())
            .spawn(|| panic!("boom {}", 42))
            .unwrap();
        assert!(thread.join().is_err());
        // the default hook back (it was wrapped)
        drop(std::panic::take_hook());
        // flushed by the hook: nothing else wrote the file
        let content = std::fs::read_to_string(get_log_path()).unwrap();
        close();
        assert!(
            content.contains(" lvl0: \tpanic in thread 'es-test-panic' at src/core/log.rs:"),
            "{content}"
        );
        assert!(content.contains(": boom 42\n"), "{content}");
    }
}
