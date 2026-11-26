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
//! Differences: `log::trace!` has no ES equivalent and is ignored, and only
//! records emitted by this crate are written (dependencies such as the
//! HTTP/TLS stack also log through the facade; ES's log only ever contains
//! ES's own messages), with one exception: the Sinden light gun driver's
//! (target `sinden_driver`: the gun found, the camera, the errors that end
//! a gun's driver), which `core::sinden` reads from the driver's standard
//! error (a child process) and logs again under the driver's own target:
//! the log of a feature of MiSTerStation's.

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
    fn from_u8(v: u8) -> Self {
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

/// `Log::~Log()`: writes one message.
fn write_message(message_level: LogLevel, message: &str) {
    let line = format_line(message_level, message);
    let mut file = file();

    let Some(output) = file.as_mut() else {
        drop(file);
        // not open yet, print to stdout
        to_stderr(&[
            "ERROR - tried to write to log file before it was open! The following won't be logged:\n",
            &line,
        ]);
        return;
    };

    let _ = output.write_all(line.as_bytes());
    drop(file);

    //if it's an error, also print to console
    //print all messages if using --debug
    if message_level == LogLevel::Error || get_reporting_level() >= LogLevel::Debug {
        to_stderr(&[&line]);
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

/// `Log::getLogPath`: `~/.emulationstation/es_log.txt` (Batocera's
/// configuration folder on a Batocera installation, as Batocera's
/// `Log::getLogPath`).
pub fn get_log_path() -> String {
    crate::core::paths::user_es() + "/es_log.txt"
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
