//! Port of `es-core/src/Log.{h,cpp}`. `LOG(LogError) << x` is
//! `log::error!("{x}")` (the `log` crate facade); this module provides the
//! sink: `es_log.txt` in the home folder, rotated to `es_log.txt.bak`, and
//! the reporting level. TODO: not ported yet.

/// `enum LogLevel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Error,
    Warning,
    Info,
    Debug,
}

pub fn get_reporting_level() -> LogLevel {
    todo!()
}
pub fn set_reporting_level(_level: LogLevel) {
    todo!()
}
pub fn get_log_path() -> String {
    todo!()
}
pub fn flush() {
    todo!()
}
pub fn init() {
    todo!()
}
pub fn open() {
    todo!()
}
pub fn close() {
    todo!()
}
